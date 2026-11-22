//! 主控制连接：[`Connection`] 拥有连接，[`Client`] 发请求，[`Transaction`] 等应答。
//!
//! 线上的请求不带 id，响应按发送顺序配对：[`Pending`] 维护挂起请求的等待队列，每个响应交给队首。
//!
//! 一条连接一个读任务，请求在调用方的任务上写出：
//! - 调用方持写锁，先在等待队列登记（[`Pending::register`]）再写出整帧，等待队列的顺序因此等于线上顺序；
//!   写出失败或超时（10 s）时可能只写出了半帧，立即断开连接；
//! - 读任务无超时地读帧、解码，再取分派锁（保护等待队列与订阅表）：响应交给等待队列，通知放进订阅队列；
//! - 两把锁的类型与顺序见 [`docs::architecture`](crate::docs::architecture)。读任务只取分派锁，所以服务端暂停
//!   读取、调用方的写出被阻塞时，读任务仍在读；若读任务也等写锁，客户端与服务端会同时卡在写出上、谁都不读。
//!   读任务也从不等待消费者（订阅队列满了丢最老的），读得慢的客户端由服务端的 10 s 写超时断开。
//!
//! 断开连接（[`Shared::teardown`]）只执行一次：记下原因、shutdown 并中止读任务、所有挂起的请求以同一个原因失败、
//! 关闭订阅队列。读错误、EOF、坏帧、写失败与 `Connection` 的 Drop 都走这里；之后 [`Client::is_connected`] 为假，
//! 每个等待都返回 `Disconnected(原因)`，断开只经这个错误通知调用方。

use std::convert::Infallible;
use std::fmt;
use std::future::{Future, IntoFuture};
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::time::timeout;

use super::subscription::{self, SubQueue};
use super::{HEADER_LEN, Inbound, Method, Pending, ReplyRx, Request, Response};
use crate::error::{self, DisconnectReason, Error, Result};
use crate::frame::FrameReader;
use crate::net::{self, Link, MAX_FRAME};
use crate::value::Value;

/// 建立控制连接的超时。
pub(super) const CONNECT_TIMEOUT: Duration = Duration::from_secs(1);

/// 请求等待应答的默认超时。
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(3);

/// 主控制连接的唯一所有者，不能 clone。
///
/// Drop 即断开连接：所有挂起的请求以 [`DisconnectReason::Closed`] 失败，读任务中止。请求、订阅与流经
/// [`client`](Self::client) 发出。
#[derive(Debug)]
pub struct Connection {
    client: Client,
}

impl Connection {
    /// 连接 `addr`（超时 1 s），在当前 tokio 运行时上启动读任务。
    pub async fn connect(addr: SocketAddr) -> Result<Self> {
        let (stream, link) = Link::connect(addr, CONNECT_TIMEOUT).await?;
        let (reader, writer) = stream.into_split();
        let shared = Arc::new(Shared {
            addr,
            link,
            writer: tokio::sync::Mutex::new(writer),
            dispatch: Mutex::default(),
            writes: AtomicU64::new(0),
        });
        let task = tokio::spawn({
            let shared = Arc::clone(&shared);
            async move {
                let Err(reason) = shared.read_frames(reader).await;
                shared.teardown(reason);
            }
        });
        shared.link.set_reader(task.abort_handle());
        Ok(Self {
            client: Client { shared },
        })
    }

    /// 发请求、订阅、开流的句柄；clone 可以移到别的任务或存进别的对象，但不让连接存活。
    pub fn client(&self) -> &Client {
        &self.client
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.client.shared.teardown(DisconnectReason::Closed);
    }
}

/// 主连接的句柄：发请求、订阅、开流；可以 clone、移到别的任务，但不让连接存活。`Connection` Drop 之后，经它
/// 发出的请求立即以 `Disconnected(Closed)` 失败。
#[derive(Clone)]
pub struct Client {
    pub(super) shared: Arc<Shared>,
}

/// 连接的共享状态，由 `Client`（经 `Arc`）与读任务共同持有；两把锁的分工与顺序见模块文档。
pub(super) struct Shared {
    addr: SocketAddr,
    pub(super) link: Link,
    /// 写锁，锁内是 socket 的写半边。
    pub(super) writer: tokio::sync::Mutex<OwnedWriteHalf>,
    /// 分派锁。
    pub(super) dispatch: Mutex<Dispatch>,
    /// 经这条连接发出的变更请求数，见 [`Client::write_count`]。
    writes: AtomicU64,
}

/// 分派锁保护的状态。
#[derive(Default)]
pub(super) struct Dispatch {
    pending: Pending,
    /// 本地订阅的队列；`Subscription` 拥有队列，这里只持 `Weak`，注销时自行移除。
    pub(super) subs: Vec<Weak<SubQueue>>,
}

/// 取锁并忽略中毒：临界区内不调用用户代码、不跨 await，也不做会 panic 的操作，数据不会处于半更新状态。
pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    /// 读任务：读帧、解码、分派，直到出错或 EOF，返回断开的原因。
    async fn read_frames(
        &self,
        mut reader: OwnedReadHalf,
    ) -> std::result::Result<Infallible, DisconnectReason> {
        let mut frames = FrameReader::new(HEADER_LEN, MAX_FRAME);
        loop {
            let frame = net::read_frame(&mut reader, &mut frames, Duration::MAX)
                .await?
                .ok_or(DisconnectReason::Eof)?;
            let inbound = Inbound::decode(frame)?;
            let mut dispatch = lock(&self.dispatch);
            match inbound {
                Inbound::Response(response) => dispatch.pending.complete(response),
                Inbound::Notification(notification) => {
                    subscription::deliver(&dispatch.subs, notification);
                }
                // 主连接不开流；未知的 `type` 不占用任何请求的应答。
                Inbound::Stream(_) | Inbound::Other => {}
            }
        }
    }

    /// 断开连接，只有第一次调用生效。shutdown 在 `fail_all` 之前，所以 `fail_all` 之后才登记的请求写出必然失败，
    /// 不会在等待队列里一直挂着。
    pub(super) fn teardown(&self, reason: DisconnectReason) {
        let Some(reason) = self.link.finish(reason) else {
            return;
        };
        let mut dispatch = lock(&self.dispatch);
        dispatch.pending.fail_all(reason);
        subscription::close_all(&dispatch.subs);
    }

    /// 可能改变服务端状态的请求（`create`、`update`、`delete`、`call`）计入变更请求数。
    pub(super) fn count_write(&self, method: Method) {
        if matches!(
            method,
            Method::Create | Method::Update | Method::Delete | Method::Call
        ) {
            self.writes.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// 编码、登记并写出 `request`；`writer` 是写锁里的写半边，调用方持锁。编码失败时尚未写出任何字节，连接不受
    /// 影响。
    pub(super) async fn write(
        &self,
        writer: &mut OwnedWriteHalf,
        request: &Request,
    ) -> Result<ReplyRx> {
        let frame = encode(request)?;
        if let Some(reason) = self.link.reason() {
            return Err(Error::Disconnected(Arc::clone(reason)));
        }
        let reply = lock(&self.dispatch).pending.register();
        // 在写锁内计数，见 `Client::write_count`。
        self.count_write(request.method);
        if let Err(error) = net::write_all(writer, &frame).await {
            self.teardown(DisconnectReason::Write(error));
            return Err(Error::Disconnected(self.link.disconnected()));
        }
        Ok(reply)
    }
}

/// 把请求编码为整帧；超过 4 GiB 时报 `InvalidArgument`。
pub(super) fn encode(request: &Request) -> Result<Vec<u8>> {
    request.encode().map_err(|_| {
        Error::InvalidArgument(format!(
            "{} {} exceeds 4 GiB",
            request.method.as_str(),
            request.path
        ))
    })
}

/// 等待应答：`status` 不是 OK 时为 `Err(Request)`；超时为 `Err(Timeout)`，请求在等待队列里的位置保留，迟到的
/// 应答到达时被丢弃；发送端被丢弃只可能是连接已经释放。
pub(super) async fn await_reply(
    reply: ReplyRx,
    limit: Duration,
    method: Method,
    path: String,
) -> Result<Response> {
    match timeout(limit, reply).await {
        Ok(Ok(Ok(response))) => error::check(method, path, response),
        Ok(Ok(Err(reason))) => Err(Error::Disconnected(reason)),
        Ok(Err(_)) => Err(Error::Disconnected(Arc::new(DisconnectReason::Closed))),
        Err(_) => Err(Error::Timeout {
            method,
            path,
            after: limit,
        }),
    }
}

impl Client {
    /// 任意请求的事务，`.await` 时才写出；`listSub`、`clearSub`、`listStream` 也经它发送。
    pub fn send(&self, request: Request) -> Transaction {
        Transaction {
            client: self.clone(),
            request,
            timeout: DEFAULT_TIMEOUT,
        }
    }

    /// `read`。
    pub fn read(&self, path: &str) -> Transaction {
        self.send(Request::new(Method::Read, path))
    }

    /// `update`，`payload` 是补丁。
    pub fn update(&self, path: &str, payload: impl Into<Value>) -> Transaction {
        self.send(Request::with_payload(Method::Update, path, payload))
    }

    /// `create`，`payload` 是创建参数。
    pub fn create(&self, path: &str, payload: impl Into<Value>) -> Transaction {
        self.send(Request::with_payload(Method::Create, path, payload))
    }

    /// `delete`。
    pub fn delete(&self, path: &str) -> Transaction {
        self.send(Request::new(Method::Delete, path))
    }

    /// `call`，`payload` 是命令或动作的参数。
    pub fn call(&self, path: &str, payload: impl Into<Value>) -> Transaction {
        self.send(Request::with_payload(Method::Call, path, payload))
    }

    /// 写出 `request`，不等应答（迟到的应答到达时被丢弃），退订用。
    pub(super) async fn fire(&self, request: &Request) -> Result<()> {
        let mut writer = self.shared.writer.lock().await;
        self.shared.write(&mut writer, request).await.map(drop)
    }

    /// 服务端地址。
    pub fn addr(&self) -> SocketAddr {
        self.shared.addr
    }

    /// 至今经这条连接发出的 `create`、`update`、`delete`、`call` 数（含文件传输），供资源层判断缓存是否过期。
    ///
    /// 主连接的请求在写锁内计数：先读计数、再发出读请求，若读到的计数之后又有变更请求，下一次比较就会发现；
    /// 计数没变时，所有已计数的变更都排在这次读取之前，服务端按顺序执行。文件传输在另一条连接上，完成后才计数。
    pub(crate) fn write_count(&self) -> u64 {
        self.shared.writes.load(Ordering::Relaxed)
    }

    /// 连接是否仍然可用；断开之后为 `false`。断开的原因由之后的任一请求、订阅或流以 `Disconnected` 给出。
    pub fn is_connected(&self) -> bool {
        self.shared.link.reason().is_none()
    }
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("addr", &self.shared.addr)
            .field("connected", &self.is_connected())
            .finish()
    }
}

/// 一个待发送的请求及其超时：`.await` 写出请求并等待应答，丢弃则什么也不发。
///
/// `status` 不是 OK 时得到 `Err(Request)`；超时得到 `Err(Timeout)`，迟到的应答被丢弃，连接照常可用。`stream` 与
/// `cancelStream` 报 `InvalidArgument`：流用 [`Client::open_stream`] 在自己的连接上开，原因见
/// [`StreamHandle`](crate::control::StreamHandle)。
#[must_use = "the request is only sent when the transaction is awaited"]
#[derive(Debug)]
pub struct Transaction {
    client: Client,
    request: Request,
    timeout: Duration,
}

impl Transaction {
    /// 替换默认的 3 s 超时。超时只覆盖等待应答，从写出之后开始计。
    pub fn timeout(self, timeout: Duration) -> Self {
        Self { timeout, ..self }
    }
}

/// `transaction.await` 写出请求并等待应答。`async` 块的类型无法命名，所以装箱，每个请求一次分配。
impl IntoFuture for Transaction {
    type Output = Result<Response>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        let Self {
            client,
            request,
            timeout,
        } = self;
        Box::pin(async move {
            if matches!(request.method, Method::Stream | Method::CancelStream) {
                return Err(Error::InvalidArgument(format!(
                    "{} is not allowed on the main connection, use open_stream",
                    request.method.as_str()
                )));
            }
            let reply = {
                let mut writer = client.shared.writer.lock().await;
                client.shared.write(&mut writer, &request).await?
            };
            await_reply(reply, timeout, request.method, request.path).await
        })
    }
}

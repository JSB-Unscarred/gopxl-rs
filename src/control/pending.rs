//! 主连接上挂起请求的等待队列 [`Pending`]（纯数据结构，不做 I/O、不起任务）：按发送顺序把响应交给请求。

use std::collections::VecDeque;
use std::sync::Arc;

use tokio::sync::oneshot;

use super::Response;
use crate::error::DisconnectReason;

/// 一个请求的结果：响应，或断开连接的原因。
pub(super) type Reply = Result<Response, Arc<DisconnectReason>>;

/// 一个请求的应答接收端，由 [`Pending::register`] 返回。
///
/// 调用方超时即丢弃它：请求在等待队列里的位置保留，迟到的响应到达时被丢弃，后面的请求仍拿到自己的响应。
pub(super) type ReplyRx = oneshot::Receiver<Reply>;

/// 等待队列：按发送顺序保存挂起请求的应答通道，第 n 个响应交给第 n 个请求。
///
/// 线上不带请求 id，服务端按到达顺序处理同一条连接上的请求，所以第 n 个响应属于第 n 个请求。调用方在写锁内、
/// 帧的第一个字节写出之前 [`register`](Self::register)，队列顺序因此等于线上顺序。流与文件传输各用自己的连接，
/// 主连接上只有一问一答的请求（流的原因见 [`StreamHandle`](super::StreamHandle)）。
#[derive(Debug, Default)]
pub(super) struct Pending {
    queue: VecDeque<oneshot::Sender<Reply>>,
}

impl Pending {
    /// 登记即将写出的请求并返回它的应答接收端；必须在它的第一个字节写出之前调用。
    pub(super) fn register(&mut self) -> ReplyRx {
        let (tx, rx) = oneshot::channel();
        self.queue.push_back(tx);
        rx
    }

    /// 把一个响应交给队首的请求。调用方已超时（接收端已丢弃）或队列为空时，响应丢弃。
    pub(super) fn complete(&mut self, response: Response) {
        if let Some(tx) = self.queue.pop_front() {
            let _ = tx.send(Ok(response));
        }
    }

    /// 断开连接时让所有挂起的请求以同一个原因失败，清空队列。
    pub(super) fn fail_all(&mut self, reason: &Arc<DisconnectReason>) {
        for tx in self.queue.drain(..) {
            let _ = tx.send(Err(Arc::clone(reason)));
        }
    }
}

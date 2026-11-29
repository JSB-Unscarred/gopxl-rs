//! 文件传输连接：在调用方的任务上用一条临时连接完成一个请求（归档、恢复、升级、作业与回放数据的上传下载）。
//!
//! 半双工往返：连接、写出、读到响应、关闭，不需要等待队列或读任务。不走主连接的原因：传输几百 MB 期间主连接上的
//! 其他请求与通知都要排队；服务端的响应队列有 100 MB 上限，超大响应若被丢弃，主连接上之后的响应会与请求错配。
//! 读到响应即关闭连接依赖[协议假设 T2](crate::docs::assumptions)。

use std::time::Duration;

use tokio::time::timeout;

use super::client::{CONNECT_TIMEOUT, Client, encode};
use super::{HEADER_LEN, Inbound, Request, Response};
use crate::error::{self, DisconnectReason, Error, Result};
use crate::frame::{FrameError, FrameReader};
use crate::net::{self, MAX_FRAME};

/// 文件连接的帧长上限：64 位 `u32::MAX`（带回放数据的备份可能超过 1 GiB，服务端只拒绝超过 `u32::MAX` 的帧），
/// 32 位与其他连接相同。
const MAX_TRANSFER: u32 = if usize::BITS >= 64 {
    u32::MAX
} else {
    MAX_FRAME
};

impl Client {
    /// 在新连接上发送 `request` 并等待响应。`idle` 是连续收不到任何字节的时长上限（`Duration::MAX` 即不限），
    /// 不限制总时长；超过即报 `Timeout`，连接本身出错（包括 keepalive 探测失败）报 `Disconnected`。
    ///
    /// 下载的 `Bin` 直接引用响应帧，峰值内存约为文件大小；上传的 `Bin` 编码时复制进帧，峰值约为两倍，写出之后即
    /// 释放（服务端处理恢复、升级可能要几分钟，等待期间不占着上传的数据）。超时或连接出错时连接即丢弃，不影响主连接。
    pub async fn transfer(&self, request: Request, idle: Duration) -> Result<Response> {
        let frame = encode(&request)?;
        let Request {
            method,
            path,
            payload,
            ..
        } = request;
        drop(payload);
        let mut stream = net::connect(self.addr(), CONNECT_TIMEOUT).await?;
        let disconnected = |reason: DisconnectReason| Error::Disconnected(reason.into());
        net::write_all(&mut stream, &frame)
            .await
            .map_err(|e| disconnected(DisconnectReason::Write(e)))?;
        drop(frame);
        let mut frames = FrameReader::new(HEADER_LEN, MAX_TRANSFER);
        loop {
            // 这条连接上只有这一个请求，第一条响应就是应答。
            while let Some(frame) = frames.next_frame().map_err(|e| disconnected(e.into()))? {
                let inbound = Inbound::decode(frame).map_err(|e| disconnected(e.into()))?;
                if let Inbound::Response(response) = inbound {
                    return error::check(method, path, response);
                }
            }
            // 空闲超时只来自这里的计时；读取本身报出的错误（包括系统的 `TimedOut`）都是断开。
            match timeout(idle, net::fill(&mut stream, &mut frames)).await {
                Err(_) => {
                    return Err(Error::Timeout {
                        method,
                        path,
                        after: idle,
                    });
                }
                Ok(Ok(true)) => {}
                Ok(Ok(false)) => return Err(disconnected(DisconnectReason::Eof)),
                Ok(Err(e)) => return Err(disconnected(FrameError::from(e).into())),
            }
        }
    }
}

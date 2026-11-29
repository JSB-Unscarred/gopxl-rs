//! 一台 GoPxL 设备 [`System`]：拥有主连接，提供启停、快速编辑、GDP 端口等常用操作的方法。
//!
//! 作业、回放、工具、GDP 输出等其余资源经 [`System::client`] 的原始动词访问。
//! 资源由服务端在运行时定义，字段随版本变化，所以本 crate 按路径与 JSON Pointer 动态访问，不为资源定义类型。

use std::net::SocketAddr;
use std::slice;
use std::time::Duration;

use serde::de::DeserializeOwned;

use crate::control::{Client, Connection};
use crate::error::{Error, Result};
use crate::gdp;
use crate::value::{Map, Value};

/// [`System`] 各便捷操作的请求超时。
const TIMEOUT: Duration = Duration::from_secs(15);

/// 一台 GoPxL 设备。构造即连接；连接断开后 `System` 仍可调用，`client().is_connected()` 为假，
/// 之后的请求以 `Disconnected` 失败。
///
/// 唯一拥有主连接，Drop 即断开。地址、连接状态与原始动词经 [`client`](Self::client) 访问。
#[derive(Debug)]
pub struct System {
    connection: Connection,
}

/// 运行状态（`/system` 的 `runState`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunState {
    /// 0：就绪，可以启动。
    Ready,
    /// 1：运行中。
    Running,
    /// 2：冲突，例如传感器组的配置与实际连接的传感器不一致。
    Conflict,
    /// 表外的值原样保留，便于识别新版本服务端增加的状态。
    Other(i64),
}

impl System {
    /// 连接 `addr`，超时 1 s。
    pub async fn connect(addr: SocketAddr) -> Result<Self> {
        Ok(Self {
            connection: Connection::connect(addr).await?,
        })
    }

    /// 主连接的句柄。大多数操作直接经它发出。
    pub fn client(&self) -> &Client {
        self.connection.client()
    }

    /// 连接设备的 GDP 服务端（地址同主连接，端口见 [`gdp_port`](Self::gdp_port)，超时 5 s）。
    pub async fn gdp(&self) -> Result<gdp::Client> {
        let addr = SocketAddr::new(self.client().addr().ip(), self.gdp_port().await?);
        gdp::Client::connect(addr).await
    }

    /// 启动设备：`call /system/commands/start`。
    pub async fn start(&self) -> Result<()> {
        self.command("start").await
    }

    /// 停止设备：`call /system/commands/stop`。
    pub async fn stop(&self) -> Result<()> {
        self.command("stop").await
    }

    /// 运行状态：`read /system` 的 `runState`。
    pub async fn running_state(&self) -> Result<RunState> {
        Ok(match self.field::<i64>("/system", "/runState").await? {
            0 => RunState::Ready,
            1 => RunState::Running,
            2 => RunState::Conflict,
            other => RunState::Other(other),
        })
    }

    /// 开启或关闭快速编辑：`update /system {"quickEditEnabled": enabled}`。快速编辑下修改配置不会对已有的扫描
    /// 数据重新计算。
    pub async fn set_quick_edit(&self, enabled: bool) -> Result<()> {
        let patch = Map::from([("quickEditEnabled".to_owned(), Value::Bool(enabled))]);
        let update = self.client().update("/system", Value::Map(patch));
        update.timeout(TIMEOUT).await?;
        Ok(())
    }

    /// 快速编辑是否开启：`read /system` 的 `quickEditEnabled`。
    pub async fn quick_edit_enabled(&self) -> Result<bool> {
        self.field("/system", "/quickEditEnabled").await
    }

    /// GDP 端口：`read /controls/gocator` 的 `serverPort`。不在 `u16` 内时报 `Payload`。
    pub async fn gdp_port(&self) -> Result<u16> {
        self.field("/controls/gocator", "/serverPort").await
    }

    /// 序列号为 `serial` 的传感器的资源路径，找不到时为 `None`。
    ///
    /// 逐层读取 `/scan/engines`、各引擎的 `scanners`、各扫描器的 `sensors` 与每个传感器，比较字符串
    /// `serialNumber`；共 O(传感器数) 次往返。
    pub async fn sensor_path(&self, serial: &str) -> Result<Option<String>> {
        for engine in self.items("/scan/engines").await? {
            for scanner in self.items(&format!("{engine}/scanners")).await? {
                for sensor in self.items(&format!("{scanner}/sensors")).await? {
                    if self.read(&sensor).await?["serialNumber"].as_str() == Some(serial) {
                        return Ok(Some(sensor));
                    }
                }
            }
        }
        Ok(None)
    }

    /// `call /system/commands/<name>`。
    async fn command(&self, name: &str) -> Result<()> {
        let path = format!("/system/commands/{name}");
        let call = self.client().call(&path, Value::object());
        call.timeout(TIMEOUT).await?;
        Ok(())
    }

    /// 读 `path`（超时 15 s），返回载荷。
    async fn read(&self, path: &str) -> Result<Value> {
        Ok(self.client().read(path).timeout(TIMEOUT).await?.payload)
    }

    /// 读 `path`，把载荷中 `pointer` 处的字段反序列化为 `T`；字段缺失或无法反序列化（类型不对、整数越界）时报
    /// `Payload`。
    async fn field<T: DeserializeOwned>(&self, path: &str, pointer: &str) -> Result<T> {
        let value = match self.read(path).await?.pointer(pointer) {
            Some(value) => T::deserialize(value).map_err(|e| e.to_string()),
            None => Err("missing".to_owned()),
        };
        value.map_err(|reason| Error::Payload {
            path: path.to_owned(),
            field: pointer.to_owned(),
            reason,
        })
    }

    /// 集合 `path` 各条目的资源路径：载荷 `_embedded.item` 中每个条目的 `_links.self.href`。`item` 是数组，只有
    /// 一个条目时也可能是单个对象；缺失即零个条目，缺少 href 的条目跳过。
    async fn items(&self, path: &str) -> Result<Vec<String>> {
        let payload = self.read(path).await?;
        let items = match &payload["_embedded"]["item"] {
            Value::Array(items) => items.as_slice(),
            item => slice::from_ref(item),
        };
        let paths = items
            .iter()
            .filter_map(|item| item.pointer("/_links/self/href")?.as_str());
        Ok(paths.map(str::to_owned).collect())
    }
}

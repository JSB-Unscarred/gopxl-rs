# gopxl

[English](README.en.md)

LMI GoPxL（Gocator 3D 传感器平台）客户端 SDK 的 Rust 实现（非官方），可替代官方的 C++ GoPxLSdk 与
.NET GoPxLSdkNet。本 crate 直接实现线上协议，不链接厂商库。

## 版本

| 项 | 版本 | 说明 |
| --- | --- | --- |
| 目标服务端 | GoPxL 1.6 | 传感器固件或 GoPxL PC 应用 |
| 协议 | REST API 9.0.0 | 控制通道的协议版本 |
| 对照的官方 SDK | 8.6.38.2 | 随 GoPxL 1.6 发布的 GoPxL SDK 的版本号 |

## 环境

- Rust 1.87 或更新版本；不依赖 C 库，构建不需要安装 GoPxL SDK。
- 连接层基于 tokio，I/O 都是 `async fn`，由调用方提供运行时（示例用 `#[tokio::main]`）。
- 目标平台：Windows、Linux 与 macOS。测试在 `x86_64-pc-windows-msvc` 上运行；`x86_64-unknown-linux-gnu`、
  `aarch64-unknown-linux-gnu`、`aarch64-apple-darwin`、`x86_64-apple-darwin` 只经 `cargo check` 验证。

## 示例

`examples/` 对应官方 SDK 的示例。设备地址取自环境变量 `GOPXL_IP`（`IP` 或 `IP:端口`，端口默认 3600）；未设置时
先发现，使用唯一一台可连接（未被另一台 PC 控制）的实例，找不到或找到多台时报错：

```bash
GOPXL_IP=192.168.1.10 cargo run --example receive_measurement
```

| SDK 示例 | Rust 示例 |
| --- | --- |
| `Discover` | `discover` |
| `ConfigureSensor`、`ConfigureTool`、`AlignSensor`、`MultiSensorLayout` | `configure_sensor`、`configure_tool`、`align_sensor`、`multi_sensor_layout` |
| `ReceiveMeasurement`、`ReceiveString`、`ReceiveAsync` | `receive_measurement`、`receive_string`、`receive_async` |
| `ReceiveProfile`、`ReceiveSurface`、`MultilayerOutputs` | `receive_profile`、`receive_surface`、`multilayer_outputs` |
| `ReceiveImage`、`Receive2dImage`、`Acquire2dImage` | `receive_image`、`receive_2d_image`、`acquire_2d_image` |
| `ReceiveMetrics` | `receive_metrics` |
| `SaveJob`、`BackupRestore`、`ReplayData`、`SystemUpgrade` | `save_job`、`backup_restore`、`replay_data`、`system_upgrade` |
| `ResourceApi` 下的 `*V2` 示例（用 `GoResource` 重写的同名示例） | 不提供，见接口表的 `GoResource` 一行 |

## 已实现的接口

左列是官方 SDK（8.6.38.2）的公共接口，C++ 与 .NET 的同名接口归入同一行；说明列只写本 crate 的行为。连接层与
`System` 的方法都是 `async fn`，表中的签名省略 `async` 与 `.await`。

| SDK 接口 | Rust 接口 | 说明 |
| --- | --- | --- |
| `GoJson::GoJson()` | `Value::object() -> Value` | `Value::default()` 是 `Nil` |
| `GoJson::GoJson(const std::string&)`、`GoJson::ParseString` | `str::parse::<Value>()`（`FromStr`，`Err = serde_json::Error`） | 解析 JSON 文本，浮点数正确舍入；整数文本 `-0` 为 `Float(-0.0)` |
| `GoJson::ToString` | `impl Display for Value` | 紧凑 JSON，`{:#}` 为缩进格式；`Bin` 输出为 `"<bin N bytes>"` |
| `GoJson::ToBinary` | `value::msgpack::encode(&Value, &mut Vec<u8>) -> Result<(), EncodeError>` | 编码规则见下方“数据类型与协议”；长度超过 `u32::MAX` 时报错 |
| `GoJson::ParseMsgPack` | `value::msgpack::decode(&Bytes) -> Result<Value, DecodeError>` | `Bin` 是输入的零拷贝切片；嵌套上限 128 层 |
| `GoJson::Get<T>`、`At` | `Value::pointer(&self, &str) -> Option<&Value>`；`Index<&str>`、`Index<usize>`（缺失时为 `&Value::Nil`）；`as_bool`、`as_i64`、`as_u64`、`as_f64`、`as_str`、`as_array`、`as_map`；任意类型经 `T::deserialize(&value)`（`&Value` 实现 `serde::Deserializer`） | 读取不修改文档；整数访问器不截断浮点数，`as_u64` 不回绕负数；反序列化时整数越界报错，`&str`、`&[u8]` 借用不复制 |
| `GoJson::GetBinary` | `Value::as_bytes(&self) -> Option<&Bytes>` | 不复制 |
| `GoJson::Set`、`Replace` | `Value::set(&mut self, &str, impl Into<Value>) -> Result<(), PointerError>` | 只自动创建对象；数组用已有下标或 `-` 追加；出错时文档不变 |
| `GoJson::Remove` | `Value::remove(&mut self, &str) -> Option<Value>` | 数组元素前移 |
| `GoJson::Merge` | `Value::merge_patch(&mut self, &Value)` | RFC 7396 |
| `GoJson::Contains`、`HasKey`、`Is*`、`Size`、`Empty`、`Begin`、`End`、`Find` | `pointer(..).is_some()`、`is_nil()`、`matches!`、`as_array()` / `as_map()` 的长度与迭代器 |  |
| `GoJson(const GoJson&)`、`operator=`、`operator==`、`operator<<` | `Clone`、赋值 `Value::from(..)`、`PartialEq`、`Display` | 深拷贝；每个数只有一种表示，所以 `PartialEq` 直接 derive |
| `GoJson::Add`、`Copy`、`Move`、`Patch`、`Flatten`、`Unflatten`、`GetHandle` | 不提供 | 用 `set` / `remove` 组合 |
| `GoRequest::GoRequest(method, uri, content, args)` | `control::Request::new(Method, impl Into<String>)`、`Request::with_payload(Method, impl Into<String>, impl Into<Value>) -> Request`，`args` 字段另行设置 | `payload`、`args` 默认为 `{}`（线上 `0x80`）；路径原样发送 |
| `GoRequest::Method`、`Uri`、`Content`、`Arguments` | `Request` 的 `method`、`path`、`payload`、`args` 字段 |  |
| `GoRequest::ToByteArray` | `Request::encode(&self) -> Result<Vec<u8>, EncodeError>` | 返回含 carrier 帧头的整帧；长度超过 `u32::MAX` 时报错 |
| `GoRequest::Id`（.NET 的 `RequestId`） | 不提供 | 线上没有请求 id |
| .NET 的 `IGoCtrlChannel` 及其三个委托、`GoRequest(string, string)`、`ToJsonArray`、`Dispose`、`GetHashCode` | 不提供 | 方法名用 `Method` 枚举；线上只用 MessagePack；`Dispose` 即 drop |
| `GoRequestMethod::ToString` | `Method::as_str` | 另有 `ListSub`、`ClearSub`、`ListStream`；拼写与服务端精确一致（`unSub`、`cancelStream`） |
| `GoResponse::Type`、`GoResponseType::FromString`；`GoCtrlChannelV1` 的读帧 | `control::Inbound::decode(Bytes) -> Result<Inbound, control::DecodeError>` | 未知 `type` 为 `Inbound::Other`；服务端从不产生的帧报错，连接随之断开 |
| `GoResponse::Status`、`Path`、`Payload`（`GoRequestResponse`） | `control::Response` 的 `status`、`path`、`payload` 字段 | 缺少 `status` 是坏帧；`path` 缺失为空串，`payload` 缺失为 `Nil` |
| `GoNotificationResponse::NotificationType`；`GoNotificationType::FromString` | `control::Notification` 的 `event` 字段（`EventType`） | 未知字符串为 `EventType::Other` |
| `GoStreamResponse::StreamIdentifier`、`StreamStatus` | `control::StreamMessage` 的 `stream_id`、`state`（`StreamState`）字段 |  |
| `GoResponse::Raw` | 不提供 | 类型化的字段已包含全部内容 |
| `kStatus_Name` | `control::Status::name`、`is_ok`；`impl Display for Status` | 返回手册中的名字（`"notFound"`） |
| `GoUri::UrlEncode`、`UrlDecode` | `control::url_encode(&str) -> String`、`control::url_decode(&str) -> Vec<u8>` | 不提供 `spaceAsPlus`；解码结果可能不是 UTF-8，所以返回字节 |
| `GoRestClient::Connect` | `control::Connection::connect(SocketAddr) -> Result<Connection>` | 超时 1 s；设置 `TCP_NODELAY`、keepalive（空闲 30 s 后每 10 s 探测）与 10 s 写超时；端口 0 报 `InvalidArgument` |
| `GoRestClient::Disconnect` | `drop(connection)` | 挂起的请求以 `Disconnected(Closed)` 失败；shutdown 并中止读任务，从不阻塞 |
| `GoRestClient::IsConnected` | `control::Client::is_connected() -> bool` | 连接断开后为 `false`；`Connection::client()` 取得句柄，clone 可移到别的任务，不让连接存活 |
| `GoRestClient::Read`、`Update`、`Create`、`Delete`、`Call` | `Client::read(&str)`、`update(&str, impl Into<Value>)`、`create(&str, impl Into<Value>)`、`delete(&str)`、`call(&str, impl Into<Value>)`，均返回 `Transaction` | 第二个参数是线上的 `payload`；`args` 经 `Client::send` 设置；写出失败或超时即断开连接 |
| — | `Client::send(Request) -> Transaction` | 任意方法与 `args`，`listSub`、`clearSub`、`listStream` 也经它发送；`stream`、`cancelStream` 报 `InvalidArgument`，流见 `open_stream` |
| `GoTransaction::GetResponse`、`CheckResponse` | `Transaction::timeout(Duration) -> Transaction`；`transaction.await` 得到 `Result<Response>`（`impl IntoFuture`） | `.await` 时才写出请求，每个请求一次装箱分配；默认 3 s 只覆盖等待应答；`status` 不是 OK 时为 `Error::Request`；超时为 `Error::Timeout`，迟到的应答被丢弃，连接照常可用；丢弃 `Transaction` 则什么也不发 |
| `GoTransaction::GetRequest`、`GetResponseFuture` | 不提供 | 请求在调用方手里；方法与路径出现在错误里 |
| `GoRestClient::Sub`、`UnSub`、`SetSubHandler` | `Client::subscribe(&str) -> Result<Subscription>`；`Subscription::recv() -> Result<Notice>`、`try_recv() -> Result<Option<Notice>>`；`unsubscribe()` 等 `unSub` 写出，drop 则交给一个 task | 调用方拉取，限时用 `tokio::time::timeout`：每个订阅一个队列（1024 条，满了丢最老的并产出 `Notice::Lagged`，读任务从不等待）；只收到服务端按该表达式会投递的通知；同一表达式的订阅共享服务端订阅，最后一个注销时写出 `unSub`，不等应答；`sub` 失败或超时时同样注销 |
| `GoRestClient::AddNotificationListener`、`RemoveNotificationListener`、`ReplaceListenerCallback`、`ClearAllListeners` | 不提供 | 在自己的任务里对 `Subscription` 循环 `recv`，drop 即移除 |
| `GoRestClient::StartStream`、`StopStream`、`SetStreamHandler` | `Client::open_stream(&str, impl Into<Value>) -> Result<StreamHandle>`；`StreamHandle::recv(&mut self) -> Result<StreamMessage>`、`try_recv()`；drop 即停止 | 每个流一条连接，等待应答 5 s，取消息限时用 `tokio::time::timeout`；`status` 不是 OK 时为 `Error::Request`；应答前到达的数据排在最前；结束消息（`Complete` / `Abort`）照常取出；应答之后的多余响应忽略；关闭连接即停止，从不发 `cancelStream`；本地缓冲 4 条，满时暂停读取，服务端随之放慢 |
| `GoRestClient::SetDisconnectHandler`、`SetReadErrorHandler` | 不提供 | 断开后 `is_connected` 为假，之后每个请求、订阅与流都返回 `Disconnected(原因)` |
| — | `Client::transfer(Request, Duration) -> Result<Response>` | 文件传输（归档、恢复、升级、作业与回放数据）用的临时连接，不阻塞主连接；超时是连续收不到字节的时长；下载的 `Bin` 引用响应帧 |
| `GoSystem::GoSystem(address, port)`、`SetAddress`、`SetControlPort`、`Connect` | `System::connect(SocketAddr) -> Result<System>` | 构造即连接，断开后请求以 `Disconnected` 失败；端口 0 报 `InvalidArgument` |
| `GoSystem::Disconnect`、`~GoSystem`（.NET 的 `Dispose`） | `drop(system)` | 同 `GoRestClient::Disconnect` |
| `GoSystem::Client` | `System::client() -> &Client` | `IsConnected` 经它调用 `is_connected` |
| `GoSystem::Address`、`ControlPort` | `Client::addr() -> SocketAddr` |  |
| `GoSystem::Start`、`Stop` | `System::start()`、`stop() -> Result<()>` | `call /system/commands/start` / `stop`，超时 15 s |
| `GoSystem::RunningState` | `System::running_state() -> Result<RunState>` | 读 `/system` 的 `runState`，超时 15 s；表外的值为 `RunState::Other` |
| `GoSystem::EnableQuickEdit`、`DisableQuickEdit`、`QuickEditEnabled` | `System::set_quick_edit(bool) -> Result<()>`、`quick_edit_enabled() -> Result<bool>` | `update` / `read /system` 的 `quickEditEnabled`，超时 15 s |
| `GoSystem::GdpPort` | `System::gdp_port() -> Result<u16>` | 读 `/controls/gocator` 的 `serverPort`，超时 15 s；不在 `u16` 内时报 `Error::Payload` |
| — | `System::gdp() -> Result<gdp::Client>` | 连接 GDP 服务端：地址同主连接，端口取 `gdp_port`，超时 5 s |
| `GoSystem::SensorPath` | `System::sensor_path(&str) -> Result<Option<String>>` | 逐层读取引擎、扫描器、传感器并比较字符串 `serialNumber`；找不到时为 `None` |
| `ApiVersion`、`ReleaseVersion` | `API_VERSION`（`"9.0.0"`）、`RELEASE_VERSION`（`"1.6"`） |  |
| `BuildVersion`、`BuildVersionNumber`、`GO_PXL_SDK_*` 版本数字常量（.NET 的 `Sdk*Constants`） | 不提供 | crate 版本由 Cargo 给出 |
| `GoGdpClient::Connect`、`Close`（.NET 的 `Dispose`） | `gdp::Client::connect(SocketAddr) -> Result<gdp::Client>`；drop | 超时 5 s；读任务逐条解码；从不写 socket |
| `GoGdpClient::ReceiveDataSync`、`DataSet`、`ReceiveDataAsync` | `gdp::Client::receive(&mut self, Duration) -> Result<Vec<Message>, RecvError>` | 按 `cas.is_last_msg` 组装数据集；整个调用共用一个截止时间；区分 `Timeout` 与 `Incomplete`，已收到的消息保留到下一次；异步接收即在自己的任务里循环；本地只缓冲 4 条，不读时暂停读取，服务端随之放慢；消息头或 CAS 坏掉的消息丢弃 |
| `GoGdpClient::ClearData` | `gdp::Client::clear_data(&mut self) -> Result<()>` | 重连，丢弃积压的数据与未完成的数据集 |
| `GoGdpClient::IsConnected`、`IpAddress`、`Port`；`GoDataSet::Sender`、`SetSender` | 不提供 | 断开后 `receive` 返回 `RecvError::Disconnected`；地址由调用方给出；数据集由调用 `receive` 的 `gdp::Client` 返回，来源已知 |
| `GoDataSet::GdpMsgAt`、`Count`、`Clear`、`Add` | `Vec<gdp::Message>` 的下标、长度与方法 |  |
| `GoDiscoveryClient::BlockingDiscover`、`InstanceList` | `discovery::discover(Duration) -> io::Result<Vec<Instance>>`、`discover_with_classic(Duration)`（另发现 Gocator 6.x 经典设备） | 每个启用的 IPv4 网卡（含 169.254.x.x）各发一次，单个网卡失败不影响其他网卡；在 0、300、1000 ms 重发；按（地址，Web 端口）去重；GoPxL 实例在前；每次调用都从空列表开始 |
| `GoDiscoveryClient::GoPxLInstanceList`、`ClassicInstanceList`、`Instance`、`GoPxLInstance`、`ClassicInstance` | 按 `Instance::classic`、`address`、`web_port`、`serial_number` 筛选 `discover` 的结果 |  |
| `GoRestClient::Sub` 表达式的匹配规则 | `control::SubscriptionExpr::new(&str) -> Result<SubscriptionExpr, SubscriptionExprError>`、`delivers(&EventType, &str) -> bool`、`text()` | 按服务端的规则：`*` 跨越 `/`，`/a/*` 也匹配 `/a`，`embeddedUpdated` 匹配祖先；按字节匹配，`.` 不匹配 `\r`、`\n`；拒绝正则元字符 `\| ( ) [ ] { } ^ \` 与 NUL，生成的正则无法编译时同样报错 |
| `GoSchemaValidator::SchemaForPath` | `schema::schema_for_path(&Value, &str) -> Option<&Value>` | 路径不在 schema 中时为 `None`；路径与 `Value::pointer` 同一语法（`/` 是键 `""`）；`type` 为可空数组时同样导航 |
| `GoSchemaValidator::Validate` | `schema::validate(&Value, &Value) -> Vec<String>` | 每条是被违反的关键字与界限（`maximum 10`），空表即通过；`binary` 要求 `Bin`，支持可空类型数组，`enum` 的整数精确比较，空 `enum` 不约束，长度按字符计；`type: "null"` 只接受 `Nil` |
| `GoResource`、`GoResourceManager`、`GoUpdateScope`；`GoSystem::Resource`、`ResourceManager` | 不提供 | 用 `Client` 的 `read`、`update`、`create`、`delete`、`call` 与 `subscribe`；子项的路径在读结果的 `_embedded.item[]._links.self.href`，命令与动作的路径是 `<路径>/commands/<名字>`、`<路径>/actions/<名字>`；写入前的校验用 `schema::validate` |
| `GO_PXL_SDK_DEFAULT_CONTROL_PORT`、`GO_PXL_SDK_DEFAULT_GDP_SERVER_PORT`、`GO_PXL_SDK_DEFAULT_TCP_TIMEOUT_MILLISECONDS` | `control::DEFAULT_PORT`、`gdp::DEFAULT_PORT`；建立 TCP 连接的 1 s 超时（`Connection::connect`、开流与文件传输） | 3600、3601、1000 ms |
| `GO_PXL_SDK_DEFAULT_WEB_PORT`、`GO_PXL_SDK_MILLISECONDS_TO_MICROSECONDS_CONVERSION`、发现的 `MAX_MESSAGE_SIZE` 等常量；`GoNotificationType::ToString`、`GoResponseType::ToString`；`Byte`、`ByteArray`、`SerialNum`、`ResourcePath` 别名 | 不提供 | 协议不用 web 端口（实例的见 `Instance::web_port`）；超时用 `Duration`；枚举有 `Debug`；别名即 `u8`、`Vec<u8>`、`String` |
| `GoGdpMsg::Deserialize`；`GoGdpClient` 的消息分派 | `gdp::decode_message(Bytes) -> Result<Message, gdp::DecodeError>` | 每条消息都解析 CAS；CAS 之后坏掉时为 `Body::Invalid` |
| — | `gdp::decode_all(Bytes) -> Result<Vec<Message>, gdp::DecodeError>` | 解码控制通道 `/dataSources` 流的 `bin` |
| `GoGdpMsg::Type` | `gdp::Message` 的 `ty`、`body`（`Body`）字段 |  |
| `GoGdpMsg::DataSourceId`、`StampSourceId`、`SpaceType`、`HasTransform`、`Transform`、`HasBoundingBox`、`BoundingBox`、`ArrayedCount`、`ArrayedIndex`、`ArrayedRank`、`ArrayedDims`、`DataSetId`、`IsLastMsg`、`GdpId` | `gdp::Cas` 的字段 | 变换与包围盒是 `Option`；`gdp_id` 在旧服务端的短 CAS 或 0xFFFF 时为 `None`；`ArrayedRank` 即 `array_dims.len()`，旧服务端的 CAS 不含维度时 `array_dims` 为 `[array_count]` |
| `GoGdpNull::ErrorStatus` | `Body::Null(Status)` |  |
| `GoGdpStamp` 的 getter | `gdp::Stamp` 的字段 | `Timestamp` 为 `timestamp` |
| `GoGdpProfileBase`、`GoGdpProfileUniform`、`GoGdpProfilePointCloud` 的 getter | `gdp::ProfileAttrs`、`UniformProfile`、`ProfilePointCloud` 的字段 | `Resolution` / `Offset` 拆成 `x_scale`、`z_offset` 等；`Width`、`IntensityWidth` 即点数组与强度的长度；点是 `Vec`，强度是帧的切片 |
| `GoGdpSurfaceBase`、`GoGdpSurfaceUniform`、`GoGdpSurfacePointCloud` 的 getter | `gdp::SurfaceAttrs`、`UniformSurface`、`SurfacePointCloud` 的字段；`SurfaceAttrs::intensity_row_size` |  |
| `GoGdpImage` 的 getter | `gdp::Image` 的字段；`Image::row_size` | `ColumnBased` 为 `transposed`；1.3 的 scale / offset 是 `Option`，剩余字节不足时不读取 |
| `GoGdpSpots` 的 getter | `gdp::Spots` 的字段 | `PointCount` 即 `spots.len()` |
| `GoGdpMesh` 的 getter（`ChannelType(i)` 等按下标） | `gdp::Mesh` 的字段，`channels[i]`（`MeshChannel`） | 通道数据按 ID 解码为 `MeshData`，`AllocatedChannelDataCount` 即其长度；先确认字节够再分配 |
| `GoGdpMeasurement`、`GoGdpString` 的 getter | `gdp::Measurement`、`gdp::Text` 的字段 | 标签位置是 `Option`；字符串保留内嵌 NUL |
| `GoGdpRendering::GetGraphics`；`GoGraphics::*Count`、`*At` | `Body::Rendering(Rendering)` 中各图元的 `Vec` | 计数按 `u16` 读取；未知区域类型为 `Region::Unknown` 并跳过；标签另读出 1.5 的对齐与颜色 |
| `GoGdpFeaturePoint`、`GoGdpFeatureLine`、`GoGdpFeaturePlane`、`GoGdpFeatureCircle` 的 getter | `gdp::PointFeature`、`LineFeature`、`PlaneFeature`、`CircleFeature` 的字段 |  |
| `GoGdpPixelFormat::PixelBits`、`IsNative`、`ToString` | `gdp::PixelFormat::bits`、`is_legacy`、`name` | `PixelBytes` 不提供，即 `bits() / 8` |
| `GoPxLDiscoveryProto::Broadcast` 发出的报文 | `discovery::encode_discover() -> [u8; 24]` |  |
| `GoPxLDiscoveryProto::ParseReply`、`GoDiscoveryClient::ParseReply` | `discovery::parse_announce(&[u8]) -> Result<Instance, discovery::DecodeError>` | 只解析收到的字节；字段缺失、类型不对或无法解析时取默认值 |
| `ClassicDiscoveryProto::BroadcastGetIP`、`SendGetInfo` 发出的报文 | `discovery::classic::encode_get_ip() -> [u8; 32]`、`encode_get_info(u32) -> [u8; 32]` |  |
| `ClassicDiscoveryProto::ParseClassicGetIPReply`、`ParseClassicGetInfoReply` | `discovery::classic::parse_reply(&[u8]) -> Result<Reply, discovery::DecodeError>` | 纯解析，按 `MsgId` 分派：`Reply::Ip`（序列号与经典实例）或 `Reply::Info`（版本与端口）；按序列号去重、合并由 `discover_with_classic` 完成 |
| `GoPxLDiscoveryProto` / `ClassicDiscoveryProto` 的 `ConstructReceiver`、`ConstructSender`、`Instance`、`GoPxlInstances` / `ClassicInstances` | 不提供 | `discover` 内部的 socket 与结果列表 |
| `GoInstance::Get*`、`Set*` | `discovery::Instance` 的字段 | 地址是 `Option<Ipv4Addr>`；`serial_number`、`hmi_status` 是 `Option`；另有 `classic`、`truncated` |
| — | `Instance::control_addr` | 控制通道地址；经典设备、被另一台 PC 控制或未报告端口的实例为 `None` |

## 数据类型与协议

| SDK 定义或协议 | Rust 定义 | 说明 |
| --- | --- | --- |
| `GoJson`；.NET 的 `JObject` | `Value`：`Nil`、`Bool`、`Int(i64)`、`UInt(u64)`、`Float(f64)`、`Str`、`Bin(Bytes)`、`Array`、`Map`；实现 `serde::Serialize` / `Deserialize`，`&Value` 实现 `serde::Deserializer` | 值语义，`Clone` 是深拷贝；能放进 `i64` 的整数一律是 `Int`，`UInt` 只用于更大的值；float32 解码时拓宽为 `f64`；`Nil` 对应 serde 的 unit / `None`，`Bin` 对应字节 |
| `GoJson` 的对象 | `Map = BTreeMap<String, Value>` | 键按字节序 |
| `GoJson` 的二进制值 | `Value::Bin(Bytes)` | `From<Vec<u8>>` 得到 `Bin` |
| `GoJsonPointer` | `&str` | RFC 6901；缺少前导 `/` 时补上 |
| `GoJsonIterator` | `as_array()` / `as_map()` 返回的切片与 `BTreeMap` 的迭代器 |  |
| `GoJsonError` | `PointerError`、`value::msgpack::DecodeError`、`value::msgpack::EncodeError`、`serde_json::Error`、`serde::de::value::Error`（`T::deserialize(&value)`） | 读取返回 `Option`，不报错 |
| 控制通道消息体（carrier 类型 0xB000，MessagePack） | `value::msgpack` | 编码用最短整数格式、浮点数一律 float64、键按字节序；解码接受任意整数宽度与键序，ext 当作 `Bin` |
| 长度前缀帧：carrier 帧、GDP 消息 | `frame::FrameReader`、`frame::FrameError`；`control::HEADER_LEN`（14）、`gdp::HEADER_LEN`（6） | 小端 `u32` 长度包含自身；先校验长度再分配，大于 8 KiB 的帧按长度精确分配 |
| carrier 帧（控制通道的帧格式：长度、类型、状态与消息体） | `Request::encode`、`Inbound::decode` | 客户端只收发类型 0xB000（MessagePack）：服务端按请求的格式回复；不检查 `CarrierStatus` |
| `GoRequestMethod::Method` | `control::Method` |  |
| `GoResponseType` | `control::Inbound`：`Response`、`Notification`、`Stream`、`Other` |  |
| `GoNotificationType` | `control::EventType` | 含 `Other(String)` |
| 流状态字符串（`streaming` / `complete` / `abort`） | `control::StreamState` | 含 `Other(String)` |
| `kStatus`（.NET 的 `GoStatus`） | `control::Status(i32)` 与全部常量（含 −975 `OVERHEAT`） | 表外的值原样保留 |
| `GoCtrlChannel::ReadErrorType` | `frame::FrameError`、`control::DecodeError` |  |
| `SetDisconnectHandler` 通知的断开 | `DisconnectReason`：`Closed`、`Eof`、`Read`、`Write`、`Decode` | 所有挂起的请求以同一个 `Arc` 原因失败；流连接与 GDP 连接的断开也用它表示 |
| `GoChannelError`、`GoRequestError`（.NET 的 `GoChannelException`、`GoRequestException`） | `Error`：`Connect`、`Timeout`、`Disconnected`、`Request(Box<RequestError>)`、`Payload`、`InvalidArgument`；`RequestError` 携带方法、路径与完整的 `Response` | `Display` 带第一条 `payload.errors` 的说明；`status` 为 OK 时 `payload.errors` 不升级为错误；`Payload` 是 `System` 要读取的字段缺失或无法反序列化，`reason` 是 `"missing"` 或 serde 的说明 |
| `GoSystem::State` | `RunState`：`Ready`、`Running`、`Conflict`、`Other(i64)` | 0、1、2 与表外的值 |
| `GoTransaction` | `control::Transaction` |  |
| `GoNotificationHandler`、`NotificationCallback` 收到的通知 | `control::Notice`：`Event(Arc<Notification>)`、`Lagged(u64)` | 一条通知投递给多个订阅时共享；`Lagged` 是在此之前丢掉的条数 |
| `GoStreamHandler` 收到的 `GoStreamResponse` | `control::StreamMessage`（`StreamHandle::recv` 取出） | 结束消息照常取出：`state` 为 `Complete` / `Abort`，`status` 为结束原因；`/dataSources` 的数据可能紧跟在结束消息之后 |
| `GoDataSet` | `Vec<gdp::Message>` | 以 `is_last_msg` 的消息结束 |
| `ReceiveDataSync` 的超时与不完整 | `gdp::RecvError`：`Timeout`、`Incomplete { messages }`、`Disconnected` |  |
| 服务端的订阅表达式 | `control::SubscriptionExpr`、`control::SubscriptionExprError` | 规则见 `SubscriptionExpr` 的文档，正则由 regex-lite 编译 |
| `_schema`（基于 JSON Schema Draft 2019-09 的方言） | `Value` | 注解（`unit`、`visibility`、`extendedType` …）直接读取 |
| `GoGdpMsg`；`MessageType` | `gdp::Message`；`gdp::Body` 的变体 | 未知类型为 `Body::Unknown(Bytes)`；`GoGdpSignal` 即 `Body::Signal` |
| `CommonAttributes` | `gdp::Cas` | 每条 GDP 消息的公共属性段（CAS） |
| `GoGdpTransform`、`GoGdpBoundingBox` | `Option<[f32; 12]>`、`Option<[f32; 6]>` | 线上顺序，保留 `f32` |
| `kArray1<k16s>`、`kArray2<k16s>`、`kPoint16s`、`kPoint3d16s`（.NET 的 `GoPoint16s`、`GoPoint3d16s`）的数组 | `Vec<i16>`、`Vec<[i16; 2]>`、`Vec<[i16; 3]>` | 行主序；无效值为 `i16::MIN` |
| `kPoint3d32f`、`kPoint3d64f`、`kPoint64f`（.NET 的 `GoPoint3d32f`、`GoPoint3d64f`、`GoPoint64f`） | `[f32; 3]`、`[f64; 3]`、`[f64; 2]` | 图形、特征、网格与图像的坐标；轮廓与表面的分辨率、偏移拆成 `x_scale`、`z_offset` 等字段 |
| `kArray1<k8u>`、`kArray2<k8u>`（强度、图像像素） | `Bytes` | 帧的零拷贝切片 |
| `GoGdpPixelFormat::FormatType` | `gdp::PixelFormat(i32)` 与全部常量 | BayerXX16 用 GenICam PFNC 值 0x0110002E 起；位数由 `bits()` 读出 |
| `kCfa`（.NET 的 `GoCfa`） | `Image::color_filter: i32` | 0 无、1–4 拜耳 |
| `GdpSpot` | `gdp::Spot` |  |
| `MeshMsgChannel`、`Channel_ID`、`Channel_Type`、`Channel_State`、`GoFacet32u` | `gdp::MeshChannel`（`id`、`ty`、`state` 原样保留为整数）、`gdp::MeshData`（面为 `[u32; 3]`） |  |
| `GoGraphics` 的 `GoPointSet`、`GoLineSet`、`GoRegion`、`GoPlane`、`GoRay`、`GoLabel`、`GoPosition` | `gdp::PointSet`、`LineSet`、`Region`、`Plane`、`Ray`、`Label`、`Position` |  |
| 以 `k64F_NULL` 表示的缺失字段 | `Option` |  |
| `GoInstance` | `discovery::Instance` |  |
| 发现报文（`DiscoveryBroadcastHeader`、`DiscoveryServerHeader`、`ClassicDiscoveryGetIPCommand`、`ClassicDiscoveryGetIPReply`、`ClassicDiscoveryGetInfoReply`）与 Announce 的 JSON | `discovery` 的编解码函数、`Instance` 字段与 `classic::Reply` | 整数小端；经典回复中的 IPv4 地址按网络字节序 |
| 发现报文的解析错误 | `discovery::DecodeError` | `Command` 表示收到的是客户端命令（含自己的回环） |

## 许可

MIT。本项目参考了 LMI GoPxL SDK、kApi 与 nlohmann/json 的行为（均为 MIT），不含 GoApi 的代码。

LMI、Gocator 与 GoPxL 是 LMI Technologies 的商标；本项目与 LMI Technologies 无关联，也未获其认可。

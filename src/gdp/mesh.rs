//! 网格（类型 18）：67 字节的属性段之后是 channelCount 个通道，每个通道是 26 字节的段加段外的数据。

use bytes::{Buf, Bytes};

use super::{DecodeError, array, read_bool, read_items, read_vec, section, take, triple};

/// 网格（类型 18）。
#[derive(Clone, Debug, PartialEq)]
pub struct Mesh {
    /// 是否有数据。
    pub has_data: bool,
    /// 系统通道数（目前为 6）。
    pub system_channel_count: u32,
    /// 用户通道数的上限（目前为 5）。
    pub max_user_channel_count: u32,
    /// 用户通道数。
    pub user_channel_count: u32,
    /// 偏移 x、y、z。
    pub offset: [f64; 3],
    /// 范围 x、y、z。
    pub range: [f64; 3],
    /// 通道，按线上顺序；下标不等于通道 ID。
    pub channels: Vec<MeshChannel>,
}

/// 网格的一个通道。
#[derive(Clone, Debug, PartialEq)]
pub struct MeshChannel {
    /// 通道 ID：0 顶点、1 面、2 面法向、3 顶点法向、4 顶点纹理、5 顶点曲率，≥ 6 为用户通道。
    pub id: u32,
    /// 通道类型（0 无效、1 顶点 … 6 顶点曲率），原样保留。
    pub ty: u32,
    /// 通道状态，原样保留；取值的编号尚未确定（0 Error … 5 Full，或手册中的 −1..4）。
    pub state: i32,
    /// 标志。
    pub flag: u32,
    /// 已使用的元素数。
    pub used: u32,
    /// 通道数据：已分配的 allocateCount 个元素（不是 `used` 个）。
    pub data: MeshData,
}

/// 通道数据，元素类型由通道 ID 决定，不看通道类型。
#[derive(Clone, Debug, PartialEq)]
pub enum MeshData {
    /// ID 0、2、3：`f32` 的 x、y、z。
    Points(Vec<[f32; 3]>),
    /// ID 1：三个顶点下标。
    Facets(Vec<[u32; 3]>),
    /// ID 5：每顶点一个 `f32`。
    Curvature(Vec<f32>),
    /// ID 4（纹理）与用户通道：字节，帧的零拷贝切片。
    Bytes(Bytes),
}

impl Mesh {
    /// 读取属性段与各通道。
    pub(super) fn decode(buf: &mut Bytes) -> Result<Self, DecodeError> {
        let s = &mut section(buf, 2)?;
        let has_data = read_bool(s)?;
        let system_channel_count = s.try_get_u32_le()?;
        let max_user_channel_count = s.try_get_u32_le()?;
        let user_channel_count = s.try_get_u32_le()?;
        let channel_count = s.try_get_u32_le()?;
        Ok(Self {
            has_data,
            system_channel_count,
            max_user_channel_count,
            user_channel_count,
            offset: array(s, Bytes::try_get_f64_le)?,
            range: array(s, Bytes::try_get_f64_le)?,
            channels: read_items(buf, channel_count, MeshChannel::decode)?,
        })
    }
}

impl MeshChannel {
    /// 读取通道段与段外的 allocateCount 个元素。`read_vec` / `take` 先确认字节够再分配，巨大的 allocateCount
    /// 只得到 `Truncated`。
    fn decode(buf: &mut Bytes) -> Result<Self, DecodeError> {
        let s = &mut section(buf, 2)?;
        let id = s.try_get_u32_le()?;
        let ty = s.try_get_u32_le()?;
        let state = s.try_get_i32_le()?;
        let flag = s.try_get_u32_le()?;
        let allocated = s.try_get_u32_le()? as usize;
        let used = s.try_get_u32_le()?;
        let data = match id {
            0 | 2 | 3 => {
                MeshData::Points(read_vec(buf, allocated, |b| triple(b, f32::from_le_bytes))?)
            }
            1 => MeshData::Facets(read_vec(buf, allocated, |b| triple(b, u32::from_le_bytes))?),
            5 => MeshData::Curvature(read_vec(buf, allocated, f32::from_le_bytes)?),
            _ => MeshData::Bytes(take(buf, allocated)?),
        };
        Ok(Self {
            id,
            ty,
            state,
            flag,
            used,
            data,
        })
    }
}

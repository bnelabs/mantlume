//! Bounded NetCDF-4 / HDF5 variable and coordinate extraction with chunking, filter,
//! scale/offset, and NoData mask provenance.

use crate::{Result, digest, receipt, source};
use flate2::read::ZlibDecoder;
use serde_json::{Map, Value, json};
use std::{collections::BTreeMap, io::Read, path::Path};

pub(super) fn is_hdf5(bytes: &[u8]) -> bool {
    find_superblock(bytes).is_some()
}

fn find_superblock(bytes: &[u8]) -> Option<usize> {
    const MAGIC: &[u8; 8] = b"\x89HDF\r\n\x1a\n";
    let mut off = 0usize;
    while off + 8 <= bytes.len() && off <= 4096 {
        if &bytes[off..off + 8] == MAGIC {
            return Some(off);
        }
        off = if off == 0 { 512 } else { off * 2 };
    }
    None
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
    offset_size: u8,
    length_size: u8,
    base_addr: usize,
}

impl<'a> Reader<'a> {
    fn new(
        bytes: &'a [u8],
        pos: usize,
        offset_size: u8,
        length_size: u8,
        base_addr: usize,
    ) -> Self {
        Self {
            bytes,
            pos,
            offset_size,
            length_size,
            base_addr,
        }
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(len)
            .ok_or("HDF5 byte offset overflow.")?;
        let slice = self
            .bytes
            .get(self.pos..end)
            .ok_or("Truncated HDF5 record.")?;
        self.pos = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into()?))
    }

    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into()?))
    }

    fn uint_n(&mut self, n: u8) -> Result<u64> {
        let slice = self.take(usize::from(n))?;
        let mut buf = [0u8; 8];
        if usize::from(n) > 8 {
            return Err("Unsupported HDF5 integer width.".into());
        }
        buf[..usize::from(n)].copy_from_slice(slice);
        Ok(u64::from_le_bytes(buf))
    }

    fn offset(&mut self) -> Result<Option<usize>> {
        let raw = self.uint_n(self.offset_size)?;
        let undef = match self.offset_size {
            2 => 0xFFFF,
            4 => 0xFFFF_FFFF,
            8 => u64::MAX,
            _ => return Err("Unsupported HDF5 offset size.".into()),
        };
        if raw == undef {
            Ok(None)
        } else {
            let addr = usize::try_from(raw)
                .ok()
                .and_then(|v| v.checked_add(self.base_addr))
                .ok_or("HDF5 address overflow.")?;
            Ok(Some(addr))
        }
    }

    fn length(&mut self) -> Result<usize> {
        let raw = self.uint_n(self.length_size)?;
        Ok(usize::try_from(raw)?)
    }
}

#[derive(Clone, Debug)]
enum Datatype {
    Int {
        size: usize,
        signed: bool,
        big_endian: bool,
    },
    Float {
        size: usize,
        big_endian: bool,
    },
    String {
        size: usize,
    },
    Opaque {
        size: usize,
    },
}

impl Datatype {
    fn size(&self) -> usize {
        match *self {
            Self::Int { size, .. }
            | Self::Float { size, .. }
            | Self::String { size }
            | Self::Opaque { size } => size,
        }
    }

    fn name(&self) -> &'static str {
        match *self {
            Self::Int {
                size: 1,
                signed: true,
                ..
            } => "int8",
            Self::Int {
                size: 1,
                signed: false,
                ..
            } => "uint8",
            Self::Int {
                size: 2,
                signed: true,
                ..
            } => "int16",
            Self::Int {
                size: 2,
                signed: false,
                ..
            } => "uint16",
            Self::Int {
                size: 4,
                signed: true,
                ..
            } => "int32",
            Self::Int {
                size: 4,
                signed: false,
                ..
            } => "uint32",
            Self::Int {
                size: 8,
                signed: true,
                ..
            } => "int64",
            Self::Int {
                size: 8,
                signed: false,
                ..
            } => "uint64",
            Self::Float { size: 4, .. } => "float32",
            Self::Float { size: 8, .. } => "float64",
            Self::String { .. } => "string",
            _ => "opaque",
        }
    }

    fn decode_value(&self, raw: &[u8]) -> Result<Value> {
        match *self {
            Self::Int {
                size,
                signed,
                big_endian,
            } => {
                if raw.len() < size {
                    return Err("Truncated HDF5 integer value.".into());
                }
                let s = &raw[..size];
                let v = match (size, signed, big_endian) {
                    (1, true, _) => json!(s[0] as i8),
                    (1, false, _) => json!(s[0]),
                    (2, true, false) => json!(i16::from_le_bytes(s.try_into()?)),
                    (2, true, true) => json!(i16::from_be_bytes(s.try_into()?)),
                    (2, false, false) => json!(u16::from_le_bytes(s.try_into()?)),
                    (2, false, true) => json!(u16::from_be_bytes(s.try_into()?)),
                    (4, true, false) => json!(i32::from_le_bytes(s.try_into()?)),
                    (4, true, true) => json!(i32::from_be_bytes(s.try_into()?)),
                    (4, false, false) => json!(u32::from_le_bytes(s.try_into()?)),
                    (4, false, true) => json!(u32::from_be_bytes(s.try_into()?)),
                    (8, true, false) => json!(i64::from_le_bytes(s.try_into()?)),
                    (8, true, true) => json!(i64::from_be_bytes(s.try_into()?)),
                    (8, false, false) => json!(u64::from_le_bytes(s.try_into()?)),
                    (8, false, true) => json!(u64::from_be_bytes(s.try_into()?)),
                    _ => return Err("Unsupported HDF5 integer width.".into()),
                };
                Ok(v)
            }
            Self::Float { size, big_endian } => {
                if raw.len() < size {
                    return Err("Truncated HDF5 float value.".into());
                }
                let s = &raw[..size];
                let val = match (size, big_endian) {
                    (4, false) => f64::from(f32::from_le_bytes(s.try_into()?)),
                    (4, true) => f64::from(f32::from_be_bytes(s.try_into()?)),
                    (8, false) => f64::from_le_bytes(s.try_into()?),
                    (8, true) => f64::from_be_bytes(s.try_into()?),
                    _ => return Err("Unsupported HDF5 float width.".into()),
                };
                if val.is_finite() {
                    Ok(json!(val))
                } else {
                    Ok(json!({"status": "nonfinite", "raw_bytes": s}))
                }
            }
            Self::String { size } => {
                let slice = &raw[..size.min(raw.len())];
                let trimmed = slice.split(|&b| b == 0).next().unwrap_or(slice);
                Ok(json!(String::from_utf8_lossy(trimmed).into_owned()))
            }
            Self::Opaque { size } => Ok(json!(&raw[..size.min(raw.len())])),
        }
    }
}

fn parse_datatype(bytes: &[u8]) -> Result<Datatype> {
    if bytes.len() < 8 {
        return Err("Truncated HDF5 datatype message.".into());
    }
    let class = bytes[0] & 0x0F;
    let size = u32::from_le_bytes(bytes[4..8].try_into()?) as usize;
    if size == 0 || size > 65536 {
        return Err("Invalid HDF5 datatype size.".into());
    }
    match class {
        0 => Ok(Datatype::Int {
            size,
            signed: (bytes[1] & 0x08) != 0,
            big_endian: (bytes[1] & 0x01) != 0,
        }),
        1 => Ok(Datatype::Float {
            size,
            big_endian: (bytes[1] & 0x01) != 0,
        }),
        3 => Ok(Datatype::String { size }),
        _ => Ok(Datatype::Opaque { size }),
    }
}

fn parse_dataspace(bytes: &[u8], length_size: u8) -> Result<Vec<usize>> {
    if bytes.len() < 4 {
        return Err("Truncated HDF5 dataspace message.".into());
    }
    let version = bytes[0];
    let rank = usize::from(bytes[1]);
    if rank > 32 {
        return Err("HDF5 dataspace rank exceeds 32.".into());
    }
    let mut r = Reader::new(
        bytes,
        if version == 1 { 8 } else { 4 },
        length_size,
        length_size,
        0,
    );
    let mut dims = Vec::with_capacity(rank);
    for _ in 0..rank {
        dims.push(r.length()?);
    }
    Ok(dims)
}

#[derive(Clone, Debug)]
struct Filter {
    id: u16,
    name: String,
    client_data: Vec<u32>,
}

fn parse_filter_pipeline(bytes: &[u8]) -> Result<Vec<Filter>> {
    if bytes.len() < 2 {
        return Err("Truncated HDF5 filter pipeline message.".into());
    }
    let version = bytes[0];
    let count = usize::from(bytes[1]);
    let mut r = Reader::new(bytes, if version == 1 { 8 } else { 2 }, 8, 8, 0);
    let mut filters = Vec::with_capacity(count);
    for _ in 0..count {
        let id = r.u16()?;
        let name_len = if version == 1 || id >= 256 {
            usize::from(r.u16()?)
        } else {
            0
        };
        let _flags = r.u16()?;
        let num_cd = usize::from(r.u16()?);
        let name = if name_len > 0 {
            let padded = if version == 1 {
                name_len.next_multiple_of(8)
            } else {
                name_len
            };
            let raw = r.take(padded)?;
            String::from_utf8_lossy(raw[..name_len].split(|&b| b == 0).next().unwrap_or(raw))
                .into_owned()
        } else {
            match id {
                1 => "deflate".into(),
                2 => "shuffle".into(),
                3 => "fletcher32".into(),
                _ => format!("filter-{id}"),
            }
        };
        let mut client_data = Vec::with_capacity(num_cd);
        for _ in 0..num_cd {
            client_data.push(r.u32()?);
        }
        if version == 1 && (num_cd % 2 == 1) {
            r.u32()?;
        }
        filters.push(Filter {
            id,
            name,
            client_data,
        });
    }
    Ok(filters)
}

#[derive(Clone, Debug)]
enum DataLayout {
    Compact(Vec<u8>),
    Contiguous {
        address: Option<usize>,
        size: usize,
    },
    ChunkedV3 {
        chunk_dims: Vec<usize>,
        btree_addr: Option<usize>,
    },
    ChunkedV4 {
        chunk_dims: Vec<usize>,
        index_type: u8,
        addr: Option<usize>,
        single_filtered_size: Option<usize>,
        single_filter_mask: u32,
    },
}

fn parse_data_layout(
    bytes: &[u8],
    offset_size: u8,
    length_size: u8,
    base_addr: usize,
) -> Result<DataLayout> {
    let mut r = Reader::new(bytes, 0, offset_size, length_size, base_addr);
    let version = r.u8()?;
    let class = r.u8()?;
    match (version, class) {
        (3 | 4, 0) => {
            let size = usize::from(r.u16()?);
            let data = r.take(size)?.to_vec();
            Ok(DataLayout::Compact(data))
        }
        (3 | 4, 1) => {
            let address = r.offset()?;
            let size = r.length()?;
            Ok(DataLayout::Contiguous { address, size })
        }
        (3, 2) => {
            let dimensionality = usize::from(r.u8()?);
            let btree_addr = r.offset()?;
            let mut chunk_dims = Vec::with_capacity(dimensionality);
            for _ in 0..dimensionality {
                chunk_dims.push(r.u32()? as usize);
            }
            Ok(DataLayout::ChunkedV3 {
                chunk_dims,
                btree_addr,
            })
        }
        (4, 2) => {
            let _flags = r.u8()?;
            let dimensionality = usize::from(r.u8()?);
            let dim_enc_bytes = r.u8()?;
            let mut chunk_dims = Vec::with_capacity(dimensionality);
            for _ in 0..dimensionality {
                chunk_dims.push(usize::try_from(r.uint_n(dim_enc_bytes)?)?);
            }
            let index_type = r.u8()?;
            let mut single_filtered_size = None;
            let mut single_filter_mask = 0u32;
            if index_type == 1
                && r.pos + usize::from(length_size) + 4 + usize::from(offset_size) <= bytes.len()
            {
                // Single Chunk with filtered metadata when filters are active or present
                let rem = bytes.len() - r.pos;
                if rem >= usize::from(length_size) + 4 + usize::from(offset_size) {
                    single_filtered_size = Some(r.length()?);
                    single_filter_mask = r.u32()?;
                }
            }
            let addr = r.offset()?;
            Ok(DataLayout::ChunkedV4 {
                chunk_dims,
                index_type,
                addr,
                single_filtered_size,
                single_filter_mask,
            })
        }
        _ => Err(format!("Unsupported HDF5 data layout v{version} class {class}.").into()),
    }
}

fn parse_attribute(bytes: &[u8], offset_size: u8, length_size: u8) -> Result<(String, Value)> {
    let mut r = Reader::new(bytes, 0, offset_size, length_size, 0);
    let version = r.u8()?;
    let _flags = r.u8()?;
    let name_size = usize::from(r.u16()?);
    let dt_size = usize::from(r.u16()?);
    let ds_size = usize::from(r.u16()?);
    if version == 3 {
        let _encoding = r.u8()?;
    }
    let pad8 = |n: usize| {
        if version == 1 {
            n.next_multiple_of(8)
        } else {
            n
        }
    };
    let name_raw = r.take(pad8(name_size))?;
    let name = String::from_utf8_lossy(
        name_raw[..name_size]
            .split(|&b| b == 0)
            .next()
            .unwrap_or(name_raw),
    )
    .into_owned();
    let dt_bytes = r.take(pad8(dt_size))?;
    let ds_bytes = r.take(pad8(ds_size))?;
    let dtype = parse_datatype(dt_bytes)?;
    let dims = parse_dataspace(ds_bytes, length_size)?;
    let count: usize = dims
        .iter()
        .copied()
        .product::<usize>()
        .max(if dims.is_empty() { 1 } else { 0 });
    let data_bytes = r.take(bytes.len().saturating_sub(r.pos))?;
    let val = if matches!(dtype, Datatype::String { .. }) && (dims.is_empty() || count == 1) {
        dtype.decode_value(data_bytes)?
    } else if dims.is_empty() || count == 1 {
        if data_bytes.len() >= dtype.size() {
            dtype.decode_value(data_bytes)?
        } else {
            Value::Null
        }
    } else {
        let mut items = Vec::with_capacity(count.min(256));
        let elem = dtype.size();
        for i in 0..count.min(256) {
            if (i + 1) * elem <= data_bytes.len() {
                items.push(dtype.decode_value(&data_bytes[i * elem..])?);
            }
        }
        Value::Array(items)
    };
    Ok((name, val))
}

#[derive(Default)]
struct ObjectHeader {
    dims: Option<Vec<usize>>,
    datatype: Option<Datatype>,
    layout: Option<DataLayout>,
    filters: Vec<Filter>,
    attributes: BTreeMap<String, Value>,
    symbol_table: Option<(usize, usize)>,
    links: Vec<(String, usize)>,
}

fn parse_link_message(
    bytes: &[u8],
    offset_size: u8,
    base_addr: usize,
) -> Result<Option<(String, usize)>> {
    let mut r = Reader::new(bytes, 0, offset_size, offset_size, base_addr);
    let version = r.u8()?;
    if version != 1 {
        return Ok(None);
    }
    let flags = r.u8()?;
    if (flags & 0x04) != 0 {
        r.take(8)?; // creation order
    }
    let link_type = if (flags & 0x08) != 0 { r.u8()? } else { 0 };
    if (flags & 0x10) != 0 {
        r.u8()?; // charset
    }
    let name_len_bytes = 1u8 << (flags & 0x03);
    let name_len = usize::try_from(r.uint_n(name_len_bytes)?)?;
    let name = String::from_utf8_lossy(r.take(name_len)?).into_owned();
    if link_type == 0
        && let Some(addr) = r.offset()?
    {
        return Ok(Some((name, addr)));
    }
    Ok(None)
}

fn parse_object_header(
    bytes: &[u8],
    addr: usize,
    offset_size: u8,
    length_size: u8,
    base_addr: usize,
) -> Result<ObjectHeader> {
    let mut obj = ObjectHeader::default();
    let mut chunks = vec![(addr, None::<usize>, false)];
    let mut visited = 0usize;

    while let Some((chunk_addr, chunk_len, is_continuation)) = chunks.pop() {
        visited += 1;
        if visited > 64 {
            return Err("HDF5 object header continuation limit exceeded.".into());
        }
        let mut r = Reader::new(bytes, chunk_addr, offset_size, length_size, base_addr);
        if bytes.get(chunk_addr..chunk_addr + 4) == Some(b"OHDR")
            || (is_continuation && bytes.get(chunk_addr..chunk_addr + 4) == Some(b"OCHK"))
        {
            r.take(4)?;
            let ohdr_flags = if is_continuation {
                0
            } else {
                let version = r.u8()?;
                if version != 2 {
                    return Err("Unsupported HDF5 object header v2 version.".into());
                }
                let flags = r.u8()?;
                if (flags & 0x20) != 0 {
                    r.take(16)?;
                }
                if (flags & 0x10) != 0 {
                    r.take(4)?;
                }
                flags
            };
            let chunk_size = if is_continuation {
                chunk_len
                    .ok_or("Missing HDF5 OHDR continuation size.")?
                    .saturating_sub(8)
            } else {
                let size_bytes = 1u8 << (ohdr_flags & 0x03);
                usize::try_from(r.uint_n(size_bytes)?)?
            };
            let creation_order_present = !is_continuation && (ohdr_flags & 0x04) != 0;
            let end = r.pos.checked_add(chunk_size).ok_or("OHDR size overflow.")?;
            while r.pos + 4 <= end {
                let msg_type = r.u8()?;
                let msg_size = usize::from(r.u16()?);
                let _msg_flags = r.u8()?;
                if creation_order_present {
                    r.take(2)?;
                }
                if r.pos + msg_size > end {
                    break;
                }
                let payload = r.take(msg_size)?;
                if msg_type == 0x0010 {
                    let mut cr = Reader::new(payload, 0, offset_size, length_size, base_addr);
                    if let Some(next_addr) = cr.offset()? {
                        let next_len = cr.length()?;
                        chunks.push((next_addr, Some(next_len), true));
                    }
                } else {
                    apply_message(
                        &mut obj,
                        u16::from(msg_type),
                        payload,
                        offset_size,
                        length_size,
                        base_addr,
                    )?;
                }
            }
        } else {
            // Object header v1
            let mut end = chunk_addr;
            if !is_continuation {
                let version = r.u8()?;
                if version != 1 {
                    return Err(format!("Unsupported HDF5 object header version {version}.").into());
                }
                r.u8()?; // reserved
                let _num_msgs = r.u16()?;
                let _ref_count = r.u32()?;
                let hdr_bytes = r.u32()? as usize;
                r.take(4)?; // reserved/alignment to 16 bytes
                end = r
                    .pos
                    .checked_add(hdr_bytes)
                    .ok_or("HDF5 v1 OH size overflow.")?;
            } else {
                end = end
                    .checked_add(chunk_len.ok_or("Missing v1 continuation size.")?)
                    .ok_or("HDF5 v1 cont overflow.")?;
            }
            while r.pos + 8 <= end {
                let msg_type = r.u16()?;
                let msg_size = usize::from(r.u16()?);
                let _msg_flags = r.u8()?;
                r.take(3)?;
                if r.pos + msg_size > end {
                    break;
                }
                let payload = r.take(msg_size)?;
                if msg_type == 0x0010 {
                    let mut cr = Reader::new(payload, 0, offset_size, length_size, base_addr);
                    if let Some(next_addr) = cr.offset()? {
                        let next_len = cr.length()?;
                        chunks.push((next_addr, Some(next_len), true));
                    }
                } else {
                    apply_message(
                        &mut obj,
                        msg_type,
                        payload,
                        offset_size,
                        length_size,
                        base_addr,
                    )?;
                }
            }
        }
    }
    Ok(obj)
}

fn apply_message(
    obj: &mut ObjectHeader,
    msg_type: u16,
    payload: &[u8],
    offset_size: u8,
    length_size: u8,
    base_addr: usize,
) -> Result<()> {
    match msg_type {
        0x0001 => obj.dims = Some(parse_dataspace(payload, length_size)?),
        0x0003 => obj.datatype = Some(parse_datatype(payload)?),
        0x0006 => {
            if let Some(link) = parse_link_message(payload, offset_size, base_addr)? {
                obj.links.push(link);
            }
        }
        0x0008 => {
            obj.layout = Some(parse_data_layout(
                payload,
                offset_size,
                length_size,
                base_addr,
            )?)
        }
        0x000B => obj.filters = parse_filter_pipeline(payload)?,
        0x000C => {
            let (name, val) = parse_attribute(payload, offset_size, length_size)?;
            obj.attributes.insert(name, val);
        }
        0x0011 => {
            let mut r = Reader::new(payload, 0, offset_size, length_size, base_addr);
            if let (Some(bt), Some(lh)) = (r.offset()?, r.offset()?) {
                obj.symbol_table = Some((bt, lh));
            }
        }
        _ => {}
    }
    Ok(())
}

fn read_symbol_table_links(
    bytes: &[u8],
    btree_addr: usize,
    heap_addr: usize,
    offset_size: u8,
    length_size: u8,
    base_addr: usize,
) -> Result<Vec<(String, usize)>> {
    let mut hr = Reader::new(bytes, heap_addr, offset_size, length_size, base_addr);
    if hr.take(4)? != b"HEAP" {
        return Err("Invalid HDF5 local heap signature.".into());
    }
    hr.take(4)?; // version + reserved
    let _data_seg_size = hr.length()?;
    let _free_offset = hr.length()?;
    let heap_data_addr = hr
        .offset()?
        .ok_or("Missing HDF5 local heap data address.")?;

    let mut links = Vec::new();
    let mut stack = vec![btree_addr];
    let mut guard = 0usize;
    while let Some(node_addr) = stack.pop() {
        guard += 1;
        if guard > 4096 {
            return Err("HDF5 group B-tree traversal exceeded limit.".into());
        }
        let mut r = Reader::new(bytes, node_addr, offset_size, length_size, base_addr);
        if r.take(4)? != b"TREE" {
            return Err("Invalid HDF5 B-tree signature.".into());
        }
        let node_type = r.u8()?;
        let level = r.u8()?;
        let entries = usize::from(r.u16()?);
        let _left = r.offset()?;
        let _right = r.offset()?;
        if node_type != 0 {
            continue;
        }
        for _ in 0..entries {
            let _key = r.length()?;
            let child = r.offset()?;
            if let Some(child_addr) = child {
                if level == 0 {
                    let mut sr =
                        Reader::new(bytes, child_addr, offset_size, length_size, base_addr);
                    if sr.take(4)? != b"SNOD" {
                        return Err("Invalid HDF5 SNOD signature.".into());
                    }
                    sr.take(2)?;
                    let num_symbols = usize::from(sr.u16()?);
                    for _ in 0..num_symbols {
                        let name_off = sr.length()?;
                        let obj_addr = sr.offset()?;
                        let _cache_type = sr.u32()?;
                        let _reserved = sr.u32()?;
                        sr.take(16)?; // scratch pad
                        if let Some(addr) = obj_addr {
                            let mut nr = Reader::new(
                                bytes,
                                heap_data_addr + name_off,
                                offset_size,
                                length_size,
                                base_addr,
                            );
                            let mut name_bytes = Vec::new();
                            while let Ok(b) = nr.u8() {
                                if b == 0 || name_bytes.len() > 512 {
                                    break;
                                }
                                name_bytes.push(b);
                            }
                            links.push((String::from_utf8_lossy(&name_bytes).into_owned(), addr));
                        }
                    }
                } else {
                    stack.push(child_addr);
                }
            }
        }
    }
    Ok(links)
}

fn group_links(
    bytes: &[u8],
    obj: &ObjectHeader,
    offset_size: u8,
    length_size: u8,
    base_addr: usize,
) -> Result<Vec<(String, usize)>> {
    let mut out = obj.links.clone();
    if let Some((bt, lh)) = obj.symbol_table {
        out.extend(read_symbol_table_links(
            bytes,
            bt,
            lh,
            offset_size,
            length_size,
            base_addr,
        )?);
    }
    Ok(out)
}

fn fletcher32_check(data_and_sum: &[u8]) -> Result<&[u8]> {
    if data_and_sum.len() < 4 {
        return Err("Truncated Fletcher-32 filtered HDF5 chunk.".into());
    }
    let payload_len = data_and_sum.len() - 4;
    let payload = &data_and_sum[..payload_len];
    let expected = u32::from_le_bytes(data_and_sum[payload_len..].try_into()?);
    let mut sum1: u32 = 0;
    let mut sum2: u32 = 0;
    let mut i = 0;
    while i < payload.len() {
        let lo = u32::from(payload[i]);
        let hi = if i + 1 < payload.len() {
            u32::from(payload[i + 1])
        } else {
            0
        };
        let word = (hi << 8) | lo;
        sum1 = (sum1 + word) % 65535;
        sum2 = (sum2 + sum1) % 65535;
        i += 2;
    }
    let computed = (sum2 << 16) | sum1;
    if computed != expected {
        return Err("HDF5 chunk Fletcher-32 checksum mismatch.".into());
    }
    Ok(payload)
}

fn unshuffle(data: &[u8], element_size: usize) -> Result<Vec<u8>> {
    if element_size <= 1 {
        return Ok(data.to_vec());
    }
    let count = data.len() / element_size;
    if count * element_size != data.len() {
        return Err("HDF5 shuffled chunk size is not a multiple of element size.".into());
    }
    let mut out = vec![0u8; data.len()];
    for i in 0..count {
        for j in 0..element_size {
            out[i * element_size + j] = data[j * count + i];
        }
    }
    Ok(out)
}

fn apply_reverse_filters(raw: &[u8], filters: &[Filter], filter_mask: u32) -> Result<Vec<u8>> {
    let mut buf = raw.to_vec();
    for (idx, filter) in filters.iter().enumerate().rev() {
        if (filter_mask & (1u32 << idx)) != 0 {
            continue;
        }
        match filter.id {
            1 => {
                let decoder = ZlibDecoder::new(buf.as_slice());
                let mut decoded = Vec::new();
                decoder.take(64 * 1024 * 1024).read_to_end(&mut decoded)?;
                buf = decoded;
            }
            2 => {
                let elem_size = filter.client_data.first().copied().unwrap_or(1) as usize;
                buf = unshuffle(&buf, elem_size)?;
            }
            3 => {
                buf = fletcher32_check(&buf)?.to_vec();
            }
            other => {
                return Err(
                    format!("Unsupported HDF5 filter id {other} ({}).", filter.name).into(),
                );
            }
        }
    }
    Ok(buf)
}

type ChunkEntry = (Vec<usize>, usize, usize, u32);

fn read_btree_v1_chunks(
    bytes: &[u8],
    btree_addr: usize,
    rank: usize,
    offset_size: u8,
    length_size: u8,
    base_addr: usize,
) -> Result<Vec<ChunkEntry>> {
    let mut chunks = Vec::new();
    let mut stack = vec![btree_addr];
    let mut guard = 0usize;
    while let Some(addr) = stack.pop() {
        guard += 1;
        if guard > 4096 {
            return Err("HDF5 chunk B-tree traversal exceeded limit.".into());
        }
        let mut r = Reader::new(bytes, addr, offset_size, length_size, base_addr);
        if r.take(4)? != b"TREE" {
            return Err("Invalid HDF5 chunk B-tree signature.".into());
        }
        let node_type = r.u8()?;
        let level = r.u8()?;
        let entries = usize::from(r.u16()?);
        let _left = r.offset()?;
        let _right = r.offset()?;
        if node_type != 1 {
            continue;
        }
        for _ in 0..entries {
            let chunk_bytes = r.u32()? as usize;
            let filter_mask = r.u32()?;
            let mut coords = Vec::with_capacity(rank);
            for _ in 0..=rank {
                coords.push(r.u32()? as usize);
            }
            coords.truncate(rank);
            if let Some(child) = r.offset()? {
                if level == 0 {
                    chunks.push((coords, child, chunk_bytes, filter_mask));
                } else {
                    stack.push(child);
                }
            }
        }
    }
    Ok(chunks)
}

fn read_dataset_bytes(
    bytes: &[u8],
    obj: &ObjectHeader,
    dims: &[usize],
    elem_size: usize,
    offset_size: u8,
    length_size: u8,
    base_addr: usize,
) -> Result<(Vec<u8>, Value)> {
    let total_elems: usize = dims
        .iter()
        .copied()
        .product::<usize>()
        .max(if dims.is_empty() { 1 } else { 0 });
    let total_bytes = total_elems
        .checked_mul(elem_size)
        .ok_or("HDF5 dataset byte count overflow.")?;
    let layout = obj
        .layout
        .as_ref()
        .ok_or("HDF5 dataset has no Data Layout message.")?;
    let filter_names: Vec<&str> = obj.filters.iter().map(|f| f.name.as_str()).collect();
    match layout {
        DataLayout::Compact(inline) => Ok((
            inline.clone(),
            json!({"layout": "compact", "chunk_shape": Value::Null, "filters": filter_names}),
        )),
        DataLayout::Contiguous { address, size } => {
            let Some(addr) = address else {
                return Ok((
                    vec![0u8; total_bytes],
                    json!({"layout": "contiguous", "chunk_shape": Value::Null, "filters": filter_names}),
                ));
            };
            let end = addr
                .checked_add(*size)
                .ok_or("Contiguous offset overflow.")?;
            let raw = bytes
                .get(*addr..end)
                .ok_or("Truncated HDF5 contiguous dataset.")?;
            Ok((
                raw.to_vec(),
                json!({"layout": "contiguous", "chunk_shape": Value::Null, "filters": filter_names}),
            ))
        }
        DataLayout::ChunkedV3 {
            chunk_dims,
            btree_addr,
        } => {
            let rank = dims.len();
            let cdims = &chunk_dims[..rank.min(chunk_dims.len())];
            let chunk_elems: usize = cdims.iter().copied().product::<usize>().max(1);
            let mut out = vec![0u8; total_bytes];
            if let Some(addr) = *btree_addr {
                let chunks =
                    read_btree_v1_chunks(bytes, addr, rank, offset_size, length_size, base_addr)?;
                for (origin, caddr, csize, mask) in chunks {
                    let cend = caddr
                        .checked_add(csize)
                        .ok_or("HDF5 chunk offset overflow.")?;
                    let raw_chunk = bytes.get(caddr..cend).ok_or("Truncated HDF5 chunk.")?;
                    let decoded = apply_reverse_filters(raw_chunk, &obj.filters, mask)?;
                    scatter_chunk(
                        &decoded,
                        &mut out,
                        dims,
                        cdims,
                        &origin,
                        chunk_elems,
                        elem_size,
                    )?;
                }
            }
            Ok((
                out,
                json!({"layout": "chunked-v3", "chunk_shape": cdims, "filters": filter_names}),
            ))
        }
        DataLayout::ChunkedV4 {
            chunk_dims,
            index_type,
            addr,
            single_filtered_size,
            single_filter_mask,
        } => {
            let rank = dims.len();
            let cdims = &chunk_dims[..rank.min(chunk_dims.len())];
            let chunk_elems: usize = cdims.iter().copied().product::<usize>().max(1);
            let mut out = vec![0u8; total_bytes];
            if *index_type == 1 {
                if let Some(caddr) = *addr {
                    let csize = single_filtered_size.unwrap_or(chunk_elems * elem_size);
                    let cend = caddr
                        .checked_add(csize)
                        .ok_or("HDF5 single chunk overflow.")?;
                    let raw_chunk = bytes
                        .get(caddr..cend)
                        .ok_or("Truncated HDF5 single chunk.")?;
                    let decoded =
                        apply_reverse_filters(raw_chunk, &obj.filters, *single_filter_mask)?;
                    let origin = vec![0usize; rank];
                    scatter_chunk(
                        &decoded,
                        &mut out,
                        dims,
                        cdims,
                        &origin,
                        chunk_elems,
                        elem_size,
                    )?;
                }
            } else {
                return Err(format!("Unsupported HDF5 v4 chunk index type {index_type}.").into());
            }
            Ok((
                out,
                json!({"layout": "chunked-v4", "chunk_shape": cdims, "filters": filter_names}),
            ))
        }
    }
}

fn scatter_chunk(
    chunk: &[u8],
    out: &mut [u8],
    dims: &[usize],
    cdims: &[usize],
    origin: &[usize],
    chunk_elems: usize,
    elem_size: usize,
) -> Result<()> {
    if dims.is_empty() {
        let len = elem_size.min(chunk.len()).min(out.len());
        out[..len].copy_from_slice(&chunk[..len]);
        return Ok(());
    }
    let rank = dims.len();
    let mut dst_strides = vec![1usize; rank];
    let mut src_strides = vec![1usize; rank];
    for i in (0..rank.saturating_sub(1)).rev() {
        dst_strides[i] = dst_strides[i + 1] * dims[i + 1];
        src_strides[i] = src_strides[i + 1] * cdims[i + 1];
    }
    for flat_src in 0..chunk_elems {
        let mut rem = flat_src;
        let mut flat_dst = 0usize;
        let mut inside = true;
        for d in 0..rank {
            let local = rem / src_strides[d];
            rem %= src_strides[d];
            let global = origin[d] + local;
            if global >= dims[d] {
                inside = false;
                break;
            }
            flat_dst += global * dst_strides[d];
        }
        if inside {
            let s0 = flat_src * elem_size;
            let d0 = flat_dst * elem_size;
            if s0 + elem_size <= chunk.len() && d0 + elem_size <= out.len() {
                out[d0..d0 + elem_size].copy_from_slice(&chunk[s0..s0 + elem_size]);
            }
        }
    }
    Ok(())
}

fn attr_f64(attrs: &BTreeMap<String, Value>, key: &str) -> Option<f64> {
    attrs.get(key).and_then(Value::as_f64)
}

fn value_as_f64(val: &Value) -> Option<f64> {
    val.as_f64()
}

pub(super) fn extract(path: &Path, target_name: &str, limit: usize) -> Result<Value> {
    if !(1..=100_000).contains(&limit) {
        return Err("Choose a NetCDF value limit from 1 through 100,000.".into());
    }
    let bytes = source(path)?;
    let sb = find_superblock(&bytes).ok_or("Not an HDF5 / NetCDF-4 file.")?;
    let version = bytes[sb + 8];
    let (offset_size, length_size, base_addr, root_addr) = match version {
        0 | 1 => {
            let off_sz = bytes[sb + 13];
            let len_sz = bytes[sb + 14];
            let skip = if version == 1 { 28 } else { 24 };
            let mut r = Reader::new(&bytes, sb + skip, off_sz, len_sz, 0);
            let base = r.offset()?.unwrap_or(0);
            let _free = r.offset()?;
            let _eof = r.offset()?;
            let _drv = r.offset()?;
            let _link_name_off = r.offset()?;
            let root_hdr = r
                .offset()?
                .ok_or("Missing HDF5 root group header address.")?;
            (off_sz, len_sz, base, root_hdr)
        }
        2 | 3 => {
            let off_sz = bytes[sb + 9];
            let len_sz = bytes[sb + 10];
            let mut r = Reader::new(&bytes, sb + 12, off_sz, len_sz, 0);
            let base = r.offset()?.unwrap_or(0);
            let _ext = r.offset()?;
            let _eof = r.offset()?;
            let root_hdr = r
                .offset()?
                .ok_or("Missing HDF5 root group header address.")?;
            (off_sz, len_sz, base, root_hdr)
        }
        _ => return Err(format!("Unsupported HDF5 superblock version {version}.").into()),
    };

    let root_obj = parse_object_header(&bytes, root_addr, offset_size, length_size, base_addr)?;
    let root_links = group_links(&bytes, &root_obj, offset_size, length_size, base_addr)?;

    let parts: Vec<&str> = target_name
        .trim_start_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        return Err("Provide a NetCDF-4 / HDF5 variable name.".into());
    }

    let mut current_links = root_links.clone();
    let mut target_obj = None;
    let mut parent_links = root_links.clone();
    for (idx, part) in parts.iter().enumerate() {
        let Some((_, addr)) = current_links.iter().find(|(n, _)| n == part) else {
            return Err(
                format!("No NetCDF-4 / HDF5 variable or group is named {target_name}.").into(),
            );
        };
        let obj = parse_object_header(&bytes, *addr, offset_size, length_size, base_addr)?;
        if idx + 1 == parts.len() {
            target_obj = Some(obj);
            break;
        }
        parent_links = group_links(&bytes, &obj, offset_size, length_size, base_addr)?;
        current_links = parent_links.clone();
    }
    let obj = target_obj.ok_or("Dataset not resolved.")?;
    let dims = obj.dims.clone().unwrap_or_default();
    let dtype = obj
        .datatype
        .clone()
        .ok_or("HDF5 dataset has no Datatype message.")?;
    let total_values: usize = dims
        .iter()
        .copied()
        .product::<usize>()
        .max(if dims.is_empty() { 1 } else { 0 });
    let (raw_bytes, chunking) = read_dataset_bytes(
        &bytes,
        &obj,
        &dims,
        dtype.size(),
        offset_size,
        length_size,
        base_addr,
    )?;

    let fill_value = obj
        .attributes
        .get("_FillValue")
        .or_else(|| obj.attributes.get("missing_value"))
        .cloned();
    let fill_f64 = fill_value.as_ref().and_then(value_as_f64);
    let scale_factor = attr_f64(&obj.attributes, "scale_factor");
    let add_offset = attr_f64(&obj.attributes, "add_offset");

    let take_count = total_values.min(limit);
    let mut raw_values = Vec::with_capacity(take_count);
    let mut scaled_values = Vec::with_capacity(take_count);
    let mut nodata_mask = Vec::with_capacity(take_count);
    let mut nodata_count = 0usize;

    for i in 0..take_count {
        let start = i * dtype.size();
        let val = dtype.decode_value(&raw_bytes[start..])?;
        let is_nodata = match (val.as_f64(), fill_f64) {
            (None, _) => val.get("status").and_then(Value::as_str) == Some("nonfinite"),
            (Some(v), Some(f)) => (v - f).abs() == 0.0 || (v.is_nan() && f.is_nan()),
            (Some(v), None) => !v.is_finite(),
        };
        if is_nodata {
            nodata_count += 1;
            scaled_values.push(Value::Null);
        } else if let Some(v) = val.as_f64() {
            let scaled = match (scale_factor, add_offset) {
                (Some(s), Some(o)) => v * s + o,
                (Some(s), None) => v * s,
                (None, Some(o)) => v + o,
                (None, None) => v,
            };
            scaled_values.push(json!(scaled));
        } else {
            scaled_values.push(val.clone());
        }
        nodata_mask.push(is_nodata);
        raw_values.push(val);
    }

    // Collect 1D coordinate variables in the same group matching dataset dimension lengths.
    let mut coordinates = Map::new();
    let target_leaf = parts.last().copied().unwrap_or("");
    for (name, addr) in &parent_links {
        if name == target_leaf {
            continue;
        }
        if let Ok(coord_obj) =
            parse_object_header(&bytes, *addr, offset_size, length_size, base_addr)
            && let (Some(cdims), Some(cdtype)) = (&coord_obj.dims, &coord_obj.datatype)
            && cdims.len() == 1
            && dims.contains(&cdims[0])
            && cdims[0] <= 10_000
            && let Ok((cbytes, _)) = read_dataset_bytes(
                &bytes,
                &coord_obj,
                cdims,
                cdtype.size(),
                offset_size,
                length_size,
                base_addr,
            )
        {
            let mut cvals = Vec::with_capacity(cdims[0]);
            for i in 0..cdims[0] {
                cvals.push(cdtype.decode_value(&cbytes[i * cdtype.size()..])?);
            }
            coordinates.insert(
                name.clone(),
                json!({
                    "length": cdims[0],
                    "scalar_type": cdtype.name(),
                    "attributes": coord_obj.attributes,
                    "values": cvals,
                }),
            );
        }
    }

    let var_names: Vec<&str> = parent_links.iter().map(|(n, _)| n.as_str()).collect();
    receipt(
        "netcdf4-hdf5-variable/1",
        &digest(&bytes),
        json!({
            "hdf5_superblock_version": version,
            "selected_variable": target_name,
            "variable_names": var_names,
            "shape": dims,
            "scalar_type": dtype.name(),
            "chunking": chunking,
            "group_attributes": root_obj.attributes,
            "variable_attributes": obj.attributes,
            "scale_factor": scale_factor,
            "add_offset": add_offset,
            "fill_value": fill_value,
            "nodata_mask": nodata_mask,
            "nodata_count": nodata_count,
            "valid_count": take_count - nodata_count,
            "coordinates": coordinates,
            "total_values": total_values,
            "raw_values": raw_values,
            "scaled_values": scaled_values,
            "truncated_at_limit": total_values > take_count,
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::ZlibEncoder};
    use std::io::Write;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_file(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("palikoi-hdf5-{name}-{nanos}.nc"));
        std::fs::write(&path, bytes).unwrap();
        path
    }

    fn ohdr_v2(msgs: &[(u8, &[u8])]) -> Vec<u8> {
        let body_len: usize = msgs.iter().map(|(_, p)| 4 + p.len()).sum();
        let mut out = Vec::with_capacity(12 + body_len);
        out.extend_from_slice(b"OHDR");
        out.push(2); // version 2
        out.push(0x01); // 2-byte chunk size
        out.extend_from_slice(&(body_len as u16).to_le_bytes());
        for (ty, payload) in msgs {
            out.push(*ty);
            out.extend_from_slice(&(payload.len() as u16).to_le_bytes());
            out.push(0); // flags
            out.extend_from_slice(payload);
        }
        out.extend_from_slice(&[0u8; 4]); // checksum placeholder (not validated by reader)
        out
    }

    fn msg_dataspace(dims: &[u64]) -> Vec<u8> {
        let mut m = vec![2, dims.len() as u8, 0, 0];
        for &d in dims {
            m.extend_from_slice(&d.to_le_bytes());
        }
        m
    }

    fn msg_f64_le() -> Vec<u8> {
        // class 1 (float), v1, LE (0x00), size=8, bitfields for IEEE 754 f64
        vec![
            0x11, 0x20, 0x00, 0x00, 8, 0, 0, 0, 0, 0, 64, 0, 11, 52, 0, 0, 0, 0, 0, 0,
        ]
    }

    fn msg_attr_f64(name: &str, val: f64) -> Vec<u8> {
        let dt = msg_f64_le();
        let ds = msg_dataspace(&[]);
        let mut m = Vec::new();
        m.push(3); // version 3
        m.push(0);
        let nb = name.as_bytes();
        m.extend_from_slice(&((nb.len() + 1) as u16).to_le_bytes());
        m.extend_from_slice(&(dt.len() as u16).to_le_bytes());
        m.extend_from_slice(&(ds.len() as u16).to_le_bytes());
        m.push(0);
        m.extend_from_slice(nb);
        m.push(0);
        m.extend_from_slice(&dt);
        m.extend_from_slice(&ds);
        m.extend_from_slice(&val.to_le_bytes());
        m
    }

    fn msg_link(name: &str, addr: u64) -> Vec<u8> {
        let mut m = vec![1, 0]; // version 1, 1-byte name length
        let nb = name.as_bytes();
        m.push(nb.len() as u8);
        m.extend_from_slice(nb);
        m.extend_from_slice(&addr.to_le_bytes());
        m
    }

    fn fletcher32(data: &[u8]) -> u32 {
        let mut sum1: u32 = 0;
        let mut sum2: u32 = 0;
        let mut i = 0;
        while i < data.len() {
            let lo = u32::from(data[i]);
            let hi = if i + 1 < data.len() {
                u32::from(data[i + 1])
            } else {
                0
            };
            sum1 = (sum1 + ((hi << 8) | lo)) % 65535;
            sum2 = (sum2 + sum1) % 65535;
            i += 2;
        }
        (sum2 << 16) | sum1
    }

    #[test]
    fn extracts_contiguous_and_filtered_chunked_netcdf4_with_coords_and_nodata() {
        // Build an HDF5 superblock v2 file containing:
        // - coordinate variable "lat" [10.0, 20.0] (contiguous)
        // - variable "temp" [2] (chunked v4 single-chunk, shuffle + deflate + fletcher32)
        //   with _FillValue = -9999.0, scale_factor = 0.1, add_offset = 273.15
        let mut file = vec![0u8; 48]; // superblock v2 header = 48 bytes
        file[..8].copy_from_slice(b"\x89HDF\r\n\x1a\n");
        file[8] = 2; // version 2
        file[9] = 8; // offset size
        file[10] = 8; // length size
        file[11] = 0; // consistency flags
        file[12..20].copy_from_slice(&0u64.to_le_bytes()); // base_addr
        file[20..28].copy_from_slice(&u64::MAX.to_le_bytes()); // ext
        // eof & root_addr filled after layout

        // 1) "lat" contiguous data
        let lat_data_addr = file.len() as u64;
        file.extend_from_slice(&10.0_f64.to_le_bytes());
        file.extend_from_slice(&20.0_f64.to_le_bytes());
        let mut lat_layout = vec![3, 1];
        lat_layout.extend_from_slice(&lat_data_addr.to_le_bytes());
        lat_layout.extend_from_slice(&16u64.to_le_bytes());
        let lat_ohdr_addr = file.len() as u64;
        let lat_ds = msg_dataspace(&[2]);
        let lat_dt = msg_f64_le();
        file.extend_from_slice(&ohdr_v2(&[
            (0x01, &lat_ds),
            (0x03, &lat_dt),
            (0x08, &lat_layout),
        ]));

        // 2) "temp" chunked v4 single chunk with shuffle (id=2) -> deflate (id=1) -> fletcher32 (id=3)
        let raw_temp: Vec<u8> = [100.0_f64, -9999.0_f64]
            .into_iter()
            .flat_map(f64::to_le_bytes)
            .collect();
        // Forward shuffle for 2 f64 elements (elem_size = 8)
        let mut shuffled = vec![0u8; 16];
        for i in 0..2 {
            for j in 0..8 {
                shuffled[j * 2 + i] = raw_temp[i * 8 + j];
            }
        }
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(&shuffled).unwrap();
        let mut compressed = encoder.finish().unwrap();
        let csum = fletcher32(&compressed);
        compressed.extend_from_slice(&csum.to_le_bytes());

        let temp_chunk_addr = file.len() as u64;
        file.extend_from_slice(&compressed);

        // Filter pipeline v2: standard NetCDF-4 order: shuffle (2, elem=8), deflate (1), fletcher32 (3)
        let mut filt = vec![2, 3]; // version 2, 3 filters
        // shuffle: id=2, flags=0, ncd=1, cd=8
        filt.extend_from_slice(&2u16.to_le_bytes());
        filt.extend_from_slice(&0u16.to_le_bytes());
        filt.extend_from_slice(&1u16.to_le_bytes());
        filt.extend_from_slice(&8u32.to_le_bytes());
        // deflate: id=1, flags=0, ncd=1, cd=6
        filt.extend_from_slice(&1u16.to_le_bytes());
        filt.extend_from_slice(&0u16.to_le_bytes());
        filt.extend_from_slice(&1u16.to_le_bytes());
        filt.extend_from_slice(&6u32.to_le_bytes());
        // fletcher32: id=3, flags=0, ncd=0
        filt.extend_from_slice(&3u16.to_le_bytes());
        filt.extend_from_slice(&0u16.to_le_bytes());
        filt.extend_from_slice(&0u16.to_le_bytes());

        // Layout v4 chunked single chunk
        let mut temp_layout = vec![4, 2, 0, 2, 1]; // v4, chunked, flags=0, rank+1=2, dim_enc=1 byte
        temp_layout.push(2); // chunk dim 0 = 2
        temp_layout.push(8); // elem size = 8
        temp_layout.push(1); // Single Chunk index
        temp_layout.extend_from_slice(&(compressed.len() as u64).to_le_bytes());
        temp_layout.extend_from_slice(&0u32.to_le_bytes()); // filter mask
        temp_layout.extend_from_slice(&temp_chunk_addr.to_le_bytes());

        let temp_ds = msg_dataspace(&[2]);
        let temp_dt = msg_f64_le();
        let a_fill = msg_attr_f64("_FillValue", -9999.0);
        let a_scale = msg_attr_f64("scale_factor", 0.1);
        let a_off = msg_attr_f64("add_offset", 273.15);
        let temp_ohdr_addr = file.len() as u64;
        file.extend_from_slice(&ohdr_v2(&[
            (0x01, &temp_ds),
            (0x03, &temp_dt),
            (0x0B, &filt),
            (0x08, &temp_layout),
            (0x0C, &a_fill),
            (0x0C, &a_scale),
            (0x0C, &a_off),
        ]));

        // 3) Root group header
        let l1 = msg_link("lat", lat_ohdr_addr);
        let l2 = msg_link("temp", temp_ohdr_addr);
        let root_addr = file.len() as u64;
        file.extend_from_slice(&ohdr_v2(&[(0x06, &l1), (0x06, &l2)]));

        let eof = file.len() as u64;
        file[28..36].copy_from_slice(&eof.to_le_bytes());
        file[36..44].copy_from_slice(&root_addr.to_le_bytes());

        let p = temp_file("nc4", &file);
        let res1 = extract(&p, "temp", 100).unwrap();
        let res2 = extract(&p, "temp", 100).unwrap();
        let _ = std::fs::remove_file(&p);

        // Deterministic byte-for-byte replay
        assert_eq!(res1, res2);
        assert_eq!(res1["algorithm"], "netcdf4-hdf5-variable/1");
        let data = &res1["data"];
        assert_eq!(data["shape"], json!([2]));
        assert_eq!(data["nodata_mask"], json!([false, true]));
        assert_eq!(data["nodata_count"], 1);
        assert_eq!(data["valid_count"], 1);
        assert!((data["scaled_values"][0].as_f64().unwrap() - 283.15).abs() < 1e-12);
        assert!(data["scaled_values"][1].is_null());
        assert_eq!(data["coordinates"]["lat"]["values"], json!([10.0, 20.0]));
        assert_eq!(
            data["chunking"]["filters"],
            json!(["shuffle", "deflate", "fletcher32"])
        );
    }
}

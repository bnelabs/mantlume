//! Bounded Apache Parquet v1/v2 tabular extraction retaining column types,
//! null bitmasks, source schema, and SHA-256 provenance.

use crate::{Result, digest, receipt, source};
use flate2::read::GzDecoder;
use serde_json::{Map, Value, json};
use std::{collections::BTreeSet, io::Read, path::Path};

const MAX_ROWS: usize = 10_000;
const MAX_COLUMNS: usize = 256;
const MAX_DECOMPRESSED: usize = 64 * 1024 * 1024;

// --- Thrift Compact Protocol Reader ---

struct Thrift<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Thrift<'a> {
    fn new(bytes: &'a [u8], pos: usize) -> Self {
        Self { bytes, pos }
    }

    fn byte(&mut self) -> Result<u8> {
        let b = *self
            .bytes
            .get(self.pos)
            .ok_or("Truncated Parquet Thrift header.")?;
        self.pos += 1;
        Ok(b)
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.pos.checked_add(n).ok_or("Thrift offset overflow.")?;
        let s = self
            .bytes
            .get(self.pos..end)
            .ok_or("Truncated Parquet Thrift bytes.")?;
        self.pos = end;
        Ok(s)
    }

    fn uvarint(&mut self) -> Result<u64> {
        let mut res = 0u64;
        let mut shift = 0u32;
        for _ in 0..10 {
            let b = self.byte()?;
            res |= u64::from(b & 0x7F) << shift;
            if (b & 0x80) == 0 {
                return Ok(res);
            }
            shift += 7;
        }
        Err("Parquet Thrift varint exceeds 64 bits.".into())
    }

    fn i32(&mut self) -> Result<i32> {
        let u = u32::try_from(self.uvarint()?)?;
        Ok(((u >> 1) as i32) ^ -((u & 1) as i32))
    }

    fn i64(&mut self) -> Result<i64> {
        let u = self.uvarint()?;
        Ok(((u >> 1) as i64) ^ -((u & 1) as i64))
    }

    fn string(&mut self) -> Result<String> {
        let len = usize::try_from(self.uvarint()?)?;
        if len > 1_000_000 {
            return Err("Parquet Thrift string exceeds 1 MB.".into());
        }
        Ok(String::from_utf8_lossy(self.take(len)?).into_owned())
    }

    fn list_header(&mut self) -> Result<(u8, usize)> {
        let b = self.byte()?;
        let elem_type = b & 0x0F;
        let short_len = (b >> 4) & 0x0F;
        let len = if short_len == 15 {
            usize::try_from(self.uvarint()?)?
        } else {
            usize::from(short_len)
        };
        Ok((elem_type, len))
    }

    fn next_field(&mut self, last_id: &mut i16) -> Result<Option<(i16, u8)>> {
        let b = self.byte()?;
        if b == 0 {
            return Ok(None);
        }
        let ftype = b & 0x0F;
        let delta = ((b >> 4) & 0x0F) as i16;
        let id = if delta == 0 {
            let u = u16::try_from(self.uvarint()?)?;
            ((u >> 1) as i16) ^ -((u & 1) as i16)
        } else {
            *last_id + delta
        };
        *last_id = id;
        Ok(Some((id, ftype)))
    }

    fn skip(&mut self, ftype: u8) -> Result<()> {
        match ftype {
            1 | 2 => Ok(()), // struct-inline bool TRUE/FALSE
            3 => {
                self.byte()?;
                Ok(())
            }
            4..=6 => {
                self.uvarint()?;
                Ok(())
            }
            7 => {
                self.take(8)?;
                Ok(())
            }
            8 => {
                let len = usize::try_from(self.uvarint()?)?;
                self.take(len)?;
                Ok(())
            }
            9 | 10 => {
                let (elem_type, len) = self.list_header()?;
                let normalized = if elem_type == 2 { 3 } else { elem_type };
                for _ in 0..len {
                    self.skip(normalized)?;
                }
                Ok(())
            }
            11 => {
                let len = usize::try_from(self.uvarint()?)?;
                if len > 0 {
                    let kv = self.byte()?;
                    let kt = (kv >> 4) & 0x0F;
                    let vt = kv & 0x0F;
                    let nk = if kt == 2 { 3 } else { kt };
                    let nv = if vt == 2 { 3 } else { vt };
                    for _ in 0..len {
                        self.skip(nk)?;
                        self.skip(nv)?;
                    }
                }
                Ok(())
            }
            12 => {
                let mut last = 0i16;
                while let Some((_, sub_type)) = self.next_field(&mut last)? {
                    self.skip(sub_type)?;
                }
                Ok(())
            }
            _ => Err(format!("Unsupported Thrift Compact type {ftype}.").into()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PhysicalType {
    Boolean,
    Int32,
    Int64,
    Int96,
    Float,
    Double,
    ByteArray,
    FixedLenByteArray,
}

impl PhysicalType {
    fn from_i32(v: i32) -> Result<Self> {
        match v {
            0 => Ok(Self::Boolean),
            1 => Ok(Self::Int32),
            2 => Ok(Self::Int64),
            3 => Ok(Self::Int96),
            4 => Ok(Self::Float),
            5 => Ok(Self::Double),
            6 => Ok(Self::ByteArray),
            7 => Ok(Self::FixedLenByteArray),
            _ => Err(format!("Unsupported Parquet physical type {v}.").into()),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Boolean => "BOOLEAN",
            Self::Int32 => "INT32",
            Self::Int64 => "INT64",
            Self::Int96 => "INT96",
            Self::Float => "FLOAT",
            Self::Double => "DOUBLE",
            Self::ByteArray => "BYTE_ARRAY",
            Self::FixedLenByteArray => "FIXED_LEN_BYTE_ARRAY",
        }
    }
}

fn converted_type_name(v: Option<i32>) -> Option<&'static str> {
    Some(match v? {
        0 => "UTF8",
        1 => "MAP",
        2 => "MAP_KEY_VALUE",
        3 => "LIST",
        4 => "ENUM",
        5 => "DECIMAL",
        6 => "DATE",
        7 => "TIME_MILLIS",
        8 => "TIME_MICROS",
        9 => "TIMESTAMP_MILLIS",
        10 => "TIMESTAMP_MICROS",
        11 => "UINT_8",
        12 => "UINT_16",
        13 => "UINT_32",
        14 => "UINT_64",
        15 => "INT_8",
        16 => "INT_16",
        17 => "INT_32",
        18 => "INT_64",
        19 => "JSON",
        20 => "BSON",
        21 => "INTERVAL",
        _ => return None,
    })
}

fn codec_name(v: i32) -> &'static str {
    match v {
        0 => "UNCOMPRESSED",
        1 => "SNAPPY",
        2 => "GZIP",
        3 => "LZO",
        4 => "BROTLI",
        5 => "LZ4",
        6 => "ZSTD",
        7 => "LZ4_RAW",
        _ => "UNKNOWN",
    }
}

#[derive(Clone, Debug)]
struct SchemaElement {
    name: String,
    physical_type: Option<PhysicalType>,
    type_length: Option<usize>,
    repetition: Option<i32>,
    num_children: Option<usize>,
    converted_type: Option<i32>,
}

#[derive(Clone, Debug)]
struct ColumnMetaData {
    physical_type: PhysicalType,
    path_in_schema: Vec<String>,
    codec: i32,
    total_compressed_size: usize,
    data_page_offset: usize,
    dictionary_page_offset: Option<usize>,
}

#[derive(Clone, Debug)]
struct RowGroup {
    columns: Vec<ColumnMetaData>,
    num_rows: usize,
}

#[derive(Clone, Debug)]
struct FileMetaData {
    version: i32,
    schema: Vec<SchemaElement>,
    num_rows: usize,
    row_groups: Vec<RowGroup>,
    key_value_metadata: Vec<(String, String)>,
    created_by: Option<String>,
}

fn read_schema_element(t: &mut Thrift<'_>) -> Result<SchemaElement> {
    let mut name = String::new();
    let mut physical_type = None;
    let mut type_length = None;
    let mut repetition = None;
    let mut num_children = None;
    let mut converted_type = None;
    let mut last = 0i16;
    while let Some((id, ftype)) = t.next_field(&mut last)? {
        match id {
            1 => physical_type = Some(PhysicalType::from_i32(t.i32()?)?),
            2 => type_length = usize::try_from(t.i32()?).ok(),
            3 => repetition = Some(t.i32()?),
            4 => name = t.string()?,
            5 => num_children = usize::try_from(t.i32()?).ok(),
            6 => converted_type = Some(t.i32()?),
            _ => t.skip(ftype)?,
        }
    }
    Ok(SchemaElement {
        name,
        physical_type,
        type_length,
        repetition,
        num_children,
        converted_type,
    })
}

fn read_column_meta(t: &mut Thrift<'_>) -> Result<ColumnMetaData> {
    let mut physical_type = PhysicalType::Int32;
    let mut path_in_schema = Vec::new();
    let mut codec = 0i32;
    let mut total_compressed_size = 0usize;
    let mut data_page_offset = 0usize;
    let mut dictionary_page_offset = None;
    let mut last = 0i16;
    while let Some((id, ftype)) = t.next_field(&mut last)? {
        match id {
            1 => physical_type = PhysicalType::from_i32(t.i32()?)?,
            3 => {
                let (_, len) = t.list_header()?;
                for _ in 0..len {
                    path_in_schema.push(t.string()?);
                }
            }
            4 => codec = t.i32()?,
            7 => total_compressed_size = usize::try_from(t.i64()?)?,
            9 => data_page_offset = usize::try_from(t.i64()?)?,
            11 => dictionary_page_offset = Some(usize::try_from(t.i64()?)?),
            _ => t.skip(ftype)?,
        }
    }
    Ok(ColumnMetaData {
        physical_type,
        path_in_schema,
        codec,
        total_compressed_size,
        data_page_offset,
        dictionary_page_offset,
    })
}

fn read_column_chunk(t: &mut Thrift<'_>) -> Result<ColumnMetaData> {
    let mut meta = None;
    let mut last = 0i16;
    while let Some((id, ftype)) = t.next_field(&mut last)? {
        match id {
            3 => meta = Some(read_column_meta(t)?),
            _ => t.skip(ftype)?,
        }
    }
    meta.ok_or_else(|| "Parquet ColumnChunk missing ColumnMetaData.".into())
}

fn read_row_group(t: &mut Thrift<'_>) -> Result<RowGroup> {
    let mut columns = Vec::new();
    let mut num_rows = 0usize;
    let mut last = 0i16;
    while let Some((id, ftype)) = t.next_field(&mut last)? {
        match id {
            1 => {
                let (_, len) = t.list_header()?;
                for _ in 0..len {
                    columns.push(read_column_chunk(t)?);
                }
            }
            3 => num_rows = usize::try_from(t.i64()?)?,
            _ => t.skip(ftype)?,
        }
    }
    Ok(RowGroup { columns, num_rows })
}

fn read_file_metadata(bytes: &[u8]) -> Result<FileMetaData> {
    let mut t = Thrift::new(bytes, 0);
    let mut version = 1i32;
    let mut schema = Vec::new();
    let mut num_rows = 0usize;
    let mut row_groups = Vec::new();
    let mut key_value_metadata = Vec::new();
    let mut created_by = None;
    let mut last = 0i16;
    while let Some((id, ftype)) = t.next_field(&mut last)? {
        match id {
            1 => version = t.i32()?,
            2 => {
                let (_, len) = t.list_header()?;
                for _ in 0..len {
                    schema.push(read_schema_element(&mut t)?);
                }
            }
            3 => num_rows = usize::try_from(t.i64()?)?,
            4 => {
                let (_, len) = t.list_header()?;
                for _ in 0..len {
                    row_groups.push(read_row_group(&mut t)?);
                }
            }
            5 => {
                let (_, len) = t.list_header()?;
                for _ in 0..len {
                    let mut k = String::new();
                    let mut v = String::new();
                    let mut kv_last = 0i16;
                    while let Some((kid, kft)) = t.next_field(&mut kv_last)? {
                        match kid {
                            1 => k = t.string()?,
                            2 => v = t.string()?,
                            _ => t.skip(kft)?,
                        }
                    }
                    key_value_metadata.push((k, v));
                }
            }
            6 => created_by = Some(t.string()?),
            _ => t.skip(ftype)?,
        }
    }
    Ok(FileMetaData {
        version,
        schema,
        num_rows,
        row_groups,
        key_value_metadata,
        created_by,
    })
}

enum PageKind {
    Data {
        num_values: usize,
        encoding: i32,
    },
    DataV2 {
        num_values: usize,
        encoding: i32,
        def_len: usize,
        rep_len: usize,
        is_compressed: bool,
    },
    Dictionary {
        num_values: usize,
        encoding: i32,
    },
}

struct PageHeader {
    kind: PageKind,
    uncompressed_size: usize,
    compressed_size: usize,
}

fn read_page_header(t: &mut Thrift<'_>) -> Result<PageHeader> {
    let mut page_type = -1i32;
    let mut uncompressed_size = 0usize;
    let mut compressed_size = 0usize;
    let mut data_v1 = None;
    let mut dict_hdr = None;
    let mut data_v2 = None;
    let mut last = 0i16;
    while let Some((id, ftype)) = t.next_field(&mut last)? {
        match id {
            1 => page_type = t.i32()?,
            2 => uncompressed_size = usize::try_from(t.i32()?)?,
            3 => compressed_size = usize::try_from(t.i32()?)?,
            5 => {
                let mut nv = 0usize;
                let mut enc = 0i32;
                let mut dl = 0i16;
                while let Some((did, dft)) = t.next_field(&mut dl)? {
                    match did {
                        1 => nv = usize::try_from(t.i32()?)?,
                        2 => enc = t.i32()?,
                        _ => t.skip(dft)?,
                    }
                }
                data_v1 = Some((nv, enc));
            }
            7 => {
                let mut nv = 0usize;
                let mut enc = 0i32;
                let mut dl = 0i16;
                while let Some((did, dft)) = t.next_field(&mut dl)? {
                    match did {
                        1 => nv = usize::try_from(t.i32()?)?,
                        2 => enc = t.i32()?,
                        _ => t.skip(dft)?,
                    }
                }
                dict_hdr = Some((nv, enc));
            }
            8 => {
                let mut nv = 0usize;
                let mut enc = 0i32;
                let mut def_len = 0usize;
                let mut rep_len = 0usize;
                let mut is_compressed = true;
                let mut dl = 0i16;
                while let Some((did, dft)) = t.next_field(&mut dl)? {
                    match did {
                        1 => nv = usize::try_from(t.i32()?)?,
                        4 => enc = t.i32()?,
                        5 => def_len = usize::try_from(t.i32()?)?,
                        6 => rep_len = usize::try_from(t.i32()?)?,
                        7 => is_compressed = dft == 1,
                        _ => t.skip(dft)?,
                    }
                }
                data_v2 = Some((nv, enc, def_len, rep_len, is_compressed));
            }
            _ => t.skip(ftype)?,
        }
    }
    let kind = match page_type {
        0 => {
            let (num_values, encoding) = data_v1.ok_or("Missing Parquet DataPageHeader.")?;
            PageKind::Data {
                num_values,
                encoding,
            }
        }
        2 => {
            let (num_values, encoding) = dict_hdr.ok_or("Missing Parquet DictionaryPageHeader.")?;
            PageKind::Dictionary {
                num_values,
                encoding,
            }
        }
        3 => {
            let (num_values, encoding, def_len, rep_len, is_compressed) =
                data_v2.ok_or("Missing Parquet DataPageHeaderV2.")?;
            PageKind::DataV2 {
                num_values,
                encoding,
                def_len,
                rep_len,
                is_compressed,
            }
        }
        _ => return Err(format!("Unsupported Parquet page type {page_type}.").into()),
    };
    Ok(PageHeader {
        kind,
        uncompressed_size,
        compressed_size,
    })
}

// --- Pure-Rust Snappy Block Decompressor ---

fn snappy_decompress(input: &[u8]) -> Result<Vec<u8>> {
    let mut pos = 0usize;
    let mut expected_len = 0usize;
    let mut shift = 0u32;
    loop {
        let b = *input.get(pos).ok_or("Truncated Snappy length.")?;
        pos += 1;
        expected_len |= usize::from(b & 0x7F) << shift;
        if (b & 0x80) == 0 {
            break;
        }
        shift += 7;
        if shift >= 32 {
            return Err("Snappy length overflow.".into());
        }
    }
    if expected_len > MAX_DECOMPRESSED {
        return Err("Decompressed Parquet page exceeds 64 MiB limit.".into());
    }
    let mut out = Vec::with_capacity(expected_len);
    while pos < input.len() {
        let tag = input[pos];
        pos += 1;
        match tag & 0x03 {
            0 => {
                let n_code = (tag >> 2) as usize;
                let len = if n_code < 60 {
                    n_code + 1
                } else {
                    let extra = n_code - 59;
                    let slice = input
                        .get(pos..pos + extra)
                        .ok_or("Truncated Snappy literal length.")?;
                    pos += extra;
                    let mut buf = [0u8; 4];
                    buf[..extra].copy_from_slice(slice);
                    u32::from_le_bytes(buf) as usize + 1
                };
                let lit = input
                    .get(pos..pos + len)
                    .ok_or("Truncated Snappy literal.")?;
                pos += len;
                out.extend_from_slice(lit);
            }
            1 => {
                let len = ((tag >> 2) & 0x07) as usize + 4;
                let lo = *input.get(pos).ok_or("Truncated Snappy copy1.")?;
                pos += 1;
                let offset = (usize::from(tag & 0xE0) << 3) | usize::from(lo);
                snappy_copy(&mut out, offset, len)?;
            }
            2 => {
                let len = (tag >> 2) as usize + 1;
                let off_bytes = input.get(pos..pos + 2).ok_or("Truncated Snappy copy2.")?;
                pos += 2;
                let offset = u16::from_le_bytes(off_bytes.try_into()?) as usize;
                snappy_copy(&mut out, offset, len)?;
            }
            _ => {
                let len = (tag >> 2) as usize + 1;
                let off_bytes = input.get(pos..pos + 4).ok_or("Truncated Snappy copy4.")?;
                pos += 4;
                let offset = u32::from_le_bytes(off_bytes.try_into()?) as usize;
                snappy_copy(&mut out, offset, len)?;
            }
        }
    }
    if out.len() != expected_len {
        return Err("Snappy decompressed length mismatch.".into());
    }
    Ok(out)
}

fn snappy_copy(out: &mut Vec<u8>, offset: usize, len: usize) -> Result<()> {
    if offset == 0 || offset > out.len() {
        return Err("Invalid Snappy back-reference offset.".into());
    }
    if out.len() + len > MAX_DECOMPRESSED {
        return Err("Snappy copy exceeds decompression limit.".into());
    }
    for _ in 0..len {
        let b = out[out.len() - offset];
        out.push(b);
    }
    Ok(())
}

fn decompress_page(codec: i32, compressed: &[u8], uncompressed_len: usize) -> Result<Vec<u8>> {
    if uncompressed_len > MAX_DECOMPRESSED {
        return Err("Parquet page exceeds 64 MiB limit.".into());
    }
    match codec {
        0 => Ok(compressed.to_vec()),
        1 => snappy_decompress(compressed),
        2 => {
            let dec = GzDecoder::new(compressed);
            let mut out = Vec::with_capacity(uncompressed_len);
            dec.take((MAX_DECOMPRESSED + 1) as u64).read_to_end(&mut out)?;
            Ok(out)
        }
        other => Err(format!(
            "Unsupported Parquet compression codec {} ({other}). Supported: UNCOMPRESSED, SNAPPY, GZIP.",
            codec_name(other)
        )
        .into()),
    }
}

// --- RLE / Bit-Packed Hybrid Decoder ---

fn decode_rle_hybrid(mut data: &[u8], bit_width: u8, count: usize) -> Result<Vec<u32>> {
    if count == 0 {
        return Ok(Vec::new());
    }
    if bit_width == 0 {
        return Ok(vec![0; count]);
    }
    if bit_width > 32 {
        return Err("Parquet RLE bit width exceeds 32.".into());
    }
    let byte_width = usize::from(bit_width).div_ceil(8);
    let mut out = Vec::with_capacity(count);
    while out.len() < count && !data.is_empty() {
        let mut header = 0u32;
        let mut shift = 0u32;
        loop {
            let b = *data.first().ok_or("Truncated RLE/bit-packed header.")?;
            data = &data[1..];
            header |= u32::from(b & 0x7F) << shift;
            if (b & 0x80) == 0 {
                break;
            }
            shift += 7;
        }
        if (header & 1) == 0 {
            let run = (header >> 1) as usize;
            let raw = data
                .get(..byte_width)
                .ok_or("Truncated Parquet RLE value.")?;
            data = &data[byte_width..];
            let mut buf = [0u8; 4];
            buf[..byte_width].copy_from_slice(raw);
            let val = u32::from_le_bytes(buf);
            for _ in 0..run.min(count - out.len()) {
                out.push(val);
            }
        } else {
            let groups = (header >> 1) as usize;
            let total_vals = groups * 8;
            let needed_bytes = (total_vals * usize::from(bit_width)).div_ceil(8);
            let packed = data
                .get(..needed_bytes)
                .ok_or("Truncated Parquet bit-packed run.")?;
            data = &data[needed_bytes..];
            let mask = if bit_width == 32 {
                u64::from(u32::MAX)
            } else {
                (1u64 << bit_width) - 1
            };
            let mut bit_pos = 0usize;
            for _ in 0..total_vals.min(count - out.len()) {
                let byte_idx = bit_pos / 8;
                let bit_off = bit_pos % 8;
                let mut acc = 0u64;
                for k in 0..8 {
                    if let Some(&b) = packed.get(byte_idx + k) {
                        acc |= u64::from(b) << (k * 8);
                    }
                }
                out.push(((acc >> bit_off) & mask) as u32);
                bit_pos += usize::from(bit_width);
            }
        }
    }
    if out.len() < count {
        return Err("Parquet RLE/bit-packed stream ended early.".into());
    }
    Ok(out)
}

fn decode_plain_values(
    bytes: &[u8],
    ptype: PhysicalType,
    fixed_len: Option<usize>,
    converted: Option<i32>,
    count: usize,
) -> Result<Vec<Value>> {
    let mut vals = Vec::with_capacity(count);
    let mut pos = 0usize;
    let utf8 = converted == Some(0);
    match ptype {
        PhysicalType::Boolean => {
            for i in 0..count {
                let b = *bytes
                    .get(i / 8)
                    .ok_or("Truncated Parquet BOOLEAN values.")?;
                vals.push(json!(((b >> (i % 8)) & 1) != 0));
            }
        }
        PhysicalType::Int32 => {
            for _ in 0..count {
                let s = bytes.get(pos..pos + 4).ok_or("Truncated INT32 values.")?;
                pos += 4;
                vals.push(json!(i32::from_le_bytes(s.try_into()?)));
            }
        }
        PhysicalType::Int64 => {
            for _ in 0..count {
                let s = bytes.get(pos..pos + 8).ok_or("Truncated INT64 values.")?;
                pos += 8;
                vals.push(json!(i64::from_le_bytes(s.try_into()?)));
            }
        }
        PhysicalType::Float => {
            for _ in 0..count {
                let s = bytes.get(pos..pos + 4).ok_or("Truncated FLOAT values.")?;
                pos += 4;
                let v = f64::from(f32::from_le_bytes(s.try_into()?));
                vals.push(if v.is_finite() { json!(v) } else { Value::Null });
            }
        }
        PhysicalType::Double => {
            for _ in 0..count {
                let s = bytes.get(pos..pos + 8).ok_or("Truncated DOUBLE values.")?;
                pos += 8;
                let v = f64::from_le_bytes(s.try_into()?);
                vals.push(if v.is_finite() { json!(v) } else { Value::Null });
            }
        }
        PhysicalType::ByteArray => {
            for _ in 0..count {
                let lb = bytes
                    .get(pos..pos + 4)
                    .ok_or("Truncated BYTE_ARRAY length.")?;
                pos += 4;
                let len = u32::from_le_bytes(lb.try_into()?) as usize;
                let raw = bytes
                    .get(pos..pos + len)
                    .ok_or("Truncated BYTE_ARRAY value.")?;
                pos += len;
                if utf8 || std::str::from_utf8(raw).is_ok() {
                    vals.push(json!(String::from_utf8_lossy(raw).into_owned()));
                } else {
                    vals.push(json!({"hex": hex_bytes(raw)}));
                }
            }
        }
        PhysicalType::FixedLenByteArray => {
            let len = fixed_len.ok_or("FIXED_LEN_BYTE_ARRAY missing type_length.")?;
            for _ in 0..count {
                let raw = bytes
                    .get(pos..pos + len)
                    .ok_or("Truncated FIXED_LEN_BYTE_ARRAY.")?;
                pos += len;
                vals.push(json!({"hex": hex_bytes(raw)}));
            }
        }
        PhysicalType::Int96 => {
            for _ in 0..count {
                let raw = bytes.get(pos..pos + 12).ok_or("Truncated INT96.")?;
                pos += 12;
                vals.push(json!({"hex": hex_bytes(raw)}));
            }
        }
    }
    Ok(vals)
}

fn hex_bytes(bytes: &[u8]) -> String {
    const DIGITS: &[u8] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(DIGITS[(b >> 4) as usize] as char);
        out.push(DIGITS[(b & 15) as usize] as char);
    }
    out
}

fn decode_column_chunk(
    file: &[u8],
    chunk: &ColumnMetaData,
    col_schema: &SchemaElement,
    take_rows: usize,
) -> Result<(Vec<Value>, Vec<bool>)> {
    let nullable = col_schema.repetition.unwrap_or(0) != 0;
    let start = chunk
        .dictionary_page_offset
        .map_or(chunk.data_page_offset, |d| d.min(chunk.data_page_offset));
    let end = start
        .checked_add(chunk.total_compressed_size)
        .filter(|&e| e <= file.len())
        .ok_or("Parquet column chunk extends past end of file.")?;

    let mut pos = start;
    let mut dictionary: Option<Vec<Value>> = None;
    let mut values_out = Vec::with_capacity(take_rows);
    let mut null_mask = Vec::with_capacity(take_rows);

    while pos < end && values_out.len() < take_rows {
        let mut t = Thrift::new(file, pos);
        let header = read_page_header(&mut t)?;
        pos = t.pos;
        let payload_end = pos
            .checked_add(header.compressed_size)
            .filter(|&e| e <= file.len())
            .ok_or("Parquet page extends past end of file.")?;
        let payload = &file[pos..payload_end];
        pos = payload_end;

        match header.kind {
            PageKind::Dictionary {
                num_values,
                encoding,
            } => {
                if !matches!(encoding, 0 | 2) {
                    return Err(
                        format!("Unsupported Parquet dictionary encoding {encoding}.").into(),
                    );
                }
                let raw = decompress_page(chunk.codec, payload, header.uncompressed_size)?;
                dictionary = Some(decode_plain_values(
                    &raw,
                    chunk.physical_type,
                    col_schema.type_length,
                    col_schema.converted_type,
                    num_values,
                )?);
            }
            PageKind::Data {
                num_values,
                encoding,
            } => {
                let raw = decompress_page(chunk.codec, payload, header.uncompressed_size)?;
                let mut cursor = raw.as_slice();
                let def_levels = if nullable {
                    let lb = cursor
                        .get(..4)
                        .ok_or("Missing Parquet v1 def-level length.")?;
                    let dlen = u32::from_le_bytes(lb.try_into()?) as usize;
                    cursor = &cursor[4..];
                    let def_bytes = cursor.get(..dlen).ok_or("Truncated Parquet def levels.")?;
                    cursor = &cursor[dlen..];
                    decode_rle_hybrid(def_bytes, 1, num_values)?
                } else {
                    vec![1; num_values]
                };
                append_page_values(
                    cursor,
                    encoding,
                    &def_levels,
                    dictionary.as_deref(),
                    chunk.physical_type,
                    col_schema.type_length,
                    col_schema.converted_type,
                    take_rows,
                    &mut values_out,
                    &mut null_mask,
                )?;
            }
            PageKind::DataV2 {
                num_values,
                encoding,
                def_len,
                rep_len,
                is_compressed,
            } => {
                let skip_rep = payload
                    .get(rep_len..)
                    .ok_or("Truncated Parquet v2 rep levels.")?;
                let def_bytes = skip_rep
                    .get(..def_len)
                    .ok_or("Truncated Parquet v2 def levels.")?;
                let val_payload = &skip_rep[def_len..];
                let def_levels = if nullable {
                    decode_rle_hybrid(def_bytes, 1, num_values)?
                } else {
                    vec![1; num_values]
                };
                let codec = if is_compressed { chunk.codec } else { 0 };
                let uncompressed_vals = header.uncompressed_size.saturating_sub(rep_len + def_len);
                let val_bytes = decompress_page(codec, val_payload, uncompressed_vals)?;
                append_page_values(
                    &val_bytes,
                    encoding,
                    &def_levels,
                    dictionary.as_deref(),
                    chunk.physical_type,
                    col_schema.type_length,
                    col_schema.converted_type,
                    take_rows,
                    &mut values_out,
                    &mut null_mask,
                )?;
            }
        }
    }

    Ok((values_out, null_mask))
}

#[allow(clippy::too_many_arguments)]
fn append_page_values(
    val_bytes: &[u8],
    encoding: i32,
    def_levels: &[u32],
    dictionary: Option<&[Value]>,
    ptype: PhysicalType,
    fixed_len: Option<usize>,
    converted: Option<i32>,
    take_rows: usize,
    values_out: &mut Vec<Value>,
    null_mask: &mut Vec<bool>,
) -> Result<()> {
    let present_count = def_levels.iter().filter(|&&d| d > 0).count();
    let decoded_present = match encoding {
        0 => decode_plain_values(val_bytes, ptype, fixed_len, converted, present_count)?,
        2 | 8 => {
            let dict = dictionary
                .ok_or("Parquet dictionary page missing for dictionary-encoded data page.")?;
            if present_count == 0 {
                Vec::new()
            } else {
                let bit_width = *val_bytes
                    .first()
                    .ok_or("Missing Parquet dictionary bit width.")?;
                let indices = decode_rle_hybrid(&val_bytes[1..], bit_width, present_count)?;
                indices
                    .into_iter()
                    .map(|idx| {
                        dict.get(idx as usize)
                            .cloned()
                            .ok_or_else(|| "Parquet dictionary index out of bounds.".into())
                    })
                    .collect::<Result<Vec<_>>>()?
            }
        }
        other => return Err(format!("Unsupported Parquet page encoding {other}.").into()),
    };

    let mut p_iter = decoded_present.into_iter();
    for &dl in def_levels {
        if values_out.len() >= take_rows {
            break;
        }
        if dl == 0 {
            values_out.push(Value::Null);
            null_mask.push(true);
        } else {
            values_out.push(p_iter.next().unwrap_or(Value::Null));
            null_mask.push(false);
        }
    }
    Ok(())
}

pub(super) fn extract(path: &Path, limit: usize) -> Result<Value> {
    if !(1..=MAX_ROWS).contains(&limit) {
        return Err("Choose a Parquet row limit from 1 through 10,000.".into());
    }
    let bytes = source(path)?;
    if bytes.len() < 12 || &bytes[..4] != b"PAR1" || &bytes[bytes.len() - 4..] != b"PAR1" {
        return Err("Choose a valid Apache Parquet file (PAR1 header and footer).".into());
    }
    let footer_len =
        u32::from_le_bytes(bytes[bytes.len() - 8..bytes.len() - 4].try_into()?) as usize;
    let footer_start = bytes
        .len()
        .checked_sub(8 + footer_len)
        .ok_or("Invalid Parquet footer length.")?;
    let meta = read_file_metadata(&bytes[footer_start..bytes.len() - 8])?;

    let leaves: Vec<&SchemaElement> = meta
        .schema
        .iter()
        .filter(|el| el.physical_type.is_some() && el.num_children.unwrap_or(0) == 0)
        .collect();
    if leaves.is_empty() || leaves.len() > MAX_COLUMNS {
        return Err("Select a Parquet table with 1–256 physical columns.".into());
    }
    for el in &leaves {
        if el.repetition == Some(2) {
            return Err(
                "Parquet nested REPEATED columns are not supported in flat extraction.".into(),
            );
        }
    }

    let schema_json: Vec<Value> = leaves
        .iter()
        .map(|el| {
            json!({
                "name": el.name,
                "physical_type": el.physical_type.map_or("UNKNOWN", PhysicalType::name),
                "converted_type": converted_type_name(el.converted_type),
                "repetition": match el.repetition {
                    Some(0) => "REQUIRED",
                    Some(1) => "OPTIONAL",
                    _ => "UNKNOWN",
                },
                "type_length": el.type_length,
            })
        })
        .collect();

    let mut codecs = BTreeSet::new();
    let mut col_values: Vec<Vec<Value>> = vec![Vec::new(); leaves.len()];
    let mut col_nulls: Vec<Vec<bool>> = vec![Vec::new(); leaves.len()];
    let mut rows_collected = 0usize;

    for rg in &meta.row_groups {
        if rows_collected >= limit {
            break;
        }
        let take_rg = rg.num_rows.min(limit - rows_collected);
        if rg.columns.len() != leaves.len() {
            return Err("Parquet row group column count differs from schema leaf count.".into());
        }
        for (c_idx, (chunk, col_schema)) in rg.columns.iter().zip(&leaves).enumerate() {
            codecs.insert(codec_name(chunk.codec));
            if chunk.path_in_schema.last().map(String::as_str) != Some(col_schema.name.as_str()) {
                return Err("Parquet column chunk name differs from schema.".into());
            }
            let (vals, nulls) = decode_column_chunk(&bytes, chunk, col_schema, take_rg)?;
            col_values[c_idx].extend(vals);
            col_nulls[c_idx].extend(nulls);
        }
        rows_collected += take_rg;
    }

    let mut rows = Vec::with_capacity(rows_collected);
    for r in 0..rows_collected {
        let mut row = Vec::with_capacity(leaves.len());
        for col in &col_values {
            row.push(col.get(r).cloned().unwrap_or(Value::Null));
        }
        rows.push(Value::Array(row));
    }

    let mut null_bitmasks = Map::new();
    for (idx, col_schema) in leaves.iter().enumerate() {
        let mask = &col_nulls[idx];
        let null_count = mask.iter().filter(|&&is_null| is_null).count();
        null_bitmasks.insert(
            col_schema.name.clone(),
            json!({
                "null_count": null_count,
                "is_null": mask,
            }),
        );
    }

    let kv: BTreeSet<(&str, &str)> = meta
        .key_value_metadata
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();

    receipt(
        "parquet-tabular/1",
        &digest(&bytes),
        json!({
            "parquet_version": meta.version,
            "created_by": meta.created_by,
            "schema": schema_json,
            "columns": leaves.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(),
            "row_groups": meta.row_groups.len(),
            "compression_codecs": codecs.into_iter().collect::<Vec<_>>(),
            "key_value_metadata": kv.into_iter().collect::<Vec<_>>(),
            "total_rows": meta.num_rows,
            "row_limit": limit,
            "truncated_at_limit": meta.num_rows > rows_collected,
            "null_bitmasks": null_bitmasks,
            "rows": rows,
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::GzEncoder};
    use std::io::Write;
    use std::time::{SystemTime, UNIX_EPOCH};

    // Minimal Thrift Compact Protocol writer for building valid spec-compliant Parquet test files
    struct Tw(Vec<u8>);
    impl Tw {
        fn uvar(&mut self, mut v: u64) {
            loop {
                let mut b = (v & 0x7F) as u8;
                v >>= 7;
                if v != 0 {
                    b |= 0x80;
                }
                self.0.push(b);
                if v == 0 {
                    break;
                }
            }
        }
        fn ivar(&mut self, v: i64) {
            let zz = ((v << 1) ^ (v >> 63)) as u64;
            self.uvar(zz);
        }
        fn field(&mut self, last: &mut i16, id: i16, ftype: u8) {
            let delta = id - *last;
            if (1..=15).contains(&delta) {
                self.0.push(((delta as u8) << 4) | ftype);
            } else {
                self.0.push(ftype);
                self.ivar(i64::from(id));
            }
            *last = id;
        }
        fn i32_f(&mut self, last: &mut i16, id: i16, v: i32) {
            self.field(last, id, 5);
            self.ivar(i64::from(v));
        }
        fn i64_f(&mut self, last: &mut i16, id: i16, v: i64) {
            self.field(last, id, 6);
            self.ivar(v);
        }
        fn str_f(&mut self, last: &mut i16, id: i16, s: &str) {
            self.field(last, id, 8);
            self.uvar(s.len() as u64);
            self.0.extend_from_slice(s.as_bytes());
        }
        fn list_hdr(&mut self, elem_type: u8, len: usize) {
            if len < 15 {
                self.0.push(((len as u8) << 4) | elem_type);
            } else {
                self.0.push(0xF0 | elem_type);
                self.uvar(len as u64);
            }
        }
        fn stop(&mut self) {
            self.0.push(0);
        }
    }

    fn snappy_compress_literals(raw: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut len = raw.len();
        loop {
            let mut b = (len & 0x7F) as u8;
            len >>= 7;
            if len != 0 {
                b |= 0x80;
            }
            out.push(b);
            if len == 0 {
                break;
            }
        }
        assert!(raw.len() <= 60);
        if !raw.is_empty() {
            out.push(((raw.len() - 1) as u8) << 2);
            out.extend_from_slice(raw);
        }
        out
    }

    fn page_header_v1(uncomp: usize, comp: usize, num_vals: usize, enc: i32) -> Vec<u8> {
        let mut w = Tw(Vec::new());
        let mut last = 0;
        w.i32_f(&mut last, 1, 0); // DATA_PAGE
        w.i32_f(&mut last, 2, uncomp as i32);
        w.i32_f(&mut last, 3, comp as i32);
        w.field(&mut last, 5, 12); // DataPageHeader
        let mut dl = 0;
        w.i32_f(&mut dl, 1, num_vals as i32);
        w.i32_f(&mut dl, 2, enc);
        w.i32_f(&mut dl, 3, 3); // RLE def
        w.i32_f(&mut dl, 4, 3); // RLE rep
        w.stop();
        w.stop();
        w.0
    }

    #[test]
    fn extracts_parquet_types_null_bitmasks_codecs_and_dictionary() {
        let mut buf = Vec::from(&b"PAR1"[..]);

        // Col 0: "id" REQUIRED INT32, UNCOMPRESSED, PLAIN ([10, 20, 30])
        let col0_offset = buf.len();
        let mut c0_raw = Vec::new();
        for v in [10i32, 20, 30] {
            c0_raw.extend_from_slice(&v.to_le_bytes());
        }
        let ph0 = page_header_v1(c0_raw.len(), c0_raw.len(), 3, 0);
        buf.extend_from_slice(&ph0);
        buf.extend_from_slice(&c0_raw);
        let col0_size = buf.len() - col0_offset;

        // Col 1: "sio2" OPTIONAL DOUBLE, SNAPPY, PLAIN ([62.5, null, 71.25])
        // def levels (bit_width=1): bit-packed 1 group of 8 values = [1, 0, 1, ...] -> header 0x03, bits 0b00000101 = 0x05
        let col1_offset = buf.len();
        let mut c1_raw = Vec::new();
        c1_raw.extend_from_slice(&2u32.to_le_bytes()); // def levels byte len
        c1_raw.extend_from_slice(&[0x03, 0x05]);
        c1_raw.extend_from_slice(&62.5_f64.to_le_bytes());
        c1_raw.extend_from_slice(&71.25_f64.to_le_bytes());
        let c1_comp = snappy_compress_literals(&c1_raw);
        let ph1 = page_header_v1(c1_raw.len(), c1_comp.len(), 3, 0);
        buf.extend_from_slice(&ph1);
        buf.extend_from_slice(&c1_comp);
        let col1_size = buf.len() - col1_offset;

        // Col 2: "rock" REQUIRED BYTE_ARRAY UTF8, GZIP, RLE_DICTIONARY (["granite", "basalt", "granite"])
        let dict_offset = buf.len();
        let mut dict_raw = Vec::new();
        for s in ["granite", "basalt"] {
            dict_raw.extend_from_slice(&(s.len() as u32).to_le_bytes());
            dict_raw.extend_from_slice(s.as_bytes());
        }
        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        gz.write_all(&dict_raw).unwrap();
        let dict_comp = gz.finish().unwrap();
        let mut dw = Tw(Vec::new());
        let mut dlast = 0;
        dw.i32_f(&mut dlast, 1, 2); // DICTIONARY_PAGE
        dw.i32_f(&mut dlast, 2, dict_raw.len() as i32);
        dw.i32_f(&mut dlast, 3, dict_comp.len() as i32);
        dw.field(&mut dlast, 7, 12);
        let mut dl = 0;
        dw.i32_f(&mut dl, 1, 2);
        dw.i32_f(&mut dl, 2, 0);
        dw.stop();
        dw.stop();
        buf.extend_from_slice(&dw.0);
        buf.extend_from_slice(&dict_comp);

        let col2_data_offset = buf.len();
        // bit_width=1, bit-packed indices [0, 1, 0] -> 0b010 = 0x02
        let c2_raw = [1u8, 0x03, 0x02];
        let mut gz2 = GzEncoder::new(Vec::new(), Compression::default());
        gz2.write_all(&c2_raw).unwrap();
        let c2_comp = gz2.finish().unwrap();
        let ph2 = page_header_v1(c2_raw.len(), c2_comp.len(), 3, 8); // RLE_DICTIONARY
        buf.extend_from_slice(&ph2);
        buf.extend_from_slice(&c2_comp);
        let col2_size = buf.len() - dict_offset;

        // FileMetaData
        let mut fw = Tw(Vec::new());
        let mut flast = 0;
        fw.i32_f(&mut flast, 1, 2); // version
        fw.field(&mut flast, 2, 9); // schema list<struct>
        fw.list_hdr(12, 4);
        // root
        let mut sl = 0;
        fw.str_f(&mut sl, 4, "schema");
        fw.i32_f(&mut sl, 5, 3);
        fw.stop();
        // id
        let mut sl = 0;
        fw.i32_f(&mut sl, 1, 1); // INT32
        fw.i32_f(&mut sl, 3, 0); // REQUIRED
        fw.str_f(&mut sl, 4, "id");
        fw.stop();
        // sio2
        let mut sl = 0;
        fw.i32_f(&mut sl, 1, 5); // DOUBLE
        fw.i32_f(&mut sl, 3, 1); // OPTIONAL
        fw.str_f(&mut sl, 4, "sio2");
        fw.stop();
        // rock
        let mut sl = 0;
        fw.i32_f(&mut sl, 1, 6); // BYTE_ARRAY
        fw.i32_f(&mut sl, 3, 0); // REQUIRED
        fw.str_f(&mut sl, 4, "rock");
        fw.i32_f(&mut sl, 6, 0); // UTF8
        fw.stop();

        fw.i64_f(&mut flast, 3, 3); // num_rows
        fw.field(&mut flast, 4, 9); // row_groups
        fw.list_hdr(12, 1);
        let mut rl = 0;
        fw.field(&mut rl, 1, 9); // columns
        fw.list_hdr(12, 3);
        for (name, ptype, codec, num_vals, csz, d_off, dict_off) in [
            ("id", 1, 0, 3, col0_size, col0_offset, None),
            ("sio2", 5, 1, 3, col1_size, col1_offset, None),
            (
                "rock",
                6,
                2,
                3,
                col2_size,
                col2_data_offset,
                Some(dict_offset),
            ),
        ] {
            let mut cl = 0;
            fw.field(&mut cl, 3, 12); // ColumnMetaData
            let mut ml = 0;
            fw.i32_f(&mut ml, 1, ptype);
            fw.field(&mut ml, 3, 9);
            fw.list_hdr(8, 1);
            fw.uvar(name.len() as u64);
            fw.0.extend_from_slice(name.as_bytes());
            fw.i32_f(&mut ml, 4, codec);
            fw.i64_f(&mut ml, 5, num_vals);
            fw.i64_f(&mut ml, 7, csz as i64);
            fw.i64_f(&mut ml, 9, d_off as i64);
            if let Some(doff) = dict_off {
                fw.i64_f(&mut ml, 11, doff as i64);
            }
            fw.stop();
            fw.stop();
        }
        fw.i64_f(&mut rl, 3, 3);
        fw.stop();
        fw.str_f(&mut flast, 6, "palikoi-test");
        fw.stop();

        let footer_len = fw.0.len() as u32;
        buf.extend_from_slice(&fw.0);
        buf.extend_from_slice(&footer_len.to_le_bytes());
        buf.extend_from_slice(b"PAR1");

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("palikoi-parquet-{nanos}.parquet"));
        std::fs::write(&path, &buf).unwrap();

        let r1 = extract(&path, 100).unwrap();
        let r2 = extract(&path, 100).unwrap();
        let _ = std::fs::remove_file(&path);

        assert_eq!(r1, r2);
        assert_eq!(r1["algorithm"], "parquet-tabular/1");
        let d = &r1["data"];
        assert_eq!(d["total_rows"], 3);
        assert_eq!(d["columns"], json!(["id", "sio2", "rock"]));
        assert_eq!(d["null_bitmasks"]["sio2"]["null_count"], 1);
        assert_eq!(
            d["null_bitmasks"]["sio2"]["is_null"],
            json!([false, true, false])
        );
        assert_eq!(
            d["rows"],
            json!([
                [10, 62.5, "granite"],
                [20, null, "basalt"],
                [30, 71.25, "granite"]
            ])
        );
    }
}

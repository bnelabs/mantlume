//! Bounded extraction of one CDF-1 or CDF-2 variable and its original metadata.

use crate::{Result, digest, receipt, source};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};

struct Input<'a>(&'a [u8]);

impl<'a> Input<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let (head, tail) = self
            .0
            .split_at_checked(count)
            .ok_or("Truncated NetCDF input.")?;
        self.0 = tail;
        Ok(head)
    }
    fn fields(&mut self, tag: u32, cap: usize) -> Result<usize> {
        let kind = self.u32()?;
        let count = self.u32()? as usize;
        if (kind == 0 && count == 0) || (kind == tag && count <= cap) {
            Ok(count)
        } else {
            Err("Unexpected NetCDF list tag or count.".into())
        }
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_be_bytes(self.take(4)?.try_into()?))
    }
    fn name(&mut self) -> Result<String> {
        let count = self.u32()? as usize;
        if !(1..=256).contains(&count) {
            return Err("Use NetCDF names of 1–256 bytes.".into());
        }
        Ok(std::str::from_utf8(
            self.take(count.next_multiple_of(4))?
                .get(..count)
                .ok_or("Incomplete NetCDF name.")?,
        )?
        .into())
    }
    fn attributes(&mut self) -> Result<BTreeMap<String, Value>> {
        let mut attributes = BTreeMap::new();
        for _ in 0..self.fields(12, 256)? {
            let name = self.name()?;
            let number = self.u32()?;
            let size = size(number)?;
            let length = self.u32()? as usize;
            let bytes = length
                .checked_mul(size)
                .filter(|&size| size <= 256_000)
                .ok_or("NetCDF attribute exceeds the extraction limit.")?;
            let data = &self.take(bytes.next_multiple_of(4))?[..bytes];
            let values = if number == 2 {
                std::str::from_utf8(data).map_or_else(|_| json!(data), |value| json!(value))
            } else {
                data.chunks_exact(size)
                    .map(|row| decode(number, row))
                    .collect::<Result<_>>()?
            };
            if attributes.insert(name, values).is_some() {
                return Err("Duplicate NetCDF attribute.".into());
            }
        }
        Ok(attributes)
    }
}

fn size(number: u32) -> Result<usize> {
    match number {
        1 | 2 => Ok(1),
        3 => Ok(2),
        4 | 5 => Ok(4),
        6 => Ok(8),
        _ => Err("The classic NetCDF adapter supports the six original scalar types.".into()),
    }
}

fn decode(number: u32, bytes: &[u8]) -> Result<Value> {
    let floating = |value: f64| {
        if value.is_finite() {
            json!(value)
        } else {
            json!({"status":"nonfinite","raw_bytes":bytes})
        }
    };
    Ok(match number {
        1 => json!(i8::from_be_bytes(bytes.try_into()?)),
        2 => json!(u8::from_be_bytes(bytes.try_into()?)),
        3 => json!(i16::from_be_bytes(bytes.try_into()?)),
        4 => json!(i32::from_be_bytes(bytes.try_into()?)),
        5 => floating(f64::from(f32::from_be_bytes(bytes.try_into()?))),
        6 => floating(f64::from_be_bytes(bytes.try_into()?)),
        _ => return Err("Unsupported classic NetCDF variable type.".into()),
    })
}

struct Variable {
    name: String,
    dims: Vec<usize>,
    attributes: BTreeMap<String, Value>,
    kind: u32,
    offset: usize,
    values_per_record: usize,
    record_variable: bool,
    record_size: usize,
}

pub(super) fn extract(path: &Path, name: &str, limit: usize) -> Result<Value> {
    if !(1..=100_000).contains(&limit) {
        return Err("Choose a NetCDF value limit from 1 through 100,000.".into());
    }
    let bytes = source(path)?;
    if super::hdf5::is_hdf5(&bytes) {
        return super::hdf5::extract(path, name, limit);
    }
    let mut input = Input(&bytes);
    let edition = match input.take(4)? {
        b"CDF\x01" => 1,
        b"CDF\x02" => 2,
        _ => return Err("Choose a classic CDF-1/CDF-2 or NetCDF-4/HDF5 file.".into()),
    };
    let records = input.u32()? as usize;
    if records == u32::MAX as usize {
        return Err("Extract a completed NetCDF file with a recorded record count.".into());
    }
    let mut dimensions = Vec::new();
    for _ in 0..input.fields(10, 512)? {
        dimensions.push((input.name()?, input.u32()? as usize));
    }
    let globals = input.attributes()?;
    let mut variables = Vec::new();
    for _ in 0..input.fields(11, 512)? {
        let name = input.name()?;
        let axes = input.u32()? as usize;
        if axes > 32 {
            return Err("Choose NetCDF arrays of at most 32 dimensions.".into());
        }
        let mut dims = Vec::new();
        for _ in 0..axes {
            dims.push(input.u32()? as usize);
        }
        let attributes = input.attributes()?;
        let kind = input.u32()?;
        let element_size = size(kind)?;
        let declared_size = input.u32()? as usize;
        let offset = if edition == 1 {
            input.u32()? as usize
        } else {
            usize::try_from(u64::from_be_bytes(input.take(8)?.try_into()?))?
        };
        let record_variable = dims
            .first()
            .and_then(|id| dimensions.get(*id))
            .is_some_and(|d| d.1 == 0);
        let mut values_per_record = 1_usize;
        for &id in &dims[usize::from(record_variable)..] {
            let &(_, length) = dimensions
                .get(id)
                .ok_or("Unknown NetCDF dimension index.")?;
            if length == 0 {
                return Err("An unlimited NetCDF dimension must come first.".into());
            }
            values_per_record = values_per_record
                .checked_mul(length)
                .ok_or("NetCDF array size overflow.")?;
        }
        let record_size = values_per_record
            .checked_mul(element_size)
            .ok_or("NetCDF array byte count overflow.")?;
        if record_size > bytes.len()
            || declared_size
                != record_size
                    .checked_add(3)
                    .ok_or("NetCDF padding overflow.")?
                    / 4
                    * 4
        {
            return Err("The NetCDF variable size differs from its declared dimensions.".into());
        }
        variables.push(Variable {
            name,
            dims,
            attributes,
            kind,
            offset,
            values_per_record,
            record_variable,
            record_size,
        });
    }
    let record_variables: Vec<_> = variables.iter().filter(|var| var.record_variable).collect();
    let stride = if record_variables.len() == 1 {
        record_variables[0].record_size
    } else {
        record_variables
            .iter()
            .map(|var| var.record_size.next_multiple_of(4))
            .sum::<usize>()
    };
    let var = variables
        .iter()
        .find(|var| var.name == name)
        .ok_or_else(|| format!("No NetCDF variable is named {name}."))?;
    if var.offset < bytes.len() - input.0.len() {
        return Err("The NetCDF variable overlaps its header.".into());
    }
    let element_size = size(var.kind)?;
    let count = var
        .values_per_record
        .checked_mul(if var.record_variable { records } else { 1 })
        .ok_or("NetCDF value count overflow.")?;
    let mut values = Vec::new();
    for i in 0..count.min(limit) {
        let offset = if var.record_variable {
            var.offset
                .checked_add(
                    (i / var.values_per_record)
                        .checked_mul(stride)
                        .ok_or("NetCDF record offset overflow.")?,
                )
                .and_then(|at| at.checked_add(i % var.values_per_record * element_size))
        } else {
            var.offset.checked_add(i * element_size)
        }
        .ok_or("NetCDF variable offset overflow.")?;
        let stop = offset
            .checked_add(element_size)
            .ok_or("NetCDF value offset overflow.")?;
        values.push(decode(
            var.kind,
            bytes.get(offset..stop).ok_or("Truncated NetCDF values.")?,
        )?);
    }
    receipt(
        "netcdf-classic-variable/1",
        &digest(&bytes),
        json!({
            "cdf_edition":edition, "unlimited_records":records, "attributes":globals,
            "dimension_order":var.dims.iter().map(|&index| &dimensions[index].0).collect::<Vec<_>>(),
            "shape":var.dims.iter().map(|&index| {
                let length = dimensions[index].1;
                if length == 0 { records } else { length }
            }).collect::<Vec<_>>(),
            "selected_variable":name, "variable_names":variables.iter().map(|var| &var.name).collect::<Vec<_>>(),
            "scalar_type": (["invalid", "int8", "char_byte", "int16", "int32", "float32", "float64"][var.kind as usize]),
            "variable_attributes":var.attributes, "total_values":count,
            "raw_values":values, "truncated_at_limit":count > values.len(),
        }),
    )
}

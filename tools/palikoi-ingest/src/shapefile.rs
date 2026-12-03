//! Shapefile XY geometry and its paired dBASE attributes in their original CRS.

use crate::{Result, digest, receipt, source};
use serde_json::{Map, Value, json};
use std::{collections::BTreeSet, path::Path};

type Point = [f64; 2];
const MAX_FEATURES: usize = 25_000;
const MAX_POINTS: usize = 300_000;

fn segment(bytes: &[u8], start: usize, len: usize) -> Result<&[u8]> {
    Ok(bytes
        .get(start..start.checked_add(len).ok_or("Shapefile offset overflow.")?)
        .ok_or("Truncated Shapefile or dBASE record.")?)
}

fn le(bytes: &[u8], offset: usize) -> Result<usize> {
    Ok(u32::from_le_bytes(segment(bytes, offset, 4)?.try_into()?) as usize)
}

fn be(bytes: &[u8], offset: usize) -> Result<usize> {
    Ok(u32::from_be_bytes(segment(bytes, offset, 4)?.try_into()?) as usize)
}

fn point_list(bytes: &[u8], offset: usize, count: usize) -> Result<Vec<Point>> {
    if !(1..=MAX_POINTS).contains(&count) {
        return Err("Use geometry with at most 300,000 vertices.".into());
    }
    segment(bytes, offset, count * 16)?
        .as_chunks::<16>()
        .0
        .iter()
        .map(|raw| {
            let [x, y] = [
                f64::from_le_bytes(raw[..8].try_into()?),
                f64::from_le_bytes(raw[8..].try_into()?),
            ];
            if !x.is_finite() || !y.is_finite() {
                return Err("A coordinate is not finite.".into());
            }
            Ok([x, y])
        })
        .collect()
}

fn contains(ring: &[Point], point: Point) -> bool {
    ring.windows(2).fold(false, |inside, pair| {
        let [x, y] = pair[0];
        let [u, v] = pair[1];
        if (y > point[1]) == (v > point[1]) {
            inside
        } else {
            inside ^ (point[0] < x + (point[1] - y) * (u - x) / (v - y))
        }
    })
}

fn polygons(parts: &[&[Point]]) -> Result<Value> {
    let areas = parts
        .iter()
        .map(|ring| {
            if ring.len() < 4 || ring.first() != ring.last() {
                return Err("Shapefile polygon rings must close and contain three vertices.");
            }
            let [origin_x, origin_y] = ring[0];
            let area = ring
                .windows(2)
                .map(|pair| {
                    (pair[0][0] - origin_x) * (pair[1][1] - origin_y)
                        - (pair[1][0] - origin_x) * (pair[0][1] - origin_y)
                })
                .sum::<f64>();
            if !area.is_finite() || area == 0.0 {
                return Err("Shapefile polygon has a degenerate ring.");
            }
            Ok(area)
        })
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let mut exteriors = parts
        .iter()
        .zip(&areas)
        .filter(|(_, area)| **area < 0.0)
        .map(|(&ring, &area)| {
            (
                area.abs(),
                ring,
                vec![ring.iter().copied().rev().collect::<Vec<_>>()],
            )
        })
        .collect::<Vec<_>>();
    for (&ring, &area) in parts.iter().zip(&areas) {
        if area < 0.0 {
            continue;
        }
        let polygon = exteriors
            .iter_mut()
            .filter(|(_, outer, _)| contains(outer, ring[0]))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .ok_or("A Shapefile hole has no exterior ring.")?;
        polygon.2.push(ring.iter().copied().rev().collect());
    }
    let mut polygons = exteriors
        .into_iter()
        .map(|polygon| polygon.2)
        .collect::<Vec<_>>();
    if polygons.len() == 1 {
        Ok(json!({"type":"Polygon","coordinates":polygons.remove(0)}))
    } else {
        Ok(json!({"type":"MultiPolygon","coordinates":polygons}))
    }
}

fn shape(bytes: &[u8], kind: usize) -> Result<(Value, usize)> {
    if kind == 0 {
        return Ok((Value::Null, 0));
    }
    match kind % 10 {
        1 => Ok((
            json!({"type":"Point","coordinates":point_list(bytes, 4, 1)?[0]}),
            1,
        )),
        8 => {
            let count = le(bytes, 36)?;
            Ok((
                json!({"type":"MultiPoint","coordinates":point_list(bytes, 40, count)?}),
                count,
            ))
        }
        3 | 5 => {
            let parts = le(bytes, 36)?;
            let count = le(bytes, 40)?;
            if !(1..=2048).contains(&parts) || count > MAX_POINTS {
                return Err("Use shapes with at most 2048 parts and 300,000 vertices.".into());
            }
            let mut offsets = (0..parts)
                .map(|index| le(bytes, 44 + index * 4))
                .collect::<Result<Vec<_>>>()?;
            offsets.push(count);
            if offsets[0] != 0 || offsets.windows(2).any(|part| part[1] <= part[0]) {
                return Err(
                    "Shapefile parts must be ordered, non-empty and within the vertex array."
                        .into(),
                );
            }
            let points = point_list(bytes, 44 + parts * 4, count)?;
            let parts = offsets
                .windows(2)
                .map(|offset| &points[offset[0]..offset[1]])
                .collect::<Vec<_>>();
            let geometry = if kind % 10 == 5 {
                polygons(&parts)?
            } else {
                if parts.iter().any(|part| part.len() < 2) {
                    return Err("A Shapefile line requires at least two vertices.".into());
                }
                if parts.len() == 1 {
                    json!({"type":"LineString","coordinates":parts[0]})
                } else {
                    json!({"type":"MultiLineString","coordinates":parts})
                }
            };
            Ok((geometry, count))
        }
        _ => Err("Use Point, MultiPoint, PolyLine or Polygon Shapefile records.".into()),
    }
}

struct Dbase<'a> {
    attributes: Vec<(&'a str, u8, usize)>,
    first_record: usize,
    count: usize,
    width: usize,
    bytes: &'a [u8],
}

impl<'a> Dbase<'a> {
    fn new(bytes: &'a [u8]) -> Result<Self> {
        let count = le(bytes, 4)?;
        let first_record = u16::from_le_bytes(segment(bytes, 8, 2)?.try_into()?) as usize;
        let width = u16::from_le_bytes(segment(bytes, 10, 2)?.try_into()?) as usize;
        let Some(descriptors) = bytes.get(32..first_record.saturating_sub(1)) else {
            return Err("Truncated dBASE descriptors.".into());
        };
        if bytes.get(first_record.saturating_sub(1)) != Some(&0x0d)
            || count > MAX_FEATURES
            || descriptors.len() % 32 != 0
            || descriptors.len() / 32 > 256
        {
            return Err("Use a dBASE table with at most 25,000 records and 256 fields.".into());
        }
        let mut seen = BTreeSet::new();
        let mut attributes = Vec::new();
        for raw in descriptors.as_chunks::<32>().0 {
            let stop = raw[..11].iter().position(|&byte| byte == 0).unwrap_or(11);
            let name = std::str::from_utf8(&raw[..stop])?.trim_end();
            if name.is_empty() || !seen.insert(name) || raw[16] == 0 {
                return Err("A dBASE field has an invalid name or width.".into());
            }
            attributes.push((name, raw[11], usize::from(raw[16])));
        }
        if 1 + attributes.iter().map(|item| item.2).sum::<usize>() != width {
            return Err("dBASE fields do not match the declared row length.".into());
        }
        segment(bytes, first_record, count * width)?;
        Ok(Self {
            attributes,
            first_record,
            count,
            width,
            bytes,
        })
    }

    fn properties(&self, row: usize) -> Result<Option<Value>> {
        if row >= self.count {
            return Err("Shapefile has more geometry records than dBASE attributes.".into());
        }
        let raw = segment(self.bytes, self.first_record + row * self.width, self.width)?;
        match raw[0] {
            b'*' => return Ok(None),
            b' ' => {}
            _ => return Err("Unknown dBASE row deletion flag.".into()),
        }
        let mut index = 1;
        let mut values = Map::new();
        for &(name, kind, width) in &self.attributes {
            let bytes = &raw[index..index + width];
            index += width;
            let mut encoding = "utf-8";
            let text = std::str::from_utf8(bytes)
                .map(str::to_owned)
                .unwrap_or_else(|_| {
                    encoding = "latin-1 fallback";
                    bytes.iter().map(|&byte| char::from(byte)).collect()
                });
            let trimmed = text.trim_matches([' ', '\0']);
            let value = match (kind, trimmed) {
                (_, "") | (b'L', "?") => Value::Null,
                (b'N' | b'F', _) => trimmed
                    .parse::<i64>()
                    .map(|n| json!(n))
                    .or_else(|_| {
                        trimmed.parse::<f64>().map(|n| {
                            if n.is_finite() {
                                json!(n)
                            } else {
                                json!(trimmed)
                            }
                        })
                    })
                    .unwrap_or_else(|_| json!(trimmed)),
                (b'L', "T" | "t" | "Y" | "y") => json!(true),
                (b'L', "F" | "f" | "N" | "n") => json!(false),
                _ => json!(trimmed),
            };
            values.insert(
                name.into(),
                json!({"value":value, "raw_text":text, "encoding":encoding}),
            );
        }
        Ok(Some(Value::Object(values)))
    }
}

pub(super) fn extract(shp: &Path, dbf: &Path, prj: &Path) -> Result<Value> {
    let geometry = source(shp)?;
    let data = source(dbf)?;
    let projection = source(prj)?;
    let crs = std::str::from_utf8(&projection)?.trim();
    if crs.is_empty() || crs.len() > 32_000 {
        return Err("Choose an explicit WKT projection file.".into());
    }
    if be(&geometry, 0)? != 9994
        || le(&geometry, 28)? != 1000
        || be(&geometry, 24)? * 2 != geometry.len()
    {
        return Err("Invalid Shapefile header or file length.".into());
    }
    let kind = le(&geometry, 32)?;
    if !matches!(
        kind,
        0 | 1 | 3 | 5 | 8 | 11 | 13 | 15 | 18 | 21 | 23 | 25 | 28
    ) {
        return Err("Choose a point, line or polygon Shapefile.".into());
    }
    let mut input = geometry.get(100..).ok_or("Incomplete Shapefile header.")?;
    let dbf = Dbase::new(&data)?;
    let mut features = Vec::new();
    let mut row = 0;
    let mut n_vertices = 0;
    let mut omitted_deleted_records = 0;
    while !input.is_empty() {
        let number = be(input, 0)?;
        let length = be(input, 4)? * 2;
        let record = segment(input, 8, length)?;
        let actual = le(record, 0)?;
        if number != row + 1 || (actual != kind && actual != 0) {
            return Err("Geometry and dBASE record order or geometry type does not agree.".into());
        }
        if let Some(properties) = dbf.properties(row)? {
            let (geometry, count) = shape(record, actual)?;
            n_vertices += count;
            if n_vertices > MAX_POINTS {
                return Err("Select a Shapefile subset with at most 300,000 vertices.".into());
            }
            features.push(json!({"id":number,"geometry":geometry,"properties":properties}));
        } else {
            omitted_deleted_records += 1;
        }
        input = &input[8 + length..];
        row += 1;
    }
    if row != dbf.count {
        return Err("Shapefile and dBASE record counts differ.".into());
    }
    receipt(
        "esri-shapefile-xy-dbase/1",
        &digest(&geometry),
        json!({
            "files_sha256":{"shp":digest(&geometry),"dbf":digest(&data),"prj":digest(&projection)},
            "source_crs_wkt":crs, "source_shape_type":kind,
            "features":features, "deleted_records":omitted_deleted_records,
            "coordinate_basis":"XY in source CRS",
        }),
    )
}

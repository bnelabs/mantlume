//! Geographic file formats and publication as verified atlas layers.

use super::{las, tabular, xml};
use crate::{
    experiment::{field, label, list},
    json::{self, Value},
    packs::{self, Pack, point_import::VectorFile, public_data::INGEST_SOURCE_FILE, sha256_hex},
};
use std::{collections::BTreeMap, path::Path};

#[path = "gml.rs"]
mod gml;

const VERSION: &str = "spatial-file-ingest/v1";
type Position = (f64, f64);
type Part = (u32, Vec<Position>);

struct Shape {
    kind: &'static str,
    parts: Vec<Part>,
}

struct Record {
    shape: Shape,
    original: Value,
    source_index: usize,
}

pub(super) fn position(lon: f64, lat: f64) -> Result<Position, String> {
    if packs::valid_coordinate(lat, lon) {
        let positive_zero = |v: f64| if v == 0.0 { 0.0 } else { v };
        return Ok((positive_zero(lon), positive_zero(lat)));
    }
    Err("Use longitude within ±180° and latitude within ±90°.".into())
}

fn point(value: &Value) -> Result<Position, String> {
    let numbers = list(value, "position", 2, 4)?;
    let coord = |index: usize| {
        numbers[index]
            .number()
            .ok_or("Coordinates must be numbers.")
    };
    position(coord(0)?, coord(1)?)
}

fn line(value: &Value, ring: bool) -> Result<Vec<Position>, String> {
    let minimum = if ring { 4 } else { 2 };
    let points = list(value, "coordinates", minimum, 1_000_000)?
        .iter()
        .map(point)
        .collect::<Result<Vec<_>, _>>()?;
    if ring && (points.first() != points.last()) {
        return Err("Polygon rings must close explicitly.".into());
    }
    Ok(points)
}

fn geometry(value: &Value) -> Result<Shape, String> {
    let kind = label(value, "type")?;
    let coords = field(value, "coordinates")?;
    let mut shape = Shape {
        kind: "points",
        parts: Vec::new(),
    };
    match kind {
        "Point" => shape.parts.push((0, vec![point(coords)?])),
        "MultiPoint" => {
            for coord in list(coords, "point coordinates", 1, 1_000_000)? {
                shape.parts.push((0, vec![point(coord)?]));
            }
        }
        "LineString" => {
            shape.kind = "lines";
            shape.parts.push((0, line(coords, false)?));
        }
        "MultiLineString" => {
            shape.kind = "lines";
            for part in list(coords, "line parts", 1, 100_000)? {
                shape.parts.push((0, line(part, false)?));
            }
        }
        "Polygon" | "MultiPolygon" => {
            shape.kind = "polygons";
            let polygons = if kind == "Polygon" {
                std::slice::from_ref(coords)
            } else {
                list(coords, "polygons", 1, 100_000)?
            };
            for (group, polygon) in polygons.iter().enumerate() {
                for ring in list(polygon, "polygon rings", 1, 100_000)? {
                    shape.parts.push((group as u32, line(ring, true)?));
                }
            }
        }
        _ => return Err(format!("Unsupported geographic geometry {kind}.")),
    }
    Ok(shape)
}

fn geometries(value: &Value, records: &mut Vec<Shape>) -> Result<(), String> {
    if *value == Value::Null {
        records.push(Shape {
            kind: "points",
            parts: Vec::new(),
        });
    } else if label(value, "type")? == "GeometryCollection" {
        for item in list(field(value, "geometries")?, "geometries", 1, 100_000)? {
            geometries(item, records)?;
        }
    } else {
        records.push(geometry(value)?);
    }
    Ok(())
}

fn geojson(text: &str) -> Result<Vec<Record>, String> {
    let document = json::parse(text)?;
    if label(&document, "type")? != "FeatureCollection" || document.get("crs").is_some() {
        return Err(
            "Use an RFC 7946 FeatureCollection with longitude, latitude coordinates.".into(),
        );
    }
    let features = list(field(&document, "features")?, "features", 1, 100_000)?;
    let mut records = Vec::new();
    for (index, feature) in features.iter().enumerate() {
        if label(feature, "type")? != "Feature" {
            return Err(format!("Record {} is not a GeoJSON Feature.", index + 1));
        }
        let properties = field(feature, "properties")?.clone();
        if !matches!(properties, Value::Object(_) | Value::Null) {
            return Err(format!(
                "Record {} needs object or null properties.",
                index + 1
            ));
        }
        let original = Value::object([
            ("id", feature.get("id").unwrap_or(&Value::Null).clone()),
            ("properties", properties),
        ]);
        let mut shapes = Vec::new();
        geometries(field(feature, "geometry")?, &mut shapes)
            .map_err(|error| format!("GeoJSON feature {}: {error}", index + 1))?;
        records.extend(shapes.into_iter().map(|shape| Record {
            shape,
            original: original.clone(),
            source_index: index + 1,
        }));
    }
    Ok(records)
}

fn coordinate_value(text: &str, separator: Option<char>) -> Result<Value, String> {
    fn value(text: &str) -> Result<Value, String> {
        text.trim()
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite())
            .map(Value::from)
            .ok_or_else(|| format!("Invalid coordinate ordinate {text}."))
    }
    let position = if let Some(separator) = separator {
        text.split(separator)
            .map(value)
            .collect::<Result<Vec<_>, _>>()?
    } else {
        text.split_whitespace()
            .map(value)
            .collect::<Result<Vec<_>, _>>()?
    };
    Ok(Value::Array(position))
}

fn wkt_list(text: &mut &str, depth: usize) -> Result<Value, String> {
    *text = text
        .trim_start()
        .strip_prefix('(')
        .ok_or("Expected a WKT opening parenthesis.")?;
    let mut elements = Vec::new();
    loop {
        *text = text.trim_start();
        if depth > 1 {
            elements.push(wkt_list(text, depth - 1)?);
        } else {
            let end = text
                .find([',', ')'])
                .ok_or("Unclosed WKT coordinate group.")?;
            elements.push(coordinate_value(&text[..end], None)?);
            *text = &text[end..];
        }
        *text = text.trim_start();
        if let Some(rest) = text.strip_prefix(')') {
            *text = rest;
            break;
        }
        *text = text
            .strip_prefix(',')
            .ok_or("Expected a WKT coordinate separator.")?;
    }
    Ok(Value::Array(elements))
}

pub(super) fn wkt(text: &str) -> Result<Value, String> {
    let text = text.trim();
    let prefix = text
        .find('(')
        .ok_or("WKT needs a geometry with coordinates.")?;
    let name = text[..prefix].trim().to_ascii_uppercase();
    let name = name.strip_prefix("SRID=4326;").unwrap_or(&name).trim();
    let base = name
        .strip_suffix(" ZM")
        .or_else(|| name.strip_suffix(" Z"))
        .or_else(|| name.strip_suffix(" M"))
        .unwrap_or(name);
    let mut tail = &text[prefix..];
    let (kind, depth) = match base {
        "POINT" => ("Point", 1),
        "MULTIPOINT" => (
            "MultiPoint",
            if tail[1..].trim_start().starts_with('(') {
                2
            } else {
                1
            },
        ),
        "LINESTRING" => ("LineString", 1),
        "MULTILINESTRING" => ("MultiLineString", 2),
        "POLYGON" => ("Polygon", 2),
        "MULTIPOLYGON" => ("MultiPolygon", 3),
        _ => return Err(format!("Unsupported WKT geometry {name}.")),
    };
    let mut coordinates = wkt_list(&mut tail, depth)?;
    if !tail.trim().is_empty() {
        return Err("Unexpected trailing WKT text.".into());
    }
    if kind == "Point" {
        coordinates = list(&coordinates, "point location", 1, 1)?[0].clone();
    } else if kind == "MultiPoint" && depth == 2 {
        coordinates = Value::Array(
            list(&coordinates, "points", 1, 100_000)?
                .iter()
                .map(|point| Ok(list(point, "single location", 1, 1)?[0].clone()))
                .collect::<Result<Vec<_>, String>>()?,
        );
    }
    let result = Value::object([("type", kind.into()), ("coordinates", coordinates)]);
    geometry(&result)?;
    Ok(result)
}

fn features(parent: &xml::Element<'_>, name: &str) -> Value {
    let value = parent
        .child(name)
        .map(|node| node.text.trim())
        .filter(|value| !value.is_empty());
    value.map_or(Value::Null, Value::from)
}

fn gpx_position(node: &xml::Element<'_>) -> Result<Position, String> {
    let angle = |key| {
        node.attribute(key)
            .and_then(|v| v.parse::<f64>().ok())
            .ok_or_else(|| format!("GPX point is missing its {key} attribute."))
    };
    position(angle("lon")?, angle("lat")?)
}

fn gpx(text: &str) -> Result<Vec<Record>, String> {
    let root = xml::parse(text)?;
    if root.name != "gpx" {
        return Err("Expected a GPX root element.".into());
    }
    let mut records = Vec::new();
    for (index, node) in root.children.iter().enumerate() {
        let original = Value::object([
            ("name", features(node, "name")),
            ("description", features(node, "desc")),
            ("time", features(node, "time")),
            ("elevation", features(node, "ele")),
        ]);
        let mut parts = Vec::new();
        let kind = match node.name {
            "wpt" => {
                parts.push((0, vec![gpx_position(node)?]));
                "points"
            }
            "rte" | "trk" => {
                let segments = if node.name == "rte" {
                    vec![node]
                } else {
                    node.children
                        .iter()
                        .filter(|child| child.name == "trkseg")
                        .collect()
                };
                for segment in segments {
                    let coords = segment
                        .children
                        .iter()
                        .filter(|child| matches!(child.name, "rtept" | "trkpt"))
                        .map(gpx_position)
                        .collect::<Result<Vec<_>, _>>()?;
                    if coords.len() == 1 {
                        records.push(Record {
                            shape: Shape {
                                kind: "points",
                                parts: vec![(0, coords)],
                            },
                            original: original.clone(),
                            source_index: index + 1,
                        });
                    } else if !coords.is_empty() {
                        parts.push((0, coords));
                    }
                }
                "lines"
            }
            _ => continue,
        };
        if !parts.is_empty() {
            records.push(Record {
                shape: Shape { kind, parts },
                original,
                source_index: index + 1,
            });
        }
    }
    Ok(records)
}

fn kml_coords(node: &xml::Element<'_>) -> Result<Value, String> {
    let coords = node
        .child("coordinates")
        .ok_or("KML geometry is missing coordinates.")?;
    Ok(Value::Array(
        coords
            .text
            .split_whitespace()
            .map(|text| coordinate_value(text, Some(',')))
            .collect::<Result<Vec<_>, _>>()?,
    ))
}

fn kml(text: &str) -> Result<Vec<Record>, String> {
    fn shape(node: &xml::Element<'_>, shapes: &mut Vec<Shape>) -> Result<(), String> {
        let (kind, coordinates) = match node.name {
            "Point" => (
                "Point",
                list(&kml_coords(node)?, "KML point", 1, 1)?[0].clone(),
            ),
            "LineString" => ("LineString", kml_coords(node)?),
            "Polygon" => {
                let rings = ["outerBoundaryIs", "innerBoundaryIs"]
                    .into_iter()
                    .flat_map(|name| node.children.iter().filter(move |child| child.name == name))
                    .map(|ring| {
                        kml_coords(ring.child("LinearRing").ok_or("Missing KML LinearRing.")?)
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                ("Polygon", Value::Array(rings))
            }
            "MultiGeometry" => {
                for child in &node.children {
                    shape(child, shapes)?;
                }
                return Ok(());
            }
            _ => return Ok(()),
        };
        shapes.push(geometry(&Value::object([
            ("type", kind.into()),
            ("coordinates", coordinates),
        ]))?);
        Ok(())
    }

    let root = xml::parse(text)?;
    if root.name != "kml" {
        return Err("Expected a KML root element.".into());
    }
    let mut placemarks = Vec::new();
    root.collect("Placemark", &mut placemarks);
    let mut records = Vec::new();
    for (index, node) in placemarks.into_iter().enumerate() {
        let original = Value::object([
            ("id", node.attribute("id").map_or(Value::Null, Value::from)),
            ("name", features(node, "name")),
            ("description", features(node, "description")),
        ]);
        let mut shapes = Vec::new();
        for child in &node.children {
            shape(child, &mut shapes)?;
        }
        if shapes.is_empty() {
            return Err(format!(
                "KML placemark {} has no supported geometry.",
                index + 1
            ));
        }
        records.extend(shapes.into_iter().map(|shape| Record {
            shape,
            original: original.clone(),
            source_index: index + 1,
        }));
    }
    Ok(records)
}

fn parse_format(
    format: &str,
    bytes: &[u8],
) -> Result<(Vec<Record>, &'static str, &'static str), String> {
    let encoding = tabular::detect_encoding(bytes);
    let text = tabular::decode(bytes, encoding)?;
    let (records, source_crs, record_schema) = match format {
        "geojson" => (geojson(&text)?, "OGC:CRS84", "palikoi-field-record/1"),
        "gpx" => (gpx(&text)?, "WGS84", "palikoi-field-record/1"),
        "kml" => (kml(&text)?, "WGS84", "palikoi-field-record/1"),
        "gml" => (
            gml::records(&text)?,
            "Geographic CRS as declared in each GML geometry or collection envelope",
            "palikoi-field-record/1",
        ),
        "las" => {
            let (log, coords) = las::read(&text)?;
            (
                vec![Record {
                    shape: Shape {
                        kind: "points",
                        parts: coords.map_or_else(Vec::new, |p| vec![(0, vec![p])]),
                    },
                    original: log,
                    source_index: 1,
                }],
                "Source collar decimal degrees, datum as reported",
                las::FORMAT,
            )
        }
        _ => return Err("Choose geojson, gml, gpx, kml or las.".into()),
    };
    if records.is_empty() || records.len() > 100_000 {
        return Err("Use a source with 1–100,000 supported records.".into());
    }
    Ok((records, source_crs, record_schema))
}

#[cfg(target_os = "macos")]
pub(crate) fn preview(format: &str, path: &Path) -> Result<Value, String> {
    let input = super::read_source(path)?;
    let (records, crs, schema) = parse_format(format, &input.bytes)?;
    let mut counts = BTreeMap::new();
    let mut positions = Vec::new();
    let log_summary = if format == "las" {
        records.first().map_or(Value::Null, |record| {
            Value::object(
                [
                    "las_version",
                    "well",
                    "curves",
                    "index_field",
                    "index_unit_as_reported",
                ]
                .into_iter()
                .filter_map(|key| record.original.get(key).map(|value| (key, value.clone()))),
            )
        })
    } else {
        Value::Null
    };
    for record in &records {
        *counts.entry(record.shape.kind).or_insert(0) += 1;
        for (_, part) in &record.shape.parts {
            for &(lon, lat) in part {
                if positions.len() < 200 {
                    positions.push(Value::object([
                        ("longitude", lon.into()),
                        ("latitude", lat.into()),
                        ("source_row", (record.source_index as f64).into()),
                    ]));
                }
            }
        }
    }
    Ok(Value::object([
        ("format", format.into()),
        ("record_schema", schema.into()),
        ("source_sha256", sha256_hex(&input.bytes).into()),
        ("source_crs", crs.into()),
        (
            "features",
            Value::object(
                counts
                    .into_iter()
                    .map(|(key, count)| (key, f64::from(count).into())),
            ),
        ),
        ("sample_positions", Value::Array(positions)),
        ("log_summary", log_summary),
    ]))
}

pub(crate) fn create(format: &str, source: &Path, destination: &Path) -> Result<Value, String> {
    create_pinned(format, source, destination, None)
}

pub(crate) fn create_pinned(
    format: &str,
    source: &Path,
    destination: &Path,
    expected: Option<&str>,
) -> Result<Value, String> {
    let input = super::read_source(source)?;
    let bytes = input.bytes;
    super::verify_selected_bytes(&bytes, expected)?;
    let (records, source_crs, record_schema) = parse_format(format, &bytes)?;
    let encoding = tabular::detect_encoding(&bytes);
    let digest = sha256_hex(&bytes);
    let name = source
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("Use a UTF-8 source filename.")?;
    let mut layers = BTreeMap::new();
    for (index, record) in records.into_iter().enumerate() {
        let attributes = Value::object([
            ("source_index", (record.source_index as f64).into()),
            ("source_sha256", digest.as_str().into()),
            ("algorithm", VERSION.into()),
            ("original", record.original),
        ]);
        if attributes.encode().len() > 262_144 {
            return Err("A normalized vector record exceeds the atlas feature limit.".into());
        }
        layers
            .entry(record.shape.kind)
            .or_insert_with(VectorFile::new)
            .feature(
                (index + 1) as u32,
                [255, 201, 126],
                &attributes,
                &record.shape.parts,
            );
    }
    let source_url = input
        .http
        .as_ref()
        .and_then(|response| response.get("response_url"))
        .and_then(Value::text)
        .unwrap_or("local source file");
    let response = Value::object([
        ("file", INGEST_SOURCE_FILE.into()),
        ("sha256", digest.as_str().into()),
        ("original_filename", name.into()),
        ("source_format", format.into()),
        ("encoding", encoding.into()),
        ("algorithm", VERSION.into()),
        (
            "http_response",
            input.http.as_ref().unwrap_or(&Value::Null).clone(),
        ),
    ]);
    let mut files = vec![(INGEST_SOURCE_FILE.to_owned(), bytes)];
    let mut manifest_layers = Vec::new();
    for (kind, file) in layers {
        let layer = if format == "las" {
            "borehole-logs"
        } else {
            kind
        };
        let filename = format!("{layer}.bin");
        let bytes = file.into_bytes();
        manifest_layers.push(Value::object([
            ("id", layer.into()),
            ("title", layer.into()),
            ("kind", kind.into()),
            ("file", filename.as_str().into()),
            ("file_sha256", sha256_hex(&bytes).into()),
            ("source", name.into()),
            ("source_url", source_url.into()),
            ("source_crs", source_crs.into()),
            ("license", "Unreported by the import command".into()),
            ("coverage", "Local source extent".into()),
            ("scale", "Unreported".into()),
            (
                "description",
                "Original source bytes and transformation retained".into(),
            ),
            ("record_schema", record_schema.into()),
            ("publisher_response", response.clone()),
        ]));
        files.push((filename, bytes));
    }
    let manifest = Value::object([
        ("format", "mantlume-atlas/1".into()),
        ("title", name.into()),
        ("id", format!("ingest-{}", &digest[..24]).into()),
        ("version", "1.0.0".into()),
        ("body", "Earth".into()),
        ("coordinates", "geographic-east-positive".into()),
        ("layers", Value::Array(manifest_layers)),
    ]);
    super::write_pack(
        destination,
        &manifest,
        files
            .iter()
            .map(|(name, bytes)| (name.as_str(), bytes.as_slice())),
        || Pack::open(destination)?.verify(),
    )
}

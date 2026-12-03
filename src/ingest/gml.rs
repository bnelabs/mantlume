//! Geographic GML simple features with explicit CRS axis order.

use super::{Record, coordinate_value, geometry, xml};
use crate::json::Value;

type Element<'a> = xml::Element<'a>;

#[derive(Clone, Copy)]
struct Reference<'a> {
    crs: Option<&'a str>,
    dimension: usize,
}

impl<'a> Reference<'a> {
    fn inherited(self, node: &'a Element<'_>) -> Result<Self, String> {
        let dimension = node
            .attribute("srsDimension")
            .map_or(Ok(self.dimension), |value| {
                value
                    .parse::<usize>()
                    .ok()
                    .filter(|n| matches!(n, 2 | 3))
                    .ok_or("GML geographic coordinates require two or three ordinates.")
            })?;
        Ok(Self {
            crs: node.attribute("srsName").or(self.crs),
            dimension,
        })
    }

    fn lon_lat(self, coordinates: &[Value]) -> Result<Value, String> {
        if coordinates.len() != self.dimension {
            return Err("GML position differs from its declared dimension.".into());
        }
        let crs = self
            .crs
            .ok_or("GML positions require an explicit or inherited srsName.")?;
        let normalized = crs.to_ascii_uppercase();
        let (lon, lat) = if normalized == "CRS:84"
            || normalized == "OGC:CRS84"
            || normalized.ends_with(":CRS84")
            || normalized.ends_with("/CRS84")
        {
            (0, 1)
        } else if normalized.contains(":DEF:CRS:EPSG:") && normalized.ends_with(":4326")
            || normalized.contains("/DEF/CRS/EPSG/") && normalized.ends_with("/4326")
        {
            (1, 0)
        } else {
            return Err(format!(
                "Unsupported or ambiguous GML CRS {crs}. Request CRS84 or the EPSG 4326 URI with declared axes."
            ));
        };
        Ok(Value::Array(vec![
            coordinates[lon].clone(),
            coordinates[lat].clone(),
        ]))
    }
}

fn positions(node: &Element<'_>, inherited: Reference<'_>) -> Result<Vec<Value>, String> {
    let reference = inherited.inherited(node)?;
    let mut points = Vec::new();
    for element in &node.children {
        let reference = reference.inherited(element)?;
        let Value::Array(ordinates) = (match element.name {
            "pos" | "posList" => coordinate_value(&element.text, None)?,
            _ => continue,
        }) else {
            unreachable!("coordinate parser returns an array");
        };
        if element.name == "pos" {
            points.push(reference.lon_lat(&ordinates)?);
            continue;
        }
        if ordinates.len() % reference.dimension != 0
            || element.attribute("count").is_some_and(|count| {
                count.parse::<usize>() != Ok(ordinates.len() / reference.dimension)
            })
        {
            return Err(
                "GML posList differs from its declared position count or dimension.".into(),
            );
        }
        for point in ordinates.chunks_exact(reference.dimension) {
            points.push(reference.lon_lat(point)?);
        }
    }
    Ok(points)
}

fn kind(name: &str) -> Option<&'static str> {
    match name {
        "Point" => Some("Point"),
        "LineString" => Some("LineString"),
        "Polygon" => Some("Polygon"),
        "MultiPoint" => Some("MultiPoint"),
        "MultiLineString" | "MultiCurve" => Some("MultiLineString"),
        "MultiPolygon" | "MultiSurface" => Some("MultiPolygon"),
        _ => None,
    }
}

fn shape(node: &Element<'_>, inherited: Reference<'_>) -> Result<Value, String> {
    let reference = inherited.inherited(node)?;
    let kind = kind(node.name).ok_or("Unsupported GML geometry.")?;
    match kind {
        "Point" => {
            let mut points = positions(node, reference)?;
            if points.len() != 1 {
                return Err("A GML Point requires exactly one position.".into());
            }
            Ok(points.remove(0))
        }
        "LineString" => Ok(Value::Array(positions(node, reference)?)),
        "Polygon" => {
            let ring = |boundary: &Element<'_>| {
                let ring = boundary
                    .child("LinearRing")
                    .ok_or("Use GML LinearRing boundaries.")?;
                Ok::<_, String>(Value::Array(positions(
                    ring,
                    reference.inherited(boundary)?,
                )?))
            };
            let outer = node
                .child("exterior")
                .ok_or("GML Polygon requires an exterior ring.")?;
            let mut rings = vec![ring(outer)?];
            for inner in node
                .children
                .iter()
                .filter(|child| child.name == "interior")
            {
                rings.push(ring(inner)?);
            }
            Ok(Value::Array(rings))
        }
        multi => {
            let expected = match multi {
                "MultiPoint" => "Point",
                "MultiLineString" => "LineString",
                _ => "Polygon",
            };
            let mut pieces = Vec::new();
            for member in &node.children {
                let member_ref = reference.inherited(member)?;
                for child in &member.children {
                    if child.name != expected {
                        return Err(format!("Use only {expected} parts in GML {multi}."));
                    }
                    pieces.push(shape(child, member_ref)?);
                }
            }
            Ok(Value::Array(pieces))
        }
    }
}

fn original(node: &Element<'_>) -> Value {
    Value::object([
        ("name", node.name.into()),
        ("text", node.text.trim().into()),
        (
            "children",
            Value::Array(node.children.iter().map(original).collect()),
        ),
    ])
}

pub(super) fn records(text: &str) -> Result<Vec<Record>, String> {
    let root = xml::parse(text)?;
    if root.name != "FeatureCollection" {
        return Err("Use a GML or WFS FeatureCollection of simple geographic features.".into());
    }
    let mut reference = Reference {
        crs: None,
        dimension: 2,
    }
    .inherited(&root)?;
    if let Some(envelope) = root
        .child("boundedBy")
        .and_then(|node| node.child("Envelope"))
    {
        reference = reference.inherited(envelope)?;
    }
    let members = root
        .children
        .iter()
        .filter(|node| matches!(node.name, "member" | "featureMember" | "featureMembers"))
        .flat_map(|node| &node.children);
    let mut records = Vec::new();
    for (index, feature) in members.enumerate() {
        let feature_ref = reference.inherited(feature)?;
        let mut properties = Vec::new();
        let mut shapes = Vec::new();
        for child in &feature.children {
            let child_ref = feature_ref.inherited(child)?;
            let geometries = std::iter::once(child)
                .chain(child.children.iter())
                .filter(|node| kind(node.name).is_some());
            for node in geometries {
                let node_ref = child_ref.inherited(node)?;
                let coordinates = shape(node, node_ref)?;
                let geographic = Value::object([
                    ("type", kind(node.name).unwrap_or("").into()),
                    ("coordinates", coordinates),
                ]);
                shapes.push((
                    geometry(&geographic)?,
                    node_ref.crs.map_or(Value::Null, Value::from),
                ));
            }
            if kind(child.name).is_none()
                && child.children.iter().all(|node| kind(node.name).is_none())
            {
                properties.push(original(child));
            }
        }
        if shapes.is_empty() {
            return Err(format!(
                "GML feature {} has no supported geometry.",
                index + 1
            ));
        }
        let properties = Value::Array(properties);
        records.extend(shapes.into_iter().map(|(shape, crs)| {
            Record {
                shape,
                source_index: index + 1,
                original: Value::object([
                    (
                        "id",
                        feature
                            .attribute("gml:id")
                            .or_else(|| feature.attribute("fid"))
                            .or_else(|| feature.attribute("id"))
                            .map_or(Value::Null, Value::from),
                    ),
                    ("source_crs", crs),
                    ("type", feature.name.into()),
                    ("properties", properties.clone()),
                ]),
            }
        }));
    }
    Ok(records)
}

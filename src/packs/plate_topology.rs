use crate::geometry::Vec3;
use crate::json::Value;
use std::collections::{BTreeMap, HashSet};
use std::f64::consts::{PI, TAU};

pub(crate) struct Snapshot {
    pub(crate) age: u32,
    pub(crate) plated_surfaces: usize,
    pub(crate) networks: usize,
    pub(crate) boundary_segments: usize,
    pub(crate) segments: Vec<Segment>,
    vertices: usize,
    area: f64,
    length: f64,
    boundary_types: BTreeMap<String, usize>,
}

pub(crate) struct Segment {
    pub(crate) feature_type: String,
    pub(crate) points: Vec<Vec3>,
}

fn points(input: &Value, minimum: usize) -> Result<Vec<Vec3>, String> {
    let Value::Array(points) = input else {
        return Err("Expected topology coordinates.".into());
    };
    if points.len() < minimum {
        return Err("Too few topology vertices.".into());
    }
    points
        .iter()
        .map(|point| {
            if let Value::Array(pair) = point
                && let [Value::Number(lat), Value::Number(lon)] = pair.as_slice()
                && super::valid_coordinate(*lat, *lon)
            {
                return Ok(Vec3::from_geo(*lat, *lon));
            }
            Err("Topology vertices use latitude and east longitude in degrees.".into())
        })
        .collect()
}

fn signed_ring_area(points: &[Vec3]) -> f64 {
    let origin = points[0];
    points[1..]
        .windows(2)
        .map(|pair| {
            let (b, c) = (pair[0], pair[1]);
            2.0 * origin
                .dot(b.cross(c))
                .atan2(1.0 + origin.dot(b) + b.dot(c) + c.dot(origin))
        })
        .sum()
}

fn ring_area(points: &[Vec3]) -> f64 {
    let signed_area = signed_ring_area(points);
    let unsigned = signed_area.abs() % (2.0 * TAU);
    unsigned.min(2.0 * TAU - unsigned)
}

fn ring_contains(ring: &[Vec3], site: Vec3) -> bool {
    let signed_winding: f64 = ring
        .iter()
        .zip(ring.iter().cycle().skip(1))
        .map(|(a, b)| {
            site.dot(a.cross(*b))
                .atan2(a.dot(*b) - site.dot(*a) * site.dot(*b))
        })
        .sum();
    // The antipodal interior has opposite winding. Match the oriented spherical area.
    let area = (signed_ring_area(ring) + TAU).rem_euclid(2.0 * TAU) - TAU;
    signed_winding.abs() > PI && signed_winding.signum() == area.signum()
}

pub(super) fn containing_plate(frame: &Value, site: Vec3) -> Result<Option<u32>, String> {
    use super::plate_model::{array, integer};
    let mut found = None;
    for polygon in array(frame, "polygons")? {
        if polygon.get("kind").and_then(Value::text) != Some("plate")
            || polygon.get("plate_id") == Some(&Value::Null)
        {
            continue;
        }
        let (outer, inner) = array(polygon, "rings")?
            .split_first()
            .ok_or("Missing plate boundary ring.")?;
        if !ring_contains(&points(outer, 3)?, site) {
            continue;
        }
        let mut inside_hole = false;
        for ring in inner {
            inside_hole |= ring_contains(&points(ring, 3)?, site);
        }
        if !inside_hole {
            let plate = integer(polygon, "plate_id")?;
            if found.is_some_and(|previous| previous != plate) {
                return Ok(None);
            }
            found = Some(plate);
        }
    }
    Ok(found)
}

impl Snapshot {
    pub(super) fn read(value: &Value, expected_age: u32, anchor: u32) -> Result<Self, String> {
        use super::plate_model::{array, integer};
        if super::required(value, "format")? != "mantlume-plate-topology/1"
            || integer(value, "age_ma")? != expected_age
            || integer(value, "anchor_plate_id")? != anchor
        {
            return Err(
                "Topology snapshot format, age or anchor differs from the manifest.".into(),
            );
        }
        let mut snapshot = Self {
            age: expected_age,
            plated_surfaces: 0,
            networks: 0,
            boundary_segments: 0,
            segments: Vec::new(),
            vertices: 0,
            area: 0.0,
            length: 0.0,
            boundary_types: BTreeMap::new(),
        };
        let mut feature_ids = HashSet::new();
        let read_feature = |entry| {
            let id = super::required(entry, "feature_id")?;
            let kind = super::required(entry, "feature_type")?;
            if !matches!(entry.get("plate_id"), Some(Value::Null)) {
                integer(entry, "plate_id")?;
            }
            Ok::<_, String>((id, kind))
        };
        for polygon in array(value, "polygons")? {
            let (id, _) = read_feature(polygon)?;
            feature_ids.insert(id);
            match super::required(polygon, "kind")? {
                "plate" => snapshot.plated_surfaces += 1,
                "network" => snapshot.networks += 1,
                _ => return Err("Expected a resolved plate or deformation network.".into()),
            }
            let rings = array(polygon, "rings")?;
            let (exterior, interior) = rings
                .split_first()
                .ok_or("A polygon needs an exterior ring.")?;
            let exterior = points(exterior, 3)?;
            snapshot.vertices += exterior.len();
            let mut area = ring_area(&exterior);
            for ring in interior {
                let ring = points(ring, 3)?;
                snapshot.vertices += ring.len();
                area -= ring_area(&ring);
            }
            if !(-1e-8..=2.0 * PI).contains(&area) {
                return Err(format!("Invalid resolved area for feature {id}."));
            }
            snapshot.area += area.max(0.0);
        }
        for segment in array(value, "segments")? {
            let (_, kind) = read_feature(segment)?;
            let sharing = array(segment, "shared_by")?;
            if sharing.is_empty()
                || sharing.iter().any(|entry| {
                    !entry
                        .get("feature_id")
                        .and_then(Value::text)
                        .is_some_and(|id| feature_ids.contains(id))
                        || !matches!(entry.get("left"), Some(Value::Bool(_)))
                        || !matches!(entry.get("reversed"), Some(Value::Bool(_)))
                })
            {
                return Err(
                    "Topology segments must reference resolved features in the same frame.".into(),
                );
            }
            let points = points(
                segment
                    .get("points")
                    .ok_or("A segment needs coordinates.")?,
                2,
            )?;
            snapshot.vertices += points.len();
            snapshot.length += points
                .windows(2)
                .map(|pair| 2.0 * ((pair[0] - pair[1]).norm() / 2.0).min(1.0).asin())
                .sum::<f64>();
            *snapshot.boundary_types.entry(kind.to_owned()).or_default() += 1;
            snapshot.boundary_segments += 1;
            snapshot.segments.push(Segment {
                feature_type: kind.to_owned(),
                points,
            });
        }
        if snapshot.plated_surfaces == 0 {
            return Err("A topology frame needs resolved plate surfaces.".into());
        }
        Ok(snapshot)
    }

    pub(super) fn summary(&self) -> Value {
        Value::object([
            ("age_ma", (self.age as f64).into()),
            ("resolved_plates", (self.plated_surfaces as f64).into()),
            ("deformation_networks", (self.networks as f64).into()),
            ("boundary_segments", (self.boundary_segments as f64).into()),
            ("vertices", (self.vertices as f64).into()),
            ("summed_polygon_area_steradians", self.area.into()),
            ("summed_segment_arc_radians", self.length.into()),
            (
                "segment_types",
                Value::object(
                    self.boundary_types
                        .iter()
                        .map(|(kind, count)| (kind.as_str(), (*count as f64).into())),
                ),
            ),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spherical_octant_area_survives_orientation_and_dateline() {
        let mut ring = [
            Vec3::from_geo(0.0, 135.0),
            Vec3::from_geo(0.0, -135.0),
            Vec3::from_geo(90.0, 0.0),
        ];
        assert!((ring_area(&ring) - PI / 2.0).abs() < 1e-14);
        ring.reverse();
        assert!((ring_area(&ring) - PI / 2.0).abs() < 1e-14);
    }
}

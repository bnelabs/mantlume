//! Geodesic intersections of a section with source-pinned mapped fault traces.

use crate::{
    data::Body,
    experiment::{Coordinate, Reference},
    geometry::Vec3,
    json::Value,
    packs::{Dataset, Kind},
};

fn angle(a: Vec3, b: Vec3) -> f64 {
    a.cross(b).norm().atan2(a.dot(b))
}

fn on_arc(start: Vec3, end: Vec3, point: Vec3) -> bool {
    (angle(start, point) + angle(point, end) - angle(start, end)).abs() <= 1e-9
}

fn intersect(start: Vec3, end: Vec3, a: Vec3, b: Vec3) -> Option<Vec3> {
    let crossings = start.cross(end).cross(a.cross(b));
    let length = crossings.norm();
    if length <= 1e-12 {
        return None;
    }
    [crossings / length, crossings / -length]
        .into_iter()
        .find(|point| on_arc(start, end, *point) && on_arc(a, b, *point))
}

pub(super) fn crossings(
    start: Coordinate,
    end: Coordinate,
    body: Body,
    layers: &[Reference<'_>],
) -> Result<Value, String> {
    let start = Vec3::from_geo(start.lat, start.lon);
    let end = Vec3::from_geo(end.lat, end.lon);
    let angular = angle(start, end);
    if !(1e-9..std::f64::consts::FRAC_PI_2).contains(&angular) {
        return Err("Fault projection supports a distinct regional section shorter than a quarter of the body circumference.".into());
    }
    let mid = (start + end) / (start + end).norm();
    let (lat, lon) = mid.geo();
    let radius = body.map_radius_m();
    let views =
        crate::project::paper_evidence::windows(Coordinate { lat, lon }, 0.5 * angular + 1e-9);
    let mut rows = Vec::new();
    let mut segment_count = 0;
    for reference in layers {
        let Dataset::Vector(vector) = reference.layer.dataset()? else {
            return Err("Choose atlas line layers for mapped fault projection.".into());
        };
        if vector.kind != Kind::Lines {
            return Err("Choose atlas line layers for mapped fault projection.".into());
        }
        let source = reference.provenance()?;
        let layer_pin = reference.layer.digest()?;
        let manifest_pin = reference.pack.manifest_sha256();
        for feature in vector.visible(&views) {
            let mut distances: Vec<(f64, Vec3)> = Vec::new();
            for part in &feature.parts {
                let mut coordinates = vector
                    .coordinates(part)
                    .map(|(lon, lat)| Vec3::from_geo(lat, lon));
                let Some(mut previous) = coordinates.next() else {
                    continue;
                };
                for next in coordinates {
                    segment_count += 1;
                    if segment_count > 1_000_000 {
                        return Err(
                            "Narrow the study section or choose a smaller fault layer.".into()
                        );
                    }
                    if let Some(point) = intersect(start, end, previous, next) {
                        distances.push((angle(start, point) * radius, point));
                    }
                    previous = next;
                }
            }
            distances.sort_by(|a, b| a.0.total_cmp(&b.0));
            distances.dedup_by(|a, b| (a.0 - b.0).abs() < 0.01);
            for (distance, position) in distances {
                if rows.len() == 4096 {
                    return Err(
                        "Narrow the section to fewer than 4096 mapped fault crossings.".into(),
                    );
                }
                let (latitude, longitude) = position.geo();
                let zero = |angle: f64| if angle == 0.0 { 0.0 } else { angle };
                rows.push((
                    distance,
                    Value::object([
                        ("distance_m", distance.into()),
                        ("latitude", zero(latitude).into()),
                        ("longitude", zero(longitude).into()),
                        ("feature_id", f64::from(feature.id).into()),
                        ("layer", source.clone()),
                        ("layer_sha256", layer_pin.into()),
                        ("manifest_sha256", manifest_pin.into()),
                    ]),
                ));
            }
        }
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    Ok(Value::Array(rows.into_iter().map(|(_, row)| row).collect()))
}

use super::{Model, Vec3, array, integer, number};
use crate::{experiment::fields, json::Value};

const RADIUS_KM: f64 = 6_371.008_8;

fn arc(a: Vec3, b: Vec3) -> f64 {
    a.cross(b).norm().atan2(a.dot(b))
}

fn position(point: Vec3) -> Value {
    let (lat, lon) = point.geo();
    Value::object([("latitude", lat.into()), ("longitude", lon.into())])
}

fn bearing(from: Vec3, to: Vec3) -> Value {
    if arc(from, to) <= 1e-12 {
        return Value::Null;
    }
    let (_, lon) = from.geo();
    let east = Vec3::from_geo(0.0, lon + 90.0);
    let north = east.cross(from);
    to.dot(east)
        .atan2(to.dot(north))
        .to_degrees()
        .rem_euclid(360.0)
        .into()
}

fn closest(point: Vec3, a: Vec3, b: Vec3) -> Vec3 {
    let n = a.cross(b);
    let norm2 = n.dot(n);
    if norm2 > 1e-24 {
        let projection = point - n * (point.dot(n) / norm2);
        if projection.norm() > 1e-12 {
            let q = projection / projection.norm();
            let length = arc(a, b);
            if arc(a, q) + arc(q, b) <= length + 1e-12 {
                return q;
            }
        }
    }
    if a.dot(point) >= b.dot(point) { a } else { b }
}

impl Model {
    pub(crate) fn kinematics(&self, request: &Value, pin: &Value) -> Result<Value, String> {
        fields(request, "plate kinematics", &["points"])?;
        let points = array(request, "points")?;
        if !(1..=64).contains(&points.len()) {
            return Err("Query 1–64 points per plate kinematics request.".into());
        }
        let range = f64::from(self.first)..=f64::from(self.last);
        let mut output = Vec::new();
        let mut cached = None;
        for point in points {
            fields(
                point,
                "kinematics point",
                &[
                    "latitude",
                    "longitude",
                    "plate_id",
                    "older_ma",
                    "younger_ma",
                    "topology_age_ma",
                ],
            )?;
            let lat = number(point, "latitude")?;
            let lon = number(point, "longitude")?;
            if !super::valid_coordinate(lat, lon) {
                return Err("Use present-day latitude ±90° and east longitude ±180°.".into());
            }
            let plate = integer(point, "plate_id")?;
            let older = number(point, "older_ma")?;
            let younger = number(point, "younger_ma")?;
            let topology_age = integer(point, "topology_age_ma")?;
            if !range.contains(&older) || !range.contains(&younger) || older - younger < 1e-5 {
                return Err(
                    "Use an older and younger model age separated by at least 0.00001 Ma.".into(),
                );
            }
            let site = Vec3::from_geo(lat, lon);
            let rotation = |time| {
                self.rotations
                    .total(time, plate, self.anchor)
                    .map(|(r, _)| r)
            };
            let midpoint = 0.5 * (older + younger);
            let delta = ((older - younger) * 0.125).min(0.01);
            let stage = rotation(older)
                .zip(rotation(younger))
                .map(|(past, recent)| {
                    let a = past.apply(site);
                    let b = recent.apply(site);
                    Value::object([
                        ("older_position", position(a)),
                        ("younger_position", position(b)),
                        (
                            "mean_great_circle_speed_mm_yr",
                            (RADIUS_KM * arc(a, b) / (older - younger)).into(),
                        ),
                        ("initial_azimuth_deg", bearing(a, b)),
                        (
                            "pole",
                            past.stage_to(recent)
                                .map_or(Value::Null, |(lat, lon, turn)| {
                                    Value::object([
                                        ("latitude", lat.into()),
                                        ("longitude", lon.into()),
                                        ("rotation_deg", turn.into()),
                                    ])
                                }),
                        ),
                    ])
                })
                .unwrap_or(Value::Null);
            let velocity = rotation(midpoint + delta)
                .zip(rotation(midpoint - delta))
                .map(|(past, recent)| {
                    let a = past.apply(site);
                    let b = recent.apply(site);
                    Value::object([
                        ("sample_age_ma", midpoint.into()),
                        ("difference_interval_myr", (2.0 * delta).into()),
                        (
                            "speed_mm_yr",
                            (RADIUS_KM * arc(a, b) / (2.0 * delta)).into(),
                        ),
                        ("azimuth_deg", bearing(a, b)),
                    ])
                })
                .unwrap_or(Value::Null);
            if cached.as_ref().is_none_or(|(age, _)| *age != topology_age) {
                cached = Some((topology_age, self.read_frame(topology_age)?));
            }
            let (_, (snapshot, raw, frame_pin)) = cached.as_ref().ok_or("Missing topology.")?;
            let coordinates = rotation(f64::from(topology_age)).map(|r| r.apply(site));
            let adjacent = |kind: &str| {
                let Some(p) = coordinates else {
                    return Value::Null;
                };
                let mut best = None;
                for (i, segment) in snapshot.segments.iter().enumerate() {
                    if segment.feature_type != kind {
                        continue;
                    }
                    for ends in segment.points.windows(2) {
                        let q = closest(p, ends[0], ends[1]);
                        let distance = arc(p, q);
                        if best.is_none_or(|(_, _, prior)| distance < prior) {
                            best = Some((i, q, distance));
                        }
                    }
                }
                best.map_or(Value::Null, |(i, q, distance)| {
                    let raw_segment = array(raw, "segments")
                        .ok()
                        .and_then(|segments| segments.get(i));
                    Value::object([
                        ("distance_km", (distance * RADIUS_KM).into()),
                        ("azimuth_deg", bearing(p, q)),
                        ("closest_position", position(q)),
                        ("segment_ordinal_zero_based", (i as f64).into()),
                        (
                            "source_feature_id",
                            raw_segment
                                .and_then(|s| s.get("feature_id"))
                                .cloned()
                                .unwrap_or(Value::Null),
                        ),
                    ])
                })
            };
            output.push(Value::object([
                ("input", point.clone()),
                ("stage_motion", stage),
                ("midpoint_velocity", velocity),
                (
                    "paleo_position_at_topology_age",
                    coordinates.map_or(Value::Null, position),
                ),
                ("topology_sha256", (*frame_pin).into()),
                ("nearest_trench", adjacent("gpml:SubductionZone")),
                ("nearest_ridge", adjacent("gpml:MidOceanRidge")),
            ]));
        }
        Ok(Value::object([
            ("format", "palikoi-plate-kinematics/1".into()), ("pack", pin.clone()), ("model", self.metadata.clone()),
            ("points", Value::Array(output)), ("reference_radius_km", RADIUS_KM.into()),
            ("scope", "Velocities point toward younger ages in the anchored reference frame. Midpoint velocities are centered finite differences and can straddle a rotation routing change.".into()),
        ]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distances_use_spherical_arc_interiors_and_endpoints() {
        let a = Vec3::from_geo(0.0, -20.0);
        let b = Vec3::from_geo(0.0, 20.0);
        let p = Vec3::from_geo(30.0, 10.0);
        let q = closest(p, a, b);
        assert!((arc(p, q).to_degrees() - 30.0).abs() < 1e-12);
        assert!((q.geo().1 - 10.0).abs() < 1e-12);
        assert_eq!(closest(Vec3::from_geo(20.0, 35.0), a, b), b);
    }
}

//! Pinned local survey geometry for the study-area figure.

use crate::{
    experiment::{Coordinate, field, label},
    geometry::Vec3,
    json::Value,
    packs::{Dataset, Kind, Pack},
    project::study,
};

const MAX_VERTICES: usize = 20_000;

struct Projection {
    center: Vec3,
    east: Vec3,
    north: Vec3,
    radius_km: f64,
}

impl Projection {
    fn new(site: Coordinate, radius_m: f64) -> Self {
        let (sin_lat, cos_lat) = site.lat.to_radians().sin_cos();
        let (sin_lon, cos_lon) = site.lon.to_radians().sin_cos();
        Self {
            center: Vec3::from_geo(site.lat, site.lon),
            east: Vec3(-sin_lon, 0.0, cos_lon),
            north: Vec3(-sin_lat * cos_lon, cos_lat, -sin_lat * sin_lon),
            radius_km: radius_m / 1000.0,
        }
    }

    fn point(&self, lon: f64, lat: f64) -> Value {
        let point = Vec3::from_geo(lat, lon);
        let sine = self.center.cross(point).norm();
        let factor = if sine > 1e-12 {
            self.radius_km * sine.atan2(self.center.dot(point)) / sine
        } else {
            self.radius_km
        };
        let axis = |direction| {
            let km = factor * point.dot(direction);
            ((km * 1e8).round() / 1e8).into()
        };
        Value::Array(vec![axis(self.east), axis(self.north)])
    }
}

pub(super) fn site_map(
    project: &Value,
    site: Coordinate,
    radius_m: f64,
    radius_km: f64,
    packs: &[&Pack],
    layers: &[Value],
) -> Result<Value, String> {
    let projection = Projection::new(site, radius_m);
    let views = super::windows(site, 1000.0 * radius_km / radius_m);
    let source = field(field(project, "formation")?, "source")?;
    let layer_id = label(field(source, "layer")?, "id")?;
    let pack_id = label(source, "pack")?;
    let version = label(source, "version")?;
    let pack = packs
        .iter()
        .copied()
        .find(|pack| pack.id == pack_id && pack.version == version)
        .ok_or("Install the mapped formation's pinned source pack.")?;
    let mut records = Vec::new();
    let mut omitted_shapes = 0_u64;
    let mut remaining = MAX_VERTICES;
    let selected = pack.layer(layer_id)?;
    for layer in std::iter::once(selected).chain(
        pack.layers
            .iter()
            .filter(|entry| entry.kind == Kind::Lines && entry.id != selected.id),
    ) {
        let Dataset::Vector(vector) = layer.dataset()? else {
            continue;
        };
        let mut features = vector.visible(&views);
        let anchor_id = project
            .get("formation")
            .and_then(|formation| formation.get("feature_id"))
            .and_then(Value::u64);
        features.sort_by_key(|feature| (Some(u64::from(feature.id)) != anchor_id, feature.id));
        let pin = layer.digest()?;
        for feature in features {
            let count: usize = feature.parts.iter().map(|part| part.count).sum();
            if count > remaining || records.len() == 256 {
                omitted_shapes += 1;
                continue;
            }
            remaining -= count;
            let parts = feature
                .parts
                .iter()
                .map(|part| {
                    Value::Array(
                        vector
                            .coordinates(part)
                            .map(|(lon, lat)| projection.point(lon, lat))
                            .collect(),
                    )
                })
                .collect();
            records.push(Value::object([
                ("layer_id", layer.id.as_str().into()),
                ("layer_sha256", pin.into()),
                ("feature_id", f64::from(feature.id).into()),
                (
                    "kind",
                    if vector.kind == Kind::Areas {
                        "polygons"
                    } else {
                        "lines"
                    }
                    .into(),
                ),
                ("parts", Value::Array(parts)),
            ]));
        }
    }
    let mut points = Vec::new();
    let mut omitted_points = 0_u64;
    for layer in layers {
        for record in study::rows(layer, "points") {
            if points.len() == 384 {
                omitted_points += 1;
                continue;
            }
            let latitude = crate::experiment::number(record, "latitude")?;
            let longitude = crate::experiment::number(record, "longitude")?;
            points.push(Value::object([
                ("position_km", projection.point(longitude, latitude)),
                ("layer_sha256", field(layer, "layer_sha256")?.clone()),
                (
                    "feature_id",
                    field(field(record, "record")?, "feature_id")?.clone(),
                ),
            ]));
        }
    }
    Ok(Value::object([
        ("format", "palikoi-study-map/1".into()),
        (
            "projection",
            "site-centred azimuthal equidistant on the atlas sphere".into(),
        ),
        ("extent_radius_km", radius_km.into()),
        ("source_pack", pack.id.as_str().into()),
        ("source_manifest_sha256", pack.manifest_sha256().into()),
        ("source_scale", selected.scale.as_str().into()),
        ("shapes", Value::Array(records)),
        ("context_points", Value::Array(points)),
        ("omitted_shapes", (omitted_shapes as f64).into()),
        ("omitted_points", (omitted_points as f64).into()),
    ]))
}

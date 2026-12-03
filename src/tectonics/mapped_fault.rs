use crate::{
    data::Body,
    experiment::{fields, label},
    geometry::Vec3,
    json::Value,
    packs::{Dataset, Kind, Pack},
    research::{bounded, count},
};

pub(super) fn strike(pin: &Value, installed: &[&Pack]) -> Result<(f64, Value), String> {
    fields(
        pin,
        "mapped fault trace",
        &[
            "pack",
            "version",
            "layer",
            "manifest_sha256",
            "layer_sha256",
            "feature_id",
            "part_index",
            "segment_index",
            "dip_azimuth_deg",
            "dip_source",
        ],
    )?;
    let pack_id = label(pin, "pack")?;
    let version = label(pin, "version")?;
    let manifest = label(pin, "manifest_sha256")?;
    let mut packs = installed.iter().copied().filter(|p| {
        p.body == Body::Earth
            && p.id == pack_id
            && p.version == version
            && p.manifest_sha256() == manifest
    });
    let pack = packs
        .next()
        .filter(|_| packs.next().is_none())
        .ok_or("Install the uniquely pinned Earth fault pack.")?;
    let layer = pack.layer(label(pin, "layer")?)?;
    if layer.kind != Kind::Lines || layer.digest()? != label(pin, "layer_sha256")? {
        return Err("The fault orientation needs the pinned line layer.".into());
    }
    let Dataset::Vector(vector) = layer.dataset()? else {
        return Err("The fault orientation needs a vector trace.".into());
    };
    let id = count(pin, "feature_id", 0, u32::MAX as usize)? as u32;
    let feature = vector
        .features
        .iter()
        .find(|feature| feature.id == id)
        .ok_or("The pinned fault feature was not found.")?;
    let part = feature
        .parts
        .get(count(pin, "part_index", 0, feature.parts.len())?)
        .ok_or("The trace part index lies outside the chosen feature.")?;
    let index = count(pin, "segment_index", 0, part.count.saturating_sub(1))?;
    let mut vertices = vector.coordinates(part).skip(index);
    let a = vertices.next().ok_or("Missing first trace vertex.")?;
    let b = vertices.next().ok_or("Missing second trace vertex.")?;
    let start = Vec3::from_geo(a.1, a.0);
    let end = Vec3::from_geo(b.1, b.0);
    if start.cross(end).norm() < 1e-10 {
        return Err("Select a trace segment with two distinct, nearby vertices.".into());
    }
    let east = Vec3::from_geo(0.0, a.0 + 90.0);
    let north = east.cross(start);
    let bearing = end.dot(east).atan2(end.dot(north)).to_degrees();
    let dip_azimuth = bounded(pin, "dip_azimuth_deg", 0.0, 360.0)?;
    let alignment = ((dip_azimuth - bearing - 90.0).to_radians()).cos();
    if alignment.abs() < 0.5 {
        return Err(
            "Choose a measured dip direction consistent with the selected trace segment.".into(),
        );
    }
    let azimuth = (bearing + if alignment < 0.0 { 180.0 } else { 0.0 }).rem_euclid(360.0);
    let position = |(lon, lat): (f64, f64)| {
        Value::object([("latitude", lat.into()), ("longitude", lon.into())])
    };
    Ok((
        azimuth,
        Value::object([
            ("strike_deg", azimuth.into()),
            (
                "trace_segment",
                Value::Array(vec![position(a), position(b)]),
            ),
            ("feature", vector.properties(feature)),
            ("layer_source_url", layer.source_url.as_str().into()),
            ("dip_source", label(pin, "dip_source")?.into()),
        ]),
    ))
}

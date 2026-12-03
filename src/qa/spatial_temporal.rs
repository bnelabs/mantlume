//! Spatial and stratigraphic checks use explicit coordinates and source context.

use super::{Checks, Row, Severity, Table};
use crate::{
    geometry::Vec3,
    json::Value,
    packs::{self, Dataset, Kind, Pack},
};
use std::collections::{BTreeMap, BTreeSet};

fn in_region(row: (f64, f64), bounds: [f64; 4]) -> bool {
    let (lat, lon) = row;
    let [west, south, east, north] = bounds;
    (south..=north).contains(&lat)
        && if west <= east {
            (west..=east).contains(&lon)
        } else {
            lon >= west || lon <= east
        }
}

fn coordinate(row: &Row<'_>, key: Option<&str>) -> Option<f64> {
    let key = key?;
    row.observed(key)
        .or_else(|| row.cell(key).get("raw")?.text()?.trim().parse::<f64>().ok())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lithology {
    Pelite,
    FelsicIgneous,
    MaficIgneous,
    MarineFossil,
}

fn lithology(text: &str) -> Option<Lithology> {
    let words: Vec<_> = text
        .split(|ch: char| !ch.is_alphabetic())
        .filter(|word| !word.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    let one_of = |names: &[&str]| words.iter().any(|word| names.contains(&word.as_str()));
    let types = [
        (
            Lithology::Pelite,
            one_of(&["pelite", "metapelite", "pelitic", "metapelitic"]),
        ),
        (
            Lithology::FelsicIgneous,
            one_of(&["granite", "granodiorite", "rhyolite", "tonalite"]),
        ),
        (
            Lithology::MaficIgneous,
            one_of(&["basalt", "gabbro", "dolerite", "diabase"]),
        ),
        (
            Lithology::MarineFossil,
            one_of(&["marine"]) && one_of(&["fossil", "fossils"]),
        ),
    ];
    let mut nonempty = types
        .iter()
        .filter(|(_, present)| *present)
        .map(|(class, _)| *class);
    let first = nonempty.next()?;
    nonempty.next().is_none().then_some(first)
}

fn contradiction(
    row: &Row<'_>,
    table: &Table<'_>,
    location: (f64, f64),
    packs: &[&Pack],
) -> Result<Option<Value>, String> {
    let Some(raw) = table.role("lithology").and_then(|key| row.text(key)) else {
        return Ok(None);
    };
    let Some(sample_class) = lithology(raw) else {
        return Ok(None);
    };
    let mut candidates = Vec::new();
    let mut agreement = false;
    for pack in packs.iter().filter(|pack| pack.body == table.body) {
        for layer in pack.layers.iter().filter(|layer| layer.kind == Kind::Areas) {
            let Dataset::Vector(vector) = layer.dataset()? else {
                continue;
            };
            for feature in vector.containing(location.0, location.1).take(64) {
                let props = vector.properties(feature);
                let attributes = props.get("attributes").unwrap_or(&props);
                let mapped = ["lithology", "rock_type", "unit", "label", "name"]
                    .into_iter()
                    .filter_map(|key| attributes.get(key).and_then(Value::text))
                    .find_map(|text| lithology(text).map(|class| (text, class)));
                let Some((description, map_class)) = mapped else {
                    continue;
                };
                if map_class == sample_class {
                    agreement = true;
                } else if matches!(sample_class, Lithology::Pelite | Lithology::MarineFossil)
                    && matches!(
                        map_class,
                        Lithology::FelsicIgneous | Lithology::MaficIgneous
                    )
                {
                    candidates.push(Value::object([
                        ("sample_description", raw.into()),
                        ("mapped_description", description.into()),
                        ("pack_id", pack.id.as_str().into()),
                        ("version", pack.version.as_str().into()),
                        ("manifest_sha256", pack.manifest_sha256().into()),
                        ("layer", layer.id.as_str().into()),
                        ("layer_sha256", layer.digest()?.into()),
                        ("feature_id", f64::from(feature.id).into()),
                        ("map_scale", layer.scale.as_str().into()),
                    ]));
                }
            }
        }
    }
    Ok((!agreement && !candidates.is_empty()).then_some(Value::Array(candidates)))
}

fn depth_checks(table: &Table<'_>, checks: &mut Checks) {
    let top = table.role("top_depth");
    let bottom = table.role("bottom_depth");
    let depth = table.role("measured_depth").or(top);
    let age = table.role("age");
    let hole = table.role("borehole_id");
    let measured = |row: &Row<'_>, key: Option<&str>| -> Option<f64> {
        let key = key?;
        (row.cell(key).get("unit")?.text()? == "m")
            .then(|| row.observed(key))
            .flatten()
    };
    let mut intervals: BTreeMap<&str, Vec<(f64, f64, u64)>> = BTreeMap::new();
    let mut ages: BTreeMap<&str, Vec<(f64, f64, u64)>> = BTreeMap::new();
    for row in &table.rows {
        let group = hole.and_then(|key| row.text(key)).unwrap_or("");
        if let (Some(top), Some(bottom)) = (measured(row, top), measured(row, bottom)) {
            if top > bottom {
                checks.add(
                    ("depth-inversion", "stratigraphy", Severity::Blocker),
                    &[row.index],
                    (top - bottom).into(),
                    0.0.into(),
                    (
                        "The interval top is deeper than its bottom.",
                        "Check depth references and the order of the interval endpoints.",
                    ),
                );
            } else {
                intervals
                    .entry(group)
                    .or_default()
                    .push((top, bottom, row.index));
            }
        }
        if let (Some(depth), Some(age)) = (
            measured(row, depth),
            age.and_then(|key| {
                (row.cell(key).get("unit")?.text()? == "Ma")
                    .then(|| row.observed(key))
                    .flatten()
            }),
        ) {
            ages.entry(group).or_default().push((depth, age, row.index));
        }
    }
    for rows in intervals.values_mut() {
        rows.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
        let mut deepest: Option<(f64, u64)> = None;
        for &(top, bottom, index) in rows.iter() {
            if let Some((prior, prior_row)) = deepest
                && top < prior
            {
                checks.add(
                    ("depth-overlap", "stratigraphy", Severity::Warning),
                    &[prior_row, index],
                    (prior - top).into(),
                    0.0.into(),
                    (
                        "Depth intervals overlap within this borehole group.",
                        "Review overlapping core runs and any differing depth references.",
                    ),
                );
            }
            if deepest.is_none_or(|(prior, _)| bottom > prior) {
                deepest = Some((bottom, index));
            }
        }
    }
    for rows in ages.values_mut() {
        rows.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.2.cmp(&b.2)));
        for pair in rows.windows(2) {
            let [(top, young, a), (bottom, old, b)] = pair else {
                continue;
            };
            if bottom > top && old < young {
                checks.add(
                    ("age-depth-order", "stratigraphy", Severity::Warning),
                    &[*a, *b],
                    (young - old).into(),
                    0.0.into(),
                    (
                        "A deeper dated horizon reports a younger age.",
                        "Review stratigraphic ordering, dating uncertainty and reworking.",
                    ),
                );
            }
        }
    }
}

pub(super) fn screen(
    table: &Table<'_>,
    packs: &[&Pack],
    checks: &mut Checks,
) -> Result<Value, String> {
    let lat = table.role("latitude");
    let lon = table.role("longitude");
    let region = if let Some(Value::Array(bounds)) = table.metadata.get("region_bounds") {
        match bounds.as_slice() {
            [west, south, east, north] => west
                .number()
                .zip(south.number())
                .zip(east.number().zip(north.number()))
                .filter(|((w, s), (e, n))| {
                    packs::valid_coordinate(*s, *w) && packs::valid_coordinate(*n, *e) && s <= n
                })
                .map(|((w, s), (e, n))| [w, s, e, n]),
            _ => None,
        }
    } else {
        None
    };
    let mut points = Vec::new();
    let mut valid = Vec::new();
    let mut duplicates = BTreeSet::new();
    let mut bins = BTreeMap::<(i64, i64, i64), (Vec3, u64)>::new();
    let distance_m = 10.0;
    let width = distance_m / (table.body.map_radius_m() * 3.0_f64.sqrt());
    for row in &table.rows {
        let (Some(y), Some(x)) = (coordinate(row, lat), coordinate(row, lon)) else {
            continue;
        };
        let location = (y, x);
        let in_bounds = packs::valid_coordinate(y, x)
            && region.is_none_or(|bounds| in_region(location, bounds));
        if !in_bounds
            && packs::valid_coordinate(x, y)
            && region.is_none_or(|bounds| in_region((x, y), bounds))
        {
            checks.add(
                ("possible-axis-swap", "spatial", Severity::Warning),
                &[row.index],
                Value::Array(vec![y.into(), x.into()]),
                "valid coordinate order in study extent".into(),
                (
                    "The reversed axis order fits the coordinate bounds.",
                    "Confirm the original CRS and latitude/longitude order.",
                ),
            );
        }
        if !packs::valid_coordinate(y, x) {
            checks.add(
                ("invalid-coordinate", "spatial", Severity::Blocker),
                &[row.index],
                Value::Array(vec![y.into(), x.into()]),
                "latitude ±90°, longitude ±180°".into(),
                (
                    "The coordinate lies outside geographic bounds.",
                    "Check the axis order and coordinate reference system.",
                ),
            );
            continue;
        }
        let mut state = "valid";
        if x == 0.0 && y == 0.0 {
            state = "null-island";
            checks.add(("null-island", "spatial", Severity::Warning), &[row.index], 0.0.into(),
                "latitude and longitude both zero".into(), ("A record lies at (0°, 0°), a common coordinate placeholder.",
                    "Check the field record and preserve coordinates that were actually measured there."));
        } else if !in_bounds {
            state = "outside-region";
        }
        if let Some(metric) = contradiction(row, table, location, packs)? {
            state = "map-contradiction";
            checks.add(("map-unit-contradiction", "spatial", Severity::Warning), &[row.index],
                metric, "compatible observed and mapped classes".into(),
                ("The sample description conflicts with a mapped rock class at its location.",
                    "Review the map scale, coordinate uncertainty and the possibility of a different sampled unit."));
        }
        let vector = Vec3::from_geo(y, x);
        let [a, b, c] = [vector.0, vector.1, vector.2].map(|value| (value / width).floor() as i64);
        for i in a - 2..=a + 2 {
            for j in b - 2..=b + 2 {
                for k in c - 2..=c + 2 {
                    if let Some((prior, index)) = bins.get(&(i, j, k))
                        && (*prior - vector).norm() * table.body.map_radius_m() <= distance_m
                    {
                        duplicates.insert(*index);
                        duplicates.insert(row.index);
                    }
                }
            }
        }
        bins.entry((a, b, c)).or_insert((vector, row.index));
        valid.push((y, x, row.index));
        points.push((row.sample, y, x, row.index, state));
    }
    if !duplicates.is_empty() {
        let rows: Vec<_> = duplicates.iter().copied().collect();
        checks.add(
            ("near-duplicate-coordinate", "spatial", Severity::Advisory),
            &rows,
            (rows.len() as f64).into(),
            distance_m.into(),
            (
                "These locations are within 10 m of another observation.",
                "Check whether each position represents a duplicate or an intentional repeat.",
            ),
        );
    }
    let quantization = if valid.len() >= 5 {
        [0.1_f64, 0.01].into_iter().find(|step| {
            valid.iter().all(|&(lat, lon, _)| {
                [lat, lon]
                    .into_iter()
                    .all(|angle| (angle / step - (angle / step).round()).abs() <= 1e-6)
            }) && valid
                .iter()
                .map(|(lat, lon, _)| ((lat / step).round() as i64, (lon / step).round() as i64))
                .collect::<BTreeSet<_>>()
                .len()
                >= 5
        })
    } else {
        None
    };
    if let Some(step) = quantization {
        checks.add(
            ("coordinate-quantization", "spatial", Severity::Advisory),
            &valid.iter().map(|(_, _, row)| *row).collect::<Vec<_>>(),
            step.into(),
            "all points align on a degree grid".into(),
            (
                "The reported locations align on a coarse geographic grid.",
                "Check the publisher's coordinate resolution before reporting spatial precision.",
            ),
        );
    }
    depth_checks(table, checks);
    let points = points
        .into_iter()
        .map(|(sample, lat, lon, row, state)| {
            let state = if state != "valid" {
                state
            } else if duplicates.contains(&row) {
                "duplicate"
            } else if quantization.is_some() {
                "quantized"
            } else {
                "valid"
            };
            Value::object([
                ("sample_id", sample.into()),
                ("latitude_deg", lat.into()),
                ("longitude_deg", lon.into()),
                ("source_row", (row as f64).into()),
                ("status", state.into()),
            ])
        })
        .collect();
    Ok(Value::object([
        ("points", Value::Array(points)),
        (
            "quantization_deg",
            quantization.map_or(Value::Null, Value::from),
        ),
        ("body_radius_m", table.body.map_radius_m().into()),
    ]))
}

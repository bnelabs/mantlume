//! Source-pinned time context derived from measured ages and modeled events.

use super::citation;
use crate::{
    data::Body,
    experiment::{Coordinate, field, label, locate, number},
    json::Value,
    packs::Pack,
    project::study::{digest, rows},
    timescale,
};
use std::collections::BTreeSet;

const ICS: &str = "https://stratigraphy.org/news/156";

fn entry(
    id: &str,
    age: f64,
    uncertainty: Option<f64>,
    kind: &str,
    reference: &str,
    evidence: &Value,
) -> Value {
    Value::object([
        ("id", id.into()),
        ("kind", kind.into()),
        ("age_ma", age.into()),
        (
            "uncertainty_2sigma_ma",
            uncertainty.map_or(Value::Null, Value::from),
        ),
        ("reference_id", reference.into()),
        ("record_sha256", digest(evidence).into()),
    ])
}

fn timeline(
    mut events: Vec<Value>,
    site: Option<Coordinate>,
    packs: &[&Pack],
    references: &mut Vec<Value>,
) -> Result<Option<Value>, String> {
    if events.is_empty() {
        return Ok(None);
    }
    events.sort_by(|a, b| {
        let age = |event: &Value| {
            event
                .get("age_ma")
                .and_then(Value::number)
                .unwrap_or_default()
        };
        age(b).total_cmp(&age(a))
    });
    let oldest = events
        .iter()
        .map(|row| {
            number(row, "age_ma").unwrap_or_default()
                + row
                    .get("uncertainty_2sigma_ma")
                    .and_then(Value::number)
                    .unwrap_or_default()
        })
        .fold(0.0, f64::max);
    let older = (oldest * 1.02 + 0.02).min(timescale::chart().oldest_ma);
    let rank = if older > 530.0 {
        "Era"
    } else if older > 15.0 {
        "Period"
    } else {
        "Epoch"
    };
    let chart = timescale::chart().report(None)?;
    let intervals = rows(&chart, "units")
        .iter()
        .filter(|unit| {
            unit.get("rank").and_then(Value::text) == Some(rank)
                && unit
                    .get("younger")
                    .and_then(|bound| bound.get("age_ma"))
                    .and_then(Value::number)
                    .is_some_and(|age| age < older)
        })
        .cloned()
        .collect();
    references.push(citation(
        "ics-history",
        "International Commission on Stratigraphy (2026), International Chronostratigraphic Chart, edition 2026/06",
        ICS,
        "CC BY 4.0".into(),
    ));
    let plate = site
        .map(|site| paleolatitude(site, older, packs, references))
        .transpose()?
        .flatten();
    Ok(Some(Value::object([
        ("format", "palikoi-regional-history/1".into()),
        ("older_ma", older.into()),
        ("younger_ma", 0.0.into()),
        ("ics_source", field(&chart, "source")?.clone()),
        ("ics_rank", rank.into()),
        ("ics_intervals", Value::Array(intervals)),
        ("events", Value::Array(events)),
        ("paleolatitude", plate.unwrap_or(Value::Null)),
    ])))
}

fn paleolatitude(
    site: Coordinate,
    older: f64,
    packs: &[&Pack],
    references: &mut Vec<Value>,
) -> Result<Option<Value>, String> {
    let mut candidates = packs
        .iter()
        .copied()
        .filter(|pack| pack.id == "earth-zahirovic-2022" && pack.body == Body::Earth);
    let Some(pack) = candidates.next().filter(|_| candidates.next().is_none()) else {
        return Ok(None);
    };
    let model = pack.reconstruction_model()?;
    let Some((plate, topology_pin)) = model.present_plate(site.lat, site.lon)? else {
        return Ok(None);
    };
    let limit = older.min(f64::from(*model.age_range().end()));
    let points = (0..=60)
        .map(|step| {
            Value::object([
                ("latitude", site.lat.into()),
                ("longitude", site.lon.into()),
                ("plate_id", f64::from(plate).into()),
                ("age_ma", (limit * f64::from(step) / 60.0).into()),
            ])
        })
        .collect();
    let reconstruction = model.reconstruct(
        &Value::object([
            ("format", "mantlume-plate-point-request/1".into()),
            ("points", Value::Array(points)),
        ]),
        pack.content_pin()?,
    )?;
    references.push(citation(
        "earthbyte-history",
        "Zahirovic et al. (2022), EarthByte global plate reconstruction, data release 3.0",
        "https://doi.org/10.5281/zenodo.14188878",
        "CC BY 4.0".into(),
    ));
    Ok(Some(Value::object([
        ("assignment", "Present-day containing resolved plate in the source snapshot. Track assumes the modern study site follows that plate and preserves missing rotation routes.".into()),
        ("present_plate_id", f64::from(plate).into()),
        ("present_snapshot_sha256", topology_pin.into()),
        ("maximum_requested_age_ma", limit.into()),
        ("reconstruction", reconstruction),
    ])))
}

pub(super) fn regional(
    project: &Value,
    area: &Value,
    packs: &[&Pack],
    references: &mut Vec<Value>,
) -> Result<Option<Value>, String> {
    if area.get("body").and_then(Value::text) != Some("Earth") {
        return Ok(None);
    }
    let site = locate(field(field(project, "assay")?, "location")?)?;
    let mut events = Vec::new();
    let mut seen = BTreeSet::new();
    for layer in rows(area, "layers") {
        let reference = label(layer, "reference_id")?;
        for point in rows(layer, "points") {
            let record = field(point, "record")?;
            let Some(raw) = record
                .get("attributes")
                .and_then(|attributes| attributes.get("original"))
            else {
                continue;
            };
            let (Some(id), Some(age), Some(method)) = (
                raw.get("sample_id").and_then(Value::text),
                raw.get("age_ma").and_then(Value::number),
                raw.get("method").and_then(Value::text),
            ) else {
                continue;
            };
            if !(0.0..=timescale::chart().oldest_ma).contains(&age) {
                continue;
            }
            let measurement = raw
                .get("analysis_id")
                .or_else(|| raw.get("source_fields")?.get("analysis_id"))
                .and_then(Value::text)
                .unwrap_or("");
            if !seen.insert((reference, id, measurement, method, age.to_bits()))
                || events.len() == 600
            {
                continue;
            }
            let id = if measurement.is_empty() {
                id.into()
            } else {
                format!("{id} · {measurement}")
            };
            let mut event = entry(
                &id,
                age,
                raw.get("uncertainty_2sigma_ma")
                    .and_then(Value::number)
                    .filter(|u| *u >= 0.0),
                "measured apparent age",
                reference,
                record,
            );
            if let Value::Object(fields) = &mut event {
                fields.insert("method".into(), method.into());
                fields.insert("distance_m".into(), field(point, "distance_m")?.clone());
            }
            events.push(event);
        }
    }
    let formation = field(project, "formation")?;
    if let Some(attrs) = formation
        .get("record")
        .and_then(|record| record.get("attributes"))
        && let Some(raw) = attrs.get("original")
    {
        let bounds = raw
            .get("age_range")
            .and_then(|age| {
                Some((
                    age.get("younger_ma")?.number()?,
                    age.get("older_ma")?.number()?,
                ))
            })
            .or_else(|| {
                Some((
                    raw.get("MIN_TIME_Y")?.number()? / 1e6,
                    raw.get("MAX_TIME_Y")?.number()? / 1e6,
                ))
            });
        if let Some((younger, older)) = bounds
            && younger >= 0.0
            && younger <= older
            && older <= timescale::chart().oldest_ma
        {
            for (id, age) in [
                ("Younger mapped unit bound", younger),
                ("Older mapped unit bound", older),
            ] {
                events.push(entry(
                    id,
                    age,
                    None,
                    "mapped stratigraphic bound",
                    "formation",
                    formation,
                ));
            }
        }
    }
    let frames = rows(field(project, "simulation")?, "frames");
    if let (Some(first), Some(last)) = (frames.first(), frames.last()) {
        let peak = frames
            .iter()
            .filter(|frame| frame.get("temperature_c").and_then(Value::number).is_some())
            .max_by(|a, b| {
                number(a, "temperature_c")
                    .unwrap_or_default()
                    .total_cmp(&number(b, "temperature_c").unwrap_or_default())
            });
        for (name, row) in [
            ("Modeled burial starts", Some(first)),
            ("Modeled peak temperature", peak),
            ("Modeled history ends", Some(last)),
        ] {
            if let Some(row) = row
                && let Some(age) = row.get("age_ma").and_then(Value::number)
                && (0.0..=timescale::chart().oldest_ma).contains(&age)
            {
                events.push(entry(name, age, None, "modeled event", "methods", row));
            }
        }
    }
    timeline(events, Some(site), packs, references)
}

pub(super) fn analytical(
    analysis: &Value,
    references: &mut Vec<Value>,
) -> Result<Option<Value>, String> {
    if analysis.get("format").and_then(Value::text) != Some(crate::geochronology::SUMMARY) {
        return Ok(None);
    }
    let request = field(analysis, "request")?;
    let events = rows(request, "measurements")
        .iter()
        .take(200)
        .enumerate()
        .filter_map(|(index, row)| {
            let age = row.get("age_ma")?.number()?;
            (0.0..=timescale::chart().oldest_ma)
                .contains(&age)
                .then(|| {
                    let id = format!("Measurement {}", index + 1);
                    entry(
                        row.get("id").and_then(Value::text).unwrap_or(&id),
                        age,
                        row.get("uncertainty_2sigma_ma").and_then(Value::number),
                        "measured apparent age",
                        "methods",
                        row,
                    )
                })
        })
        .collect();
    timeline(events, None, &[], references)
}

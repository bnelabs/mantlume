//! Formation, assay and simulation provenance for a restorable offline project.

use crate::data::Body;
use crate::experiment::{self, Reference, feature_id, field, fields, label};
use crate::json::Value;
use crate::packs::{Dataset, Kind, Pack};
use crate::{mars_norm, metapelite, petrology};
use std::path::Path;

pub(crate) const FORMAT: &str = "mantlume-project/1";
pub(crate) const SETUP_FORMAT: &str = "mantlume-project-setup/1";
const ASSAY_FORMAT: &str = "mantlume-assay/1";
const FILE_LIMIT: u64 = 64_000_000;
const SIMULATION_TOLERANCE: f64 = 1e-10;

pub(crate) fn read(path: &Path) -> Result<Value, String> {
    experiment::read_json(path, FILE_LIMIT, "project")
}

fn assay_attributes(record: &Value) -> Option<&Value> {
    let assay = record.get("attributes")?.get("assay")?;
    (assay.get("format")?.text()? == ASSAY_FORMAT).then_some(assay)
}

pub(crate) fn assays(installed: &[&Pack]) -> Value {
    let mut listings = Vec::new();
    for pack in installed {
        for layer in &pack.layers {
            let Dataset::Vector(vector) = &layer.dataset else {
                continue;
            };
            if vector.kind != Kind::Points || layer.record_schema.as_deref() != Some(ASSAY_FORMAT) {
                continue;
            }
            for feature in &vector.features {
                let record = vector.properties(feature);
                if let Some(assay) = assay_attributes(&record)
                    && let Ok(id) = label(assay, "sample_id")
                {
                    listings.push(Value::object([
                        ("body", pack.body.name().into()),
                        (
                            "selection",
                            Value::object([
                                ("pack", pack.id.as_str().into()),
                                ("version", pack.version.as_str().into()),
                                ("layer", layer.id.as_str().into()),
                                ("feature_id", f64::from(feature.id).into()),
                                ("sample_id", id.into()),
                            ]),
                        ),
                        ("assay", assay.clone()),
                    ]));
                }
            }
        }
    }
    Value::Array(listings)
}

#[cfg(target_os = "macos")]
pub(crate) fn formations_for_assay(
    assay: &Value,
    body: Body,
    installed: &[&Pack],
) -> Result<Vec<(String, Value)>, String> {
    let (site, _) = bind_assay(assay, body, installed)?;
    let site = experiment::locate(&site)?;
    let mut options = Vec::new();
    for pack in installed.iter().filter(|pack| pack.body == body) {
        for layer in &pack.layers {
            let Dataset::Vector(vector) = &layer.dataset else {
                continue;
            };
            if vector.kind != Kind::Areas {
                continue;
            }
            for feature in vector.containing(site.lat, site.lon) {
                let record = vector.properties(feature);
                let Some(attributes) = record.get("attributes") else {
                    continue;
                };
                if let (Ok(name), Ok(code)) =
                    (label(attributes, "label"), label(attributes, "code"))
                {
                    options.push((
                        format!("{name} · {} · {}", layer.scale, pack.title),
                        Value::object([
                            ("pack", pack.id.as_str().into()),
                            ("version", pack.version.as_str().into()),
                            ("layer", layer.id.as_str().into()),
                            ("feature_id", f64::from(feature.id).into()),
                            ("unit_code", code.into()),
                        ]),
                    ));
                }
            }
        }
    }
    Ok(options)
}

fn bind_assay(
    selection: &Value,
    body: Body,
    installed: &[&Pack],
) -> Result<(Value, Value), String> {
    fields(
        selection,
        "assay reference",
        &["pack", "version", "layer", "feature_id", "sample_id"],
    )?;
    let reference = Reference::resolve(selection, installed, body)?;
    let Dataset::Vector(vector) = &reference.layer.dataset else {
        return Err("Select an assay with point geometry.".into());
    };
    if vector.kind != Kind::Points {
        return Err("Select an assay with point geometry.".into());
    }
    let id = feature_id(selection)?;
    let feature = vector
        .features
        .iter()
        .find(|feature| feature.id == id)
        .ok_or_else(|| format!("Assay feature {id} is absent from {}.", reference.layer.id))?;
    let [part] = feature.parts.as_slice() else {
        return Err("The assay needs exactly one collection location.".into());
    };
    if part.count != 1 {
        return Err("The assay needs exactly one collection location.".into());
    }
    let (longitude, latitude) = vector
        .coordinates(part)
        .next()
        .expect("checked assay location");
    let record = vector.properties(feature);
    let assay = assay_attributes(&record).ok_or("This point has no supported assay record.")?;
    if label(assay, "sample_id")? != label(selection, "sample_id")? {
        return Err(format!("Assay feature {id} has a different sample ID."));
    }
    label(assay, "source")?;
    label(assay, "analysis_method")?;
    label(field(assay, "uncertainty")?, "status")?;
    let site = Value::object([
        ("latitude", latitude.into()),
        ("longitude", longitude.into()),
    ]);
    let resolved = Value::object([
        ("location", site.clone()),
        ("source", reference.provenance()),
        ("record", record),
    ]);
    Ok((site, resolved))
}

fn with_selected_assay(
    template: &Value,
    assay: &Value,
    site: Value,
    unit: &Value,
    body: Body,
) -> Result<Value, String> {
    let Value::Object(mut request) = template.clone() else {
        return Err("Supply a simulation request object.".into());
    };
    let id = label(assay, "sample_id")?;
    let source = label(assay, "source")?;
    let measurements = field(assay, "measurements")?;
    let values = field(measurements, "values")?;
    request.insert("site".into(), site);
    match (
        label(template, "format")?,
        label(measurements, "kind")?,
        label(measurements, "units")?,
    ) {
        (metapelite::FORMAT | metapelite::coupled::FORMAT, "whole-rock-oxides", "wt_percent")
            if body == Body::Earth =>
        {
            let mut bulk = std::collections::BTreeMap::from([
                ("id".to_owned(), id.into()),
                ("source".to_owned(), source.into()),
                ("oxides_wt_percent".to_owned(), values.clone()),
            ]);
            if let Some(excluded) = measurements.get("excluded_wt_percent") {
                bulk.insert("excluded_wt_percent".into(), excluded.clone());
            }
            request.insert("bulk".into(), Value::Object(bulk));
            request.insert("formation".into(), unit.clone());
        }
        (petrology::FORMAT, "trace-elements", "ppm") => {
            let name = assay.get("name").and_then(Value::text).unwrap_or(id);
            request.insert("body".into(), body.name().into());
            request.insert(
                "starting_material".into(),
                Value::object([
                    ("name", name.into()),
                    ("sample_id", id.into()),
                    ("source", source.into()),
                    ("trace_elements_ppm", values.clone()),
                ]),
            );
        }
        (mars_norm::FORMAT, "apxs-oxides", "wt_percent") if body == Body::Mars => {
            let mut input = std::collections::BTreeMap::from([
                ("sample_id".into(), id.into()),
                ("source".into(), source.into()),
                ("oxides_wt_percent".into(), values.clone()),
            ]);
            if let Some(excluded) = measurements.get("excluded_wt_percent") {
                input.insert("excluded_wt_percent".into(), excluded.clone());
            }
            request.insert("assay".into(), Value::Object(input));
            request.insert("body".into(), body.name().into());
        }
        _ => return Err("This measurement type and unit cannot supply the selected model.".into()),
    }
    Ok(Value::Object(request))
}

pub(crate) fn create(setup: &Value, installed: &[&Pack]) -> Result<Value, String> {
    fields(
        setup,
        "project setup",
        &[
            "format",
            "title",
            "body",
            "assay",
            "formation",
            "terrain",
            "experiment",
        ],
    )?;
    if label(setup, "format")? != SETUP_FORMAT {
        return Err(format!("Use project setup format {SETUP_FORMAT}."));
    }
    label(setup, "title")?;
    let name = label(setup, "body")?;
    let body = Body::ALL
        .into_iter()
        .find(|body| body.name().eq_ignore_ascii_case(name))
        .ok_or_else(|| format!("Unknown atlas body {name}."))?;
    let unit = field(setup, "formation")?;
    let (site, assay_record) = bind_assay(field(setup, "assay")?, body, installed)?;
    let coordinate = experiment::locate(&site)?;
    let formation = experiment::mapped_unit(unit, coordinate, installed, body)?;
    let assay =
        assay_attributes(field(&assay_record, "record")?).expect("checked assay attributes");
    let request = with_selected_assay(field(setup, "experiment")?, assay, site, unit, body)?;
    let terrain = setup
        .get("terrain")
        .map(|selection| -> Result<Value, String> {
            fields(
                selection,
                "terrain reference",
                &["pack", "version", "layer", "datum"],
            )?;
            let layer = Reference::resolve(selection, installed, body)?;
            let datum = label(selection, "datum")?;
            let value = layer.elevation(coordinate, datum)?;
            Ok(Value::object([
                ("source", layer.provenance()),
                ("elevation_m", value.into()),
                ("datum", datum.into()),
                (
                    "method",
                    "native grid cell containing the assay map location".into(),
                ),
            ]))
        })
        .transpose()?;
    let result = experiment::run(&request, installed.iter().copied())?;
    let mut document = Value::object([
        ("format", FORMAT.into()),
        ("setup", setup.clone()),
        ("formation", formation),
        ("assay", assay_record),
        ("simulation", result),
    ]);
    if let (Some(terrain), Value::Object(document)) = (terrain, &mut document) {
        document.insert("terrain".into(), terrain);
    }
    Ok(document)
}

fn matches_simulation(expected: &Value, actual: &Value) -> bool {
    match (expected, actual) {
        (Value::Number(a), Value::Number(b)) => {
            (a - b).abs() <= SIMULATION_TOLERANCE * (1.0 + a.abs().max(b.abs()))
        }
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| matches_simulation(a, b))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter().all(|(key, value)| {
                    b.get(key)
                        .is_some_and(|other| matches_simulation(value, other))
                })
        }
        _ => expected == actual,
    }
}

pub(crate) fn reopen(saved: &Value, installed: &[&Pack]) -> Result<Value, String> {
    fields(
        saved,
        "saved project",
        &[
            "format",
            "setup",
            "formation",
            "assay",
            "terrain",
            "simulation",
        ],
    )?;
    if label(saved, "format")? != FORMAT {
        return Err(format!("Use a saved {FORMAT} file."));
    }
    let actual = create(field(saved, "setup")?, installed)?;
    if saved.get("terrain") != actual.get("terrain") {
        return Err("The pinned terrain sample differs from the saved project.".into());
    }
    for (key, message) in [
        (
            "formation",
            "The pinned survey record differs from the saved project.",
        ),
        (
            "assay",
            "The pinned assay record differs from the saved project.",
        ),
    ] {
        if field(saved, key)? != field(&actual, key)? {
            return Err(message.into());
        }
    }
    let result = |project: &Value| {
        let Value::Object(mut result) = field(project, "simulation")?.clone() else {
            return Err("Provide a saved simulation result.".to_owned());
        };
        result.remove("app_version");
        Ok(Value::Object(result))
    };
    if !matches_simulation(&result(saved)?, &result(&actual)?) {
        return Err("The simulation differs from the saved project. Check its recorded model and app version.".into());
    }
    Ok(actual)
}

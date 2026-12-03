//! Formation, assay and simulation provenance for a restorable offline project.

pub(crate) mod bundle_verify;
pub(crate) mod paper_evidence;
pub(crate) mod study;
pub(crate) mod transect_csv;
mod upgrade;
pub(crate) use upgrade::upgrade_model;

use crate::data::Body;
use crate::experiment::{self, Reference, feature_id, field, fields, label};
use crate::json::Value;
use crate::packs::{Dataset, Kind, Pack};
use crate::scalar_math::ScalarMath;
use crate::{mars_norm, metapelite, petrology};
use std::collections::BTreeMap;
use std::path::Path;

const LEGACY_FORMAT: &str = "mantlume-project/1";
const FORMAT: &str = "mantlume-project/2";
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

pub(crate) fn assays(installed: &[&Pack]) -> Result<Value, String> {
    let mut listings = Vec::new();
    for pack in installed {
        for layer in &pack.layers {
            if layer.kind != Kind::Points || layer.record_schema.as_deref() != Some(ASSAY_FORMAT) {
                continue;
            }
            let Dataset::Vector(vector) = layer.dataset()? else {
                continue;
            };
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
    Ok(Value::Array(listings))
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
            if layer.kind != Kind::Areas {
                continue;
            }
            let Dataset::Vector(vector) = layer.dataset()? else {
                continue;
            };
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
    let Dataset::Vector(vector) = reference.layer.dataset()? else {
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
        .ok_or("The assay has no collection coordinates.")?;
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
        ("source", reference.provenance()?),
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

fn setup_body(setup: &Value) -> Result<Body, String> {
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
    Body::ALL
        .into_iter()
        .find(|body| body.name().eq_ignore_ascii_case(name))
        .ok_or_else(|| format!("Unknown atlas body {name}."))
}

struct Bindings {
    request: Value,
    formation: Value,
    assay: Value,
    terrain: Option<Value>,
}

fn bind(setup: &Value, body: Body, installed: &[&Pack]) -> Result<Bindings, String> {
    let unit = field(setup, "formation")?;
    let (site, assay_record) = bind_assay(field(setup, "assay")?, body, installed)?;
    let coordinate = experiment::locate(&site)?;
    let formation = experiment::mapped_unit(unit, coordinate, installed, body)?;
    let assay = assay_attributes(field(&assay_record, "record")?)
        .ok_or("The selected record no longer contains a supported assay.")?;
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
                ("source", layer.provenance()?),
                ("elevation_m", value.into()),
                ("datum", datum.into()),
                (
                    "method",
                    "native grid cell containing the assay map location".into(),
                ),
            ]))
        })
        .transpose()?;
    Ok(Bindings {
        request,
        formation,
        assay: assay_record,
        terrain,
    })
}

pub(crate) fn bound_experiment(setup: &Value, installed: &[&Pack]) -> Result<Value, String> {
    Ok(bind(setup, setup_body(setup)?, installed)?.request)
}

impl Bindings {
    fn document(self, setup: &Value, result: Value, pins: Option<Value>) -> Value {
        let format = if pins.is_some() {
            FORMAT
        } else {
            LEGACY_FORMAT
        };
        let mut document = BTreeMap::from([
            ("format".into(), format.into()),
            ("setup".into(), setup.clone()),
            ("formation".into(), self.formation),
            ("assay".into(), self.assay),
            ("simulation".into(), result),
        ]);
        if let Some(terrain) = self.terrain {
            document.insert("terrain".into(), terrain);
        }
        if let Some(pins) = pins {
            document.insert("pack_pins".into(), pins);
        }
        Value::Object(document)
    }
}

fn pack_pins(setup: &Value, body: Body, installed: &[&Pack]) -> Result<Value, String> {
    let evidence = experiment::observation_references(field(setup, "experiment")?)?;
    let selections = [
        Some(field(setup, "assay")?),
        Some(field(setup, "formation")?),
        setup.get("terrain"),
    ];
    let mut packs = BTreeMap::new();
    for selection in selections.into_iter().flatten().chain(evidence) {
        let reference = Reference::resolve(selection, installed, body)?;
        let pack = reference.pack;
        packs.insert((pack.id.as_str(), pack.version.as_str()), pack);
    }
    Ok(Value::Array(
        packs
            .into_values()
            .map(|pack| pack.content_pin().cloned())
            .collect::<Result<_, _>>()?,
    ))
}

pub(crate) fn create(setup: &Value, installed: &[&Pack]) -> Result<Value, String> {
    let template = field(setup, "experiment")?;
    if metapelite::uses_model(label(template, "format")?) {
        let math = metapelite::select_model(template, None)?;
        return create_pinned(&with_method(setup, math)?, installed);
    }
    create_pinned(setup, installed)
}

fn with_method(setup: &Value, math: ScalarMath) -> Result<Value, String> {
    let Value::Object(mut setup) = setup.clone() else {
        return Err("Supply a project setup object.".into());
    };
    let Some(Value::Object(experiment)) = setup.get_mut("experiment") else {
        return Err("Supply a simulation request object.".into());
    };
    experiment.insert(
        metapelite::METHOD_FIELD.into(),
        metapelite::model(math).into(),
    );
    Ok(Value::Object(setup))
}

fn create_pinned(setup: &Value, installed: &[&Pack]) -> Result<Value, String> {
    let body = setup_body(setup)?;
    let bindings = bind(setup, body, installed)?;
    let pins = pack_pins(setup, body, installed)?;
    let result = experiment::run(&bindings.request, installed.iter().copied())?;
    Ok(bindings.document(setup, result, Some(pins)))
}

fn object_difference(
    expected: &BTreeMap<String, Value>,
    actual: &BTreeMap<String, Value>,
    tolerance: f64,
    ignored: &[&str],
) -> Option<String> {
    let keys = expected
        .keys()
        .chain(actual.keys().filter(|key| !expected.contains_key(*key)));
    for key in keys.filter(|key| !ignored.contains(&key.as_str())) {
        if let Some(path) = difference(expected.get(key), actual.get(key), tolerance) {
            return Some(format!(
                "/{}{path}",
                key.replace('~', "~0").replace('/', "~1")
            ));
        }
    }
    None
}

pub(crate) fn difference(
    expected: Option<&Value>,
    actual: Option<&Value>,
    tolerance: f64,
) -> Option<String> {
    match (expected, actual) {
        (Some(Value::Number(a)), Some(Value::Number(b)))
            if (a - b).abs() <= tolerance * (1.0 + a.abs().max(b.abs())) =>
        {
            None
        }
        (Some(Value::Array(a)), Some(Value::Array(b))) => {
            (0..a.len().max(b.len())).find_map(|index| {
                difference(a.get(index), b.get(index), tolerance)
                    .map(|path| format!("/{index}{path}"))
            })
        }
        (Some(Value::Object(a)), Some(Value::Object(b))) => object_difference(a, b, tolerance, &[]),
        _ if expected == actual => None,
        _ => Some(String::new()),
    }
}

fn verify_pack_pins(expected: &Value, actual: &Value) -> Result<(), String> {
    let (Value::Array(expected), Value::Array(actual)) = (expected, actual) else {
        return Err("The saved project needs a pack_pins array.".into());
    };
    if expected.len() != actual.len() {
        return Err(
            "The pack_pins array must cover every pack referenced by the project setup.".into(),
        );
    }
    for (expected, actual) in expected.iter().zip(actual) {
        if let Some(path) = difference(Some(expected), Some(actual), 0.0) {
            let id = label(actual, "id")?;
            let version = label(actual, "version")?;
            return Err(format!(
                "Pack {id} version {version} differs from the saved content pin at {path}."
            ));
        }
    }
    Ok(())
}

pub(crate) fn reopen(saved: &Value, installed: &[&Pack]) -> Result<Value, String> {
    replay(saved, installed, false)
}

pub(crate) fn migrate(saved: &Value, installed: &[&Pack]) -> Result<Value, String> {
    replay(saved, installed, true)
}

fn saved_math(request: &Value, result: &Value) -> Result<Option<ScalarMath>, String> {
    let key = match label(request, "format")? {
        metapelite::FORMAT => "model",
        metapelite::coupled::FORMAT => metapelite::METHOD_FIELD,
        _ => return Ok(None),
    };
    let model = label(result, key)?;
    metapelite::parse_model(model).map(Some)
}

fn replay(saved: &Value, installed: &[&Pack], migrate: bool) -> Result<Value, String> {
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
            "pack_pins",
        ],
    )?;
    let expected_pins = match label(saved, "format")? {
        LEGACY_FORMAT if saved.get("pack_pins").is_none() => None,
        LEGACY_FORMAT => return Err(format!("Use {FORMAT} for a project with pack_pins.")),
        FORMAT => Some(field(saved, "pack_pins")?),
        format => {
            return Err(format!(
                "Unsupported project format {format}. Supported editions are {LEGACY_FORMAT} and {FORMAT}."
            ));
        }
    };
    let setup = field(saved, "setup")?;
    let body = setup_body(setup)?;
    let pins = (expected_pins.is_some() || migrate)
        .then(|| pack_pins(setup, body, installed))
        .transpose()?;
    if let (Some(expected), Some(actual)) = (expected_pins, &pins) {
        verify_pack_pins(expected, actual)?;
    }
    let bindings = bind(setup, body, installed)?;
    for (key, record, name) in [
        ("terrain", bindings.terrain.as_ref(), "terrain sample"),
        ("formation", Some(&bindings.formation), "survey record"),
        ("assay", Some(&bindings.assay), "assay record"),
    ] {
        if let Some(path) = difference(saved.get(key), record, 0.0) {
            return Err(format!(
                "The pinned {name} differs from the saved project at /{key}{path}."
            ));
        }
    }
    let saved_result = field(saved, "simulation")?;
    let Value::Object(expected) = saved_result else {
        return Err("Provide a saved simulation result.".into());
    };
    let math = saved_math(&bindings.request, saved_result)?;
    let result = experiment::replay_with_math(&bindings.request, installed.iter().copied(), math)?;
    let Value::Object(actual) = &result else {
        return Err("Expected a replayed simulation result.".into());
    };
    for key in [
        "format",
        "model",
        "equilibrium_model",
        "thermal_method",
        "volume_method",
        "phase_volume_method",
        "algorithm",
    ] {
        if expected.get(key) != actual.get(key) {
            return Err(format!(
                "The simulation contract differs at /simulation/{key}. Use the recorded model and algorithm versions."
            ));
        }
    }
    for key in ["observations", "evidence"] {
        if let Some(path) = difference(expected.get(key), actual.get(key), SIMULATION_TOLERANCE) {
            return Err(format!(
                "The pinned experiment evidence differs from the saved project at /simulation/{key}{path}."
            ));
        }
    }
    if let Some(path) = object_difference(expected, actual, SIMULATION_TOLERANCE, &["app_version"])
    {
        return Err(format!(
            "The simulation differs from the saved project at /simulation{path}."
        ));
    }
    Ok(bindings.document(setup, result, pins))
}

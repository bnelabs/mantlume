//! Offline experiment dispatch, atlas bindings and buffered calcite comparisons.

use crate::data::Body;
use crate::export;
use crate::json::{self, Value};
use crate::packs::{self, Dataset, Layer, Pack};
use crate::scalar_math::ScalarMath;
use crate::science;
use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

pub(crate) const FORMAT: &str = "mantlume-calcite-experiment/1";
pub(crate) const EXAMPLE: &str = include_str!("../examples/calcite-compare.json");
const MAX_DEPTH_M: f64 = 100.0;

#[derive(Clone, Copy)]
pub(crate) struct Coordinate {
    pub(crate) lat: f64,
    pub(crate) lon: f64,
}

pub(crate) fn read_request(path: &Path) -> Result<Value, String> {
    read_json(path, 1_000_000, "experiment")
}

pub(crate) fn read_json(path: &Path, limit: u64, kind: &str) -> Result<Value, String> {
    json::parse(read_json_text(path, limit, kind)?.trim_start_matches('\u{feff}'))
}

pub(crate) fn read_json_text(path: &Path, limit: u64, kind: &str) -> Result<String, String> {
    let mut text = String::new();
    File::open(path)
        .and_then(|file| file.take(limit + 1).read_to_string(&mut text))
        .map_err(|err| format!("Read {}: {err}", path.display()))?;
    if text.len() as u64 > limit {
        return Err(format!(
            "Choose a {kind} JSON file under {} MB.",
            limit / 1_000_000
        ));
    }
    Ok(text)
}

pub(crate) fn save(path: &Path, result: &Value) -> Result<(), String> {
    export::atomic_write(path, |output| writeln!(output, "{}", result.encode()))
        .map_err(|err| format!("Save {}: {err}", path.display()))
}

pub(crate) fn fields(value: &Value, name: &str, allowed: &[&str]) -> Result<(), String> {
    let Value::Object(object) = value else {
        return Err(format!("{name} must be a JSON object."));
    };
    if let Some(key) = object.keys().find(|key| !allowed.contains(&key.as_str())) {
        return Err(format!("Unknown {name} field {key}."));
    }
    Ok(())
}

pub(crate) fn field<'a>(object: &'a Value, key: &str) -> Result<&'a Value, String> {
    object.get(key).ok_or_else(|| format!("Provide {key}."))
}

pub(crate) fn label<'a>(input: &'a Value, key: &str) -> Result<&'a str, String> {
    field(input, key)?
        .text()
        .map(str::trim)
        .filter(|v| !v.is_empty() && v.len() <= 512)
        .ok_or_else(|| format!("{key} needs 1–512 bytes of text."))
}

pub(crate) fn number(object: &Value, key: &str) -> Result<f64, String> {
    field(object, key)?
        .number()
        .filter(|v| v.is_finite())
        .ok_or_else(|| format!("{key} needs a finite number."))
}

pub(crate) fn list<'a>(
    value: &'a Value,
    name: &str,
    minimum: usize,
    maximum: usize,
) -> Result<&'a [Value], String> {
    match value {
        Value::Array(values) if (minimum..=maximum).contains(&values.len()) => Ok(values),
        _ => Err(format!(
            "{name} needs a list of {minimum}–{maximum} entries."
        )),
    }
}

pub(crate) fn needs_packs(request: &Value) -> bool {
    matches!(request.get("evidence"), Some(Value::Array(items)) if !items.is_empty())
        || request
            .get("formation")
            .and_then(|formation| formation.get("pack"))
            .is_some()
        || matches!(request.get("cases"), Some(Value::Array(cases)) if cases.iter().any(|case|
            case.get("geothermal").and_then(|profile| profile.get("terrain")).is_some()))
}

pub(crate) fn locate(site: &Value) -> Result<Coordinate, String> {
    fields(site, "site", &["latitude", "longitude"])?;
    let coordinate = Coordinate {
        lat: number(site, "latitude")?,
        lon: number(site, "longitude")?,
    };
    if !packs::valid_coordinate(coordinate.lat, coordinate.lon) {
        return Err("Use latitude ±90° and east longitude ±180° for the selected body.".into());
    }
    Ok(coordinate)
}

pub(crate) fn mapped_formation(
    entry: &Value,
    site: Coordinate,
    installed: &[&Pack],
) -> Result<Value, String> {
    mapped_unit(entry, site, installed, Body::Earth)
}

pub(crate) fn mapped_unit(
    entry: &Value,
    site: Coordinate,
    installed: &[&Pack],
    body: Body,
) -> Result<Value, String> {
    fields(
        entry,
        "formation",
        &["pack", "version", "layer", "feature_id", "unit_code"],
    )?;
    let reference = Reference::resolve(entry, installed, body)?;
    let Dataset::Vector(vector) = &reference.layer.dataset else {
        return Err("The formation binding needs a geological polygon layer.".into());
    };
    if vector.kind != packs::Kind::Areas {
        return Err("The formation binding needs a geological polygon layer.".into());
    }
    let feature_id = feature_id(entry)?;
    let unit_code = label(entry, "unit_code")?;
    let feature = vector
        .containing(site.lat, site.lon)
        .find(|feature| feature.id == feature_id)
        .ok_or_else(|| format!("Formation polygon {feature_id} does not contain the site."))?;
    let record = vector.properties(feature);
    let attributes = field(&record, "attributes")?;
    if attributes.get("code").and_then(Value::text) != Some(unit_code) {
        return Err(format!(
            "Formation polygon {feature_id} does not have unit code {unit_code}."
        ));
    }
    Ok(Value::object([
        ("name", label(attributes, "label")?.into()),
        ("code", unit_code.into()),
        ("feature_id", f64::from(feature_id).into()),
        ("source", reference.provenance()),
        ("record", record),
    ]))
}

pub(crate) fn feature_id(entry: &Value) -> Result<u32, String> {
    let id = number(entry, "feature_id")?;
    if !(0.0..=u32::MAX as f64).contains(&id) || id.fract() != 0.0 {
        return Err("Use the whole-number feature_id reported by the atlas.".into());
    }
    Ok(id as u32)
}

pub(crate) struct Reference<'a> {
    pub(crate) pack: &'a Pack,
    pub(crate) layer: &'a Layer,
}

impl<'a> Reference<'a> {
    pub(crate) fn resolve(
        entry: &Value,
        installed: &[&'a Pack],
        body: Body,
    ) -> Result<Self, String> {
        let id = label(entry, "pack")?;
        let edition = label(entry, "version")?;
        let name = label(entry, "layer")?;
        let pack = installed
            .iter()
            .copied()
            .find(|pack| pack.body == body && pack.id == id && pack.version == edition)
            .ok_or_else(|| {
                format!(
                    "Install the {} atlas pack {id} version {edition}.",
                    body.name()
                )
            })?;
        let layer = pack
            .layers
            .iter()
            .find(|layer| layer.id == name)
            .ok_or_else(|| format!("Pack {id} has no layer {name}."))?;
        Ok(Self { pack, layer })
    }

    pub(crate) fn provenance(&self) -> Value {
        Value::object([
            ("pack", self.pack.id.as_str().into()),
            ("version", self.pack.version.as_str().into()),
            ("layer", self.layer.metadata()),
        ])
    }

    pub(crate) fn elevation(&self, coordinate: Coordinate, datum: &str) -> Result<f64, String> {
        let Dataset::Grid(grid) = &self.layer.dataset else {
            return Err("Terrain needs a quantitative surface-elevation grid.".into());
        };
        let legacy_etopo = self.pack.id == "earth-relief-etopo2"
            && self.pack.version == "1.0.0"
            && self.layer.id == "etopo2-elevation";
        if !(legacy_etopo || grid.quantity.as_deref() == Some("surface-elevation"))
            || grid.units != "m"
        {
            return Err("Terrain must be a surface-elevation grid in metres.".into());
        }
        if grid.datum != datum {
            return Err(format!(
                "Use the terrain datum exactly as given by the pack: {}.",
                grid.datum
            ));
        }
        grid.sample(coordinate.lat, coordinate.lon)
            .ok_or_else(|| "The chosen terrain layer has no sample at this site.".into())
    }
}

fn required_site(site: Option<Coordinate>) -> Result<Coordinate, String> {
    site.ok_or_else(|| "Atlas observations and terrain bindings need a site.".into())
}

fn observation(
    entry: &Value,
    site: Option<Coordinate>,
    installed: &[&Pack],
    body: Body,
    math: ScalarMath,
) -> Result<Value, String> {
    fields(entry, "evidence", &["pack", "version", "layer", "purpose"])?;
    let site = required_site(site)?;
    let dataset = Reference::resolve(entry, installed, body)?;
    Ok(Value::object([
        ("purpose", label(entry, "purpose")?.into()),
        ("source", dataset.provenance()),
        (
            "observation",
            dataset
                .layer
                .at_with_math(site.lat, site.lon, math)
                .unwrap_or(Value::Null),
        ),
    ]))
}

pub(crate) fn observations(
    request: &Value,
    installed: &[&Pack],
    body: Body,
) -> Result<Value, String> {
    observations_with_math(request, installed, body, ScalarMath::Legacy)
}

pub(crate) fn observations_with_math(
    request: &Value,
    installed: &[&Pack],
    body: Body,
    math: ScalarMath,
) -> Result<Value, String> {
    let site = request.get("site").map(locate).transpose()?;
    Ok(Value::Array(
        observation_references(request)?
            .iter()
            .map(|entry| observation(entry, site, installed, body, math))
            .collect::<Result<_, _>>()?,
    ))
}

pub(crate) fn observation_references(request: &Value) -> Result<&[Value], String> {
    request
        .get("evidence")
        .map_or(Ok(&[]), |value| list(value, "evidence", 0, 32))
}

fn geothermal(
    profile: &Value,
    site: Option<Coordinate>,
    installed: &[&Pack],
) -> Result<(f64, Value), String> {
    fields(
        profile,
        "geothermal",
        &[
            "surface_temperature_c",
            "gradient_c_per_km",
            "vertical_displacement_m",
            "initial_depth_m",
            "terrain",
        ],
    )?;
    let surface_temperature = number(profile, "surface_temperature_c")?;
    let gradient = number(profile, "gradient_c_per_km")?;
    let displacement = number(profile, "vertical_displacement_m")?;
    if !(5.0..=60.0).contains(&surface_temperature) || !(0.0..=250.0).contains(&gradient) {
        return Err(
            "Use a surface temperature of 5–60 °C and a geothermal gradient of 0–250 °C/km.".into(),
        );
    }
    let (initial_depth, terrain) = match (profile.get("initial_depth_m"), profile.get("terrain")) {
        (Some(_), None) => (number(profile, "initial_depth_m")?, Value::Null),
        (None, Some(terrain)) => {
            fields(
                terrain,
                "terrain",
                &["pack", "version", "layer", "datum", "parcel_elevation_m"],
            )?;
            let surface = Reference::resolve(terrain, installed, Body::Earth)?;
            let datum = label(terrain, "datum")?;
            let elevation = surface.elevation(required_site(site)?, datum)?;
            let parcel = number(terrain, "parcel_elevation_m")?;
            (
                elevation - parcel,
                Value::object([
                    ("source", surface.provenance()),
                    ("surface_elevation_m", elevation.into()),
                    ("parcel_elevation_m", parcel.into()),
                    ("datum", datum.into()),
                ]),
            )
        }
        _ => return Err("Choose exactly one starting depth: initial_depth_m or terrain.".into()),
    };
    let depth = initial_depth - displacement;
    if !(0.0..=MAX_DEPTH_M).contains(&initial_depth) || !(0.0..=MAX_DEPTH_M).contains(&depth) {
        return Err(format!(
            "This shallow-water model needs starting and final depths within 0–{MAX_DEPTH_M} m."
        ));
    }
    let temperature = surface_temperature + gradient * depth / 1000.0;
    Ok((
        temperature,
        Value::object([
            ("type", "prescribed-vertical-displacement".into()),
            ("initial_depth_m", initial_depth.into()),
            ("final_depth_m", depth.into()),
            ("vertical_displacement_m", displacement.into()),
            ("surface_temperature_c", surface_temperature.into()),
            ("gradient_c_per_km", gradient.into()),
            (
                "estimated_hydrostatic_pressure_mpa",
                (0.101325 + 0.00980665 * depth).into(),
            ),
            ("terrain", terrain),
        ]),
    ))
}

pub(crate) fn run<'a>(
    request: &Value,
    packs: impl IntoIterator<Item = &'a Pack>,
) -> Result<Value, String> {
    replay_with_math(request, packs, None)
}

pub(crate) fn replay_with_math<'a>(
    request: &Value,
    packs: impl IntoIterator<Item = &'a Pack>,
    recorded: Option<crate::scalar_math::ScalarMath>,
) -> Result<Value, String> {
    use crate::metapelite::{self, coupled};
    let installed: Vec<_> = packs.into_iter().collect();
    match label(request, "format")? {
        FORMAT => run_calcite(request, &installed),
        crate::sulfate::FORMAT => crate::sulfate::run(request, &installed),
        crate::petrology::FORMAT => crate::petrology::run(request, &installed),
        crate::mars_norm::FORMAT => crate::mars_norm::run(request, &installed),
        crate::toluca_mixing::FORMAT => crate::toluca_mixing::run(request),
        crate::metabasite::FORMAT => crate::metabasite::run(request, &installed),
        coupled::FORMAT => coupled::run(
            request,
            &installed,
            metapelite::select_model(request, recorded)?,
        ),
        crate::metamorphic::FORMAT => crate::metamorphic::run(request, &installed),
        crate::whole_rock::FORMAT => crate::whole_rock::run(request, &installed),
        metapelite::FORMAT => metapelite::run_version(
            request,
            &installed,
            metapelite::select_model(request, recorded)?,
        ),
        format => Err(format!("Unsupported experiment format {format}.")),
    }
}

pub(crate) fn run_calcite(request: &Value, installed: &[&Pack]) -> Result<Value, String> {
    fields(
        request,
        "experiment",
        &["format", "site", "water", "evidence", "cases", "frames"],
    )?;
    if label(request, "format")? != FORMAT {
        return Err(format!("Use experiment format {FORMAT}."));
    }
    let site = request.get("site").map(locate).transpose()?;
    let water = field(request, "water")?;
    fields(water, "water", &["source", "inputs"])?;
    let source = label(water, "source")?;
    let inputs = field(water, "inputs")?;
    for (key, _, _) in export::PARAMETERS {
        number(inputs, key)?;
    }
    let base = export::parse_scenario(inputs)?;
    let frames = if request.get("frames").is_some() {
        number(request, "frames")?
    } else {
        41.0
    };
    if !(2.0..=181.0).contains(&frames) || frames.fract() != 0.0 {
        return Err("Use a whole frame count from 2 to 181 per experiment case.".into());
    }
    let evidence = observations(request, installed, Body::Earth)?;
    let cases = list(field(request, "cases")?, "cases", 1, 16)?;
    let mut names = HashSet::new();
    let mut results = Vec::with_capacity(cases.len());
    for case in cases {
        fields(
            case,
            "case",
            &["name", "temperature_c", "geothermal", "inputs"],
        )?;
        let name = label(case, "name")?;
        if !names.insert(name) {
            return Err(format!(
                "Experiment cases need unique names. Duplicate: {name}."
            ));
        }
        let result = run_case(case, name, base, site, installed, frames as usize)
            .map_err(|err| format!("{name}: {err}"))?;
        results.push(result);
    }
    Ok(Value::object([
        ("format", "mantlume-calcite-experiment-result/1".into()),
        ("model", science::THERMAL_MODEL.into()),
        ("app_version", env!("CARGO_PKG_VERSION").into()),
        ("water_source", source.into()),
        ("thermodynamic_reference_pressure_mpa", 0.101325.into()),
        ("request", request.clone()),
        ("observations", evidence),
        ("cases", Value::Array(results)),
    ]))
}

fn run_case(
    case: &Value,
    name: &str,
    base: science::Scenario,
    site: Option<Coordinate>,
    installed: &[&Pack],
    frames: usize,
) -> Result<Value, String> {
    let input = case.get("inputs").map_or(Ok(base), |overrides| {
        export::apply_scenario_inputs(overrides, base)
    })?;
    let (temperature, boundary) = match (case.get("temperature_c"), case.get("geothermal")) {
        (Some(_), None) => (
            number(case, "temperature_c")?,
            Value::object([("type", "specified-temperature".into())]),
        ),
        (None, Some(profile)) => geothermal(profile, site, installed)?,
        _ => {
            return Err(
                "Choose exactly one temperature input: temperature_c or geothermal.".into(),
            );
        }
    };
    let result =
        science::simulate_thermal(input, temperature, frames).map_err(|e| e.to_string())?;
    let initial = result.points[0];
    let end = result
        .points
        .last()
        .expect("an experiment case has two or more output points");
    let phase_change = if end.dissolved > 1e-12 {
        "dissolution"
    } else if end.dissolved < -1e-12 {
        "precipitation"
    } else {
        "no resolved net change"
    };
    let saturation = |p: &science::Point| p.species.si().map_or(Value::Null, Value::Number);
    let molal_residual = result
        .points
        .iter()
        .map(|p| {
            (p.calcium - p.species.total_calcium())
                .abs()
                .max((p.carbon - p.species.total_carbon()).abs())
        })
        .fold(0.0, f64::max);
    let inventory_residual = result
        .points
        .iter()
        .map(|p| {
            let calcium = p.calcium + p.remaining_calcite - (input.calcium + input.calcite);
            let carbon = p.carbon + p.remaining_calcite - (input.carbon + input.calcite);
            calcium.abs().max(carbon.abs())
        })
        .fold(0.0, f64::max);
    Ok(Value::object([
        ("name", name.into()),
        ("temperature_c", temperature.into()),
        ("boundary", boundary),
        (
            "summary",
            Value::object([
                ("net_process", phase_change.into()),
                ("mineral", "calcite".into()),
                ("net_dissolution_molkg", end.dissolved.into()),
                ("final_calcite_molkg", end.remaining_calcite.into()),
                ("initial_saturation_index", saturation(&initial)),
                ("final_saturation_index", saturation(end)),
                ("maximum_speciation_residual_molkg", molal_residual.into()),
                (
                    "maximum_inventory_residual_molkg",
                    inventory_residual.into(),
                ),
            ]),
        ),
        ("trajectory", export::run_json(&result)),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn displacement_controls_temperature_through_final_depth() {
        let value = json::parse(
            r#"{
            "surface_temperature_c": 14, "gradient_c_per_km": 55,
            "vertical_displacement_m": 65, "initial_depth_m": 80
        }"#,
        )
        .unwrap();
        let (temperature, boundary) = geothermal(&value, None, &[]).unwrap();
        assert!((temperature - 14.825).abs() < 1e-12);
        assert_eq!(
            boundary.get("final_depth_m").and_then(Value::number),
            Some(15.0)
        );
        let above_surface = json::parse(&value.encode().replace(":65", ":85")).unwrap();
        assert!(geothermal(&above_surface, None, &[]).is_err());
    }
}

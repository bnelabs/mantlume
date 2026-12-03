//! An offline whole-rock equilibrium path with user-supplied bulk chemistry.

pub(crate) mod coupled;
pub(crate) mod diagram;
use crate::gibbs::{solver, thermo};

use crate::data::{self, Body};
use crate::experiment::{
    field, fields, label, list, locate, mapped_formation, number, observations_with_math,
};
use crate::json::Value;
use crate::metamorphic;
use crate::packs::Pack;
use crate::scalar_math::ScalarMath;
use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::Path;
use thermo::{Calibration, Composition, MOLAR_MASS, OXIDES, OXYGEN};

pub(crate) const FORMAT: &str = "mantlume-metapelite-path/1";
pub(crate) const RESULT_FORMAT: &str = "mantlume-metapelite-path-result/1";
pub(crate) const EXAMPLE: &str = include_str!("../examples/metapelite-path.json");
const LEGACY_MODEL: &str = "metapelite-gibbs-minimization/v1";
const PORTABLE_MODEL: &str = "metapelite-gibbs-minimization/v2";
const VOLUME_METHOD: &str = "metapelite-gibbs-pressure-derivative/v1";
pub(crate) const METHOD_FIELD: &str = "equilibrium_model";

pub(crate) fn phase_derivatives(input: &Value) -> Result<Value, String> {
    thermo::phase_derivatives(input)
}
const FE: usize = 4;
const WATER: usize = 10;
const FE2O3_MOLAR_MASS: f64 = 159.687;
const MODELED_DRY_OXIDES: [&str; 8] = ["SiO2", "Al2O3", "CaO", "MgO", "K2O", "Na2O", "TiO2", "MnO"];
const IRON_REPORTING: [&str; 4] = ["FeO", "Fe2O3", "FeO_total", "Fe2O3_total"];

pub(crate) fn parse_model(id: &str) -> Result<ScalarMath, String> {
    match id {
        LEGACY_MODEL => Ok(ScalarMath::Legacy),
        PORTABLE_MODEL => Ok(ScalarMath::Portable),
        _ => Err(format!("Unknown metapelite equilibrium model {id}.")),
    }
}

pub(crate) fn model(math: ScalarMath) -> &'static str {
    match math {
        ScalarMath::Legacy => LEGACY_MODEL,
        ScalarMath::Portable => PORTABLE_MODEL,
    }
}

pub(crate) fn uses_model(format: &str) -> bool {
    matches!(format, FORMAT | coupled::FORMAT)
}

pub(crate) fn select_model(
    request: &Value,
    recorded: Option<ScalarMath>,
) -> Result<ScalarMath, String> {
    let specified = request
        .get(METHOD_FIELD)
        .map(|_| label(request, METHOD_FIELD).and_then(parse_model))
        .transpose()?;
    if let (Some(specified), Some(recorded)) = (specified, recorded)
        && specified != recorded
    {
        return Err("The experiment's equilibrium_model differs from the saved result.".into());
    }
    Ok(specified.or(recorded).unwrap_or(ScalarMath::Portable))
}

fn range(input: &Value, key: &str, low: f64, high: f64) -> Result<f64, String> {
    let value = number(input, key)?;
    if !(low..=high).contains(&value) {
        return Err(format!("{key} must be in {low}–{high}."));
    }
    Ok(value)
}

fn oxide_masses(report: &Value) -> Result<BTreeMap<&str, f64>, String> {
    let Value::Object(oxides) = report else {
        return Err("Provide oxide weights as an object keyed by oxide.".into());
    };
    oxides
        .keys()
        .map(|name| Ok((name.as_str(), range(report, name, 0.0, 100.0)?)))
        .collect()
}

fn report_oxides(vector: &Composition, scale: f64) -> Value {
    Value::object(
        OXIDES
            .into_iter()
            .zip(vector.iter().map(|x| (scale * x).into())),
    )
}

struct Bulk {
    fractions: Composition,
    inputs: Value,
}

impl Bulk {
    fn read(input: &Value, conditions: &Value) -> Result<Self, String> {
        fields(
            input,
            "bulk assay",
            &["id", "source", "oxides_wt_percent", "excluded_wt_percent"],
        )?;
        label(input, "id")?;
        label(input, "source")?;
        fields(
            conditions,
            "conditions",
            &["h2o_g_per_100g_dry", "fe3_fraction", "source"],
        )?;
        label(conditions, "source")?;
        let water = range(conditions, "h2o_g_per_100g_dry", 0.0, 25.0)?;
        let measured = oxide_masses(field(input, "oxides_wt_percent")?)?;
        for &name in measured.keys() {
            if !MODELED_DRY_OXIDES.contains(&name) && !IRON_REPORTING.contains(&name) {
                return Err(format!(
                    "Unsupported modeled oxide {name}. Use excluded_wt_percent for reported constituents outside the model."
                ));
            }
        }
        if let Some(excluded) = input.get("excluded_wt_percent") {
            let excluded = oxide_masses(excluded)?;
            if excluded
                .keys()
                .any(|key| MODELED_DRY_OXIDES.contains(key) || IRON_REPORTING.contains(key))
            {
                return Err("Supported dry oxides belong in oxides_wt_percent.".into());
            }
        }
        let value = |key: &str| measured.get(key).copied().unwrap_or(0.0);
        let total_reported = measured.values().sum::<f64>();
        if total_reported <= 0.0 {
            return Err("Provide at least one positive dry oxide weight.".into());
        }

        let ferrous = if measured.contains_key("FeO_total") || measured.contains_key("Fe2O3_total")
        {
            if measured.contains_key("FeO")
                || measured.contains_key("Fe2O3")
                || (measured.contains_key("FeO_total") && measured.contains_key("Fe2O3_total"))
            {
                return Err(
                    "Report total iron on one oxide basis, or give measured FeO and Fe2O3.".into(),
                );
            }
            None
        } else {
            Some((
                value("FeO") / MOLAR_MASS[FE],
                2.0 * value("Fe2O3") / FE2O3_MOLAR_MASS,
            ))
        };
        let iron_moles = ferrous.map_or_else(
            || value("FeO_total") / MOLAR_MASS[FE] + 2.0 * value("Fe2O3_total") / FE2O3_MOLAR_MASS,
            |(fe2, fe3)| fe2 + fe3,
        );
        let measured_fraction = ferrous
            .filter(|_| iron_moles > 0.0)
            .map(|(_, fe3)| fe3 / iron_moles);
        let (ferric, ferric_basis) = if conditions.get("fe3_fraction").is_some() {
            (
                range(conditions, "fe3_fraction", 0.0, 1.0)?,
                "user-specified",
            )
        } else if iron_moles == 0.0 {
            (0.0, "iron-free assay")
        } else {
            (
                measured_fraction
                    .ok_or("Provide fe3_fraction when the assay reports total iron.")?,
                "measured FeO and Fe2O3",
            )
        };

        let mut masses = OXIDES.map(value);
        masses[FE] = iron_moles * MOLAR_MASS[FE];
        masses[OXYGEN] = 0.5 * iron_moles * ferric * MOLAR_MASS[OXYGEN];
        let dry_sum: f64 = masses.iter().sum();
        masses[WATER] = water * dry_sum / 100.0;
        let wet_sum = dry_sum + masses[WATER];
        let fractions = masses.map(|mass| mass / wet_sum);
        let inputs = Value::object([
            ("reported_oxide_total_wt_percent", total_reported.into()),
            ("input_fe3_fraction", ferric.into()),
            ("input_fe3_fraction_origin", ferric_basis.into()),
            (
                "measured_fe3_fraction",
                measured_fraction.map_or(Value::Null, Value::from),
            ),
            ("h2o_g_per_100g_dry", water.into()),
            (
                "modeled_wet_bulk_wt_percent",
                report_oxides(&fractions, 100.0),
            ),
            (
                "oxygen_basis",
                "FeO plus 0.5 mol of excess O per mol of supplied ferric Fe".into(),
            ),
        ]);
        Ok(Self { fractions, inputs })
    }
}

pub(crate) fn initial_ferric_fraction(request: &Value) -> Result<f64, String> {
    let bulk = Bulk::read(field(request, "bulk")?, field(request, "conditions")?)?;
    number(&bulk.inputs, "input_fe3_fraction")
}

pub(crate) fn direct_path(request: &Value, path: &Value) -> Result<Vec<Value>, String> {
    fields(path, "P–T path", &["source", "knots"])?;
    label(path, "source")?;
    let knots = list(field(path, "knots")?, "P–T knots", 2, 12)?;
    let steps = request
        .get("steps_per_segment")
        .map_or(Ok(8.0), |_| range(request, "steps_per_segment", 1.0, 64.0))?;
    if steps.fract() != 0.0 {
        return Err("Use a whole number for steps_per_segment.".into());
    }

    let mut controls = Vec::with_capacity(knots.len());
    for knot in knots {
        fields(
            knot,
            "P–T knot",
            &["name", "elapsed_myr", "pressure_gpa", "temperature_c"],
        )?;
        let label = label(knot, "name")?;
        let time = range(knot, "elapsed_myr", 0.0, 1000.0)?;
        if controls
            .last()
            .map_or(time != 0.0, |(_, previous, _, _)| time - previous < 0.001)
        {
            return Err("Start the path at 0 elapsed Myr and separate successive knots by at least 0.001 Myr.".into());
        }
        controls.push((
            label,
            time,
            number(knot, "pressure_gpa")?,
            number(knot, "temperature_c")?,
        ));
    }
    let mut frames = Vec::with_capacity((knots.len() - 1) * steps as usize + 1);
    for (index, pair) in controls.windows(2).enumerate() {
        let [(first, time_a, p_a, t_a), (last, time_b, p_b, t_b)] = pair else {
            unreachable!("two adjacent path knots")
        };
        for step in usize::from(index > 0)..=steps as usize {
            let f = step as f64 / steps;
            let waypoint = if step == 0 {
                Some(*first)
            } else if f == 1.0 {
                Some(*last)
            } else {
                None
            };
            frames.push(Value::object([
                ("elapsed_myr", (time_a + f * (time_b - time_a)).into()),
                ("pressure_gpa", (p_a + f * (p_b - p_a)).into()),
                ("temperature_c", (t_a + f * (t_b - t_a)).into()),
                ("depth_km", Value::Null),
                ("waypoint", waypoint.map_or(Value::Null, Value::from)),
            ]));
        }
    }
    Ok(frames)
}

#[derive(Clone, Copy)]
struct Point {
    pressure_gpa: f64,
    temperature_c: f64,
}

impl Point {
    fn read(frame: &Value) -> Result<Self, String> {
        Ok(Self {
            pressure_gpa: number(frame, "pressure_gpa")?,
            temperature_c: number(frame, "temperature_c")?,
        })
    }
}

fn solve_points(
    calibration: &Calibration,
    fractions: &Composition,
    points: &[Point],
    math: ScalarMath,
) -> Result<Vec<Result<solver::Solution, String>>, String> {
    let workers = std::thread::available_parallelism().map_or(1, |count| count.get());
    solve_points_with_workers(calibration, fractions, points, math, workers)
}

fn solve_points_with_workers(
    calibration: &Calibration,
    fractions: &Composition,
    points: &[Point],
    math: ScalarMath,
    workers: usize,
) -> Result<Vec<Result<solver::Solution, String>>, String> {
    let sample = |point: &Point| {
        solver::solve(
            calibration,
            point.pressure_gpa,
            point.temperature_c,
            fractions,
            math,
        )
    };
    if workers <= 1 || points.len() <= 1 {
        return Ok(points.iter().map(sample).collect());
    }
    std::thread::scope(|scope| {
        let mut pending = Vec::with_capacity(workers.min(points.len()));
        for chunk in points.chunks(points.len().div_ceil(workers)) {
            pending.push(
                std::thread::Builder::new()
                    .spawn_scoped(scope, move || chunk.iter().map(sample).collect::<Vec<_>>())
                    .map_err(|error| {
                        format!("Could not start a phase equilibrium worker: {error}")
                    })?,
            );
        }
        // Join in input order so independent points are identical to a serial run.
        let mut result = Vec::with_capacity(points.len());
        for worker in pending {
            let samples = worker
                .join()
                .map_err(|_| "A phase equilibrium worker stopped unexpectedly.")?;
            result.extend(samples);
        }
        Ok(result)
    })
}

fn report_phases(phases: Vec<solver::Amount>) -> Value {
    let is_solid = |code: &str| !matches!(code, "H2O" | "liq");
    let solid_volume = phases
        .iter()
        .filter(|phase| is_solid(&phase.code))
        .try_fold(0.0, |sum, phase| Some(sum + phase.volume_cm3_per_kg_bulk?))
        .filter(|volume| *volume > 0.0);
    Value::Array(
        phases
            .into_iter()
            .map(|phase| {
                let solid_vol_percent = solid_volume
                    .filter(|_| is_solid(&phase.code))
                    .zip(phase.volume_cm3_per_kg_bulk)
                    .map_or(Value::Null, |(total, volume)| {
                        (100.0 * volume / total).into()
                    });
                let populations = phase
                    .populations
                    .into_iter()
                    .map(|part| {
                        Value::object([
                            ("activity_model", part.model.into()),
                            ("wt_percent", (100.0 * part.fraction).into()),
                            (
                                "component_mass_g_per_100g_bulk",
                                report_oxides(&part.component_mass, 100.0),
                            ),
                            (
                                "endmember_coordinates",
                                Value::Object(
                                    part.endmembers
                                        .into_iter()
                                        .map(|(code, coordinate)| (code, coordinate.into()))
                                        .collect(),
                                ),
                            ),
                        ])
                    })
                    .collect();
                Value::object([
                    ("name", crate::whole_rock::phase_name(&phase.code).into()),
                    ("code", phase.code.into()),
                    ("wt_percent", (100.0 * phase.fraction).into()),
                    (
                        "volume_cm3_per_100g_bulk",
                        phase
                            .volume_cm3_per_kg_bulk
                            .map_or(Value::Null, |v| (v / 10.0).into()),
                    ),
                    ("solid_vol_percent", solid_vol_percent),
                    (
                        "component_mass_g_per_100g_bulk",
                        report_oxides(&phase.component_mass, 100.0),
                    ),
                    ("populations", Value::Array(populations)),
                ])
            })
            .collect(),
    )
}

pub(crate) fn run(request: &Value, installed: &[&Pack]) -> Result<Value, String> {
    run_version(request, installed, select_model(request, None)?)
}

pub(crate) fn run_version(
    request: &Value,
    installed: &[&Pack],
    math: ScalarMath,
) -> Result<Value, String> {
    fields(
        request,
        "metapelite path",
        &[
            "format",
            "bulk",
            "conditions",
            "path",
            "tectonics",
            "steps_per_segment",
            "site",
            "formation",
            "evidence",
            METHOD_FIELD,
        ],
    )?;
    if label(request, "format")? != FORMAT {
        return Err(format!("Use experiment format {FORMAT}."));
    }
    let assay = field(request, "bulk")?;
    let bulk = Bulk::read(assay, field(request, "conditions")?)?;
    let site = request.get("site").map(locate).transpose()?;
    let formation = match request.get("formation") {
        Some(source) if source.get("reference").is_some() => {
            metamorphic::glen_roy_study(request)?.0
        }
        Some(source) => mapped_formation(
            source,
            site.ok_or("Provide the assay site's coordinates for the formation binding.")?,
            installed,
        )?,
        None => Value::Null,
    };
    let context = observations_with_math(request, installed, Body::Earth, math)?;
    let (path, temperature_model) = match (request.get("path"), request.get("tectonics")) {
        (Some(path), None) => (
            direct_path(request, path)?,
            "prescribed pressure and temperature knots",
        ),
        (None, Some(_)) => {
            let (frames, model) = metamorphic::trajectory_with_math(request, math)?;
            (
                frames.iter().map(|f| Value::object(f.fields())).collect(),
                model,
            )
        }
        _ => {
            return Err(
                "Provide either path with pressure and temperature, or tectonics with depth."
                    .into(),
            );
        }
    };
    let calibration = Calibration::get()?;
    let points = path
        .iter()
        .map(Point::read)
        .collect::<Result<Vec<_>, _>>()?;
    let results = solve_points(calibration, &bulk.fractions, &points, math)?;
    let mut frames = Vec::with_capacity(path.len());
    let mut warnings = 0usize;
    let mut changes = Vec::new();
    let mut previous = None::<(f64, Value)>;
    for ((mut frame, point), solution) in path.into_iter().zip(points).zip(results) {
        let time = number(&frame, "elapsed_myr")?;
        let solution = solution.map_err(|error| {
            let Point {
                pressure_gpa,
                temperature_c,
            } = point;
            format!("At {time:.4} Myr, {pressure_gpa:.4} GPa and {temperature_c:.2} °C. {error}")
        })?;
        let assemblage = Value::Array(
            solution
                .phases
                .iter()
                .map(|phase| phase.code.clone().into())
                .collect(),
        );
        if let Some((time_before, before)) = previous.take()
            && before != assemblage
        {
            changes.push(Value::object([
                ("from", before),
                ("to", assemblage.clone()),
                ("elapsed_myr_lower", time_before.into()),
                ("elapsed_myr_upper", time.into()),
            ]));
        }
        previous = Some((time, assemblage.clone()));
        let phases = report_phases(solution.phases);
        warnings += usize::from(solution.refinement_limit);
        let Value::Object(fields) = &mut frame else {
            unreachable!("trajectory frames are objects");
        };
        for (key, data) in [
            ("assemblage", assemblage),
            ("phases", phases),
            (
                "equilibrium",
                if solution.refinement_limit {
                    "search-limit"
                } else {
                    "solved"
                }
                .into(),
            ),
            ("gibbs_kj_per_kg_bulk", solution.gibbs_kj_per_kg.into()),
            (
                "max_bulk_balance_residual_wt_percent",
                (100.0 * solution.balance_residual).into(),
            ),
            (
                "largest_tested_tangent_deficit_kj_per_kg_phase",
                solution.tangent_deficit.into(),
            ),
        ] {
            fields.insert(key.to_owned(), data);
        }
        frames.push(frame);
    }
    Ok(Value::object([
        ("format", RESULT_FORMAT.into()),
        ("model", model(math).into()),
        ("volume_method", VOLUME_METHOD.into()),
        ("app_version", env!("CARGO_PKG_VERSION").into()),
        ("thermodynamics", calibration.provenance.clone()),
        ("bulk", assay.clone()),
        ("bulk_preparation", bulk.inputs),
        ("formation", formation),
        ("observations", context),
        ("temperature_model", temperature_model.into()),
        ("request", request.clone()),
        ("frames", Value::Array(frames)),
        ("search_limit_frames", (warnings as f64).into()),
        ("assemblage_changes", Value::Array(changes)),
    ]))
}

pub(crate) fn import_assay(request: &mut Value, file: &Path) -> Result<(), String> {
    if request.get("format").and_then(Value::text) != Some(FORMAT) {
        return Err(format!(
            "Import a whole-rock assay into a {FORMAT} scenario."
        ));
    }
    let mut text = String::new();
    File::open(file)
        .and_then(|stream| stream.take(262_145).read_to_string(&mut text))
        .map_err(|err| format!("Read whole-rock assay {}: {err}", file.display()))?;
    if text.len() > 262_144 {
        return Err("Choose a UTF-8 assay CSV under 256 KiB.".into());
    }
    let rows = data::csv_rows(text.trim_start_matches('\u{feff}'))?;
    let mut rows = rows
        .iter()
        .filter(|row| row.iter().any(|cell| !cell.trim().is_empty()));
    let header = rows.next().ok_or("Missing assay CSV header.")?;
    let data = rows.next().ok_or("Supply one whole-rock assay row.")?;
    if rows.next().is_some() || header.len() != data.len() {
        return Err("Use one assay row with the same number of fields as the CSV header.".into());
    }

    let mut names = HashSet::new();
    let mut identity = BTreeMap::new();
    let mut oxides = BTreeMap::new();
    let mut excluded = BTreeMap::new();
    let mut settings = BTreeMap::new();
    let mut settings_source = None;
    let mut coordinates = BTreeMap::new();
    for (name, value) in header.iter().zip(data) {
        let name = name.trim();
        if !names.insert(name.to_ascii_lowercase()) || name.is_empty() {
            return Err(format!("Invalid or repeated assay column {name}."));
        }
        let value = value.trim();
        if value.is_empty() {
            continue;
        }
        if name.eq_ignore_ascii_case("sample_id") || name.eq_ignore_ascii_case("source") {
            let key = if name.eq_ignore_ascii_case("source") {
                "source"
            } else {
                "id"
            };
            identity.insert(key.to_owned(), value.into());
            continue;
        }
        if name.eq_ignore_ascii_case("conditions_source") {
            settings_source = Some(value);
            continue;
        }
        let numeric = value
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or_else(|| format!("Column {name} needs a number or an empty cell."))?;
        if let Some(key) = MODELED_DRY_OXIDES
            .iter()
            .chain(&IRON_REPORTING)
            .find(|key| name.eq_ignore_ascii_case(key))
        {
            oxides.insert((*key).to_owned(), numeric.into());
        } else if let Some(key) = name.strip_prefix("exclude_").filter(|key| !key.is_empty()) {
            excluded.insert(key.to_owned(), numeric.into());
        } else if ["h2o_g_per_100g_dry", "fe3_fraction"].contains(&name) {
            settings.insert(name.to_owned(), numeric.into());
        } else if ["latitude", "longitude"].contains(&name) {
            coordinates.insert(name.to_owned(), numeric.into());
        } else {
            return Err(format!(
                "Unknown assay column {name}. Prefix excluded measurements with exclude_."
            ));
        }
    }
    let speciated_iron = !oxides.contains_key("FeO_total") && !oxides.contains_key("Fe2O3_total");
    identity.insert("oxides_wt_percent".to_owned(), Value::Object(oxides));
    if !excluded.is_empty() {
        identity.insert("excluded_wt_percent".to_owned(), Value::Object(excluded));
    }
    let assay = Value::Object(identity);
    let mut conditions = field(request, "conditions")?.clone();
    let Value::Object(filters) = &mut conditions else {
        return Err("Supply an object for water and oxidation conditions.".into());
    };
    if let Some(source) = settings_source {
        filters.insert("source".to_owned(), source.into());
    } else if !settings.is_empty() {
        filters.insert(
            "source".to_owned(),
            "Assay CSV and supplied scenario settings".into(),
        );
    }
    if speciated_iron && !settings.contains_key("fe3_fraction") {
        filters.remove("fe3_fraction");
    }
    filters.extend(settings);
    Bulk::read(&assay, &conditions)?;
    let new_site = if coordinates.is_empty() {
        None
    } else {
        let source = Value::Object(coordinates);
        locate(&source)?;
        Some(source)
    };
    let same_site = new_site
        .as_ref()
        .is_some_and(|site| Some(site) == request.get("site"));
    let Value::Object(fields) = request else {
        unreachable!("checked request format");
    };
    fields.insert("bulk".to_owned(), assay);
    fields.insert("conditions".to_owned(), conditions);
    if !same_site {
        for key in ["site", "formation", "evidence"] {
            fields.remove(key);
        }
        if let Some(site) = new_site {
            fields.insert("site".to_owned(), site);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;

    #[test]
    fn parallel_equilibria_keep_identical_results_and_errors_in_input_order() {
        let calibration = thermo::synthetic_calibration();
        let mut bulk = Composition::default();
        bulk[0] = 0.625;
        bulk[1] = 0.25;
        bulk[WATER] = 0.125;
        let points = [
            (0.3, 480.0),
            (1.1, 600.0),
            (0.75, 700.0),
            (0.6, 620.0),
            (0.4, 740.0),
            (0.35, 470.0),
        ]
        .map(|(pressure_gpa, temperature_c)| Point {
            pressure_gpa,
            temperature_c,
        });
        let run = |workers| {
            solve_points_with_workers(&calibration, &bulk, &points, ScalarMath::Portable, workers)
                .unwrap()
                .into_iter()
                .map(|state| {
                    state.map(|solution| {
                        (
                            report_phases(solution.phases).encode(),
                            solution.gibbs_kj_per_kg.to_bits(),
                            solution.balance_residual.to_bits(),
                            solution.tangent_deficit.to_bits(),
                            solution.refinement_limit,
                        )
                    })
                })
                .collect::<Vec<_>>()
        };
        let serial = run(1);
        assert!(serial[1].as_ref().unwrap_err().contains("Pressure"));
        assert!(serial[4].as_ref().unwrap_err().contains("Temperature"));
        assert_eq!(run(3), serial);
        assert_eq!(run(8), serial);
    }

    #[test]
    #[ignore = "requires local reference inputs"]
    fn benchmark_paths_reproduce_reference_phase_families_and_close_the_bulk() {
        fn family(name: &str) -> &str {
            match name {
                "hem" | "ilm" | "hemilm" => "Fe–Ti oxide solution",
                name => name,
            }
        }
        let reference = parse(include_str!(
            "../tests/fixtures/metapelite-magemin-v2.1.0.json"
        ))
        .unwrap();
        let cases = list(
            field(&reference, "cases").unwrap(),
            "reference cases",
            11,
            11,
        )
        .unwrap();
        let thermo = Calibration::get().unwrap();
        let mut count = 0;
        let mut matched = 0;
        let mut largest_error: f64 = 0.0;
        for case in cases {
            let bulk = Bulk::read(
                field(case, "bulk").unwrap(),
                field(case, "conditions").unwrap(),
            )
            .unwrap();
            let points = list(field(case, "points").unwrap(), "reference points", 4, 8).unwrap();
            for point in points {
                let p = number(point, "pressure_gpa").unwrap();
                let t = number(point, "temperature_c").unwrap();
                let actual =
                    solver::solve(thermo, p, t, &bulk.fractions, ScalarMath::Portable).unwrap();
                assert!(!actual.refinement_limit, "{p} GPa, {t} °C");
                assert!(actual.balance_residual < solver::BALANCE_TOLERANCE);
                let Value::Object(weights) = field(point, "phase_wt_percent").unwrap() else {
                    panic!("invalid reference phase amounts");
                };
                let mut estimated = BTreeMap::<&str, f64>::new();
                let mut expected = BTreeMap::<&str, f64>::new();
                for phase in &actual.phases {
                    *estimated.entry(family(&phase.code)).or_default() += phase.fraction * 100.0;
                }
                for (phase, wt) in weights {
                    *expected.entry(family(phase)).or_default() += wt.number().unwrap();
                }
                let significant = |modes: &BTreeMap<&str, f64>| {
                    modes
                        .iter()
                        .filter(|(_, wt)| **wt >= 0.1)
                        .map(|(phase, _)| (*phase).to_owned())
                        .collect::<HashSet<_>>()
                };
                matched += usize::from(significant(&estimated) == significant(&expected));
                for key in estimated.keys().chain(expected.keys()) {
                    let a = estimated.get(key).copied().unwrap_or_default();
                    let b = expected.get(key).copied().unwrap_or_default();
                    largest_error = largest_error.max((a - b).abs());
                }
                count += 1;
            }
        }
        assert_eq!(count, 80);
        assert!(matched >= 78, "matched only {matched} assemblages");
        assert!(
            largest_error < 0.4,
            "mode error {largest_error} weight percentage points"
        );
    }

    #[test]
    fn csv_import_replaces_sample_provenance_and_uses_measured_or_explicit_iron() {
        let mut request = parse(EXAMPLE).unwrap();
        let example = Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/examples/metapelite-assay.csv"
        ));
        import_assay(&mut request, example).unwrap();
        assert!(request.get("formation").is_none() && request.get("site").is_none());
        let assay = field(&request, "bulk").unwrap();
        assert_eq!(label(assay, "id").unwrap(), "Worldwide median pelite");
        let conditions = field(&request, "conditions").unwrap();
        let bulk = Bulk::read(assay, conditions).unwrap();
        assert_eq!(number(&bulk.inputs, "input_fe3_fraction").unwrap(), 0.23);
        assert!((bulk.fractions[WATER] - 3.0 / 103.0).abs() < 1e-14);

        let speciated = parse(r#"{"id":"test","source":"unit fixture","oxides_wt_percent":{"SiO2":62,"Al2O3":22,"FeO":7.1844,"Fe2O3":1.59687}}"#).unwrap();
        let dry = parse(r#"{"h2o_g_per_100g_dry":0,"source":"unit fixture"}"#).unwrap();
        let modeled = Bulk::read(&speciated, &dry).unwrap();
        assert!((number(&modeled.inputs, "input_fe3_fraction").unwrap() - 1.0 / 6.0).abs() < 1e-14);
        assert_eq!(modeled.fractions[WATER], 0.0);
        let over_oxidized =
            parse(r#"{"h2o_g_per_100g_dry":0,"fe3_fraction":1.1,"source":"unit fixture"}"#)
                .unwrap();
        assert!(Bulk::read(&speciated, &over_oxidized).is_err());
    }

    #[test]
    #[ignore = "requires local reference inputs"]
    fn solver_handles_a_reduced_oxide_basis_and_rejects_extrapolation() {
        let thermo = Calibration::get().unwrap();
        let mut silica = Composition::default();
        silica[0] = 1.0;
        let equilibrated =
            solver::solve(thermo, 0.5, 610.0, &silica, ScalarMath::Portable).unwrap();
        assert_eq!(equilibrated.phases.len(), 1);
        assert_eq!(equilibrated.phases[0].code, "q");
        assert_eq!(equilibrated.phases[0].fraction, 1.0);
        assert!(solver::solve(thermo, 1.1, 620.0, &silica, ScalarMath::Portable).is_err());
        assert!(solver::solve(thermo, 0.4, 735.0, &silica, ScalarMath::Portable).is_err());
    }
}

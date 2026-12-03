//! Direct residual comparisons for the four pinned laboratory and field controls.

use crate::{
    experiment::{field, fields, label, number},
    json::{self, Value},
    metabasite,
    metapelite::coupled,
    packs::{Pack, sha256_hex},
    project::{self, study},
    research::receipt,
};

pub(super) const FORMAT: &str = "palikoi-reference-diagnosis/1";
const ACEBUCHES: &str = include_str!("../../tests/fixtures/acebuches-lopez-castro.json");
const WHETSTONE: &str = include_str!("../../tests/fixtures/whetstone-lake-egad071.json");
const CAPSULE_CONTRASTS: &str =
    include_str!("../../tests/fixtures/capsule-water-redox-contrasts.json");

pub(super) fn needs_packs(request: &Value) -> bool {
    matches!(
        study::text(request, "case"),
        Some("whetstone" | "west-buchan")
    )
}

fn term(status: &str, detail: &str) -> Value {
    Value::object([("status", status.into()), ("detail", detail.into())])
}

fn residual(model: Option<f64>, observed: f64, spread: Option<f64>, unit: &str) -> Value {
    let residual = model.map(|predicted| predicted - observed);
    Value::object([
        ("observed", observed.into()),
        ("predicted", model.map_or(Value::Null, Value::from)),
        ("residual", residual.map_or(Value::Null, Value::from)),
        ("units", unit.into()),
        (
            "measured_uncertainty",
            spread.map_or(Value::Null, Value::from),
        ),
        (
            "residual_at_observed_bounds",
            spread
                .zip(residual)
                .map_or(Value::Null, |(spread, residual)| {
                    Value::Array(vec![(residual - spread).into(), (residual + spread).into()])
                }),
        ),
    ])
}

fn phase_value(frame: &Value, code: &str, key: &str) -> Option<f64> {
    let phases = study::rows(frame, "phases");
    if phases.is_empty() {
        return None;
    }
    match phases
        .iter()
        .find(|phase| study::text(phase, "code") == Some(code))
    {
        Some(phase) => phase.get(key).and_then(Value::number),
        None => Some(0.0),
    }
}

fn capsule(sample: &str, contrasts: bool) -> Result<Value, String> {
    let (input, raw) = if sample == "acebuches" {
        (metabasite::EXAMPLE, ACEBUCHES)
    } else {
        (
            metabasite::HELD_OUT_EXAMPLE,
            metabasite::CAPSULE_OBSERVATIONS,
        )
    };
    let observed = json::parse(raw)?;
    let model = metabasite::run(&json::parse(input)?, &[])?;
    let mut rows = Vec::new();
    for run in study::rows(&observed, "runs") {
        let id = label(run, "id")?;
        let pressure = number(run, "pressure_gpa")?;
        let temperature = number(run, "temperature_c")?;
        let frame = study::rows(&model, "frames")
            .iter()
            .find(|frame| {
                number(frame, "pressure_gpa").is_ok_and(|p| (p - pressure).abs() <= 1e-9)
                    && number(frame, "temperature_c").is_ok_and(|t| (t - temperature).abs() <= 1e-8)
            })
            .ok_or_else(|| format!("No prescribed model state matches capsule {id}."))?;
        let mut modes = Vec::new();
        if let Some(Value::Object(data)) = run.get("modes") {
            for (phase, values) in data {
                let Value::Array(values) = values else {
                    return Err("Expected capsule mode and standard deviation.".into());
                };
                let [amount, deviation] = values.as_slice() else {
                    return Err("Expected two mode values.".into());
                };
                let amount = amount.number().ok_or("Missing measured capsule mode.")?;
                let predicted = if phase == "liq" {
                    frame
                        .get("condensed_melt_wt_percent")
                        .and_then(Value::number)
                } else {
                    // The measured denominators exclude any free fluid.
                    let mass: f64 = study::rows(frame, "phases")
                        .iter()
                        .filter(|p| study::text(p, "code") != Some("H2O"))
                        .filter_map(|p| p.get("wt_percent").and_then(Value::number))
                        .sum();
                    phase_value(frame, phase, "wt_percent")
                        .filter(|_| mass > 0.0)
                        .map(|weight| 100.0 * weight / mass)
                };
                modes.push(Value::object([
                    ("phase", phase.as_str().into()),
                    (
                        "comparison",
                        residual(predicted, amount, deviation.number(), "wt% condensed bulk"),
                    ),
                ]));
            }
        } else {
            modes.push(Value::object([
                ("phase", "liq".into()),
                (
                    "comparison",
                    residual(
                        frame.get("melt_vol_percent").and_then(Value::number),
                        number(run, "melt_vol_percent")?,
                        None,
                        "vol% modeled bulk",
                    ),
                ),
            ]));
        }
        rows.push(Value::object([
            ("id", id.into()),
            ("observed", run.clone()),
            ("model_state", frame.clone()),
            ("mode_residuals", Value::Array(modes)),
        ]));
    }
    let mut result = Value::object([
        ("case", sample.into()),
        ("observation_source", field(&observed, "source")?.clone()),
        (
            "observation_fixture_sha256",
            sha256_hex(raw.as_bytes()).into(),
        ),
        ("calculation", field(&model, "model")?.clone()),
        (
            "calculation_request_sha256",
            sha256_hex(input.as_bytes()).into(),
        ),
        ("pinned_calibration", field(&model, "bulk")?.clone()),
        ("capsules", Value::Array(rows)),
        (
            "terms",
            Value::object([
                (
                    "analytical_error",
                    if sample == "acebuches" {
                        term(
                            "unreported",
                            "The melt observations provide no numerical uncertainties for residual propagation.",
                        )
                    } else {
                        term(
                            "measured-mode-sd",
                            "Mode residual bounds use the capsule's reported one-standard-deviation mode errors; pressure and temperature applicability remain separate.",
                        )
                    },
                ),
                (
                    "water_redox",
                    term(
                        "fixed-by-grid",
                        "This calibration has a single assumed bulk water and ferric fraction; their effects require comparable grids or a controlled live-solver calculation.",
                    ),
                ),
                (
                    "fractionation",
                    term(
                        "unresolved",
                        "The calculation uses closed equilibria at separate capsule conditions; relict phases can record processes outside that model.",
                    ),
                ),
                (
                    "calibration_domain",
                    term(
                        "documented-by-state",
                        "Each modeled state carries its contributing grid points and phase-boundary status.",
                    ),
                ),
            ]),
        ),
    ]);
    if contrasts && let Value::Object(fields) = &mut result {
        let contrasts = controlled_capsules(sample, raw, &observed)?;
        let Some(Value::Object(terms)) = fields.get_mut("terms") else {
            return Err("Missing capsule diagnosis terms.".into());
        };
        terms.insert(
            "water_redox".into(),
            term("controlled-direct-equilibria", "One-at-a-time water and ferric-fraction contrasts use direct equilibria at the same measured P–T. These scenario changes cannot identify unmeasured initial capsule water or iron oxidation."),
        );
        fields.insert("controlled_capsule_contrasts".into(), contrasts);
    }
    Ok(result)
}

fn controlled_capsules(sample: &str, raw: &str, observations: &Value) -> Result<Value, String> {
    let archive = json::parse(CAPSULE_CONTRASTS)?;
    let case = study::rows(&archive, "cases")
        .iter()
        .find(|case| study::text(case, "id") == Some(sample))
        .ok_or("No direct capsule contrast for this assay.")?;
    if label(case, "observation_sha256")? != sha256_hex(raw.as_bytes()) {
        return Err("The capsule contrast assay differs from its source pin.".into());
    }
    let scenarios = study::rows(case, "scenarios");
    let baseline = scenarios
        .first()
        .ok_or("Missing direct capsule baseline.")?;
    let mode = |scenario: &Value, id: &str| {
        let record = study::rows(scenario, "modes")
            .iter()
            .find(|row| study::text(row, "record_id") == Some(id))
            .ok_or_else(|| format!("Missing capsule contrast at {id}."))?;
        number(record, "melt_percent")
    };
    let units = label(case, "melt_units")?;
    let comparisons = study::rows(observations, "runs")
        .iter()
        .map(|run| {
            let id = label(run, "id")?;
            let baseline = mode(baseline, id)?;
            let measured = if sample == "acebuches" {
                Some(number(run, "melt_vol_percent")?)
            } else {
                run.get("modes")
                    .and_then(|modes| study::rows(modes, "liq").first())
                    .and_then(Value::number)
            };
            let results = scenarios
                .iter()
                .map(|scenario| {
                    let melt = mode(scenario, id)?;
                    Ok(Value::object([
                        ("scenario", field(scenario, "id")?.clone()),
                        ("predicted_melt_percent", melt.into()),
                        (
                            "change_from_direct_baseline_percentage_points",
                            (melt - baseline).into(),
                        ),
                        (
                            "model_minus_measured_percentage_points",
                            measured.map_or(Value::Null, |observed| (melt - observed).into()),
                        ),
                    ]))
                })
                .collect::<Result<Vec<_>, String>>()?;
            Ok(Value::object([
                ("record_id", id.into()),
                (
                    "measured_melt_percent",
                    measured.map_or(Value::Null, Value::from),
                ),
                ("scenarios", Value::Array(results)),
            ]))
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(Value::object([
        ("format", field(&archive, "format")?.clone()),
        (
            "fixture_sha256",
            sha256_hex(CAPSULE_CONTRASTS.as_bytes()).into(),
        ),
        ("engine", field(&archive, "reference_engine")?.clone()),
        ("oxide_order", field(&archive, "oxide_order")?.clone()),
        ("units", units.into()),
        ("case", case.clone()),
        ("comparisons", Value::Array(comparisons)),
    ]))
}

fn change(setup: &mut Value, section: &str, key: &str, value: Value) -> Result<(), String> {
    let Value::Object(setup) = setup else {
        return Err("Expected a saved project setup object.".into());
    };
    let Some(Value::Object(experiment)) = setup.get_mut("experiment") else {
        return Err("Expected a coupled experiment object.".into());
    };
    let target = if section.is_empty() {
        experiment
    } else {
        let Some(Value::Object(target)) = experiment.get_mut(section) else {
            return Err(format!("The coupled setup lacks {section}."));
        };
        target
    };
    target.insert(key.into(), value);
    Ok(())
}

fn field_metrics(project: &Value, specimen: Option<&Value>) -> Result<Value, String> {
    let peak = study::peak(project)?;
    let simulation = field(project, "simulation")?;
    let index = field(&peak, "frame_index")?
        .u64()
        .ok_or("Missing peak index.")?;
    let frame = study::rows(simulation, "frames")
        .get(index as usize)
        .ok_or("Peak lies outside the replayed frame list.")?;
    let mut modes = Vec::new();
    if let Some(specimen) = specimen {
        let Value::Object(observations) = field(specimen, "mode_vol_percent")? else {
            return Err("Expected source phase volume modes.".into());
        };
        let uncertainties = field(specimen, "mode_uncertainty_pp")?;
        for (phase, observed) in observations {
            modes.push(Value::object([
                ("phase", phase.as_str().into()),
                (
                    "comparison",
                    residual(
                        phase_value(frame, phase, "solid_vol_percent"),
                        observed.number().ok_or("Expected a measured mode.")?,
                        uncertainties.get(phase).and_then(Value::number),
                        "solid vol%",
                    ),
                ),
            ]));
        }
    }
    Ok(Value::object([
        ("peak", peak),
        ("mode_residuals", Value::Array(modes)),
        ("model", field(simulation, "model")?.clone()),
        (
            "thermodynamic_calibration",
            field(simulation, "thermodynamics")?.clone(),
        ),
        (
            "search_limit_frames",
            field(simulation, "search_limit_frames")?.clone(),
        ),
        ("project_sha256", study::digest(project).into()),
    ]))
}

fn scenario(
    setup: &Value,
    group: &str,
    key: &str,
    value: f64,
    specimen: Option<&Value>,
    packs: &[&Pack],
) -> Result<Value, String> {
    let mut trial = setup.clone();
    let input = value.into();
    if group == "fractionation" {
        change(
            &mut trial,
            "",
            "coupled_model",
            coupled::ENERGETIC_MODEL.into(),
        )?;
        change(
            &mut trial,
            "",
            "fractionation",
            Value::object([
                ("phases", Value::Array(vec!["g".into()])),
                ("isolation_fraction", input),
                ("mode", "prograde-growth-only".into()),
            ]),
        )?;
    } else {
        change(&mut trial, group, key, input)?;
    }
    let project = project::create(&trial, packs)?;
    Ok(Value::object([
        ("setting", key.into()),
        ("setting_value", value.into()),
        ("setup", trial),
        ("measured_comparison", field_metrics(&project, specimen)?),
    ]))
}

fn field_case(sample: &str, archived: Option<&Value>, packs: &[&Pack]) -> Result<Value, String> {
    let whetstone = sample == "whetstone";
    let defaults = if whetstone {
        include_str!("../../examples/whetstone-g2-coupled-setup.json")
    } else {
        include_str!("../../examples/buchan-kinnairdy-coupled-setup.json")
    };
    let base = if let Some(archived) = archived {
        project::reopen(archived, packs)?
    } else {
        project::create(&json::parse(defaults)?, packs)?
    };
    let setup = field(&base, "setup")?.clone();
    let assay = field(&base, "assay")?;
    let expected_id = if whetstone { "JFW-26" } else { "43945" };
    let request = field(&setup, "experiment")?;
    let binding = field(&setup, "assay")?;
    let expected_pack = if whetstone {
        "earth-ontario-grenville"
    } else {
        "earth-uk-buchan-observations"
    };
    if label(binding, "sample_id")? != expected_id
        || label(binding, "pack")? != expected_pack
        || label(request, "format")? != coupled::FORMAT
    {
        return Err(format!(
            "Supply the pinned {expected_id} coupled project for {sample}."
        ));
    }
    let fixture = whetstone.then(|| json::parse(WHETSTONE)).transpose()?;
    let specimen = fixture
        .as_ref()
        .and_then(|fixture| fixture.get("specimens"))
        .and_then(|specimens| specimens.get("G2"));
    let baseline = field_metrics(&base, specimen)?;
    if !whetstone && study::rows(field(&baseline, "peak")?, "observed_presence").is_empty() {
        return Err("The West Buchan project lacks its source phase-presence record.".into());
    }
    let ferric = number(
        field(field(&base, "simulation")?, "bulk_preparation")?,
        "input_fe3_fraction",
    )?;
    let water = if whetstone { [2.0, 6.0] } else { [0.75, 4.0] };
    let trials = [
        ("conditions", "h2o_g_per_100g_dry", water[0]),
        ("conditions", "h2o_g_per_100g_dry", water[1]),
        ("conditions", "fe3_fraction", (ferric - 0.05).max(0.0)),
        ("conditions", "fe3_fraction", (ferric + 0.05).min(1.0)),
        ("fractionation", "garnet_core_isolation_fraction", 0.0),
        ("fractionation", "garnet_core_isolation_fraction", 0.5),
    ];
    let variants = trials
        .into_iter()
        .map(|(group, key, value)| scenario(&setup, group, key, value, specimen, packs))
        .collect::<Result<Vec<_>, _>>()?;
    let obs = if let Some(fixture) = fixture.as_ref() {
        Value::object([
            ("fixture_sha256", sha256_hex(WHETSTONE.as_bytes()).into()),
            ("source", field(fixture, "sources")?.clone()),
            (
                "measured_modes",
                field(specimen.ok_or("Missing G2 controls.")?, "mode_vol_percent")?.clone(),
            ),
        ])
    } else {
        field(assay, "record")?.clone()
    };
    Ok(Value::object([
        ("case", sample.into()),
        ("sample_id", expected_id.into()),
        ("baseline_setup", setup),
        ("source_pins", field(&base, "pack_pins")?.clone()),
        ("observation_source", obs),
        ("baseline", baseline),
        ("controlled_variants", Value::Array(variants)),
        (
            "terms",
            Value::object([
                (
                    "analytical_error",
                    if whetstone {
                        term(
                            "partly-reported",
                            "Residual bounds use reported mode errors for staurolite and plagioclase. Other mode error terms are unreported.",
                        )
                    } else {
                        term(
                            "presence-only",
                            "The source records phase presence. Mode weights and analytical errors for these phase flags are unreported.",
                        )
                    },
                ),
                (
                    "water_redox",
                    term(
                        "controlled-contrasts",
                        "Each experiment varies one input with the other inputs held at the saved setup. The scenario bounds are sensitivity assumptions.",
                    ),
                ),
                (
                    "fractionation",
                    term(
                        "controlled-contrasts",
                        "Compare the two v3 variants at the same heat settings to isolate the effect of the stated garnet-core removal assumption.",
                    ),
                ),
                (
                    "calibration_domain",
                    term(
                        "documented-by-state",
                        "The equilibrium calibration, status and numerical search limits accompany each result. Separating calibration bias requires an independently calibrated alternative.",
                    ),
                ),
            ]),
        ),
    ]))
}

pub(super) fn run(request: &Value, packs: &[&Pack]) -> Result<Value, String> {
    fields(
        request,
        "reference diagnosis",
        &["case", "project", "capsule_contrasts", "attribution"],
    )?;
    let case = label(request, "case")?;
    let contrasts = match request.get("capsule_contrasts") {
        Some(Value::Bool(value)) => *value,
        None => false,
        _ => return Err("Use true or false for capsule_contrasts.".into()),
    };
    let attribution = match request.get("attribution") {
        Some(Value::Bool(value)) => *value,
        None => false,
        _ => return Err("Use true or false for attribution.".into()),
    };
    let mut report = match case {
        "acebuches" | "16lzwx2" if request.get("project").is_none() => capsule(case, contrasts)?,
        "whetstone" | "west-buchan" if !contrasts => field_case(case, request.get("project"), packs)?,
        "lascar" if request.get("project").is_none() && !contrasts => {
            field(&super::calibration::run(&Value::object([("case", "lascar".into())]), packs)?, "result")?.clone()
        }
        _ => return Err("Choose acebuches, 16lzwx2, lascar, whetstone or west-buchan. Supply an optional project only for field comparisons.".into()),
    };
    if attribution
        && matches!(case, "acebuches" | "whetstone")
        && let Value::Object(ref mut fields) = report
    {
        let attr_req = Value::object([("case", case.into())]);
        let attr_receipt = super::calibration::run(&attr_req, packs)?;
        fields.insert(
            "calibration_attribution".into(),
            field(&attr_receipt, "result")?.clone(),
        );
    }
    Ok(receipt(FORMAT, request, report))
}

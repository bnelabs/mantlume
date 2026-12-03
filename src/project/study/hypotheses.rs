//! Digest-approved comparison of competing physical scenarios against the same data.

use super::{
    PHASE_THRESHOLD_WT_PERCENT, create, difference, digest, peak, reopen, rows, sensitivity, text,
};
use crate::{
    experiment::{field, fields, label, list, number},
    json::Value,
    packs::Pack,
    research::{bounded, count},
};
use std::collections::BTreeSet;

const SUITE: &str = "palikoi-hypothesis-suite/1";
pub(super) const PREVIEW: &str = "palikoi-hypothesis-preview/1";
pub(crate) const COMPARISON: &str = "palikoi-hypothesis-comparison/1";
pub(crate) const OROGENIC: &str = "orogenic-pttd-coupled/v1";

type Validation<'a> = (&'a str, &'a str, &'a Value);

fn validate_suite(suite: &Value) -> Result<(), String> {
    fields(
        suite,
        "hypothesis suite",
        &[
            "format",
            "question",
            "hypotheses",
            "validation",
            "validation_sha256",
            "bayesian",
        ],
    )?;
    if label(suite, "format")? != SUITE {
        return Err(format!("Use {SUITE}."));
    }
    label(suite, "question")?;
    let mut ids = BTreeSet::new();
    for row in list(field(suite, "hypotheses")?, "competing hypotheses", 2, 12)? {
        fields(row, "hypothesis", &["id", "statement", "changes"])?;
        let id = label(row, "id")?;
        label(row, "statement")?;
        if !ids.insert(id) {
            return Err(format!("Duplicate hypothesis {id}."));
        }
        let Value::Object(changes) = field(row, "changes")? else {
            return Err("A hypothesis needs a changes object.".into());
        };
        for (name, value) in changes {
            let parameter = sensitivity(name)?;
            if !value
                .number()
                .is_some_and(|number| (parameter.min..=parameter.max).contains(&number))
            {
                return Err(format!("{name} is outside the documented Study domain."));
            }
        }
    }
    validate_observations(suite)?;
    if let Some(bayesian) = suite.get("bayesian") {
        fields(
            bayesian,
            "shared Bayesian comparison",
            &[
                "source",
                "samples",
                "observations",
                "seed",
                "walkers",
                "steps",
                "burn_in",
                "parameters",
            ],
        )?;
        let reserved = validation_rows(suite)?;
        for sample in list(
            field(bayesian, "observations")?,
            "Bayesian observations",
            1,
            64,
        )? {
            let id = label(sample, "id")?;
            if label(sample, "role")? == "fit"
                && reserved.iter().any(|(reserved, _, _)| *reserved == id)
            {
                return Err(format!(
                    "Reserved validation observation {id} cannot be used in the fit."
                ));
            }
        }
        let parameters = list(
            field(bayesian, "parameters")?,
            "shared fitted parameters",
            1,
            16,
        )?;
        for parameter in parameters {
            let name = label(parameter, "name")?;
            if rows(suite, "hypotheses").iter().any(|row| {
                row.get("changes")
                    .is_some_and(|changes| changes.get(name).is_some())
            }) {
                return Err(format!(
                    "Fixed hypothesis change {name} cannot also be fitted."
                ));
            }
        }
    }
    Ok(())
}

fn validate_observations(request: &Value) -> Result<(), String> {
    let held_out = field(request, "validation")?;
    if request.get("validation_sha256").is_some()
        && digest(held_out) != label(request, "validation_sha256")?
    {
        return Err("Reserved observations differ from the declared validation SHA-256.".into());
    }
    let mut ids = BTreeSet::new();
    for (id, kind, row) in validation_rows(request)? {
        if !ids.insert(id) {
            return Err(format!("Duplicate validation record {id}."));
        }
        label(row, "source")?;
        match kind {
            "presence" => {
                fields(
                    row,
                    "reserved phase presence",
                    &["id", "kind", "source", "phase", "present"],
                )?;
                label(row, "phase")?;
                if !matches!(row.get("present"), Some(Value::Bool(_))) {
                    return Err("Use true or false for observed presence.".into());
                }
            }
            "mode-wt-percent" | "mode-solid-vol-percent" => {
                fields(
                    row,
                    "reserved phase mode",
                    &["id", "kind", "source", "phase", "observed", "sigma"],
                )?;
                label(row, "phase")?;
                bounded(row, "observed", 0.0, 100.0)?;
                bounded(row, "sigma", 1e-6, 100.0)?;
            }
            "oxide-wt-percent" => {
                fields(
                    row,
                    "reserved EPMA measurement",
                    &[
                        "id", "kind", "source", "phase", "oxide", "observed", "sigma",
                    ],
                )?;
                label(row, "phase")?;
                label(row, "oxide")?;
                bounded(row, "observed", 0.0, 100.0)?;
                bounded(row, "sigma", 1e-6, 100.0)?;
            }
            "cooling-age-ma" => {
                fields(
                    row,
                    "reserved cooling age",
                    &["id", "kind", "source", "observed", "sigma", "diffusion"],
                )?;
                bounded(row, "observed", 0.0, 4600.0)?;
                bounded(row, "sigma", 1e-6, 4600.0)?;
                let Value::Object(spec) = field(row, "diffusion")? else {
                    return Err("Use a diffusion setup object.".into());
                };
                if spec.contains_key("history")
                    || text(field(row, "diffusion")?, "mode") != Some("daughter-growth")
                {
                    return Err("Use a daughter-growth setup. The thermal history comes from each verified coupled run.".into());
                }
            }
            _ => return Err(format!("Unsupported held-out observation kind {kind}.")),
        }
    }
    Ok(())
}

fn validation_rows(suite: &Value) -> Result<Vec<Validation<'_>>, String> {
    list(
        field(suite, "validation")?,
        "reserved validation data",
        1,
        256,
    )?
    .iter()
    .map(|row| Ok((label(row, "id")?, label(row, "kind")?, row)))
    .collect()
}

fn build_plan(project: &Value, suite: &Value, installed: &[&Pack]) -> Result<Value, String> {
    validate_suite(suite)?;
    // Reuse the existing Study preflight for an exact assay, map and calibration binding.
    let checked = super::approval_preview_for(project, "h2o_g_per_100g_dry", 0.0, installed)?;
    let basis = field(&checked, "plan")?;
    let fixed = [
        "project_sha256",
        "pack_pins",
        "observed_input",
        "model_identity",
        "context",
    ]
    .into_iter()
    .map(|key| Ok((key, field(basis, key)?.clone())))
    .collect::<Result<Vec<_>, String>>()?;
    Ok(Value::object([
        ("format", PREVIEW.into()),
        ("suite", suite.clone()),
        ("suite_sha256", digest(suite).into()),
        (
            "reserved_validation_sha256",
            digest(field(suite, "validation")?).into(),
        ),
        ("shared_evidence", Value::object(fixed)),
        (
            "phase_detection_threshold_wt_percent",
            PHASE_THRESHOLD_WT_PERCENT.into(),
        ),
    ]))
}

pub(crate) fn preview_suite(
    project: &Value,
    suite: &Value,
    installed: &[&Pack],
) -> Result<Value, String> {
    let plan = build_plan(project, suite, installed)?;
    Ok(Value::object([
        ("plan_sha256", digest(&plan).into()),
        ("plan", plan),
    ]))
}

pub(crate) fn age_prediction(diffusion: &Value, frames: &[Value]) -> Result<(f64, Value), String> {
    let Value::Object(mut request) = diffusion.clone() else {
        return Err("Invalid diffusion setup.".into());
    };
    let mut history = frames
        .iter()
        .map(|frame| {
            Ok(Value::object([
                ("time_myr", field(frame, "elapsed_myr")?.clone()),
                ("temperature_c", field(frame, "temperature_c")?.clone()),
            ]))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let end = frames.last().ok_or("The coupled run produced no frames.")?;
    let mut end_age = number(end, "age_ma")?;
    let last_elapsed = number(end, "elapsed_myr")?;
    let start_age = end_age + last_elapsed;
    let extension = request.remove("cooling_extension");
    if let Some(extra) = &extension {
        fields(
            extra,
            "post-transect cooling extension",
            &["source", "knots"],
        )?;
        label(extra, "source")?;
        let mut last = last_elapsed;
        for knot in list(field(extra, "knots")?, "imposed cooling knots", 1, 64)? {
            fields(
                knot,
                "post-transect temperature knot",
                &["time_myr", "temperature_c"],
            )?;
            let elapsed = bounded(knot, "time_myr", last, start_age)?;
            if elapsed <= last {
                return Err(
                    "Cooling extension knots must follow the last coupled state in time.".into(),
                );
            }
            history.push(knot.clone());
            last = elapsed;
        }
        end_age = start_age - last;
    }
    request.insert("history".into(), Value::Array(history));
    let receipt = crate::diffusion::trajectory(&Value::Object(request))?;
    let age = end_age + number(field(&receipt, "result")?, "equivalent_growth_age_ma")?;
    let evidence = match extension {
        Some(extension) => Value::object([
            ("cooling_extension", extension),
            ("diffusion_receipt", receipt),
        ]),
        None => receipt,
    };
    Ok((age, evidence))
}

pub(super) fn score(project: &Value, suite: &Value) -> Result<Value, String> {
    let marker = peak(project)?;
    let frames = rows(field(project, "simulation")?, "frames");
    let selected = frames
        .get(number(&marker, "frame_index")? as usize)
        .ok_or("Missing peak frame.")?;
    let phases = rows(selected, "phases");
    let (mut tp, mut fp, mut fn_) = (0.0, 0.0, 0.0);
    let mut modal = [0.0_f64; 2];
    let mut modal_count = [0; 2];
    let mut epma = 0.0_f64;
    let mut epma_count = 0;
    let (mut ages, mut age_count) = (0.0_f64, 0);
    let mut predictions = Vec::new();
    for (id, kind, row) in validation_rows(suite)? {
        let code = text(row, "phase");
        let phase = code.and_then(|code| {
            phases
                .iter()
                .find(|phase| text(phase, "code") == Some(code))
        });
        let response = |observed: Value, modeled: Value, residual: Value, evidence: Value| {
            Value::object([
                ("validation_id", id.into()),
                ("kind", kind.into()),
                ("observed", observed),
                ("predicted", modeled),
                ("residual", residual),
                ("prediction_evidence", evidence),
            ])
        };
        if kind == "presence" {
            let present = matches!(row.get("present"), Some(Value::Bool(true)));
            let predicted = phase
                .and_then(|p| p.get("wt_percent"))
                .and_then(Value::number)
                .unwrap_or(0.0)
                >= PHASE_THRESHOLD_WT_PERCENT;
            tp += f64::from(present && predicted);
            fp += f64::from(!present && predicted);
            fn_ += f64::from(present && !predicted);
            predictions.push(response(
                Value::Bool(present),
                Value::Bool(predicted),
                Value::Null,
                Value::Null,
            ));
            continue;
        }
        let observed = number(row, "observed")?;
        let sigma = number(row, "sigma")?;
        let (prediction, evidence) = match kind {
            "mode-wt-percent" => (
                Some(
                    phase
                        .and_then(|p| p.get("wt_percent"))
                        .and_then(Value::number)
                        .unwrap_or(0.0),
                ),
                Value::Null,
            ),
            "mode-solid-vol-percent" => (
                if let Some(p) = phase {
                    p.get("solid_vol_percent").and_then(Value::number)
                } else {
                    Some(0.0)
                },
                Value::Null,
            ),
            "oxide-wt-percent" => {
                let oxide = label(row, "oxide")?;
                let modeled = phase
                    .and_then(|p| {
                        Some(
                            100.0
                                * p.get("component_mass_g_per_100g_bulk")?
                                    .get(oxide)?
                                    .number()?
                                / p.get("wt_percent")?.number()?,
                        )
                    })
                    .filter(|x| x.is_finite());
                (modeled, Value::Null)
            }
            "cooling-age-ma" => {
                let (t, report) = age_prediction(field(row, "diffusion")?, frames)?;
                (Some(t), report)
            }
            _ => return Err("Unknown validation observation.".into()),
        };
        if let Some(prediction) = prediction {
            let residual = prediction - observed;
            match kind {
                "mode-wt-percent" => {
                    modal[0] += residual * residual;
                    modal_count[0] += 1;
                }
                "mode-solid-vol-percent" => {
                    modal[1] += residual * residual;
                    modal_count[1] += 1;
                }
                "oxide-wt-percent" => {
                    epma += (residual / sigma).powi(2);
                    epma_count += 1;
                }
                "cooling-age-ma" => {
                    ages += (residual / sigma).powi(2);
                    age_count += 1;
                }
                _ => {}
            }
        }
        predictions.push(response(
            observed.into(),
            prediction.map_or(Value::Null, Value::from),
            prediction.map_or(Value::Null, |v| (v - observed).into()),
            evidence,
        ));
    }
    let ratio = |n: f64, d: f64| if d > 0.0 { (n / d).into() } else { Value::Null };
    let rmse = |sum: f64, n| {
        if n > 0 {
            (sum / f64::from(n)).sqrt().into()
        } else {
            Value::Null
        }
    };
    let score = |value: f64, n| if n > 0 { value.into() } else { Value::Null };
    Ok(Value::object([
        ("phase_presence_precision", ratio(tp, tp + fp)),
        ("phase_presence_recall", ratio(tp, tp + fn_)),
        ("phase_presence_f1", ratio(2.0 * tp, 2.0 * tp + fp + fn_)),
        ("phase_mode_rmse_wt_percent", rmse(modal[0], modal_count[0])),
        (
            "phase_mode_rmse_solid_vol_percent",
            rmse(modal[1], modal_count[1]),
        ),
        ("epma_chi_square", score(epma, epma_count)),
        ("epma_scored_count", f64::from(epma_count).into()),
        ("cooling_age_chi_square", score(ages, age_count)),
        ("cooling_age_scored_count", f64::from(age_count).into()),
        ("residuals", Value::Array(predictions)),
    ]))
}

pub(crate) fn orogenic(
    project: &Value,
    observation_request: &Value,
    installed: &[&Pack],
) -> Result<Value, String> {
    fields(
        observation_request,
        "coupled cooling-age observations",
        &["source", "validation", "validation_sha256", "plate_context"],
    )?;
    label(observation_request, "source")?;
    validate_observations(observation_request)?;
    if !validation_rows(observation_request)?
        .iter()
        .any(|&(_, kind, _)| kind == "cooling-age-ma")
    {
        return Err("Supply at least one cooling-age observation and its diffusion model.".into());
    }
    super::approval_preview_for(project, "h2o_g_per_100g_dry", 0.0, installed)?;
    let verified = reopen(project, installed)?;
    let mut receipt = vec![
        ("format", OROGENIC.into()),
        ("project_sha256", digest(project).into()),
        ("project", project.clone()),
        ("observation_request", observation_request.clone()),
        (
            "validation_sha256",
            digest(field(observation_request, "validation")?).into(),
        ),
        ("metrics", score(&verified, observation_request)?),
    ];
    if let Some(context) = observation_request.get("plate_context") {
        receipt.push((
            "plate_context",
            orogenic_plate_context(&verified, context, installed)?,
        ));
    }
    Ok(Value::object(receipt))
}

fn orogenic_plate_context(
    project: &Value,
    context: &Value,
    installed: &[&Pack],
) -> Result<Value, String> {
    fields(
        context,
        "orogenic plate context",
        &[
            "pack_id",
            "version",
            "manifest_sha256",
            "plate_id",
            "plate_assignment_source",
            "intervals",
        ],
    )?;
    let id = label(context, "pack_id")?;
    let version = label(context, "version")?;
    let digest = label(context, "manifest_sha256")?;
    let assignment = label(context, "plate_assignment_source")?;
    let plate = count(context, "plate_id", 0, u32::MAX as usize)?;
    let mut matches = installed.iter().copied().filter(|pack| {
        pack.id == id && pack.version == version && pack.manifest_sha256() == digest
    });
    let pack = matches
        .next()
        .filter(|_| matches.next().is_none())
        .ok_or("Install the uniquely pinned orogenic plate reconstruction.")?;
    let model = pack
        .plate_model
        .as_ref()
        .ok_or("The pinned pack has no plate reconstruction.")?;
    let frames = rows(field(project, "simulation")?, "frames");
    let site = field(field(project, "assay")?, "location")?;
    let points = list(
        field(context, "intervals")?,
        "coupled plate intervals",
        1,
        64,
    )?
    .iter()
    .map(|interval| {
        fields(
            interval,
            "coupled plate interval",
            &["older_frame", "younger_frame", "topology_age_ma"],
        )?;
        let epoch = |key| {
            let i = count(interval, key, 0, frames.len().saturating_sub(1))?;
            number(
                frames.get(i).ok_or("Missing orogenic simulation frames.")?,
                "age_ma",
            )
        };
        let older = epoch("older_frame")?;
        let younger = epoch("younger_frame")?;
        let topology = count(interval, "topology_age_ma", 0, 4600)? as f64;
        if !(younger..=older).contains(&topology) {
            return Err(
                "Select a whole-Ma topology frame within the requested coupled age interval."
                    .into(),
            );
        }
        Ok(Value::object([
            ("latitude", field(site, "latitude")?.clone()),
            ("longitude", field(site, "longitude")?.clone()),
            ("plate_id", (plate as f64).into()),
            ("older_ma", older.into()),
            ("younger_ma", younger.into()),
            ("topology_age_ma", topology.into()),
        ]))
    })
    .collect::<Result<_, String>>()?;
    let kinematics = model.kinematics(
        &Value::object([("points", Value::Array(points))]),
        pack.content_pin()?,
    )?;
    Ok(Value::object([
        ("plate_assignment_source", assignment.into()),
        ("kinematics", kinematics),
    ]))
}

pub(super) fn replay_orogenic(saved: &Value, installed: &[&Pack]) -> Result<Value, String> {
    let result = orogenic(
        field(saved, "project")?,
        field(saved, "observation_request")?,
        installed,
    )?;
    if let Some(path) = difference(Some(saved), Some(&result), 0.0) {
        return Err(format!(
            "The coupled cooling-age comparison differs at {path}."
        ));
    }
    Ok(result)
}

pub(super) fn execute(
    project: &Value,
    plan: &Value,
    approval: &str,
    installed: &[&Pack],
) -> Result<Value, String> {
    if digest(plan) != approval {
        return Err("Approve the digest of the exact hypothesis preview.".into());
    }
    let suite = field(plan, "suite")?;
    if build_plan(project, suite, installed)? != *plan {
        return Err("The approved evidence or hypothesis preview changed.".into());
    }
    let baseline = reopen(project, installed)?;
    let mut results = Vec::new();
    for row in rows(suite, "hypotheses") {
        let Value::Object(mut setup) = field(&baseline, "setup")?.clone() else {
            return Err("Missing coupled project setup.".into());
        };
        let Some(Value::Object(experiment)) = setup.get_mut("experiment") else {
            return Err("Missing coupled project experiment.".into());
        };
        let method = crate::metapelite::METHOD_FIELD;
        experiment.insert(
            method.into(),
            field(field(&baseline, "simulation")?, method)?.clone(),
        );
        let Value::Object(changes) = field(row, "changes")? else {
            return Err("Missing changes.".into());
        };
        for (name, value) in changes {
            let parameter = sensitivity(name)?;
            let Some(Value::Object(section)) = experiment.get_mut(parameter.section) else {
                return Err(format!("Missing {} inputs.", parameter.section));
            };
            section.insert(name.clone(), value.clone());
        }
        let revised = create(&Value::Object(setup), installed)?;
        let metrics = score(&revised, suite)?;
        let mut result = vec![
            ("id", field(row, "id")?.clone()),
            ("statement", field(row, "statement")?.clone()),
            ("project_sha256", digest(&revised).into()),
            ("project", revised),
            ("metrics", metrics),
        ];
        if let Some(Value::Object(settings)) = suite.get("bayesian") {
            let mut inversion = settings.clone();
            let samples = inversion
                .remove("samples")
                .ok_or("Missing Bayesian samples.")?;
            inversion.insert(
                "model".into(),
                Value::object([
                    ("kind", "coupled-transect".into()),
                    ("project", project.clone()),
                    ("fixed_changes", field(row, "changes")?.clone()),
                    ("samples", samples),
                ]),
            );
            let run = crate::uq::invert(&Value::Object(inversion), installed)?;
            result.push((
                "bayesian",
                Value::object([
                    (
                        "inversion_request_sha256",
                        field(&run, "request_sha256")?.clone(),
                    ),
                    ("inference", field(&run, "result")?.clone()),
                ]),
            ));
        }
        results.push(Value::object(result));
    }
    Ok(Value::object([
        ("format",COMPARISON.into()),("approved_plan_sha256",approval.into()),
        ("plan",plan.clone()),("original_project",project.clone()),("hypotheses",Value::Array(results)),
        ("scope","All scores use the same reserved observations. Missing predictions stay unscored, and quantitative residuals retain the validation record ID. Lower residuals support comparison within the specified model scope.".into()),
    ]))
}

pub(super) fn replay(saved: &Value, installed: &[&Pack]) -> Result<Value, String> {
    let rebuilt = execute(
        field(saved, "original_project")?,
        field(saved, "plan")?,
        label(saved, "approved_plan_sha256")?,
        installed,
    )?;
    if let Some(path) = difference(Some(saved), Some(&rebuilt), 0.0) {
        return Err(format!("Hypothesis comparison differs at {path}."));
    }
    Ok(rebuilt)
}

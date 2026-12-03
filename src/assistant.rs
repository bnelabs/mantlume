//! Approve and run local actions using user-selected inputs and deterministic adapters.

use crate::experiment::{self, field, fields, label};
use crate::json::Value;
use crate::packs::{Pack, read_at_most, sha256_hex};
use crate::project::{
    self,
    study::{self, digest},
};
use crate::{ingest, metapelite, qa, uq};
use std::path::{Path, PathBuf};

const FORMAT: &str = "palikoi-assistant-action-preview/1";
const LIMIT: u64 = 16 * 1024 * 1024;

pub(crate) fn kind(action: &Value) -> Result<&str, String> {
    match action.get("kind") {
        Some(_) => label(action, "kind"),
        None if action.get("parameter").is_some() => Ok("sensitivity"),
        None => Err("Select a supported research action.".into()),
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn target_context(path: &Path) -> Result<Value, String> {
    if path.extension().and_then(|ext| ext.to_str()) == Some("json") {
        let (target, pin) = read_target(path)?;
        let kind = analysis_kind(&target)?;
        let mut summary = vec![("kind", kind.into()), ("target_sha256", pin.into())];
        for key in [
            "parameters",
            "seed",
            "base_samples",
            "bootstrap_replicates",
            "walkers",
            "steps",
            "burn_in",
            "hypotheses",
        ] {
            if let Some(value) = target.get(key) {
                summary.push((key, value.clone()));
            }
        }
        return Ok(Value::object(summary));
    }
    let sniff = ingest::sniff(path)?;
    Ok(Value::object([
        ("kind", "ingest".into()),
        ("target_sha256", field(&sniff, "source_sha256")?.clone()),
        ("suggested_mapping", field(&sniff, "recipe")?.clone()),
        ("sample_rows", field(&sniff, "sample_rows")?.clone()),
    ]))
}

fn read_target(path: &Path) -> Result<(Value, String), String> {
    let bytes = read_at_most(path, LIMIT)?;
    let text = std::str::from_utf8(&bytes).map_err(|_| "Use a UTF-8 research request.")?;
    Ok((crate::json::parse(text)?, sha256_hex(&bytes)))
}

fn analysis_kind(target: &Value) -> Result<&'static str, String> {
    if study::text(target, "format") == Some("palikoi-hypothesis-suite/1") {
        return Ok("hypotheses");
    }
    if target.get("model").is_some() && target.get("parameters").is_some() {
        if target.get("base_samples").is_some() {
            return Ok("sobol");
        }
        if target.get("walkers").is_some() && target.get("observations").is_some() {
            return Ok("inversion");
        }
    }
    Err("Choose an existing hypothesis suite, Sobol request or inversion request.".into())
}

fn required_target(path: Option<&Path>) -> Result<&Path, String> {
    path.ok_or_else(|| "Choose the local input before preparing this action.".into())
}

fn analysis_request(action: &Value, path: &Path, kind: &str) -> Result<(Value, String), String> {
    fields(action, "research action", &["kind", "settings"])?;
    let (target, pin) = read_target(path)?;
    if analysis_kind(&target)? != kind {
        return Err("This action does not match the selected research request.".into());
    }
    let Value::Object(mut target) = target else {
        return Err("Expected a research request object.".into());
    };
    let allowed: &[&str] = match kind {
        "hypotheses" => &["hypotheses"],
        "sobol" => &["parameters", "seed", "base_samples", "bootstrap_replicates"],
        "inversion" => &[
            "parameters",
            "seed",
            "walkers",
            "steps",
            "burn_in",
            "posterior_draw_limit",
        ],
        _ => return Err("Unsupported research setup.".into()),
    };
    let settings = field(action, "settings")?;
    fields(settings, "proposed setup", allowed)?;
    let Value::Object(settings) = settings else {
        return Err("Expected a proposed setup object.".into());
    };
    target.extend(settings.clone());
    Ok((Value::Object(target), pin))
}

fn changes(action: &Value) -> Result<Value, String> {
    if action.get("kind").is_some() {
        fields(action, "sensitivity action", &["kind", "changes"])?;
        return Ok(field(action, "changes")?.clone());
    }
    fields(action, "sensitivity action", &["parameter", "value"])?;
    Ok(Value::object([(
        label(action, "parameter")?,
        field(action, "value")?.clone(),
    )]))
}

fn sensitivity(project: &Value, action: &Value) -> Result<Value, String> {
    let simulation = field(project, "simulation")?;
    let mut request = field(simulation, "request")?.clone();
    if label(&request, "format")? != metapelite::coupled::FORMAT {
        return Err("Select a verified coupled project for this sensitivity.".into());
    }
    let Value::Object(changes) = changes(action)? else {
        return Err("Provide an object of proposed sensitivity inputs.".into());
    };
    if changes.is_empty() || changes.len() > 16 {
        return Err("Choose one to sixteen sensitivity values.".into());
    }
    let Value::Object(sections) = &mut request else {
        return Err("Expected a coupled model request.".into());
    };
    sections.insert(
        metapelite::METHOD_FIELD.into(),
        field(simulation, metapelite::METHOD_FIELD)?.clone(),
    );
    for (key, value) in changes {
        if let Some(oxide) = key.strip_prefix("oxide.") {
            let Some(Value::Object(bulk)) = sections.get_mut("bulk") else {
                return Err("The project needs a measured composition to compare against.".into());
            };
            let Some(Value::Object(oxides)) = bulk.get_mut("oxides_wt_percent") else {
                return Err("The project needs a measured oxide composition.".into());
            };
            if !oxides.contains_key(oxide)
                || !value.number().is_some_and(|x| (0.0..=100.0).contains(&x))
            {
                return Err(format!(
                    "Choose an existing measured oxide and a modeled value in wt% for {key}."
                ));
            }
            oxides.insert(oxide.into(), value);
            bulk.insert("source".into(), "Modeled perturbation of the pinned project assay. See the separate original project.".into());
            continue;
        }
        let input = study::sensitivity(&key)?;
        if !value
            .number()
            .is_some_and(|v| (input.min..=input.max).contains(&v))
        {
            return Err(format!("{key} is outside the Study sensitivity domain."));
        }
        let Some(Value::Object(section)) = sections.get_mut(input.section) else {
            return Err(format!(
                "The project has no {} input section.",
                input.section
            ));
        };
        section.insert(input.key.into(), value);
        section.insert(
            "source".into(),
            "Approved scenario inputs. Original values and sources are in the pinned baseline project.".into(),
        );
    }
    Ok(request)
}

pub(crate) fn output_path(path: &Path) -> Result<PathBuf, String> {
    let name = path.file_name().ok_or("Choose a new output name.")?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let path = parent
        .canonicalize()
        .map_err(|error| error.to_string())?
        .join(name);
    if path.symlink_metadata().is_ok() {
        return Err("Choose a new output path. The original files are kept for replay.".into());
    }
    Ok(path)
}

pub(crate) fn preview(
    action: &Value,
    project: Option<&Value>,
    target: Option<&Path>,
    destination: Option<&Path>,
    packs: &[&Pack],
) -> Result<Value, String> {
    let kind = kind(action)?;
    let required_project = || project.ok_or("Select the verified baseline project.");
    let mut fields_out = vec![
        ("format", FORMAT.into()),
        ("kind", kind.into()),
        ("action", action.clone()),
    ];
    let request = match kind {
        "sensitivity" => {
            let project = required_project()?;
            fields_out.push(("project_sha256", digest(project).into()));
            sensitivity(project, action)?
        }
        "hypotheses" | "sobol" | "inversion" => {
            let (request, pin) = analysis_request(action, required_target(target)?, kind)?;
            fields_out.push(("target_sha256", pin.into()));
            match kind {
                "hypotheses" => study::preview_suite(required_project()?, &request, packs)?,
                "sobol" => {
                    uq::check_sensitivity(&request, packs)?;
                    request
                }
                _ => {
                    uq::check_inversion(&request, packs)?;
                    request
                }
            }
        }
        "ingest" => {
            fields(action, "mapping action", &["kind", "mapping"])?;
            let mapping = field(action, "mapping")?;
            let source = required_target(target)?;
            let review = ingest::preview(source, mapping, 20)?;
            let path = output_path(
                destination.ok_or("Choose the destination for the verified offline pack.")?,
            )?;
            let name = path.to_str().ok_or("Use a UTF-8 destination path.")?;
            fields_out.push(("destination", name.into()));
            fields_out.push(("target_sha256", field(&review, "source_sha256")?.clone()));
            review
        }
        _ => return Err(format!("Unsupported research action {kind}.")),
    };
    fields_out.push(("request", request));
    Ok(Value::object(fields_out))
}

pub(crate) fn execute(
    review: &Value,
    approval: &str,
    project: Option<&Value>,
    target: Option<&Path>,
    packs: &[&Pack],
) -> Result<Value, String> {
    if study::text(review, "format") != Some(FORMAT) || digest(review) != approval {
        return Err("Approve the exact local action preview before executing it.".into());
    }
    let action = field(review, "action")?;
    let destination = study::text(review, "destination").map(Path::new);
    if preview(action, project, target, destination, packs)? != *review {
        return Err("The inputs changed after preview. Review a new action.".into());
    }
    let request = field(review, "request")?;
    let output = match kind(action)? {
        "sensitivity" => {
            let project = project.ok_or("Select the verified baseline project.")?;
            let baseline = project::reopen(project, packs)?;
            let measured = study::peak(&baseline)?;
            let modeled = experiment::run(request, packs.iter().copied())?;
            let peak = study::peak(&Value::object([
                ("simulation", modeled.clone()),
                ("assay", field(&baseline, "assay")?.clone()),
            ]))?;
            Value::object([
                ("baseline_peak", measured),
                ("modeled_peak", peak),
                ("modeled_experiment", modeled),
            ])
        }
        "hypotheses" => study::execute(
            project.ok_or("Select the verified baseline project.")?,
            field(request, "plan")?,
            label(request, "plan_sha256")?,
            packs,
        )?,
        "sobol" => uq::sensitivity(request, packs)?,
        "inversion" => uq::invert(request, packs)?,
        "ingest" => {
            let path = destination.ok_or("Missing destination.")?;
            ingest::create_checked(
                required_target(target)?,
                field(action, "mapping")?,
                path,
                Some(label(review, "target_sha256")?),
                |manifest| {
                    let report = qa::audit(path, packs)?;
                    Ok(Value::object([("pack", manifest), ("quality", report)]))
                },
            )?
        }
        _ => return Err("Unsupported research action.".into()),
    };
    Ok(Value::object([
        ("format", "palikoi-assistant-action-result/1".into()),
        ("approved_preview_sha256", approval.into()),
        ("preview", review.clone()),
        ("result_sha256", digest(&output).into()),
        ("result", output),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            loop {
                let path = std::env::temp_dir().join(format!(
                    "palikoi-assistant-test-{}-{}",
                    std::process::id(),
                    NEXT.fetch_add(1, Ordering::Relaxed)
                ));
                match fs::create_dir(&path) {
                    Ok(()) => return Self(path),
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(error) => panic!("create scratch dir: {error}"),
                }
            }
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write_sobol_request(path: &Path, seed: u64) {
        let request = Value::object([
            ("source", "Unit test Ishigami control".into()),
            ("seed", (seed as f64).into()),
            ("base_samples", 32.0.into()),
            ("bootstrap_replicates", 16.0.into()),
            (
                "model",
                Value::object([("kind", "ishigami".into()), ("coefficients", Value::Null)]),
            ),
            (
                "parameters",
                Value::Array(
                    ["x1", "x2", "x3"]
                        .into_iter()
                        .map(|name| {
                            Value::object([
                                ("name", name.into()),
                                ("minimum", (-std::f64::consts::PI).into()),
                                ("maximum", std::f64::consts::PI.into()),
                            ])
                        })
                        .collect(),
                ),
            ),
        ]);
        fs::write(path, request.encode()).unwrap();
    }

    #[test]
    fn sobol_action_preview_requires_exact_digest_and_unchanged_target() {
        let scratch = Scratch::new();
        let target = scratch.0.join("sobol.json");
        write_sobol_request(&target, 1);

        let action = crate::json::parse(
            r#"{"kind":"sobol","settings":{"seed":42,"base_samples":32,"bootstrap_replicates":16}}"#,
        )
        .unwrap();
        let review = preview(&action, None, Some(&target), None, &[]).unwrap();
        assert_eq!(label(&review, "format"), Ok(FORMAT));
        assert_eq!(label(&review, "kind"), Ok("sobol"));
        let approval = digest(&review);

        let wrong_digest = execute(&review, &"0".repeat(64), None, Some(&target), &[]).unwrap_err();
        assert!(wrong_digest.contains("Approve the exact"));

        write_sobol_request(&target, 2);
        let modified = execute(&review, &approval, None, Some(&target), &[]).unwrap_err();
        assert!(modified.contains("changed after preview"));

        write_sobol_request(&target, 1);
        let receipt = execute(&review, &approval, None, Some(&target), &[]).unwrap();
        assert_eq!(
            label(&receipt, "format"),
            Ok("palikoi-assistant-action-result/1")
        );
        assert_eq!(
            label(&receipt, "approved_preview_sha256"),
            Ok(approval.as_str())
        );
        let output = field(&receipt, "result").unwrap();
        assert_eq!(
            label(&receipt, "result_sha256"),
            Ok(digest(output).as_str())
        );
        assert_eq!(
            label(output, "format"),
            Ok("palikoi-study-sensitivity-suite/1")
        );
    }

    #[test]
    fn inversion_and_sensitivity_actions_reject_invalid_fields_and_bounds() {
        let scratch = Scratch::new();
        let sobol_target = scratch.0.join("sobol.json");
        write_sobol_request(&sobol_target, 7);

        let mismatch =
            crate::json::parse(r#"{"kind":"inversion","settings":{"steps":60}}"#).unwrap();
        let error = preview(&mismatch, None, Some(&sobol_target), None, &[]).unwrap_err();
        assert!(error.contains("does not match"));

        let inv_target = scratch.0.join("inversion.json");
        let inv_request = Value::object([
            ("source", "Unit test inversion".into()),
            ("model", Value::object([("kind", "calcite".into())])),
            ("parameters", Value::Array(Vec::new())),
            ("observations", Value::Array(Vec::new())),
            ("seed", 1.0.into()),
            ("walkers", 8.0.into()),
            ("steps", 40.0.into()),
            ("burn_in", 10.0.into()),
        ]);
        fs::write(&inv_target, inv_request.encode()).unwrap();
        let disallowed =
            crate::json::parse(r#"{"kind":"inversion","settings":{"observations":[]}}"#).unwrap();
        assert!(preview(&disallowed, None, Some(&inv_target), None, &[]).is_err());

        let coupled_project = crate::json::parse(
            r#"{
                "simulation":{
                    "equilibrium_model":"metapelite-gibbs-minimization/v2",
                    "request":{
                        "format":"mantlume-coupled-transect/1",
                        "bulk":{"oxides_wt_percent":{"SiO2":60.0}},
                        "conditions":{"h2o_g_per_100g_dry":2.0}
                    }
                }
            }"#,
        )
        .unwrap();
        let legacy_sensitivity =
            crate::json::parse(r#"{"parameter":"h2o_g_per_100g_dry","value":1.5}"#).unwrap();
        let prepared =
            preview(&legacy_sensitivity, Some(&coupled_project), None, None, &[]).unwrap();
        assert_eq!(label(&prepared, "kind"), Ok("sensitivity"));

        for bad in [
            r#"{"kind":"sensitivity","changes":{}}"#,
            r#"{"kind":"sensitivity","changes":{"fe3_fraction":1.5}}"#,
            r#"{"kind":"sensitivity","changes":{"oxide.Unobtainium":5.0}}"#,
        ] {
            let action = crate::json::parse(bad).unwrap();
            assert!(preview(&action, Some(&coupled_project), None, None, &[]).is_err());
        }
    }

    #[test]
    fn output_path_requires_a_new_file_in_an_existing_directory() {
        let scratch = Scratch::new();
        let existing = scratch.0.join("existing.json");
        fs::write(&existing, "{}").unwrap();
        assert!(output_path(&existing).is_err());
        assert!(output_path(&scratch.0).is_err());

        let fresh = scratch.0.join("fresh.json");
        assert_eq!(
            output_path(&fresh).unwrap(),
            scratch.0.canonicalize().unwrap().join("fresh.json")
        );
    }
}

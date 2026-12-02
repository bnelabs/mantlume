use super::{FILE_LIMIT, create_pinned, reopen, saved_math, with_method};
use crate::experiment::{self, field, label, number};
use crate::json::{self, Value};
use crate::packs::{Pack, sha256_hex};
use crate::scalar_math::ScalarMath;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

pub(crate) fn upgrade_model(
    source: &Path,
    destination: &Path,
    installed: &[&Pack],
) -> Result<Value, String> {
    if destination.symlink_metadata().is_ok() {
        return Err("Choose a new project output path.".into());
    }
    let content = experiment::read_json_text(source, FILE_LIMIT, "project")?;
    let saved = json::parse(content.trim_start_matches('\u{feff}'))?;
    let setup = field(&saved, "setup")?;
    let result = field(&saved, "simulation")?;
    if saved_math(field(setup, "experiment")?, result)? != Some(ScalarMath::Legacy) {
        return Err("Choose a saved project with metapelite equilibrium model v1.".into());
    }
    reopen(&saved, installed)?;
    let candidate = create_pinned(&with_method(setup, ScalarMath::Portable)?, installed)?;
    let upgraded = field(&candidate, "simulation")?;
    let changes = compare_calculations(result, upgraded)?;
    let document = format!("{}\n", candidate.encode());
    crate::export::atomic_create(destination, |file| file.write_all(document.as_bytes()))
        .map_err(|err| format!("Save new project {}: {err}", destination.display()))?;
    Ok(Value::object([
        ("format", "mantlume-project-model-upgrade/1".into()),
        ("source_sha256", sha256_hex(content.as_bytes()).into()),
        ("portable_sha256", sha256_hex(document.as_bytes()).into()),
        ("source_model", label(result, "model")?.into()),
        ("portable_model", label(upgraded, "model")?.into()),
        ("changes", changes),
    ]))
}

fn calculation_rows<'a>(result: &'a Value, key: &str) -> Result<&'a [Value], String> {
    match field(result, key)? {
        Value::Array(values) => Ok(values),
        _ => Err(format!("Expected simulation {key} records.")),
    }
}

fn compare_calculations(old: &Value, new: &Value) -> Result<Value, String> {
    let before = calculation_rows(old, "frames")?;
    let after = calculation_rows(new, "frames")?;
    if before.len() != after.len() {
        return Err("The new model did not produce the same time steps.".into());
    }
    let mut phase_change = 0.0_f64;
    let mut pressure_change = 0.0_f64;
    let mut temperature_change = 0.0_f64;
    let mut assemblage_changes = 0;
    for (a, b) in before.iter().zip(after) {
        if field(a, "elapsed_myr")? != field(b, "elapsed_myr")? {
            return Err("The new model did not produce the same time steps.".into());
        }
        assemblage_changes += usize::from(a.get("assemblage") != b.get("assemblage"));
        pressure_change =
            pressure_change.max((number(a, "pressure_gpa")? - number(b, "pressure_gpa")?).abs());
        temperature_change = temperature_change
            .max((number(a, "temperature_c")? - number(b, "temperature_c")?).abs());
        let mut phases = BTreeMap::new();
        for (frame, sign) in [(a, -1.0), (b, 1.0)] {
            for phase in calculation_rows(frame, "phases")? {
                *phases.entry(label(phase, "code")?).or_insert(0.0) +=
                    sign * number(phase, "wt_percent")?;
            }
        }
        phase_change = phases
            .into_values()
            .map(f64::abs)
            .fold(phase_change, f64::max);
    }
    let mut changes = BTreeMap::from([
        ("compared_steps".to_owned(), (before.len() as f64).into()),
        (
            "assemblage_changed_steps".to_owned(),
            (assemblage_changes as f64).into(),
        ),
        (
            "maximum_pressure_difference_gpa".to_owned(),
            pressure_change.into(),
        ),
        (
            "maximum_temperature_difference_c".to_owned(),
            temperature_change.into(),
        ),
        (
            "maximum_phase_difference_wt_percentage_points".to_owned(),
            phase_change.into(),
        ),
    ]);
    if let (Some(before), Some(after)) = (old.get("final_inventory"), new.get("final_inventory")) {
        for (key, name) in [
            (
                "total_extracted_fluid_kg",
                "final_fluid_difference_kg_per_initial_kg",
            ),
            (
                "total_extracted_melt_kg",
                "final_melt_difference_kg_per_initial_kg",
            ),
        ] {
            changes.insert(
                name.into(),
                (number(after, key)? - number(before, key)?).into(),
            );
        }
    }
    Ok(Value::Object(changes))
}

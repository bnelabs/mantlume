//! Closed-system metabasite equilibria and a held-out capsule comparison.

mod custom;

use crate::data::Body;
use crate::experiment::{field, fields, label, number, observations};
use crate::json::Value;
use crate::packs::Pack;
use crate::whole_rock::Grid;
use std::sync::OnceLock;

pub(crate) const FORMAT: &str = "mantlume-metabasite-path/1";
pub(crate) const RESULT_FORMAT: &str = "mantlume-metabasite-path-result/1";
use crate::reference_data::{ACEBUCHES_MANIFEST, ACEBUCHES_TABLE, CAPSULE_MANIFEST, CAPSULE_TABLE};

pub(crate) const EXAMPLE: &str = include_str!("../examples/acebuches-metabasite-path.json");
pub(crate) const HELD_OUT_EXAMPLE: &str = include_str!("../examples/16lzwx2-metabasite-path.json");
pub(crate) const CAPSULE_OBSERVATIONS: &str = include_str!("../tests/fixtures/16lzwx2-wang.json");
pub(crate) const HELD_OUT_ID: &str = "eastern-himalaya-16lzwx2";
const ACEBUCHES_ID: &str = "acebuches-amphibolite";

pub(crate) fn reference(bulk: Option<&str>) -> Result<&'static str, String> {
    match bulk.unwrap_or(ACEBUCHES_ID) {
        ACEBUCHES_ID => Ok(EXAMPLE),
        HELD_OUT_ID => Ok(HELD_OUT_EXAMPLE),
        _ => Err(format!("Choose {ACEBUCHES_ID} or {HELD_OUT_ID}.")),
    }
}

pub(crate) fn run(request: &Value, installed: &[&Pack]) -> Result<Value, String> {
    fields(
        request,
        "metabasite path",
        &[
            "format",
            "bulk_reference",
            "path",
            "steps_per_segment",
            "site",
            "evidence",
            "local_equilibrium_grid",
        ],
    )?;
    if label(request, "format")? != FORMAT {
        return Err(format!("Use experiment format {FORMAT}."));
    }
    static ACEBUCHES: OnceLock<Grid> = OnceLock::new();
    static HELD_OUT: OnceLock<Grid> = OnceLock::new();
    let bulk = label(request, "bulk_reference")?;
    let custom_grid = request
        .get("local_equilibrium_grid")
        .map(|input| custom::load(bulk, input))
        .transpose()?;
    if custom_grid.is_none() {
        reference(Some(bulk))?;
    }
    let held_out = custom_grid.is_none() && bulk == HELD_OUT_ID;
    let (grid, model) = if let Some(grid) = &custom_grid {
        (grid, "local-fixed-bulk-magemin-grid/v1")
    } else if held_out {
        (
            Grid::load_reference(&HELD_OUT, &CAPSULE_MANIFEST, &CAPSULE_TABLE)?,
            "16lzwx2-fixed-bulk-magemin-grid/v1",
        )
    } else {
        (
            Grid::load_reference(&ACEBUCHES, &ACEBUCHES_MANIFEST, &ACEBUCHES_TABLE)?,
            "acebuches-fixed-bulk-magemin-grid/v1",
        )
    };
    let benchmark = held_out
        .then(|| crate::json::parse(CAPSULE_OBSERVATIONS))
        .transpose()?;
    let (frames, boundary_frames) = path_frames(request, grid, benchmark.as_ref())?;
    let mut result = Value::object([
        ("format", RESULT_FORMAT.into()),
        ("app_version", env!("CARGO_PKG_VERSION").into()),
        ("model", model.into()),
        ("bulk", grid.manifest.clone()),
        ("request", request.clone()),
        (
            "observations",
            observations(request, installed, Body::Earth)?,
        ),
        ("phase_boundary_frames", f64::from(boundary_frames).into()),
        (
            "temperature_model",
            "prescribed pressure and temperature knots".into(),
        ),
        ("frames", Value::Array(frames)),
    ]);
    if let (Some(Value::Object(mut evidence)), Value::Object(fields)) = (benchmark, &mut result) {
        evidence.remove("runs");
        fields.insert("experimental_reference".into(), Value::Object(evidence));
    }
    Ok(result)
}

fn path_frames(
    request: &Value,
    grid: &Grid,
    benchmark: Option<&Value>,
) -> Result<(Vec<Value>, u32), String> {
    let capsules = match benchmark.and_then(|evidence| evidence.get("runs")) {
        Some(Value::Array(runs)) => runs.as_slice(),
        _ => &[],
    };
    let path = crate::metapelite::direct_path(request, field(request, "path")?)?;
    let mut boundary_frames = 0;
    let mut frames = Vec::with_capacity(path.len());
    for mut frame in path {
        let pressure = number(&frame, "pressure_gpa")?;
        let temperature = number(&frame, "temperature_c")?;
        let sampled = grid.sampled_fields(pressure, temperature)?;
        let Value::Object(output) = &mut frame else {
            unreachable!("path frame object");
        };
        output.extend(
            sampled
                .into_iter()
                .map(|(key, value)| (key.to_owned(), value)),
        );
        let melt_volume = match frame.get("phases") {
            Some(Value::Array(phases)) => phases
                .iter()
                .find(|phase| phase.get("code").and_then(Value::text) == Some("liq"))
                .and_then(|phase| phase.get("vol_percent"))
                .cloned()
                .unwrap_or_else(|| 0.0.into()),
            _ => {
                boundary_frames += 1;
                Value::Null
            }
        };
        let Value::Object(output) = &mut frame else {
            unreachable!("path frame object");
        };
        output.insert("melt_vol_percent".into(), melt_volume);
        if let Some(capsule) = capsules.iter().find(|capsule| {
            number(capsule, "pressure_gpa").is_ok_and(|value| (value - pressure).abs() < 1e-9)
                && number(capsule, "temperature_c")
                    .is_ok_and(|value| (value - temperature).abs() < 1e-8)
        }) {
            output.insert("experimental_capsule".into(), capsule.clone());
        }
        if benchmark.is_some() {
            let condensed_melt = match output.get("phases") {
                Some(Value::Array(phases)) => {
                    let mut condensed = 0.0;
                    let mut melt = 0.0;
                    for phase in phases {
                        let weight = number(phase, "wt_percent")?;
                        match phase.get("code").and_then(Value::text) {
                            Some("H2O") => continue,
                            Some("liq") => melt += weight,
                            _ => {}
                        }
                        condensed += weight;
                    }
                    if condensed > 0.0 {
                        (100.0 * melt / condensed).into()
                    } else {
                        Value::Null
                    }
                }
                _ => Value::Null,
            };
            output.insert("condensed_melt_wt_percent".into(), condensed_melt);
        }
        frames.push(frame);
    }
    Ok((frames, boundary_frames))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::whole_rock::fixtures::synthetic_grid;

    #[test]
    fn synthetic_capsule_path_reports_melt_volume_and_uses_exact_observation_conditions() {
        let request = crate::json::parse(
            r#"{
            "steps_per_segment": 4,
            "path": {"source":"analytical verification", "knots":[
                {"name":"first", "elapsed_myr":0, "pressure_gpa":0.65, "temperature_c":800},
                {"name":"last", "elapsed_myr":1, "pressure_gpa":0.65, "temperature_c":900}
            ]}
        }"#,
        )
        .unwrap();
        let evidence = crate::json::parse(
            r#"{
            "runs":[{"id":"synthetic-condition", "pressure_gpa":0.65, "temperature_c":825}]
        }"#,
        )
        .unwrap();
        let (frames, boundaries) =
            path_frames(&request, &synthetic_grid(true), Some(&evidence)).unwrap();
        assert_eq!(frames.len(), 5);
        assert_eq!(boundaries, 1);
        assert!(frames[0].get("experimental_capsule").is_none());
        assert_eq!(
            label(field(&frames[1], "experimental_capsule").unwrap(), "id"),
            Ok("synthetic-condition")
        );
        assert!((number(&frames[1], "melt_vol_percent").unwrap() - 45.0).abs() < 1e-10);
        assert!((number(&frames[1], "condensed_melt_wt_percent").unwrap() - 31.25).abs() < 1e-10);
        assert_eq!(frames[3].get("melt_vol_percent"), Some(&Value::Null));
        assert_eq!(
            frames[3].get("condensed_melt_wt_percent"),
            Some(&Value::Null)
        );
        assert_eq!(number(&frames[4], "melt_vol_percent"), Ok(0.0));
    }

    #[test]
    #[ignore = "requires local reference inputs"]
    fn acebuches_replays_near_solidus_compositions_and_melt() {
        let request = crate::json::parse(EXAMPLE).unwrap();
        let result = run(&request, &[]).unwrap();
        let frames =
            crate::experiment::list(field(&result, "frames").unwrap(), "frames", 4, 4).unwrap();
        assert_eq!(number(&frames[0], "melt_vol_percent").unwrap(), 0.0);
        for (frame, observed_melt) in frames[1..3].iter().zip([2.0, 4.0]) {
            assert!((number(frame, "melt_vol_percent").unwrap() - observed_melt).abs() < 2.0);
            assert!(number(frame, "max_bulk_balance_residual_wt_percent").unwrap() < 2e-4);
            let phases =
                crate::experiment::list(field(frame, "phases").unwrap(), "phases", 2, 20).unwrap();
            assert!(phases.iter().any(|phase| label(phase, "code") == Ok("amp")));
            let augite = phases
                .iter()
                .find(|phase| label(phase, "code") == Ok("aug"))
                .unwrap();
            let calcium = number(
                field(augite, "phase_composition_wt_percent").unwrap(),
                "CaO",
            )
            .unwrap();
            assert!((17.0..21.0).contains(&calcium));
        }
    }

    #[test]
    #[ignore = "requires local reference inputs"]
    fn held_out_capsules_match_observations_only_at_tested_conditions() {
        let mut request = crate::json::parse(HELD_OUT_EXAMPLE).unwrap();
        let result = run(&request, &[]).unwrap();
        let frames =
            crate::experiment::list(field(&result, "frames").unwrap(), "frames", 4, 4).unwrap();
        for (frame, (id, expected_melt)) in frames.iter().zip([
            ("R159", 7.9155),
            ("R161", 9.8079),
            ("R2054", 12.5016),
            ("R2055", 22.8790),
        ]) {
            assert_eq!(
                label(field(frame, "experimental_capsule").unwrap(), "id"),
                Ok(id)
            );
            assert_eq!(label(frame, "equilibrium"), Ok("reference-node"));
            assert!(number(frame, "max_bulk_balance_residual_wt_percent").unwrap() < 1e-6);
            let melt = number(frame, "condensed_melt_wt_percent").unwrap();
            assert!((melt - expected_melt).abs() < 0.0001);
        }
        let Value::Object(fields) = &mut request else {
            unreachable!();
        };
        fields.insert("steps_per_segment".into(), 2.0.into());
        let result = run(&request, &[]).unwrap();
        let frames =
            crate::experiment::list(field(&result, "frames").unwrap(), "frames", 7, 7).unwrap();
        assert!(frames[1].get("experimental_capsule").is_none());
        let wrong_pressure =
            HELD_OUT_EXAMPLE.replacen("\"pressure_gpa\": 1.5", "\"pressure_gpa\": 1.49", 1);
        assert!(
            run(&crate::json::parse(&wrong_pressure).unwrap(), &[])
                .unwrap_err()
                .contains("outside this bulk grid")
        );
    }
}

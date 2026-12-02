//! Closed-system metabasite equilibria for the calibrated Acebuches bulk.

use crate::data::Body;
use crate::experiment::{field, fields, label, number, observations};
use crate::json::Value;
use crate::packs::Pack;
use crate::whole_rock::Grid;
use std::sync::OnceLock;

pub(crate) const FORMAT: &str = "mantlume-metabasite-path/1";
pub(crate) const RESULT_FORMAT: &str = "mantlume-metabasite-path-result/1";
pub(crate) const EXAMPLE: &str = include_str!("../examples/acebuches-metabasite-path.json");
const MANIFEST: &str = include_str!("../assets/acebuches-metabasite.json");
const TABLE: &[u8] = include_bytes!("../assets/acebuches-metabasite.mtp");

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
        ],
    )?;
    if label(request, "format")? != FORMAT {
        return Err(format!("Use experiment format {FORMAT}."));
    }
    static GRID: OnceLock<Result<Grid, String>> = OnceLock::new();
    let grid = GRID
        .get_or_init(|| Grid::read(MANIFEST, TABLE))
        .as_ref()
        .map_err(Clone::clone)?;
    if label(request, "bulk_reference")? != label(&grid.manifest, "id")? {
        return Err("Choose the pinned Acebuches amphibolite reference bulk.".into());
    }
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
        frames.push(frame);
    }
    Ok(Value::object([
        ("format", RESULT_FORMAT.into()),
        ("app_version", env!("CARGO_PKG_VERSION").into()),
        ("model", "acebuches-fixed-bulk-magemin-grid/v1".into()),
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
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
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
}

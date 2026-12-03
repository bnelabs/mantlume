//! Shared phase calibration and equilibrium minimization.

pub(crate) mod solver;
pub(crate) mod thermo;

use crate::{
    experiment::{field, fields, label, list, number},
    json::Value,
    packs::sha256_hex,
    reference_data,
    research::{bounded, receipt},
    scalar_math::ScalarMath,
};
use std::borrow::Cow;

pub(crate) const MB: &str = "palikoi-metabasite-gibbs/1";
pub(crate) const IG: &str = "palikoi-igneous-gibbs/1";
pub(crate) const MB_OXIDES: [&str; 10] = [
    "SiO2", "Al2O3", "CaO", "MgO", "FeO", "K2O", "Na2O", "TiO2", "O", "H2O",
];
const MB_MASS: [f64; 10] = [
    60.0843, 101.9613, 56.0774, 40.3044, 71.844, 94.1960, 61.9789, 79.8658, 15.999, 18.01528,
];
pub(crate) const IG_OXIDES: [&str; 11] = [
    "SiO2", "Al2O3", "CaO", "MgO", "FeO", "K2O", "Na2O", "TiO2", "O", "Cr2O3", "H2O",
];
const IG_MASS: [f64; 11] = [
    60.0843, 101.9613, 56.0774, 40.3044, 71.844, 94.1960, 61.9789, 79.8658, 15.999, 151.9904,
    18.01528,
];

pub(crate) fn checked_definition<'a>(
    request: &'a Value,
    system: &str,
) -> Result<Cow<'a, Value>, String> {
    let selected = field(request, "calibration")?;
    let pin = label(request, "calibration_sha256")?;
    let definition = if let Some(name) = selected.text() {
        let asset = match (system, name) {
            ("mb", "green-2016-ds62") => reference_data::LIVE_METABASITE,
            ("ig", "holland-2018-ds634") => reference_data::LIVE_IGNEOUS,
            ("ig", "holland-2018-ds634-hb-corrected") => reference_data::LIVE_IGNEOUS_HB_CORRECTED,
            _ => return Err("Choose a known local calibration for this chemical system.".into()),
        };
        if pin != asset.sha256() {
            return Err("The calibration pin differs from the selected local edition.".into());
        }
        Cow::Owned(crate::json::parse(&asset.text()?)?)
    } else {
        if pin != sha256_hex(selected.encode().as_bytes()) {
            return Err("The calibration differs from its canonical JSON SHA-256 pin.".into());
        }
        Cow::Borrowed(selected)
    };
    if label(&definition, "format")? != "palikoi-gibbs-calibration/1"
        || label(&definition, "system")? != system
    {
        return Err("Select a shared Gibbs calibration for the modeled chemical system.".into());
    }
    Ok(definition)
}

pub(crate) fn run(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "live Gibbs experiment",
        &[
            "format",
            "source",
            "calibration_sha256",
            "calibration",
            "bulk_wt_percent",
            "waypoints",
            "retained_phases",
        ],
    )?;
    label(request, "source")?;
    match label(request, "format")? {
        MB => evaluate(request, MB, "mb", MB_OXIDES, &MB_MASS),
        IG => evaluate(request, IG, "ig", IG_OXIDES, &IG_MASS),
        _ => Err("Choose a metabasite or igneous Gibbs experiment format.".into()),
    }
}

fn evaluate<const M: usize>(
    request: &Value,
    format: &str,
    system: &str,
    oxides: [&'static str; M],
    masses: &[f64; M],
) -> Result<Value, String> {
    let definition = checked_definition(request, system)?;
    if list(
        field(&definition, "oxide_order")?,
        "calibration oxide order",
        M,
        M,
    )?
    .iter()
    .zip(oxides)
    .any(|(name, oxide)| name.text() != Some(oxide))
    {
        return Err("The calibration oxide order differs from the model's chemical basis.".into());
    }
    let digest = label(request, "calibration_sha256")?.to_owned();
    let calibration = thermo::Calibration::parse_basis(&definition, digest, oxides, masses, false)?;
    let oxide_values = field(request, "bulk_wt_percent")?;
    fields(oxide_values, "bulk oxide", &oxides)?;
    let mut original = [0.0; M];
    for (i, key) in oxides.into_iter().enumerate() {
        if oxide_values.get(key).is_some() {
            original[i] = bounded(oxide_values, key, 0.0, 100.0)?;
        }
    }
    let total = original.iter().sum::<f64>();
    if !(1.0..=110.0).contains(&total) {
        return Err(
            "Provide a bulk total between 1 and 110 wt% on the declared oxide basis.".into(),
        );
    }
    original.iter_mut().for_each(|x| *x /= total);
    let retain = request
        .get("retained_phases")
        .map(|value| {
            list(value, "retained phase codes", 1, 32)?
                .iter()
                .map(|v| {
                    v.text()
                        .filter(|code| calibration.phases.iter().any(|phase| phase.code == *code))
                        .ok_or_else(|| {
                            "Use a retained phase code in the selected calibration.".to_string()
                        })
                })
                .collect::<Result<Vec<_>, _>>()
        })
        .transpose()?;
    let oxy =
        |x: &[f64; M]| Value::object(oxides.into_iter().zip(x.iter().copied().map(Value::from)));
    let mut bulk = original;
    let mut removed = [0.0; M];
    let mut frames = Vec::new();
    for step in list(field(request, "waypoints")?, "Gibbs waypoints", 1, 64)? {
        fields(
            step,
            "Gibbs waypoint",
            &[
                "pressure_gpa",
                "temperature_c",
                "remove_fraction_of_each_solid",
            ],
        )?;
        let pressure = number(step, "pressure_gpa")?;
        let temperature = number(step, "temperature_c")?;
        let extraction = step
            .get("remove_fraction_of_each_solid")
            .map(|_| bounded(step, "remove_fraction_of_each_solid", 0.0, 1.0))
            .transpose()?
            .unwrap_or(0.0);
        if extraction > 0.0 && retain.is_none() {
            return Err(
                "Identify the retained melt and fluid phases for a fractional path.".into(),
            );
        }
        let mass = bulk.iter().sum::<f64>();
        if mass <= 1e-12 {
            return Err("The modeled reservoir is exhausted before the final waypoint.".into());
        }
        let solution = solver::solve(
            &calibration,
            pressure,
            temperature,
            &bulk.map(|x| x / mass),
            ScalarMath::Portable,
        )?;
        let phases = solution
            .phases
            .iter()
            .map(|phase| {
                let component = phase.component_mass.map(|x| x * mass);
                if extraction > 0.0
                    && retain
                        .as_ref()
                        .is_some_and(|codes| !codes.contains(&phase.code.as_str()))
                {
                    for ((available, lost), component) in
                        bulk.iter_mut().zip(&mut removed).zip(component)
                    {
                        let out = (extraction * component).min(*available);
                        *available -= out;
                        *lost += out;
                    }
                }
                Value::object([
                    ("phase", phase.code.as_str().into()),
                    ("fraction_in_equilibrium", phase.fraction.into()),
                    ("components_kg_per_initial_kg", oxy(&component)),
                ])
            })
            .collect();
        frames.push(Value::object([
            ("pressure_gpa", pressure.into()),
            ("temperature_c", temperature.into()),
            ("assemblage", Value::Array(phases)),
            ("gibbs_kj_per_kg", solution.gibbs_kj_per_kg.into()),
            (
                "maximum_oxide_residual_fraction",
                solution.balance_residual.into(),
            ),
            (
                "tested_tangent_deficit_kj_per_kg",
                solution.tangent_deficit.into(),
            ),
            (
                "reached_search_limit",
                Value::Bool(solution.refinement_limit),
            ),
            ("cumulative_removed_kg_per_initial_kg", oxy(&removed)),
            ("remaining_bulk_kg_per_initial_kg", oxy(&bulk)),
        ]));
    }
    Ok(receipt(
        format,
        request,
        Value::object([
            ("calibration_sha256", calibration.sha256.into()),
            ("calibration_provenance", calibration.provenance),
            (
                "oxide_order",
                Value::Array(oxides.into_iter().map(Value::from).collect()),
            ),
            ("original_bulk_sum_wt_percent", total.into()),
            ("frames", Value::Array(frames)),
        ]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires both locally prepared Holland calibrations"]
    fn holland_hornblende_correction_has_its_own_replay() {
        let corrected =
            crate::json::parse(include_str!("../tests/fixtures/holland-wet-control.json")).unwrap();
        let mut legacy = corrected.clone();
        let Value::Object(ref mut fields) = legacy else {
            panic!("Expected a wet Gibbs request.");
        };
        fields.insert("calibration".into(), "holland-2018-ds634".into());
        fields.insert(
            "calibration_sha256".into(),
            reference_data::LIVE_IGNEOUS.sha256().into(),
        );
        for (request, corrected) in [(&legacy, false), (&corrected, true)] {
            let report = run(request).unwrap();
            let result = field(&report, "result").unwrap();
            let provenance = field(result, "calibration_provenance").unwrap();
            assert_eq!(provenance.get("activity_correction").is_some(), corrected);
            for frame in list(field(result, "frames").unwrap(), "wet controls", 4, 4).unwrap() {
                let phases = list(field(frame, "assemblage").unwrap(), "phases", 1, 32).unwrap();
                let hornblende = phases
                    .iter()
                    .find(|phase| label(phase, "phase").unwrap() == "hb");
                if corrected {
                    assert!(hornblende.is_none());
                } else {
                    let mode = number(hornblende.unwrap(), "fraction_in_equilibrium").unwrap();
                    assert!((0.084..0.085).contains(&mode));
                }
                assert!(
                    number(frame, "maximum_oxide_residual_fraction").unwrap()
                        < solver::BALANCE_TOLERANCE
                );
            }
        }
    }

    #[test]
    fn solves_and_conserves_both_oxide_bases() {
        for (format, fixture) in [
            (
                MB,
                include_str!("../tests/fixtures/synthetic-mb-gibbs-calibration.json"),
            ),
            (
                IG,
                include_str!("../tests/fixtures/synthetic-ig-gibbs-calibration.json"),
            ),
        ] {
            let calibration = crate::json::parse(fixture).unwrap();
            let digest = sha256_hex(calibration.encode().as_bytes());
            let request = Value::object([
                ("format", format.into()),
                (
                    "source",
                    "Synthetic pure phases with known bulk inventories".into(),
                ),
                ("calibration", calibration),
                ("calibration_sha256", digest.into()),
                (
                    "bulk_wt_percent",
                    Value::object([
                        ("SiO2", 60.0.into()),
                        ("Al2O3", 38.0.into()),
                        ("H2O", 2.0.into()),
                    ]),
                ),
                (
                    "waypoints",
                    Value::Array(vec![Value::object([
                        ("pressure_gpa", 0.6.into()),
                        ("temperature_c", 650.0.into()),
                    ])]),
                ),
            ]);
            let report = run(&request).unwrap();
            let result = field(&report, "result").unwrap();
            let frames = list(field(result, "frames").unwrap(), "frames", 1, 1).unwrap();
            let frame = &frames[0];
            assert!(number(frame, "maximum_oxide_residual_fraction").unwrap() < 1e-12);
            let phases = list(field(frame, "assemblage").unwrap(), "phases", 3, 3).unwrap();
            for (code, expected) in [("q", 0.60), ("cor", 0.38), ("H2O", 0.02)] {
                let phase = phases
                    .iter()
                    .find(|row| label(row, "phase").unwrap() == code)
                    .unwrap();
                assert!(
                    (number(phase, "fraction_in_equilibrium").unwrap() - expected).abs() < 1e-12
                );
            }
        }
    }
}

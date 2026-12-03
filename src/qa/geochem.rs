//! Mass closure, water charge balance and independent replicate comparisons.

use super::{Checks, Row, Severity, Table};
use crate::{json::Value, uq::quantile};
use std::collections::BTreeMap;

fn concentration(row: &Row<'_>, key: &str, units: &str) -> Option<f64> {
    let value = row.observed(key)?;
    compatible(value, row.cell(key).get("unit")?.text()?, units)
}

fn compatible(value: f64, source_unit: &str, units: &str) -> Option<f64> {
    match (source_unit, units) {
        ("ppm", "wt%") => Some(value / 10_000.0),
        ("wt%", "ppm") => Some(value * 10_000.0),
        (unit, expected) if unit == expected => Some(value),
        _ => None,
    }
}

const OXIDES: &[&str] = &[
    "SiO2", "TiO2", "Al2O3", "FeO", "Fe2O3", "FeOT", "Fe2O3T", "MnO", "MgO", "CaO", "Na2O", "K2O",
    "P2O5", "Cr2O3", "NiO",
];

fn evaluate_closure(table: &Table<'_>, row: &Row<'_>, checks: &mut Checks) -> Option<Value> {
    let amount = |oxide: &str| {
        let key = table
            .columns
            .iter()
            .find(|col| col.analyte == Some(oxide))?
            .key;
        concentration(row, key, "wt%")
    };
    let present = |key| amount(key).is_some();
    let duplicated = (present("FeOT") || present("Fe2O3T"))
        && [
            present("FeOT"),
            present("Fe2O3T"),
            present("FeO"),
            present("Fe2O3"),
        ]
        .into_iter()
        .filter(|present| *present)
        .count()
            > 1;
    if duplicated {
        checks.add(("total-iron-double-count", "closure", Severity::Blocker), &[row.index],
            "mixed iron reporting bases".into(), "one total or separate FeO and Fe₂O₃".into(),
            ("Measured columns include total iron and another iron representation.",
                "Identify which columns are reporting alternatives before calculating an oxide sum."));
    }
    let measured_volatile = [amount("H2O+").or_else(|| amount("H2O")), amount("CO2")]
        .into_iter()
        .flatten()
        .sum::<f64>();
    if let Some(loi) = amount("LOI")
        && measured_volatile > loi + 0.5
    {
        checks.add(("volatile-loi", "closure", Severity::Advisory), &[row.index], (measured_volatile - loi).into(),
            0.5.into(), ("Reported H₂O and CO₂ exceed loss on ignition by over 0.5 wt%.",
                "Check the dry basis, oxidation state and whether these measurements use the same aliquot."));
    }
    let oxide_values: Vec<_> = OXIDES.iter().filter_map(|oxide| amount(oxide)).collect();
    let minimum_suite = ["SiO2", "Al2O3", "CaO", "MgO"].into_iter().all(present)
        && ["FeOT", "Fe2O3T", "FeO", "Fe2O3"].into_iter().any(present)
        && oxide_values.len() >= 8;
    let reported = table
        .role("analytical_total")
        .and_then(|key| concentration(row, key, "wt%"));
    let (sum, basis) = if let Some(total) = reported {
        (total, "reported analytical total")
    } else if minimum_suite && !duplicated {
        (
            oxide_values.iter().sum::<f64>() + amount("LOI").unwrap_or(measured_volatile),
            if present("LOI") {
                "major oxides + LOI"
            } else if measured_volatile > 0.0 {
                "major oxides + measured volatiles"
            } else {
                "anhydrous major oxides"
            },
        )
    } else {
        return None;
    };
    let severity = if !(95.0..=105.0).contains(&sum) {
        Severity::Blocker
    } else if !(98.0..=102.0).contains(&sum) {
        Severity::Warning
    } else {
        Severity::Pass
    };
    if severity != Severity::Pass {
        checks.add(
            ("oxide-total", "closure", severity),
            &[row.index],
            sum.into(),
            Value::Array(vec![98.0.into(), 102.0.into()]),
            (
                "The oxide total lies outside the screening interval in wt%.",
                "Check analytical recovery, measured volatiles and iron reporting before modeling.",
            ),
        );
    }
    Some(Value::object([
        ("sample_id", row.sample.into()),
        ("source_row", (row.index as f64).into()),
        ("value", sum.into()),
        ("basis", basis.into()),
        ("severity", severity.name().into()),
    ]))
}

fn ion(key: &str) -> Option<(f64, f64)> {
    Some(match key {
        "Ca" => (2.0, 40.078),
        "Mg" => (2.0, 24.305),
        "Na" => (1.0, 22.989_769),
        "K" => (1.0, 39.0983),
        "Cl" => (-1.0, 35.45),
        "SO4" => (-2.0, 96.056),
        "HCO3" => (-1.0, 61.016),
        "CO3" => (-2.0, 60.008),
        "NO3" => (-1.0, 62.004),
        "F" => (-1.0, 18.998_403),
        _ => return None,
    })
}

fn charge(table: &Table<'_>, row: &Row<'_>, checks: &mut Checks) -> Option<Value> {
    let mut positive = 0.0;
    let mut negative = 0.0;
    let mut basis = None;
    let ions = table
        .columns
        .iter()
        .filter(|column| column.role == Some("ion"));
    for column in ions {
        let Some((valence, molar_mass)) = column.analyte.and_then(ion) else {
            continue;
        };
        let value = row.observed(column.key).filter(|v| *v >= 0.0)?;
        let unit = row.cell(column.key).get("unit")?.text()?;
        let (magnitude, current_basis) = match unit {
            "meq/L" => (value, "meq/L"),
            "mg/L" => (value * valence.abs() / molar_mass, "meq/L"),
            "mol/kgw" => (value * valence.abs(), "eq/kgw"),
            _ => return None,
        };
        if basis
            .replace(current_basis)
            .is_some_and(|previous| previous != current_basis)
        {
            return None;
        }
        if valence > 0.0 {
            positive += magnitude;
        } else {
            negative += magnitude;
        }
    }
    if positive <= 0.0 || negative <= 0.0 {
        return None;
    }
    let percentage = 100.0 * (positive - negative) / (positive + negative);
    if !percentage.is_finite() {
        return None;
    }
    let severity = if percentage.abs() > 10.0 {
        Severity::Blocker
    } else if percentage.abs() > 5.0 {
        Severity::Warning
    } else {
        Severity::Pass
    };
    if severity != Severity::Pass {
        checks.add(("aqueous-charge-balance", "charge", severity), &[row.index], percentage.into(), 5.0.into(),
            ("Measured cation and anion charges yield an absolute charge-balance error above 5%.",
                "Check reported units, unmeasured major ions and charge assignments."));
    }
    Some(Value::object([
        ("sample_id", row.sample.into()),
        ("source_row", (row.index as f64).into()),
        ("value", percentage.into()),
        ("basis", basis.unwrap_or("").into()),
        ("severity", severity.name().into()),
    ]))
}

fn anomalies(table: &Table<'_>, row: &Row<'_>, checks: &mut Checks) {
    // McDonough and Sun (1995), CI abundances expressed in ppm.
    for (name, center, left, right) in [
        ("ce-anomaly", ("Ce", 0.613), ("La", 0.237), ("Pr", 0.0928)),
        ("eu-anomaly", ("Eu", 0.0563), ("Sm", 0.148), ("Gd", 0.199)),
    ] {
        let normalized = |(element, ci)| {
            let column = table
                .columns
                .iter()
                .find(|column| column.analyte == Some(element))?;
            concentration(row, column.key, "ppm")
                .filter(|v| *v > 0.0)
                .map(|value| value / ci)
        };
        if let (Some(center), Some(left), Some(right)) =
            (normalized(center), normalized(left), normalized(right))
        {
            let ratio = center / (left.sqrt() * right.sqrt());
            if ratio.is_finite() && !(0.8..=1.2).contains(&ratio) {
                checks.add((name, "rare-earth-elements", Severity::Advisory), &[row.index], ratio.into(),
                    Value::Array(vec![0.8.into(), 1.2.into()]),
                    ("The CI-normalized value departs from the two neighboring REE values.",
                     "Compare the raw pattern and detection limits. This anomaly may be geological."));
            }
        }
    }
}

fn duplicates(table: &Table<'_>, checks: &mut Checks) -> (Vec<Value>, Vec<Value>) {
    let mut pairs = Vec::new();
    let mut envelopes = Vec::new();
    let Some(key) = table.role("replicate_id") else {
        return (pairs, envelopes);
    };
    let mut groups: BTreeMap<&str, Vec<&Row<'_>>> = BTreeMap::new();
    for row in &table.rows {
        if let Some(group) = row.text(key) {
            groups.entry(group).or_default().push(row);
        }
    }

    for column in table
        .columns
        .iter()
        .filter(|col| matches!(col.role, Some("oxide" | "element" | "ion")))
    {
        let mut differences = Vec::new();
        for (&name, rows) in &groups {
            let [first, second] = rows.as_slice() else {
                continue;
            };
            let (Some(a), Some(b)) = (first.observed(column.key), second.observed(column.key))
            else {
                continue;
            };
            let unit = |row: &Row<'_>| row.cell(column.key).get("unit").cloned();
            if a < 0.0 || b < 0.0 || a + b <= 0.0 || unit(first) != unit(second) {
                continue;
            }
            let mean = (a + b) / 2.0;
            let difference = (a - b).abs();
            let rpd = 100.0 * difference / mean;
            if rpd > 20.0 {
                checks.add(("replicate-rpd", "precision", Severity::Warning), &[first.index, second.index],
                    rpd.into(), 20.0.into(), ("A duplicate pair differs by over 20% relative to its mean.",
                        "Compare method precision and the sample's concentration and detection limit."));
            }
            differences.push((mean, difference, [first.index, second.index]));
            pairs.push(Value::object([
                ("id", name.into()),
                ("analyte", column.key.into()),
                (
                    "source_rows",
                    Value::Array(vec![
                        (first.index as f64).into(),
                        (second.index as f64).into(),
                    ]),
                ),
                ("mean", mean.into()),
                ("absolute_difference", difference.into()),
                ("rpd_percent", rpd.into()),
                ("unit", unit(first).unwrap_or(Value::Null)),
            ]));
        }
        if differences.len() < 12 {
            continue;
        }
        differences.sort_by(|left, right| left.0.total_cmp(&right.0));
        // Three concentration bins give robust estimates of the concentration-dependent,
        // single-measurement sigma from the median absolute duplicate difference.
        let bin_size = differences.len() / 3;
        let centers: Vec<_> = differences
            .chunks(bin_size)
            .take(3)
            .map(|bin| {
                let mut errors: Vec<_> = bin.iter().map(|pair| pair.1).collect();
                errors.sort_by(f64::total_cmp);
                (
                    bin.iter().map(|pair| pair.0).sum::<f64>() / bin.len() as f64,
                    quantile(&errors, 0.5) / (0.674_489_75 * std::f64::consts::SQRT_2),
                )
            })
            .collect();
        let mx = centers.iter().map(|pair| pair.0).sum::<f64>() / 3.0;
        let my = centers.iter().map(|pair| pair.1).sum::<f64>() / 3.0;
        let variance = centers
            .iter()
            .map(|pair| (pair.0 - mx).powi(2))
            .sum::<f64>();
        if variance <= f64::EPSILON {
            continue;
        }
        let slope = (centers
            .iter()
            .map(|pair| (pair.0 - mx) * (pair.1 - my))
            .sum::<f64>()
            / variance)
            .max(0.0);
        let intercept = (my - mx * slope).max(0.0);
        let envelope = |mean| 1.959_964 * std::f64::consts::SQRT_2 * (intercept + slope * mean);
        for (mean, difference, rows) in &differences {
            let limit = envelope(*mean);
            if *difference > limit {
                checks.add(
                    (
                        "replicate-precision-envelope",
                        "precision",
                        Severity::Advisory,
                    ),
                    rows,
                    (*difference).into(),
                    limit.into(),
                    (
                        "A duplicate difference exceeds the fitted 95% precision envelope.",
                        "Review sample and analytical records for this pair.",
                    ),
                );
            }
        }
        envelopes.push(Value::object([
            ("analyte", column.key.into()),
            ("sigma_intercept", intercept.into()),
            ("sigma_slope", slope.into()),
            ("pairs", (differences.len() as f64).into()),
        ]));
    }
    (pairs, envelopes)
}

pub(super) fn screen(table: &Table<'_>, checks: &mut Checks) -> Value {
    let mut closure = Vec::new();
    let mut charge_balance = Vec::new();
    let mut negative = Vec::new();
    let mut harker = Vec::new();
    let mut tas = Vec::new();
    for row in &table.rows {
        if let Some(result) = evaluate_closure(table, row, checks) {
            closure.push(result);
        }
        if let Some(result) = charge(table, row, checks) {
            charge_balance.push(result);
        }
        anomalies(table, row, checks);
        if table.columns.iter().any(|column| {
            matches!(column.role, Some("oxide" | "ion" | "element"))
                && row.observed(column.key).is_some_and(|value| value < 0.0)
        }) {
            negative.push(row.index);
        }
        let major = |oxide| -> Option<(f64, &'static str)> {
            let column = table
                .columns
                .iter()
                .find(|column| column.analyte == Some(oxide))?;
            if let Some(value) = concentration(row, column.key, "wt%") {
                return Some((value, "observed"));
            }
            let cell = row.cell(column.key);
            let direction = match cell.get("status")?.text()? {
                "censored_below_lod" => "upper-bound",
                "censored_above_limit" => "lower-bound",
                _ => return None,
            };
            Some((
                compatible(
                    cell.get("detection_limit")?.number()?,
                    cell.get("unit")?.text()?,
                    "wt%",
                )?,
                direction,
            ))
        };
        if let (Some((silica, silica_status)), Some((mg, mg_status))) =
            (major("SiO2"), major("MgO"))
        {
            harker.push(Value::object([
                ("sample_id", row.sample.into()),
                ("source_row", (row.index as f64).into()),
                ("sio2_wt_percent", silica.into()),
                ("mgo_wt_percent", mg.into()),
                ("sio2_status", silica_status.into()),
                ("mgo_status", mg_status.into()),
            ]));
        }
        if let (Some((silica, silica_status)), Some((na, na_status)), Some((k, k_status))) =
            (major("SiO2"), major("Na2O"), major("K2O"))
        {
            let alkali_status = match (na_status, k_status) {
                (left, right) if left == right => Some(left),
                ("observed", other) | (other, "observed") => Some(other),
                _ => None,
            };
            if let Some(alkali_status) = alkali_status {
                tas.push(Value::object([
                    ("sample_id", row.sample.into()),
                    ("source_row", (row.index as f64).into()),
                    ("sio2_wt_percent", silica.into()),
                    ("alkalis_wt_percent", (na + k).into()),
                    ("sio2_status", silica_status.into()),
                    ("alkalis_status", alkali_status.into()),
                ]));
            }
        }
    }
    if !negative.is_empty() {
        checks.add(
            ("negative-concentration", "geochemistry", Severity::Blocker),
            &negative,
            (negative.len() as f64).into(),
            0.0.into(),
            (
                "One or more observed concentrations are negative.",
                "Check the laboratory censoring or correction convention.",
            ),
        );
    }
    let (replicates, envelopes) = duplicates(table, checks);
    Value::object([
        ("oxide_totals", Value::Array(closure)),
        ("charge_balance_percent", Value::Array(charge_balance)),
        ("harker", Value::Array(harker)),
        ("tas", Value::Array(tas)),
        ("replicates", Value::Array(replicates)),
        ("replicate_envelopes", Value::Array(envelopes)),
    ])
}

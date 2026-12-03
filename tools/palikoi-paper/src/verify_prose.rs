//! Compare explicit manuscript citations, named records and quantities with the evidence.

use crate::{Result, digest, references};
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[derive(Clone, Copy)]
struct Unit {
    canonical: &'static str,
    scale: f64,
}

fn unit(text: &str) -> Option<Unit> {
    let (canonical, scale) = match text.trim_matches(['.', ',', ')', ']', ':', ';']) {
        "Ma" => ("Ma", 1.0),
        "Ga" => ("Ma", 1000.0),
        "ka" => ("Ma", 0.001),
        "yr" => ("Ma", 1e-6),
        "Myr" => ("Myr", 1.0),
        "GPa" => ("GPa", 1.0),
        "MPa" => ("GPa", 0.001),
        "kbar" => ("GPa", 0.1),
        "km" => ("m", 1000.0),
        "m" => ("m", 1.0),
        "ft" => ("m", 0.3048),
        "°C" | "degC" => ("°C", 1.0),
        "K" => ("K", 1.0),
        "ppm" | "mg/kg" => ("ppm", 1.0),
        "ppb" => ("ppm", 0.001),
        "wt%" | "wt_percent" => ("wt%", 1.0),
        "vol%" => ("vol%", 1.0),
        "%" => ("%", 1.0),
        "mW/m²" | "mW/m2" => ("W/m²", 0.001),
        "W/m²" | "W/m2" => ("W/m²", 1.0),
        "mGal" => ("mGal", 1.0),
        "mg/L" => ("mg/L", 1.0),
        "mol/kgw" => ("mol/kgw", 1.0),
        "meq/L" => ("meq/L", 1.0),
        _ => return None,
    };
    Some(Unit { canonical, scale })
}

fn field_unit(field: &str) -> Option<Unit> {
    let terms = [
        ("_wt_percent", "wt%"),
        ("_solid_vol_percent", "vol%"),
        ("_vol_percent", "vol%"),
        ("_ma", "Ma"),
        ("_myr", "Myr"),
        ("_gpa", "GPa"),
        ("_mpa", "MPa"),
        ("_mgal", "mGal"),
        ("_ppm", "ppm"),
        ("_ppb", "ppb"),
        ("_mw_m2", "mW/m²"),
        ("_w_m2", "W/m²"),
        ("_temperature_c", "°C"),
        ("temperature_c", "°C"),
        ("_km", "km"),
        ("_m", "m"),
        ("_percent", "%"),
    ];
    terms
        .into_iter()
        .find(|(ending, _)| field.ends_with(ending))
        .and_then(|(_, name)| unit(name))
}

#[derive(Default)]
struct Facts {
    quantities: Vec<(f64, &'static str)>,
    identifiers: BTreeSet<String>,
}

impl Facts {
    fn read(&mut self, field: &str, value: &Value, nearby_unit: Option<Unit>) {
        match value {
            Value::Object(fields) => {
                let unit = fields
                    .get("unit")
                    .or_else(|| fields.get("units"))
                    .and_then(Value::as_str)
                    .and_then(unit);
                for (key, value) in fields {
                    let inherited = matches!(
                        key.as_str(),
                        "value" | "observed" | "predicted" | "sigma" | "uncertainty"
                    )
                    .then_some(unit)
                    .flatten();
                    let basis = if matches!(field, "value" | "values") {
                        nearby_unit
                    } else {
                        inherited
                    };
                    self.read(
                        key,
                        value,
                        basis.or_else(|| {
                            matches!(key.as_str(), "value" | "values")
                                .then_some(unit)
                                .flatten()
                        }),
                    );
                }
            }
            Value::Array(rows) => {
                for value in rows {
                    self.read(field, value, nearby_unit);
                }
            }
            Value::Number(number) => {
                if let (Some(value), Some(unit)) =
                    (number.as_f64(), field_unit(field).or(nearby_unit))
                {
                    self.quantities.push((value * unit.scale, unit.canonical));
                }
            }
            Value::String(text)
                if matches!(
                    field,
                    "sample_id"
                        | "publisher_record_id"
                        | "specimen_id"
                        | "unit_code"
                        | "code"
                        | "formation_code"
                        | "pack"
                        | "pack_id"
                        | "validation_id"
                ) =>
            {
                self.identifiers.insert(text.to_ascii_lowercase());
            }
            _ => {}
        }
    }
}

fn numeric(raw: &str) -> Option<(f64, f64)> {
    let clean = raw
        .trim_matches(['(', ')', '[', ']', ',', ';', ':'])
        .trim_end_matches('.')
        .replace('−', "-");
    let value = clean.parse::<f64>().ok().filter(|v| v.is_finite())?;
    let (mantissa, exponent) = clean.split_once(['e', 'E']).unwrap_or((&clean, "0"));
    let power = exponent.parse::<i32>().ok()?;
    let decimals = mantissa
        .split_once('.')
        .map_or(0, |(_, part)| part.len() as i32);
    Some((value, 0.5 * 10.0_f64.powi(power.saturating_sub(decimals))))
}

fn clean_identifier(raw: &str) -> &str {
    raw.trim_matches(['"', '\'', '`', '.', ',', ':', '(', ')', '[', ']'])
}

fn item(line: usize, kind: &str, text: &str) -> Value {
    json!({"line": line, "kind": kind, "severity": "warning", "text": text})
}

pub(crate) fn verify(evidence: &Value, draft: &str) -> Result<Value> {
    let citations = references::from_evidence(evidence)?;
    let mut facts = Facts::default();
    for field in ["project", "study_area", "hypothesis_comparison", "analysis"] {
        facts.read(field, &evidence[field], None);
    }
    let mut warnings = Vec::new();
    for (index, line) in draft.lines().enumerate() {
        let line_number = index + 1;
        let tags = match references::citation_ids(line) {
            Ok(ids) => ids,
            Err(error) => {
                warnings.push(item(line_number, "malformed-citation", &error.to_string()));
                Vec::new()
            }
        };
        for id in tags {
            if !citations.iter().any(|citation| citation.id == id) {
                warnings.push(item(line_number, "unknown-citation", id));
            }
        }
        let words: Vec<_> = line.split_whitespace().collect();
        for (index, word) in words.iter().enumerate() {
            let next = words.get(index + 1).copied().unwrap_or("");
            let id = clean_identifier(next);
            if matches!(
                word.to_ascii_lowercase().as_str(),
                "sample" | "specimen" | "formation" | "pack"
            ) && id
                .chars()
                .any(|ch| ch.is_ascii_digit() || ch == '-' || ch == '_')
                && !id.is_empty()
                && id
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_'))
                && id.chars().any(|ch| ch.is_ascii_alphabetic())
                && !facts.identifiers.contains(&id.to_ascii_lowercase())
            {
                warnings.push(item(line_number, "unknown-record-id", id));
            }
            let quantity = if let Some((value, rounding)) = numeric(word) {
                unit(next).map(|unit| (value, rounding, unit, format!("{word} {next}")))
            } else if let Some(number) = word.trim_matches(['.', ',', ')', ']']).strip_suffix('%') {
                numeric(number)
                    .zip(unit("%"))
                    .map(|((value, rounding), unit)| (value, rounding, unit, word.to_string()))
            } else {
                None
            };
            if let Some((reported, rounding, unit, display)) = quantity {
                let target = reported * unit.scale;
                let tolerance = rounding * unit.scale + 1e-12 * target.abs().max(1.0);
                if !facts.quantities.iter().any(|&(value, basis)| {
                    basis == unit.canonical && (value - target).abs() <= tolerance
                }) {
                    warnings.push(item(line_number, "unmatched-quantity-and-unit", &display));
                }
            }
        }
    }
    if let Some(rows) = evidence
        .pointer("/analysis/result/disconfirming_evidence")
        .and_then(Value::as_array)
    {
        for row in rows {
            if let Some(id) = row["validation_id"].as_str()
                && !draft
                    .split(|ch: char| !ch.is_alphanumeric() && ch != '-' && ch != '_')
                    .any(|token| token.eq_ignore_ascii_case(id))
            {
                warnings.push(item(0, "unmentioned-disconfirming-observation", id));
            }
        }
    }
    Ok(json!({
        "format":"palikoi-prose-verification/1",
        "draft_sha256":digest(draft.as_bytes()),
        "primary_evidence_sha256":evidence["analysis_sha256"].as_str().or_else(|| evidence["pinned_project_canonical_sha256"].as_str()),
        "status": if warnings.is_empty() { "checks-passed" } else { "review-needed" },
        "warnings":warnings,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cites_values_and_retains_disconfirming_observations() {
        let evidence = json!({
            "references":[{"key":"observed","citation":"Measured specimen","url":"https://example.invalid/original"}],
            "analysis":{"request":{"sample_id":"S1"},"result":{"mean_age_ma":42.34,
                "disconfirming_evidence":[{"validation_id":"age-check-04"}]}}
        });
        let report = verify(
            &evidence,
            "Sample S1 is 42.3 Ma [[observed]]. The age-check-04 record remains discrepant.",
        )
        .unwrap();
        assert_eq!(report["status"], "checks-passed");
        let bad = verify(
            &evidence,
            "Sample Z7 is 42.3 Ga. The corrected value is 23 Ma [[invented]].",
        )
        .unwrap();
        let warnings = bad["warnings"].as_array().unwrap();
        assert_eq!(
            warnings
                .iter()
                .filter(|v| v["kind"] == "unmatched-quantity-and-unit")
                .count(),
            2
        );
        for kind in [
            "unknown-citation",
            "unknown-record-id",
            "unmentioned-disconfirming-observation",
        ] {
            assert!(warnings.iter().any(|warning| warning["kind"] == kind));
        }
    }
}

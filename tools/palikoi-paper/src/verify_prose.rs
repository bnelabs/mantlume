//! Deterministic checks for explicit quantities, citations and observation IDs.

use crate::{Result, digest, references};
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[derive(Clone, Copy)]
struct Unit {
    basis: &'static str,
    scale: f64,
    offset: f64,
}

const UNITS: &[(&str, &str, f64)] = &[
    ("Ma", "Ma", 1.0),
    ("Ga", "Ma", 1000.0),
    ("ka", "Ma", 0.001),
    ("yr", "Ma", 1e-6),
    ("Myr", "Myr", 1.0),
    ("GPa", "GPa", 1.0),
    ("MPa", "GPa", 0.001),
    ("kbar", "GPa", 0.1),
    ("km", "m", 1000.0),
    ("m", "m", 1.0),
    ("ft", "m", 0.3048),
    ("°C", "°C", 1.0),
    ("degC", "°C", 1.0),
    ("K", "°C", 1.0),
    ("ppm", "ppm", 1.0),
    ("mg/kg", "ppm", 1.0),
    ("ppb", "ppm", 0.001),
    ("wt%", "wt%", 1.0),
    ("wt_percent", "wt%", 1.0),
    ("vol%", "vol%", 1.0),
    ("%", "%", 1.0),
    ("mW/m²", "W/m²", 0.001),
    ("mW/m2", "W/m²", 0.001),
    ("W/m²", "W/m²", 1.0),
    ("W/m2", "W/m²", 1.0),
    ("mGal", "mGal", 1.0),
    ("mg/L", "mg/L", 1.0),
    ("mol/kgw", "mol/kgw", 1.0),
    ("meq/L", "meq/L", 1.0),
    ("Myr⁻¹", "Myr⁻¹", 1.0),
    ("g/100g_dry", "g/100g_dry", 1.0),
    ("kg", "kg", 1.0),
    ("g", "kg", 0.001),
    ("°", "°", 1.0),
];

fn trim_end(text: &str) -> &str {
    text.trim_end_matches(['.', ',', ')', ']', ':', ';', '!', '?'])
}

fn unit(text: &str) -> Option<Unit> {
    let token = trim_end(text);
    UNITS.iter().find_map(|&(spelling, basis, scale)| {
        (token == spelling).then_some(Unit {
            basis,
            scale,
            offset: if token == "K" { -273.15 } else { 0.0 },
        })
    })
}

fn field_unit(field: &str) -> Option<Unit> {
    if matches!(field, "latitude" | "longitude" | "lat" | "lon") {
        return unit("°");
    }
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
        ("temperature_c", "°C"),
        ("_k", "K"),
        ("_km", "km"),
        ("_m", "m"),
        ("_percent", "%"),
        ("_per_myr", "Myr⁻¹"),
        ("_g_per_100g_dry", "g/100g_dry"),
        ("_deg", "°"),
        ("_kg", "kg"),
    ];
    terms
        .into_iter()
        .find(|(ending, _)| field.ends_with(ending))
        .and_then(|(_, name)| unit(name))
}

struct Quantity {
    value: f64,
    basis: &'static str,
    scope: Vec<String>,
}

#[derive(Default)]
struct Facts {
    quantities: Vec<Quantity>,
    identifiers: BTreeSet<String>,
    discrepancies: BTreeSet<String>,
}

const ID_KEYS: &[&str] = &[
    "sample_id",
    "publisher_record_id",
    "specimen_id",
    "unit_code",
    "formation_code",
    "pack",
    "pack_id",
    "validation_id",
];

impl Facts {
    fn read(
        &mut self,
        field: &str,
        value: &Value,
        nearby_unit: Option<Unit>,
        inherited: &[String],
    ) {
        match value {
            Value::Object(fields) => {
                let local_unit = fields
                    .get("unit")
                    .or_else(|| fields.get("units"))
                    .and_then(Value::as_str)
                    .and_then(unit);
                let mut scope = inherited.to_vec();
                for id in ID_KEYS
                    .iter()
                    .filter_map(|key| fields.get(*key).and_then(Value::as_str))
                    .chain(
                        fields
                            .get("id")
                            .and_then(Value::as_str)
                            .filter(|_| fields.contains_key("citation_url")),
                    )
                {
                    let id = id.to_ascii_lowercase();
                    if !scope.contains(&id) {
                        scope.push(id.clone());
                    }
                    self.identifiers.insert(id);
                }
                if fields.get("above_threshold") == Some(&Value::Bool(false))
                    && let Some(code) = fields.get("modeled_phase_code").and_then(Value::as_str)
                {
                    let phase = match code {
                        "and" => "andalusite",
                        "bi" => "biotite",
                        "g" => "garnet",
                        "mu" => "muscovite",
                        "sill" => "sillimanite",
                        "st" => "staurolite",
                        _ => code,
                    };
                    self.discrepancies.insert(phase.into());
                }
                if field == "disconfirming_evidence"
                    && let Some(id) = fields.get("validation_id").and_then(Value::as_str)
                {
                    self.discrepancies.insert(id.into());
                }
                for (key, value) in fields {
                    let local = matches!(
                        key.as_str(),
                        "value"
                            | "values"
                            | "observed"
                            | "predicted"
                            | "sigma"
                            | "uncertainty"
                            | "standard_uncertainty"
                            | "minimum"
                            | "maximum"
                            | "lower"
                            | "upper"
                    );
                    let inherited_unit = matches!(field, "value" | "values")
                        .then_some(nearby_unit)
                        .flatten();
                    let declared = local
                        .then_some(local_unit)
                        .flatten()
                        .or(inherited_unit)
                        .or_else(|| {
                            (field.ends_with("_wt_percent"))
                                .then(|| unit("wt%"))
                                .flatten()
                        });
                    self.read(key, value, declared, &scope);
                }
            }
            Value::Array(rows) => {
                for value in rows {
                    self.read(field, value, nearby_unit, inherited);
                }
            }
            Value::Number(number) => {
                if let (Some(value), Some(unit)) =
                    (number.as_f64(), field_unit(field).or(nearby_unit))
                {
                    let offset =
                        if matches!(field, "sigma" | "uncertainty" | "standard_uncertainty") {
                            0.0
                        } else {
                            unit.offset
                        };
                    self.quantities.push(Quantity {
                        value: value * unit.scale + offset,
                        basis: unit.basis,
                        scope: inherited.to_vec(),
                    });
                }
            }
            _ => {}
        }
    }
}

fn numeric(raw: &str) -> Option<(f64, f64)> {
    let clean =
        trim_end(raw.trim_start_matches(['(', '[', '<', '>', '≤', '≥', '≈'])).replace('−', "-");
    let value = clean.parse::<f64>().ok().filter(|v| v.is_finite())?;
    let (mantissa, exponent) = clean.split_once(['e', 'E']).unwrap_or((&clean, "0"));
    let power = exponent.parse::<i32>().ok()?;
    let decimals = mantissa
        .split_once('.')
        .map_or(0, |(_, part)| part.len() as i32);
    let rounding = 0.5 * 10.0_f64.powi(power.saturating_sub(decimals));
    rounding.is_finite().then_some((value, rounding))
}

fn clean_identifier(raw: &str) -> &str {
    raw.trim_matches([
        '"', '\'', '`', '.', ',', ':', '(', ')', '[', ']', ';', '!', '?',
    ])
}

fn item(line: usize, kind: &str, text: &str) -> Value {
    json!({"line": line, "kind": kind, "severity": "warning", "text": text})
}

fn quantity(word: &str, tail: &[&str]) -> Option<(f64, f64, Unit, String)> {
    if let Some((value, rounding)) = numeric(word) {
        let next = tail.first()?;
        let uncertainty_offset = if *next == "±" { 2 } else { 0 };
        if let Some(unit) = tail.get(uncertainty_offset).and_then(|word| unit(word)) {
            return Some((
                value,
                rounding,
                unit,
                format!("{word} {}", tail[uncertainty_offset]),
            ));
        }
    }
    let clean = trim_end(word);
    UNITS.iter().find_map(|&(spelling, _, _)| {
        let number = clean.strip_suffix(spelling)?;
        let (value, rounding) = numeric(number)?;
        Some((value, rounding, unit(spelling)?, word.to_owned()))
    })
}

fn identifiers<'a>(words: &[&'a str]) -> impl Iterator<Item = &'a str> {
    words.windows(2).filter_map(|pair| {
        let marker = clean_identifier(pair[0]).to_ascii_lowercase();
        let id = clean_identifier(pair[1]);
        (matches!(
            marker.as_str(),
            "sample" | "specimen" | "formation" | "pack" | "record"
        ) && !id.is_empty()
            && id
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '/' | '.'))
            && (id
                .chars()
                .any(|ch| ch.is_ascii_digit() || matches!(ch, '-' | '_' | '/'))
                || pair[1].starts_with(['"', '`'])
                || id.len() >= 2 && id.chars().all(|ch| ch.is_ascii_uppercase())))
        .then_some(id)
    })
}

fn statements(draft: &str) -> impl Iterator<Item = (usize, &str)> {
    draft.lines().enumerate().flat_map(|(n, line)| {
        // Split full stops at sentence boundaries while keeping decimals and citation keys.
        line.split_inclusive(". ")
            .map(move |clause| (n + 1, clause))
    })
}

fn disputes(draft: &str, id: &str) -> (bool, bool) {
    let mut mention = false;
    let mut acknowledgement = false;
    for (_, clause) in statements(draft) {
        if !clause
            .split(|ch: char| !ch.is_alphanumeric() && ch != '-' && ch != '_')
            .any(|token| token.eq_ignore_ascii_case(id))
        {
            continue;
        }
        mention = true;
        let clause = clause.to_ascii_lowercase();
        acknowledgement |= [
            "discrep",
            "disconfirm",
            "disagree",
            "residual",
            "miss",
            "below",
            "absent",
            "differ",
            "overpredict",
            "underpredict",
            "fail",
            "mismatch",
            "unresolved",
            "not reproduce",
            "no agreement",
        ]
        .into_iter()
        .any(|cue| clause.contains(cue));
    }
    (mention, acknowledgement)
}

pub(crate) fn verify(evidence: &Value, draft: &str) -> Result<Value> {
    let citations = references::from_evidence(evidence)?;
    let mut facts = Facts::default();
    for field in [
        "project",
        "study_area",
        "hypothesis_comparison",
        "analysis",
        "quality",
    ] {
        let scope = evidence[field]
            .pointer("/request/sample_id")
            .and_then(Value::as_str)
            .map(|id| vec![id.to_ascii_lowercase()])
            .unwrap_or_default();
        facts.read(field, &evidence[field], None, &scope);
    }
    let mut warnings = Vec::new();
    for (line_number, line) in statements(draft) {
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
        let normalized = line.replace(" g per 100 g dry", " g/100g_dry");
        let words: Vec<_> = normalized.split_whitespace().collect();
        let mut scope = Vec::new();
        for id in identifiers(&words) {
            let key = id.to_ascii_lowercase();
            if facts.identifiers.contains(&key) {
                scope.push(key);
            } else {
                warnings.push(item(line_number, "unknown-record-id", id));
            }
        }
        for (index, word) in words.iter().enumerate() {
            if let Some((reported, rounding, unit, display)) = quantity(word, &words[index + 1..]) {
                let uncertain = index > 0 && words[index - 1] == "±";
                let target = reported * unit.scale + if uncertain { 0.0 } else { unit.offset };
                let tolerance = rounding * unit.scale + 1e-12 * target.abs().max(1.0);
                if !facts.quantities.iter().any(|fact| {
                    fact.basis == unit.basis
                        && (fact.value - target).abs() <= tolerance
                        && scope.iter().all(|id| fact.scope.contains(id))
                }) {
                    warnings.push(item(line_number, "unmatched-quantity-and-unit", &display));
                }
            }
        }
    }
    for id in facts.discrepancies {
        match disputes(draft, &id) {
            (false, _) => warnings.push(item(0, "unmentioned-disconfirming-observation", &id)),
            (true, false) => {
                warnings.push(item(0, "unacknowledged-disconfirming-observation", &id))
            }
            _ => {}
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

pub(crate) fn manuscript(
    evidence: &Value,
    manuscript: &crate::layout::Manuscript,
) -> Result<Value> {
    let mut lines = vec![
        manuscript.title.as_str(),
        &manuscript.plain_language_summary,
    ];
    lines.extend(manuscript.highlights.iter().map(String::as_str));
    lines.extend(manuscript.blocks.iter().filter(|b| b.enabled).filter_map(
        |b| match b.kind.as_str() {
            "text" | "section" | "figure" | "table" | "custom_table" => Some(b.text.as_str()),
            _ => None,
        },
    ));
    verify(evidence, &lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_only_the_cited_record_and_preserves_disconfirming_observations() {
        let evidence = json!({
            "references":[{"key":"observed","citation":"Measured specimen","url":"https://example.invalid/original"}],
            "analysis":{"result":{"assays":[
                {"sample_id":"S1","mean_age_ma":42.34,"temperature_c":100.0,"latitude":57.26,"h2o_g_per_100g_dry":0.75},
                {"sample_id":"S2","mean_age_ma":25.0,"pressure_gpa":0.8}
            ],"disconfirming_evidence":[{"validation_id":"age-check-04"}]}}
        });
        let report = verify(&evidence,
            "Sample S1 is 42.3Ma and 373.15 K at 57.26° with 0.75 g per 100 g dry [[observed]]. The age-check-04 record remains discrepant."
        ).unwrap();
        assert_eq!(report["status"], "checks-passed");
        let bad = verify(&evidence, "Sample S1 is 42.3 Ga and spans 800 MPa. Sample Z7 is present. Sample S2 is 23 Ma [[invented]].")
            .unwrap();
        let warnings = bad["warnings"].as_array().unwrap();
        assert_eq!(
            warnings
                .iter()
                .filter(|v| v["kind"] == "unmatched-quantity-and-unit")
                .count(),
            3
        );
        for kind in [
            "unknown-citation",
            "unknown-record-id",
            "unmentioned-disconfirming-observation",
        ] {
            assert!(warnings.iter().any(|warning| warning["kind"] == kind));
        }
        assert_eq!(
            verify(&evidence, "The age-check-04 check confirms the model.").unwrap()["warnings"][0]
                ["kind"],
            "unacknowledged-disconfirming-observation"
        );
    }
}

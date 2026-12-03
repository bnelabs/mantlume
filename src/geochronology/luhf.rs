use super::{LUHF, bounded, pin, receipt};
use crate::experiment::{field, fields, label, list};
use crate::json::Value;
use crate::numerics::{exp_m1, ln_1p};
use crate::packs::{Dataset, Pack, sha256_hex};
use std::collections::BTreeSet;

const LAMBDA_PER_MA: f64 = 1.867e-5;
const CHUR_HF: f64 = 0.282785;
const CHUR_LU: f64 = 0.0336;
const DM_HF: f64 = 0.28325;
const DM_LU: f64 = 0.0384;

fn uncertainty(input: &Value, key: &str, max: f64) -> Result<Option<f64>, String> {
    match input.get(key) {
        Some(Value::Null) | None => Ok(None),
        Some(_) => bounded(input, key, 0.0, max).map(Some),
    }
}

struct Errors {
    sigma2: [Option<f64>; 3],
    correlations: [f64; 3],
}

impl Errors {
    fn read(row: &Value) -> Result<Self, String> {
        let corr = |key| {
            row.get(key)
                .map(|_| bounded(row, key, -1.0, 1.0))
                .transpose()
                .map(|value| value.unwrap_or(0.0))
        };
        let correlations = [corr("rho_hf_lu")?, corr("rho_hf_age")?, corr("rho_lu_age")?];
        let [ab, ac, bc] = correlations;
        if 1.0 + 2.0 * ab * ac * bc - ab * ab - ac * ac - bc * bc < -1e-12 {
            return Err("The measurement correlation matrix must be positive semidefinite.".into());
        }
        Ok(Self {
            sigma2: [
                uncertainty(row, "hf_2sigma", 1.0)?,
                uncertainty(row, "lu_2sigma", 1.0)?,
                uncertainty(row, "age_2sigma_ma", 4600.0)?,
            ],
            correlations,
        })
    }

    fn variance(&self, gradient: [f64; 3]) -> Option<f64> {
        let mut errors = [0.0; 3];
        for (i, derivative) in gradient.into_iter().enumerate() {
            if derivative != 0.0 {
                errors[i] = derivative * self.sigma2[i]?;
            }
        }
        let [ab, ac, bc] = self.correlations;
        let [a, b, c] = errors;
        Some((a * a + b * b + c * c + 2.0 * (a * b * ab + a * c * ac + b * c * bc)).max(0.0))
    }
}

fn modeled_age(
    daughter_growth: f64,
    gradient: [f64; 3],
    additional_error: f64,
    errors: &Errors,
    minimum_age: f64,
) -> (Value, Value) {
    if daughter_growth <= -1.0 {
        return (Value::Null, Value::Null);
    }
    let age = ln_1p(daughter_growth) / LAMBDA_PER_MA;
    if !(minimum_age..=crate::timescale::chart().oldest_ma).contains(&age) {
        return (Value::Null, Value::Null);
    }
    let inverse_derivative = 1.0 / (LAMBDA_PER_MA * (1.0 + daughter_growth));
    let sigma = errors.variance(gradient).map_or(Value::Null, |v| {
        ((v + additional_error.powi(2)).sqrt() * inverse_derivative).into()
    });
    (age.into(), sigma)
}

pub(crate) fn luhf(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "Lu–Hf evolution",
        &[
            "source",
            "measurements",
            "crust_lu_hf",
            "crust_lu_hf_2sigma",
            "excluded",
        ],
    )?;
    field(request, "source")?;
    let crust = request
        .get("crust_lu_hf")
        .map(|_| bounded(request, "crust_lu_hf", 0.0, DM_LU - 1e-6))
        .transpose()?
        .unwrap_or(0.015);
    let crust_error = uncertainty(request, "crust_lu_hf_2sigma", 1.0)?.unwrap_or(0.0);
    let mut ids = BTreeSet::new();
    let mut results = Vec::new();
    for row in list(field(request, "measurements")?, "Lu–Hf spots", 1, 20_000)? {
        let id = label(row, "id")?;
        if !ids.insert(id) {
            return Err(format!("Duplicate Lu–Hf analysis identifier {id}."));
        }
        let age = bounded(row, "age_ma", 0.0, crate::timescale::chart().oldest_ma)?;
        let hf = bounded(row, "hf176_hf177", 0.25, 0.32)?;
        let lu = bounded(row, "lu176_hf177", 0.0, 1.0)?;
        let errors = Errors::read(row)?;
        let growth = exp_m1(LAMBDA_PER_MA * age);
        let rate = LAMBDA_PER_MA * (1.0 + growth);
        let initial = hf - lu * growth;
        let initial_gradient = [1.0, -growth, -lu * rate];
        let chur = CHUR_HF - CHUR_LU * growth;
        let epsilon = 10_000.0 * (initial / chur - 1.0);
        let epsilon_gradient = [
            10_000.0 / chur,
            -10_000.0 * growth / chur,
            10_000.0 * (initial * CHUR_LU / chur - lu) * rate / chur,
        ];
        let sigma = |g| errors.variance(g).map_or(Value::Null, |v| v.sqrt().into());
        let dm_delta = DM_LU - lu;
        let (dm, dm_sigma) = if dm_delta.abs() <= 1e-12 {
            (Value::Null, Value::Null)
        } else {
            let growth_dm = (DM_HF - hf) / dm_delta;
            modeled_age(
                growth_dm,
                [-1.0 / dm_delta, growth_dm / dm_delta, 0.0],
                0.0,
                &errors,
                0.0,
            )
        };
        let delta = DM_LU - crust;
        let growth_crust = (DM_HF - initial - crust * growth) / delta;
        let (two_stage, two_stage_sigma) = modeled_age(
            growth_crust,
            [-1.0 / delta, growth / delta, (lu - crust) * rate / delta],
            crust_error * (growth_crust - growth) / delta,
            &errors,
            age,
        );
        results.push(Value::object([
            ("id", id.into()),
            ("age_ma", age.into()),
            (
                "age_2sigma_ma",
                errors.sigma2[2].map_or(Value::Null, Value::from),
            ),
            ("initial_hf176_hf177", initial.into()),
            ("initial_hf176_hf177_2sigma", sigma(initial_gradient)),
            ("epsilon_hf_t", epsilon.into()),
            ("epsilon_hf_t_2sigma", sigma(epsilon_gradient)),
            ("t_dm_ma", dm),
            ("t_dm_2sigma_ma", dm_sigma),
            ("t_dm_crust_ma", two_stage),
            ("t_dm_crust_2sigma_ma", two_stage_sigma),
        ]));
    }
    Ok(receipt(LUHF, request, Value::object([
        ("spots", Value::Array(results)),
        ("constants", Value::object([
            ("lambda_lu176_per_yr", 1.867e-11.into()),
            ("decay_source", "Söderlund et al. (2004), https://doi.org/10.1016/S0012-821X(04)00012-3".into()),
            ("chur_hf176_hf177", CHUR_HF.into()),
            ("chur_lu176_hf177", CHUR_LU.into()),
            ("chur_source", "Bouvier et al. (2008), https://doi.org/10.1016/j.epsl.2008.06.010".into()),
            ("dm_hf176_hf177", DM_HF.into()), ("dm_lu176_hf177", DM_LU.into()),
            ("mantle_source", "Griffin et al. (2000), https://doi.org/10.1016/S0016-7037(99)00343-9".into()),
            ("crust_lu176_hf177", crust.into()),
        ])),
        ("uncertainty_basis", "Linear covariance propagation of reported analytical 2σ-equivalent errors. Missing relevant errors yield null intervals. Missing correlations are zero. Reservoir and decay constants are fixed model assumptions.".into()),
        ("domain", "Crustal model ages are intersections with assumed reservoirs. Null ages indicate absent or inadmissible intersections.".into()),
    ])))
}

pub(crate) fn publisher_spot(original: &Value, id: &str) -> Option<Value> {
    if !id.starts_with("isotopes_hf_all.") {
        return None;
    }
    let properties = original.get("source_feature")?.get("properties")?;
    let age = properties.get("HF_NORMALISED_AGE_MA")?.number()?;
    let hf = properties.get("HF176_HF177")?.number()?;
    let lu = properties.get("LU176_HF177")?.number()?;
    let basis = properties
        .get("HF_RATIO_REPORTED_CONFIDENCE_LEVEL")
        .and_then(Value::text)
        .map(str::trim)
        .unwrap_or("");
    let factor = match basis.to_ascii_lowercase().as_str() {
        "1 standard deviation" | "1 standard error" | "1 sd" | "1 se" | "1 sigma" => Some(2.0),
        "2 standard deviation"
        | "2 standard deviations"
        | "2 standard error"
        | "2 standard errors"
        | "2 sd"
        | "2 se"
        | "2 sigma" => Some(1.0),
        _ => None,
    };
    let error = |key| {
        properties
            .get(key)
            .and_then(Value::number)
            .zip(factor)
            .map_or(Value::Null, |(n, scale)| (n * scale).into())
    };
    Some(Value::object([
        ("id", id.into()),
        (
            "sample_id",
            original.get("sample_id").cloned().unwrap_or(Value::Null),
        ),
        ("age_ma", age.into()),
        (
            "age_2sigma_ma",
            properties
                .get("HF_NORMALISED_AGE_MA_UNCERTAINTY_2STDEV")
                .and_then(Value::number)
                .map_or(Value::Null, Value::from),
        ),
        ("hf176_hf177", hf.into()),
        ("lu176_hf177", lu.into()),
        ("hf_2sigma", error("HF176_HF177_UNCERTAINTY")),
        ("lu_2sigma", error("LU176_HF177_UNCERTAINTY")),
        ("reported_ratio_error_basis", basis.into()),
        (
            "reported_hf_uncertainty",
            properties
                .get("HF176_HF177_UNCERTAINTY")
                .cloned()
                .unwrap_or(Value::Null),
        ),
        (
            "reported_lu_uncertainty",
            properties
                .get("LU176_HF177_UNCERTAINTY")
                .cloned()
                .unwrap_or(Value::Null),
        ),
        (
            "citation",
            properties
                .get("HF_PUBLICATION_LINKS")
                .cloned()
                .unwrap_or(Value::Null),
        ),
        (
            "lithology",
            properties.get("LITHOLOGY").cloned().unwrap_or(Value::Null),
        ),
        (
            "source_sha256",
            sha256_hex(original.encode().as_bytes()).into(),
        ),
    ]))
}

fn luhf_pack_request(pack: &Pack, layer_id: &str) -> Result<Value, String> {
    let layer = pack.layer(layer_id)?;
    let Dataset::Vector(vector) = layer.dataset()? else {
        return Err("Choose an imported Geoscience Australia point layer.".into());
    };
    let mut measurements = Vec::new();
    let mut excluded = Vec::new();
    for item in &vector.features {
        let record = vector.properties(item);
        let original = field(field(&record, "attributes")?, "original")?;
        let id = original
            .get("analysis_id")
            .and_then(Value::text)
            .unwrap_or("");
        if !id.starts_with("isotopes_hf_all.") {
            return Err("Choose an imported au-luhf-spot layer with individual analyses.".into());
        }
        if let Some(spot) = publisher_spot(original, id) {
            measurements.push(spot);
        } else {
            excluded.push(Value::object([
                ("id", id.into()),
                ("feature_id", f64::from(item.id).into()),
                (
                    "reason",
                    "age or a required measured ratio was unreported".into(),
                ),
            ]));
        }
    }
    Ok(Value::object([
        ("source", pin(pack, layer)?),
        ("measurements", Value::Array(measurements)),
        ("excluded", Value::Array(excluded)),
    ]))
}

pub(crate) fn luhf_pack(pack: &Pack, layer_id: &str) -> Result<Value, String> {
    luhf(&luhf_pack_request(pack, layer_id)?)
}

pub(crate) fn luhf_csv(text: &str, name: &str) -> Result<Value, String> {
    let rows = crate::data::csv_rows(text)?;
    let (headers, data) = rows
        .split_first()
        .ok_or("Supply a header and Lu–Hf observations.")?;
    let allowed = [
        "id",
        "age_ma",
        "hf176_hf177",
        "lu176_hf177",
        "hf_2sigma",
        "lu_2sigma",
        "age_2sigma_ma",
        "rho_hf_lu",
        "rho_hf_age",
        "rho_lu_age",
    ];
    let mut unique = BTreeSet::new();
    for header in headers {
        if !allowed.contains(&header.as_str()) || !unique.insert(header) {
            return Err(format!("Unknown or repeated Lu–Hf CSV column {header}."));
        }
    }
    let measurements = data
        .iter()
        .enumerate()
        .map(|(i, row)| {
            if headers.len() != row.len() {
                return Err(format!(
                    "Lu–Hf CSV row {} has the wrong number of columns.",
                    i + 2
                ));
            }
            let fields = headers
                .iter()
                .zip(row)
                .filter(|(_, value)| !value.trim().is_empty())
                .map(|(key, raw)| {
                    let value = raw.trim();
                    let parsed = if key == "id" {
                        value.into()
                    } else {
                        value
                            .parse::<f64>()
                            .ok()
                            .filter(|n| n.is_finite())
                            .map(Value::from)
                            .ok_or_else(|| format!("Invalid {key} value at CSV row {}.", i + 2))?
                    };
                    Ok((key.as_str(), parsed))
                })
                .collect::<Result<Vec<_>, String>>()?;
            Ok(Value::object(fields))
        })
        .collect::<Result<Vec<_>, String>>()?;
    luhf(&Value::object([
        (
            "source",
            Value::object([
                ("file", name.into()),
                ("sha256", sha256_hex(text.as_bytes()).into()),
            ]),
        ),
        ("measurements", Value::Array(measurements)),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{experiment::number, json};

    #[test]
    fn isotope_ages_match_independent_hand_calculation() {
        let request = json::parse(
            r#"{"source":"Synthetic control","measurements":[
          {"id":"L1","age_ma":1000,"age_2sigma_ma":20,"hf176_hf177":0.2825,"lu176_hf177":0.0012,
           "hf_2sigma":0.000018,"lu_2sigma":0.00009}]}"#,
        )
        .unwrap();
        let output = luhf(&request).unwrap();
        let spots = list(
            output.get("result").unwrap().get("spots").unwrap(),
            "spots",
            1,
            1,
        )
        .unwrap();
        for (key, expected) in [
            ("initial_hf176_hf177", 0.28247738555100593),
            ("epsilon_hf_t", 11.539537515434795),
            ("t_dm_ma", 1069.1345775328768),
            ("t_dm_crust_ma", 1109.8644599371896),
        ] {
            assert!((number(&spots[0], key).unwrap() - expected).abs() < 1e-10);
        }
        assert!(number(&spots[0], "epsilon_hf_t_2sigma").unwrap() > 0.6);
    }
}

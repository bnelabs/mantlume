//! Quantitative age and isotope calculations on explicit, replayable inputs.

mod concordia;
mod luhf;
mod provenance;
mod weighted;

use crate::experiment::{field, fields, label, list, number};
use crate::json::Value;
use crate::packs::{Layer, Pack, sha256_hex};
use crate::timescale;
use std::collections::BTreeSet;

pub(crate) use concordia::{YorkDetails, YorkPoint, concordia, york_detailed};
pub(crate) use luhf::{luhf, luhf_csv, luhf_pack, publisher_spot};
pub(crate) use provenance::compare;
pub(crate) use weighted::weighted;

pub(crate) const SUMMARY: &str = "geochronology-weighted-mean/v1";
pub(crate) const COMPARE: &str = "geochronology-kde-provenance/v1";
pub(crate) const CONCORDIA: &str = "geochronology-concordia/v1";
pub(crate) const LUHF: &str = "geochronology-luhf-evolution/v1";

const MAX_AGES: usize = 50_000;

pub(crate) fn bounded(input: &Value, key: &str, low: f64, high: f64) -> Result<f64, String> {
    let n = number(input, key)?;
    (low..=high)
        .contains(&n)
        .then_some(n)
        .ok_or_else(|| format!("Use {key} between {low} and {high}."))
}

pub(crate) fn unsigned(input: &Value, key: &str, low: usize, high: usize) -> Result<usize, String> {
    input
        .get(key)
        .and_then(Value::u64)
        .and_then(|n| usize::try_from(n).ok())
        .filter(|n| (low..=high).contains(n))
        .ok_or_else(|| format!("Use a whole-number {key} between {low} and {high}."))
}

fn ages(value: &Value, maximum: usize) -> Result<Vec<Age>, String> {
    let mut ids = BTreeSet::new();
    list(value, "dated observations", 1, maximum)?
        .iter()
        .map(|row| {
            let id = label(row, "id")?;
            if !ids.insert(id) {
                return Err(format!("Duplicate age identifier {id}."));
            }
            let uncertainty = match row.get("uncertainty_2sigma_ma") {
                None | Some(Value::Null) => None,
                Some(_) => Some(bounded(
                    row,
                    "uncertainty_2sigma_ma",
                    0.0,
                    timescale::chart().oldest_ma,
                )?),
            };
            Ok(Age {
                value: bounded(row, "age_ma", 0.0, timescale::chart().oldest_ma)?,
                uncertainty,
            })
        })
        .collect()
}

#[derive(Clone, Copy)]
struct Age {
    value: f64,
    uncertainty: Option<f64>,
}

fn pin(pack: &Pack, layer: &Layer) -> Result<Value, String> {
    Ok(Value::object([
        ("pack_id", pack.id.as_str().into()),
        ("pack_version", pack.version.as_str().into()),
        ("manifest_sha256", pack.manifest_sha256().into()),
        ("layer_id", layer.id.as_str().into()),
        ("layer_sha256", layer.digest()?.into()),
        ("source", layer.source.as_str().into()),
        ("source_url", layer.source_url.as_str().into()),
        ("source_crs", layer.source_crs.as_str().into()),
    ]))
}

pub(crate) fn summary(pack: &Pack, layer_id: &str, filter: &Value) -> Result<Value, String> {
    fields(
        filter,
        "age filter",
        &[
            "sample_id",
            "method",
            "material",
            "minimum_age_ma",
            "maximum_age_ma",
            "outlier_method",
        ],
    )?;
    let sample = filter
        .get("sample_id")
        .map(|_| label(filter, "sample_id"))
        .transpose()?;
    let method = filter
        .get("method")
        .map(|_| label(filter, "method"))
        .transpose()?;
    let material = filter
        .get("material")
        .map(|_| label(filter, "material"))
        .transpose()?;
    let oldest = timescale::chart().oldest_ma;
    let minimum = filter
        .get("minimum_age_ma")
        .map(|_| bounded(filter, "minimum_age_ma", 0.0, oldest))
        .transpose()?
        .unwrap_or(0.0);
    let maximum = filter
        .get("maximum_age_ma")
        .map(|_| bounded(filter, "maximum_age_ma", minimum, oldest))
        .transpose()?
        .unwrap_or(oldest);
    let layer = pack.layer(layer_id)?;
    let mut rows = Vec::new();
    for age in layer.dated_samples()? {
        if sample.is_some_and(|key| age.sample_id != key)
            || method.is_some_and(|name| !age.method.eq_ignore_ascii_case(name))
            || material.is_some_and(|name| !age.material.eq_ignore_ascii_case(name))
            || !(minimum..=maximum).contains(&age.age_ma)
        {
            continue;
        }
        if rows.len() == MAX_AGES {
            return Err("Limit the selection to 50,000 dated measurements.".into());
        }
        rows.push(Value::object([
            ("id", age.feature_id.to_string().into()),
            ("feature_id", f64::from(age.feature_id).into()),
            ("sample_id", age.sample_id.as_str().into()),
            (
                "analysis_id",
                age.analysis_id.as_deref().map_or(Value::Null, Value::from),
            ),
            ("method", age.method.as_str().into()),
            ("material", age.material.as_str().into()),
            ("age_ma", age.age_ma.into()),
            (
                "uncertainty_2sigma_ma",
                age.error_ma.map_or(Value::Null, Value::from),
            ),
            ("latitude", age.site.lat.into()),
            ("longitude", age.site.lon.into()),
            (
                "citation",
                age.citation.as_deref().map_or(Value::Null, Value::from),
            ),
        ]));
    }
    let mut input = vec![
        ("source", pin(pack, layer)?),
        ("filter", filter.clone()),
        ("measurements", Value::Array(rows)),
    ];
    if let Some(method) = filter.get("outlier_method") {
        input.push(("outlier_method", method.clone()));
    }
    weighted(&Value::object(input))
}

fn receipt(model: &str, request: &Value, result: Value) -> Value {
    Value::object([
        ("format", model.into()),
        ("model", model.into()),
        ("app_version", env!("CARGO_PKG_VERSION").into()),
        (
            "request_sha256",
            sha256_hex(request.encode().as_bytes()).into(),
        ),
        ("request", request.clone()),
        ("result", result),
    ])
}

pub(crate) fn replay(report: &Value) -> Result<Value, String> {
    let request = field(report, "request")?;
    let recalculated = match label(report, "format")? {
        SUMMARY => weighted(request)?,
        COMPARE => compare(request)?,
        CONCORDIA => concordia(request)?,
        LUHF => luhf(request)?,
        _ => return Err("Choose a versioned geochronology result.".into()),
    };
    for key in ["format", "model", "request_sha256", "result"] {
        if recalculated.get(key) != report.get(key) {
            return Err(format!(
                "Geochronology evidence differs from replay at {key}."
            ));
        }
    }
    Ok(recalculated)
}

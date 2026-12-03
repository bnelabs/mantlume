//! Quantitative checks against pinned Study observations.

use super::{
    Age, LEGACY_OBSERVATIONS, OBSERVATIONS, OBSERVATIONS_V1, difference, digest,
    replay_observations, rows, text,
};
use crate::experiment::{field, fields, label, list, number};
use crate::geochronology;
use crate::json::Value;
use crate::packs::Pack;

pub(super) const FORMAT: &str = "palikoi-study-analysis/1";

pub(crate) fn analyze(
    observations: &Value,
    assumptions: &Value,
    installed: &[&Pack],
) -> Result<Value, String> {
    let edition = label(observations, "format")?;
    if !matches!(
        edition,
        OBSERVATIONS | OBSERVATIONS_V1 | LEGACY_OBSERVATIONS
    ) {
        return Err(format!("Supply a pinned {OBSERVATIONS} report."));
    }
    let verified = replay_observations(observations, installed, edition)?;
    let (model, result) = match label(assumptions, "analysis")? {
        "stratigraphic-correlation" => (
            "three-source-age-interval-intersection/v1",
            correlate(&verified, assumptions)?,
        ),
        "conductive-profile" => (
            "steady-uniform-conductive-profile/v1",
            conductive(&verified, assumptions)?,
        ),
        "geochronology-summary" => (
            geochronology::SUMMARY,
            dated(&verified, assumptions, false)?,
        ),
        "luhf-evolution" => (geochronology::LUHF, dated(&verified, assumptions, true)?),
        _ => return Err("Choose stratigraphic-correlation, conductive-profile, geochronology-summary or luhf-evolution.".into()),
    };
    Ok(Value::object([
        ("format", FORMAT.into()),
        ("model", model.into()),
        ("observations_sha256", digest(&verified).into()),
        ("observations", verified),
        ("assumptions", assumptions.clone()),
        ("result", result),
    ]))
}

fn dated(observations: &Value, assumptions: &Value, luhf: bool) -> Result<Value, String> {
    let options: &[&str] = if luhf {
        &["crust_lu_hf", "crust_lu_hf_2sigma"]
    } else {
        &["outlier_method"]
    };
    let mut keys = vec![
        "analysis",
        "source",
        "pack_id",
        "version",
        "layer_id",
        "sample_id",
    ];
    keys.extend(options);
    fields(assumptions, "dated Study observations", &keys)?;
    label(assumptions, "source")?;
    let pack_id = label(assumptions, "pack_id")?;
    let version = label(assumptions, "version")?;
    let layer_id = label(assumptions, "layer_id")?;
    let sample = assumptions
        .get("sample_id")
        .map(|_| label(assumptions, "sample_id"))
        .transpose()?;
    let mut layers = rows(observations, "layers").iter().filter_map(|layer| {
        let source = layer.get("source")?;
        (text(source, "pack") == Some(pack_id)
            && text(source, "version") == Some(version)
            && text(source.get("layer")?, "id") == Some(layer_id))
        .then_some((layer, source))
    });
    let (layer, source) = layers
        .next()
        .filter(|_| layers.next().is_none())
        .ok_or("Choose a unique pinned pack edition and layer in the observation report.")?;
    let metadata = field(source, "layer")?;
    let valid = if luhf {
        text(metadata, "source_product")
            .is_some_and(|product| product.starts_with("isotopes_hf_all · SHA-256 "))
    } else {
        matches!(
            text(metadata, "record_schema"),
            Some("mantlume-geochronology/1" | "mantlume-geochronology/2")
        )
    };
    if !valid {
        return Err("Choose a geochronology point layer from the observation report.".into());
    }
    let mut measurements = Vec::new();
    let mut excluded = Vec::new();
    for observed in rows(layer, "records") {
        let original = field(field(field(observed, "record")?, "attributes")?, "original")?;
        if sample.is_some_and(|id| text(original, "sample_id") != Some(id)) {
            continue;
        }
        let id = text(original, "analysis_id");
        let feature_id = field(observed, "feature_id")?;
        if luhf {
            let id = id
                .filter(|id| id.starts_with("isotopes_hf_all."))
                .ok_or("Choose a Geoscience Australia Lu–Hf spot layer.")?;
            if let Some(spot) = geochronology::publisher_spot(original, id) {
                measurements.push(spot);
            } else {
                excluded.push(Value::object([
                    ("id", id.into()),
                    ("feature_id", feature_id.clone()),
                    (
                        "reason",
                        "age or a required measured ratio was unreported".into(),
                    ),
                ]));
            }
        } else {
            measurements.push(Value::object([
                ("id", feature_id.encode().into()),
                ("analysis_id", id.map_or(Value::Null, Value::from)),
                ("age_ma", field(original, "age_ma")?.clone()),
                (
                    "uncertainty_2sigma_ma",
                    original
                        .get("uncertainty_2sigma_ma")
                        .cloned()
                        .unwrap_or(Value::Null),
                ),
                ("sample_id", field(original, "sample_id")?.clone()),
                ("location", field(observed, "location")?.clone()),
            ]));
        }
    }
    let mut request = vec![
        ("source", source.clone()),
        ("measurements", Value::Array(measurements)),
    ];
    for &option in options {
        if let Some(value) = assumptions.get(option) {
            request.push((option, value.clone()));
        }
    }
    if luhf {
        request.push(("excluded", Value::Array(excluded)));
        geochronology::luhf(&Value::object(request))
    } else {
        geochronology::weighted(&Value::object(request))
    }
}

pub(super) fn replay(saved: &Value, installed: &[&Pack]) -> Result<Value, String> {
    let result = analyze(
        field(saved, "observations")?,
        field(saved, "assumptions")?,
        installed,
    )?;
    if let Some(path) = difference(Some(saved), Some(&result), 0.0) {
        return Err(format!("Study analysis differs from replay at {path}."));
    }
    Ok(result)
}

fn correlate(observations: &Value, assumptions: &Value) -> Result<Value, String> {
    fields(
        assumptions,
        "stratigraphic correlation",
        &[
            "analysis",
            "collection_id",
            "polygon_id",
            "horizon_age_ma",
            "source",
        ],
    )?;
    label(assumptions, "source")?;
    let collection_id = label(assumptions, "collection_id")?;
    let polygon_id = label(assumptions, "polygon_id")?;
    let horizon = field(assumptions, "horizon_age_ma")?;
    fields(horizon, "horizon age interval", &["older_ma", "younger_ma"])?;
    let horizon = Age::read(horizon)
        .ok_or("Provide a valid older_ma and younger_ma interval for the candidate horizon.")?;
    let mut records = rows(observations, "interpretation")
        .iter()
        .filter(|match_| {
            text(match_, "collection_id") == Some(collection_id)
                && text(match_, "polygon_id") == Some(polygon_id)
        });
    let record = records.next().filter(|_| records.next().is_none()).ok_or(
        "The selected collection and containing polygon need one uniquely pinned comparison at this site.",
    )?;
    let collection = record
        .get("collection_age_ma")
        .and_then(Age::read)
        .ok_or("Missing collection age interval.")?;
    let mapped = record
        .get("map_age_ma")
        .and_then(Age::read)
        .ok_or("Missing mapped age interval.")?;
    let overlap = collection
        .intersect(mapped)
        .and_then(|age| age.intersect(horizon));
    Ok(Value::object([
        ("source_comparison", record.clone()),
        ("candidate_horizon_age_ma", horizon.json()),
        ("overlap_ma", overlap.map_or(Value::Null, Age::json)),
        ("overlap_span_ma", overlap.map_or(0.0, |age| age.older - age.younger).into()),
        ("status", if overlap.is_some() { "age-compatible" } else { "age-mismatch" }.into()),
        ("scope", "The result screens age compatibility. A bed assignment requires measured stratigraphy and collection precision.".into()),
    ]))
}

fn conductive(observations: &Value, assumptions: &Value) -> Result<Value, String> {
    fields(
        assumptions,
        "conductive profile",
        &[
            "analysis",
            "record_id",
            "conductivity_w_m_k",
            "surface_temperature_c",
            "depths_m",
            "source",
        ],
    )?;
    label(assumptions, "source")?;
    let id = label(assumptions, "record_id")?;
    let conductivity = number(assumptions, "conductivity_w_m_k")?;
    if conductivity <= 0.0 {
        return Err("Thermal conductivity must be positive in W/(m·K).".into());
    }
    let surface = number(assumptions, "surface_temperature_c")?;
    let mut records = rows(observations, "layers").iter().flat_map(|layer| {
        rows(layer, "records")
            .iter()
            .filter(|record| {
                text(record, "id") == Some(id) && text(record, "kind") == Some("heat-flow")
            })
            .map(move |record| (layer, record))
    });
    let (layer, record) = records
        .next()
        .filter(|_| records.next().is_none())
        .ok_or("Choose one uniquely pinned present-day heat-flow record in this report.")?;
    let flux = field(record, "canonical_heat_flux")?;
    let gradient = number(flux, "value")? / conductivity;
    let uncertainty = flux
        .get("uncertainty_as_reported")
        .and_then(Value::number)
        .map(|value| value / conductivity);
    let finite = |value: f64| {
        value
            .is_finite()
            .then_some(value)
            .ok_or("The conductive profile exceeds the supported numerical range.")
    };
    let gradient_k_per_km = finite(1000.0 * gradient)?;
    let gradient_uncertainty_k_per_km = uncertainty
        .map(|value| finite(1000.0 * value))
        .transpose()?
        .map_or(Value::Null, Value::from);
    let mut profile = Vec::new();
    let mut previous = None;
    for sample in list(field(assumptions, "depths_m")?, "depths in metres", 1, 512)? {
        let depth = sample
            .number()
            .filter(|depth| {
                depth.is_finite() && *depth >= 0.0 && previous.is_none_or(|prior| *depth > prior)
            })
            .ok_or("Use increasing, nonnegative depths in metres.")?;
        let temperature = finite(surface + depth * gradient)?;
        let spread = uncertainty.map(|value| finite(depth * value)).transpose()?;
        profile.push(Value::object([
            ("depth_m", depth.into()),
            ("temperature_c", temperature.into()),
            (
                "flux_uncertainty_temperature_c",
                spread.map_or(Value::Null, Value::from),
            ),
        ]));
        previous = Some(depth);
    }
    Ok(Value::object([
        ("record_source", field(layer, "source")?.clone()),
        ("observed_flux", record.clone()),
        ("gradient_k_per_km", gradient_k_per_km.into()),
        ("flux_uncertainty_gradient_k_per_km", gradient_uncertainty_k_per_km),
        ("profile", Value::Array(profile)),
        ("scope", "This steady one-dimensional scenario assumes uniform conductivity, zero internal heating and depths measured downward from the assumed surface. Uncertainty propagates the reported flux uncertainty alone.".into()),
    ]))
}

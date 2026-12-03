//! Fit one uniform basal-temperature offset to pinned present-day heat flow.

use super::Grid;
use crate::{
    experiment::{field, fields, label, list, number},
    json::Value,
    packs::Pack,
    project::study,
    research::{bounded, count},
};

struct Station {
    id: String,
    column: usize,
    flux: f64,
    uncertainty: Option<f64>,
    baseline: f64,
    source: Value,
    measured: Value,
    registration: String,
}

pub(super) struct Fit {
    pub(super) offset_c: f64,
    unconstrained_c: f64,
    weighting: &'static str,
    observation_sha256: String,
    stations: Vec<Station>,
}

impl Fit {
    pub(super) fn receipt(self, final_flow: &[f64]) -> Value {
        let rows = self
            .stations
            .into_iter()
            .map(|station| {
                let predicted = final_flow[station.column];
                Value::object([
                    ("record_id", station.id.into()),
                    ("column", ((station.column + 1) as f64).into()),
                    ("station_registration", station.registration.into()),
                    ("source_pin", station.source),
                    ("publisher_record", station.measured),
                    ("observed_w_m2", station.flux.into()),
                    (
                        "reported_uncertainty_w_m2",
                        station.uncertainty.map_or(Value::Null, Value::from),
                    ),
                    ("baseline_w_m2", station.baseline.into()),
                    ("fitted_w_m2", predicted.into()),
                    (
                        "model_minus_observation_w_m2",
                        (predicted - station.flux).into(),
                    ),
                ])
            })
            .collect();
        Value::object([
            (
                "method",
                "linear-response-basal-temperature-offset/v1".into(),
            ),
            ("observation_sha256", self.observation_sha256.into()),
            ("basal_temperature_offset_c", self.offset_c.into()),
            (
                "unconstrained_temperature_offset_c",
                self.unconstrained_c.into(),
            ),
            (
                "at_bound",
                Value::Bool(self.offset_c != self.unconstrained_c),
            ),
            ("weighting", self.weighting.into()),
            ("comparisons", Value::Array(rows)),
        ])
    }
}

pub(super) fn fit(
    input: &Value,
    grid: &Grid,
    baseline: &[f64],
    packs: &[&Pack],
) -> Result<Fit, String> {
    fields(
        input,
        "heat-flow calibration",
        &[
            "observations",
            "stations",
            "minimum_offset_c",
            "maximum_offset_c",
        ],
    )?;
    let low = bounded(input, "minimum_offset_c", -2000.0, 2000.0)?;
    let high = bounded(input, "maximum_offset_c", -2000.0, 2000.0)?;
    if low > high
        || grid
            .base
            .iter()
            .any(|temperature| temperature + low < -273.15 || temperature + high > 5000.0)
    {
        return Err(
            "Use ordered heat-flow calibration bounds within the model temperatures.".into(),
        );
    }
    let report = study::replay(field(input, "observations")?, packs)?;
    let layers = list(field(&report, "layers")?, "observed source layers", 1, 1024)?;
    let original = grid.surface_flux(baseline);
    let mut trial = grid.clone();
    for temperature in &mut trial.base {
        *temperature += 1.0;
    }
    let (solved, _, _) = trial.solve()?;
    let shifted = trial.surface_flux(&solved);
    let responses: Vec<_> = original
        .iter()
        .zip(shifted)
        .map(|(base, perturbed)| perturbed - base)
        .collect();
    let mut seen = std::collections::BTreeSet::new();
    let mut stations = Vec::new();
    for request in list(
        field(input, "stations")?,
        "registered heat-flow stations",
        1,
        grid.nx,
    )? {
        fields(
            request,
            "heat-flow station",
            &["record_id", "column", "registration_source"],
        )?;
        let id = label(request, "record_id")?;
        if !seen.insert(id) {
            return Err("Register each measured heat-flow record once.".into());
        }
        let column = count(request, "column", 1, grid.nx)? - 1;
        let mut matches = layers.iter().flat_map(|layer| {
            study::rows(layer, "records")
                .iter()
                .filter_map(move |record| {
                    (study::text(record, "kind") == Some("heat-flow")
                        && study::text(record, "id") == Some(id))
                    .then_some((layer, record))
                })
        });
        let (layer, record) = matches
            .next()
            .ok_or_else(|| format!("No pinned heat-flow observation {id}."))?;
        if matches.next().is_some() {
            return Err(format!("Heat-flow observation {id} is ambiguous."));
        }
        let flux = field(record, "canonical_heat_flux")?;
        stations.push(Station {
            id: id.into(),
            column,
            flux: number(flux, "value")?,
            uncertainty: flux
                .get("uncertainty_as_reported")
                .and_then(Value::number)
                .filter(|width| *width > 0.0),
            baseline: original[column],
            source: field(layer, "source")?.clone(),
            measured: record.clone(),
            registration: label(request, "registration_source")?.into(),
        });
    }
    let uncertainty_weighted = stations.iter().all(|station| station.uncertainty.is_some());
    let mut numerator = 0.0;
    let mut denominator = 0.0;
    for station in &stations {
        let weight = if uncertainty_weighted {
            1.0 / station.uncertainty.unwrap_or(1.0).powi(2)
        } else {
            1.0
        };
        let response = responses[station.column];
        numerator += weight * response * (station.flux - station.baseline);
        denominator += weight * response * response;
    }
    if denominator <= 1e-24 || !denominator.is_finite() || !numerator.is_finite() {
        return Err(
            "The registered heat-flow stations do not resolve a basal-temperature offset.".into(),
        );
    }
    let offset = numerator / denominator;
    Ok(Fit {
        offset_c: offset.clamp(low, high),
        unconstrained_c: offset,
        observation_sha256: study::digest(&report),
        stations,
        weighting: if uncertainty_weighted {
            "inverse squared reported heat-flow uncertainty"
        } else {
            "equal weights with incomplete reported uncertainties"
        },
    })
}

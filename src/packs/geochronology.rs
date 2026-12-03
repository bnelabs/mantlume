use super::{Dataset, Kind};
use crate::data::Body;
use crate::experiment::{Coordinate, field, label, number};
use crate::json::Value;
use crate::timescale;

pub(super) const FORMAT: &str = "mantlume-geochronology/1";
pub(super) const EXCHANGE_FORMAT: &str = "mantlume-geochronology/2";

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) struct DatedSample {
    pub(crate) feature_id: u32,
    pub(crate) site: Coordinate,
    pub(crate) sample_id: String,
    pub(crate) analysis_id: Option<String>,
    pub(crate) method: String,
    pub(crate) material: String,
    pub(crate) age_ma: f64,
    pub(crate) error_ma: Option<f64>,
    pub(crate) citation: Option<String>,
    display_decimals: Option<usize>,
}

impl DatedSample {
    #[cfg(target_os = "macos")]
    pub(crate) fn caption(&self) -> String {
        self.analysis_id.as_ref().map_or_else(
            || self.sample_id.clone(),
            |analysis| format!("{} · {}", self.sample_id, analysis),
        )
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn age_label(&self) -> String {
        let display = |value: f64| {
            self.display_decimals
                .map_or_else(|| value.to_string(), |places| format!("{value:.places$}"))
        };
        self.error_ma.map_or_else(
            || format!("{} Ma", display(self.age_ma)),
            |error| format!("{} ± {} Ma (2σ)", display(self.age_ma), display(error)),
        )
    }
}

fn sample(
    feature_id: u32,
    site: Coordinate,
    original: &Value,
    require_uncertainty: bool,
) -> Result<DatedSample, String> {
    let age_ma = number(original, "age_ma")?;
    let error_ma = if require_uncertainty || original.get("uncertainty_2sigma_ma").is_some() {
        Some(number(original, "uncertainty_2sigma_ma")?)
    } else {
        None
    };
    let oldest = timescale::chart().oldest_ma;
    if !(0.0..=oldest).contains(&age_ma)
        || error_ma.is_some_and(|error| !(0.0..=oldest).contains(&error))
    {
        return Err(format!(
            "Age and 2σ uncertainty must be between 0 and {oldest} Ma."
        ));
    }
    let display_decimals = original
        .get("display_age_decimals")
        .and_then(Value::number)
        .filter(|places| places.fract() == 0.0 && (0.0..=6.0).contains(places))
        .map(|places| places as usize);
    Ok(DatedSample {
        feature_id,
        site,
        sample_id: label(original, "sample_id")?.into(),
        analysis_id: original
            .get("analysis_id")
            .or_else(|| original.get("source_fields")?.get("analysis_id"))
            .and_then(Value::text)
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_owned),
        method: label(original, "method")?.into(),
        material: label(original, "material")?.into(),
        age_ma,
        error_ma,
        citation: original
            .get("citation")
            .and_then(Value::text)
            .map(str::to_owned),
        display_decimals,
    })
}

pub(super) fn read(
    body: Body,
    dataset: &Dataset,
    schema: &str,
) -> Result<Vec<DatedSample>, String> {
    let Dataset::Vector(vector) = dataset else {
        return Err("Geochronology records require Earth point geometry.".into());
    };
    if body != Body::Earth || vector.kind != Kind::Points {
        return Err("Geochronology records require Earth point geometry.".into());
    }
    vector
        .features
        .iter()
        .map(|feature| {
            let read = || {
                let [point] = feature.parts.as_slice() else {
                    return Err("Use one specimen point per feature.".into());
                };
                if point.count != 1 {
                    return Err("Use one specimen point per feature.".into());
                }
                let (lon, lat) = vector
                    .coordinates(point)
                    .next()
                    .ok_or("The specimen point has no coordinates.")?;
                let record = vector.properties(feature);
                sample(
                    feature.id,
                    Coordinate { lat, lon },
                    field(field(&record, "attributes")?, "original")?,
                    schema == FORMAT,
                )
            };
            read().map_err(|error| format!("Source feature {}: {error}", feature.id))
        })
        .collect()
}

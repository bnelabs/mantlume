pub(crate) mod dislocation;
pub(crate) mod geodesy;
pub(crate) mod mapped_fault;
pub(crate) mod strength;

use crate::{
    experiment::{field, fields, label, list},
    geometry::Vec3,
    json::Value,
    numerics::{exp, exp_m1, ln},
    packs::Pack,
    research::{bounded, receipt},
    uq::quantile,
};

pub(crate) const CATALOG: &str = "palikoi-seismic-catalog-statistics/1";
pub(crate) const FAULT: &str = "palikoi-fault-stress/1";
const COMCAT: &str = "bundled-comcat-2025";
const COMCAT_URL: &str = "https://earthquake.usgs.gov/fdsnws/event/1/query?format=csv&starttime=2025-01-01&endtime=2026-01-01&minmagnitude=5&orderby=time-asc";

fn csv_events(csv: &str) -> Result<Value, String> {
    let rows = crate::data::csv_rows(csv.trim_start_matches('\u{feff}'))?;
    let mut rows = rows.iter();
    let header = rows.next().ok_or("Provide an earthquake CSV header.")?;
    let column = |name| header.iter().position(|x| x.trim() == name);
    let magnitude = column("magnitude").ok_or("The CSV needs a magnitude column.")?;
    let depth = column("depth_km");
    let id = column("event_id");
    let events = rows
        .enumerate()
        .map(|(i, row)| {
            if row.len() != header.len() {
                return Err(format!(
                    "Earthquake CSV row {} has the wrong number of fields.",
                    i + 2
                ));
            }
            let numeric = |column: usize| {
                row[column]
                    .trim()
                    .parse::<f64>()
                    .ok()
                    .filter(|x| x.is_finite())
                    .ok_or_else(|| {
                        format!(
                            "Invalid {} at earthquake CSV row {}.",
                            header[column],
                            i + 2
                        )
                    })
            };
            let mut fields = vec![("magnitude", numeric(magnitude)?.into())];
            if let Some(col) = depth.filter(|&n| !row[n].trim().is_empty()) {
                fields.push(("depth_km", numeric(col)?.into()));
            }
            if let Some(col) = id.filter(|&n| !row[n].trim().is_empty()) {
                fields.push(("event_id", row[col].trim().into()));
            }
            Ok(Value::object(fields))
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(Value::Array(events))
}

pub(crate) fn seismicity_csv(
    csv: &str,
    source: &str,
    magnitude_type: &str,
    bin_width: f64,
) -> Result<Value, String> {
    seismicity(&Value::object([
        ("source", source.into()),
        ("magnitude_type", magnitude_type.into()),
        ("bin_width", bin_width.into()),
        ("events", csv_events(csv)?),
        (
            "csv_sha256",
            crate::packs::sha256_hex(csv.as_bytes()).into(),
        ),
    ]))
}

fn b_fit(events: &[f64], center: f64, width: f64) -> Option<(f64, f64)> {
    let tail = &events[events.partition_point(|value| *value + 1e-10 < center - width * 0.5)..];
    let n = tail.len();
    if n < 25 {
        return None;
    }
    let average = tail.iter().sum::<f64>() / n as f64;
    let offset = average - center + width * 0.5;
    if offset < width * 1e-6 {
        return None;
    }
    let b = std::f64::consts::LOG10_E / offset;
    let variance = tail.iter().map(|x| (x - average).powi(2)).sum::<f64>() / (n - 1) as f64;
    Some((
        b,
        std::f64::consts::LN_10 * b * b * (variance / n as f64).sqrt(),
    ))
}

fn omori(input: &Value) -> Result<Value, String> {
    fields(
        input,
        "aftershock window",
        &["start_days", "end_days", "event_times_days"],
    )?;
    let start = bounded(input, "start_days", 0.0, 10000.0)?;
    let end = bounded(input, "end_days", start + 1e-6, 10000.0)?;
    let times: Vec<_> = list(
        field(input, "event_times_days")?,
        "aftershock times",
        15,
        20_000,
    )?
    .iter()
    .map(|v| {
        v.number()
            .filter(|t| (start..=end).contains(t))
            .ok_or("Use elapsed aftershock times within the fit window.")
    })
    .collect::<Result<_, _>>()?;
    let mut bounds = [[ln(1e-6), ln(end.max(1.0))], [0.1, 4.0]];
    let mut best = (f64::NEG_INFINITY, [0.0, 0.0], 0.0);
    for _ in 0..6 {
        let width = bounds.map(|range| (range[1] - range[0]) / 16.0);
        for i in 0..=16 {
            let lc = bounds[0][0] + f64::from(i) * width[0];
            let c = exp(lc);
            let log_t0 = ln(start + c);
            let dt = ln(end + c) - log_t0;
            let logs = times.iter().map(|&t| ln(t + c)).sum::<f64>();
            for j in 0..=16 {
                let p = bounds[1][0] + f64::from(j) * width[1];
                let alpha = 1.0 - p;
                let normalizer = if alpha == 0.0 {
                    dt
                } else {
                    exp(alpha * log_t0) * exp_m1(alpha * dt) / alpha
                };
                let ll = -p * logs - times.len() as f64 * ln(normalizer);
                if ll > best.0 {
                    best = (ll, [lc, p], times.len() as f64 / normalizer);
                }
            }
        }
        bounds = std::array::from_fn(|i| {
            [
                (best.1[i] - width[i]).max(bounds[i][0]),
                (best.1[i] + width[i]).min(bounds[i][1]),
            ]
        });
    }
    Ok(Value::object([
        ("c_days", exp(best.1[0]).into()),
        ("p", best.1[1].into()),
        ("k", best.2.into()),
        ("conditional_log_likelihood", best.0.into()),
        (
            "scope",
            "The input is an explicitly selected complete aftershock sequence and time window."
                .into(),
        ),
    ]))
}

pub(crate) fn seismicity(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "earthquake catalog",
        &[
            "source",
            "magnitude_type",
            "bin_width",
            "events",
            "aftershock_window",
            "catalog",
            "csv_sha256",
        ],
    )?;
    label(request, "source")?;
    let kind = label(request, "magnitude_type")?;
    let width = bounded(request, "bin_width", 0.01, 1.0)?;
    let source_data;
    let (catalog, table) = match request.get("catalog") {
        None => (Value::Null, field(request, "events")?),
        Some(v) if v.text() == Some(COMCAT) && request.get("events").is_none()
            && request.get("csv_sha256").is_none() && kind == "mixed-as-reported" =>
        {
            source_data = csv_events(crate::data::QUAKE_TABLE)?;
            (Value::object([
                ("id", COMCAT.into()),
                ("source_url", COMCAT_URL.into()),
                ("csv_sha256", crate::packs::sha256_hex(crate::data::QUAKE_TABLE.as_bytes()).into()),
                ("note", "Calendar 2025 events at M ≥ 5. The bundled snapshot retains reported magnitudes without original magnitude types.".into()),
            ]), &source_data)
        }
        _ => return Err("Choose either explicit events or bundled-comcat-2025 with magnitude_type mixed-as-reported.".into()),
    };
    let mut events = Vec::new();
    let mut depths = Vec::new();
    let mut histogram = std::collections::BTreeMap::<i32, usize>::new();
    for row in list(table, "earthquakes", 25, 100_000)? {
        fields(row, "earthquake", &["magnitude", "depth_km", "event_id"])?;
        let magnitude = bounded(row, "magnitude", -3.0, 10.0)?;
        *histogram
            .entry((magnitude / width).round() as i32)
            .or_default() += 1;
        events.push(magnitude);
        if row.get("depth_km").is_some() {
            depths.push(bounded(row, "depth_km", -15.0, 800.0)?);
        }
    }
    events.sort_by(f64::total_cmp);
    depths.sort_by(f64::total_cmp);
    let peak = histogram
        .iter()
        .max_by_key(|&(bin, count)| (*count, -*bin))
        .ok_or("Empty magnitude histogram.")?
        .0;
    let goodness = histogram
        .keys()
        .copied()
        .filter(|bin| bin >= peak)
        .find_map(|bin| {
            let (b, _) = b_fit(&events, f64::from(bin) * width, width)?;
            let mut expected_total = 0.0;
            let mut difference = 0.0;
            let total = events.len()
                - events.partition_point(|x| *x + 1e-10 < (f64::from(bin) - 0.5) * width);
            for edge in bin..=*histogram.last_key_value()?.0 {
                let observed = (events.len()
                    - events.partition_point(|x| *x + 1e-10 < (f64::from(edge) - 0.5) * width))
                    as f64;
                difference += (observed
                    - total as f64
                        * exp(-std::f64::consts::LN_10 * b * f64::from(edge - bin) * width))
                .abs();
                expected_total += observed;
            }
            (difference / expected_total <= 0.1).then_some(f64::from(bin) * width)
        });
    let mc = goodness.unwrap_or(f64::from(*peak) * width);
    let (b, uncertainty) = b_fit(&events, mc, width)
        .ok_or("No completeness threshold leaves 25 events with a usable magnitude spread.")?;
    let depth = |p| {
        if depths.is_empty() {
            Value::Null
        } else {
            quantile(&depths, p).into()
        }
    };
    let moment = if kind.eq_ignore_ascii_case("mw") {
        events
            .iter()
            .map(|&m| exp(std::f64::consts::LN_10 * (1.5 * m + 9.1)))
            .sum::<f64>()
            .into()
    } else {
        Value::Null
    };
    Ok(receipt(
        CATALOG,
        request,
        Value::object([
            ("maximum_curvature_mc", (f64::from(*peak) * width).into()),
            (
                "goodness_of_fit_90_mc",
                goodness.map_or(Value::Null, Value::from),
            ),
            ("fit_mc", mc.into()),
            ("event_count", (events.len() as f64).into()),
            ("depth_count", (depths.len() as f64).into()),
            ("catalog", catalog),
            ("aki_b_value", b.into()),
            ("shi_bolt_1sigma", uncertainty.into()),
            ("moment_release_nm", moment),
            ("depth_d90_km", depth(0.9)),
            ("depth_d95_km", depth(0.95)),
            (
                "aftershocks",
                request
                    .get("aftershock_window")
                    .map(omori)
                    .transpose()?
                    .unwrap_or(Value::Null),
            ),
        ]),
    ))
}

pub(crate) fn uses_mapped_fault(request: &Value) -> bool {
    matches!(request.get("faults"), Some(Value::Array(rows))
        if rows.iter().any(|row| row.get("mapped_trace").is_some()))
}

pub(crate) fn stress(request: &Value, installed: &[&Pack]) -> Result<Value, String> {
    fields(
        request,
        "fault stress",
        &["source", "tensor_enu_mpa", "pore_pressure_mpa", "faults"],
    )?;
    label(request, "source")?;
    let tensor = field(request, "tensor_enu_mpa")?;
    fields(
        tensor,
        "symmetric compressive stress tensor",
        &["ee", "nn", "uu", "en", "eu", "nu"],
    )?;
    let [ee, nn, uu, en, eu, nu] =
        ["ee", "nn", "uu", "en", "eu", "nu"].map(|key| bounded(tensor, key, -1e5, 1e5));
    let (ee, nn, uu, en, eu, nu) = (ee?, nn?, uu?, en?, eu?, nu?);
    let pressure = bounded(request, "pore_pressure_mpa", 0.0, 1e5)?;
    let center = (ee + nn + uu) / 3.0;
    let deviation = (((ee - center).powi(2)
        + (nn - center).powi(2)
        + (uu - center).powi(2)
        + 2.0 * (en * en + eu * eu + nu * nu))
        / 6.0)
        .sqrt();
    let (min, max) = if deviation == 0.0 {
        (center, center)
    } else {
        let a = Vec3(ee - center, en, eu) / deviation;
        let b = Vec3(en, nn - center, nu) / deviation;
        let c = Vec3(eu, nu, uu - center) / deviation;
        let angle = (0.5 * a.dot(b.cross(c))).clamp(-1.0, 1.0).acos() / 3.0;
        (
            center + 2.0 * deviation * (angle + std::f64::consts::TAU / 3.0).cos(),
            center + 2.0 * deviation * angle.cos(),
        )
    };
    let rows = list(field(request, "faults")?, "fault planes", 1, 10_000)?
        .iter()
        .map(|row| {
            fields(
                row,
                "fault plane",
                &["id", "strike_deg", "dip_deg", "mapped_trace"],
            )?;
            let mapped = row
                .get("mapped_trace")
                .map(|pin| {
                    if row.get("strike_deg").is_some() {
                        return Err("Use the mapped strike or enter an explicit strike.".into());
                    }
                    mapped_fault::strike(pin, installed)
                })
                .transpose()?;
            let strike = match &mapped {
                Some((strike, _)) => *strike,
                None => bounded(row, "strike_deg", 0.0, 360.0)?,
            }
            .to_radians();
            let dip = bounded(row, "dip_deg", 0.0, 90.0)?.to_radians();
            let norm = Vec3(
                strike.cos() * dip.sin(),
                -strike.sin() * dip.sin(),
                dip.cos(),
            );
            let traction = Vec3(
                Vec3(ee, en, eu).dot(norm),
                Vec3(en, nn, nu).dot(norm),
                Vec3(eu, nu, uu).dot(norm),
            );
            let total_normal = norm.dot(traction);
            let effective = total_normal - pressure;
            let tau = (traction - norm * total_normal).norm();
            let mut result = vec![
                ("id", label(row, "id")?.into()),
                ("normal_stress_mpa", total_normal.into()),
                ("effective_normal_stress_mpa", effective.into()),
                ("shear_stress_mpa", tau.into()),
                (
                    "slip_tendency",
                    if effective > 0.0 {
                        (tau / effective).into()
                    } else {
                        Value::Null
                    },
                ),
                (
                    "dilation_tendency",
                    if max > min {
                        ((max - total_normal) / (max - min)).clamp(0.0, 1.0).into()
                    } else {
                        Value::Null
                    },
                ),
            ];
            if let Some((_, evidence)) = mapped {
                result.push(("orientation", evidence));
            }
            Ok(Value::object(result))
        })
        .collect::<Result<_, String>>()?;
    Ok(receipt(FAULT,request,Value::object([
        ("faults",Value::Array(rows)),("minimum_principal_stress_mpa",min.into()),("maximum_principal_stress_mpa",max.into()),
        ("scope","Uniform symmetric ENU tensor, compression positive, right-hand-rule strike and dip.".into()),
    ])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn magnitude_fit_recovers_the_exponential_catalog_slope() {
        let bins = 0.1_f64;
        let threshold = 4.0_f64;
        let expected = 1.08_f64;
        let sample: Vec<_> = (0..50_000)
            .map(|i| {
                let percentile = (f64::from(i) + 0.5) / 50_000.0;
                let magnitude = threshold - bins * 0.5 - (1.0 - percentile).log10() / expected;
                (magnitude / bins).round() * bins
            })
            .collect();
        let (estimate, sigma) = b_fit(&sample, threshold, bins).unwrap();
        assert!((estimate - expected).abs() < 0.007);
        assert!(sigma > 0.0);
    }

    #[test]
    fn bundled_csv_preserves_depths_and_avoids_a_moment_claim_for_mixed_magnitudes() {
        let request = Value::object([
            ("catalog", COMCAT.into()),
            ("source", "USGS ComCat calendar 2025".into()),
            ("magnitude_type", "mixed-as-reported".into()),
            ("bin_width", 0.1.into()),
        ]);
        let report = seismicity(&request).unwrap();
        let result = field(&report, "result").unwrap();
        assert_eq!(field(result, "event_count").unwrap().number(), Some(2130.0));
        assert_eq!(field(result, "depth_count").unwrap().number(), Some(2130.0));
        assert_eq!(*field(result, "moment_release_nm").unwrap(), Value::Null);
        assert_eq!(
            label(field(result, "catalog").unwrap(), "csv_sha256").unwrap(),
            "e2b00c9782056cabf4496de00e6fdedb7b432cf1fcba7abe5e725eaad8c1bc9a"
        );
    }
}

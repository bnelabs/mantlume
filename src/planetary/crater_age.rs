//! Crater-count chronology from differential Poisson counts over a declared survey area.

use crate::{
    experiment::{field, fields, label, list},
    json::Value,
    numerics::{exp, exp_m1, ln},
    research::{bounded, receipt},
    science::bisect,
};

pub(crate) const FORMAT: &str = "palikoi-crater-size-frequency-age/1";
const NEUKUM: [f64; 11] = [
    -3.557528, 0.781027, 1.021521, -0.156012, -0.444058, 0.019977, 0.086850, -0.005874, -0.006809,
    0.000825, 0.0000554,
];

// Differential counts per log-root-two bin. Index 20 starts at 1 km.
const HARTMANN_DAUBAR: [f64; 40] = [
    1.10e5, 7.50e4, 4.50e4, 2.40e4, 1.10e4, 4.20e3, 1.60e3, 6.00e2, 1.90e2, 6.70e1, 2.40e1, 9.44,
    3.30, 1.22, 4.37e-1, 1.47e-1, 4.70e-2, 1.38e-2, 4.02e-3, 1.15e-3, 3.08e-4, 1.28e-4, 6.85e-5,
    3.67e-5, 1.98e-5, 1.06e-5, 5.68e-6, 3.04e-6, 1.62e-6, 8.71e-7, 4.67e-7, 2.40e-7, 1.12e-7,
    5.21e-8, 2.43e-8, 1.13e-8, 5.28e-9, 2.47e-9, 1.15e-9, 5.37e-10,
];
const MARS: &str = "mars-hartmann-daubar-michael-2013";
const MARS_SOURCE: &str = "https://doi.org/10.1111/maps.12807";
const MARS_TIME: &str = "https://doi.org/10.1016/j.icarus.2013.07.004";
const MARS_TABLE: &str = "https://github.com/ggmichael/craterstats/blob/b24a373e167a264d7845c856d1c6437e20586b85/src/craterstats/config/functions.txt";
const MARS_TABLE_SHA256: &str = "2fc7bcf526b508f010334516f40dfe52efd60f1f7d3d248b32e745839fbfe6dc";
const MARS_MINIMUM_KM: f64 = 1.0 / 1024.0;
const MARS_MAXIMUM_KM: f64 = 724.0773439350247;

fn hartmann_relative(diameter: f64, cumulative: &[f64; 40]) -> f64 {
    let index = (20.0 + 2.0 * ln(diameter) / std::f64::consts::LN_2).clamp(0.0, 39.0);
    let low = (index as usize).min(38);
    let fraction = index - low as f64;
    // Interpolate cumulative densities in log diameter and log density.
    let density = cumulative[low] * exp(fraction * ln(cumulative[low + 1] / cumulative[low]));
    density / cumulative[20]
}

fn n1(age: f64, [a, b, c]: [f64; 3]) -> f64 {
    a * exp_m1(b * age) + c * age
}
fn relative(d: f64, coefficients: &[f64]) -> f64 {
    let x = ln(d) / std::f64::consts::LN_10;
    exp(coefficients.iter().rev().fold(0.0, |v, c| v * x + c) * x * std::f64::consts::LN_10)
}

pub(crate) fn run(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "crater chronology",
        &["source", "area_km2", "chronology", "bins"],
    )?;
    label(request, "source")?;
    let area = bounded(request, "area_km2", 0.001, 2e8)?;
    let chronology = field(request, "chronology")?;
    let kind = label(chronology, "kind")?;
    let (coefficients, ages, known) = match kind {
        "moon-neukum-2001" => {
            fields(chronology, "lunar chronology", &["kind"])?;
            (
                NEUKUM.to_vec(),
                [5.44e-14, 6.93, 8.38e-4],
                "https://doi.org/10.1023/A:1011989004263",
            )
        }
        MARS => {
            fields(chronology, "Martian chronology", &["kind"])?;
            (Vec::new(), [3.79e-14, 6.93, 5.84e-4], MARS_SOURCE)
        }
        "specified" => {
            fields(
                chronology,
                "specified chronology",
                &[
                    "kind",
                    "source",
                    "log_polynomial_without_intercept",
                    "exponential_scale",
                    "exponential_rate_ga_inverse",
                    "linear_n1_per_ga",
                ],
            )?;
            let coefficients = list(
                field(chronology, "log_polynomial_without_intercept")?,
                "production coefficients",
                1,
                16,
            )?
            .iter()
            .map(|v| {
                v.number()
                    .filter(|x| x.abs() <= 50.0)
                    .ok_or("Use bounded production coefficients.")
            })
            .collect::<Result<Vec<_>, _>>()?;
            let ages = [
                bounded(chronology, "exponential_scale", 0.0, 1.0)?,
                bounded(chronology, "exponential_rate_ga_inverse", 0.0, 20.0)?,
                bounded(chronology, "linear_n1_per_ga", 0.0, 1.0)?,
            ];
            (coefficients, ages, label(chronology, "source")?)
        }
        _ => {
            return Err(format!(
                "Choose moon-neukum-2001, {MARS} or a cited specified chronology."
            ));
        }
    };
    let mars = kind == MARS;
    let mut cumulative = [0.0; 40];
    let mut sum = 0.0;
    for (slot, incremental) in cumulative.iter_mut().zip(HARTMANN_DAUBAR).rev() {
        sum += incremental;
        *slot = sum;
    }
    let production = |diameter| {
        if mars {
            hartmann_relative(diameter, &cumulative)
        } else {
            relative(diameter, &coefficients)
        }
    };
    let (smallest, largest) = if mars {
        (MARS_MINIMUM_KM, MARS_MAXIMUM_KM)
    } else {
        (0.01, 300.0)
    };
    let mut bins = Vec::new();
    let mut last = 0.0_f64;
    let mut count = 0.0;
    let mut exposure = 0.0;
    for row in list(field(request, "bins")?, "differential crater bins", 1, 64)? {
        fields(
            row,
            "diameter bin",
            &["minimum_d_km", "maximum_d_km", "count"],
        )?;
        let lo = bounded(row, "minimum_d_km", last.max(smallest), largest)?;
        let hi = bounded(row, "maximum_d_km", lo, largest)?;
        let observed = crate::research::count(row, "count", 0, 100_000_000)? as f64;
        let projected = production(lo) - production(hi);
        if !projected.is_finite() || projected <= 0.0 {
            return Err(
                "Use nonoverlapping positive-width bins in the decreasing production range.".into(),
            );
        }
        last = hi;
        exposure += area * projected;
        count += observed;
        bins.push((lo, hi, observed, area * projected));
    }
    if count > 1_000_000.0 {
        return Err("Limit the Poisson count fit to one million recorded craters.".into());
    }
    let max = n1(4.55, ages);
    if max <= 0.0 || !max.is_finite() || !exposure.is_finite() {
        return Err("The supplied chronology is degenerate.".into());
    }
    let density = count / exposure;
    let invert = |target| {
        if target <= max {
            bisect(0.0, 4.55, |age| n1(age, ages) - target).into()
        } else {
            Value::Null
        }
    };
    // Garwood-style two-sided limits from Poisson tails evaluated by incomplete gamma.
    let poisson_limit = |n: usize, p: f64| {
        if n == 0 {
            0.0
        } else {
            let ceiling = n as f64 + 20.0 * ((n as f64).sqrt() + 1.0);
            bisect(0.0, ceiling, |mean| {
                p - crate::numerics::chi_square_tail(2.0 * mean, 2 * n)
            })
        }
    };
    let low = poisson_limit(count as usize, 0.975) / exposure;
    let high = poisson_limit(count as usize + 1, 0.025) / exposure;
    let mut cumulative = 0.0;
    let mut rows = Vec::new();
    for &(lo, hi, observed, support) in bins.iter().rev() {
        cumulative += observed;
        rows.push(Value::object([
            ("minimum_d_km", lo.into()),
            ("maximum_d_km", hi.into()),
            ("observed_count", observed.into()),
            (
                "cumulative_observed_above_bin_minimum_within_survey",
                cumulative.into(),
            ),
            ("poisson_sigma_count", observed.sqrt().into()),
            ("fitted_expected_count", (support * density).into()),
        ]));
    }
    rows.reverse();
    let mut kink = Value::Null;
    let mut best = 0.0;
    for i in 1..bins.len() {
        let left_n = bins[..i].iter().map(|row| row.2).sum::<f64>();
        let right_n = count - left_n;
        if left_n < 10.0 || right_n < 10.0 {
            continue;
        }
        let left_x = bins[..i].iter().map(|row| row.3).sum::<f64>();
        let (a, b) = (left_n / left_x, right_n / (exposure - left_x));
        let gain = 2.0 * (left_n * ln(a / density) + right_n * ln(b / density));
        if gain > best {
            best = gain;
            kink = Value::object([
                ("candidate_diameter_km", bins[i].0.into()),
                ("two_age_likelihood_ratio_statistic", gain.into()),
                ("smaller_bin_age_ga", invert(a)),
                ("larger_bin_age_ga", invert(b)),
            ]);
        }
    }
    let mut result = vec![
        ("n1_per_km2",density.into()),("model_age_ga",invert(density)),
        ("poisson_age_interval_95_ga",Value::Array(vec![invert(low),invert(high)])),
        ("bins",Value::Array(rows)),("best_candidate_kink",kink),
        ("citation",known.into()),
        ("scope","Poisson fit over the supplied complete diameter intervals. A candidate two-density break requires independent geomorphic interpretation and a look-elsewhere correction. Age intervals include counting uncertainty.".into()),
    ];
    if mars {
        result.push((
            "chronology_provenance",
            Value::object([
                ("production_publication", MARS_SOURCE.into()),
                ("time_calibration_publication", MARS_TIME.into()),
                ("source_table", MARS_TABLE.into()),
                ("source_table_sha256", MARS_TABLE_SHA256.into()),
            ]),
        ));
    }
    Ok(receipt(FORMAT, request, Value::object(result)))
}

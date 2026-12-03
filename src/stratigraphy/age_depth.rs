//! Monotonic age-depth inference using gamma accumulation innovations.

use crate::{
    experiment::{field, fields, label, list},
    json::Value,
    numerics::ln,
    research::{bounded, count, receipt},
    uq::{Range, mcmc, quantile},
};

pub(crate) const FORMAT: &str = "palikoi-age-depth-ensemble/1";

fn at(depth: f64, knots: &[f64], ages: &[f64], hiatus: &[f64]) -> f64 {
    let index = knots
        .partition_point(|&z| z <= depth)
        .saturating_sub(1)
        .min(knots.len() - 2);
    let fraction = (depth - knots[index]) / (knots[index + 1] - knots[index]);
    ages[index] + hiatus[index] + fraction * (ages[index + 1] - ages[index] - hiatus[index])
}

pub(crate) fn run(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "Bayesian sediment ages",
        &[
            "source",
            "depth_knots_m",
            "horizons",
            "hiatuses",
            "top_age_min_ma",
            "top_age_max_ma",
            "mean_myr_per_m",
            "gamma_shape",
            "memory",
            "walkers",
            "steps",
            "burn_in",
            "seed",
        ],
    )?;
    label(request, "source")?;
    let knots: Vec<_> = list(field(request, "depth_knots_m")?, "depth knots", 2, 16)?
        .iter()
        .map(|v| {
            v.number()
                .filter(|z| (0.0..=100_000.0).contains(z))
                .ok_or("Choose depth knots from 0 to 100,000 m.")
        })
        .collect::<Result<_, _>>()?;
    if knots.windows(2).any(|pair| pair[1] - pair[0] < 1e-5) {
        return Err("Depth knots must increase by at least 0.00001 m.".into());
    }
    let last = knots[knots.len() - 1];
    let mut hiatus = vec![0.0; knots.len()];
    if let Some(jumps) = request.get("hiatuses") {
        for gap in list(jumps, "hiatuses", 0, knots.len() - 2)? {
            fields(gap, "known hiatus", &["depth_m", "duration_myr", "source"])?;
            label(gap, "source")?;
            let depth = bounded(gap, "depth_m", knots[0], last)?;
            let index = knots
                .iter()
                .position(|&k| k == depth)
                .filter(|&i| i > 0 && i + 1 < knots.len() && hiatus[i] == 0.0)
                .ok_or("Put each hiatus at a unique interior depth knot.")?;
            hiatus[index] = bounded(gap, "duration_myr", 1e-6, 500.0)?;
        }
    }
    let mut data = Vec::new();
    let mut ids = std::collections::BTreeSet::new();
    for row in list(
        field(request, "horizons")?,
        "dated sediment horizons",
        2,
        128,
    )? {
        fields(
            row,
            "dated horizon",
            &[
                "id",
                "depth_m",
                "age_ma",
                "sigma_ma",
                "younger_ma",
                "older_ma",
                "source",
            ],
        )?;
        label(row, "source")?;
        let id = label(row, "id")?;
        if !ids.insert(id) {
            return Err(format!("Duplicate dated horizon {id}."));
        }
        let depth = bounded(row, "depth_m", knots[0], last)?;
        if row.get("age_ma").is_some() {
            let age = bounded(row, "age_ma", 0.0, 4600.0)?;
            data.push((id, depth, age, age, bounded(row, "sigma_ma", 1e-6, 500.0)?));
        } else {
            let young = bounded(row, "younger_ma", 0.0, 4600.0)?;
            let old = bounded(row, "older_ma", young, 4600.0)?;
            data.push((
                id,
                depth,
                young,
                old,
                bounded(row, "sigma_ma", 1e-6, 500.0)?,
            ));
        }
    }
    let mean = bounded(request, "mean_myr_per_m", 1e-7, 10.0)?;
    let shape = bounded(request, "gamma_shape", 0.1, 20.0)?;
    let memory = bounded(request, "memory", 0.0, 0.99)?;
    let top = bounded(request, "top_age_min_ma", 0.0, 4600.0)?;
    let top_max = bounded(request, "top_age_max_ma", top, 4600.0)?;
    if top == top_max {
        return Err("Give the top age a nonzero prior interval.".into());
    }
    let rate_range = Range {
        low: mean * 1e-5,
        high: mean * 10.0,
    };
    let mut ranges = vec![rate_range; knots.len()];
    ranges[0] = Range {
        low: top,
        high: top_max,
    };
    let steps = count(request, "steps", 96, 16_000)?;
    let walkers = count(request, "walkers", (knots.len() * 2 + 2).max(12), 96)?;
    if !walkers.is_multiple_of(2) || walkers * steps * data.len() > 10_000_000 {
        return Err(
            "Use even walkers and at most ten million horizon likelihood calculations.".into(),
        );
    }
    let settings = mcmc::Settings {
        steps,
        walkers,
        burn_in: count(request, "burn_in", 0, steps - 32)?,
        seed: request
            .get("seed")
            .and_then(Value::u64)
            .ok_or("Provide a 64-bit integer seed.")?,
    };
    let buildup = |draw: &[f64]| {
        let mut ages = vec![draw[0]];
        let mut last = draw[1];
        for (i, pair) in knots.windows(2).enumerate() {
            let rate = if i == 0 {
                last
            } else {
                memory * last + (1.0 - memory) * draw[i + 1]
            };
            ages.push(ages[i] + hiatus[i] + (pair[1] - pair[0]) * rate);
            last = rate;
        }
        ages
    };
    let chain = mcmc::sample(&ranges, &settings, |p| {
        let ages = buildup(p);
        if *ages.last()? > 4600.0 {
            return None;
        }
        let mut log_p = p[1..]
            .iter()
            .map(|&x| (shape - 1.0) * ln(x) - shape * x / mean)
            .sum::<f64>();
        for &(_, z, young, old, sigma) in &data {
            let predicted = at(z, &knots, &ages, &hiatus);
            let discrepancy = predicted - predicted.clamp(young, old);
            log_p -= 0.5 * (discrepancy / sigma).powi(2);
        }
        Some(log_p)
    })?;
    let output_locations: Vec<_> = (0..=64)
        .map(|i| knots[0] + (last - knots[0]) * f64::from(i) / 64.0)
        .collect();
    let mut age_draws = vec![Vec::new(); output_locations.len()];
    let mut rate_draws = vec![Vec::new(); knots.len() - 1];
    for draw in chain.draws() {
        let ages = buildup(draw);
        for (&z, out) in output_locations.iter().zip(&mut age_draws) {
            out.push(at(z, &knots, &ages, &hiatus));
        }
        for (i, ((pair, points), targets)) in ages
            .windows(2)
            .zip(knots.windows(2))
            .zip(&mut rate_draws)
            .enumerate()
        {
            targets.push((points[1] - points[0]) / (pair[1] - pair[0] - hiatus[i]));
        }
    }
    let quantiles = |values: &mut Vec<f64>| {
        values.sort_by(f64::total_cmp);
        Value::Array(
            [0.025, 0.5, 0.975]
                .iter()
                .map(|&p| quantile(values, p).into())
                .collect(),
        )
    };
    let envelope = output_locations
        .into_iter()
        .zip(&mut age_draws)
        .map(|(z, values)| {
            Value::object([
                ("depth_m", z.into()),
                ("ages_025_50_975_ma", quantiles(values)),
            ])
        })
        .collect();
    let rates = knots
        .windows(2)
        .zip(&mut rate_draws)
        .map(|(interval, values)| {
            Value::object([
                ("depth_top_m", interval[0].into()),
                ("depth_bottom_m", interval[1].into()),
                ("sedimentation_025_50_975_m_myr", quantiles(values)),
            ])
        })
        .collect();
    let labels: Vec<_> = (0..knots.len())
        .map(|i| {
            if i == 0 {
                "top_age_ma".into()
            } else {
                format!("gamma_innovation_{i}_myr_per_m")
            }
        })
        .collect();
    Ok(receipt(FORMAT, request, Value::object([
        ("age_depth_envelope", Value::Array(envelope)), ("sedimentation_history", Value::Array(rates)),
        ("diagnostics", chain.diagnostics(&labels.iter().map(String::as_str).collect::<Vec<_>>())),
        ("seed_generator", "splitmix64/v1".into()),
        ("accumulation_prior", "Gamma innovations with fixed autoregressive memory. Known hiatus durations are steps at interior knots. Dates at a hiatus use the older side.".into()),
        ("age_likelihood", "Gaussian radiometric residuals and flat biostratigraphic intervals with Gaussian shoulders. All ages increase with depth.".into()),
        ("reference", "https://doi.org/10.1214/11-BA618".into()),
    ])))
}

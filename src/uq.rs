mod forward;
pub(crate) mod joint;
pub(crate) mod mcmc;
pub(crate) mod nested;
mod sobol;

use crate::{
    experiment::{field, fields, label, list},
    json::Value,
    numerics::{exp, ln},
    packs::Pack,
    research::{bounded, count, receipt},
};
use forward::Forward;
pub(crate) use sobol::perturbations;
use std::{
    collections::{BTreeMap, BTreeSet},
    f64::consts::PI,
};

pub(crate) const SOBOL: &str = "palikoi-study-sensitivity-suite/1";
pub(crate) const INVERSION: &str = "palikoi-study-inversion/1";
pub(crate) const DERIVATIVE: &str = "palikoi-forward-sensitivity/1";

pub(crate) fn needs_packs(request: &Value) -> bool {
    request
        .get("model")
        .and_then(|model| model.get("kind"))
        .and_then(Value::text)
        == Some("coupled-transect")
}

#[derive(Clone, Copy)]
pub(crate) struct Range {
    pub low: f64,
    pub high: f64,
}

impl Range {
    pub(crate) fn read(row: &Value, domain: Self) -> Result<Self, String> {
        let low = bounded(row, "minimum", domain.low, domain.high)?;
        let high = bounded(row, "maximum", low, domain.high)?;
        if low == high {
            return Err("Give each variable a nonzero interval.".into());
        }
        Ok(Self { low, high })
    }

    pub(crate) fn interpolate(self, u: f64) -> f64 {
        self.low + (self.high - self.low) * u
    }

    pub(crate) fn contains(self, value: f64) -> bool {
        (self.low..=self.high).contains(&value)
    }
}

pub(crate) struct SplitMix64(pub(crate) u64);

impl SplitMix64 {
    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }

    pub(crate) fn unit(&mut self) -> f64 {
        ((self.next() >> 12) as f64 + 0.5) / 4_503_599_627_370_496.0
    }
}

pub(crate) fn quantile(sorted: &[f64], fraction: f64) -> f64 {
    let index = fraction * (sorted.len() - 1) as f64;
    let (lo, hi) = (index as usize, index.ceil() as usize);
    sorted[lo] + (index - lo as f64) * (sorted[hi] - sorted[lo])
}

pub(crate) fn seed(request: &Value) -> Result<u64, String> {
    request
        .get("seed")
        .and_then(Value::u64)
        .ok_or_else(|| "Supply an unsigned 64-bit seed.".into())
}

pub(crate) enum Prior {
    Uniform,
    Gaussian { mean: f64, sigma: f64, log: bool },
}

impl Prior {
    pub(crate) fn read(row: &Value, range: Range) -> Result<Self, String> {
        let input = field(row, "prior")?;
        let kind = label(input, "kind")?;
        if kind == "uniform" {
            fields(input, "uniform prior", &["kind"])?;
            return Ok(Self::Uniform);
        }
        if !matches!(kind, "normal" | "truncated-normal" | "log-normal") {
            return Err("Choose uniform, normal, truncated-normal or log-normal.".into());
        }
        fields(input, "Gaussian prior", &["kind", "mean", "sigma"])?;
        let mean = bounded(input, "mean", -1e12, 1e12)?;
        let sigma = bounded(input, "sigma", 1e-18, 1e12)?;
        if kind == "log-normal" && range.low <= 0.0 {
            return Err("Log-normal prior bounds must be positive.".into());
        }
        Ok(Self::Gaussian {
            mean,
            sigma,
            log: kind == "log-normal",
        })
    }

    pub(crate) fn log_density(&self, value: f64) -> f64 {
        match *self {
            Self::Uniform => 0.0,
            Self::Gaussian { mean, sigma, log } => {
                let modeled = if log { ln(value) } else { value };
                -0.5 * ((modeled - mean) / sigma).powi(2) - if log { modeled } else { 0.0 }
            }
        }
    }
}

pub(crate) fn ishigami(x: &[f64]) -> f64 {
    let a = crate::numerics::sin_cos(x[0]).0;
    let b = crate::numerics::sin_cos(x[1]).0;
    a + 7.0 * b * b + 0.1 * x[2].powi(4) * a
}

pub(crate) fn sensitivity(request: &Value, installed: &[&Pack]) -> Result<Value, String> {
    sensitivity_request(request, installed, true)
}

pub(crate) fn check_sensitivity(request: &Value, installed: &[&Pack]) -> Result<(), String> {
    sensitivity_request(request, installed, false).map(|_| ())
}

fn sensitivity_request(request: &Value, installed: &[&Pack], run: bool) -> Result<Value, String> {
    fields(
        request,
        "Sobol sensitivity",
        &[
            "source",
            "seed",
            "base_samples",
            "bootstrap_replicates",
            "model",
            "parameters",
        ],
    )?;
    label(request, "source")?;
    let random = seed(request)?;
    let n = count(request, "base_samples", 32, 32_768)?;
    if !n.is_power_of_two() {
        return Err("Choose a power of two for base_samples.".into());
    }
    let b = count(request, "bootstrap_replicates", 0, 400)?;
    let rows = list(
        field(request, "parameters")?,
        "independent uniform parameters",
        1,
        16,
    )?;
    if n * rows.len() * b > 40_000_000 {
        return Err("Reduce the number of Sobol bootstrap evaluations.".into());
    }
    let model = field(request, "model")?;
    let mut names = Vec::new();
    let mut ranges = Vec::new();
    let kind = label(model, "kind")?;
    let forward = match kind {
        "ishigami" | "weighted-sum" => {
            fields(model, "analytical Sobol control", &["kind", "coefficients"])?;
            None
        }
        _ => Some(Forward::read(model, installed)?),
    };
    for row in rows {
        fields(row, "Sobol parameter", &["name", "minimum", "maximum"])?;
        let name = label(row, "name")?;
        if names.contains(&name) {
            return Err(format!("Duplicate parameter {name}."));
        }
        let domain = match &forward {
            Some(model) => model.domain(name)?,
            None if kind == "ishigami" => Range { low: -PI, high: PI },
            None => Range {
                low: -1e12,
                high: 1e12,
            },
        };
        names.push(name);
        ranges.push(Range::read(row, domain)?);
    }
    if let Some(model) = &forward {
        model.budget((ranges.len() + 2) * n)?;
    }
    let coefficients = if kind == "weighted-sum" {
        list(
            field(model, "coefficients")?,
            "linear coefficients",
            ranges.len(),
            ranges.len(),
        )?
        .iter()
        .map(|v| {
            v.number()
                .filter(|x| x.abs() <= 1e12)
                .ok_or("Use bounded linear coefficients.")
        })
        .collect::<Result<Vec<_>, _>>()?
    } else {
        Vec::new()
    };
    if kind == "ishigami" && rows.len() != 3 {
        return Err("The Ishigami control has three independent inputs.".into());
    }
    if !run {
        return Ok(Value::Null);
    }
    let output = sobol::evaluate(&ranges, n, b, random, |p| {
        if let Some(model) = &forward {
            model.scalar(&names, p)
        } else if kind == "ishigami" {
            Ok(ishigami(p))
        } else {
            Ok(p.iter().zip(&coefficients).map(|(x, w)| x * w).sum())
        }
    })?;
    Ok(receipt(
        SOBOL,
        request,
        Value::object([
            (
                "parameters_in_order",
                Value::Array(names.into_iter().map(Value::from).collect()),
            ),
            ("seed_generator", "splitmix64/v1".into()),
            (
                "forward_model",
                forward
                    .as_ref()
                    .map(Forward::version)
                    .unwrap_or(kind)
                    .into(),
            ),
            ("sensitivity", output),
        ]),
    ))
}

struct Datum<'a> {
    id: &'a str,
    value: f64,
    error: f64,
    held_out: bool,
}

impl Datum<'_> {
    fn log_likelihood(&self, value: f64) -> f64 {
        -0.5 * ((value - self.value) / self.error).powi(2) - ln(self.error) - 0.9189385332046727
    }
}

#[derive(Default)]
struct Predictive {
    mean: f64,
    log_mean: f64,
    log_second_moment: f64,
    log_sum: f64,
}

pub(crate) fn invert(request: &Value, installed: &[&Pack]) -> Result<Value, String> {
    inversion_request(request, installed, true)
}

pub(crate) fn check_inversion(request: &Value, installed: &[&Pack]) -> Result<(), String> {
    inversion_request(request, installed, false).map(|_| ())
}

fn inversion_request(request: &Value, installed: &[&Pack], run: bool) -> Result<Value, String> {
    fields(
        request,
        "Bayesian inversion",
        &[
            "source",
            "seed",
            "walkers",
            "steps",
            "burn_in",
            "model",
            "parameters",
            "observations",
            "posterior_draw_limit",
        ],
    )?;
    label(request, "source")?;
    let posterior_draw_limit = request
        .get("posterior_draw_limit")
        .map(|_| count(request, "posterior_draw_limit", 32, 2048))
        .transpose()?;
    let model = Forward::read(field(request, "model")?, installed)?;
    let mut names = Vec::new();
    let mut ranges = Vec::new();
    let mut priors = Vec::new();
    for row in list(
        field(request, "parameters")?,
        "invertible parameters",
        1,
        16,
    )? {
        fields(
            row,
            "Bayesian parameter",
            &["name", "minimum", "maximum", "prior"],
        )?;
        let name = label(row, "name")?;
        if names.contains(&name) {
            return Err(format!("Duplicate parameter {name}."));
        }
        let range = Range::read(row, model.domain(name)?)?;
        priors.push(Prior::read(row, range)?);
        ranges.push(range);
        names.push(name);
    }
    let n = count(request, "steps", 48, 10_000)?;
    let walkers = count(request, "walkers", (2 * ranges.len() + 2).max(8), 96)?;
    if !walkers.is_multiple_of(2) || walkers * n > 240_000 {
        return Err("Use an even number of walkers and at most 240,000 walker steps.".into());
    }
    let settings = mcmc::Settings {
        walkers,
        steps: n,
        burn_in: count(request, "burn_in", 0, n - 32)?,
        seed: seed(request)?,
    };
    let coupled = matches!(model, Forward::Coupled(_));
    let passes = if coupled { n } else { 2 * n - settings.burn_in };
    model.budget(walkers * (passes + 128))?;
    let mut ids = BTreeSet::new();
    let mut observations = Vec::new();
    for row in list(
        field(request, "observations")?,
        "measurements",
        1,
        model.observation_count(),
    )? {
        fields(
            row,
            "inversion observation",
            &["id", "value", "sigma", "role"],
        )?;
        let id = label(row, "id")?;
        if !ids.insert(id) {
            return Err(format!("Duplicate measurement {id}."));
        }
        let held_out = match label(row, "role")? {
            "fit" => false,
            "held-out" => true,
            _ => return Err("Use fit or held-out for each measurement's role.".into()),
        };
        observations.push(Datum {
            id,
            held_out,
            value: bounded(row, "value", -1e9, 1e9)?,
            error: bounded(row, "sigma", 1e-18, 1e9)?,
        });
    }
    if observations.len() != model.observation_count()
        || observations.iter().all(|row| row.held_out)
    {
        return Err(
            "Provide one observation per model time and at least one fit observation.".into(),
        );
    }
    if !run {
        return Ok(Value::Null);
    }
    let mut cached_predictions = BTreeMap::new();
    let draw_key = |p: &[f64]| p.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
    let chain = mcmc::sample(&ranges, &settings, |p| {
        let result = model.predict(&names, p).ok()?;
        if coupled {
            cached_predictions.insert(draw_key(p), result.clone());
        }
        let fit = observations
            .iter()
            .zip(result)
            .filter(|(datum, _)| !datum.held_out)
            .map(|(datum, modeled)| datum.log_likelihood(modeled))
            .sum::<f64>();
        Some(
            fit + priors
                .iter()
                .zip(p)
                .map(|(prior, p)| prior.log_density(*p))
                .sum::<f64>(),
        )
    })?;
    let mut scores: Vec<_> = observations
        .iter()
        .map(|_| Predictive {
            log_sum: f64::NEG_INFINITY,
            ..Predictive::default()
        })
        .collect();
    let mut count = 0.0;
    for draw in chain.draws() {
        count += 1.0;
        let predictions = if coupled {
            cached_predictions
                .get(&draw_key(draw))
                .cloned()
                .ok_or("Missing a sampled coupled prediction.")?
        } else {
            model.predict(&names, draw)?
        };
        for ((modeled, datum), accumulator) in
            predictions.into_iter().zip(&observations).zip(&mut scores)
        {
            accumulator.mean += (modeled - accumulator.mean) / count;
            let lp = datum.log_likelihood(modeled);
            let delta = lp - accumulator.log_mean;
            accumulator.log_mean += delta / count;
            accumulator.log_second_moment += delta * (lp - accumulator.log_mean);
            let high = lp.max(accumulator.log_sum);
            let low = lp.min(accumulator.log_sum);
            accumulator.log_sum = high + crate::numerics::ln_1p(exp(low - high));
        }
    }
    let mut waic = 0.0;
    let mut held_out_quantities = BTreeMap::<(&str, &str), (f64, usize)>::new();
    let mut normalized_square = 0.0;
    let mut held_out_log = 0.0;
    let mut held_out_count = 0.0;
    let result = observations
        .iter()
        .zip(scores)
        .enumerate()
        .map(|(i, (datum, score))| {
            let (quantity, unit) = model.observable(i);
            let lpd = score.log_sum - ln(count);
            let residual = score.mean - datum.value;
            if datum.held_out {
                let accumulator = held_out_quantities.entry((quantity, unit)).or_default();
                accumulator.0 += residual * residual;
                accumulator.1 += 1;
                normalized_square += (residual / datum.error).powi(2);
                held_out_log += lpd;
                held_out_count += 1.0;
            } else {
                waic += -2.0 * (lpd - score.log_second_moment / (count - 1.0));
            }
            Value::object([
                ("id", datum.id.into()),
                ("quantity", quantity.into()),
                ("unit", unit.into()),
                ("sigma", datum.error.into()),
                (
                    "role",
                    if datum.held_out { "held-out" } else { "fit" }.into(),
                ),
                ("observed", datum.value.into()),
                ("posterior_predictive_mean", score.mean.into()),
                ("residual", residual.into()),
                ("log_predictive_density", lpd.into()),
            ])
        })
        .collect();
    let held_out_rmse = held_out_quantities
        .into_iter()
        .map(|((quantity, unit), (square, count))| {
            Value::object([
                ("quantity", quantity.into()),
                ("unit", unit.into()),
                ("observation_count", (count as f64).into()),
                ("rmse", (square / count as f64).sqrt().into()),
            ])
        })
        .collect();
    let mut result = Value::object([
        ("sampler", chain.diagnostics(&names)),
        ("seed_generator", "splitmix64/v1".into()),
        ("forward_model", model.version().into()),
        ("observations_in_order", Value::Array(result)),
        ("fit_waic", waic.into()),
        (
            "held_out_log_predictive_density",
            if held_out_count > 0.0 {
                held_out_log.into()
            } else {
                Value::Null
            },
        ),
        ("held_out_rmse_by_quantity", Value::Array(held_out_rmse)),
        (
            "held_out_standardized_rmse",
            if held_out_count > 0.0 {
                (normalized_square / held_out_count).sqrt().into()
            } else {
                Value::Null
            },
        ),
        ("identifiability", model.identifiability().into()),
    ]);
    if let (Some(limit), Value::Object(fields)) = (posterior_draw_limit, &mut result) {
        let count = chain.draws().count();
        let limit = limit.min(count);
        let draws = chain
            .draws()
            .enumerate()
            // Give each interval in the archived walker-order sequence one point.
            .filter(|&(index, _)| {
                index == 0 || index * limit / count != (index - 1) * limit / count
            })
            .map(|(_, draw)| Value::Array(draw.iter().copied().map(Value::from).collect()))
            .collect();
        fields.insert("plot_draws".into(), Value::object([
            ("scope", "Evenly spaced archived post-burn-in walker-order draws for figures; diagnostics use the full chain.".into()),
            ("parameters_in_order", Value::Array(names.into_iter().map(Value::from).collect())),
            ("values", Value::Array(draws)),
        ]));
    }
    Ok(receipt(INVERSION, request, result))
}

pub(crate) fn derivatives(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "sensitivity derivative",
        &["source", "model", "parameter", "value"],
    )?;
    label(request, "source")?;
    let model = field(request, "model")?;
    if label(model, "kind")? == "metapelite-phase" {
        return Ok(receipt(
            DERIVATIVE,
            request,
            crate::metapelite::phase_derivatives(model)?,
        ));
    }
    let model = Forward::read(model, &[])?;
    let parameter = label(request, "parameter")?;
    let range = model.domain(parameter)?;
    let value = bounded(request, "value", range.low, range.high)?;
    let points = model.trace(&[parameter], &[value], Some(parameter))?;
    Ok(receipt(
        DERIVATIVE,
        request,
        Value::object([
            ("forward_model", model.version().into()),
            (
                "predictions",
                Value::Array(
                    points
                        .into_iter()
                        .enumerate()
                        .map(|(i, point)| {
                            let (quantity, unit) = model.observable(i);
                            Value::object([
                                ("quantity", quantity.into()),
                                ("unit", unit.into()),
                                ("value", point.val.into()),
                                ("derivative", point.der.into()),
                            ])
                        })
                        .collect(),
                ),
            ),
        ]),
    ))
}

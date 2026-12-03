use super::{Range, SplitMix64, quantile};
use crate::{json::Value, numerics::ln};

pub(crate) struct Settings {
    pub walkers: usize,
    pub steps: usize,
    pub burn_in: usize,
    pub seed: u64,
}

pub(crate) struct Chain {
    walkers: Vec<Vec<Vec<f64>>>,
    acceptance: Vec<f64>,
}

pub(crate) fn sample(
    ranges: &[Range],
    settings: &Settings,
    mut log_posterior: impl FnMut(&[f64]) -> Option<f64>,
) -> Result<Chain, String> {
    let mut random = SplitMix64(settings.seed);
    let mut points = Vec::with_capacity(settings.walkers);
    let mut probability = Vec::with_capacity(settings.walkers);
    for _ in 0..settings.walkers {
        let (point, logp) = (0..128)
            .find_map(|_| {
                let point: Vec<_> = ranges
                    .iter()
                    .map(|p| p.interpolate(random.unit()))
                    .collect();
                let logp = log_posterior(&point).filter(|p| p.is_finite())?;
                Some((point, logp))
            })
            .ok_or("Cannot initialize the ensemble inside the finite posterior support.")?;
        points.push(point);
        probability.push(logp);
    }
    let mut chains: Vec<_> = (0..settings.walkers)
        .map(|_| Vec::with_capacity(settings.steps - settings.burn_in))
        .collect();
    let mut accepted = vec![0; settings.walkers];
    let mut proposal = vec![0.0; ranges.len()];
    let half = settings.walkers / 2;
    for step in 0..settings.steps {
        for side in [0, half] {
            let other = half - side;
            for walker in side..side + half {
                let partner = other + (random.next() % half as u64) as usize;
                let stretch = (1.0 + random.unit()).powi(2) * 0.5;
                for (j, candidate) in proposal.iter_mut().enumerate() {
                    let center = points[partner][j];
                    *candidate = center + stretch * (points[walker][j] - center);
                }
                let log_uniform = ln(random.unit());
                if !ranges
                    .iter()
                    .zip(&proposal)
                    .all(|(range, &p)| range.contains(p))
                {
                    continue;
                }
                if let Some(logp) = log_posterior(&proposal).filter(|p| p.is_finite())
                    && ln(stretch) * (ranges.len() - 1) as f64 + (logp - probability[walker])
                        > log_uniform
                {
                    probability[walker] = logp;
                    points[walker].copy_from_slice(&proposal);
                    if step >= settings.burn_in {
                        accepted[walker] += 1;
                    }
                }
            }
        }
        if step >= settings.burn_in {
            for (chain, point) in chains.iter_mut().zip(&points) {
                chain.push(point.clone());
            }
        }
    }
    Ok(Chain {
        walkers: chains,
        acceptance: accepted
            .into_iter()
            .map(|n| n as f64 / (settings.steps - settings.burn_in) as f64)
            .collect(),
    })
}

impl Chain {
    pub(crate) fn draws(&self) -> impl Iterator<Item = &[f64]> {
        self.walkers
            .iter()
            .flat_map(|walker| walker.iter().map(Vec::as_slice))
    }

    pub(crate) fn diagnostics(&self, names: &[&str]) -> Value {
        let parameters = names
            .iter()
            .enumerate()
            .map(|(column, &name)| {
                let mut values: Vec<_> = self.draws().map(|draw| draw[column]).collect();
                let (rhat, ess) = self.split_diagnostics(column);
                let mean = values.iter().sum::<f64>() / values.len() as f64;
                let sd = (values.iter().map(|v| (v - mean).powi(2)).sum::<f64>()
                    / (values.len() - 1) as f64)
                    .sqrt();
                values.sort_by(f64::total_cmp);
                Value::object([
                    ("parameter", name.into()),
                    ("mean", mean.into()),
                    ("sd", sd.into()),
                    ("split_r_hat", rhat.map_or(Value::Null, Value::from)),
                    ("autocorrelation_ess", ess.map_or(Value::Null, Value::from)),
                    (
                        "quantiles_05_16_50_84_95",
                        Value::Array(
                            [0.05, 0.16, 0.5, 0.84, 0.95]
                                .iter()
                                .map(|&p| quantile(&values, p).into())
                                .collect(),
                        ),
                    ),
                ])
            })
            .collect();
        let mean: Vec<_> = (0..names.len())
            .map(|j| self.draws().map(|p| p[j]).sum::<f64>() / self.draws().count() as f64)
            .collect();
        let cov = (0..names.len())
            .map(|i| {
                Value::Array(
                    (0..names.len())
                        .map(|j| {
                            (self
                                .draws()
                                .map(|row| (row[i] - mean[i]) * (row[j] - mean[j]))
                                .sum::<f64>()
                                / (self.draws().count() - 1) as f64)
                                .into()
                        })
                        .collect(),
                )
            })
            .collect();
        Value::object([
            ("parameters", Value::Array(parameters)), ("covariance", Value::Array(cov)),
            ("draw_count", (self.draws().count() as f64).into()),
            ("acceptance", Value::Array(self.acceptance.iter().copied().map(Value::from).collect())),
            ("method", "goodman-weare-split-ensemble-stretch-a2/v1".into()),
            ("diagnostic_scope", "Classical split R-hat and initial-positive autocorrelation ESS across walker histories. Walkers share proposals, so these diagnostics do not certify convergence.".into()),
        ])
    }

    fn split_diagnostics(&self, column: usize) -> (Option<f64>, Option<f64>) {
        let half = self.walkers[0].len() / 2;
        let split: Vec<_> = self
            .walkers
            .iter()
            .flat_map(|chain| [&chain[..half], &chain[chain.len() - half..]])
            .collect();
        let means: Vec<_> = split
            .iter()
            .map(|part| part.iter().map(|p| p[column]).sum::<f64>() / half as f64)
            .collect();
        let grand = means.iter().sum::<f64>() / means.len() as f64;
        let between = half as f64 * means.iter().map(|x| (x - grand).powi(2)).sum::<f64>()
            / (means.len() - 1) as f64;
        let within = split
            .iter()
            .zip(&means)
            .map(|(row, &mean)| {
                row.iter().map(|x| (x[column] - mean).powi(2)).sum::<f64>() / (half - 1) as f64
            })
            .sum::<f64>()
            / means.len() as f64;
        let variance = (1.0 - 1.0 / half as f64) * within + between / half as f64;
        if within <= 0.0 || variance <= 0.0 {
            return (None, None);
        }
        let correlation = |lag: usize| {
            if lag == 0 {
                return 1.0;
            }
            let autocov = split
                .iter()
                .zip(&means)
                .map(|(row, &mean)| {
                    row.iter()
                        .zip(&row[lag..])
                        .map(|(a, b)| (a[column] - mean) * (b[column] - mean))
                        .sum::<f64>()
                        / half as f64
                })
                .sum::<f64>()
                / means.len() as f64;
            1.0 - (within - autocov) / variance
        };
        let mut sum = 0.0;
        let mut prior = f64::INFINITY;
        for lag in (0..half.min(512) - 1).step_by(2) {
            let pair = (correlation(lag) + correlation(lag + 1)).min(prior);
            if pair <= 0.0 {
                break;
            }
            sum += pair;
            prior = pair;
        }
        let total = (split.len() * half) as f64;
        (
            Some((variance / within).sqrt()),
            Some(total / (2.0 * sum - 1.0).max(1.0)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::experiment::{field, number};

    #[test]
    fn four_dimensional_gaussian_preserves_mean_and_correlation() {
        let settings = Settings {
            walkers: 40,
            steps: 5000,
            burn_in: 1000,
            seed: 18,
        };
        let domain = Range {
            low: -10.0,
            high: 10.0,
        };
        let posterior = |x: &[f64]| {
            let z = [x[0] - 1.0, x[1] + 1.0, x[2] - 0.3, x[3] - 2.0];
            Some(
                -0.5 * (z[0].powi(2)
                    + ((z[1] - 0.6 * z[0]) / 0.8).powi(2)
                    + z[2].powi(2)
                    + z[3].powi(2)),
            )
        };
        let chain = sample(&[domain; 4], &settings, posterior).unwrap();
        let report = chain.diagnostics(&["a", "b", "c", "d"]);
        let Value::Array(rows) = field(&report, "parameters").unwrap() else {
            panic!()
        };
        for (row, mean) in rows.iter().zip([1.0, -1.0, 0.3, 2.0]) {
            assert!((number(row, "mean").unwrap() - mean).abs() < 0.09);
            assert!(number(row, "split_r_hat").unwrap() < 1.02);
        }
        let Value::Array(cov) = field(&report, "covariance").unwrap() else {
            panic!()
        };
        let Value::Array(row) = &cov[0] else { panic!() };
        assert!((row[1].number().unwrap() - 0.6).abs() < 0.08);
        let replay = sample(&[domain; 4], &settings, posterior).unwrap();
        assert!(chain.draws().zip(replay.draws()).all(|(a, b)| a == b));
    }
}

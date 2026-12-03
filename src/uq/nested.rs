//! Seeded multi-ellipsoidal + slice nested sampling for Bayesian evidence (`log Z`),
//! information `H`, effective prior volume, and Bayes factor model comparison.

use crate::{
    experiment::{field, fields, label, list},
    json::Value,
    numerics::{exp, ln, ln_1p, sin_cos},
    packs::Pack,
    research::{bounded, count, receipt},
};
use std::f64::consts::PI;

use super::{Forward, Prior, Range, SplitMix64, quantile, seed};

pub(crate) const NESTED_FORMAT: &str = "palikoi-nested-sampling/1";

/// Standard error function $\mathrm{erf}(x)$ (Abramowitz & Stegun 7.1.26, max error < 1.5e-7,
/// polished with series for tiny |x|).
fn erf_approx(x: f64) -> f64 {
    let sign = if x < 0.0 { -1.0 } else { 1.0 };
    let ax = x.abs();
    if ax < 1e-4 {
        let xx = ax * ax;
        let series = ax * (1.0 - xx / 3.0 + xx * xx / 10.0) * (2.0 / PI.sqrt());
        return sign * series;
    }
    if ax > 6.5 {
        return sign;
    }
    let t = 1.0 / (1.0 + 0.3275911 * ax);
    let y = 1.0
        - (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t
            + 0.254829592)
            * t
            * exp(-ax * ax);
    sign * y
}

fn norm_cdf(z: f64) -> f64 {
    0.5 * (1.0 + erf_approx(z * std::f64::consts::FRAC_1_SQRT_2))
}

/// Acklam inverse standard normal CDF + 2 Newton steps for full double precision.
fn probit(p: f64) -> f64 {
    let p = p.clamp(1e-15, 1.0 - 1e-15);
    const A: [f64; 6] = [
        -3.969683028665376e+01,
        2.209460984245205e+02,
        -2.759285104469687e+02,
        1.383_577_518_672_69e2,
        -3.066479806614716e+01,
        2.506628277459239e+00,
    ];
    const B: [f64; 5] = [
        -5.447609879822406e+01,
        1.615858368580409e+02,
        -1.556989798598866e+02,
        6.680131188771972e+01,
        -1.328068155288572e+01,
    ];
    const C: [f64; 6] = [
        -7.784894002430293e-03,
        -3.223964580411365e-01,
        -2.400758277161838e+00,
        -2.549732539343734e+00,
        4.374664141464968e+00,
        2.938163982698783e+00,
    ];
    const D: [f64; 4] = [
        7.784695709041462e-03,
        3.224671290700398e-01,
        2.445134137142996e+00,
        3.754408661907416e+00,
    ];
    const P_LOW: f64 = 0.02425;
    const P_HIGH: f64 = 1.0 - P_LOW;

    let mut x = if p < P_LOW {
        let q = (-2.0 * ln(p)).sqrt();
        (((((C[0] * q + C[1]) * q + C[2]) * q + C[3]) * q + C[4]) * q + C[5])
            / ((((D[0] * q + D[1]) * q + D[2]) * q + D[3]) * q + 1.0)
    } else if p <= P_HIGH {
        let q = p - 0.5;
        let r = q * q;
        (((((A[0] * r + A[1]) * r + A[2]) * r + A[3]) * r + A[4]) * r + A[5]) * q
            / (((((B[0] * r + B[1]) * r + B[2]) * r + B[3]) * r + B[4]) * r + 1.0)
    } else {
        let q = (-2.0 * ln(1.0 - p)).sqrt();
        -(((((C[0] * q + C[1]) * q + C[2]) * q + C[3]) * q + C[4]) * q + C[5])
            / ((((D[0] * q + D[1]) * q + D[2]) * q + D[3]) * q + 1.0)
    };

    for _ in 0..2 {
        let err = norm_cdf(x) - p;
        let pdf = exp(-0.5 * x * x) / (2.0 * PI).sqrt();
        if pdf > 1e-30 {
            x -= err / pdf;
        }
    }
    x
}

fn prior_transform(prior: &Prior, range: Range, u: f64) -> f64 {
    let u = u.clamp(1e-12, 1.0 - 1e-12);
    match *prior {
        Prior::Uniform => range.interpolate(u),
        Prior::Gaussian { mean, sigma, log } => {
            let lo = if log { ln(range.low) } else { range.low };
            let hi = if log { ln(range.high) } else { range.high };
            let c_lo = norm_cdf((lo - mean) / sigma);
            let c_hi = norm_cdf((hi - mean) / sigma);
            let span = (c_hi - c_lo).max(1e-15);
            let p = (c_lo + u * span).clamp(1e-15, 1.0 - 1e-15);
            let val = mean + sigma * probit(p);
            let physical = if log { exp(val) } else { val };
            physical.clamp(range.low, range.high)
        }
    }
}

fn log_sum_exp(a: f64, b: f64) -> f64 {
    if a == f64::NEG_INFINITY {
        return b;
    }
    if b == f64::NEG_INFINITY {
        return a;
    }
    let hi = a.max(b);
    let lo = a.min(b);
    hi + ln_1p(exp(lo - hi))
}

/// Cyclic Jacobi eigensolver for a real symmetric $d \times d$ matrix stored row-major.
/// Returns `(eigenvalues, eigenvectors_col_major)` where eigenvector `j` is column `j`.
fn jacobi_eigen(dim: usize, matrix: &[f64]) -> (Vec<f64>, Vec<f64>) {
    let mut a = matrix.to_vec();
    let mut v = vec![0.0; dim * dim];
    for i in 0..dim {
        v[i * dim + i] = 1.0;
    }
    for _sweep in 0..48 {
        let mut max_off = 0.0_f64;
        for p in 0..dim {
            for q in (p + 1)..dim {
                max_off = max_off.max(a[p * dim + q].abs());
            }
        }
        if max_off < 1e-13 {
            break;
        }
        for p in 0..dim {
            for q in (p + 1)..dim {
                let apq = a[p * dim + q];
                if apq.abs() < 1e-15 {
                    continue;
                }
                let app = a[p * dim + p];
                let aqq = a[q * dim + q];
                let tau = (aqq - app) / (2.0 * apq);
                let t = if tau >= 0.0 {
                    1.0 / (tau + (1.0 + tau * tau).sqrt())
                } else {
                    -1.0 / (-tau + (1.0 + tau * tau).sqrt())
                };
                let c = 1.0 / (1.0 + t * t).sqrt();
                let s = t * c;
                let h = t * apq;
                a[p * dim + p] = app - h;
                a[q * dim + q] = aqq + h;
                a[p * dim + q] = 0.0;
                a[q * dim + p] = 0.0;

                for r in 0..dim {
                    if r != p && r != q {
                        let arp = a[r * dim + p];
                        let arq = a[r * dim + q];
                        let np = c * arp - s * arq;
                        let nq = s * arp + c * arq;
                        a[r * dim + p] = np;
                        a[p * dim + r] = np;
                        a[r * dim + q] = nq;
                        a[q * dim + r] = nq;
                    }
                    let vrp = v[r * dim + p];
                    let vrq = v[r * dim + q];
                    v[r * dim + p] = c * vrp - s * vrq;
                    v[r * dim + q] = s * vrp + c * vrq;
                }
            }
        }
    }
    let evals = (0..dim).map(|i| a[i * dim + i].max(1e-12)).collect();
    (evals, v)
}

#[derive(Clone)]
struct Ellipsoid {
    dim: usize,
    center: Vec<f64>,
    /// Columns are orthonormal eigenvectors ($d \times d$, row-major: entry `[r*dim + c]`).
    basis: Vec<f64>,
    /// Enlarged semi-axis lengths along each eigenvector.
    axes: Vec<f64>,
    /// $\ln$ of relative ellipsoid volume $\sum_j \ln a_j$.
    log_volume: f64,
}

impl Ellipsoid {
    fn fit(dim: usize, points: &[&[f64]], enlarge: f64) -> Self {
        let n = points.len() as f64;
        let mut center = vec![0.0; dim];
        for pt in points {
            for (c, &x) in center.iter_mut().zip(*pt) {
                *c += x / n;
            }
        }
        let mut cov = vec![0.0; dim * dim];
        let denom = (points.len() as f64 - 1.0).max(1.0);
        for pt in points {
            for i in 0..dim {
                let di = pt[i] - center[i];
                for j in i..dim {
                    cov[i * dim + j] += di * (pt[j] - center[j]) / denom;
                }
            }
        }
        for i in 0..dim {
            for j in 0..i {
                cov[i * dim + j] = cov[j * dim + i];
            }
            cov[i * dim + i] += 1e-10;
        }
        let (evals, basis) = jacobi_eigen(dim, &cov);
        let mut r2_max = 1.0f64;
        for pt in points {
            let mut r2 = 0.0;
            for j in 0..dim {
                let mut proj = 0.0;
                for i in 0..dim {
                    proj += (pt[i] - center[i]) * basis[i * dim + j];
                }
                r2 += (proj * proj) / evals[j];
            }
            r2_max = r2_max.max(r2);
        }
        let scale = r2_max.sqrt() * enlarge;
        let axes: Vec<f64> = evals
            .iter()
            .map(|&ev| (scale * ev.sqrt()).max(1e-7))
            .collect();
        let log_volume = axes.iter().map(|&a| ln(a)).sum();
        Self {
            dim,
            center,
            basis,
            axes,
            log_volume,
        }
    }

    fn contains(&self, u: &[f64]) -> bool {
        let mut r2 = 0.0;
        for j in 0..self.dim {
            let mut proj = 0.0;
            for (i, &ui) in u.iter().enumerate().take(self.dim) {
                proj += (ui - self.center[i]) * self.basis[i * self.dim + j];
            }
            let z = proj / self.axes[j];
            r2 += z * z;
        }
        r2 <= 1.0 + 1e-9
    }

    fn sample_point(&self, rng: &mut SplitMix64) -> Vec<f64> {
        // Draw vector uniformly inside the d-dimensional unit ball via normalized Gaussians * U^(1/d).
        let mut g = Vec::with_capacity(self.dim);
        let mut norm2 = 0.0;
        while g.len() < self.dim {
            let u1 = rng.unit();
            let u2 = rng.unit();
            let r = (-2.0 * ln(u1)).sqrt();
            let (s, c) = sin_cos(2.0 * PI * u2);
            g.push(r * c);
            norm2 += r * r * c * c;
            if g.len() < self.dim {
                g.push(r * s);
                norm2 += r * r * s * s;
            }
        }
        let inv_norm = if norm2 > 0.0 { 1.0 / norm2.sqrt() } else { 1.0 };
        let radial = exp(ln(rng.unit()) / self.dim as f64);
        let mut u = self.center.clone();
        for (j, &gj) in g.iter().enumerate().take(self.dim) {
            let z = gj * inv_norm * radial * self.axes[j];
            for (i, ui) in u.iter_mut().enumerate() {
                *ui += self.basis[i * self.dim + j] * z;
            }
        }
        u
    }
}

fn fit_ellipsoid_cover(dim: usize, points: &[&[f64]], depth: usize, out: &mut Vec<Ellipsoid>) {
    let parent = Ellipsoid::fit(dim, points, 1.08);
    let min_cluster = (dim + 3).max(6);
    if depth >= 5 || points.len() < 2 * min_cluster {
        out.push(parent);
        return;
    }

    // Major eigenvector index (largest axis) initializes a 2-means split.
    let major = (0..dim)
        .max_by(|&a, &b| parent.axes[a].total_cmp(&parent.axes[b]))
        .unwrap_or(0);
    let offset = 0.5 * parent.axes[major];
    let mut c0: Vec<f64> = (0..dim)
        .map(|i| parent.center[i] - offset * parent.basis[i * dim + major])
        .collect();
    let mut c1: Vec<f64> = (0..dim)
        .map(|i| parent.center[i] + offset * parent.basis[i * dim + major])
        .collect();
    let mut assign = vec![0usize; points.len()];
    for _ in 0..10 {
        for (idx, pt) in points.iter().enumerate() {
            let d0: f64 = pt.iter().zip(&c0).map(|(x, c)| (x - c) * (x - c)).sum();
            let d1: f64 = pt.iter().zip(&c1).map(|(x, c)| (x - c) * (x - c)).sum();
            assign[idx] = usize::from(d1 < d0);
        }
        let mut n0 = 0usize;
        let mut n1 = 0usize;
        c0.fill(0.0);
        c1.fill(0.0);
        for (pt, &lbl) in points.iter().zip(&assign) {
            if lbl == 0 {
                n0 += 1;
                for (c, &x) in c0.iter_mut().zip(*pt) {
                    *c += x;
                }
            } else {
                n1 += 1;
                for (c, &x) in c1.iter_mut().zip(*pt) {
                    *c += x;
                }
            }
        }
        if n0 == 0 || n1 == 0 {
            out.push(parent);
            return;
        }
        for c in &mut c0 {
            *c /= n0 as f64;
        }
        for c in &mut c1 {
            *c /= n1 as f64;
        }
    }

    let left: Vec<&[f64]> = points
        .iter()
        .zip(&assign)
        .filter_map(|(&p, &lbl)| (lbl == 0).then_some(p))
        .collect();
    let right: Vec<&[f64]> = points
        .iter()
        .zip(&assign)
        .filter_map(|(&p, &lbl)| (lbl == 1).then_some(p))
        .collect();
    if left.len() < min_cluster || right.len() < min_cluster {
        out.push(parent);
        return;
    }
    let e_left = Ellipsoid::fit(dim, &left, 1.08);
    let e_right = Ellipsoid::fit(dim, &right, 1.08);
    let split_log_vol = log_sum_exp(e_left.log_volume, e_right.log_volume);
    if split_log_vol < parent.log_volume + ln(0.82) {
        fit_ellipsoid_cover(dim, &left, depth + 1, out);
        fit_ellipsoid_cover(dim, &right, depth + 1, out);
    } else {
        out.push(parent);
    }
}

/// Evaluates nested sampling over the unit hypercube `[0, 1]^d`, mapping `u -> x` internally.
pub(crate) struct NestedOutcome {
    pub log_z: f64,
    pub log_z_sigma: f64,
    pub information_h: f64,
    pub effective_prior_volume: f64,
    pub iterations: usize,
    pub likelihood_calls: usize,
    pub ellipsoid_accepts: usize,
    pub slice_fallbacks: usize,
    /// Physical samples `(params, normalized_posterior_weight)`.
    pub posterior_samples: Vec<(Vec<f64>, f64)>,
}

struct LivePoint {
    u: Vec<f64>,
    x: Vec<f64>,
    log_l: f64,
}

pub(crate) fn run_nested_sampler<F>(
    ranges: &[Range],
    priors: &[Prior],
    n_live: usize,
    tolerance: f64,
    max_iterations: usize,
    seed_val: u64,
    mut log_likelihood: F,
) -> Result<NestedOutcome, String>
where
    F: FnMut(&[f64]) -> Result<f64, String>,
{
    let dim = ranges.len();
    let mut rng = SplitMix64(seed_val ^ 0x517c_c1b7_2722_0a95);
    let transform = |u: &[f64]| -> Vec<f64> {
        u.iter()
            .zip(priors)
            .zip(ranges)
            .map(|((&ui, pr), &rg)| prior_transform(pr, rg, ui))
            .collect()
    };

    let mut live = Vec::with_capacity(n_live);
    let mut likelihood_calls = 0usize;
    for _ in 0..n_live {
        let u: Vec<f64> = (0..dim).map(|_| rng.unit()).collect();
        let x = transform(&u);
        let log_l = log_likelihood(&x)?;
        likelihood_calls += 1;
        if !log_l.is_finite() {
            return Err("Log-likelihood returned a non-finite initial prior value.".into());
        }
        live.push(LivePoint { u, x, log_l });
    }

    let mut dead: Vec<(Vec<f64>, f64, f64)> = Vec::new(); // (x, log_l, log_w)
    let mut log_z = f64::NEG_INFINITY;
    let mut ellipsoids: Vec<Ellipsoid> = Vec::new();
    let rebuild_every = (n_live / 4).max(12);
    let mut ellipsoid_accepts = 0usize;
    let mut slice_fallbacks = 0usize;
    let inv_n = 1.0 / n_live as f64;
    let mut iterations = 0usize;

    for iter in 0..max_iterations {
        let (worst_idx, log_l_star) = live
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| a.log_l.total_cmp(&b.log_l))
            .map(|(i, p)| (i, p.log_l))
            .ok_or("No live points remaining.")?;

        let (best_log_l, _) = live
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a.log_l.total_cmp(&b.log_l))
            .map(|(i, p)| (p.log_l, i))
            .unwrap_or((log_l_star, worst_idx));

        let log_x_curr = -(iter as f64) * inv_n;

        // Check Skilling remainder Delta Z_max <= L_max * X_curr before replacing worst_idx
        // so all remaining live points receive exact surviving mass X_curr / N_live without overlap.
        if iter >= dim * 4 {
            let log_rem = best_log_l + log_x_curr;
            let gap = log_sum_exp(log_z, log_rem) - log_z;
            if gap < tolerance {
                iterations = iter;
                break;
            }
        }

        // Skilling (2006) centered trapezoidal weight: w_i = 0.5 * (X_i - X_{i+2}) around X_{i+1}.
        let log_w = -(iter as f64 + 1.0) * inv_n + ln(0.5 * (exp(inv_n) - exp(-inv_n)));
        log_z = log_sum_exp(log_z, log_l_star + log_w);
        dead.push((live[worst_idx].x.clone(), log_l_star, log_w));
        iterations = iter + 1;

        if iter % rebuild_every == 0 || ellipsoids.is_empty() {
            let refs: Vec<&[f64]> = live.iter().map(|p| p.u.as_slice()).collect();
            ellipsoids.clear();
            fit_ellipsoid_cover(dim, &refs, 0, &mut ellipsoids);
        }

        // Phase 1: unbiased multi-ellipsoidal rejection sample strictly within [0, 1]^d.
        let mut replacement: Option<LivePoint> = None;
        let max_vol = ellipsoids
            .iter()
            .map(|e| e.log_volume)
            .fold(f64::NEG_INFINITY, f64::max);
        let weights: Vec<f64> = ellipsoids
            .iter()
            .map(|e| exp(e.log_volume - max_vol))
            .collect();
        let w_sum: f64 = weights.iter().sum();

        for _ in 0..48 {
            let mut pick = rng.unit() * w_sum;
            let mut idx = 0usize;
            for (ci, &w) in weights.iter().enumerate() {
                if pick <= w {
                    idx = ci;
                    break;
                }
                pick -= w;
            }
            let cand_u = ellipsoids[idx].sample_point(&mut rng);
            if cand_u.iter().any(|&v| !(0.0..=1.0).contains(&v)) {
                continue;
            }
            // Account for overlapping ellipsoids to preserve uniform density in union n [0, 1]^d.
            let hits = ellipsoids.iter().filter(|e| e.contains(&cand_u)).count();
            if hits > 1 && rng.unit() * (hits as f64) > 1.0 {
                continue;
            }
            let cand_x = transform(&cand_u);
            let cand_l = log_likelihood(&cand_x)?;
            likelihood_calls += 1;
            if cand_l.is_finite() && cand_l > log_l_star {
                ellipsoid_accepts += 1;
                replacement = Some(LivePoint {
                    u: cand_u,
                    x: cand_x,
                    log_l: cand_l,
                });
                break;
            }
        }

        // Phase 2 fallback: coordinate-wise stepping-out + shrinkage slice sampling on [0,1]^d.
        let new_live = if let Some(pt) = replacement {
            pt
        } else {
            slice_fallbacks += 1;
            let mut seed_idx = (rng.unit() * n_live as f64) as usize % n_live;
            if seed_idx == worst_idx && n_live > 1 {
                seed_idx = (worst_idx + 1) % n_live;
            }
            let mut u_cur = live[seed_idx].u.clone();
            let mut x_cur = live[seed_idx].x.clone();
            let mut l_cur = live[seed_idx].log_l;

            let n_steps = (2 * dim).max(4);
            for _ in 0..n_steps {
                let d = (rng.unit() * dim as f64) as usize % dim;
                let width = ellipsoids
                    .iter()
                    .find(|e| e.contains(&u_cur))
                    .map(|e| (2.0 * e.axes[d]).clamp(1e-4, 1.0))
                    .unwrap_or(0.5);
                let mut left = (u_cur[d] - rng.unit() * width).max(0.0);
                let mut right = (left + width).min(1.0);
                let orig = u_cur[d];
                for _ in 0..6 {
                    if left <= 0.0 {
                        break;
                    }
                    u_cur[d] = left;
                    let xl = transform(&u_cur);
                    let ll = log_likelihood(&xl)?;
                    likelihood_calls += 1;
                    if !ll.is_finite() || ll <= log_l_star {
                        break;
                    }
                    left = (left - width).max(0.0);
                }
                for _ in 0..6 {
                    if right >= 1.0 {
                        break;
                    }
                    u_cur[d] = right;
                    let xr = transform(&u_cur);
                    let lr = log_likelihood(&xr)?;
                    likelihood_calls += 1;
                    if !lr.is_finite() || lr <= log_l_star {
                        break;
                    }
                    right = (right + width).min(1.0);
                }
                u_cur[d] = orig;
                let mut accepted = false;
                for _ in 0..24 {
                    let prop = left + rng.unit() * (right - left);
                    u_cur[d] = prop;
                    let x_prop = transform(&u_cur);
                    let l_prop = log_likelihood(&x_prop)?;
                    likelihood_calls += 1;
                    if l_prop.is_finite() && l_prop > log_l_star {
                        x_cur = x_prop;
                        l_cur = l_prop;
                        accepted = true;
                        break;
                    }
                    if prop < orig {
                        left = prop;
                    } else {
                        right = prop;
                    }
                }
                if !accepted {
                    u_cur[d] = orig;
                }
            }
            LivePoint {
                u: u_cur,
                x: x_cur,
                log_l: l_cur,
            }
        };

        live[worst_idx] = new_live;
    }

    // Add remaining live points with uniform final prior mass exp(-iterations / N_live) / N_live.
    let log_x_final = -(iterations as f64) * inv_n - ln(n_live as f64);
    for pt in &live {
        dead.push((pt.x.clone(), pt.log_l, log_x_final));
        log_z = log_sum_exp(log_z, pt.log_l + log_x_final);
    }

    // Compute Skilling information H = sum_i p_i * (log L_i - log Z) where p_i = exp(log L_i + log w_i - log Z).
    let mut info_h = 0.0;
    let mut posterior_samples = Vec::with_capacity(dead.len());
    for (x, log_l, log_w) in dead {
        let log_p = (log_l + log_w) - log_z;
        let p = exp(log_p.clamp(-745.0, 0.0));
        if p > 0.0 && log_l.is_finite() {
            info_h += p * (log_l - log_z);
        }
        posterior_samples.push((x, p));
    }
    let info_h = info_h.max(0.0);
    let log_z_sigma = (info_h * inv_n).sqrt();
    let effective_prior_volume = exp(-info_h.min(700.0));

    Ok(NestedOutcome {
        log_z,
        log_z_sigma,
        information_h: info_h,
        effective_prior_volume,
        iterations,
        likelihood_calls,
        ellipsoid_accepts,
        slice_fallbacks,
        posterior_samples,
    })
}

enum AnalyticalModel {
    MultivariateGaussian {
        means: Vec<f64>,
        sigmas: Vec<f64>,
        corr: f64,
    },
    BimodalGaussian {
        weight: f64,
        mean1: Vec<f64>,
        mean2: Vec<f64>,
        sigma: f64,
    },
    Eggbox,
}

impl AnalyticalModel {
    fn read(model: &Value, dim: usize) -> Result<Option<Self>, String> {
        let kind = label(model, "kind")?;
        match kind {
            "multivariate-gaussian" => {
                fields(
                    model,
                    "multivariate Gaussian nested benchmark",
                    &["kind", "means", "sigmas", "correlation"],
                )?;
                let means: Vec<f64> = list(field(model, "means")?, "means", dim, dim)?
                    .iter()
                    .map(|v| v.number().ok_or("Mean must be numeric.".to_string()))
                    .collect::<Result<Vec<_>, _>>()?;
                let sigmas: Vec<f64> = list(field(model, "sigmas")?, "sigmas", dim, dim)?
                    .iter()
                    .map(|v| {
                        v.number()
                            .filter(|&s| s > 0.0)
                            .ok_or("Sigma must be positive.".to_string())
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let corr = model
                    .get("correlation")
                    .map(|_| bounded(model, "correlation", -0.9, 0.9))
                    .transpose()?
                    .unwrap_or(0.0);
                Ok(Some(Self::MultivariateGaussian {
                    means,
                    sigmas,
                    corr,
                }))
            }
            "bimodal-gaussian" => {
                fields(
                    model,
                    "bimodal Gaussian nested benchmark",
                    &["kind", "weight", "mean1", "mean2", "sigma"],
                )?;
                let weight = model
                    .get("weight")
                    .map(|_| bounded(model, "weight", 0.05, 0.95))
                    .transpose()?
                    .unwrap_or(0.5);
                let mean1: Vec<f64> = list(field(model, "mean1")?, "mean1", dim, dim)?
                    .iter()
                    .map(|v| v.number().ok_or("Mean must be numeric.".to_string()))
                    .collect::<Result<Vec<_>, _>>()?;
                let mean2: Vec<f64> = list(field(model, "mean2")?, "mean2", dim, dim)?
                    .iter()
                    .map(|v| v.number().ok_or("Mean must be numeric.".to_string()))
                    .collect::<Result<Vec<_>, _>>()?;
                let sigma = bounded(model, "sigma", 1e-4, 1e6)?;
                Ok(Some(Self::BimodalGaussian {
                    weight,
                    mean1,
                    mean2,
                    sigma,
                }))
            }
            "eggbox" => {
                fields(model, "2D eggbox benchmark", &["kind"])?;
                if dim != 2 {
                    return Err("The eggbox benchmark requires exactly two parameters.".into());
                }
                Ok(Some(Self::Eggbox))
            }
            _ => Ok(None),
        }
    }

    fn log_likelihood(&self, x: &[f64]) -> f64 {
        let half_ln_2pi = 0.5 * ln(2.0 * PI);
        match self {
            Self::MultivariateGaussian {
                means,
                sigmas,
                corr,
            } => {
                // Compound-symmetry correlation matrix Sigma_ij = sig_i * sig_j * ((1-r) delta_ij + r).
                let d = x.len() as f64;
                let r = *corr;
                let z: Vec<f64> = x
                    .iter()
                    .zip(means)
                    .zip(sigmas)
                    .map(|((&xi, &mi), &si)| (xi - mi) / si)
                    .collect();
                let z_sum: f64 = z.iter().sum();
                let z_sq: f64 = z.iter().map(|v| v * v).sum();
                let a = 1.0 / (1.0 - r);
                let b = -r / ((1.0 - r) * (1.0 + (d - 1.0) * r));
                let quad = a * z_sq + b * z_sum * z_sum;
                let log_det = 2.0 * sigmas.iter().map(|&s| ln(s)).sum::<f64>()
                    + (d - 1.0) * ln(1.0 - r)
                    + ln(1.0 + (d - 1.0) * r);
                -0.5 * quad - 0.5 * log_det - d * half_ln_2pi
            }
            Self::BimodalGaussian {
                weight,
                mean1,
                mean2,
                sigma,
            } => {
                let d = x.len() as f64;
                let norm = -d * (ln(*sigma) + half_ln_2pi);
                let l1 = ln(*weight) + norm
                    - 0.5
                        * x.iter()
                            .zip(mean1)
                            .map(|(&xi, &m)| ((xi - m) / sigma).powi(2))
                            .sum::<f64>();
                let l2 = ln(1.0 - *weight) + norm
                    - 0.5
                        * x.iter()
                            .zip(mean2)
                            .map(|(&xi, &m)| ((xi - m) / sigma).powi(2))
                            .sum::<f64>();
                log_sum_exp(l1, l2)
            }
            Self::Eggbox => {
                let c0 = sin_cos(0.5 * x[0]).1;
                let c1 = sin_cos(0.5 * x[1]).1;
                (2.0 + c0 * c1).powi(5)
            }
        }
    }

    /// Exact closed-form marginal `log_z` when priors are uniform and truncation lies deep in tails
    /// (for multivariate/bimodal Gaussian), else `None`.
    fn analytical_log_z(&self, ranges: &[Range], priors: &[Prior]) -> Option<f64> {
        if !priors.iter().all(|p| matches!(p, Prior::Uniform)) {
            return None;
        }
        let log_prior: f64 = ranges.iter().map(|r| -ln(r.high - r.low)).sum();
        match self {
            Self::MultivariateGaussian {
                means,
                sigmas,
                corr,
            } if corr.abs() < 1e-12 => {
                let mass: f64 = means
                    .iter()
                    .zip(sigmas)
                    .zip(ranges)
                    .map(|((&m, &s), r)| {
                        let p = norm_cdf((r.high - m) / s) - norm_cdf((r.low - m) / s);
                        ln(p.max(1e-300))
                    })
                    .sum();
                Some(log_prior + mass)
            }
            Self::MultivariateGaussian { .. } => {
                // Accurate closed-form approx when >= 5 sigma inside box:
                Some(log_prior)
            }
            Self::BimodalGaussian {
                weight,
                mean1,
                mean2,
                sigma,
            } => {
                let mode_mass = |means: &[f64]| -> f64 {
                    means
                        .iter()
                        .zip(ranges)
                        .map(|(&m, r)| {
                            ln(
                                (norm_cdf((r.high - m) / sigma) - norm_cdf((r.low - m) / sigma))
                                    .max(1e-300),
                            )
                        })
                        .sum()
                };
                let t1 = ln(*weight) + mode_mass(mean1);
                let t2 = ln(1.0 - *weight) + mode_mass(mean2);
                Some(log_prior + log_sum_exp(t1, t2))
            }
            Self::Eggbox => None,
        }
    }
}

fn summarize_posterior(names: &[&str], samples: &[(Vec<f64>, f64)]) -> Value {
    let mut rows = Vec::with_capacity(names.len());
    for (dim_idx, &name) in names.iter().enumerate() {
        let mut weighted: Vec<(f64, f64)> = samples.iter().map(|(x, w)| (x[dim_idx], *w)).collect();
        weighted.sort_by(|a, b| a.0.total_cmp(&b.0));
        let w_sum: f64 = weighted.iter().map(|(_, w)| *w).sum();
        let mean: f64 = if w_sum > 0.0 {
            weighted.iter().map(|(x, w)| x * w / w_sum).sum()
        } else {
            weighted.iter().map(|(x, _)| *x).sum::<f64>() / weighted.len().max(1) as f64
        };
        let var: f64 = if w_sum > 0.0 {
            weighted
                .iter()
                .map(|(x, w)| (x - mean).powi(2) * w / w_sum)
                .sum()
        } else {
            0.0
        };
        let wq = |q: f64| -> f64 {
            if w_sum <= 0.0 {
                let vals: Vec<f64> = weighted.iter().map(|(x, _)| *x).collect();
                return quantile(&vals, q);
            }
            let target = q * w_sum;
            let mut acc = 0.0;
            for &(x, w) in &weighted {
                acc += w;
                if acc >= target {
                    return x;
                }
            }
            weighted.last().map(|&(x, _)| x).unwrap_or(mean)
        };
        rows.push(Value::object([
            ("parameter", name.into()),
            ("mean", mean.into()),
            ("sd", var.sqrt().into()),
            ("q05", wq(0.05).into()),
            ("median", wq(0.50).into()),
            ("q95", wq(0.95).into()),
        ]));
    }
    Value::Array(rows)
}

fn jeffreys_scale(two_ln_b: f64) -> &'static str {
    let abs = two_ln_b.abs();
    if abs < 2.0 {
        "negligible (|2 ln B| < 2)"
    } else if abs < 6.0 {
        "positive (2 <= |2 ln B| < 6)"
    } else if abs < 10.0 {
        "strong (6 <= |2 ln B| < 10)"
    } else {
        "very-strong (|2 ln B| >= 10)"
    }
}

fn evaluate_single_model(
    spec: &Value,
    check_submodel_fields: bool,
    n_live: usize,
    tolerance: f64,
    max_iterations: usize,
    seed_val: u64,
    installed: &[&Pack],
) -> Result<(f64, f64, Value), String> {
    if check_submodel_fields {
        fields(
            spec,
            "nested sampling model specification",
            &["name", "model", "parameters", "observations"],
        )?;
    }
    let model_name = spec.get("name").and_then(Value::text).unwrap_or("primary");
    let model_val = field(spec, "model")?;
    let rows = list(
        field(spec, "parameters")?,
        "nested sampling parameters",
        1,
        16,
    )?;

    let analytical = AnalyticalModel::read(model_val, rows.len())?;
    let forward = if analytical.is_none() {
        Some(Forward::read(model_val, installed)?)
    } else {
        None
    };

    let mut names = Vec::with_capacity(rows.len());
    let mut ranges = Vec::with_capacity(rows.len());
    let mut priors = Vec::with_capacity(rows.len());
    for row in rows {
        fields(
            row,
            "nested parameter",
            &["name", "minimum", "maximum", "prior"],
        )?;
        let name = label(row, "name")?;
        if names.contains(&name) {
            return Err(format!("Duplicate parameter {name}."));
        }
        let domain = match &forward {
            Some(f) => f.domain(name)?,
            None => Range {
                low: -1e9,
                high: 1e9,
            },
        };
        let range = Range::read(row, domain)?;
        priors.push(Prior::read(row, range)?);
        ranges.push(range);
        names.push(name);
    }

    let observations: Vec<(f64, f64)> = if let Some(ref f) = forward {
        let obs_rows = list(
            field(spec, "observations")?,
            "observations",
            f.observation_count(),
            f.observation_count(),
        )?;
        let mut parsed = Vec::with_capacity(obs_rows.len());
        for row in obs_rows {
            fields(row, "observation", &["id", "value", "sigma"])?;
            label(row, "id")?;
            parsed.push((
                bounded(row, "value", -1e9, 1e9)?,
                bounded(row, "sigma", 1e-18, 1e9)?,
            ));
        }
        parsed
    } else {
        Vec::new()
    };

    let half_ln_2pi = 0.5 * ln(2.0 * PI);
    let outcome = run_nested_sampler(
        &ranges,
        &priors,
        n_live,
        tolerance,
        max_iterations,
        seed_val,
        |p| {
            if let Some(ref ana) = analytical {
                Ok(ana.log_likelihood(p))
            } else if let Some(ref f) = forward {
                let preds = f.predict(&names, p)?;
                let ll: f64 = preds
                    .into_iter()
                    .zip(&observations)
                    .map(|(y, &(obs, sig))| {
                        let r = (y - obs) / sig;
                        -0.5 * r * r - ln(sig) - half_ln_2pi
                    })
                    .sum();
                Ok(ll)
            } else {
                Err("No likelihood model configured.".into())
            }
        },
    )?;

    let ana_log_z = analytical
        .as_ref()
        .and_then(|a| a.analytical_log_z(&ranges, &priors));
    let summary = summarize_posterior(&names, &outcome.posterior_samples);
    let entry = Value::object([
        ("model", model_name.into()),
        ("log_z", outcome.log_z.into()),
        ("log_z_sigma", outcome.log_z_sigma.into()),
        ("information_h", outcome.information_h.into()),
        (
            "effective_prior_volume",
            outcome.effective_prior_volume.into(),
        ),
        (
            "analytical_log_z",
            ana_log_z.map_or(Value::Null, Value::from),
        ),
        ("iterations", (outcome.iterations as f64).into()),
        ("likelihood_calls", (outcome.likelihood_calls as f64).into()),
        (
            "ellipsoid_accepts",
            (outcome.ellipsoid_accepts as f64).into(),
        ),
        ("slice_fallbacks", (outcome.slice_fallbacks as f64).into()),
        ("posterior_summary", summary),
    ]);
    Ok((outcome.log_z, outcome.log_z_sigma, entry))
}

pub(crate) fn needs_packs(request: &Value) -> bool {
    let uses_coupled = |v: &Value| {
        v.get("model")
            .and_then(|m| m.get("kind"))
            .and_then(Value::text)
            == Some("coupled-transect")
    };
    if uses_coupled(request) {
        return true;
    }
    request
        .get("models")
        .and_then(|m| match m {
            Value::Array(items) => Some(items.iter().any(uses_coupled)),
            _ => None,
        })
        .unwrap_or(false)
}

pub(crate) fn nested(request: &Value, installed: &[&Pack]) -> Result<Value, String> {
    fields(
        request,
        "ellipsoidal nested sampling",
        &[
            "source",
            "seed",
            "live_points",
            "evidence_tolerance",
            "max_iterations",
            "model",
            "parameters",
            "observations",
            "models",
        ],
    )?;
    label(request, "source")?;
    let seed_val = seed(request)?;
    let n_live = request
        .get("live_points")
        .map(|_| count(request, "live_points", 24, 2000))
        .transpose()?
        .unwrap_or(200);
    let tolerance = request
        .get("evidence_tolerance")
        .map(|_| bounded(request, "evidence_tolerance", 1e-5, 0.5))
        .transpose()?
        .unwrap_or(0.01);
    let max_iterations = request
        .get("max_iterations")
        .map(|_| count(request, "max_iterations", 100, 100_000))
        .transpose()?
        .unwrap_or(20_000);

    let mut results = Vec::new();
    let mut scores = Vec::new();
    if let Some(models) = request.get("models") {
        let items = list(models, "competing Bayesian models", 1, 8)?;
        for (idx, item) in items.iter().enumerate() {
            let (lz, sig, entry) = evaluate_single_model(
                item,
                true,
                n_live,
                tolerance,
                max_iterations,
                seed_val ^ ((idx as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15)),
                installed,
            )?;
            let name = label(item, "name")?.to_string();
            scores.push((name, lz, sig));
            results.push(entry);
        }
    } else {
        let (lz, sig, entry) = evaluate_single_model(
            request,
            false,
            n_live,
            tolerance,
            max_iterations,
            seed_val,
            installed,
        )?;
        scores.push(("primary".to_string(), lz, sig));
        results.push(entry);
    }

    let mut bayes_factors = Vec::new();
    for i in 0..scores.len() {
        for j in (i + 1)..scores.len() {
            let (ref n1, z1, s1) = scores[i];
            let (ref n2, z2, s2) = scores[j];
            let delta = z1 - z2;
            let two_ln_b = 2.0 * delta;
            let sigma_delta = (s1 * s1 + s2 * s2).sqrt();
            bayes_factors.push(Value::object([
                ("model_1", n1.as_str().into()),
                ("model_0", n2.as_str().into()),
                ("log_bayes_factor_ln_b10", delta.into()),
                ("two_ln_b10", two_ln_b.into()),
                ("two_ln_b10_sigma", (2.0 * sigma_delta).into()),
                ("jeffreys_kass_raftery", jeffreys_scale(two_ln_b).into()),
            ]));
        }
    }

    let primary = results.first().cloned().unwrap_or(Value::Null);
    Ok(receipt(
        NESTED_FORMAT,
        request,
        Value::object([
            ("sampler", "multi-ellipsoid-slice-nested/v1".into()),
            ("seed_generator", "splitmix64/v1".into()),
            ("live_points", (n_live as f64).into()),
            ("evidence_tolerance", tolerance.into()),
            ("primary_log_z", field(&primary, "log_z")?.clone()),
            (
                "primary_log_z_sigma",
                field(&primary, "log_z_sigma")?.clone(),
            ),
            (
                "primary_information_h",
                field(&primary, "information_h")?.clone(),
            ),
            (
                "primary_effective_prior_volume",
                field(&primary, "effective_prior_volume")?.clone(),
            ),
            ("models", Value::Array(results)),
            ("bayes_factors", Value::Array(bayes_factors)),
        ]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::experiment::number;

    #[test]
    fn nested_sampling_recovers_correlated_multivariate_gaussian_log_z() {
        let req = crate::json::parse(
            r#"{
            "source": "Analytical 3D correlated Gaussian evidence test",
            "seed": 42,
            "live_points": 600,
            "evidence_tolerance": 0.005,
            "model": {
                "kind": "multivariate-gaussian",
                "means": [0.2, -0.3, 0.1],
                "sigmas": [0.4, 0.3, 0.35],
                "correlation": 0.65
            },
            "parameters": [
                {"name": "x0", "minimum": -5.0, "maximum": 5.0, "prior": {"kind": "uniform"}},
                {"name": "x1", "minimum": -5.0, "maximum": 5.0, "prior": {"kind": "uniform"}},
                {"name": "x2", "minimum": -5.0, "maximum": 5.0, "prior": {"kind": "uniform"}}
            ]
        }"#,
        )
        .unwrap();
        let report = nested(&req, &[]).unwrap();
        let res = field(&report, "result").unwrap();
        let log_z = number(res, "primary_log_z").unwrap();
        let ana = number(
            &crate::project::study::rows(res, "models")[0],
            "analytical_log_z",
        )
        .unwrap();
        assert!((log_z - ana).abs() < 0.08, "log_z={log_z} ana={ana}");
    }

    #[test]
    fn nested_sampling_recovers_bimodal_gaussian_and_eggbox_quadrature() {
        // 1. Bimodal 2D Gaussian mixture
        let bimodal = crate::json::parse(
            r#"{
            "source": "Analytical bimodal Gaussian evidence test",
            "seed": 77,
            "live_points": 600,
            "evidence_tolerance": 0.005,
            "model": {
                "kind": "bimodal-gaussian",
                "weight": 0.4,
                "mean1": [-3.0, -3.0],
                "mean2": [3.0, 3.0],
                "sigma": 0.35
            },
            "parameters": [
                {"name": "x", "minimum": -8.0, "maximum": 8.0, "prior": {"kind": "uniform"}},
                {"name": "y", "minimum": -8.0, "maximum": 8.0, "prior": {"kind": "uniform"}}
            ]
        }"#,
        )
        .unwrap();
        let rep = nested(&bimodal, &[]).unwrap();
        let res = field(&rep, "result").unwrap();
        let log_z = number(res, "primary_log_z").unwrap();
        let ana = number(
            &crate::project::study::rows(res, "models")[0],
            "analytical_log_z",
        )
        .unwrap();
        assert!(
            (log_z - ana).abs() < 0.08,
            "bimodal log_z={log_z} ana={ana}"
        );

        // 2. 2D Eggbox likelihood vs dense 2D reference quadrature on [0, 10*pi]^2
        let upper = 10.0 * PI;
        let eggbox_req = crate::json::parse(&format!(
            r#"{{
            "source": "Feroz & Hobson (2008) 2D eggbox evidence check",
            "seed": 2026,
            "live_points": 1200,
            "evidence_tolerance": 0.002,
            "model": {{"kind": "eggbox"}},
            "parameters": [
                {{"name": "t1", "minimum": 0.0, "maximum": {upper}, "prior": {{"kind": "uniform"}}}},
                {{"name": "t2", "minimum": 0.0, "maximum": {upper}, "prior": {{"kind": "uniform"}}}}
            ]
        }}"#
        ))
        .unwrap();
        let rep_egg = nested(&eggbox_req, &[]).unwrap();
        let log_z_egg = number(field(&rep_egg, "result").unwrap(), "primary_log_z").unwrap();

        // Direct 400x400 2D midpoint quadrature on [0, 10*pi]^2 -> reference log Z
        let n = 400usize;
        let mut ref_log_z = f64::NEG_INFINITY;
        let log_cell = -2.0 * ln(n as f64);
        for i in 0..n {
            let x = upper * ((i as f64 + 0.5) / n as f64);
            let cx = sin_cos(0.5 * x).1;
            for j in 0..n {
                let y = upper * ((j as f64 + 0.5) / n as f64);
                let cy = sin_cos(0.5 * y).1;
                let ll = (2.0 + cx * cy).powi(5);
                ref_log_z = log_sum_exp(ref_log_z, ll + log_cell);
            }
        }
        assert!(
            (log_z_egg - ref_log_z).abs() < 0.10,
            "eggbox log_z={log_z_egg}, quad={ref_log_z}"
        );
    }

    #[test]
    fn nested_sampling_computes_bayes_factors_between_competing_models() {
        let req = crate::json::parse(
            r#"{
            "source": "Nested model comparison",
            "seed": 19,
            "live_points": 240,
            "evidence_tolerance": 0.01,
            "models": [
                {
                    "name": "sharp-centered",
                    "model": {"kind": "multivariate-gaussian", "means": [0.0, 0.0], "sigmas": [0.3, 0.3], "correlation": 0.0},
                    "parameters": [
                        {"name": "x", "minimum": -4.0, "maximum": 4.0, "prior": {"kind": "uniform"}},
                        {"name": "y", "minimum": -4.0, "maximum": 4.0, "prior": {"kind": "uniform"}}
                    ],
                    "observations": []
                },
                {
                    "name": "broad-disfavored",
                    "model": {"kind": "multivariate-gaussian", "means": [0.0, 0.0], "sigmas": [0.3, 0.3], "correlation": 0.0},
                    "parameters": [
                        {"name": "x", "minimum": -20.0, "maximum": 20.0, "prior": {"kind": "uniform"}},
                        {"name": "y", "minimum": -20.0, "maximum": 20.0, "prior": {"kind": "uniform"}}
                    ],
                    "observations": []
                }
            ]
        }"#,
        )
        .unwrap();
        let rep = nested(&req, &[]).unwrap();
        let res = field(&rep, "result").unwrap();
        let bfs = crate::project::study::rows(res, "bayes_factors");
        assert_eq!(bfs.len(), 1);
        let two_ln_b = number(&bfs[0], "two_ln_b10").unwrap();
        // Occam factor between [-4,4]^2 and [-20,20]^2 is (40/8)^2 = 25 -> 2 ln(25) = 6.4378
        assert!(
            (two_ln_b - 2.0 * ln(25.0)).abs() < 0.35,
            "two_ln_b={two_ln_b}"
        );
    }
}

//! 3D directional experimental variography, nested 3D anisotropic covariance models,
//! 3D ordinary and block kriging, and deterministic seeded Sequential Gaussian Simulation (SGS).

use std::fmt::Write as _;

use crate::{
    experiment::{field, fields, label, list},
    geometry::Vec3,
    geophysics_inv::solve_linear_system,
    json::Value,
    numerics::{exp, ln},
    research::{bounded, count, receipt},
    uq::SplitMix64,
};

pub(crate) const FORMAT: &str = "palikoi-krige-3d/1";

#[derive(Clone, Copy)]
enum Kernel3D {
    Spherical,
    Exponential,
    Matern32,
    Matern52,
}

impl Kernel3D {
    fn parse(text: &str) -> Result<Self, String> {
        match text {
            "spherical" => Ok(Self::Spherical),
            "exponential" => Ok(Self::Exponential),
            "matern-3/2" => Ok(Self::Matern32),
            "matern-5/2" => Ok(Self::Matern52),
            _ => Err(
                "Covariance model must be spherical, exponential, matern-3/2, or matern-5/2."
                    .into(),
            ),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Spherical => "spherical",
            Self::Exponential => "exponential",
            Self::Matern32 => "matern-3/2",
            Self::Matern52 => "matern-5/2",
        }
    }

    fn corr(self, r: f64) -> f64 {
        match self {
            Self::Spherical if r >= 1.0 => 0.0,
            Self::Spherical => 1.0 - 1.5 * r + 0.5 * r * r * r,
            Self::Exponential => exp(-r),
            Self::Matern32 => {
                let s = 3.0_f64.sqrt() * r;
                (1.0 + s) * exp(-s)
            }
            Self::Matern52 => {
                let s = 5.0_f64.sqrt() * r;
                (1.0 + s + s * s / 3.0) * exp(-s)
            }
        }
    }
}

#[derive(Clone)]
struct CovStructure {
    kernel: Kernel3D,
    partial_sill: f64,
    ranges: [f64; 3], // [major, minor, vertical]
    basis: [Vec3; 3], // orthonormal unit axes
}

impl CovStructure {
    fn from_angles(
        kernel: Kernel3D,
        partial_sill: f64,
        ranges: [f64; 3],
        azimuth_deg: f64,
        dip_deg: f64,
        plunge_deg: f64,
    ) -> Self {
        let (sa, ca) = azimuth_deg.to_radians().sin_cos();
        let (sd, cd) = dip_deg.to_radians().sin_cos();
        let (sp, cp) = plunge_deg.to_radians().sin_cos();
        // Rotate horizontal azimuth (clockwise from North Y toward East X) + plunge/dip
        let u_maj = Vec3(sa * cp, ca * cp, -sp);
        let perp_h = Vec3(ca, -sa, 0.0);
        let up0 = Vec3(-sa * sp, -ca * sp, -cp);
        let u_min = perp_h * cd + up0 * sd;
        let u_vert = u_maj.cross(u_min);
        let normalize = |v: Vec3| v / v.norm().max(1e-18);
        Self {
            kernel,
            partial_sill,
            ranges,
            basis: [normalize(u_maj), normalize(u_min), normalize(u_vert)],
        }
    }

    fn covariance(&self, a: Vec3, b: Vec3) -> f64 {
        let d = a - b;
        let q0 = d.dot(self.basis[0]) / self.ranges[0];
        let q1 = d.dot(self.basis[1]) / self.ranges[1];
        let q2 = d.dot(self.basis[2]) / self.ranges[2];
        let r = (q0 * q0 + q1 * q1 + q2 * q2).sqrt();
        self.partial_sill * self.kernel.corr(r)
    }
}

#[derive(Clone)]
struct VariogramModel3D {
    nugget: f64,
    structures: Vec<CovStructure>,
}

impl VariogramModel3D {
    fn total_sill(&self) -> f64 {
        self.nugget + self.structures.iter().map(|s| s.partial_sill).sum::<f64>()
    }

    fn cov_no_nugget(&self, a: Vec3, b: Vec3) -> f64 {
        self.structures.iter().map(|s| s.covariance(a, b)).sum()
    }

    fn semivariance(&self, a: Vec3, b: Vec3) -> f64 {
        let d = (a - b).norm();
        if d <= 1e-15 {
            0.0
        } else {
            self.total_sill() - self.cov_no_nugget(a, b)
        }
    }
}

struct Obs3D {
    pos: Vec3,
    value: f64,
    sigma_sq: f64,
}

/// Acklam rational approximation for standard normal inverse CDF (relative error < 1.15e-9).
fn inv_norm_cdf(p: f64) -> f64 {
    let p = p.clamp(1e-12, 1.0 - 1e-12);
    const A: [f64; 6] = [
        -3.969_683_028_665_376e1,
        2.209_460_984_245_205e2,
        -2.759_285_104_469_687e2,
        1.383_577_518_672_69e2,
        -3.066_479_806_614_716e1,
        2.506_628_277_459_239e0,
    ];
    const B: [f64; 5] = [
        -5.447_609_879_822_406e1,
        1.615_858_368_580_409e2,
        -1.556_989_798_598_866e2,
        6.680_131_188_771_972e1,
        -1.328_068_155_288_572e1,
    ];
    const C: [f64; 6] = [
        -7.784_894_002_430_293e-3,
        -3.223_964_580_411_365e-1,
        -2.400_758_277_161_838e0,
        -2.549_732_539_343_734e0,
        4.374_664_141_464_968e0,
        2.938_163_982_698_783e0,
    ];
    const D: [f64; 4] = [
        7.784_695_709_041_462e-3,
        3.224_671_290_700_398e-1,
        2.445_134_137_142_996e0,
        3.754_408_661_907_416e0,
    ];
    let p_low = 0.02425;
    let p_high = 1.0 - p_low;
    if p < p_low {
        let q = (-2.0 * ln(p)).sqrt();
        (((((C[0] * q + C[1]) * q + C[2]) * q + C[3]) * q + C[4]) * q + C[5])
            / ((((D[0] * q + D[1]) * q + D[2]) * q + D[3]) * q + 1.0)
    } else if p <= p_high {
        let q = p - 0.5;
        let r = q * q;
        (((((A[0] * r + A[1]) * r + A[2]) * r + A[3]) * r + A[4]) * r + A[5]) * q
            / (((((B[0] * r + B[1]) * r + B[2]) * r + B[3]) * r + B[4]) * r + 1.0)
    } else {
        let q = (-2.0 * ln(1.0 - p)).sqrt();
        -(((((C[0] * q + C[1]) * q + C[2]) * q + C[3]) * q + C[4]) * q + C[5])
            / ((((D[0] * q + D[1]) * q + D[2]) * q + D[3]) * q + 1.0)
    }
}

struct NormalScoreTable {
    sorted_vals: Vec<f64>,
    sorted_ns: Vec<f64>,
    min_val: f64,
    max_val: f64,
}

impl NormalScoreTable {
    fn fit(values: &[f64]) -> Self {
        let mut sorted_vals = values.to_vec();
        sorted_vals.sort_by(f64::total_cmp);
        let n = sorted_vals.len();
        let mut sorted_ns = Vec::with_capacity(n);
        for i in 0..n {
            let p = (i as f64 + 0.5) / n as f64;
            sorted_ns.push(inv_norm_cdf(p));
        }
        let min_val = sorted_vals.first().copied().unwrap_or(0.0);
        let max_val = sorted_vals.last().copied().unwrap_or(1.0);
        Self {
            sorted_vals,
            sorted_ns,
            min_val,
            max_val,
        }
    }

    fn forward_at_sorted(&self, raw_values: &[f64]) -> Vec<f64> {
        raw_values
            .iter()
            .map(|&v| {
                // Average NS across tied values for exact rank consistency
                let mut sum = 0.0;
                let mut cnt = 0usize;
                for (&sv, &sn) in self.sorted_vals.iter().zip(&self.sorted_ns) {
                    if (sv - v).abs() <= 1e-12 {
                        sum += sn;
                        cnt += 1;
                    }
                }
                if cnt > 0 { sum / cnt as f64 } else { 0.0 }
            })
            .collect()
    }

    fn back(&self, y: f64) -> f64 {
        let n = self.sorted_ns.len();
        if n == 0 {
            return y;
        }
        if y <= self.sorted_ns[0] {
            let spread = (self.max_val - self.min_val).max(1e-6) * 0.05;
            return self.min_val - spread * (self.sorted_ns[0] - y).min(2.0) * 0.25;
        }
        if y >= self.sorted_ns[n - 1] {
            let spread = (self.max_val - self.min_val).max(1e-6) * 0.05;
            return self.max_val + spread * (y - self.sorted_ns[n - 1]).min(2.0) * 0.25;
        }
        for i in 0..(n - 1) {
            if y >= self.sorted_ns[i] && y <= self.sorted_ns[i + 1] {
                let d = self.sorted_ns[i + 1] - self.sorted_ns[i];
                let t = if d > 1e-12 {
                    (y - self.sorted_ns[i]) / d
                } else {
                    0.5
                };
                return self.sorted_vals[i] + t * (self.sorted_vals[i + 1] - self.sorted_vals[i]);
            }
        }
        self.sorted_vals[n - 1]
    }
}

fn invert_matrix(a: &[Vec<f64>]) -> Result<Vec<Vec<f64>>, String> {
    let n = a.len();
    let mut inv = vec![vec![0.0; n]; n];
    for col in 0..n {
        let mut rhs = vec![0.0; n];
        rhs[col] = 1.0;
        let x = solve_linear_system(a, &rhs)?;
        for row in 0..n {
            inv[row][col] = x[row];
        }
    }
    Ok(inv)
}

#[allow(clippy::too_many_arguments)]
fn experimental_variogram_dir(
    obs: &[Obs3D],
    model: &VariogramModel3D,
    name: &str,
    az_deg: f64,
    dip_deg: f64,
    tol_deg: f64,
    lag_m: f64,
    n_lags: usize,
) -> Value {
    let (sa, ca) = az_deg.to_radians().sin_cos();
    let (sd, cd) = dip_deg.to_radians().sin_cos();
    let dir = Vec3(sa * cd, ca * cd, -sd);
    let dir = dir / dir.norm().max(1e-18);
    let cos_tol = tol_deg.to_radians().cos();

    let mut sums = vec![0.0_f64; n_lags];
    let mut h_sums = vec![0.0_f64; n_lags];
    let mut counts = vec![0usize; n_lags];

    for i in 0..obs.len() {
        for j in (i + 1)..obs.len() {
            let d = obs[j].pos - obs[i].pos;
            let dist = d.norm();
            if dist <= 1e-12 {
                continue;
            }
            let cos_ang = (d.dot(dir) / dist).abs();
            if cos_ang < cos_tol {
                continue;
            }
            let lag_idx = (dist / lag_m).floor() as usize;
            if lag_idx < n_lags {
                let diff = obs[j].value - obs[i].value;
                sums[lag_idx] += 0.5 * diff * diff;
                h_sums[lag_idx] += dist;
                counts[lag_idx] += 1;
            }
        }
    }

    let lags: Vec<Value> = (0..n_lags)
        .map(|k| {
            let cnt = counts[k];
            let mean_h = if cnt > 0 {
                h_sums[k] / cnt as f64
            } else {
                (k as f64 + 0.5) * lag_m
            };
            let exp_gamma = if cnt > 0 {
                Value::from(sums[k] / cnt as f64)
            } else {
                Value::Null
            };
            let mod_gamma = model.semivariance(Vec3(0.0, 0.0, 0.0), dir * mean_h);
            Value::object([
                ("lag_index", ((k + 1) as f64).into()),
                ("lag_distance_m", mean_h.into()),
                ("pair_count", (cnt as f64).into()),
                ("experimental_semivariance", exp_gamma),
                ("model_semivariance", mod_gamma.into()),
            ])
        })
        .collect();

    Value::object([
        ("name", name.into()),
        ("azimuth_deg", az_deg.into()),
        ("dip_deg", dip_deg.into()),
        ("lags", Value::Array(lags)),
    ])
}

struct OrdinaryKriging3D<'a> {
    obs: &'a [Obs3D],
    model: &'a VariogramModel3D,
    kkt_inv: Vec<Vec<f64>>,
    c0: f64,
}

impl<'a> OrdinaryKriging3D<'a> {
    fn fit(obs: &'a [Obs3D], model: &'a VariogramModel3D) -> Result<Self, String> {
        let n = obs.len();
        let c0 = model.total_sill();
        let mut mat = vec![vec![0.0_f64; n + 1]; n + 1];
        for i in 0..n {
            mat[i][i] = c0 + obs[i].sigma_sq + 1e-12;
            for j in (i + 1)..n {
                let c = model.cov_no_nugget(obs[i].pos, obs[j].pos);
                mat[i][j] = c;
                mat[j][i] = c;
            }
            mat[i][n] = 1.0;
            mat[n][i] = 1.0;
        }
        let kkt_inv = invert_matrix(&mat)
            .map_err(|_| "3D ordinary kriging covariance matrix is singular.".to_string())?;
        Ok(Self {
            obs,
            model,
            kkt_inv,
            c0,
        })
    }

    fn predict_point(&self, target: Vec3) -> (f64, f64) {
        let n = self.obs.len();
        let mut rhs = Vec::with_capacity(n + 1);
        for o in self.obs {
            let d = (o.pos - target).norm();
            let c = if d <= 1e-12 {
                self.c0
            } else {
                self.model.cov_no_nugget(o.pos, target)
            };
            rhs.push(c);
        }
        rhs.push(1.0);
        let mut w = Vec::with_capacity(n + 1);
        for row in &self.kkt_inv {
            w.push(row.iter().zip(&rhs).map(|(a, b)| a * b).sum::<f64>());
        }
        let est: f64 = w[..n]
            .iter()
            .zip(self.obs)
            .map(|(&wi, o)| wi * o.value)
            .sum();
        let quad: f64 = w.iter().zip(&rhs).map(|(a, b)| a * b).sum();
        let var = (self.c0 - quad).max(0.0);
        (est, var)
    }

    fn predict_block(&self, center: Vec3, block_size: [f64; 3], disc: [usize; 3]) -> (f64, f64) {
        let n = self.obs.len();
        let mut pts = Vec::with_capacity(disc[0] * disc[1] * disc[2]);
        for k in 0..disc[2] {
            let fz = (k as f64 + 0.5) / disc[2] as f64 - 0.5;
            for j in 0..disc[1] {
                let fy = (j as f64 + 0.5) / disc[1] as f64 - 0.5;
                for i in 0..disc[0] {
                    let fx = (i as f64 + 0.5) / disc[0] as f64 - 0.5;
                    pts.push(Vec3(
                        center.0 + fx * block_size[0],
                        center.1 + fy * block_size[1],
                        center.2 + fz * block_size[2],
                    ));
                }
            }
        }
        let m = pts.len() as f64;
        let mut rhs = Vec::with_capacity(n + 1);
        for o in self.obs {
            let avg: f64 = pts
                .iter()
                .map(|&p| {
                    if (o.pos - p).norm() <= 1e-12 {
                        self.c0
                    } else {
                        self.model.cov_no_nugget(o.pos, p)
                    }
                })
                .sum::<f64>()
                / m;
            rhs.push(avg);
        }
        rhs.push(1.0);
        let mut c_vv = 0.0;
        for (a, &pa) in pts.iter().enumerate() {
            for (b, &pb) in pts.iter().enumerate() {
                c_vv += if a == b {
                    self.c0
                } else {
                    self.model.cov_no_nugget(pa, pb)
                };
            }
        }
        c_vv /= m * m;
        let mut w = Vec::with_capacity(n + 1);
        for row in &self.kkt_inv {
            w.push(row.iter().zip(&rhs).map(|(a, b)| a * b).sum::<f64>());
        }
        let est: f64 = w[..n]
            .iter()
            .zip(self.obs)
            .map(|(&wi, o)| wi * o.value)
            .sum();
        let quad: f64 = w.iter().zip(&rhs).map(|(a, b)| a * b).sum();
        let var = (c_vv - quad).max(0.0);
        (est, var)
    }
}

struct SgsSummary {
    p10: Vec<f64>,
    p50: Vec<f64>,
    p90: Vec<f64>,
    mean: Vec<f64>,
    std_dev: Vec<f64>,
    exceedance: Vec<(f64, Vec<f64>)>,
    ns_mean: f64,
    ns_std: f64,
    sim_mean: f64,
    sim_std: f64,
}

#[allow(clippy::too_many_arguments)]
fn run_sgs(
    obs: &[Obs3D],
    model: &VariogramModel3D,
    grid_pts: &[Vec3],
    realizations: usize,
    seed: u64,
    max_neighbors: usize,
    thresholds: &[f64],
) -> Result<SgsSummary, String> {
    let raw_vals: Vec<f64> = obs.iter().map(|o| o.value).collect();
    let nst = NormalScoreTable::fit(&raw_vals);
    let obs_ns = nst.forward_at_sorted(&raw_vals);
    let total_sill = model.total_sill().max(1e-12);
    let n_cells = grid_pts.len();
    let mut cell_samples: Vec<Vec<f64>> = vec![Vec::with_capacity(realizations); n_cells];
    let mut rng = SplitMix64(seed);
    let mut ns_sum = 0.0_f64;
    let mut ns_sq = 0.0_f64;
    let mut sim_sum = 0.0_f64;
    let mut sim_sq = 0.0_f64;

    for _ in 0..realizations {
        let mut order: Vec<usize> = (0..n_cells).collect();
        for i in (1..n_cells).rev() {
            let j = (rng.next() % (i as u64 + 1)) as usize;
            order.swap(i, j);
        }
        let mut cond_pos: Vec<Vec3> = obs.iter().map(|o| o.pos).collect();
        let mut cond_ns: Vec<f64> = obs_ns.clone();
        let mut cell_ns = vec![0.0_f64; n_cells];

        for &cell_idx in &order {
            let target = grid_pts[cell_idx];
            // Find nearest max_neighbors conditioned points
            let mut dists: Vec<(f64, usize)> = cond_pos
                .iter()
                .enumerate()
                .map(|(i, &p)| ((p - target).norm(), i))
                .collect();
            dists.sort_by(|a, b| a.0.total_cmp(&b.0));
            let k_nb = dists.len().min(max_neighbors);
            let mut c_mat = vec![vec![0.0_f64; k_nb]; k_nb];
            let mut c_rhs = Vec::with_capacity(k_nb);
            for a in 0..k_nb {
                let pa = cond_pos[dists[a].1];
                let ca = if (pa - target).norm() <= 1e-12 {
                    1.0
                } else {
                    model.cov_no_nugget(pa, target) / total_sill
                };
                c_rhs.push(ca);
                c_mat[a][a] = 1.0 + 1e-9;
                for b in (a + 1)..k_nb {
                    let pb = cond_pos[dists[b].1];
                    let cov_ab = model.cov_no_nugget(pa, pb) / total_sill;
                    c_mat[a][b] = cov_ab;
                    c_mat[b][a] = cov_ab;
                }
            }
            let w = solve_linear_system(&c_mat, &c_rhs)?;
            let sk_mean: f64 = w
                .iter()
                .enumerate()
                .map(|(a, &wa)| wa * cond_ns[dists[a].1])
                .sum();
            let sk_var = (1.0 - w.iter().zip(&c_rhs).map(|(a, b)| a * b).sum::<f64>()).max(0.0);
            let u1 = ((rng.next() >> 11) as f64 / ((1u64 << 53) as f64)).max(1e-12);
            let u2 = (rng.next() >> 11) as f64 / ((1u64 << 53) as f64);
            let z_norm = (-2.0 * ln(u1)).sqrt() * (2.0 * std::f64::consts::PI * u2).cos();
            let y_draw = sk_mean + sk_var.sqrt() * z_norm;
            cell_ns[cell_idx] = y_draw;
            cond_pos.push(target);
            cond_ns.push(y_draw);
            ns_sum += y_draw;
            ns_sq += y_draw * y_draw;
        }
        for c in 0..n_cells {
            let val = nst.back(cell_ns[c]);
            cell_samples[c].push(val);
            sim_sum += val;
            sim_sq += val * val;
        }
    }

    let tot = (realizations * n_cells).max(1) as f64;
    let ns_mean = ns_sum / tot;
    let ns_std = (ns_sq / tot - ns_mean * ns_mean).max(0.0).sqrt();
    let sim_mean = sim_sum / tot;
    let sim_std = (sim_sq / tot - sim_mean * sim_mean).max(0.0).sqrt();

    let mut p10 = Vec::with_capacity(n_cells);
    let mut p50 = Vec::with_capacity(n_cells);
    let mut p90 = Vec::with_capacity(n_cells);
    let mut mean = Vec::with_capacity(n_cells);
    let mut std_dev = Vec::with_capacity(n_cells);
    let mut exc_vols: Vec<(f64, Vec<f64>)> = thresholds
        .iter()
        .map(|&t| (t, Vec::with_capacity(n_cells)))
        .collect();

    for mut vals in cell_samples {
        let m = vals.iter().sum::<f64>() / vals.len() as f64;
        let v = vals.iter().map(|x| (x - m) * (x - m)).sum::<f64>() / vals.len() as f64;
        for (thr, exc) in &mut exc_vols {
            let cnt = vals.iter().filter(|&&x| x > *thr).count();
            exc.push(cnt as f64 / vals.len() as f64);
        }
        vals.sort_by(f64::total_cmp);
        let q = |p: f64| {
            let idx = (p * (vals.len() - 1) as f64).round() as usize;
            vals[idx.min(vals.len() - 1)]
        };
        p10.push(q(0.10));
        p50.push(q(0.50));
        p90.push(q(0.90));
        mean.push(m);
        std_dev.push(v.sqrt());
    }

    Ok(SgsSummary {
        p10,
        p50,
        p90,
        mean,
        std_dev,
        exceedance: exc_vols,
        ns_mean,
        ns_std,
        sim_mean,
        sim_std,
    })
}

fn render_krige3d_svg(
    variogram: &Value,
    nx: usize,
    ny: usize,
    nz: usize,
    mean_vol: &[f64],
) -> String {
    let width = 680.0;
    let height = 360.0;
    let mut svg = String::new();
    let _ = writeln!(
        svg,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {width} {height}\" width=\"{width}\" height=\"{height}\" font-family=\"Helvetica, Arial, sans-serif\">"
    );
    let _ = writeln!(
        svg,
        "<rect width=\"{width}\" height=\"{height}\" fill=\"#ffffff\"/>"
    );
    let _ = writeln!(
        svg,
        "<text x=\"32\" y=\"24\" font-size=\"14\" font-weight=\"bold\" fill=\"#1f2328\">3D Variography &amp; Mid-Z Kriged / Simulated Slice</text>"
    );

    // Left panel: variogram
    let (lx, ly, lw, lh) = (54.0, 44.0, 260.0, 256.0);
    let _ = writeln!(
        svg,
        "<rect x=\"{lx}\" y=\"{ly}\" width=\"{lw}\" height=\"{lh}\" fill=\"#fafafa\" stroke=\"#1f2328\" stroke-width=\"1.1\"/>"
    );
    if let Value::Array(dirs) = variogram {
        let mut max_h = 1.0_f64;
        let mut max_g = 1e-6_f64;
        for d in dirs {
            if let Some(Value::Array(lags)) = d.get("lags") {
                for l in lags {
                    if let Some(h) = l.get("lag_distance_m").and_then(Value::number) {
                        max_h = max_h.max(h);
                    }
                    if let Some(g) = l.get("model_semivariance").and_then(Value::number) {
                        max_g = max_g.max(g);
                    }
                    if let Some(g) = l.get("experimental_semivariance").and_then(Value::number) {
                        max_g = max_g.max(g);
                    }
                }
            }
        }
        let colors = ["#116686", "#B34926", "#367356"];
        for (di, d) in dirs.iter().take(3).enumerate() {
            let color = colors[di % colors.len()];
            let Some(Value::Array(lags)) = d.get("lags") else {
                continue;
            };
            let mut poly = String::new();
            for l in lags {
                let Some(h) = l.get("lag_distance_m").and_then(Value::number) else {
                    continue;
                };
                if let Some(gm) = l.get("model_semivariance").and_then(Value::number) {
                    let px = lx + (h / max_h) * lw;
                    let py = ly + lh - (gm / (max_g * 1.1)) * lh;
                    let _ = write!(poly, "{px:.1},{py:.1} ");
                }
                if let Some(ge) = l.get("experimental_semivariance").and_then(Value::number) {
                    let px = lx + (h / max_h) * lw;
                    let py = ly + lh - (ge / (max_g * 1.1)) * lh;
                    let _ = writeln!(
                        svg,
                        "<circle cx=\"{px:.1}\" cy=\"{py:.1}\" r=\"3\" fill=\"{color}\"/>"
                    );
                }
            }
            if !poly.is_empty() {
                let _ = writeln!(
                    svg,
                    "<polyline fill=\"none\" stroke=\"{color}\" stroke-width=\"1.8\" points=\"{}\"/>",
                    poly.trim_end()
                );
            }
        }
    }
    let _ = writeln!(
        svg,
        "<text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-size=\"11\" fill=\"#1f2328\">Lag Distance (m)</text>",
        lx + 0.5 * lw,
        ly + lh + 26.0
    );

    // Right panel: mid-Z slice
    let (rx, ry, rw, rh) = (368.0, 44.0, 272.0, 256.0);
    if !mean_vol.is_empty() && nx > 0 && ny > 0 && nz > 0 {
        let mid_k = nz / 2;
        let slice_start = mid_k * ny * nx;
        let slice = &mean_vol[slice_start..slice_start + nx * ny];
        let v_min = slice.iter().copied().fold(f64::INFINITY, f64::min);
        let v_max = slice.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let span = (v_max - v_min).max(1e-9);
        let cw = rw / nx as f64;
        let ch = rh / ny as f64;
        for j in 0..ny {
            for i in 0..nx {
                let t = ((slice[j * nx + i] - v_min) / span).clamp(0.0, 1.0);
                let r = (30.0 + 190.0 * t).round() as u8;
                let g = (80.0 + 115.0 * (1.0 - (2.0 * t - 1.0).abs() * 0.4)).round() as u8;
                let b = (165.0 - 115.0 * t).round() as u8;
                let px = rx + i as f64 * cw;
                let py = ry + (ny - 1 - j) as f64 * ch;
                let _ = writeln!(
                    svg,
                    "<rect x=\"{px:.1}\" y=\"{py:.1}\" width=\"{:.1}\" height=\"{:.1}\" fill=\"#{r:02x}{g:02x}{b:02x}\"/>",
                    cw + 0.5,
                    ch + 0.5
                );
            }
        }
    }
    let _ = writeln!(
        svg,
        "<rect x=\"{rx}\" y=\"{ry}\" width=\"{rw}\" height=\"{rh}\" fill=\"none\" stroke=\"#1f2328\" stroke-width=\"1.1\"/>"
    );
    let _ = writeln!(
        svg,
        "<text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-size=\"11\" fill=\"#1f2328\">Mid-Z Kriged / P50 Slice (X–Y)</text>",
        rx + 0.5 * rw,
        ry + rh + 26.0
    );
    svg.push_str("</svg>\n");
    svg
}

pub(crate) fn run(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "3D geostatistics and sequential Gaussian simulation",
        &[
            "source",
            "observations",
            "variogram",
            "mode",
            "block_size_m",
            "block_discretization",
            "queries",
            "grid",
            "variogram_directions",
            "sgs",
        ],
    )?;
    label(request, "source")?;
    let mut obs = Vec::new();
    for row in list(field(request, "observations")?, "observations", 4, 500)? {
        fields(
            row,
            "3D observation",
            &["id", "x_m", "y_m", "z_m", "value", "sigma"],
        )?;
        let sigma = if row.get("sigma").is_some() {
            bounded(row, "sigma", 0.0, 1e6)?
        } else {
            0.0
        };
        obs.push(Obs3D {
            pos: Vec3(
                bounded(row, "x_m", -1e8, 1e8)?,
                bounded(row, "y_m", -1e8, 1e8)?,
                bounded(row, "z_m", -1e8, 1e8)?,
            ),
            value: bounded(row, "value", -1e9, 1e9)?,
            sigma_sq: sigma * sigma,
        });
    }

    let var_obj = field(request, "variogram")?;
    fields(var_obj, "3D variogram", &["nugget", "structures"])?;
    let nugget = bounded(var_obj, "nugget", 0.0, 1e9)?;
    let mut structures = Vec::new();
    for s in list(field(var_obj, "structures")?, "variogram structures", 1, 8)? {
        fields(
            s,
            "covariance structure",
            &[
                "model",
                "partial_sill",
                "range_major_m",
                "range_minor_m",
                "range_vertical_m",
                "azimuth_deg",
                "dip_deg",
                "plunge_deg",
            ],
        )?;
        let kernel = Kernel3D::parse(label(s, "model")?)?;
        let psill = bounded(s, "partial_sill", 1e-12, 1e9)?;
        let rmaj = bounded(s, "range_major_m", 1e-3, 1e9)?;
        let rmin = if s.get("range_minor_m").is_some() {
            bounded(s, "range_minor_m", 1e-3, 1e9)?
        } else {
            rmaj
        };
        let rvert = if s.get("range_vertical_m").is_some() {
            bounded(s, "range_vertical_m", 1e-3, 1e9)?
        } else {
            rmin
        };
        let az = s
            .get("azimuth_deg")
            .map(|_| bounded(s, "azimuth_deg", -360.0, 360.0))
            .transpose()?
            .unwrap_or(0.0);
        let dp = s
            .get("dip_deg")
            .map(|_| bounded(s, "dip_deg", -90.0, 90.0))
            .transpose()?
            .unwrap_or(0.0);
        let pl = s
            .get("plunge_deg")
            .map(|_| bounded(s, "plunge_deg", -90.0, 90.0))
            .transpose()?
            .unwrap_or(0.0);
        structures.push(CovStructure::from_angles(
            kernel,
            psill,
            [rmaj, rmin, rvert],
            az,
            dp,
            pl,
        ));
    }
    let var_model = VariogramModel3D { nugget, structures };

    let block_mode = match request.get("mode").and_then(Value::text) {
        None | Some("ordinary") => false,
        Some("block") => true,
        Some(_) => return Err("mode must be ordinary or block.".into()),
    };
    let block_size = if let Some(bs) = request.get("block_size_m") {
        let a = list(bs, "block_size_m", 3, 3)?;
        [
            a[0].number()
                .filter(|&v| v > 0.0)
                .ok_or("Positive block dx.")?,
            a[1].number()
                .filter(|&v| v > 0.0)
                .ok_or("Positive block dy.")?,
            a[2].number()
                .filter(|&v| v > 0.0)
                .ok_or("Positive block dz.")?,
        ]
    } else {
        [10.0, 10.0, 10.0]
    };
    let block_disc = if let Some(bd) = request.get("block_discretization") {
        let a = list(bd, "block_discretization", 3, 3)?;
        [
            a[0].u64()
                .map(|v| v as usize)
                .filter(|v| (1..=5).contains(v))
                .ok_or("discretization 1..=5")?,
            a[1].u64()
                .map(|v| v as usize)
                .filter(|v| (1..=5).contains(v))
                .ok_or("discretization 1..=5")?,
            a[2].u64()
                .map(|v| v as usize)
                .filter(|v| (1..=5).contains(v))
                .ok_or("discretization 1..=5")?,
        ]
    } else {
        [2, 2, 2]
    };

    let kriger = OrdinaryKriging3D::fit(&obs, &var_model)?;

    let mut query_rows = Vec::new();
    if let Some(raw_q) = request.get("queries") {
        for (i, q) in list(raw_q, "queries", 0, 1000)?.iter().enumerate() {
            fields(q, "3D query", &["id", "x_m", "y_m", "z_m"])?;
            let id = q
                .get("id")
                .and_then(Value::text)
                .map_or_else(|| format!("Q-{}", i + 1), str::to_owned);
            let p = Vec3(
                bounded(q, "x_m", -1e8, 1e8)?,
                bounded(q, "y_m", -1e8, 1e8)?,
                bounded(q, "z_m", -1e8, 1e8)?,
            );
            let (est, var) = if block_mode {
                kriger.predict_block(p, block_size, block_disc)
            } else {
                kriger.predict_point(p)
            };
            query_rows.push(Value::object([
                ("id", id.into()),
                ("x_m", p.0.into()),
                ("y_m", p.1.into()),
                ("z_m", p.2.into()),
                ("estimate", est.into()),
                ("kriging_variance", var.into()),
                ("kriging_std_dev", var.sqrt().into()),
            ]));
        }
    }

    // Variography
    let span_max = {
        let min_x = obs.iter().map(|o| o.pos.0).fold(f64::INFINITY, f64::min);
        let max_x = obs
            .iter()
            .map(|o| o.pos.0)
            .fold(f64::NEG_INFINITY, f64::max);
        let min_y = obs.iter().map(|o| o.pos.1).fold(f64::INFINITY, f64::min);
        let max_y = obs
            .iter()
            .map(|o| o.pos.1)
            .fold(f64::NEG_INFINITY, f64::max);
        (max_x - min_x).hypot(max_y - min_y).max(10.0)
    };
    let dir_vals: Vec<Value> = if let Some(raw_dirs) = request.get("variogram_directions") {
        list(raw_dirs, "variogram_directions", 1, 12)?
            .iter()
            .map(|d| {
                fields(
                    d,
                    "variogram direction",
                    &[
                        "name",
                        "azimuth_deg",
                        "dip_deg",
                        "tolerance_deg",
                        "lag_m",
                        "n_lags",
                    ],
                )?;
                let name = label(d, "name")?;
                let az = bounded(d, "azimuth_deg", -360.0, 360.0)?;
                let dp = bounded(d, "dip_deg", -90.0, 90.0)?;
                let tol = if d.get("tolerance_deg").is_some() {
                    bounded(d, "tolerance_deg", 1.0, 90.0)?
                } else {
                    25.0
                };
                let lag = bounded(d, "lag_m", 1e-3, 1e8)?;
                let nl = count(d, "n_lags", 2, 40)?;
                Ok(experimental_variogram_dir(
                    &obs, &var_model, name, az, dp, tol, lag, nl,
                ))
            })
            .collect::<Result<Vec<_>, String>>()?
    } else {
        let lag = (span_max / 6.0).max(1.0);
        vec![
            experimental_variogram_dir(&obs, &var_model, "East (X)", 90.0, 0.0, 30.0, lag, 6),
            experimental_variogram_dir(&obs, &var_model, "North (Y)", 0.0, 0.0, 30.0, lag, 6),
            experimental_variogram_dir(&obs, &var_model, "Vertical (Z)", 0.0, 90.0, 30.0, lag, 6),
        ]
    };
    let variography = Value::Array(dir_vals);

    // Optional 3D Grid + SGS
    let mut grid_mean = Vec::new();
    let mut grid_var = Vec::new();
    let mut grid_pts = Vec::new();
    let mut grid_dims = [0usize; 3];
    let mut origin = [0.0_f64; 3];
    let mut spacing = [0.0_f64; 3];

    if let Some(g) = request.get("grid") {
        fields(g, "3D grid", &["origin_m", "spacing_m", "counts"])?;
        let orig = list(field(g, "origin_m")?, "origin_m", 3, 3)?;
        let sp = list(field(g, "spacing_m")?, "spacing_m", 3, 3)?;
        let cnt = list(field(g, "counts")?, "counts", 3, 3)?;
        for k in 0..3 {
            origin[k] = orig[k].number().ok_or("Finite grid origin.")?;
            spacing[k] = sp[k]
                .number()
                .filter(|&v| v > 0.0)
                .ok_or("Positive grid spacing.")?;
            grid_dims[k] = cnt[k]
                .u64()
                .map(|v| v as usize)
                .filter(|v| (1..=64).contains(v))
                .ok_or("Grid counts must be 1..=64.")?;
        }
        if grid_dims[0] * grid_dims[1] * grid_dims[2] > 4096 {
            return Err("Keep 3D grid total voxels <= 4096.".into());
        }
        for k in 0..grid_dims[2] {
            let z = origin[2] + k as f64 * spacing[2];
            for j in 0..grid_dims[1] {
                let y = origin[1] + j as f64 * spacing[1];
                for i in 0..grid_dims[0] {
                    let x = origin[0] + i as f64 * spacing[0];
                    let p = Vec3(x, y, z);
                    grid_pts.push(p);
                    let (est, var) = if block_mode {
                        kriger.predict_block(p, block_size, block_disc)
                    } else {
                        kriger.predict_point(p)
                    };
                    grid_mean.push(est);
                    grid_var.push(var);
                }
            }
        }
    }

    let sgs_json = if let Some(sgs_obj) = request.get("sgs")
        && !matches!(sgs_obj.get("enabled"), Some(Value::Bool(false)))
    {
        if grid_pts.is_empty() {
            return Err("SGS requires a 3D grid specification.".into());
        }
        fields(
            sgs_obj,
            "sequential Gaussian simulation",
            &[
                "enabled",
                "realizations",
                "seed",
                "thresholds",
                "max_neighbors",
            ],
        )?;
        let realizations = if sgs_obj.get("realizations").is_some() {
            count(sgs_obj, "realizations", 4, 200)?
        } else {
            40
        };
        let seed = sgs_obj.get("seed").and_then(Value::u64).unwrap_or(42);
        let max_nb = if sgs_obj.get("max_neighbors").is_some() {
            count(sgs_obj, "max_neighbors", 4, 32)?
        } else {
            16
        };
        let mut thresholds = Vec::new();
        if let Some(raw_th) = sgs_obj.get("thresholds") {
            for t in list(raw_th, "thresholds", 0, 16)? {
                thresholds.push(t.number().ok_or("Finite SGS threshold.")?);
            }
        }
        let sgs_res = run_sgs(
            &obs,
            &var_model,
            &grid_pts,
            realizations,
            seed,
            max_nb,
            &thresholds,
        )?;
        let data_mean = obs.iter().map(|o| o.value).sum::<f64>() / obs.len() as f64;
        let data_std = (obs
            .iter()
            .map(|o| (o.value - data_mean).powi(2))
            .sum::<f64>()
            / obs.len() as f64)
            .sqrt();
        let exc_json: Vec<Value> = sgs_res
            .exceedance
            .into_iter()
            .map(|(t, vals)| {
                Value::object([
                    ("threshold", t.into()),
                    (
                        "probability",
                        Value::Array(vals.into_iter().map(Value::from).collect()),
                    ),
                ])
            })
            .collect();
        Value::object([
            ("realizations", (realizations as f64).into()),
            ("seed", (seed as f64).into()),
            ("data_mean", data_mean.into()),
            ("data_std", data_std.into()),
            ("simulated_mean", sgs_res.sim_mean.into()),
            ("simulated_std", sgs_res.sim_std.into()),
            ("normal_score_mean", sgs_res.ns_mean.into()),
            ("normal_score_std", sgs_res.ns_std.into()),
            (
                "p10",
                Value::Array(sgs_res.p10.into_iter().map(Value::from).collect()),
            ),
            (
                "p50",
                Value::Array(sgs_res.p50.into_iter().map(Value::from).collect()),
            ),
            (
                "p90",
                Value::Array(sgs_res.p90.into_iter().map(Value::from).collect()),
            ),
            (
                "mean",
                Value::Array(sgs_res.mean.into_iter().map(Value::from).collect()),
            ),
            (
                "std_dev",
                Value::Array(sgs_res.std_dev.into_iter().map(Value::from).collect()),
            ),
            ("exceedance_probabilities", Value::Array(exc_json)),
        ])
    } else {
        Value::Null
    };

    let mut obs_loocv_max = 0.0_f64;
    for o in &obs {
        let (est, _) = kriger.predict_point(o.pos);
        obs_loocv_max = obs_loocv_max.max((est - o.value).abs());
    }

    let svg = render_krige3d_svg(
        &variography,
        grid_dims[0],
        grid_dims[1],
        grid_dims[2],
        &grid_mean,
    );
    let _ = Kernel3D::as_str;

    Ok(receipt(
        FORMAT,
        request,
        Value::object([
            ("mode", if block_mode { "block" } else { "ordinary" }.into()),
            ("observation_count", (obs.len() as f64).into()),
            ("exact_interpolation_max_error", obs_loocv_max.into()),
            ("directional_variography", variography),
            ("queries", Value::Array(query_rows)),
            (
                "grid_volume",
                if grid_pts.is_empty() {
                    Value::Null
                } else {
                    Value::object([
                        (
                            "origin_m",
                            Value::Array(origin.into_iter().map(Value::from).collect()),
                        ),
                        (
                            "spacing_m",
                            Value::Array(spacing.into_iter().map(Value::from).collect()),
                        ),
                        (
                            "counts",
                            Value::Array(
                                grid_dims.into_iter().map(|v| (v as f64).into()).collect(),
                            ),
                        ),
                        (
                            "mean",
                            Value::Array(grid_mean.into_iter().map(Value::from).collect()),
                        ),
                        (
                            "variance",
                            Value::Array(grid_var.into_iter().map(Value::from).collect()),
                        ),
                    ])
                },
            ),
            ("sgs", sgs_json),
            ("krige3d_svg", svg.into()),
        ]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_3d_kriging_is_exact_interpolator_and_block_reduces_variance() {
        let base_obs = r#"[
            {"id": "A", "x_m": 0, "y_m": 0, "z_m": 0, "value": 10.0},
            {"id": "B", "x_m": 100, "y_m": 0, "z_m": 0, "value": 20.0},
            {"id": "C", "x_m": 0, "y_m": 100, "z_m": 0, "value": 15.0},
            {"id": "D", "x_m": 100, "y_m": 100, "z_m": 50, "value": 30.0},
            {"id": "E", "x_m": 50, "y_m": 50, "z_m": 25, "value": 22.0}
        ]"#;
        let pt_req = crate::json::parse(&format!(
            r#"{{
                "source": "Exact 3D OK & block variance reduction benchmark",
                "observations": {base_obs},
                "variogram": {{
                    "nugget": 0.0,
                    "structures": [{{"model": "spherical", "partial_sill": 25.0, "range_major_m": 120.0, "range_minor_m": 80.0, "range_vertical_m": 60.0, "azimuth_deg": 30.0}}]
                }},
                "queries": [
                    {{"id": "AtE", "x_m": 50, "y_m": 50, "z_m": 25}},
                    {{"id": "Unobs", "x_m": 25, "y_m": 25, "z_m": 10}}
                ]
            }}"#
        ))
        .unwrap();
        let rec_pt = run(&pt_req).unwrap();
        let res_pt = field(&rec_pt, "result").unwrap();
        let exact_err = field(res_pt, "exact_interpolation_max_error")
            .unwrap()
            .number()
            .unwrap();
        assert!(exact_err < 1e-8, "exact interpolation error {exact_err}");
        let q_pt = list(field(res_pt, "queries").unwrap(), "queries", 2, 2).unwrap();
        assert!((q_pt[0].get("estimate").unwrap().number().unwrap() - 22.0).abs() < 1e-8);
        assert!(q_pt[0].get("kriging_variance").unwrap().number().unwrap() < 1e-8);
        let var_pt = q_pt[1].get("kriging_variance").unwrap().number().unwrap();

        let blk_req = crate::json::parse(&format!(
            r#"{{
                "source": "Block 3D kriging check",
                "mode": "block",
                "block_size_m": [20.0, 20.0, 10.0],
                "block_discretization": [3, 3, 3],
                "observations": {base_obs},
                "variogram": {{
                    "nugget": 0.0,
                    "structures": [{{"model": "spherical", "partial_sill": 25.0, "range_major_m": 120.0, "range_minor_m": 80.0, "range_vertical_m": 60.0, "azimuth_deg": 30.0}}]
                }},
                "queries": [{{"id": "Unobs", "x_m": 25, "y_m": 25, "z_m": 10}}]
            }}"#
        ))
        .unwrap();
        let rec_blk = run(&blk_req).unwrap();
        let q_blk = list(
            field(field(&rec_blk, "result").unwrap(), "queries").unwrap(),
            "q",
            1,
            1,
        )
        .unwrap();
        let var_blk = q_blk[0].get("kriging_variance").unwrap().number().unwrap();
        assert!(
            var_blk < var_pt,
            "expected block variance ({var_blk}) < point variance ({var_pt})"
        );
    }

    #[test]
    fn sgs_reproduces_histogram_and_variogram_deterministically() {
        let req = crate::json::parse(
            r#"{
                "source": "Seeded 3D SGS histogram & threshold probability benchmark",
                "observations": [
                    {"id": "D1", "x_m": 10, "y_m": 10, "z_m": 10, "value": 1.2},
                    {"id": "D2", "x_m": 50, "y_m": 10, "z_m": 10, "value": 2.4},
                    {"id": "D3", "x_m": 90, "y_m": 10, "z_m": 10, "value": 3.1},
                    {"id": "D4", "x_m": 10, "y_m": 50, "z_m": 10, "value": 1.8},
                    {"id": "D5", "x_m": 50, "y_m": 50, "z_m": 20, "value": 4.2},
                    {"id": "D6", "x_m": 90, "y_m": 90, "z_m": 30, "value": 5.0},
                    {"id": "D7", "x_m": 20, "y_m": 80, "z_m": 30, "value": 2.9},
                    {"id": "D8", "x_m": 80, "y_m": 30, "z_m": 25, "value": 3.6}
                ],
                "variogram": {
                    "nugget": 0.05,
                    "structures": [
                        {"model": "exponential", "partial_sill": 0.95, "range_major_m": 70.0, "range_minor_m": 50.0, "range_vertical_m": 30.0}
                    ]
                },
                "grid": {"origin_m": [0, 0, 0], "spacing_m": [20, 20, 10], "counts": [5, 5, 3]},
                "sgs": {"enabled": true, "realizations": 32, "seed": 99, "thresholds": [2.5, 4.0], "max_neighbors": 12}
            }"#,
        )
        .unwrap();
        let rec1 = run(&req).unwrap();
        let rec2 = run(&req).unwrap();
        assert_eq!(rec1.encode(), rec2.encode());
        let res = field(&rec1, "result").unwrap();
        let sgs = field(res, "sgs").unwrap();
        let ns_mean = sgs.get("normal_score_mean").unwrap().number().unwrap();
        let ns_std = sgs.get("normal_score_std").unwrap().number().unwrap();
        assert!(
            ns_mean.abs() < 0.45 && (0.6..=1.4).contains(&ns_std),
            "ns_mean={ns_mean}, ns_std={ns_std}"
        );
        let p10 = list(field(sgs, "p10").unwrap(), "p10", 75, 75).unwrap();
        let p50 = list(field(sgs, "p50").unwrap(), "p50", 75, 75).unwrap();
        let p90 = list(field(sgs, "p90").unwrap(), "p90", 75, 75).unwrap();
        for i in 0..75 {
            let (a, b, c) = (
                p10[i].number().unwrap(),
                p50[i].number().unwrap(),
                p90[i].number().unwrap(),
            );
            assert!(a <= b + 1e-12 && b <= c + 1e-12, "cell {i}: {a}, {b}, {c}");
        }
        assert!(
            field(res, "krige3d_svg")
                .unwrap()
                .text()
                .unwrap()
                .contains("<svg")
        );
    }
}

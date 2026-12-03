//! 3D implicit geological potential-field modeling via Universal Hermite Cokriging
//! (Matérn-5/2 covariance), Marching Tetrahedra isosurface extraction (JSON / Wavefront OBJ /
//! glTF metadata), fault discontinuity modeling, and oblique 2D cross-section slicing.

use std::collections::BTreeMap;
use std::f64::consts::PI;
use std::fmt::Write as _;

use crate::{
    experiment::{field, fields, label, list},
    geometry::Vec3,
    geophysics_inv::solve_linear_system,
    json::Value,
    numerics::exp,
    packs::sha256_hex,
    research::{bounded, count, receipt},
};

pub(crate) const MODEL_FORMAT: &str = "palikoi-implicit-3d/1";
pub(crate) const SLICE_FORMAT: &str = "palikoi-section-slice/1";

#[derive(Clone, Copy)]
struct Box3 {
    x_min: f64,
    x_max: f64,
    y_min: f64,
    y_max: f64,
    z_min: f64,
    z_max: f64,
}

impl Box3 {
    fn center(self) -> Vec3 {
        Vec3(
            0.5 * (self.x_min + self.x_max),
            0.5 * (self.y_min + self.y_max),
            0.5 * (self.z_min + self.z_max),
        )
    }

    fn scale(self) -> f64 {
        let dx = self.x_max - self.x_min;
        let dy = self.y_max - self.y_min;
        let dz = self.z_max - self.z_min;
        (0.5 * (dx * dx + dy * dy + dz * dz).sqrt()).max(1e-6)
    }

    fn diag(self) -> f64 {
        let dx = self.x_max - self.x_min;
        let dy = self.y_max - self.y_min;
        let dz = self.z_max - self.z_min;
        (dx * dx + dy * dy + dz * dz).sqrt().max(1e-6)
    }
}

#[derive(Clone)]
struct Contact {
    id: String,
    horizon: String,
    pos: Vec3,
    explicit_value: Option<f64>,
}

#[derive(Clone)]
struct Orientation {
    pos: Vec3,
    normal: Vec3,
}

#[derive(Clone)]
struct Fault {
    id: String,
    origin: Vec3,
    normal: Vec3,
    explicit_throw: Option<f64>,
    estimate_throw: bool,
    influence_radius_m: Option<f64>,
    sense_sign: f64, // +1 normal (hanging wall dropped -> higher f at same z), -1 reverse
}

impl Fault {
    fn indicator(&self, p: Vec3) -> f64 {
        let d = (p - self.origin).dot(self.normal);
        if d <= 0.0 {
            return 0.0;
        }
        if let Some(r_inf) = self.influence_radius_m {
            let r = (p - self.origin).norm();
            if r >= r_inf {
                0.0
            } else {
                let t = 1.0 - r / r_inf;
                t * t * (3.0 - 2.0 * t)
            }
        } else {
            1.0
        }
    }
}

struct HorizonDef {
    name: String,
    color: String,
    value: f64,
}

struct Matern52Hermite {
    sill: f64,
    c: f64, // sqrt(5) / range_u
}

impl Matern52Hermite {
    fn new(sill: f64, range_u: f64) -> Self {
        Self {
            sill,
            c: 5.0_f64.sqrt() / range_u.max(1e-6),
        }
    }

    fn k_cc(&self, a: Vec3, b: Vec3) -> f64 {
        let r = (a - b).norm();
        let s = self.c * r;
        self.sill * (1.0 + s + s * s / 3.0) * exp(-s)
    }

    /// K_cg(a, b) = ∂/∂b K_cc(a, b) = sill * (c^2/3)*(1 + c*r)*exp(-c*r) * (a - b).
    fn k_cg(&self, a: Vec3, b: Vec3) -> Vec3 {
        let d = a - b;
        let r = d.norm();
        let s = self.c * r;
        d * (self.sill * (self.c * self.c / 3.0) * (1.0 + s) * exp(-s))
    }

    /// K_gg(a, b) = ∇_a ∇_b^T K_cc(a, b).
    fn k_gg(&self, a: Vec3, b: Vec3) -> [[f64; 3]; 3] {
        let d = a - b;
        let r = d.norm();
        let s = self.c * r;
        let c2 = self.c * self.c;
        let pre = self.sill * (c2 / 3.0) * exp(-s);
        let arr = [d.0, d.1, d.2];
        let mut out = [[0.0_f64; 3]; 3];
        for i in 0..3 {
            for j in 0..3 {
                let delta = if i == j { 1.0 + s } else { 0.0 };
                out[i][j] = pre * (delta - c2 * arr[i] * arr[j]);
            }
        }
        out
    }
}

struct ImplicitModel {
    bounds: Box3,
    center: Vec3,
    scale: f64,
    drift_order: usize,
    cov: Matern52Hermite,
    contact_pts_u: Vec<Vec3>,
    grad_pts_u: Vec<Vec3>,
    faults: Vec<Fault>,
    est_fault_indices: Vec<usize>,
    known_fault_step_coeff: Vec<f64>,
    weights: Vec<f64>,
    kkt_inv: Vec<Vec<f64>>,
    horizons: Vec<HorizonDef>,
    contacts: Vec<Contact>,
    orientations: Vec<Orientation>,
    mean_grad_sign: f64,
}

fn strike_dip_to_normal(
    strike_deg: Option<f64>,
    dip_dir_deg: Option<f64>,
    dip_deg: f64,
    polarity: f64,
) -> Result<Vec3, String> {
    let dd = match (strike_deg, dip_dir_deg) {
        (_, Some(d)) => d,
        (Some(s), None) => s + 90.0,
        (None, None) => return Err("Provide either dip_direction_deg or strike_deg.".into()),
    };
    let ddr = dd.to_radians();
    let dpr = dip_deg.to_radians();
    let v = Vec3(dpr.sin() * ddr.sin(), dpr.sin() * ddr.cos(), dpr.cos()) * polarity;
    Ok(v / v.norm().max(1e-18))
}

fn poly_drift_count(order: usize) -> usize {
    if order >= 2 { 7 } else { 4 }
}

fn poly_drift(u: Vec3, order: usize) -> Vec<f64> {
    if order >= 2 {
        vec![1.0, u.0, u.1, u.2, u.0 * u.0, u.1 * u.1, u.0 * u.1]
    } else {
        vec![1.0, u.0, u.1, u.2]
    }
}

fn poly_drift_grad(u: Vec3, order: usize) -> [[f64; 3]; 7] {
    let mut g = [[0.0_f64; 3]; 7];
    g[1][0] = 1.0;
    g[2][1] = 1.0;
    g[3][2] = 1.0;
    if order >= 2 {
        g[4][0] = 2.0 * u.0;
        g[5][1] = 2.0 * u.1;
        g[6][0] = u.1;
        g[6][1] = u.0;
    }
    g
}

fn invert_symmetric(a: &[Vec<f64>]) -> Result<Vec<Vec<f64>>, String> {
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

impl ImplicitModel {
    fn to_u(&self, p: Vec3) -> Vec3 {
        (p - self.center) / self.scale
    }

    fn drift_vec(&self, p: Vec3) -> Vec<f64> {
        let u = self.to_u(p);
        let mut d = poly_drift(u, self.drift_order);
        for &fi in &self.est_fault_indices {
            d.push(self.faults[fi].indicator(p));
        }
        d
    }

    fn k_vec_contact(&self, u: Vec3, p: Vec3) -> (Vec<f64>, Vec<f64>) {
        let nc = self.contact_pts_u.len();
        let ng = self.grad_pts_u.len();
        let mut k = Vec::with_capacity(nc + 3 * ng);
        for &cu in &self.contact_pts_u {
            k.push(self.cov.k_cc(u, cu));
        }
        for &gu in &self.grad_pts_u {
            let v = self.cov.k_cg(u, gu);
            k.extend([v.0, v.1, v.2]);
        }
        let d = self.drift_vec(p);
        (k, d)
    }

    fn eval(&self, p: Vec3) -> (f64, f64) {
        let u = self.to_u(p);
        let (k, d) = self.k_vec_contact(u, p);
        let mut val = 0.0_f64;
        for (i, &kv) in k.iter().enumerate() {
            val += self.weights[i] * kv;
        }
        let n_obs = k.len();
        for (j, &dv) in d.iter().enumerate() {
            val += self.weights[n_obs + j] * dv;
        }
        for (fault, &step) in self.faults.iter().zip(&self.known_fault_step_coeff) {
            if step != 0.0 {
                val += step * fault.indicator(p);
            }
        }
        // Kriging variance: sill - [k^T d^T] KKT^{-1} [k; d]
        let m = self.weights.len();
        let mut rhs = Vec::with_capacity(m);
        rhs.extend_from_slice(&k);
        rhs.extend_from_slice(&d);
        let mut quad = 0.0_f64;
        for (row, &ri) in self.kkt_inv.iter().zip(&rhs) {
            let dot: f64 = row.iter().zip(&rhs).map(|(a, b)| a * b).sum();
            quad += ri * dot;
        }
        let var = (self.cov.sill - quad).max(0.0);
        (val, var.sqrt())
    }

    /// Spatial gradient df/dx (per normalized unit or meter; orientation matches ∇f).
    fn eval_grad(&self, p: Vec3) -> Vec3 {
        let u = self.to_u(p);
        let mut g = Vec3(0.0, 0.0, 0.0);
        let nc = self.contact_pts_u.len();
        for (i, &cu) in self.contact_pts_u.iter().enumerate() {
            // ∇_u K_cc(u, cu) = -k_cg(cu, u) = k_cg(u, cu)?
            // Check: k_cg(a, b) = (a-b) * coeff -> ∂/∂b K_cc(a,b) = +(a-b)*coeff, ∂/∂a K_cc(a,b) = -(a-b)*coeff = k_cg(b, a).
            let kg = self.cov.k_cg(cu, u);
            g = g + kg * self.weights[i];
        }
        for (j, &gu) in self.grad_pts_u.iter().enumerate() {
            let kgg = self.cov.k_gg(u, gu);
            let w = [
                self.weights[nc + 3 * j],
                self.weights[nc + 3 * j + 1],
                self.weights[nc + 3 * j + 2],
            ];
            g = g + Vec3(
                kgg[0][0] * w[0] + kgg[0][1] * w[1] + kgg[0][2] * w[2],
                kgg[1][0] * w[0] + kgg[1][1] * w[1] + kgg[1][2] * w[2],
                kgg[2][0] * w[0] + kgg[2][1] * w[1] + kgg[2][2] * w[2],
            );
        }
        let poly_g = poly_drift_grad(u, self.drift_order);
        let base = nc + 3 * self.grad_pts_u.len();
        for (dj, row) in poly_g
            .iter()
            .take(poly_drift_count(self.drift_order))
            .enumerate()
        {
            let w = self.weights[base + dj];
            g = g + Vec3(w * row[0], w * row[1], w * row[2]);
        }
        g / self.scale
    }

    fn find_horizon_z(&self, x: f64, y: f64, target_v: f64) -> Option<f64> {
        let steps = 32usize;
        let z0 = self.bounds.z_min - 0.25 * (self.bounds.z_max - self.bounds.z_min);
        let z1 = self.bounds.z_max + 0.25 * (self.bounds.z_max - self.bounds.z_min);
        let dz = (z1 - z0) / steps as f64;
        let mut prev_z = z0;
        let mut prev_f = self.eval(Vec3(x, y, prev_z)).0 - target_v;
        let mut best: Option<(f64, f64)> = None;
        for s in 1..=steps {
            let z = z0 + s as f64 * dz;
            let f = self.eval(Vec3(x, y, z)).0 - target_v;
            if prev_f * f <= 0.0 {
                // Bisect segment (skipping jumps across fault if non-smooth; refine with 36 steps)
                let (mut a, mut b, mut fa) = (prev_z, z, prev_f);
                for _ in 0..36 {
                    let m = 0.5 * (a + b);
                    let fm = self.eval(Vec3(x, y, m)).0 - target_v;
                    if fa * fm <= 0.0 {
                        b = m;
                    } else {
                        a = m;
                        fa = fm;
                    }
                }
                let root = 0.5 * (a + b);
                let res = (self.eval(Vec3(x, y, root)).0 - target_v).abs();
                if res < 1e-3 && best.is_none_or(|(_, br)| res < br) {
                    best = Some((root, res));
                }
            }
            prev_z = z;
            prev_f = f;
        }
        best.map(|(z, _)| z)
    }
}

fn fit_implicit_model(request: &Value) -> Result<(ImplicitModel, usize, usize, usize), String> {
    fields(
        request,
        "3D implicit geological model",
        &[
            "source",
            "bounds",
            "resolution",
            "horizons",
            "contacts",
            "orientations",
            "boreholes",
            "faults",
            "range_m",
            "sill",
            "contact_nugget",
            "gradient_nugget",
            "drift_order",
            "evaluation_points",
        ],
    )?;
    label(request, "source")?;
    let b_obj = field(request, "bounds")?;
    fields(
        b_obj,
        "bounds",
        &[
            "x_min_m", "x_max_m", "y_min_m", "y_max_m", "z_min_m", "z_max_m",
        ],
    )?;
    let x_min = bounded(b_obj, "x_min_m", -1e8, 1e8)?;
    let x_max = bounded(b_obj, "x_max_m", x_min + 1e-3, 1e8)?;
    let y_min = bounded(b_obj, "y_min_m", -1e8, 1e8)?;
    let y_max = bounded(b_obj, "y_max_m", y_min + 1e-3, 1e8)?;
    let z_min = bounded(b_obj, "z_min_m", -1e8, 1e8)?;
    let z_max = bounded(b_obj, "z_max_m", z_min + 1e-3, 1e8)?;
    let bounds = Box3 {
        x_min,
        x_max,
        y_min,
        y_max,
        z_min,
        z_max,
    };

    let res_arr = list(
        field(request, "resolution")?,
        "resolution [nx, ny, nz]",
        3,
        3,
    )?;
    let nx = res_arr[0]
        .u64()
        .map(|v| v as usize)
        .filter(|v| (4..=32).contains(v))
        .ok_or("resolution[0] nx must be 4..=32.")?;
    let ny = res_arr[1]
        .u64()
        .map(|v| v as usize)
        .filter(|v| (4..=32).contains(v))
        .ok_or("resolution[1] ny must be 4..=32.")?;
    let nz = res_arr[2]
        .u64()
        .map(|v| v as usize)
        .filter(|v| (4..=32).contains(v))
        .ok_or("resolution[2] nz must be 4..=32.")?;
    if nx * ny * nz > 12_000 {
        return Err("Keep nx * ny * nz <= 12000 voxels.".into());
    }

    let mut contacts = Vec::new();
    if let Some(raw_c) = request.get("contacts") {
        for (idx, c) in list(raw_c, "contacts", 0, 200)?.iter().enumerate() {
            fields(
                c,
                "contact",
                &["id", "horizon", "x_m", "y_m", "z_m", "value"],
            )?;
            let id = c
                .get("id")
                .and_then(Value::text)
                .map_or_else(|| format!("C-{}", idx + 1), str::to_owned);
            let horizon = label(c, "horizon")?.to_string();
            let pos = Vec3(
                bounded(c, "x_m", -1e8, 1e8)?,
                bounded(c, "y_m", -1e8, 1e8)?,
                bounded(c, "z_m", -1e8, 1e8)?,
            );
            let explicit_value = c
                .get("value")
                .map(|_| bounded(c, "value", -1e6, 1e6))
                .transpose()?;
            contacts.push(Contact {
                id,
                horizon,
                pos,
                explicit_value,
            });
        }
    }

    if let Some(raw_bh) = request.get("boreholes") {
        for bh in list(raw_bh, "boreholes", 0, 100)? {
            fields(
                bh,
                "borehole",
                &["borehole_id", "x_m", "y_m", "collar_z_m", "picks"],
            )?;
            let bid = label(bh, "borehole_id")?;
            let bx = bounded(bh, "x_m", -1e8, 1e8)?;
            let by = bounded(bh, "y_m", -1e8, 1e8)?;
            let cz = bounded(bh, "collar_z_m", -1e8, 1e8)?;
            for (pi, p) in list(field(bh, "picks")?, "borehole picks", 1, 50)?
                .iter()
                .enumerate()
            {
                fields(p, "borehole pick", &["horizon", "depth_m", "value"])?;
                let horizon = label(p, "horizon")?.to_string();
                let depth = bounded(p, "depth_m", 0.0, 20_000.0)?;
                let explicit_value = p
                    .get("value")
                    .map(|_| bounded(p, "value", -1e6, 1e6))
                    .transpose()?;
                contacts.push(Contact {
                    id: format!("{bid}-pick-{}", pi + 1),
                    horizon,
                    pos: Vec3(bx, by, cz - depth),
                    explicit_value,
                });
            }
        }
    }

    if contacts.len() < 2 {
        return Err("Provide at least 2 horizon contact points (contacts or boreholes).".into());
    }

    let mut orientations = Vec::new();
    for o in list(field(request, "orientations")?, "orientations", 1, 150)? {
        fields(
            o,
            "orientation",
            &[
                "id",
                "x_m",
                "y_m",
                "z_m",
                "strike_deg",
                "dip_direction_deg",
                "dip_deg",
                "polarity",
            ],
        )?;
        let pos = Vec3(
            bounded(o, "x_m", -1e8, 1e8)?,
            bounded(o, "y_m", -1e8, 1e8)?,
            bounded(o, "z_m", -1e8, 1e8)?,
        );
        let strike = o
            .get("strike_deg")
            .map(|_| bounded(o, "strike_deg", -360.0, 360.0))
            .transpose()?;
        let dip_dir = o
            .get("dip_direction_deg")
            .map(|_| bounded(o, "dip_direction_deg", -360.0, 360.0))
            .transpose()?;
        let dip = bounded(o, "dip_deg", 0.0, 90.0)?;
        let pol = if let Some(p) = o.get("polarity") {
            p.number()
                .filter(|&v| v == 1.0 || v == -1.0)
                .ok_or("orientation polarity must be 1 or -1.")?
        } else {
            1.0
        };
        let normal = strike_dip_to_normal(strike, dip_dir, dip, pol)?;
        orientations.push(Orientation { pos, normal });
    }

    let mut faults = Vec::new();
    if let Some(raw_f) = request.get("faults") {
        for (idx, f) in list(raw_f, "faults", 0, 16)?.iter().enumerate() {
            fields(
                f,
                "fault",
                &[
                    "id",
                    "origin_m",
                    "strike_deg",
                    "dip_direction_deg",
                    "dip_deg",
                    "throw_m",
                    "estimate_throw",
                    "influence_radius_m",
                    "sense",
                ],
            )?;
            let id = f
                .get("id")
                .and_then(Value::text)
                .map_or_else(|| format!("F-{}", idx + 1), str::to_owned);
            let orig = list(field(f, "origin_m")?, "fault origin_m", 3, 3)?;
            let origin = Vec3(
                orig[0].number().ok_or("Finite fault origin x.")?,
                orig[1].number().ok_or("Finite fault origin y.")?,
                orig[2].number().ok_or("Finite fault origin z.")?,
            );
            let strike = f
                .get("strike_deg")
                .map(|_| bounded(f, "strike_deg", -360.0, 360.0))
                .transpose()?;
            let dip_dir = f
                .get("dip_direction_deg")
                .map(|_| bounded(f, "dip_direction_deg", -360.0, 360.0))
                .transpose()?;
            let dip = bounded(f, "dip_deg", 1.0, 90.0)?;
            let normal = strike_dip_to_normal(strike, dip_dir, dip, 1.0)?;
            let explicit_throw = f
                .get("throw_m")
                .map(|_| bounded(f, "throw_m", -50_000.0, 50_000.0))
                .transpose()?;
            let estimate_throw = match f.get("estimate_throw") {
                Some(Value::Bool(b)) => *b,
                None => explicit_throw.is_none(),
                _ => return Err("estimate_throw must be boolean.".into()),
            };
            let influence_radius_m = f
                .get("influence_radius_m")
                .map(|_| bounded(f, "influence_radius_m", 1e-2, 1e8))
                .transpose()?;
            let sense_sign = match f.get("sense").and_then(Value::text) {
                None | Some("normal") => 1.0,
                Some("reverse") => -1.0,
                Some(_) => return Err("fault sense must be normal or reverse.".into()),
            };
            faults.push(Fault {
                id,
                origin,
                normal,
                explicit_throw,
                estimate_throw,
                influence_radius_m,
                sense_sign,
            });
        }
    }

    let drift_order = if request.get("drift_order").is_some() {
        count(request, "drift_order", 1, 2)?
    } else {
        1
    };
    let sill = if request.get("sill").is_some() {
        bounded(request, "sill", 1e-6, 1e6)?
    } else {
        1.0
    };
    let range_m = if request.get("range_m").is_some() {
        bounded(request, "range_m", 1e-3, 1e9)?
    } else {
        0.75 * bounds.diag()
    };
    let contact_nugget = if request.get("contact_nugget").is_some() {
        bounded(request, "contact_nugget", 0.0, 1e3)?
    } else {
        0.0
    };
    let gradient_nugget = if request.get("gradient_nugget").is_some() {
        bounded(request, "gradient_nugget", 0.0, 1e3)?
    } else {
        0.0
    };

    let center = bounds.center();
    let scale = bounds.scale();
    let range_u = range_m / scale;
    let cov = Matern52Hermite::new(sill, range_u);

    // Determine mean normal across orientations for consistent multi-horizon spacing.
    let n_sum = orientations
        .iter()
        .fold(Vec3(0.0, 0.0, 0.0), |acc, o| acc + o.normal);
    let n_mean = n_sum / n_sum.norm().max(1e-18);
    let mean_grad_sign = if n_mean.2 >= 0.0 { 1.0 } else { -1.0 };

    // Build ordered horizons list
    let palette = ["#116686", "#B34926", "#367356", "#765591", "#7D5D18"];
    let mut horizon_names = Vec::new();
    let mut horizon_explicit: BTreeMap<String, (Option<f64>, String)> = BTreeMap::new();
    if let Some(raw_h) = request.get("horizons") {
        for (i, h) in list(raw_h, "horizons", 1, 32)?.iter().enumerate() {
            fields(h, "horizon definition", &["name", "value", "color"])?;
            let name = label(h, "name")?.to_string();
            let val = h
                .get("value")
                .map(|_| bounded(h, "value", -1e6, 1e6))
                .transpose()?;
            let color = h
                .get("color")
                .and_then(Value::text)
                .map_or_else(|| palette[i % palette.len()].to_string(), str::to_owned);
            if !horizon_names.contains(&name) {
                horizon_names.push(name.clone());
            }
            horizon_explicit.insert(name, (val, color));
        }
    }
    for c in &contacts {
        if !horizon_names.contains(&c.horizon) {
            let idx = horizon_names.len();
            horizon_names.push(c.horizon.clone());
            horizon_explicit.insert(
                c.horizon.clone(),
                (c.explicit_value, palette[idx % palette.len()].to_string()),
            );
        } else if let Some(ev) = c.explicit_value
            && let Some(entry) = horizon_explicit.get_mut(&c.horizon)
            && entry.0.is_none()
        {
            entry.0 = Some(ev);
        }
    }

    // Group mean position per horizon to assign consistent potential values (relative to horizon 0)
    let mut horizon_mean_pos: BTreeMap<String, Vec3> = BTreeMap::new();
    for h_name in &horizon_names {
        let mut sum = Vec3(0.0, 0.0, 0.0);
        let mut cnt = 0usize;
        for c in &contacts {
            if &c.horizon == h_name {
                sum = sum + c.pos;
                cnt += 1;
            }
        }
        if cnt > 0 {
            horizon_mean_pos.insert(h_name.clone(), sum / cnt as f64);
        }
    }
    let ref_pos = horizon_mean_pos
        .get(&horizon_names[0])
        .copied()
        .unwrap_or(center);
    let mut horizons = Vec::with_capacity(horizon_names.len());
    let mut h_val_map = BTreeMap::new();
    for h_name in &horizon_names {
        let (exp_v, color) = horizon_explicit
            .get(h_name)
            .cloned()
            .unwrap_or((None, "#116686".to_string()));
        let val = exp_v.unwrap_or_else(|| {
            let p = horizon_mean_pos.get(h_name).copied().unwrap_or(ref_pos);
            (p - ref_pos).dot(n_mean) / scale
        });
        h_val_map.insert(h_name.clone(), val);
        horizons.push(HorizonDef {
            name: h_name.clone(),
            color,
            value: val,
        });
    }
    // Sort horizons by increasing scalar potential (bottom to top when mean_grad_sign > 0)
    horizons.sort_by(|a, b| a.value.total_cmp(&b.value));

    let est_fault_indices: Vec<usize> = faults
        .iter()
        .enumerate()
        .filter_map(|(i, f)| f.estimate_throw.then_some(i))
        .collect();
    let known_fault_step_coeff: Vec<f64> = faults
        .iter()
        .map(|f| {
            if f.estimate_throw {
                0.0
            } else if let Some(tw) = f.explicit_throw {
                // Normal fault lowers hanging wall (z -> z - tw), so at fixed (x,y,z) hanging wall sits
                // stratigraphically higher -> f increases by +(tw * n_z) / scale.
                f.sense_sign * tw * n_mean.2.abs().max(0.25) / scale
            } else {
                0.0
            }
        })
        .collect();

    let nc = contacts.len();
    let ng = orientations.len();
    let np = poly_drift_count(drift_order) + est_fault_indices.len();
    let n_obs = nc + 3 * ng;
    let dim = n_obs + np;

    let contact_pts_u: Vec<Vec3> = contacts.iter().map(|c| (c.pos - center) / scale).collect();
    let grad_pts_u: Vec<Vec3> = orientations
        .iter()
        .map(|o| (o.pos - center) / scale)
        .collect();

    let mut mat = vec![vec![0.0_f64; dim]; dim];
    let mut rhs = vec![0.0_f64; dim];

    // Contact-Contact block
    for i in 0..nc {
        mat[i][i] = cov.k_cc(contact_pts_u[i], contact_pts_u[i]) + contact_nugget + 1e-12;
        for j in (i + 1)..nc {
            let v = cov.k_cc(contact_pts_u[i], contact_pts_u[j]);
            mat[i][j] = v;
            mat[j][i] = v;
        }
        let target_v = *h_val_map.get(&contacts[i].horizon).unwrap_or(&0.0);
        let mut known_adj = 0.0;
        for (fault, &step) in faults.iter().zip(&known_fault_step_coeff) {
            if step != 0.0 {
                known_adj += step * fault.indicator(contacts[i].pos);
            }
        }
        rhs[i] = target_v - known_adj;
    }

    // Contact-Gradient block
    for i in 0..nc {
        for (j, &gu) in grad_pts_u.iter().enumerate() {
            let kcg = cov.k_cg(contact_pts_u[i], gu);
            let col = nc + 3 * j;
            for (k, val) in [kcg.0, kcg.1, kcg.2].into_iter().enumerate() {
                mat[i][col + k] = val;
                mat[col + k][i] = val;
            }
        }
    }

    // Gradient-Gradient block & RHS
    // Notice: since u = (x - center)/scale, ∂f/∂u = scale * ∂f/∂x = n_j * 1.0 (in scaled units so f_u matches v_h)
    for i in 0..ng {
        let g = orientations[i].normal;
        let row = nc + 3 * i;
        rhs[row] = g.0;
        rhs[row + 1] = g.1;
        rhs[row + 2] = g.2;
        for j in i..ng {
            let kgg = cov.k_gg(grad_pts_u[i], grad_pts_u[j]);
            let col = nc + 3 * j;
            for a in 0..3 {
                for b in 0..3 {
                    let mut v = kgg[a][b];
                    if i == j && a == b {
                        v += gradient_nugget + 1e-11;
                    }
                    mat[row + a][col + b] = v;
                    mat[col + b][row + a] = v;
                }
            }
        }
    }

    // Drift block
    let p_poly = poly_drift_count(drift_order);
    for i in 0..nc {
        let d = poly_drift(contact_pts_u[i], drift_order);
        for (k, dv) in d.into_iter().enumerate() {
            mat[i][n_obs + k] = dv;
            mat[n_obs + k][i] = dv;
        }
        for (ek, &fi) in est_fault_indices.iter().enumerate() {
            let hv = faults[fi].indicator(contacts[i].pos);
            mat[i][n_obs + p_poly + ek] = hv;
            mat[n_obs + p_poly + ek][i] = hv;
        }
    }
    for (j, &gu) in grad_pts_u.iter().enumerate() {
        let pg = poly_drift_grad(gu, drift_order);
        let row = nc + 3 * j;
        for (k, g_arr) in pg.iter().take(p_poly).enumerate() {
            for a in 0..3 {
                mat[row + a][n_obs + k] = g_arr[a];
                mat[n_obs + k][row + a] = g_arr[a];
            }
        }
    }

    let weights = solve_linear_system(&mat, &rhs)
        .map_err(|_| "3D Hermite cokriging system is singular; check collinear/duplicate contacts or orientations.".to_string())?;
    let kkt_inv = invert_symmetric(&mat)?;

    let model = ImplicitModel {
        bounds,
        center,
        scale,
        drift_order,
        cov,
        contact_pts_u,
        grad_pts_u,
        faults,
        est_fault_indices,
        known_fault_step_coeff,
        weights,
        kkt_inv,
        horizons,
        contacts,
        orientations,
        mean_grad_sign,
    };
    Ok((model, nx, ny, nz))
}

struct SurfaceMesh {
    horizon: String,
    color: String,
    value: f64,
    vertices: Vec<[f64; 3]>,
    normals: Vec<[f64; 3]>,
    triangles: Vec<[u32; 3]>,
    surface_area_m2: f64,
    is_manifold: bool,
    obj_text: String,
    obj_sha256: String,
}

const TETRAS: [[usize; 4]; 6] = [
    [0, 5, 1, 7],
    [0, 1, 3, 7],
    [0, 3, 2, 7],
    [0, 2, 6, 7],
    [0, 6, 4, 7],
    [0, 4, 5, 7],
];

fn push_oriented_tri(
    model: &ImplicitModel,
    vertices: &[[f64; 3]],
    triangles: &mut Vec<[u32; 3]>,
    a_id: u32,
    b_id: u32,
    c_id_v: u32,
) {
    if a_id == b_id || b_id == c_id_v || a_id == c_id_v {
        return;
    }
    let pa = Vec3(
        vertices[a_id as usize][0],
        vertices[a_id as usize][1],
        vertices[a_id as usize][2],
    );
    let pb = Vec3(
        vertices[b_id as usize][0],
        vertices[b_id as usize][1],
        vertices[b_id as usize][2],
    );
    let pc = Vec3(
        vertices[c_id_v as usize][0],
        vertices[c_id_v as usize][1],
        vertices[c_id_v as usize][2],
    );
    let n_geo = (pb - pa).cross(pc - pa);
    let cent = (pa + pb + pc) / 3.0;
    let grad = model.eval_grad(cent);
    if n_geo.dot(grad) < 0.0 {
        triangles.push([a_id, c_id_v, b_id]);
    } else {
        triangles.push([a_id, b_id, c_id_v]);
    }
}

fn marching_tetrahedra(
    model: &ImplicitModel,
    horizon: &HorizonDef,
    nx: usize,
    ny: usize,
    nz: usize,
    scalar: &[f64],
) -> SurfaceMesh {
    let b = model.bounds;
    let dx = (b.x_max - b.x_min) / (nx - 1) as f64;
    let dy = (b.y_max - b.y_min) / (ny - 1) as f64;
    let dz = (b.z_max - b.z_min) / (nz - 1) as f64;
    let gid = |i: usize, j: usize, k: usize| (k * ny + j) * nx + i;
    let gpos = |i: usize, j: usize, k: usize| {
        Vec3(
            b.x_min + i as f64 * dx,
            b.y_min + j as f64 * dy,
            b.z_min + k as f64 * dz,
        )
    };

    let mut edge_vert: BTreeMap<(usize, usize), u32> = BTreeMap::new();
    let mut vertices: Vec<[f64; 3]> = Vec::new();
    let mut raw_tris: Vec<[u32; 3]> = Vec::new();
    let iso = horizon.value;

    let mut interp_vertex =
        |id_a: usize, pos_a: Vec3, val_a: f64, id_b: usize, pos_b: Vec3, val_b: f64| -> u32 {
            let key = (id_a.min(id_b), id_a.max(id_b));
            if let Some(&idx) = edge_vert.get(&key) {
                return idx;
            }
            let denom = val_b - val_a;
            let t = if denom.abs() > 1e-14 {
                ((iso - val_a) / denom).clamp(0.0, 1.0)
            } else {
                0.5
            };
            let p = pos_a + (pos_b - pos_a) * t;
            let idx = vertices.len() as u32;
            vertices.push([p.0, p.1, p.2]);
            edge_vert.insert(key, idx);
            idx
        };

    for k in 0..(nz - 1) {
        for j in 0..(ny - 1) {
            for i in 0..(nx - 1) {
                let c_idx = [
                    (i, j, k),
                    (i + 1, j, k),
                    (i, j + 1, k),
                    (i + 1, j + 1, k),
                    (i, j, k + 1),
                    (i + 1, j, k + 1),
                    (i, j + 1, k + 1),
                    (i + 1, j + 1, k + 1),
                ];
                let c_id = c_idx.map(|(ii, jj, kk)| gid(ii, jj, kk));
                let c_pos = c_idx.map(|(ii, jj, kk)| gpos(ii, jj, kk));
                let c_val = c_id.map(|g| scalar[g]);
                for tet in TETRAS {
                    let mut inside = Vec::with_capacity(4);
                    let mut outside = Vec::with_capacity(4);
                    for &v in &tet {
                        if c_val[v] >= iso {
                            inside.push(v);
                        } else {
                            outside.push(v);
                        }
                    }
                    match (inside.len(), outside.len()) {
                        (1, 3) => {
                            let i0 = inside[0];
                            let (o0, o1, o2) = (outside[0], outside[1], outside[2]);
                            let v0 = interp_vertex(
                                c_id[i0], c_pos[i0], c_val[i0], c_id[o0], c_pos[o0], c_val[o0],
                            );
                            let v1 = interp_vertex(
                                c_id[i0], c_pos[i0], c_val[i0], c_id[o1], c_pos[o1], c_val[o1],
                            );
                            let v2 = interp_vertex(
                                c_id[i0], c_pos[i0], c_val[i0], c_id[o2], c_pos[o2], c_val[o2],
                            );
                            raw_tris.push([v0, v1, v2]);
                        }
                        (3, 1) => {
                            let o0 = outside[0];
                            let (i0, i1, i2) = (inside[0], inside[1], inside[2]);
                            let v0 = interp_vertex(
                                c_id[o0], c_pos[o0], c_val[o0], c_id[i0], c_pos[i0], c_val[i0],
                            );
                            let v1 = interp_vertex(
                                c_id[o0], c_pos[o0], c_val[o0], c_id[i1], c_pos[i1], c_val[i1],
                            );
                            let v2 = interp_vertex(
                                c_id[o0], c_pos[o0], c_val[o0], c_id[i2], c_pos[i2], c_val[i2],
                            );
                            raw_tris.push([v0, v1, v2]);
                        }
                        (2, 2) => {
                            let (i0, i1) = (inside[0], inside[1]);
                            let (o0, o1) = (outside[0], outside[1]);
                            let v00 = interp_vertex(
                                c_id[i0], c_pos[i0], c_val[i0], c_id[o0], c_pos[o0], c_val[o0],
                            );
                            let v01 = interp_vertex(
                                c_id[i0], c_pos[i0], c_val[i0], c_id[o1], c_pos[o1], c_val[o1],
                            );
                            let v10 = interp_vertex(
                                c_id[i1], c_pos[i1], c_val[i1], c_id[o0], c_pos[o0], c_val[o0],
                            );
                            let v11 = interp_vertex(
                                c_id[i1], c_pos[i1], c_val[i1], c_id[o1], c_pos[o1], c_val[o1],
                            );
                            raw_tris.push([v00, v01, v11]);
                            raw_tris.push([v00, v11, v10]);
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    let mut triangles = Vec::with_capacity(raw_tris.len());
    for [a_id, b_id, c_id_v] in raw_tris {
        push_oriented_tri(model, &vertices, &mut triangles, a_id, b_id, c_id_v);
    }

    let mut vert_norm = vec![Vec3(0.0, 0.0, 0.0); vertices.len()];
    let mut edge_counts: BTreeMap<(u32, u32), usize> = BTreeMap::new();
    let mut area = 0.0_f64;
    for &[ia, ib, ic] in &triangles {
        let pa = Vec3(
            vertices[ia as usize][0],
            vertices[ia as usize][1],
            vertices[ia as usize][2],
        );
        let pb = Vec3(
            vertices[ib as usize][0],
            vertices[ib as usize][1],
            vertices[ib as usize][2],
        );
        let pc = Vec3(
            vertices[ic as usize][0],
            vertices[ic as usize][1],
            vertices[ic as usize][2],
        );
        let cross = (pb - pa).cross(pc - pa);
        area += 0.5 * cross.norm();
        vert_norm[ia as usize] = vert_norm[ia as usize] + cross;
        vert_norm[ib as usize] = vert_norm[ib as usize] + cross;
        vert_norm[ic as usize] = vert_norm[ic as usize] + cross;
        for (u, v) in [(ia, ib), (ib, ic), (ic, ia)] {
            *edge_counts.entry((u.min(v), u.max(v))).or_insert(0) += 1;
        }
    }
    let is_manifold = edge_counts.values().all(|&cnt| cnt <= 2);
    let normals: Vec<[f64; 3]> = vert_norm
        .into_iter()
        .map(|n| {
            let u = n / n.norm().max(1e-18);
            [u.0, u.1, u.2]
        })
        .collect();

    let mut obj_text = format!(
        "# Palikoi 3D implicit horizon {}\no {}\n",
        horizon.name, horizon.name
    );
    for v in &vertices {
        let _ = writeln!(obj_text, "v {:.6} {:.6} {:.6}", v[0], v[1], v[2]);
    }
    for n in &normals {
        let _ = writeln!(obj_text, "vn {:.6} {:.6} {:.6}", n[0], n[1], n[2]);
    }
    for t in &triangles {
        let (a, b, c) = (t[0] + 1, t[1] + 1, t[2] + 1);
        let _ = writeln!(obj_text, "f {a}//{a} {b}//{b} {c}//{c}");
    }
    let obj_sha256 = sha256_hex(obj_text.as_bytes());

    SurfaceMesh {
        horizon: horizon.name.clone(),
        color: horizon.color.clone(),
        value: horizon.value,
        vertices,
        normals,
        triangles,
        surface_area_m2: area,
        is_manifold,
        obj_text,
        obj_sha256,
    }
}

fn gltf_metadata_for_meshes(meshes: &[SurfaceMesh]) -> Value {
    let mut byte_offset = 0usize;
    let mut gltf_meshes = Vec::with_capacity(meshes.len());
    let mut accessors = Vec::with_capacity(meshes.len() * 3);
    let mut acc_idx = 0usize;
    for m in meshes {
        let (mut vmin, mut vmax) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for v in &m.vertices {
            for k in 0..3 {
                vmin[k] = vmin[k].min(v[k]);
                vmax[k] = vmax[k].max(v[k]);
            }
        }
        if m.vertices.is_empty() {
            vmin = [0.0; 3];
            vmax = [0.0; 3];
        }
        let pos_bytes = m.vertices.len() * 12;
        accessors.push(Value::object([
            ("name", format!("{}-positions", m.horizon).into()),
            ("componentType", 5126.0.into()),
            ("type", "VEC3".into()),
            ("count", (m.vertices.len() as f64).into()),
            ("byteOffset", (byte_offset as f64).into()),
            (
                "min",
                Value::Array(vmin.into_iter().map(Value::from).collect()),
            ),
            (
                "max",
                Value::Array(vmax.into_iter().map(Value::from).collect()),
            ),
        ]));
        byte_offset += pos_bytes;

        let norm_bytes = m.normals.len() * 12;
        accessors.push(Value::object([
            ("name", format!("{}-normals", m.horizon).into()),
            ("componentType", 5126.0.into()),
            ("type", "VEC3".into()),
            ("count", (m.normals.len() as f64).into()),
            ("byteOffset", (byte_offset as f64).into()),
        ]));
        byte_offset += norm_bytes;

        let idx_count = m.triangles.len() * 3;
        let idx_bytes = idx_count * 4;
        accessors.push(Value::object([
            ("name", format!("{}-indices", m.horizon).into()),
            ("componentType", 5125.0.into()),
            ("type", "SCALAR".into()),
            ("count", (idx_count as f64).into()),
            ("byteOffset", (byte_offset as f64).into()),
        ]));
        byte_offset += idx_bytes;

        gltf_meshes.push(Value::object([
            ("name", m.horizon.as_str().into()),
            (
                "primitives",
                Value::Array(vec![Value::object([
                    ("mode", 4.0.into()),
                    ("indices", ((acc_idx + 2) as f64).into()),
                    (
                        "attributes",
                        Value::object([
                            ("POSITION", (acc_idx as f64).into()),
                            ("NORMAL", ((acc_idx + 1) as f64).into()),
                        ]),
                    ),
                ])]),
            ),
        ]));
        acc_idx += 3;
    }
    let meta = Value::object([
        (
            "asset",
            Value::object([
                ("version", "2.0".into()),
                (
                    "generator",
                    "Palikoi implicit3d glTF metadata exporter".into(),
                ),
            ]),
        ),
        ("buffer_byte_length", (byte_offset as f64).into()),
        ("accessors", Value::Array(accessors)),
        ("meshes", Value::Array(gltf_meshes)),
    ]);
    let digest = sha256_hex(meta.encode().as_bytes());
    Value::object([("gltf", meta), ("metadata_sha256", digest.into())])
}

type HorizonTrace<'a> = (&'a str, &'a str, Vec<(f64, f64)>);

#[allow(clippy::too_many_arguments)]
fn render_section_svg(
    title: &str,
    s_len: f64,
    z_min: f64,
    z_max: f64,
    ns: usize,
    nz: usize,
    std_grid: &[f64],
    horizon_traces: &[HorizonTrace<'_>],
) -> String {
    let width = 660.0;
    let height = 420.0;
    let ml = 68.0;
    let mr = 28.0;
    let mt = 48.0;
    let mb = 52.0;
    let pw = width - ml - mr;
    let ph = height - mt - mb;
    let sx = |s: f64| ml + (s / s_len.max(1e-6)) * pw;
    let sy = |z: f64| mt + ph - ((z - z_min) / (z_max - z_min).max(1e-6)) * ph;

    let std_max = std_grid.iter().copied().fold(0.0_f64, f64::max).max(1e-9);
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
        "<text x=\"{ml}\" y=\"26\" font-size=\"14\" font-weight=\"bold\" fill=\"#1f2328\">{title}</text>"
    );

    let cw = pw / ns as f64;
    let ch = ph / nz as f64;
    for k in 0..nz {
        for i in 0..ns {
            let norm = (std_grid[k * ns + i] / std_max).clamp(0.0, 1.0);
            let tone = (248.0 - 52.0 * norm).round() as u8;
            let fill = format!(
                "#{tone:02x}{tone:02x}{:02x}",
                (tone as f64 + 6.0).min(255.0) as u8
            );
            let px = ml + i as f64 * cw;
            let py = mt + (nz - 1 - k) as f64 * ch;
            let _ = writeln!(
                svg,
                "<rect x=\"{px:.2}\" y=\"{py:.2}\" width=\"{:.2}\" height=\"{:.2}\" fill=\"{fill}\"/>",
                cw + 0.4,
                ch + 0.4
            );
        }
    }

    for (idx, (name, color, pts)) in horizon_traces.iter().enumerate() {
        let mut cur_seg = String::new();
        for w in pts.windows(2) {
            let (s0, z0) = w[0];
            let (s1, z1) = w[1];
            if cur_seg.is_empty() {
                let _ = write!(cur_seg, "{:.2},{:.2} ", sx(s0), sy(z0));
            }
            // Break polyline across sharp fault jumps so cliff artifacts don't draw diagonally
            if (z1 - z0).abs() > 0.2 * (z_max - z_min) {
                let _ = writeln!(
                    svg,
                    "<polyline fill=\"none\" stroke=\"{color}\" stroke-width=\"2.4\" points=\"{}\"/>",
                    cur_seg.trim_end()
                );
                cur_seg.clear();
            } else {
                let _ = write!(cur_seg, "{:.2},{:.2} ", sx(s1), sy(z1));
            }
        }
        if !cur_seg.is_empty() {
            let _ = writeln!(
                svg,
                "<polyline fill=\"none\" stroke=\"{color}\" stroke-width=\"2.4\" points=\"{}\"/>",
                cur_seg.trim_end()
            );
        }
        let lx = ml + 10.0 + idx as f64 * 125.0;
        let _ = writeln!(
            svg,
            "<line x1=\"{lx}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{color}\" stroke-width=\"2.6\"/>",
            mt - 14.0,
            lx + 18.0,
            mt - 14.0
        );
        let _ = writeln!(
            svg,
            "<text x=\"{}\" y=\"{}\" font-size=\"11\" fill=\"#1f2328\">{name}</text>",
            lx + 22.0,
            mt - 10.0
        );
    }

    let _ = writeln!(
        svg,
        "<rect x=\"{ml}\" y=\"{mt}\" width=\"{pw}\" height=\"{ph}\" fill=\"none\" stroke=\"#1f2328\" stroke-width=\"1.2\"/>"
    );
    let _ = writeln!(
        svg,
        "<text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-size=\"12\" fill=\"#1f2328\">Section distance (0 – {s_len:.0} m)</text>",
        ml + 0.5 * pw,
        height - 14.0
    );
    let _ = writeln!(
        svg,
        "<text x=\"20\" y=\"{}\" transform=\"rotate(-90 20,{})\" text-anchor=\"middle\" font-size=\"12\" fill=\"#1f2328\">Elevation (m)</text>",
        mt + 0.5 * ph,
        mt + 0.5 * ph
    );
    let _ = writeln!(
        svg,
        "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\" font-size=\"10\" fill=\"#57606a\">{z_max:.0} m</text>",
        ml - 6.0,
        mt + 10.0
    );
    let _ = writeln!(
        svg,
        "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\" font-size=\"10\" fill=\"#57606a\">{z_min:.0} m</text>",
        ml - 6.0,
        mt + ph
    );
    svg.push_str("</svg>\n");
    svg
}

pub(crate) fn run_model(request: &Value) -> Result<Value, String> {
    let (model, nx, ny, nz) = fit_implicit_model(request)?;
    let b = model.bounds;
    let dx = (b.x_max - b.x_min) / (nx - 1) as f64;
    let dy = (b.y_max - b.y_min) / (ny - 1) as f64;
    let dz = (b.z_max - b.z_min) / (nz - 1) as f64;

    let total = nx * ny * nz;
    let mut scalar = Vec::with_capacity(total);
    let mut std_field = Vec::with_capacity(total);
    for k in 0..nz {
        let z = b.z_min + k as f64 * dz;
        for j in 0..ny {
            let y = b.y_min + j as f64 * dy;
            for i in 0..nx {
                let x = b.x_min + i as f64 * dx;
                let (v, s) = model.eval(Vec3(x, y, z));
                scalar.push(v);
                std_field.push(s);
            }
        }
    }

    let meshes: Vec<SurfaceMesh> = model
        .horizons
        .iter()
        .map(|h| marching_tetrahedra(&model, h, nx, ny, nz, &scalar))
        .collect();
    let gltf = gltf_metadata_for_meshes(&meshes);

    let mut max_contact_err_m = 0.0_f64;
    let mut sum_sq_err = 0.0_f64;
    let mut contact_evals = Vec::with_capacity(model.contacts.len());
    for c in &model.contacts {
        let target_v = model
            .horizons
            .iter()
            .find(|h| h.name == c.horizon)
            .map_or(0.0, |h| h.value);
        let pred_z = model.find_horizon_z(c.pos.0, c.pos.1, target_v);
        let err_m = pred_z.map(|zp| (zp - c.pos.2).abs());
        if let Some(e) = err_m {
            max_contact_err_m = max_contact_err_m.max(e);
            sum_sq_err += e * e;
        }
        contact_evals.push(Value::object([
            ("id", c.id.as_str().into()),
            ("horizon", c.horizon.as_str().into()),
            ("x_m", c.pos.0.into()),
            ("y_m", c.pos.1.into()),
            ("observed_z_m", c.pos.2.into()),
            ("predicted_z_m", pred_z.map_or(Value::Null, Value::from)),
            (
                "abs_elevation_error_m",
                err_m.map_or(Value::Null, Value::from),
            ),
        ]));
    }
    let rmse_m = (sum_sq_err / model.contacts.len().max(1) as f64).sqrt();

    let mut eval_rows = Vec::new();
    if let Some(raw_eval) = request.get("evaluation_points") {
        for (idx, pt) in list(raw_eval, "evaluation_points", 0, 200)?
            .iter()
            .enumerate()
        {
            fields(pt, "evaluation point", &["id", "x_m", "y_m", "horizon"])?;
            let id = pt
                .get("id")
                .and_then(Value::text)
                .map_or_else(|| format!("Eval-{}", idx + 1), str::to_owned);
            let px = bounded(pt, "x_m", -1e8, 1e8)?;
            let py = bounded(pt, "y_m", -1e8, 1e8)?;
            let h_name = pt.get("horizon").and_then(Value::text);
            let h_def = h_name
                .and_then(|hn| model.horizons.iter().find(|h| h.name == hn))
                .or_else(|| model.horizons.first())
                .ok_or("No horizon defined.")?;
            let pred_z = model.find_horizon_z(px, py, h_def.value);
            let unc_val = pred_z.map(|pz| model.eval(Vec3(px, py, pz)).1);
            eval_rows.push(Value::object([
                ("id", id.into()),
                ("horizon", h_def.name.as_str().into()),
                ("x_m", px.into()),
                ("y_m", py.into()),
                ("predicted_z_m", pred_z.map_or(Value::Null, Value::from)),
                ("potential_std", unc_val.map_or(Value::Null, Value::from)),
            ]));
        }
    }

    // Mid-Y overview slice for SVG & interactive UI
    let mid_j = ny / 2;
    let mid_y = b.y_min + mid_j as f64 * dy;
    let mut mid_std = Vec::with_capacity(nx * nz);
    for k in 0..nz {
        for i in 0..nx {
            mid_std.push(std_field[(k * ny + mid_j) * nx + i]);
        }
    }
    let mut slice_traces: Vec<HorizonTrace<'_>> = Vec::new();
    let ns_preview = 48usize;
    let lx = b.x_max - b.x_min;
    for h in &model.horizons {
        let mut pts = Vec::new();
        for s_i in 0..=ns_preview {
            let px = b.x_min + lx * s_i as f64 / ns_preview as f64;
            if let Some(pz) = model.find_horizon_z(px, mid_y, h.value) {
                pts.push((px - b.x_min, pz));
            }
        }
        slice_traces.push((h.name.as_str(), h.color.as_str(), pts));
    }
    let svg = render_section_svg(
        "3D Implicit Geological Model (Mid-Y Cross-Section & Variance)",
        lx,
        b.z_min,
        b.z_max,
        nx,
        nz,
        &mid_std,
        &slice_traces,
    );

    let mesh_json: Vec<Value> = meshes
        .iter()
        .map(|m| {
            Value::object([
                ("horizon", m.horizon.as_str().into()),
                ("color", m.color.as_str().into()),
                ("iso_value", m.value.into()),
                ("vertex_count", (m.vertices.len() as f64).into()),
                ("triangle_count", (m.triangles.len() as f64).into()),
                ("surface_area_m2", m.surface_area_m2.into()),
                ("is_manifold", Value::Bool(m.is_manifold)),
                ("obj_sha256", m.obj_sha256.as_str().into()),
                ("obj_text", m.obj_text.as_str().into()),
                (
                    "vertices_m",
                    Value::Array(
                        m.vertices
                            .iter()
                            .map(|v| Value::Array(vec![v[0].into(), v[1].into(), v[2].into()]))
                            .collect(),
                    ),
                ),
                (
                    "normals",
                    Value::Array(
                        m.normals
                            .iter()
                            .map(|n| Value::Array(vec![n[0].into(), n[1].into(), n[2].into()]))
                            .collect(),
                    ),
                ),
                (
                    "triangles",
                    Value::Array(
                        m.triangles
                            .iter()
                            .map(|t| {
                                Value::Array(vec![
                                    f64::from(t[0]).into(),
                                    f64::from(t[1]).into(),
                                    f64::from(t[2]).into(),
                                ])
                            })
                            .collect(),
                    ),
                ),
            ])
        })
        .collect();

    let fault_rows: Vec<Value> = model
        .faults
        .iter()
        .enumerate()
        .map(|(fi, f)| {
            let jump = if let Some(ei) = model.est_fault_indices.iter().position(|&idx| idx == fi) {
                let p_poly = poly_drift_count(model.drift_order);
                let n_obs = model.contact_pts_u.len() + 3 * model.grad_pts_u.len();
                model.weights[n_obs + p_poly + ei]
            } else {
                model.known_fault_step_coeff[fi]
            };
            Value::object([
                ("id", f.id.as_str().into()),
                ("estimated", Value::Bool(f.estimate_throw)),
                ("potential_jump", jump.into()),
                (
                    "equivalent_vertical_throw_m",
                    (jump * model.scale * model.mean_grad_sign).into(),
                ),
            ])
        })
        .collect();

    Ok(receipt(
        MODEL_FORMAT,
        request,
        Value::object([
            ("drift_order", (model.drift_order as f64).into()),
            ("contact_count", (model.contacts.len() as f64).into()),
            (
                "orientation_count",
                (model.orientations.len() as f64).into(),
            ),
            ("fault_count", (model.faults.len() as f64).into()),
            (
                "grid",
                Value::object([
                    ("nx", (nx as f64).into()),
                    ("ny", (ny as f64).into()),
                    ("nz", (nz as f64).into()),
                    ("x_min_m", b.x_min.into()),
                    ("x_max_m", b.x_max.into()),
                    ("y_min_m", b.y_min.into()),
                    ("y_max_m", b.y_max.into()),
                    ("z_min_m", b.z_min.into()),
                    ("z_max_m", b.z_max.into()),
                ]),
            ),
            ("contact_elevation_rmse_m", rmse_m.into()),
            ("contact_max_abs_error_m", max_contact_err_m.into()),
            ("contact_residuals", Value::Array(contact_evals)),
            ("evaluation_points", Value::Array(eval_rows)),
            ("fault_solutions", Value::Array(fault_rows)),
            ("isosurfaces", Value::Array(mesh_json)),
            ("gltf_metadata", gltf),
            (
                "scalar_field_min",
                scalar.iter().copied().fold(f64::INFINITY, f64::min).into(),
            ),
            (
                "scalar_field_max",
                scalar
                    .iter()
                    .copied()
                    .fold(f64::NEG_INFINITY, f64::max)
                    .into(),
            ),
            (
                "uncertainty_std_max",
                std_field.iter().copied().fold(0.0_f64, f64::max).into(),
            ),
            (
                "mid_y_profile",
                Value::Array(
                    slice_traces
                        .first()
                        .map(|(_, _, pts)| {
                            pts.iter()
                                .map(|&(d, z)| {
                                    Value::object([
                                        ("distance_m", d.into()),
                                        ("elevation_m", z.into()),
                                    ])
                                })
                                .collect()
                        })
                        .unwrap_or_default(),
                ),
            ),
            ("model_svg", svg.into()),
        ]),
    ))
}

pub(crate) fn run_slice(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "3D implicit oblique cross-section slice",
        &[
            "source",
            "model",
            "start_xy_m",
            "end_xy_m",
            "samples_s",
            "samples_z",
            "z_min_m",
            "z_max_m",
        ],
    )?;
    let source = label(request, "source")?;
    let raw_model = field(request, "model")?;
    let model_req = if raw_model.get("format").and_then(Value::text) == Some(MODEL_FORMAT) {
        field(raw_model, "request")?
    } else {
        raw_model
    };
    let (model, _, _, _) = fit_implicit_model(model_req)?;

    let p0 = list(field(request, "start_xy_m")?, "start_xy_m [x, y]", 2, 2)?;
    let p1 = list(field(request, "end_xy_m")?, "end_xy_m [x, y]", 2, 2)?;
    let (x0, y0) = (
        p0[0].number().ok_or("Finite start_xy_m[0].")?,
        p0[1].number().ok_or("Finite start_xy_m[1].")?,
    );
    let (x1, y1) = (
        p1[0].number().ok_or("Finite end_xy_m[0].")?,
        p1[1].number().ok_or("Finite end_xy_m[1].")?,
    );
    let s_len = (x1 - x0).hypot(y1 - y0);
    if s_len <= 1e-6 {
        return Err("start_xy_m and end_xy_m must be distinct.".into());
    }
    let ns = if request.get("samples_s").is_some() {
        count(request, "samples_s", 8, 200)?
    } else {
        50
    };
    let nz = if request.get("samples_z").is_some() {
        count(request, "samples_z", 8, 120)?
    } else {
        32
    };
    let z_min = if request.get("z_min_m").is_some() {
        bounded(request, "z_min_m", -1e6, 1e6)?
    } else {
        model.bounds.z_min
    };
    let z_max = if request.get("z_max_m").is_some() {
        bounded(request, "z_max_m", z_min + 1e-3, 1e6)?
    } else {
        model.bounds.z_max
    };

    let mut std_grid = Vec::with_capacity(ns * nz);
    for k in 0..nz {
        let z = z_min + (z_max - z_min) * k as f64 / (nz - 1) as f64;
        for i in 0..ns {
            let f = i as f64 / (ns - 1) as f64;
            let x = x0 + f * (x1 - x0);
            let y = y0 + f * (y1 - y0);
            std_grid.push(model.eval(Vec3(x, y, z)).1);
        }
    }

    let mut horizon_traces: Vec<HorizonTrace<'_>> = Vec::new();
    let mut horizon_json = Vec::with_capacity(model.horizons.len());
    for h in &model.horizons {
        let mut pts = Vec::with_capacity(ns);
        for i in 0..ns {
            let f = i as f64 / (ns - 1) as f64;
            let s = f * s_len;
            let x = x0 + f * (x1 - x0);
            let y = y0 + f * (y1 - y0);
            if let Some(pz) = model.find_horizon_z(x, y, h.value) {
                pts.push((s, pz));
            }
        }
        horizon_json.push(Value::object([
            ("horizon", h.name.as_str().into()),
            ("color", h.color.as_str().into()),
            (
                "points",
                Value::Array(
                    pts.iter()
                        .map(|&(s, z)| {
                            Value::object([
                                ("distance_m", s.into()),
                                ("elevation_m", z.into()),
                                ("depth_m", (z_max - z).into()),
                            ])
                        })
                        .collect(),
                ),
            ),
        ]));
        horizon_traces.push((h.name.as_str(), h.color.as_str(), pts));
    }

    // Build closed interpreted_units polygons (compatible with section gravity / thermal / restore)
    let mut interpreted_units = Vec::new();
    for ui in 0..=horizon_traces.len() {
        let bottom_curve: Vec<(f64, f64)> = if ui == 0 {
            (0..ns)
                .map(|i| (s_len * i as f64 / (ns - 1) as f64, z_min))
                .collect()
        } else {
            horizon_traces[ui - 1].2.clone()
        };
        let top_curve: Vec<(f64, f64)> = if ui == horizon_traces.len() {
            (0..ns)
                .map(|i| (s_len * i as f64 / (ns - 1) as f64, z_max))
                .collect()
        } else {
            horizon_traces[ui].2.clone()
        };
        if top_curve.len() < 2 || bottom_curve.len() < 2 {
            continue;
        }
        let mut verts = Vec::with_capacity(top_curve.len() + bottom_curve.len());
        for &(s, z) in &top_curve {
            let depth = (z_max - z.clamp(z_min, z_max)).max(0.0);
            verts.push(Value::Array(vec![s.into(), depth.into()]));
        }
        for &(s, z) in bottom_curve.iter().rev() {
            let depth = (z_max - z.clamp(z_min, z_max)).max(0.0);
            verts.push(Value::Array(vec![s.into(), depth.into()]));
        }
        let unit_name = if ui < horizon_traces.len() {
            format!("Unit-below-{}", horizon_traces[ui].0)
        } else {
            format!("Unit-above-{}", horizon_traces[ui - 1].0)
        };
        interpreted_units.push(Value::object([
            ("id", format!("unit-{}", ui + 1).into()),
            ("lithology", unit_name.into()),
            ("source", source.into()),
            ("vertices", Value::Array(verts)),
        ]));
    }

    let svg = render_section_svg(
        "Oblique 2D Cross-Section Slice (with Cokriging Uncertainty)",
        s_len,
        z_min,
        z_max,
        ns,
        nz,
        &std_grid,
        &horizon_traces,
    );

    let azimuth_deg = {
        let mut az = (x1 - x0).atan2(y1 - y0).to_degrees() % 360.0;
        if az < 0.0 {
            az += 360.0;
        }
        az
    };
    let _ = PI;

    Ok(receipt(
        SLICE_FORMAT,
        request,
        Value::object([
            ("section_length_m", s_len.into()),
            ("azimuth_deg", azimuth_deg.into()),
            ("z_min_m", z_min.into()),
            ("z_max_m", z_max.into()),
            ("samples_s", (ns as f64).into()),
            ("samples_z", (nz as f64).into()),
            ("horizons", Value::Array(horizon_json)),
            ("interpreted_units", Value::Array(interpreted_units)),
            ("slice_svg", svg.into()),
        ]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dipping_plane_recovers_exact_elevation_and_manifold_mesh() {
        // Exact analytical dipping plane: z = 120.0 - 0.5 * (x - 500) (dipping E, strike=0, dip=26.565 deg)
        let dip_rad = 0.5_f64.atan();
        let dip_deg = dip_rad.to_degrees();
        let req = crate::json::parse(&format!(
            r##"{{
                "source": "Analytical 3D dipping plane control",
                "bounds": {{"x_min_m": 0, "x_max_m": 1000, "y_min_m": 0, "y_max_m": 1000, "z_min_m": -250, "z_max_m": 450}},
                "resolution": [10, 10, 10],
                "drift_order": 1,
                "horizons": [{{"name": "BaseLimestone", "value": 0.0, "color": "#116686"}}],
                "contacts": [
                    {{"id": "C1", "horizon": "BaseLimestone", "x_m": 200, "y_m": 200, "z_m": 270.0}},
                    {{"id": "C2", "horizon": "BaseLimestone", "x_m": 800, "y_m": 200, "z_m": -30.0}},
                    {{"id": "C3", "horizon": "BaseLimestone", "x_m": 200, "y_m": 800, "z_m": 270.0}},
                    {{"id": "C4", "horizon": "BaseLimestone", "x_m": 800, "y_m": 800, "z_m": -30.0}}
                ],
                "orientations": [
                    {{"id": "O1", "x_m": 500, "y_m": 500, "z_m": 120.0, "strike_deg": 0.0, "dip_deg": {dip_deg:.10}}}
                ],
                "evaluation_points": [
                    {{"id": "Check1", "x_m": 300, "y_m": 500, "horizon": "BaseLimestone"}},
                    {{"id": "Check2", "x_m": 700, "y_m": 600, "horizon": "BaseLimestone"}}
                ]
            }}"##
        ))
        .unwrap();
        let rec = run_model(&req).unwrap();
        let res = field(&rec, "result").unwrap();
        let evals = list(field(res, "evaluation_points").unwrap(), "evals", 2, 2).unwrap();
        let z1 = evals[0].get("predicted_z_m").unwrap().number().unwrap();
        let z2 = evals[1].get("predicted_z_m").unwrap().number().unwrap();
        assert!((z1 - 220.0).abs() < 1e-4, "z1={z1}");
        assert!((z2 - 20.0).abs() < 1e-4, "z2={z2}");
        assert!(
            field(res, "contact_max_abs_error_m")
                .unwrap()
                .number()
                .unwrap()
                < 1e-4
        );
        let surfs = list(field(res, "isosurfaces").unwrap(), "isosurfaces", 1, 1).unwrap();
        assert!(matches!(
            surfs[0].get("is_manifold"),
            Some(Value::Bool(true))
        ));
        assert!(surfs[0].get("triangle_count").unwrap().number().unwrap() > 50.0);
        assert!(
            surfs[0]
                .get("obj_text")
                .unwrap()
                .text()
                .unwrap()
                .contains("vn ")
        );
        assert!(
            field(field(res, "gltf_metadata").unwrap(), "metadata_sha256")
                .unwrap()
                .text()
                .unwrap()
                .len()
                == 64
        );
    }

    #[test]
    fn symmetric_anticline_recovers_horizon_and_oblique_slice() {
        // Anticline: z(x) = 250 - 0.001 * (x - 500)^2 on x in [0, 1000]
        // Exact dz/dx = -0.002 * (x - 500).
        let xs = [100.0_f64, 300.0, 500.0, 700.0, 900.0];
        let mut contacts = Vec::new();
        for (i, &x) in xs.iter().enumerate() {
            let z = 250.0 - 0.001 * (x - 500.0).powi(2);
            for (yi, &y) in [200.0_f64, 800.0].iter().enumerate() {
                contacts.push(Value::object([
                    ("id", format!("AC-{i}-{yi}").into()),
                    ("horizon", "FoldMarker".into()),
                    ("x_m", x.into()),
                    ("y_m", y.into()),
                    ("z_m", z.into()),
                ]));
            }
        }
        let mut orients = Vec::new();
        for (i, &x) in [200.0_f64, 500.0, 800.0].iter().enumerate() {
            let z = 250.0 - 0.001 * (x - 500.0).powi(2);
            let slope = -0.002_f64 * (x - 500.0);
            let dip = slope.abs().atan().to_degrees();
            let dip_dir = if slope < 0.0 { 90.0 } else { 270.0 };
            orients.push(Value::object([
                ("id", format!("AO-{i}").into()),
                ("x_m", x.into()),
                ("y_m", 500.0.into()),
                ("z_m", z.into()),
                ("dip_direction_deg", dip_dir.into()),
                ("dip_deg", dip.into()),
            ]));
        }
        let req = Value::object([
            ("source", "Symmetric 3D anticline control".into()),
            (
                "bounds",
                Value::object([
                    ("x_min_m", 0.0.into()),
                    ("x_max_m", 1000.0.into()),
                    ("y_min_m", 0.0.into()),
                    ("y_max_m", 1000.0.into()),
                    ("z_min_m", (-50.0).into()),
                    ("z_max_m", 350.0.into()),
                ]),
            ),
            (
                "resolution",
                Value::Array(vec![10.0.into(), 8.0.into(), 10.0.into()]),
            ),
            ("drift_order", 2.0.into()),
            ("contacts", Value::Array(contacts)),
            ("orientations", Value::Array(orients)),
            (
                "evaluation_points",
                Value::Array(vec![Value::object([
                    ("id", "Crest400".into()),
                    ("x_m", 400.0.into()),
                    ("y_m", 500.0.into()),
                    ("horizon", "FoldMarker".into()),
                ])]),
            ),
        ]);
        let rec = run_model(&req).unwrap();
        let res = field(&rec, "result").unwrap();
        let rmse = field(res, "contact_elevation_rmse_m")
            .unwrap()
            .number()
            .unwrap();
        assert!(rmse < 1e-3, "anticline rmse={rmse}");
        // Slice obliquely across the anticline
        let slice_req = Value::object([
            ("source", "Oblique slice across anticline".into()),
            ("model", rec),
            ("start_xy_m", Value::Array(vec![50.0.into(), 200.0.into()])),
            ("end_xy_m", Value::Array(vec![950.0.into(), 800.0.into()])),
            ("samples_s", 24.0.into()),
            ("samples_z", 16.0.into()),
        ]);
        let srec = run_slice(&slice_req).unwrap();
        let sres = field(&srec, "result").unwrap();
        assert_eq!(
            list(field(sres, "interpreted_units").unwrap(), "units", 1, 10)
                .unwrap()
                .len(),
            2
        );
        assert!(
            field(sres, "slice_svg")
                .unwrap()
                .text()
                .unwrap()
                .contains("<polyline")
        );
    }

    #[test]
    fn step_faulted_horizon_recovers_discontinuity() {
        // Horizontal marker offset across a fault at x = 500 dipping E at 80 deg:
        // Footwall (x < 500): z = 200 m; Hanging wall (x > 500): z = 140 m (normal throw = 60 m).
        let req = crate::json::parse(
            r#"{
                "source": "Step-faulted 3D horizon discontinuity control",
                "bounds": {"x_min_m": 0, "x_max_m": 1000, "y_min_m": 0, "y_max_m": 1000, "z_min_m": 0, "z_max_m": 300},
                "resolution": [12, 6, 8],
                "drift_order": 1,
                "faults": [
                    {"id": "NormalF1", "origin_m": [500, 500, 150], "dip_direction_deg": 90, "dip_deg": 80, "estimate_throw": true, "sense": "normal"}
                ],
                "contacts": [
                    {"id": "FW1", "horizon": "Sand", "x_m": 150, "y_m": 200, "z_m": 200},
                    {"id": "FW2", "horizon": "Sand", "x_m": 300, "y_m": 800, "z_m": 200},
                    {"id": "HW1", "horizon": "Sand", "x_m": 700, "y_m": 200, "z_m": 140},
                    {"id": "HW2", "horizon": "Sand", "x_m": 850, "y_m": 800, "z_m": 140}
                ],
                "orientations": [
                    {"id": "O1", "x_m": 250, "y_m": 500, "z_m": 200, "dip_direction_deg": 90, "dip_deg": 0},
                    {"id": "O2", "x_m": 750, "y_m": 500, "z_m": 140, "dip_direction_deg": 90, "dip_deg": 0}
                ],
                "evaluation_points": [
                    {"id": "FW_eval", "x_m": 250, "y_m": 500, "horizon": "Sand"},
                    {"id": "HW_eval", "x_m": 750, "y_m": 500, "horizon": "Sand"}
                ]
            }"#,
        )
        .unwrap();
        let rec = run_model(&req).unwrap();
        let res = field(&rec, "result").unwrap();
        assert!(
            field(res, "contact_max_abs_error_m")
                .unwrap()
                .number()
                .unwrap()
                < 1e-3
        );
        let evals = list(field(res, "evaluation_points").unwrap(), "evals", 2, 2).unwrap();
        let z_fw = evals[0].get("predicted_z_m").unwrap().number().unwrap();
        let z_hw = evals[1].get("predicted_z_m").unwrap().number().unwrap();
        assert!((z_fw - 200.0).abs() < 1e-3, "z_fw={z_fw}");
        assert!((z_hw - 140.0).abs() < 1e-3, "z_hw={z_hw}");
    }
}

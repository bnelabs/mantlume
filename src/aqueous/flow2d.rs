//! Heterogeneous 2D finite-volume groundwater flow (steady & transient confined /
//! unconfined Dupuit–Forchheimer), analytical Theis comparison, and RK2/RK4
//! streamline / capture-zone particle tracking.

use std::collections::BTreeMap;
use std::f64::consts::{EULER_GAMMA, PI};
use std::fmt::Write as _;

use crate::{
    experiment::{field, fields, label, list},
    json::Value,
    numerics::{exp, ln},
    research::{bounded, count, receipt},
};

pub(crate) const FORMAT: &str = "palikoi-groundwater-flow-2d/1";

#[derive(Clone, Copy)]
enum Side {
    West,
    East,
    South,
    North,
}

#[derive(Clone, Copy)]
enum BoundaryCondition {
    Dirichlet(f64),
    Neumann(f64),
    Cauchy { head_m: f64, conductance_m_s: f64 },
}

#[derive(Clone, Copy)]
enum AquiferKind {
    Confined { thickness_m: f64 },
    Unconfined { base_elevation_m: f64 },
}

struct Well {
    name: String,
    x_m: f64,
    y_m: f64,
    rate_m3_s: f64,
    cell_i: usize,
    cell_j: usize,
}

struct RiverPoint {
    name: String,
    cell_i: usize,
    cell_j: usize,
    stage_m: f64,
    conductance_m2_s: f64,
}

struct ObsPoint {
    name: String,
    x_m: f64,
    y_m: f64,
}

struct ParticleSeed {
    name: String,
    x_m: f64,
    y_m: f64,
    backward: bool,
    max_steps: usize,
    step_m: f64,
}

struct Boundaries {
    west: BoundaryCondition,
    east: BoundaryCondition,
    south: BoundaryCondition,
    north: BoundaryCondition,
}

struct FlowModel {
    nx: usize,
    ny: usize,
    dx: f64,
    dy: f64,
    k: Vec<f64>,
    aquifer: AquiferKind,
    porosity: f64,
    storativity: f64,
    recharge: f64,
    boundaries: Boundaries,
    wells: Vec<Well>,
    rivers: Vec<RiverPoint>,
}

/// Exact exponential integral well function `W(u) = E_1(u) = \int_u^\infty (e^{-t}/t) dt`.
pub(crate) fn theis_well_function(u: f64) -> f64 {
    if !u.is_finite() || u <= 0.0 {
        return f64::NAN;
    }
    if u <= 1.0 {
        let mut sum = -EULER_GAMMA - ln(u);
        let mut term = 1.0;
        for k in 1..=60 {
            term *= -u / k as f64;
            let contrib = -term / k as f64;
            sum += contrib;
            if contrib.abs() < 1e-16 * sum.abs().max(1.0) {
                break;
            }
        }
        sum
    } else {
        // Lentz continued fraction for E_1(u), Press et al. (2007).
        let tiny = 1e-30;
        let mut b = u + 1.0;
        let mut c = 1.0 / tiny;
        let mut d = 1.0 / b;
        let mut h = d;
        for i in 1..=200 {
            let a = -(i as f64) * (i as f64);
            b += 2.0;
            d = a * d + b;
            if d.abs() < tiny {
                d = tiny;
            }
            c = b + a / c;
            if c.abs() < tiny {
                c = tiny;
            }
            d = 1.0 / d;
            let del = d * c;
            h *= del;
            if (del - 1.0).abs() < 1e-15 {
                break;
            }
        }
        h * exp(-u)
    }
}

fn parse_grid_or_scalar(
    value: &Value,
    name: &str,
    nx: usize,
    ny: usize,
    min: f64,
    max: f64,
) -> Result<(Vec<f64>, bool), String> {
    if let Some(scalar) = value.number() {
        if !scalar.is_finite() || !(min..=max).contains(&scalar) {
            return Err(format!("{name} must be within {min}–{max}."));
        }
        return Ok((vec![scalar; nx * ny], true));
    }
    let Value::Array(rows) = value else {
        return Err(format!(
            "{name} must be a positive number or an ny x nx array."
        ));
    };
    if rows.len() != ny {
        return Err(format!("{name} array must have {ny} rows (ny)."));
    }
    let mut out = Vec::with_capacity(nx * ny);
    for (j, row) in rows.iter().enumerate() {
        let Value::Array(cols) = row else {
            return Err(format!("{name} row {j} must be an array of {nx} numbers."));
        };
        if cols.len() != nx {
            return Err(format!("{name} row {j} must have {nx} columns (nx)."));
        }
        for (i, cell) in cols.iter().enumerate() {
            let v = cell
                .number()
                .filter(|v| v.is_finite() && (min..=max).contains(v))
                .ok_or_else(|| format!("{name}[{j}][{i}] must be within {min}–{max}."))?;
            out.push(v);
        }
    }
    Ok((out, false))
}

fn parse_boundary(obj: &Value, side: &str) -> Result<BoundaryCondition, String> {
    fields(
        obj,
        &format!("{side} boundary"),
        &["kind", "head_m", "flux_m2_s", "conductance_m_s"],
    )?;
    match label(obj, "kind")? {
        "dirichlet" => Ok(BoundaryCondition::Dirichlet(bounded(
            obj, "head_m", -1e5, 1e5,
        )?)),
        "neumann" => Ok(BoundaryCondition::Neumann(bounded(
            obj,
            "flux_m2_s",
            -1e3,
            1e3,
        )?)),
        "cauchy" => Ok(BoundaryCondition::Cauchy {
            head_m: bounded(obj, "head_m", -1e5, 1e5)?,
            conductance_m_s: bounded(obj, "conductance_m_s", 0.0, 1e3)?,
        }),
        _ => Err(format!(
            "Boundary {side} kind must be dirichlet, neumann, or cauchy."
        )),
    }
}

impl FlowModel {
    fn idx(&self, i: usize, j: usize) -> usize {
        j * self.nx + i
    }

    fn transmissivity(&self, h: &[f64]) -> Vec<f64> {
        match self.aquifer {
            AquiferKind::Confined { thickness_m } => {
                self.k.iter().map(|&k| k * thickness_m).collect()
            }
            AquiferKind::Unconfined { base_elevation_m } => self
                .k
                .iter()
                .zip(h)
                .map(|(&k, &hi)| k * (hi - base_elevation_m).max(1e-3))
                .collect(),
        }
    }

    fn face_conductance_x(&self, t: &[f64], i: usize, j: usize) -> f64 {
        let ta = t[self.idx(i, j)];
        let tb = t[self.idx(i + 1, j)];
        let tf = if ta + tb > 0.0 {
            2.0 * ta * tb / (ta + tb)
        } else {
            0.0
        };
        tf * self.dy / self.dx
    }

    fn face_conductance_y(&self, t: &[f64], i: usize, j: usize) -> f64 {
        let ta = t[self.idx(i, j)];
        let tb = t[self.idx(i, j + 1)];
        let tf = if ta + tb > 0.0 {
            2.0 * ta * tb / (ta + tb)
        } else {
            0.0
        };
        tf * self.dx / self.dy
    }

    fn side_bc(&self, side: Side) -> BoundaryCondition {
        match side {
            Side::West => self.boundaries.west,
            Side::East => self.boundaries.east,
            Side::South => self.boundaries.south,
            Side::North => self.boundaries.north,
        }
    }

    /// Assembles 5-point conductance matrix (`diag, cx_right, cy_top`) and external RHS vector.
    fn assemble_conductance(&self, t: &[f64]) -> (Vec<f64>, Vec<f64>, Vec<f64>, Vec<f64>) {
        let n = self.nx * self.ny;
        let mut diag = vec![0.0; n];
        let mut rhs = vec![self.recharge * self.dx * self.dy; n];
        let mut cx = vec![0.0; n];
        let mut cy = vec![0.0; n];

        for j in 0..self.ny {
            for i in 0..self.nx {
                let c = self.idx(i, j);
                if i + 1 < self.nx {
                    let g = self.face_conductance_x(t, i, j);
                    cx[c] = g;
                    diag[c] += g;
                    diag[self.idx(i + 1, j)] += g;
                }
                if j + 1 < self.ny {
                    let g = self.face_conductance_y(t, i, j);
                    cy[c] = g;
                    diag[c] += g;
                    diag[self.idx(i, j + 1)] += g;
                }
            }
        }

        let mut apply_boundary = |side: Side, i: usize, j: usize, len: f64, dist_half: f64| {
            let c = self.idx(i, j);
            match self.side_bc(side) {
                BoundaryCondition::Dirichlet(hb) => {
                    let g = t[c] * len / dist_half;
                    diag[c] += g;
                    rhs[c] += g * hb;
                }
                BoundaryCondition::Neumann(q_n) => {
                    rhs[c] += q_n * len;
                }
                BoundaryCondition::Cauchy {
                    head_m,
                    conductance_m_s,
                } => {
                    let g = conductance_m_s * len;
                    diag[c] += g;
                    rhs[c] += g * head_m;
                }
            }
        };

        for j in 0..self.ny {
            apply_boundary(Side::West, 0, j, self.dy, 0.5 * self.dx);
            apply_boundary(Side::East, self.nx - 1, j, self.dy, 0.5 * self.dx);
        }
        for i in 0..self.nx {
            apply_boundary(Side::South, i, 0, self.dx, 0.5 * self.dy);
            apply_boundary(Side::North, i, self.ny - 1, self.dx, 0.5 * self.dy);
        }

        for well in &self.wells {
            let c = self.idx(well.cell_i, well.cell_j);
            rhs[c] += well.rate_m3_s;
        }
        for river in &self.rivers {
            let c = self.idx(river.cell_i, river.cell_j);
            diag[c] += river.conductance_m2_s;
            rhs[c] += river.conductance_m2_s * river.stage_m;
        }

        (diag, cx, cy, rhs)
    }

    fn apply_operator(&self, diag: &[f64], cx: &[f64], cy: &[f64], x: &[f64]) -> Vec<f64> {
        let mut y = vec![0.0; self.nx * self.ny];
        for j in 0..self.ny {
            for i in 0..self.nx {
                let c = self.idx(i, j);
                let mut acc = diag[c] * x[c];
                if i > 0 {
                    acc -= cx[self.idx(i - 1, j)] * x[self.idx(i - 1, j)];
                }
                if i + 1 < self.nx {
                    acc -= cx[c] * x[self.idx(i + 1, j)];
                }
                if j > 0 {
                    acc -= cy[self.idx(i, j - 1)] * x[self.idx(i, j - 1)];
                }
                if j + 1 < self.ny {
                    acc -= cy[c] * x[self.idx(i, j + 1)];
                }
                y[c] = acc;
            }
        }
        y
    }

    fn solve_pcg(&self, diag: &[f64], cx: &[f64], cy: &[f64], rhs: &[f64], x: &mut [f64]) {
        let n = x.len();
        let mut r = self.apply_operator(diag, cx, cy, x);
        for (ri, &bi) in r.iter_mut().zip(rhs) {
            *ri = bi - *ri;
        }
        let mut z: Vec<f64> = r
            .iter()
            .zip(diag)
            .map(|(&ri, &di)| if di > 0.0 { ri / di } else { ri })
            .collect();
        let mut p = z.clone();
        let mut rz: f64 = r.iter().zip(&z).map(|(a, b)| a * b).sum();
        let b_norm = rhs.iter().map(|v| v * v).sum::<f64>().sqrt().max(1.0);
        let tol = 1e-13 * b_norm;
        for _ in 0..(4 * n).max(200) {
            if r.iter().map(|v| v * v).sum::<f64>().sqrt() <= tol {
                break;
            }
            let ap = self.apply_operator(diag, cx, cy, &p);
            let denom: f64 = p.iter().zip(&ap).map(|(a, b)| a * b).sum();
            if denom.abs() <= 1e-30 {
                break;
            }
            let alpha = rz / denom;
            for ((xi, &pi), (ri, &api)) in x.iter_mut().zip(&p).zip(r.iter_mut().zip(&ap)) {
                *xi += alpha * pi;
                *ri -= alpha * api;
            }
            for ((zi, &ri), &di) in z.iter_mut().zip(&r).zip(diag) {
                *zi = if di > 0.0 { ri / di } else { ri };
            }
            let rz_new: f64 = r.iter().zip(&z).map(|(a, b)| a * b).sum();
            if rz.abs() <= 1e-30 {
                break;
            }
            let beta = rz_new / rz;
            for (pi, &zi) in p.iter_mut().zip(&z) {
                *pi = zi + beta * *pi;
            }
            rz = rz_new;
        }
    }

    fn solve_steady(&self, initial: &[f64]) -> Result<(Vec<f64>, usize), String> {
        let mut h = initial.to_vec();
        let mut outer = 0usize;
        let max_outer = match self.aquifer {
            AquiferKind::Confined { .. } => 1,
            AquiferKind::Unconfined { .. } => 80,
        };
        for iter in 0..max_outer {
            outer = iter + 1;
            let t = self.transmissivity(&h);
            let (diag, cx, cy, rhs) = self.assemble_conductance(&t);
            if diag.iter().all(|&d| d == 0.0) {
                return Err(
                    "Pure Neumann/no-flow system without head reference is singular.".into(),
                );
            }
            let prev = h.clone();
            self.solve_pcg(&diag, &cx, &cy, &rhs, &mut h);
            if matches!(self.aquifer, AquiferKind::Confined { .. }) {
                break;
            }
            let diff = h
                .iter()
                .zip(&prev)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0_f64, f64::max);
            if diff < 1e-10 {
                break;
            }
            // Mild damping for strongly nonlinear Dupuit iterations.
            for (hi, pi) in h.iter_mut().zip(&prev) {
                *hi = *pi + 0.85 * (*hi - *pi);
            }
        }
        Ok((h, outer))
    }

    fn solve_transient_step(
        &self,
        h_prev: &[f64],
        dt: f64,
        theta: f64,
    ) -> Result<(Vec<f64>, Vec<f64>), String> {
        let storage_coeff = self.storativity * self.dx * self.dy / dt;
        let mut h_next = h_prev.to_vec();
        let max_outer = match self.aquifer {
            AquiferKind::Confined { .. } => 1,
            AquiferKind::Unconfined { .. } => 24,
        };
        let mut h_mid = h_prev.to_vec();
        for _ in 0..max_outer {
            for ((m, &a), &b) in h_mid.iter_mut().zip(h_prev).zip(&h_next) {
                *m = (1.0 - theta) * a + theta * b;
            }
            let t = self.transmissivity(&h_mid);
            let (d_flow, cx_flow, cy_flow, rhs_flow) = self.assemble_conductance(&t);
            let lh_prev = self.apply_operator(&d_flow, &cx_flow, &cy_flow, h_prev);
            let mut diag = Vec::with_capacity(d_flow.len());
            let mut rhs = Vec::with_capacity(d_flow.len());
            let cx: Vec<f64> = cx_flow.iter().map(|v| theta * v).collect();
            let cy: Vec<f64> = cy_flow.iter().map(|v| theta * v).collect();
            for c in 0..d_flow.len() {
                diag.push(storage_coeff + theta * d_flow[c]);
                rhs.push(storage_coeff * h_prev[c] + rhs_flow[c] - (1.0 - theta) * lh_prev[c]);
            }
            let prev_iter = h_next.clone();
            self.solve_pcg(&diag, &cx, &cy, &rhs, &mut h_next);
            if matches!(self.aquifer, AquiferKind::Confined { .. }) {
                break;
            }
            let diff = h_next
                .iter()
                .zip(&prev_iter)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0_f64, f64::max);
            if diff < 1e-10 {
                break;
            }
        }
        for ((m, &a), &b) in h_mid.iter_mut().zip(h_prev).zip(&h_next) {
            *m = (1.0 - theta) * a + theta * b;
        }
        Ok((h_next, h_mid))
    }

    fn sample_head(&self, h: &[f64], x_m: f64, y_m: f64) -> f64 {
        let fx = (x_m / self.dx - 0.5).clamp(0.0, (self.nx - 1) as f64);
        let fy = (y_m / self.dy - 0.5).clamp(0.0, (self.ny - 1) as f64);
        let i0 = (fx.floor() as usize).min(self.nx - 1);
        let j0 = (fy.floor() as usize).min(self.ny - 1);
        let i1 = (i0 + 1).min(self.nx - 1);
        let j1 = (j0 + 1).min(self.ny - 1);
        let tx = fx - i0 as f64;
        let ty = fy - j0 as f64;
        let h00 = h[self.idx(i0, j0)];
        let h10 = h[self.idx(i1, j0)];
        let h01 = h[self.idx(i0, j1)];
        let h11 = h[self.idx(i1, j1)];
        (1.0 - ty) * ((1.0 - tx) * h00 + tx * h10) + ty * ((1.0 - tx) * h01 + tx * h11)
    }

    fn mass_balance(&self, h_eval: &[f64], storage_flux_total: f64) -> (f64, f64, f64) {
        let t = self.transmissivity(h_eval);
        let mut inflows = 0.0;
        let mut outflows = 0.0;
        let mut accum = |q: f64| {
            if q >= 0.0 {
                inflows += q;
            } else {
                outflows -= q;
            }
        };

        let bc_flux = |side: Side, i: usize, j: usize, len: f64, dist_half: f64| {
            let c = self.idx(i, j);
            match self.side_bc(side) {
                BoundaryCondition::Dirichlet(hb) => t[c] * len * (hb - h_eval[c]) / dist_half,
                BoundaryCondition::Neumann(q_n) => q_n * len,
                BoundaryCondition::Cauchy {
                    head_m,
                    conductance_m_s,
                } => conductance_m_s * len * (head_m - h_eval[c]),
            }
        };

        for j in 0..self.ny {
            accum(bc_flux(Side::West, 0, j, self.dy, 0.5 * self.dx));
            accum(bc_flux(Side::East, self.nx - 1, j, self.dy, 0.5 * self.dx));
        }
        for i in 0..self.nx {
            accum(bc_flux(Side::South, i, 0, self.dx, 0.5 * self.dy));
            accum(bc_flux(Side::North, i, self.ny - 1, self.dx, 0.5 * self.dy));
        }
        let rech = self.recharge * (self.nx as f64 * self.dx) * (self.ny as f64 * self.dy);
        accum(rech);
        for well in &self.wells {
            accum(well.rate_m3_s);
        }
        for river in &self.rivers {
            let c = self.idx(river.cell_i, river.cell_j);
            accum(river.conductance_m2_s * (river.stage_m - h_eval[c]));
        }
        let residual = inflows - outflows - storage_flux_total;
        (inflows, outflows, residual)
    }

    fn staggered_velocities(&self, h: &[f64]) -> (Vec<f64>, Vec<f64>) {
        // vx defined at (nx + 1) x ny x-faces, vy defined at nx x (ny + 1) y-faces (m/s pore velocity)
        let mut vx = vec![0.0; (self.nx + 1) * self.ny];
        let mut vy = vec![0.0; self.nx * (self.ny + 1)];
        let t = self.transmissivity(h);
        let thick_at = |c: usize| match self.aquifer {
            AquiferKind::Confined { thickness_m } => thickness_m,
            AquiferKind::Unconfined { base_elevation_m } => (h[c] - base_elevation_m).max(1e-3),
        };
        for j in 0..self.ny {
            // West face
            vx[j * (self.nx + 1)] = match self.boundaries.west {
                BoundaryCondition::Dirichlet(hb) => {
                    -self.k[self.idx(0, j)] * (h[self.idx(0, j)] - hb)
                        / (0.5 * self.dx * self.porosity)
                }
                BoundaryCondition::Neumann(qn) => qn / (thick_at(self.idx(0, j)) * self.porosity),
                BoundaryCondition::Cauchy {
                    head_m,
                    conductance_m_s,
                } => {
                    conductance_m_s * (head_m - h[self.idx(0, j)])
                        / (thick_at(self.idx(0, j)) * self.porosity)
                }
            };
            for i in 1..self.nx {
                let c0 = self.idx(i - 1, j);
                let c1 = self.idx(i, j);
                let kf = if self.k[c0] + self.k[c1] > 0.0 {
                    2.0 * self.k[c0] * self.k[c1] / (self.k[c0] + self.k[c1])
                } else {
                    0.0
                };
                vx[j * (self.nx + 1) + i] = -kf * (h[c1] - h[c0]) / (self.dx * self.porosity);
            }
            // East face
            let ce = self.idx(self.nx - 1, j);
            vx[j * (self.nx + 1) + self.nx] = match self.boundaries.east {
                BoundaryCondition::Dirichlet(hb) => {
                    -self.k[ce] * (hb - h[ce]) / (0.5 * self.dx * self.porosity)
                }
                BoundaryCondition::Neumann(qn) => -qn / (thick_at(ce) * self.porosity),
                BoundaryCondition::Cauchy {
                    head_m,
                    conductance_m_s,
                } => -conductance_m_s * (head_m - h[ce]) / (thick_at(ce) * self.porosity),
            };
            let _ = &t;
        }
        for i in 0..self.nx {
            let cs = self.idx(i, 0);
            vy[i] = match self.boundaries.south {
                BoundaryCondition::Dirichlet(hb) => {
                    -self.k[cs] * (h[cs] - hb) / (0.5 * self.dy * self.porosity)
                }
                BoundaryCondition::Neumann(qn) => qn / (thick_at(cs) * self.porosity),
                BoundaryCondition::Cauchy {
                    head_m,
                    conductance_m_s,
                } => conductance_m_s * (head_m - h[cs]) / (thick_at(cs) * self.porosity),
            };
            for j in 1..self.ny {
                let c0 = self.idx(i, j - 1);
                let c1 = self.idx(i, j);
                let kf = if self.k[c0] + self.k[c1] > 0.0 {
                    2.0 * self.k[c0] * self.k[c1] / (self.k[c0] + self.k[c1])
                } else {
                    0.0
                };
                vy[j * self.nx + i] = -kf * (h[c1] - h[c0]) / (self.dy * self.porosity);
            }
            let cn = self.idx(i, self.ny - 1);
            vy[self.ny * self.nx + i] = match self.boundaries.north {
                BoundaryCondition::Dirichlet(hb) => {
                    -self.k[cn] * (hb - h[cn]) / (0.5 * self.dy * self.porosity)
                }
                BoundaryCondition::Neumann(qn) => -qn / (thick_at(cn) * self.porosity),
                BoundaryCondition::Cauchy {
                    head_m,
                    conductance_m_s,
                } => -conductance_m_s * (head_m - h[cn]) / (thick_at(cn) * self.porosity),
            };
        }
        (vx, vy)
    }

    fn velocity_at(&self, vx_grid: &[f64], vy_grid: &[f64], x_m: f64, y_m: f64) -> (f64, f64) {
        let fx = (x_m / self.dx).clamp(0.0, self.nx as f64);
        let gy = (y_m / self.dy - 0.5).clamp(0.0, (self.ny - 1) as f64);
        let i0 = (fx.floor() as usize).min(self.nx);
        let j0 = (gy.floor() as usize).min(self.ny - 1);
        let i1 = (i0 + 1).min(self.nx);
        let j1 = (j0 + 1).min(self.ny - 1);
        let tx = fx - i0 as f64;
        let ty = gy - j0 as f64;
        let vx00 = vx_grid[j0 * (self.nx + 1) + i0];
        let vx10 = vx_grid[j0 * (self.nx + 1) + i1];
        let vx01 = vx_grid[j1 * (self.nx + 1) + i0];
        let vx11 = vx_grid[j1 * (self.nx + 1) + i1];
        let vx =
            (1.0 - ty) * ((1.0 - tx) * vx00 + tx * vx10) + ty * ((1.0 - tx) * vx01 + tx * vx11);

        let gx = (x_m / self.dx - 0.5).clamp(0.0, (self.nx - 1) as f64);
        let fy = (y_m / self.dy).clamp(0.0, self.ny as f64);
        let i0y = (gx.floor() as usize).min(self.nx - 1);
        let j0y = (fy.floor() as usize).min(self.ny);
        let i1y = (i0y + 1).min(self.nx - 1);
        let j1y = (j0y + 1).min(self.ny);
        let txy = gx - i0y as f64;
        let tyy = fy - j0y as f64;
        let vy00 = vy_grid[j0y * self.nx + i0y];
        let vy10 = vy_grid[j0y * self.nx + i1y];
        let vy01 = vy_grid[j1y * self.nx + i0y];
        let vy11 = vy_grid[j1y * self.nx + i1y];
        let vy = (1.0 - tyy) * ((1.0 - txy) * vy00 + txy * vy10)
            + tyy * ((1.0 - txy) * vy01 + txy * vy11);
        (vx, vy)
    }

    fn trace_particle(
        &self,
        seed: &ParticleSeed,
        vx_grid: &[f64],
        vy_grid: &[f64],
        rk4: bool,
    ) -> Value {
        let sign = if seed.backward { -1.0 } else { 1.0 };
        let lx = self.nx as f64 * self.dx;
        let ly = self.ny as f64 * self.dy;
        let capture_radius = 0.5 * self.dx.min(self.dy);
        let mut x = seed.x_m;
        let mut y = seed.y_m;
        let mut travel_time_s = 0.0;
        let mut path_length_m = 0.0;
        let mut points = vec![[x, y]];
        let mut status = "max_steps";
        let mut captured_well: Option<&str> = None;

        for step in 0..seed.max_steps {
            let (vx1, vy1) = self.velocity_at(vx_grid, vy_grid, x, y);
            let speed1 = vx1.hypot(vy1);
            if speed1 < 1e-14 {
                status = "stagnation";
                break;
            }
            let dt = seed.step_m / speed1;
            let (dx_step, dy_step) = if rk4 {
                let k1x = sign * vx1;
                let k1y = sign * vy1;
                let (vx2, vy2) =
                    self.velocity_at(vx_grid, vy_grid, x + 0.5 * dt * k1x, y + 0.5 * dt * k1y);
                let (k2x, k2y) = (sign * vx2, sign * vy2);
                let (vx3, vy3) =
                    self.velocity_at(vx_grid, vy_grid, x + 0.5 * dt * k2x, y + 0.5 * dt * k2y);
                let (k3x, k3y) = (sign * vx3, sign * vy3);
                let (vx4, vy4) = self.velocity_at(vx_grid, vy_grid, x + dt * k3x, y + dt * k3y);
                let (k4x, k4y) = (sign * vx4, sign * vy4);
                (
                    dt / 6.0 * (k1x + 2.0 * k2x + 2.0 * k3x + k4x),
                    dt / 6.0 * (k1y + 2.0 * k2y + 2.0 * k3y + k4y),
                )
            } else {
                let k1x = sign * vx1;
                let k1y = sign * vy1;
                let (vx2, vy2) = self.velocity_at(vx_grid, vy_grid, x + dt * k1x, y + dt * k1y);
                let (k2x, k2y) = (sign * vx2, sign * vy2);
                (0.5 * dt * (k1x + k2x), 0.5 * dt * (k1y + k2y))
            };

            let nx_pos = x + dx_step;
            let ny_pos = y + dy_step;
            let seg = dx_step.hypot(dy_step);
            path_length_m += seg;
            travel_time_s += dt;
            if !(0.0..=lx).contains(&nx_pos) || !(0.0..=ly).contains(&ny_pos) {
                points.push([nx_pos.clamp(0.0, lx), ny_pos.clamp(0.0, ly)]);
                status = "boundary_exit";
                break;
            }
            x = nx_pos;
            y = ny_pos;
            points.push([x, y]);

            // Avoid stopping on step 0 when seeded on a ring around a well.
            if step > 1
                && let Some(well) = self.wells.iter().find(|w| {
                    let dist = (w.x_m - x).hypot(w.y_m - y);
                    let sink_match = if seed.backward {
                        w.rate_m3_s > 0.0
                    } else {
                        w.rate_m3_s < 0.0
                    };
                    sink_match && dist <= capture_radius
                })
            {
                status = "captured_by_well";
                captured_well = Some(well.name.as_str());
                break;
            }
        }

        Value::object([
            ("name", seed.name.as_str().into()),
            (
                "direction",
                if seed.backward { "backward" } else { "forward" }.into(),
            ),
            ("integrator", if rk4 { "rk4" } else { "rk2" }.into()),
            ("termination", status.into()),
            (
                "captured_well",
                captured_well.map_or(Value::Null, Value::from),
            ),
            ("travel_time_s", travel_time_s.into()),
            ("path_length_m", path_length_m.into()),
            (
                "points_m",
                Value::Array(
                    points
                        .into_iter()
                        .map(|[px, py]| Value::Array(vec![px.into(), py.into()]))
                        .collect(),
                ),
            ),
        ])
    }
}

fn head_color(norm: f64) -> String {
    let t = norm.clamp(0.0, 1.0);
    // Clean perceptually balanced blue -> teal -> sand -> ochre ramp.
    let r = (29.0 + 188.0 * t).round() as u8;
    let g = (78.0 + 125.0 * (1.0 - (2.0 * t - 1.0).abs() * 0.35)).round() as u8;
    let b = (158.0 - 110.0 * t).round() as u8;
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn contour_segments(model: &FlowModel, h: &[f64], level: f64) -> Vec<((f64, f64), (f64, f64))> {
    let mut segs = Vec::new();
    for j in 0..model.ny - 1 {
        for i in 0..model.nx - 1 {
            let x0 = (i as f64 + 0.5) * model.dx;
            let x1 = (i as f64 + 1.5) * model.dx;
            let y0 = (j as f64 + 0.5) * model.dy;
            let y1 = (j as f64 + 1.5) * model.dy;
            let h00 = h[model.idx(i, j)];
            let h10 = h[model.idx(i + 1, j)];
            let h11 = h[model.idx(i + 1, j + 1)];
            let h01 = h[model.idx(i, j + 1)];
            let interp = |a: (f64, f64, f64), b: (f64, f64, f64)| -> Option<(f64, f64)> {
                let (xa, ya, va) = a;
                let (xb, yb, vb) = b;
                if (va - level) * (vb - level) <= 0.0 && (vb - va).abs() > 1e-15 {
                    let f = ((level - va) / (vb - va)).clamp(0.0, 1.0);
                    Some((xa + f * (xb - xa), ya + f * (yb - ya)))
                } else {
                    None
                }
            };
            let p00 = (x0, y0, h00);
            let p10 = (x1, y0, h10);
            let p11 = (x1, y1, h11);
            let p01 = (x0, y1, h01);
            let pts: Vec<(f64, f64)> = [
                interp(p00, p10),
                interp(p10, p11),
                interp(p11, p01),
                interp(p01, p00),
            ]
            .into_iter()
            .flatten()
            .collect();
            if pts.len() >= 2 {
                segs.push((pts[0], pts[1]));
            }
            if pts.len() == 4 {
                segs.push((pts[2], pts[3]));
            }
        }
    }
    segs
}

fn render_flow2d_svg(model: &FlowModel, h: &[f64], streamlines: &[Value]) -> String {
    let width = 680.0;
    let height = 460.0;
    let margin_l = 64.0;
    let margin_t = 44.0;
    let plot_w = 480.0;
    let plot_h = 356.0;
    let lx = model.nx as f64 * model.dx;
    let ly = model.ny as f64 * model.dy;
    let sx = |x: f64| margin_l + (x / lx) * plot_w;
    let sy = |y: f64| margin_t + plot_h - (y / ly) * plot_h;
    let h_min = h.iter().copied().fold(f64::INFINITY, f64::min);
    let h_max = h.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let span = (h_max - h_min).max(1e-9);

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
        "<text x=\"{margin_l}\" y=\"26\" font-size=\"14\" font-weight=\"bold\" fill=\"#1f2328\">2D Hydraulic Head, Contours &amp; Streamlines</text>"
    );

    let cw = plot_w / model.nx as f64;
    let ch = plot_h / model.ny as f64;
    for j in 0..model.ny {
        for i in 0..model.nx {
            let norm = (h[model.idx(i, j)] - h_min) / span;
            let px = margin_l + i as f64 * cw;
            let py = margin_t + (model.ny - 1 - j) as f64 * ch;
            let fill = head_color(norm);
            let _ = writeln!(
                svg,
                "<rect x=\"{px:.2}\" y=\"{py:.2}\" width=\"{:.2}\" height=\"{:.2}\" fill=\"{fill}\"/>",
                cw + 0.4,
                ch + 0.4
            );
        }
    }

    for k in 1..10 {
        let level = h_min + span * (k as f64 / 10.0);
        for ((x1, y1), (x2, y2)) in contour_segments(model, h, level) {
            let _ = writeln!(
                svg,
                "<line x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"#ffffff\" stroke-opacity=\"0.78\" stroke-width=\"1.1\"/>",
                sx(x1),
                sy(y1),
                sx(x2),
                sy(y2)
            );
        }
    }

    for trace in streamlines {
        let Some(Value::Array(pts)) = trace.get("points_m") else {
            continue;
        };
        let mut poly = String::new();
        for pt in pts {
            if let Value::Array(pair) = pt
                && pair.len() == 2
                && let (Some(px), Some(py)) = (pair[0].number(), pair[1].number())
            {
                let _ = write!(poly, "{:.2},{:.2} ", sx(px), sy(py));
            }
        }
        if !poly.is_empty() {
            let _ = writeln!(
                svg,
                "<polyline fill=\"none\" stroke=\"#fde047\" stroke-width=\"1.8\" stroke-linecap=\"round\" points=\"{}\"/>",
                poly.trim_end()
            );
        }
    }

    for well in &model.wells {
        let wx = sx(well.x_m);
        let wy = sy(well.y_m);
        if well.rate_m3_s < 0.0 {
            let _ = writeln!(
                svg,
                "<polygon points=\"{wx:.1},{:.1} {:.1},{:.1} {:.1},{:.1}\" fill=\"#dc2626\" stroke=\"#ffffff\" stroke-width=\"1.2\"/>",
                wy - 6.0,
                wx - 5.5,
                wy + 4.5,
                wx + 5.5,
                wy + 4.5
            );
        } else {
            let _ = writeln!(
                svg,
                "<circle cx=\"{wx:.1}\" cy=\"{wy:.1}\" r=\"5\" fill=\"#2563eb\" stroke=\"#ffffff\" stroke-width=\"1.2\"/>"
            );
        }
    }

    let _ = writeln!(
        svg,
        "<rect x=\"{margin_l}\" y=\"{margin_t}\" width=\"{plot_w}\" height=\"{plot_h}\" fill=\"none\" stroke=\"#1f2328\" stroke-width=\"1.4\"/>"
    );
    let _ = writeln!(
        svg,
        "<text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-size=\"12\" fill=\"#1f2328\">x (0 – {lx:.0} m)</text>",
        margin_l + 0.5 * plot_w,
        margin_t + plot_h + 30.0
    );
    let _ = writeln!(
        svg,
        "<text x=\"20\" y=\"{}\" transform=\"rotate(-90 20,{})\" text-anchor=\"middle\" font-size=\"12\" fill=\"#1f2328\">y (0 – {ly:.0} m)</text>",
        margin_t + 0.5 * plot_h,
        margin_t + 0.5 * plot_h
    );
    // Colorbar
    let bar_x = margin_l + plot_w + 22.0;
    for s in 0..20 {
        let norm = 1.0 - s as f64 / 19.0;
        let by = margin_t + s as f64 * (plot_h / 20.0);
        let _ = writeln!(
            svg,
            "<rect x=\"{bar_x:.1}\" y=\"{by:.1}\" width=\"16\" height=\"{:.1}\" fill=\"{}\"/>",
            plot_h / 20.0 + 0.5,
            head_color(norm)
        );
    }
    let _ = writeln!(
        svg,
        "<rect x=\"{bar_x:.1}\" y=\"{margin_t:.1}\" width=\"16\" height=\"{plot_h:.1}\" fill=\"none\" stroke=\"#1f2328\" stroke-width=\"1\"/>"
    );
    let _ = writeln!(
        svg,
        "<text x=\"{:.1}\" y=\"{:.1}\" font-size=\"11\" fill=\"#1f2328\">{h_max:.2} m</text>",
        bar_x + 22.0,
        margin_t + 10.0
    );
    let _ = writeln!(
        svg,
        "<text x=\"{:.1}\" y=\"{:.1}\" font-size=\"11\" fill=\"#1f2328\">{h_min:.2} m</text>",
        bar_x + 22.0,
        margin_t + plot_h
    );
    svg.push_str("</svg>\n");
    svg
}

pub(crate) fn run(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "2D groundwater flow",
        &[
            "source",
            "nx",
            "ny",
            "dx_m",
            "dy_m",
            "hydraulic_conductivity_m_s",
            "boundaries",
            "aquifer",
            "thickness_m",
            "base_elevation_m",
            "storativity",
            "specific_yield",
            "porosity",
            "recharge_m_s",
            "mode",
            "initial_head_m",
            "duration_s",
            "time_steps",
            "dt_growth",
            "time_stepping",
            "wells",
            "rivers",
            "observation_points",
            "particles",
            "capture_zone_particles_per_well",
            "integrator",
        ],
    )?;
    label(request, "source")?;
    let nx = count(request, "nx", 2, 120)?;
    let ny = count(request, "ny", 2, 120)?;
    if nx * ny > 4096 {
        return Err("Keep nx * ny <= 4096 cells.".into());
    }
    let dx = bounded(request, "dx_m", 1e-3, 1e6)?;
    let dy = bounded(request, "dy_m", 1e-3, 1e6)?;
    let (k, uniform_k) = parse_grid_or_scalar(
        field(request, "hydraulic_conductivity_m_s")?,
        "hydraulic_conductivity_m_s",
        nx,
        ny,
        1e-12,
        1e2,
    )?;

    let aquifer = match request.get("aquifer").and_then(Value::text) {
        None | Some("confined") => AquiferKind::Confined {
            thickness_m: if request.get("thickness_m").is_some() {
                bounded(request, "thickness_m", 1e-2, 1e5)?
            } else {
                10.0
            },
        },
        Some("unconfined") => AquiferKind::Unconfined {
            base_elevation_m: if request.get("base_elevation_m").is_some() {
                bounded(request, "base_elevation_m", -1e5, 1e5)?
            } else {
                0.0
            },
        },
        Some(_) => return Err("Choose confined or unconfined for aquifer.".into()),
    };

    let storativity = match aquifer {
        AquiferKind::Confined { .. } => {
            if request.get("storativity").is_some() {
                bounded(request, "storativity", 1e-8, 1.0)?
            } else {
                1e-4
            }
        }
        AquiferKind::Unconfined { .. } => {
            if request.get("specific_yield").is_some() {
                bounded(request, "specific_yield", 1e-5, 0.7)?
            } else if request.get("storativity").is_some() {
                bounded(request, "storativity", 1e-5, 0.7)?
            } else {
                0.15
            }
        }
    };
    let porosity = if request.get("porosity").is_some() {
        bounded(request, "porosity", 1e-3, 0.95)?
    } else {
        0.25
    };
    let recharge = if request.get("recharge_m_s").is_some() {
        bounded(request, "recharge_m_s", -1e-2, 1e-2)?
    } else {
        0.0
    };

    let bc_obj = field(request, "boundaries")?;
    fields(bc_obj, "boundaries", &["west", "east", "south", "north"])?;
    let boundaries = Boundaries {
        west: parse_boundary(field(bc_obj, "west")?, "west")?,
        east: parse_boundary(field(bc_obj, "east")?, "east")?,
        south: parse_boundary(field(bc_obj, "south")?, "south")?,
        north: parse_boundary(field(bc_obj, "north")?, "north")?,
    };

    let lx = nx as f64 * dx;
    let ly = ny as f64 * dy;
    let mut wells = Vec::new();
    if let Some(raw_wells) = request.get("wells") {
        for (idx, w) in list(raw_wells, "wells", 0, 100)?.iter().enumerate() {
            fields(w, "well", &["name", "x_m", "y_m", "rate_m3_s"])?;
            let x_m = bounded(w, "x_m", 0.0, lx)?;
            let y_m = bounded(w, "y_m", 0.0, ly)?;
            let cell_i = ((x_m / dx).floor() as usize).min(nx - 1);
            let cell_j = ((y_m / dy).floor() as usize).min(ny - 1);
            let name = match w.get("name") {
                Some(_) => label(w, "name")?.to_string(),
                None => format!("Well-{}", idx + 1),
            };
            wells.push(Well {
                name,
                x_m,
                y_m,
                rate_m3_s: bounded(w, "rate_m3_s", -100.0, 100.0)?,
                cell_i,
                cell_j,
            });
        }
    }

    let mut rivers = Vec::new();
    if let Some(raw_rivers) = request.get("rivers") {
        for (idx, r) in list(raw_rivers, "rivers", 0, 200)?.iter().enumerate() {
            fields(
                r,
                "river reach",
                &["name", "x_m", "y_m", "stage_m", "conductance_m2_s"],
            )?;
            let x_m = bounded(r, "x_m", 0.0, lx)?;
            let y_m = bounded(r, "y_m", 0.0, ly)?;
            let name = match r.get("name") {
                Some(_) => label(r, "name")?.to_string(),
                None => format!("River-{}", idx + 1),
            };
            rivers.push(RiverPoint {
                name,
                cell_i: ((x_m / dx).floor() as usize).min(nx - 1),
                cell_j: ((y_m / dy).floor() as usize).min(ny - 1),
                stage_m: bounded(r, "stage_m", -1e5, 1e5)?,
                conductance_m2_s: bounded(r, "conductance_m2_s", 0.0, 1e4)?,
            });
        }
    }

    let mut obs_points = Vec::new();
    if let Some(raw_obs) = request.get("observation_points") {
        for (idx, o) in list(raw_obs, "observation_points", 0, 64)?
            .iter()
            .enumerate()
        {
            fields(o, "observation_point", &["name", "x_m", "y_m"])?;
            let name = match o.get("name") {
                Some(_) => label(o, "name")?.to_string(),
                None => format!("Obs-{}", idx + 1),
            };
            obs_points.push(ObsPoint {
                name,
                x_m: bounded(o, "x_m", 0.0, lx)?,
                y_m: bounded(o, "y_m", 0.0, ly)?,
            });
        }
    }

    let rk4 = match request.get("integrator").and_then(Value::text) {
        None | Some("rk4") => true,
        Some("rk2") => false,
        Some(_) => return Err("Choose rk4 or rk2 for streamline integrator.".into()),
    };

    let mut particles = Vec::new();
    let default_step = 0.25 * dx.min(dy);
    if let Some(raw_parts) = request.get("particles") {
        for (idx, p) in list(raw_parts, "particles", 0, 128)?.iter().enumerate() {
            fields(
                p,
                "particle",
                &["name", "x_m", "y_m", "direction", "max_steps", "step_m"],
            )?;
            let name = match p.get("name") {
                Some(_) => label(p, "name")?.to_string(),
                None => format!("P-{}", idx + 1),
            };
            let backward = match p.get("direction").and_then(Value::text) {
                None | Some("forward") => false,
                Some("backward") => true,
                Some(_) => return Err("Choose forward or backward for particle direction.".into()),
            };
            let max_steps = if p.get("max_steps").is_some() {
                count(p, "max_steps", 1, 20_000)?
            } else {
                2000
            };
            let step_m = if p.get("step_m").is_some() {
                bounded(p, "step_m", 1e-4, 0.5 * dx.min(dy))?
            } else {
                default_step
            };
            particles.push(ParticleSeed {
                name,
                x_m: bounded(p, "x_m", 0.0, lx)?,
                y_m: bounded(p, "y_m", 0.0, ly)?,
                backward,
                max_steps,
                step_m,
            });
        }
    }
    if request.get("capture_zone_particles_per_well").is_some() {
        let n_cap = count(request, "capture_zone_particles_per_well", 0, 24)?;
        let ring = 0.75 * dx.min(dy);
        for well in wells.iter().filter(|w| w.rate_m3_s < 0.0) {
            for k in 0..n_cap {
                let ang = 2.0 * PI * k as f64 / n_cap as f64;
                let px = (well.x_m + ring * ang.cos()).clamp(0.0, lx);
                let py = (well.y_m + ring * ang.sin()).clamp(0.0, ly);
                particles.push(ParticleSeed {
                    name: format!("{}-cap-{}", well.name, k + 1),
                    x_m: px,
                    y_m: py,
                    backward: true,
                    max_steps: 2000,
                    step_m: default_step,
                });
            }
        }
    }

    let model = FlowModel {
        nx,
        ny,
        dx,
        dy,
        k,
        aquifer,
        porosity,
        storativity,
        recharge,
        boundaries,
        wells,
        rivers,
    };

    let default_head = match (model.boundaries.west, model.aquifer) {
        (BoundaryCondition::Dirichlet(h), _) | (BoundaryCondition::Cauchy { head_m: h, .. }, _) => {
            h
        }
        (_, AquiferKind::Unconfined { base_elevation_m }) => base_elevation_m + 10.0,
        _ => 10.0,
    };
    let initial = if let Some(init) = request.get("initial_head_m") {
        parse_grid_or_scalar(init, "initial_head_m", nx, ny, -1e5, 1e5)?.0
    } else {
        vec![default_head; nx * ny]
    };

    let transient = match request.get("mode").and_then(Value::text) {
        None | Some("steady") => false,
        Some("transient") => true,
        Some(_) => return Err("Choose steady or transient for mode.".into()),
    };

    let mut hydrographs: BTreeMap<usize, Vec<(f64, f64, f64)>> = BTreeMap::new();
    for idx in 0..obs_points.len() {
        hydrographs.insert(idx, Vec::new());
    }

    let (head, outer_iters, total_time_s, mass_residual, inflows, outflows, time_steps_used) =
        if !transient {
            let (h, outer) = model.solve_steady(&initial)?;
            let (in_f, out_f, res) = model.mass_balance(&h, 0.0);
            for (idx, obs) in obs_points.iter().enumerate() {
                let hi = model.sample_head(&h, obs.x_m, obs.y_m);
                let h0 = model.sample_head(&initial, obs.x_m, obs.y_m);
                if let Some(series) = hydrographs.get_mut(&idx) {
                    series.push((0.0, hi, h0 - hi));
                }
            }
            (h, outer, 0.0, res, in_f, out_f, 0usize)
        } else {
            let duration = bounded(request, "duration_s", 1e-3, 1e13)?;
            let n_steps = if request.get("time_steps").is_some() {
                count(request, "time_steps", 1, 2000)?
            } else {
                40
            };
            let growth = if request.get("dt_growth").is_some() {
                bounded(request, "dt_growth", 1.0, 2.0)?
            } else {
                1.0
            };
            let theta = match request.get("time_stepping").and_then(Value::text) {
                None | Some("backward-euler") => 1.0,
                Some("crank-nicolson") => 0.5,
                Some(_) => {
                    return Err("Choose backward-euler or crank-nicolson for time_stepping.".into());
                }
            };
            let raw_weights: Vec<f64> = (0..n_steps).map(|k| growth.powi(k as i32)).collect();
            let weight_sum: f64 = raw_weights.iter().sum();
            let mut h_curr = initial.clone();
            let mut time_s = 0.0;
            let mut last_res = 0.0;
            let mut last_in = 0.0;
            let mut last_out = 0.0;
            for w in raw_weights {
                let dt = duration * w / weight_sum;
                let (h_next, h_eval) = model.solve_transient_step(&h_curr, dt, theta)?;
                let storage_rate: f64 = h_next
                    .iter()
                    .zip(&h_curr)
                    .map(|(a, b)| model.storativity * model.dx * model.dy * (a - b) / dt)
                    .sum();
                let (in_f, out_f, res) = model.mass_balance(&h_eval, storage_rate);
                last_res = res;
                last_in = in_f;
                last_out = out_f;
                time_s += dt;
                h_curr = h_next;
                for (idx, obs) in obs_points.iter().enumerate() {
                    let hi = model.sample_head(&h_curr, obs.x_m, obs.y_m);
                    let h0 = model.sample_head(&initial, obs.x_m, obs.y_m);
                    if let Some(series) = hydrographs.get_mut(&idx) {
                        series.push((time_s, hi, h0 - hi));
                    }
                }
            }
            (
                h_curr, n_steps, time_s, last_res, last_in, last_out, n_steps,
            )
        };

    let (vx_grid, vy_grid) = model.staggered_velocities(&head);
    let streamlines: Vec<Value> = particles
        .iter()
        .map(|p| model.trace_particle(p, &vx_grid, &vy_grid, rk4))
        .collect();

    let single_theis = if transient
        && uniform_k
        && matches!(model.aquifer, AquiferKind::Confined { .. })
        && model.wells.len() == 1
        && model.wells[0].rate_m3_s < 0.0
    {
        let AquiferKind::Confined { thickness_m } = model.aquifer else {
            unreachable!()
        };
        Some((
            &model.wells[0],
            model.k[0] * thickness_m,
            model.storativity,
            total_time_s,
        ))
    } else {
        None
    };

    let obs_rows: Vec<Value> = obs_points
        .iter()
        .enumerate()
        .map(|(idx, obs)| {
            let final_h = model.sample_head(&head, obs.x_m, obs.y_m);
            let init_h = model.sample_head(&initial, obs.x_m, obs.y_m);
            let drawdown = init_h - final_h;
            let (theis_s, rel_err) = if let Some((well, t_val, s_val, t_tot)) = single_theis {
                let r = (obs.x_m - well.x_m).hypot(obs.y_m - well.y_m);
                if r > 0.0 && t_tot > 0.0 {
                    let u = r * r * s_val / (4.0 * t_val * t_tot);
                    let s_th = (-well.rate_m3_s) / (4.0 * PI * t_val) * theis_well_function(u);
                    let err_pct = if s_th.abs() > 1e-12 {
                        100.0 * (drawdown - s_th).abs() / s_th
                    } else {
                        0.0
                    };
                    (Value::from(s_th), Value::from(err_pct))
                } else {
                    (Value::Null, Value::Null)
                }
            } else {
                (Value::Null, Value::Null)
            };
            let series = hydrographs
                .get(&idx)
                .map(|rows| {
                    Value::Array(
                        rows.iter()
                            .map(|&(t, h_t, s_t)| {
                                Value::object([
                                    ("time_s", t.into()),
                                    ("head_m", h_t.into()),
                                    ("drawdown_m", s_t.into()),
                                ])
                            })
                            .collect(),
                    )
                })
                .unwrap_or_else(|| Value::Array(Vec::new()));
            Value::object([
                ("name", obs.name.as_str().into()),
                ("x_m", obs.x_m.into()),
                ("y_m", obs.y_m.into()),
                ("head_m", final_h.into()),
                ("drawdown_m", drawdown.into()),
                ("theis_analytical_drawdown_m", theis_s),
                ("theis_relative_error_percent", rel_err),
                ("hydrograph", series),
            ])
        })
        .collect();

    let center_j = model.ny / 2;
    let center_profile: Vec<Value> = (0..model.nx)
        .map(|i| {
            Value::object([
                ("x_m", ((i as f64 + 0.5) * model.dx).into()),
                ("head_m", head[model.idx(i, center_j)].into()),
            ])
        })
        .collect();

    let head_rows: Vec<Value> = (0..model.ny)
        .map(|j| {
            Value::Array(
                (0..model.nx)
                    .map(|i| head[model.idx(i, j)].into())
                    .collect(),
            )
        })
        .collect();

    let river_fluxes: Vec<Value> = model
        .rivers
        .iter()
        .map(|r| {
            let h_cell = head[model.idx(r.cell_i, r.cell_j)];
            Value::object([
                ("name", r.name.as_str().into()),
                ("stage_m", r.stage_m.into()),
                ("aquifer_head_m", h_cell.into()),
                (
                    "flux_to_aquifer_m3_s",
                    (r.conductance_m2_s * (r.stage_m - h_cell)).into(),
                ),
            ])
        })
        .collect();

    let h_min = head.iter().copied().fold(f64::INFINITY, f64::min);
    let h_max = head.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let svg = render_flow2d_svg(&model, &head, &streamlines);

    Ok(receipt(
        FORMAT,
        request,
        Value::object([
            (
                "mode",
                if transient { "transient" } else { "steady" }.into(),
            ),
            (
                "aquifer",
                match model.aquifer {
                    AquiferKind::Confined { .. } => "confined",
                    AquiferKind::Unconfined { .. } => "unconfined",
                }
                .into(),
            ),
            ("nx", (nx as f64).into()),
            ("ny", (ny as f64).into()),
            ("dx_m", dx.into()),
            ("dy_m", dy.into()),
            ("elapsed_time_s", total_time_s.into()),
            ("time_steps", (time_steps_used as f64).into()),
            ("outer_iterations", (outer_iters as f64).into()),
            ("head_min_m", h_min.into()),
            ("head_max_m", h_max.into()),
            ("head_m", Value::Array(head_rows)),
            ("center_profile", Value::Array(center_profile)),
            ("observation_points", Value::Array(obs_rows)),
            ("river_fluxes", Value::Array(river_fluxes)),
            ("streamlines", Value::Array(streamlines)),
            (
                "mass_balance",
                Value::object([
                    ("inflows_m3_s", inflows.into()),
                    ("outflows_m3_s", outflows.into()),
                    ("closure_residual_m3_s", mass_residual.into()),
                ]),
            ),
            ("flow2d_svg", svg.into()),
        ]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steady_2d_linear_head_gradient_matches_analytical() {
        let req = crate::json::parse(
            r#"{
                "source": "1D analytical linear head benchmark embedded in 2D",
                "nx": 25,
                "ny": 10,
                "dx_m": 10.0,
                "dy_m": 10.0,
                "hydraulic_conductivity_m_s": 1e-4,
                "thickness_m": 20.0,
                "boundaries": {
                    "west": {"kind": "dirichlet", "head_m": 20.0},
                    "east": {"kind": "dirichlet", "head_m": 10.0},
                    "south": {"kind": "neumann", "flux_m2_s": 0.0},
                    "north": {"kind": "neumann", "flux_m2_s": 0.0}
                }
            }"#,
        )
        .unwrap();
        let receipt = run(&req).unwrap();
        let res = field(&receipt, "result").unwrap();
        let rows = list(field(res, "head_m").unwrap(), "head_m", 10, 10).unwrap();
        let mut max_err = 0.0_f64;
        for row in rows {
            let cols = list(row, "row", 25, 25).unwrap();
            for (i, cell) in cols.iter().enumerate() {
                let x = (i as f64 + 0.5) * 10.0;
                let exact = 20.0 - 10.0 * (x / 250.0);
                max_err = max_err.max((cell.number().unwrap() - exact).abs());
            }
        }
        assert!(max_err < 1e-10, "linear head error {max_err}");
        let closure = field(field(res, "mass_balance").unwrap(), "closure_residual_m3_s")
            .unwrap()
            .number()
            .unwrap();
        assert!(closure.abs() < 1e-12, "mass balance closure {closure}");
    }

    #[test]
    fn steady_unconfined_dupuit_parabola_matches_analytical() {
        let req = crate::json::parse(
            r#"{
                "source": "Unconfined Dupuit-Forchheimer analytical parabola",
                "aquifer": "unconfined",
                "base_elevation_m": 0.0,
                "nx": 40,
                "ny": 6,
                "dx_m": 5.0,
                "dy_m": 5.0,
                "hydraulic_conductivity_m_s": 2e-4,
                "boundaries": {
                    "west": {"kind": "dirichlet", "head_m": 12.0},
                    "east": {"kind": "dirichlet", "head_m": 6.0},
                    "south": {"kind": "neumann", "flux_m2_s": 0.0},
                    "north": {"kind": "neumann", "flux_m2_s": 0.0}
                }
            }"#,
        )
        .unwrap();
        let receipt = run(&req).unwrap();
        let res = field(&receipt, "result").unwrap();
        let prof = list(field(res, "center_profile").unwrap(), "profile", 40, 40).unwrap();
        let mut max_err = 0.0_f64;
        for p in prof {
            let x = p.get("x_m").unwrap().number().unwrap();
            let h = p.get("head_m").unwrap().number().unwrap();
            // Dupuit with harmonic face K*h matches continuous analytical h(x) to O(dx^2).
            let exact = (144.0 + (36.0 - 144.0) * (x / 200.0)).sqrt();
            max_err = max_err.max((h - exact).abs());
        }
        assert!(max_err < 2e-3, "Dupuit error {max_err}");
    }

    #[test]
    fn transient_theis_well_drawdown_within_one_percent() {
        // 61x61 confined aquifer, dx=dy=20 m -> center cell at (610, 610).
        // r = 100 m and r = 160 m are 5 and 8 cells away from wellbore singularity.
        let req = crate::json::parse(
            r#"{
                "source": "Theis (1935) analytical transient pumping well benchmark",
                "aquifer": "confined",
                "mode": "transient",
                "nx": 61,
                "ny": 61,
                "dx_m": 20.0,
                "dy_m": 20.0,
                "hydraulic_conductivity_m_s": 1e-4,
                "thickness_m": 10.0,
                "storativity": 1e-4,
                "initial_head_m": 50.0,
                "duration_s": 1500.0,
                "time_steps": 60,
                "dt_growth": 1.06,
                "time_stepping": "crank-nicolson",
                "boundaries": {
                    "west": {"kind": "dirichlet", "head_m": 50.0},
                    "east": {"kind": "dirichlet", "head_m": 50.0},
                    "south": {"kind": "dirichlet", "head_m": 50.0},
                    "north": {"kind": "dirichlet", "head_m": 50.0}
                },
                "wells": [
                    {"name": "PW-1", "x_m": 610.0, "y_m": 610.0, "rate_m3_s": -0.01}
                ],
                "observation_points": [
                    {"name": "Obs-100m", "x_m": 710.0, "y_m": 610.0},
                    {"name": "Obs-160m", "x_m": 770.0, "y_m": 610.0}
                ]
            }"#,
        )
        .unwrap();
        let receipt = run(&req).unwrap();
        let res = field(&receipt, "result").unwrap();
        let obs = list(field(res, "observation_points").unwrap(), "obs", 2, 2).unwrap();
        for o in obs {
            let name = o.get("name").unwrap().text().unwrap();
            let err = o
                .get("theis_relative_error_percent")
                .unwrap()
                .number()
                .unwrap();
            let dd = o.get("drawdown_m").unwrap().number().unwrap();
            let theis = o
                .get("theis_analytical_drawdown_m")
                .unwrap()
                .number()
                .unwrap();
            assert!(
                err < 1.0 && dd > 0.2,
                "{name}: drawdown={dd:.5} vs Theis={theis:.5}, err={err:.4}%"
            );
        }
    }

    #[test]
    fn cauchy_river_and_rk4_capture_zone_streamlines() {
        let req = crate::json::parse(
            r#"{
                "source": "Regional flow with Cauchy river and pumping well capture zone",
                "nx": 30,
                "ny": 20,
                "dx_m": 25.0,
                "dy_m": 25.0,
                "hydraulic_conductivity_m_s": 5e-5,
                "thickness_m": 15.0,
                "porosity": 0.2,
                "boundaries": {
                    "west": {"kind": "dirichlet", "head_m": 25.0},
                    "east": {"kind": "cauchy", "head_m": 15.0, "conductance_m_s": 1e-5},
                    "south": {"kind": "neumann", "flux_m2_s": 0.0},
                    "north": {"kind": "neumann", "flux_m2_s": 0.0}
                },
                "wells": [
                    {"name": "P1", "x_m": 450.0, "y_m": 250.0, "rate_m3_s": -0.002}
                ],
                "rivers": [
                    {"name": "R1", "x_m": 200.0, "y_m": 250.0, "stage_m": 24.0, "conductance_m2_s": 1e-3}
                ],
                "capture_zone_particles_per_well": 8
            }"#,
        )
        .unwrap();
        let receipt = run(&req).unwrap();
        let res = field(&receipt, "result").unwrap();
        let traces = list(field(res, "streamlines").unwrap(), "streamlines", 8, 8).unwrap();
        assert!(
            traces
                .iter()
                .any(|t| { t.get("termination").and_then(Value::text) == Some("boundary_exit") })
        );
        let closure = field(field(res, "mass_balance").unwrap(), "closure_residual_m3_s")
            .unwrap()
            .number()
            .unwrap();
        assert!(closure.abs() < 1e-11, "closure residual {closure}");
        let svg = field(res, "flow2d_svg").unwrap().text().unwrap();
        assert!(svg.contains("<svg") && svg.contains("<polyline"));
    }
}

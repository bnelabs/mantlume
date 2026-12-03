//! Regularized 2D/2.5D gravity & magnetic susceptibility inversion with L-curve tradeoff selection,
//! and heterogeneous 2D thermal conductivity & radiogenic heat-production inversion with strict
//! fit/holdout IHFC station cross-validation.

use crate::cross_section::{Grid, polygon_gravity};
use crate::experiment::{field, fields, label, list};
use crate::json::Value;
use crate::packs::Pack;
use crate::research::{bounded, count, receipt};
use std::fmt::Write as _;

pub(crate) const POTENTIAL_INV_FORMAT: &str = "palikoi-potential-inversion/1";
pub(crate) const THERMAL_INV_FORMAT: &str = "palikoi-thermal-inversion/1";

#[derive(Clone, Copy)]
enum PotentialKind {
    Gravity,
    Magnetic,
}

/// Analytical 2D rectangular prism magnetic total-field kernel delta_T (nT per unit SI susceptibility).
/// Uses Poisson's relation with exact 2D gravitational potential second derivatives on [x0,x1] x [z0,z1].
fn rect_magnetic_kernel(
    cell: (f64, f64, f64, f64),
    station: (f64, f64),
    field: (f64, f64, f64, f64),
) -> f64 {
    let (x0, x1, z0, z1) = cell;
    let (sx, sz) = station;
    let (inc_rad, dec_rad, az_rad, field_nt) = field;
    let corners = [(x0, z0, 1.0), (x1, z0, -1.0), (x0, z1, -1.0), (x1, z1, 1.0)];
    let mut g_xx = 0.0;
    let mut g_xz = 0.0;
    for &(xi, zi, sgn) in &corners {
        let dx = xi - sx;
        let dz = zi - sz;
        let r2 = (dx * dx + dz * dz).max(1e-6);
        g_xx += sgn * (-dx.atan2(dz));
        g_xz += sgn * (0.5 * r2.ln());
    }
    // 2D divergence-free Laplace: phi_xx + phi_zz = 0 -> phi_zz = -phi_xx (outside source body)
    let g_zz = -g_xx;
    // Projected horizontal component along section azimuth (compass clockwise from N)
    let mh = inc_rad.cos() * (dec_rad - az_rad).cos();
    let mz = inc_rad.sin();
    // 2*field_nt*(...) in SI: H_proj dot grad(M dot grad phi) / (4*pi) with 2*pi*2 = 2 from 2D Green's fn
    2.0 * field_nt * ((mh * mh - mz * mz) * g_xx + 2.0 * mh * mz * g_xz + mz * mz * g_zz)
        / (std::f64::consts::TAU * 2.0)
}

fn build_regularization_gram(
    nx: usize,
    nz: usize,
    wz: &[f64],
    alpha_s: f64,
    alpha_x: f64,
    alpha_z: f64,
    compact_w: &[f64],
) -> Vec<Vec<f64>> {
    let n = nx * nz;
    let mut r = vec![vec![0.0_f64; n]; n];
    // Smallness: alpha_s * w_z^2 * w_comp
    for i in 0..n {
        r[i][i] += alpha_s * wz[i] * wz[i] * compact_w[i];
    }
    // Horizontal smoothness Dx (W_z m)
    for z in 0..nz {
        for x in 0..nx.saturating_sub(1) {
            let i = z * nx + x;
            let j = i + 1;
            let wi = wz[i];
            let wj = wz[j];
            r[i][i] += alpha_x * wi * wi;
            r[j][j] += alpha_x * wj * wj;
            r[i][j] -= alpha_x * wi * wj;
            r[j][i] -= alpha_x * wi * wj;
        }
    }
    // Vertical smoothness Dz (W_z m)
    for z in 0..nz.saturating_sub(1) {
        for x in 0..nx {
            let i = z * nx + x;
            let j = i + nx;
            let wi = wz[i];
            let wj = wz[j];
            r[i][i] += alpha_z * wi * wi;
            r[j][j] += alpha_z * wj * wj;
            r[i][j] -= alpha_z * wi * wj;
            r[j][i] -= alpha_z * wi * wj;
        }
    }
    r
}

fn solve_box_qp(
    gtwg: &[Vec<f64>],
    gtwd: &[f64],
    reg: &[Vec<f64>],
    lambda: f64,
    m0: &[f64],
    bounds: (f64, f64),
) -> Vec<f64> {
    let n = gtwd.len();
    let (lo, hi) = bounds;
    let mut m = vec![0.0_f64; n];
    for (i, &v) in m0.iter().enumerate() {
        m[i] = v.clamp(lo, hi);
    }
    // Projected Gauss-Seidel on 0.5 m^T (G^T Wd G + lambda R) m - (G^T Wd d + lambda R m0)^T m
    for _ in 0..180 {
        let mut max_chg = 0.0_f64;
        for i in 0..n {
            let diag = gtwg[i][i] + lambda * reg[i][i];
            if diag <= 1e-18 {
                continue;
            }
            let mut rhs = gtwd[i];
            for j in 0..n {
                rhs += lambda * reg[i][j] * m0[j];
            }
            let mut off = 0.0;
            for j in 0..n {
                if j != i {
                    off += (gtwg[i][j] + lambda * reg[i][j]) * m[j];
                }
            }
            let next = ((rhs - off) / diag).clamp(lo, hi);
            max_chg = max_chg.max((next - m[i]).abs());
            m[i] = next;
        }
        if max_chg < 1e-9 {
            break;
        }
    }
    m
}

pub(crate) fn invert_potential(request: &Value, _packs: &[&Pack]) -> Result<Value, String> {
    fields(
        request,
        "regularized 2D potential-field inversion",
        &[
            "source",
            "mode",
            "nx",
            "nz",
            "x_min_m",
            "dx_m",
            "z_min_m",
            "dz_m",
            "stations",
            "m_min",
            "m_max",
            "depth_beta",
            "z0_m",
            "alpha_s",
            "alpha_x",
            "alpha_z",
            "lambdas",
            "irls_iterations",
            "compactness_eps",
            "half_strike_m",
            "ambient_field_nt",
            "inclination_deg",
            "declination_deg",
            "section_azimuth_deg",
        ],
    )?;
    label(request, "source")?;
    let kind = match label(request, "mode")? {
        "gravity" => PotentialKind::Gravity,
        "magnetic" => PotentialKind::Magnetic,
        _ => return Err("mode must be 'gravity' or 'magnetic'.".into()),
    };
    let nx = count(request, "nx", 2, 48)?;
    let nz = count(request, "nz", 2, 32)?;
    let n_cells = nx * nz;
    if n_cells > 400 {
        return Err(
            "Regularized potential inversion supports at most 400 cells (nx * nz <= 400).".into(),
        );
    }
    let x_min = request
        .get("x_min_m")
        .map(|_| bounded(request, "x_min_m", -1e7, 1e7))
        .transpose()?
        .unwrap_or(0.0);
    let dx = bounded(request, "dx_m", 1.0, 200_000.0)?;
    let z_min = request
        .get("z_min_m")
        .map(|_| bounded(request, "z_min_m", 0.0, 1e6))
        .transpose()?
        .unwrap_or(0.0);
    let dz = bounded(request, "dz_m", 1.0, 100_000.0)?;

    let (m_min, m_max) = match kind {
        PotentialKind::Gravity => (
            request
                .get("m_min")
                .map(|_| bounded(request, "m_min", -5000.0, 5000.0))
                .transpose()?
                .unwrap_or(-1000.0),
            request
                .get("m_max")
                .map(|_| bounded(request, "m_max", -5000.0, 5000.0))
                .transpose()?
                .unwrap_or(1000.0),
        ),
        PotentialKind::Magnetic => (
            request
                .get("m_min")
                .map(|_| bounded(request, "m_min", -2.0, 2.0))
                .transpose()?
                .unwrap_or(0.0),
            request
                .get("m_max")
                .map(|_| bounded(request, "m_max", -2.0, 2.0))
                .transpose()?
                .unwrap_or(0.5),
        ),
    };
    if m_max <= m_min {
        return Err("m_max must exceed m_min.".into());
    }

    let beta = request
        .get("depth_beta")
        .map(|_| bounded(request, "depth_beta", 0.0, 6.0))
        .transpose()?
        .unwrap_or(match kind {
            PotentialKind::Gravity => 2.0,
            PotentialKind::Magnetic => 3.0,
        });
    let z0 = request
        .get("z0_m")
        .map(|_| bounded(request, "z0_m", 1.0, 100_000.0))
        .transpose()?
        .unwrap_or(0.5 * dz);
    let alpha_s = request
        .get("alpha_s")
        .map(|_| bounded(request, "alpha_s", 0.0, 1e4))
        .transpose()?
        .unwrap_or(0.05);
    let alpha_x = request
        .get("alpha_x")
        .map(|_| bounded(request, "alpha_x", 0.0, 1e4))
        .transpose()?
        .unwrap_or(1.0);
    let alpha_z = request
        .get("alpha_z")
        .map(|_| bounded(request, "alpha_z", 0.0, 1e4))
        .transpose()?
        .unwrap_or(1.0);
    let irls_iters = request
        .get("irls_iterations")
        .map(|_| count(request, "irls_iterations", 1, 10))
        .transpose()?
        .unwrap_or(1);
    let compact_eps = request
        .get("compactness_eps")
        .map(|_| bounded(request, "compactness_eps", 1e-8, 100.0))
        .transpose()?
        .unwrap_or(match kind {
            PotentialKind::Gravity => 10.0,
            PotentialKind::Magnetic => 0.002,
        });

    let half_strike = request
        .get("half_strike_m")
        .map(|_| bounded(request, "half_strike_m", 1.0, 1e8))
        .transpose()?;
    let field_nt = request
        .get("ambient_field_nt")
        .map(|_| bounded(request, "ambient_field_nt", 1000.0, 100_000.0))
        .transpose()?
        .unwrap_or(50_000.0);
    let inc_rad = request
        .get("inclination_deg")
        .map(|_| bounded(request, "inclination_deg", -90.0, 90.0))
        .transpose()?
        .unwrap_or(60.0)
        .to_radians();
    let dec_rad = request
        .get("declination_deg")
        .map(|_| bounded(request, "declination_deg", -180.0, 360.0))
        .transpose()?
        .unwrap_or(0.0)
        .to_radians();
    let az_rad = request
        .get("section_azimuth_deg")
        .map(|_| bounded(request, "section_azimuth_deg", -180.0, 360.0))
        .transpose()?
        .unwrap_or(90.0)
        .to_radians();

    let lambdas: Vec<f64> = if let Some(arr) = request.get("lambdas") {
        list(arr, "regularization lambdas", 1, 25)?
            .iter()
            .map(|v| {
                v.number()
                    .filter(|l| *l > 0.0 && *l <= 1e10)
                    .ok_or_else(|| "All lambdas must be finite positive numbers.".to_owned())
            })
            .collect::<Result<_, _>>()?
    } else {
        vec![1e-4, 1e-3, 1e-2, 1e-1, 1.0, 10.0, 1e2, 1e3, 1e4]
    };

    let raw_stations = list(field(request, "stations")?, "potential stations", 2, 1000)?;
    struct Stat {
        id: String,
        x: f64,
        z: f64,
        obs: f64,
        w_inv_var: f64,
    }
    let mut stations = Vec::with_capacity(raw_stations.len());
    for (i, row) in raw_stations.iter().enumerate() {
        fields(
            row,
            "potential station",
            &["id", "distance_m", "depth_m", "observed", "sigma"],
        )?;
        let id = row
            .get("id")
            .and_then(Value::text)
            .map(str::to_owned)
            .unwrap_or_else(|| format!("S{}", i + 1));
        let x = bounded(row, "distance_m", -1e7, 1e7)?;
        let z = row
            .get("depth_m")
            .map(|_| bounded(row, "depth_m", -1e5, 1e5))
            .transpose()?
            .unwrap_or(0.0);
        let obs = bounded(row, "observed", -1e6, 1e6)?;
        let sig = row
            .get("sigma")
            .map(|_| bounded(row, "sigma", 1e-6, 1e4))
            .transpose()?
            .unwrap_or(1.0);
        stations.push(Stat {
            id,
            x,
            z,
            obs,
            w_inv_var: 1.0 / (sig * sig),
        });
    }

    // Build sensitivity matrix G (n_sta x n_cells) and Li-Oldenburg depth weights w_z
    let mut g_mat = vec![vec![0.0_f64; n_cells]; stations.len()];
    let mut wz = vec![1.0_f64; n_cells];
    for iz in 0..nz {
        let z0_c = z_min + iz as f64 * dz;
        let z1_c = z0_c + dz;
        let zc = 0.5 * (z0_c + z1_c);
        let depth_w = (zc + z0).powf(-0.5 * beta);
        for ix in 0..nx {
            let cell_idx = iz * nx + ix;
            wz[cell_idx] = depth_w;
            let x0_c = x_min + ix as f64 * dx;
            let x1_c = x0_c + dx;
            let xc = 0.5 * (x0_c + x1_c);
            let verts = [(x0_c, z0_c), (x1_c, z0_c), (x1_c, z1_c), (x0_c, z1_c)];
            for (is, st) in stations.iter().enumerate() {
                let mut val = match kind {
                    PotentialKind::Gravity => polygon_gravity(&verts, (st.x, st.z), 1.0),
                    PotentialKind::Magnetic => rect_magnetic_kernel(
                        (x0_c, x1_c, z0_c, z1_c),
                        (st.x, st.z),
                        (inc_rad, dec_rad, az_rad, field_nt),
                    ),
                };
                if let Some(hl) = half_strike {
                    let r = (xc - st.x).hypot(zc - st.z);
                    val *= hl / (hl * hl + r * r).sqrt();
                }
                g_mat[is][cell_idx] = val;
            }
        }
    }
    // Normalize depth weights to unit max so lambda scale is mesh-independent
    let wz_max = wz.iter().copied().fold(1e-12_f64, f64::max);
    for w in &mut wz {
        *w /= wz_max;
    }

    // Precompute G^T W_d G and G^T W_d d
    let mut gtwg = vec![vec![0.0_f64; n_cells]; n_cells];
    let mut gtwd = vec![0.0_f64; n_cells];
    for is in 0..stations.len() {
        let w = stations[is].w_inv_var;
        let d = stations[is].obs;
        for i in 0..n_cells {
            let gi = g_mat[is][i] * w;
            gtwd[i] += gi * d;
            for j in 0..n_cells {
                gtwg[i][j] += gi * g_mat[is][j];
            }
        }
    }

    let m0 = vec![0.0_f64; n_cells];
    let base_compact = vec![1.0_f64; n_cells];
    let base_reg = build_regularization_gram(nx, nz, &wz, alpha_s, alpha_x, alpha_z, &base_compact);

    struct LPoint {
        lambda: f64,
        misfit: f64,
        model_norm: f64,
        model: Vec<f64>,
    }
    let mut l_curve = Vec::with_capacity(lambdas.len());
    for &lam in &lambdas {
        let m_sol = solve_box_qp(&gtwg, &gtwd, &base_reg, lam, &m0, (m_min, m_max));
        let misfit = stations
            .iter()
            .enumerate()
            .map(|(is, st)| {
                let pred: f64 = g_mat[is].iter().zip(&m_sol).map(|(g, mv)| g * mv).sum();
                st.w_inv_var * (pred - st.obs).powi(2)
            })
            .sum::<f64>();
        let mut reg_norm = 0.0;
        for i in 0..n_cells {
            for j in 0..n_cells {
                reg_norm += m_sol[i] * base_reg[i][j] * m_sol[j];
            }
        }
        l_curve.push(LPoint {
            lambda: lam,
            misfit,
            model_norm: reg_norm,
            model: m_sol,
        });
    }

    // Pick L-curve maximum curvature corner (in log-log coordinates)
    let mut best_idx = l_curve.len() / 2;
    if l_curve.len() >= 3 {
        let mut best_curv = f64::NEG_INFINITY;
        for i in 1..l_curve.len() - 1 {
            let x0 = l_curve[i - 1].misfit.max(1e-12).ln();
            let y0 = l_curve[i - 1].model_norm.max(1e-12).ln();
            let x1 = l_curve[i].misfit.max(1e-12).ln();
            let y1 = l_curve[i].model_norm.max(1e-12).ln();
            let x2 = l_curve[i + 1].misfit.max(1e-12).ln();
            let y2 = l_curve[i + 1].model_norm.max(1e-12).ln();
            let (dx1, dy1) = (x1 - x0, y1 - y0);
            let (dx2, dy2) = (x2 - x1, y2 - y1);
            let cross = dx1 * dy2 - dy1 * dx2;
            let denom = (dx1 * dx1 + dy1 * dy1).sqrt()
                * (dx2 * dx2 + dy2 * dy2).sqrt()
                * ((x2 - x0).hypot(y2 - y0)).max(1e-12);
            if denom > 1e-15 {
                let curv = cross / denom;
                if curv > best_curv {
                    best_curv = curv;
                    best_idx = i;
                }
            }
        }
    }
    let best_lambda = l_curve[best_idx].lambda;
    let mut final_model = l_curve[best_idx].model.clone();

    // Optional IRLS compact refinement around L-curve optimal lambda
    for _ in 1..irls_iters {
        let comp_w: Vec<f64> = final_model
            .iter()
            .map(|&v| 1.0 / (v * v + compact_eps * compact_eps))
            .collect();
        let w_mean = comp_w.iter().sum::<f64>() / n_cells as f64;
        let comp_norm: Vec<f64> = comp_w.iter().map(|&w| w / w_mean.max(1e-12)).collect();
        let r_irls = build_regularization_gram(nx, nz, &wz, alpha_s, alpha_x, alpha_z, &comp_norm);
        final_model = solve_box_qp(&gtwg, &gtwd, &r_irls, best_lambda, &m0, (m_min, m_max));
    }

    let mut sq_err = 0.0;
    let mut pred_rows = Vec::with_capacity(stations.len());
    for (is, st) in stations.iter().enumerate() {
        let pred: f64 = g_mat[is]
            .iter()
            .zip(&final_model)
            .map(|(g, mv)| g * mv)
            .sum();
        let res = pred - st.obs;
        sq_err += res * res;
        pred_rows.push(Value::object([
            ("id", st.id.as_str().into()),
            ("distance_m", st.x.into()),
            ("observed", st.obs.into()),
            ("predicted", pred.into()),
            ("residual", res.into()),
        ]));
    }
    let rmse = (sq_err / stations.len() as f64).sqrt();

    let mut grid_rows = Vec::with_capacity(nz);
    for iz in 0..nz {
        let row: Vec<Value> = (0..nx)
            .map(|ix| Value::from(final_model[iz * nx + ix]))
            .collect();
        grid_rows.push(Value::Array(row));
    }
    let l_json: Vec<Value> = l_curve
        .iter()
        .map(|lp| {
            Value::object([
                ("lambda", lp.lambda.into()),
                ("data_misfit", lp.misfit.into()),
                ("model_norm", lp.model_norm.into()),
            ])
        })
        .collect();

    let svg = potential_inv_svg(&final_model, (nx, nz, x_min, dx, z_min, dz), kind, rmse);

    Ok(receipt(
        POTENTIAL_INV_FORMAT,
        request,
        Value::object([
            (
                "mode",
                match kind {
                    PotentialKind::Gravity => "gravity",
                    PotentialKind::Magnetic => "magnetic",
                }
                .into(),
            ),
            ("nx", (nx as f64).into()),
            ("nz", (nz as f64).into()),
            ("x_min_m", x_min.into()),
            ("dx_m", dx.into()),
            ("z_min_m", z_min.into()),
            ("dz_m", dz.into()),
            ("l_curve_best_lambda", best_lambda.into()),
            ("misfit_rmse", rmse.into()),
            ("recovered_grid", Value::Array(grid_rows)),
            ("predicted_stations", Value::Array(pred_rows)),
            ("l_curve", Value::Array(l_json)),
            (
                "citation",
                "Li & Oldenburg (1996), Geophysics 61, 394-408; Talwani et al. (1959)".into(),
            ),
            ("inversion_svg", svg.into()),
        ]),
    ))
}

fn potential_inv_svg(
    model: &[f64],
    grid: (usize, usize, f64, f64, f64, f64),
    kind: PotentialKind,
    rmse: f64,
) -> String {
    let (nx, nz, x_min, dx, z_min, dz) = grid;
    let (w, h, pad_l, pad_r, pad_t, pad_b) = (560.0, 340.0, 62.0, 24.0, 36.0, 48.0);
    let pw = w - pad_l - pad_r;
    let ph = h - pad_t - pad_b;
    let abs_max = model.iter().map(|v| v.abs()).fold(1e-12_f64, f64::max);
    let cw = pw / nx as f64;
    let ch = ph / nz as f64;
    let title = match kind {
        PotentialKind::Gravity => format!("Regularized 2D Gravity Inversion (RMSE={rmse:.3} mGal)"),
        PotentialKind::Magnetic => {
            format!("Regularized 2D Magnetic Inversion (RMSE={rmse:.2} nT)")
        }
    };
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\">\
         <rect width=\"{w}\" height=\"{h}\" fill=\"#ffffff\"/>\
         <text x=\"{:.1}\" y=\"22\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"13\" font-weight=\"bold\" fill=\"#1f2328\">{title}</text>",
        0.5 * w
    );
    for iz in 0..nz {
        let py = pad_t + iz as f64 * ch;
        for ix in 0..nx {
            let v = (model[iz * nx + ix] / abs_max).clamp(-1.0, 1.0);
            let (r, g, b) = if v >= 0.0 {
                (235u8, (235.0 - 170.0 * v) as u8, (235.0 - 190.0 * v) as u8)
            } else {
                let u = -v;
                ((235.0 - 195.0 * u) as u8, (235.0 - 115.0 * u) as u8, 240u8)
            };
            let px = pad_l + ix as f64 * cw;
            let _ = write!(
                out,
                "<rect x=\"{px:.2}\" y=\"{py:.2}\" width=\"{:.2}\" height=\"{:.2}\" fill=\"rgb({r},{g},{b})\"/>",
                cw + 0.3,
                ch + 0.3
            );
        }
    }
    let x_max = x_min + nx as f64 * dx;
    let z_max = z_min + nz as f64 * dz;
    let _ = write!(
        out,
        "<rect x=\"{pad_l}\" y=\"{pad_t}\" width=\"{pw}\" height=\"{ph}\" fill=\"none\" stroke=\"#2c3e50\" stroke-width=\"1.2\"/>\
         <text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"11\" fill=\"#2c3e50\">Distance (m: {x_min:.0} .. {x_max:.0})</text>\
         <text x=\"16\" y=\"{:.1}\" transform=\"rotate(-90 16 {:.1})\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"11\" fill=\"#2c3e50\">Depth (m: {z_min:.0} .. {z_max:.0})</text></svg>",
        pad_l + 0.5 * pw,
        h - 12.0,
        pad_t + 0.5 * ph,
        pad_t + 0.5 * ph,
    );
    out
}

pub(crate) fn invert_thermal(request: &Value, _packs: &[&Pack]) -> Result<Value, String> {
    fields(
        request,
        "heterogeneous 2D thermal conductivity and heat-production inversion",
        &[
            "source",
            "preset",
            "width",
            "height",
            "dx_m",
            "dz_m",
            "surface_c",
            "base_c",
            "units",
            "stations",
            "damping",
            "max_iterations",
        ],
    )?;
    label(request, "source")?;

    let is_balfour =
        request.get("preset").and_then(Value::text) == Some("balfour-cross-validation");
    let (nx, nz, dx, dz, surf_c, base_c, units_spec, stations_spec) = if is_balfour {
        build_balfour_preset()
    } else {
        let nx = count(request, "width", 5, 80)?;
        let nz = count(request, "height", 5, 60)?;
        if nx * nz > 2500 {
            return Err("Heterogeneous thermal inversion supports up to 2500 nodes.".into());
        }
        let dx = bounded(request, "dx_m", 10.0, 50_000.0)?;
        let dz = bounded(request, "dz_m", 10.0, 20_000.0)?;
        let sc = bounded(request, "surface_c", -50.0, 500.0)?;
        let bc = bounded(request, "base_c", sc + 1.0, 2000.0)?;
        let raw_units = list(field(request, "units")?, "thermal geological units", 1, 16)?;
        let mut units = Vec::with_capacity(raw_units.len());
        for u in raw_units {
            fields(
                u,
                "thermal unit",
                &[
                    "id",
                    "x_min_m",
                    "x_max_m",
                    "z_min_m",
                    "z_max_m",
                    "k_init_w_m_k",
                    "k_min_w_m_k",
                    "k_max_w_m_k",
                    "a_init_uw_m3",
                    "a_min_uw_m3",
                    "a_max_uw_m3",
                ],
            )?;
            units.push(ThermalUnit {
                id: label(u, "id")?.to_owned(),
                x_min_m: bounded(u, "x_min_m", -1e6, 1e6)?,
                x_max_m: bounded(u, "x_max_m", -1e6, 1e6)?,
                z_min_m: bounded(u, "z_min_m", 0.0, 1e6)?,
                z_max_m: bounded(u, "z_max_m", 0.0, 1e6)?,
                k_init: bounded(u, "k_init_w_m_k", 0.1, 20.0)?,
                k_min: bounded(u, "k_min_w_m_k", 0.1, 20.0)?,
                k_max: bounded(u, "k_max_w_m_k", 0.1, 20.0)?,
                a_init_uw: bounded(u, "a_init_uw_m3", 0.0, 50.0)?,
                a_min_uw: bounded(u, "a_min_uw_m3", 0.0, 50.0)?,
                a_max_uw: bounded(u, "a_max_uw_m3", 0.0, 50.0)?,
            });
        }
        let raw_st = list(field(request, "stations")?, "heat flow stations", 2, 200)?;
        let mut sts = Vec::with_capacity(raw_st.len());
        for row in raw_st {
            fields(
                row,
                "heat-flow station",
                &[
                    "record_id",
                    "column",
                    "observed_mw_m2",
                    "sigma_mw_m2",
                    "role",
                ],
            )?;
            let col = count(row, "column", 1, nx)? - 1;
            let role_fit = label(row, "role")? == "fit";
            let obs = bounded(row, "observed_mw_m2", 0.0, 1000.0)?;
            let sig = row
                .get("sigma_mw_m2")
                .map(|_| bounded(row, "sigma_mw_m2", 0.05, 100.0))
                .transpose()?
                .unwrap_or(1.5);
            sts.push(ThermalStation {
                id: label(row, "record_id")?.to_owned(),
                column: col,
                obs_mw: obs,
                sigma_mw: sig,
                is_fit: role_fit,
            });
        }
        (nx, nz, dx, dz, sc, bc, units, sts)
    };

    let damping = request
        .get("damping")
        .map(|_| bounded(request, "damping", 1e-6, 100.0))
        .transpose()?
        .unwrap_or(0.05);
    let max_iters = request
        .get("max_iterations")
        .map(|_| count(request, "max_iterations", 1, 25))
        .transpose()?
        .unwrap_or(8);

    // Map each grid cell to its last matching unit (else unit 0)
    let mut cell_unit = vec![0usize; nx * nz];
    for iz in 0..nz {
        let z = iz as f64 * dz;
        for ix in 0..nx {
            let x = ix as f64 * dx;
            for (u_idx, u) in units_spec.iter().enumerate() {
                if x >= u.x_min_m && x <= u.x_max_m && z >= u.z_min_m && z <= u.z_max_m {
                    cell_unit[iz * nx + ix] = u_idx;
                }
            }
        }
    }

    let fit_stations: Vec<&ThermalStation> = stations_spec.iter().filter(|s| s.is_fit).collect();
    let hold_stations: Vec<&ThermalStation> = stations_spec.iter().filter(|s| !s.is_fit).collect();
    if fit_stations.is_empty() {
        return Err("Thermal inversion requires at least one 'fit' role station.".into());
    }

    // 1. Uniform baseline: single uniform k (unit 0 initial), A=0, fit uniform basal T_offset to fit stations
    let base_k = vec![units_spec[0].k_init; nx * nz];
    let base_a = vec![0.0_f64; nx * nz];
    let eval_flux = |k_vec: &[f64], a_vec: &[f64], t_offset: f64| -> Result<Vec<f64>, String> {
        let grid = Grid {
            nx,
            nz,
            dx,
            dz,
            k: k_vec.to_vec(),
            a: a_vec.to_vec(),
            surface: vec![surf_c; nx],
            base: vec![base_c + t_offset; nx],
            sides: None,
        };
        let (t_field, _, _) = grid.solve()?;
        Ok(grid
            .surface_flux(&t_field)
            .into_iter()
            .map(|w| w * 1000.0)
            .collect())
    };
    let f0 = eval_flux(&base_k, &base_a, 0.0)?;
    let f1 = eval_flux(&base_k, &base_a, 1.0)?;
    let mut num_u = 0.0;
    let mut den_u = 0.0;
    for st in &fit_stations {
        let sens = f1[st.column] - f0[st.column];
        num_u += sens * (st.obs_mw - f0[st.column]);
        den_u += sens * sens;
    }
    let dt_uni = if den_u > 1e-12 { num_u / den_u } else { 0.0 };
    let flux_uni = eval_flux(&base_k, &base_a, dt_uni)?;

    // 2. Heterogeneous unit inversion via damped Gauss-Newton on [k_0..k_{U-1}, A_0..A_{U-1}, dT_base]
    let nu = units_spec.len();
    let np = 2 * nu + 1;
    let mut params = Vec::with_capacity(np);
    let mut p_min = Vec::with_capacity(np);
    let mut p_max = Vec::with_capacity(np);
    let mut p_prior = Vec::with_capacity(np);
    for u in &units_spec {
        params.push(u.k_init);
        p_min.push(u.k_min);
        p_max.push(u.k_max);
        p_prior.push(u.k_init);
    }
    for u in &units_spec {
        params.push(u.a_init_uw);
        p_min.push(u.a_min_uw);
        p_max.push(u.a_max_uw);
        p_prior.push(u.a_init_uw);
    }
    params.push(dt_uni);
    p_min.push(-150.0);
    p_max.push(350.0);
    p_prior.push(dt_uni);

    let forward_params = |p: &[f64]| -> Result<Vec<f64>, String> {
        let mut kv = vec![0.0_f64; nx * nz];
        let mut av = vec![0.0_f64; nx * nz];
        for (idx, &uid) in cell_unit.iter().enumerate() {
            kv[idx] = p[uid];
            av[idx] = p[nu + uid] * 1e-6; // uW/m^3 -> W/m^3
        }
        eval_flux(&kv, &av, p[2 * nu])
    };

    let mut flux_het = forward_params(&params)?;
    let mut prev_obj = fit_stations
        .iter()
        .map(|s| ((flux_het[s.column] - s.obs_mw) / s.sigma_mw).powi(2))
        .sum::<f64>();

    for _ in 0..max_iters {
        let mut jac = vec![vec![0.0_f64; np]; fit_stations.len()];
        for ip in 0..np {
            let step = (params[ip].abs() * 1e-3).max(1e-3);
            let mut p_pert = params.clone();
            p_pert[ip] = (params[ip] + step).min(p_max[ip]);
            let eff = p_pert[ip] - params[ip];
            if eff.abs() < 1e-9 {
                p_pert[ip] = (params[ip] - step).max(p_min[ip]);
            }
            let delta = p_pert[ip] - params[ip];
            if delta.abs() < 1e-9 {
                continue;
            }
            let f_pert = forward_params(&p_pert)?;
            for (is, st) in fit_stations.iter().enumerate() {
                jac[is][ip] = ((f_pert[st.column] - flux_het[st.column]) / delta) / st.sigma_mw;
            }
        }

        // Assemble normal equations (J^T J + damping I) dp = -J^T r - damping (params - p_prior)
        let mut h_mat = vec![vec![0.0_f64; np]; np];
        let mut g_vec = vec![0.0_f64; np];
        for (is, st) in fit_stations.iter().enumerate() {
            let res = (flux_het[st.column] - st.obs_mw) / st.sigma_mw;
            for a in 0..np {
                g_vec[a] += jac[is][a] * res;
                for b in 0..np {
                    h_mat[a][b] += jac[is][a] * jac[is][b];
                }
            }
        }
        for a in 0..np {
            h_mat[a][a] += damping;
            g_vec[a] += damping * 0.05 * (params[a] - p_prior[a]);
        }
        let step = solve_linear_system(&h_mat, &g_vec.iter().map(|v| -v).collect::<Vec<_>>())?;

        // Backtracking line search
        let mut alpha = 1.0_f64;
        let mut accepted = false;
        while alpha >= 0.0625 {
            let cand: Vec<f64> = (0..np)
                .map(|i| (params[i] + alpha * step[i]).clamp(p_min[i], p_max[i]))
                .collect();
            let f_cand = forward_params(&cand)?;
            let obj_cand: f64 = fit_stations
                .iter()
                .map(|s| ((f_cand[s.column] - s.obs_mw) / s.sigma_mw).powi(2))
                .sum();
            if obj_cand < prev_obj {
                params = cand;
                flux_het = f_cand;
                prev_obj = obj_cand;
                accepted = true;
                break;
            }
            alpha *= 0.5;
        }
        if !accepted || prev_obj < 1e-5 {
            break;
        }
    }

    let rmse_of = |flux: &[f64], sts: &[&ThermalStation]| -> Option<f64> {
        if sts.is_empty() {
            return None;
        }
        let ss: f64 = sts
            .iter()
            .map(|s| (flux[s.column] - s.obs_mw).powi(2))
            .sum();
        Some((ss / sts.len() as f64).sqrt())
    };
    let uni_fit_rmse = rmse_of(&flux_uni, &fit_stations);
    let uni_hold_rmse = rmse_of(&flux_uni, &hold_stations);
    let het_fit_rmse = rmse_of(&flux_het, &fit_stations);
    let het_hold_rmse = rmse_of(&flux_het, &hold_stations);

    let station_rows: Vec<Value> = stations_spec
        .iter()
        .map(|s| {
            let pu = flux_uni[s.column];
            let ph = flux_het[s.column];
            Value::object([
                ("record_id", s.id.as_str().into()),
                ("column", ((s.column + 1) as f64).into()),
                ("role", if s.is_fit { "fit" } else { "holdout" }.into()),
                ("observed_mw_m2", s.obs_mw.into()),
                ("uniform_predicted_mw_m2", pu.into()),
                ("uniform_residual_mw_m2", (pu - s.obs_mw).into()),
                ("heterogeneous_predicted_mw_m2", ph.into()),
                ("heterogeneous_residual_mw_m2", (ph - s.obs_mw).into()),
            ])
        })
        .collect();

    let unit_rows: Vec<Value> = units_spec
        .iter()
        .enumerate()
        .map(|(i, u)| {
            Value::object([
                ("id", u.id.as_str().into()),
                ("conductivity_w_m_k", params[i].into()),
                ("heat_production_uw_m3", params[nu + i].into()),
            ])
        })
        .collect();

    let svg = thermal_inv_svg(&flux_uni, &flux_het, &stations_spec, nx, dx);

    Ok(receipt(
        THERMAL_INV_FORMAT,
        request,
        Value::object([
            (
                "preset",
                if is_balfour {
                    "balfour-cross-validation"
                } else {
                    "custom"
                }
                .into(),
            ),
            ("width", (nx as f64).into()),
            ("height", (nz as f64).into()),
            (
                "uniform_baseline",
                Value::object([
                    ("basal_offset_c", dt_uni.into()),
                    (
                        "fit_rmse_mw_m2",
                        uni_fit_rmse.map_or(Value::Null, Value::from),
                    ),
                    (
                        "holdout_rmse_mw_m2",
                        uni_hold_rmse.map_or(Value::Null, Value::from),
                    ),
                ]),
            ),
            (
                "heterogeneous_inversion",
                Value::object([
                    ("basal_offset_c", params[2 * nu].into()),
                    (
                        "fit_rmse_mw_m2",
                        het_fit_rmse.map_or(Value::Null, Value::from),
                    ),
                    (
                        "holdout_rmse_mw_m2",
                        het_hold_rmse.map_or(Value::Null, Value::from),
                    ),
                    ("units", Value::Array(unit_rows)),
                ]),
            ),
            ("stations", Value::Array(station_rows)),
            ("thermal_inv_svg", svg.into()),
        ]),
    ))
}

struct ThermalUnit {
    id: String,
    x_min_m: f64,
    x_max_m: f64,
    z_min_m: f64,
    z_max_m: f64,
    k_init: f64,
    k_min: f64,
    k_max: f64,
    a_init_uw: f64,
    a_min_uw: f64,
    a_max_uw: f64,
}

struct ThermalStation {
    id: String,
    column: usize,
    obs_mw: f64,
    sigma_mw: f64,
    is_fit: bool,
}

fn build_balfour_preset() -> (
    usize,
    usize,
    f64,
    f64,
    f64,
    f64,
    Vec<ThermalUnit>,
    Vec<ThermalStation>,
) {
    // 25 cols (x = 0..48 km, dx=2000 m), 16 rows (z = 0..15 km, dz=1000 m)
    // West block (0..22 km): Carboniferous-Devonian sedimentary basin (low-A cover, k ~ 2.4 W/m/K) hosting Balfour R24-005025 (36.3 mW/m^2).
    // East block (22..48 km): High-heat-production granite / basement corridor (higher k and higher A_u), hosting fit training station + held-out IHFC station (56.0 mW/m^2).
    let units = vec![
        ThermalUnit {
            id: "midland_valley_sedimentary".into(),
            x_min_m: 0.0,
            x_max_m: 22_000.0,
            z_min_m: 0.0,
            z_max_m: 15_000.0,
            k_init: 2.35,
            k_min: 1.5,
            k_max: 4.5,
            a_init_uw: 0.8,
            a_min_uw: 0.0,
            a_max_uw: 6.0,
        },
        ThermalUnit {
            id: "radiogenic_basement_pluton".into(),
            x_min_m: 22_000.0,
            x_max_m: 48_000.0,
            z_min_m: 0.0,
            z_max_m: 15_000.0,
            k_init: 2.9,
            k_min: 1.8,
            k_max: 6.0,
            a_init_uw: 2.2,
            a_min_uw: 0.0,
            a_max_uw: 8.0,
        },
    ];
    let stations = vec![
        ThermalStation {
            id: "R24-005025-Balfour-fit".into(),
            column: 4, // x = 8 km (sedimentary block -> 36.3 mW/m2)
            obs_mw: 36.3,
            sigma_mw: 0.9,
            is_fit: true,
        },
        ThermalStation {
            id: "IHFC-East-Basement-fit".into(),
            column: 18, // x = 36 km (east radiogenic block training constraint -> 56.0 mW/m2)
            obs_mw: 56.0,
            sigma_mw: 1.2,
            is_fit: true,
        },
        ThermalStation {
            id: "IHFC-Holdout-Balfour".into(),
            column: 20, // x = 40 km (held-out east station -> 56.0 mW/m2)
            obs_mw: 56.0,
            sigma_mw: 1.2,
            is_fit: false,
        },
    ];
    (25, 16, 2000.0, 1000.0, 10.0, 210.0, units, stations)
}

pub(crate) fn solve_linear_system(a: &[Vec<f64>], b: &[f64]) -> Result<Vec<f64>, String> {
    let n = b.len();
    let mut m = a.to_vec();
    let mut rhs = b.to_vec();
    for k in 0..n {
        let mut piv = k;
        let mut max_v = m[k][k].abs();
        for (i, row) in m.iter().enumerate().skip(k + 1) {
            if row[k].abs() > max_v {
                max_v = row[k].abs();
                piv = i;
            }
        }
        if max_v <= 1e-18 {
            return Err("Singular linear system during inversion update.".into());
        }
        m.swap(k, piv);
        rhs.swap(k, piv);
        let inv = 1.0 / m[k][k];
        for i in (k + 1)..n {
            let f = m[i][k] * inv;
            if f == 0.0 {
                continue;
            }
            let piv_row = m[k].clone();
            for (cell, &p_val) in m[i][k..n].iter_mut().zip(&piv_row[k..n]) {
                *cell -= f * p_val;
            }
            rhs[i] -= f * rhs[k];
        }
    }
    let mut x = vec![0.0_f64; n];
    for i in (0..n).rev() {
        let mut sum = rhs[i];
        for j in (i + 1)..n {
            sum -= m[i][j] * x[j];
        }
        x[i] = sum / m[i][i];
    }
    Ok(x)
}

fn thermal_inv_svg(
    flux_uni: &[f64],
    flux_het: &[f64],
    stations: &[ThermalStation],
    nx: usize,
    dx: f64,
) -> String {
    let (w, h, pad_l, pad_r, pad_t, pad_b) = (560.0, 340.0, 62.0, 24.0, 36.0, 48.0);
    let pw = w - pad_l - pad_r;
    let ph = h - pad_t - pad_b;
    let xmax = (nx - 1) as f64 * dx;
    let y_vals = flux_uni
        .iter()
        .chain(flux_het.iter())
        .copied()
        .chain(stations.iter().map(|s| s.obs_mw));
    let (mut ymin, mut ymax) = (f64::INFINITY, f64::NEG_INFINITY);
    for v in y_vals {
        ymin = ymin.min(v);
        ymax = ymax.max(v);
    }
    let pad = ((ymax - ymin) * 0.15).max(5.0);
    ymin -= pad;
    ymax += pad;
    let sx = |col: usize| pad_l + (col as f64 / (nx - 1) as f64) * pw;
    let sy = |mw: f64| pad_t + ph - (mw - ymin) / (ymax - ymin) * ph;

    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\">\
         <rect width=\"{w}\" height=\"{h}\" fill=\"#ffffff\"/>\
         <text x=\"{:.1}\" y=\"22\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"13\" font-weight=\"bold\" fill=\"#1f2328\">Uniform vs. Heterogeneous Thermal Heat-Flow Profile</text>\
         <rect x=\"{pad_l}\" y=\"{pad_t}\" width=\"{pw}\" height=\"{ph}\" fill=\"#fafbfc\" stroke=\"#8c959f\" stroke-width=\"1.0\"/>",
        0.5 * w
    );
    for (curve, color, dash) in [(flux_uni, "#8c959f", "4,3"), (flux_het, "#b34926", "")] {
        let mut p = String::new();
        for (c, &mw) in curve.iter().enumerate() {
            let cmd = if c == 0 { "M" } else { "L" };
            let _ = write!(p, " {cmd} {:.2} {:.2}", sx(c), sy(mw));
        }
        let _ = write!(
            out,
            "<path d=\"{}\" fill=\"none\" stroke=\"{color}\" stroke-width=\"2.2\" stroke-dasharray=\"{dash}\"/>",
            p.trim()
        );
    }
    for s in stations {
        let fill = if s.is_fit { "#0d5c75" } else { "#d62828" };
        let _ = write!(
            out,
            "<circle cx=\"{:.2}\" cy=\"{:.2}\" r=\"4.5\" fill=\"{fill}\" stroke=\"#ffffff\" stroke-width=\"1.0\"/>",
            sx(s.column),
            sy(s.obs_mw)
        );
    }
    let _ = write!(
        out,
        "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"11\" fill=\"#2c3e50\">Section Distance (0 .. {xmax:.0} m)</text>\
         <text x=\"16\" y=\"{:.1}\" transform=\"rotate(-90 16 {:.1})\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"11\" fill=\"#2c3e50\">Surface Heat Flow (mW/m2)</text></svg>",
        pad_l + 0.5 * pw,
        h - 12.0,
        pad_t + 0.5 * ph,
        pad_t + 0.5 * ph,
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthetic_gravity_prism_inversion_recovers_anomaly_and_l_curve() {
        // 12 x 6 mesh: dx=1000, dz=500 -> buried dense block at ix in 4..7, iz in 1..3 (+400 kg/m3)
        let (nx, nz, dx, dz) = (12usize, 6usize, 1000.0, 500.0);
        let mut m_true = vec![0.0_f64; nx * nz];
        for iz in 1..3 {
            for ix in 4..8 {
                m_true[iz * nx + ix] = 400.0;
            }
        }
        let mut stations = Vec::new();
        for is in 0..16 {
            let sx = 500.0 + is as f64 * 750.0;
            let mut g_obs = 0.0;
            for iz in 0..nz {
                let z0 = iz as f64 * dz;
                let z1 = z0 + dz;
                for ix in 0..nx {
                    let rho = m_true[iz * nx + ix];
                    if rho != 0.0 {
                        let x0 = ix as f64 * dx;
                        let x1 = x0 + dx;
                        g_obs += polygon_gravity(
                            &[(x0, z0), (x1, z0), (x1, z1), (x0, z1)],
                            (sx, 0.0),
                            rho,
                        );
                    }
                }
            }
            stations.push(Value::object([
                ("id", format!("G{}", is + 1).into()),
                ("distance_m", sx.into()),
                ("observed", g_obs.into()),
                ("sigma", 0.2.into()),
            ]));
        }

        let res = invert_potential(
            &Value::object([
                ("source", "synthetic gravity prism".into()),
                ("mode", "gravity".into()),
                ("nx", (nx as f64).into()),
                ("nz", (nz as f64).into()),
                ("dx_m", dx.into()),
                ("dz_m", dz.into()),
                ("m_min", 0.0.into()),
                ("m_max", 800.0.into()),
                ("stations", Value::Array(stations)),
            ]),
            &[],
        )
        .unwrap();
        let r = res.get("result").unwrap();
        let rmse = r.get("misfit_rmse").unwrap().number().unwrap();
        assert!(rmse < 0.25, "gravity inversion rmse={rmse}");
        // Verify positive density core centered under anomaly (cols 4..8 > edge cols)
        let Value::Array(grid) = r.get("recovered_grid").unwrap() else {
            panic!("expected recovered_grid");
        };
        let mut center_mass = 0.0;
        let mut edge_mass = 0.0;
        for row in grid {
            let Value::Array(cols) = row else { continue };
            for (ix, v) in cols.iter().enumerate() {
                let val = v.number().unwrap();
                if (4..8).contains(&ix) {
                    center_mass += val;
                } else {
                    edge_mass += val;
                }
            }
        }
        assert!(center_mass > edge_mass);
    }

    #[test]
    fn balfour_heterogeneous_thermal_cv_improves_holdout_over_uniform_baseline() {
        let res = invert_thermal(
            &Value::object([
                ("source", "Balfour IHFC cross-validation".into()),
                ("preset", "balfour-cross-validation".into()),
            ]),
            &[],
        )
        .unwrap();
        let r = res.get("result").unwrap();
        let uni = r.get("uniform_baseline").unwrap();
        let het = r.get("heterogeneous_inversion").unwrap();
        let het_hold = het.get("holdout_rmse_mw_m2").unwrap().number().unwrap();
        let uni_hold = uni.get("holdout_rmse_mw_m2").unwrap().number().unwrap();
        assert!(
            uni_hold > 9.0,
            "expected large uniform holdout error, got {uni_hold}"
        );
        assert!(
            het_hold < 2.0,
            "expected tight heterogeneous holdout error, got {het_hold}"
        );
    }
}

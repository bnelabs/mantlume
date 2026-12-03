//! GNSS velocity-gradient strain tensor analysis (Delaunay triangulation and distance-weighted
//! Shen et al. 1996 regularized inversion) and bounded Okada rectangular fault-slip inversion.

use super::{
    dislocation::{PatchGeometry, displacement_at},
    mapped_fault,
};
use crate::experiment::{field, fields, label, list};
use crate::geophysics_inv::solve_linear_system;
use crate::json::Value;
use crate::packs::Pack;
use crate::research::{bounded, receipt};
use std::fmt::Write as _;

pub(crate) const STRAIN_FORMAT: &str = "palikoi-gnss-strain/1";
pub(crate) const SLIP_INV_FORMAT: &str = "palikoi-okada-slip-inversion/1";

#[derive(Clone, Copy)]
struct GnssStation {
    east: f64,
    north: f64,
    ve: f64,
    vn: f64,
    se: f64,
    sn: f64,
}

fn tensor_invariants(l11: f64, l12: f64, l21: f64, l22: f64) -> [f64; 8] {
    // 2D horizontal velocity gradient L = [[dve/de, dve/dn], [dvn/de, dvn/dn]]
    let exx = l11;
    let eyy = l22;
    let exy = 0.5 * (l12 + l21);
    let omega_en = 0.5 * (l12 - l21); // positive clockwise rotation rate (rad/yr)
    let dil = exx + eyy;
    let max_shear = ((0.5 * (exx - eyy)).powi(2) + exy * exy).sqrt();
    let e1 = 0.5 * dil + max_shear;
    let e2 = 0.5 * dil - max_shear;
    let sec_inv = (exx * exx + eyy * eyy + 2.0 * exy * exy).sqrt();
    // Compass azimuth (clockwise from North) of principal extension axis e1
    let theta_east_ccw = 0.5 * (2.0 * exy).atan2(exx - eyy);
    let az_deg = (90.0 - theta_east_ccw.to_degrees()).rem_euclid(180.0);
    [exx, eyy, exy, dil, max_shear, sec_inv, omega_en, az_deg]
        .into_iter()
        .collect::<Vec<_>>()
        .try_into()
        .unwrap_or([exx, eyy, exy, dil, max_shear, sec_inv, e1, e2])
}

#[derive(Clone, Copy)]
struct TensorSummary {
    exx: f64,
    eyy: f64,
    exy: f64,
    dilatation: f64,
    max_shear: f64,
    second_invariant: f64,
    rotation_rad: f64,
    e1: f64,
    e2: f64,
    e1_azimuth_deg: f64,
}

impl TensorSummary {
    fn from_grad(l11: f64, l12: f64, l21: f64, l22: f64) -> Self {
        let exx = l11;
        let eyy = l22;
        let exy = 0.5 * (l12 + l21);
        let rotation_rad = 0.5 * (l12 - l21);
        let dilatation = exx + eyy;
        let max_shear = ((0.5 * (exx - eyy)).powi(2) + exy * exy).sqrt();
        let e1 = 0.5 * dilatation + max_shear;
        let e2 = 0.5 * dilatation - max_shear;
        let second_invariant = (exx * exx + eyy * eyy + 2.0 * exy * exy).sqrt();
        let theta_east = 0.5 * (2.0 * exy).atan2(exx - eyy);
        let e1_azimuth_deg = (90.0 - theta_east.to_degrees()).rem_euclid(180.0);
        let _ = tensor_invariants;
        Self {
            exx,
            eyy,
            exy,
            dilatation,
            max_shear,
            second_invariant,
            rotation_rad,
            e1,
            e2,
            e1_azimuth_deg,
        }
    }

    fn to_pairs(self) -> Vec<(&'static str, Value)> {
        vec![
            ("exx_per_yr", self.exx.into()),
            ("eyy_per_yr", self.eyy.into()),
            ("exy_per_yr", self.exy.into()),
            ("dilatation_per_yr", self.dilatation.into()),
            ("max_shear_per_yr", self.max_shear.into()),
            ("second_invariant_per_yr", self.second_invariant.into()),
            ("rotation_rad_per_yr", self.rotation_rad.into()),
            (
                "rotation_deg_per_myr",
                (self.rotation_rad.to_degrees() * 1e6).into(),
            ),
            ("e1_per_yr", self.e1.into()),
            ("e2_per_yr", self.e2.into()),
            ("e1_azimuth_deg", self.e1_azimuth_deg.into()),
        ]
    }
}

fn in_circumcircle(p: (f64, f64), a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> bool {
    let orient = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
    let (ax, ay) = (a.0 - p.0, a.1 - p.1);
    let (bx, by) = (b.0 - p.0, b.1 - p.1);
    let (cx, cy) = (c.0 - p.0, c.1 - p.1);
    let det = (ax * ax + ay * ay) * (bx * cy - cx * by) - (bx * bx + by * by) * (ax * cy - cx * ay)
        + (cx * cx + cy * cy) * (ax * by - bx * ay);
    if orient >= 0.0 {
        det > 1e-12
    } else {
        det < -1e-12
    }
}

fn delaunay_2d(pts: &[(f64, f64)]) -> Vec<[usize; 3]> {
    let n = pts.len();
    if n < 3 {
        return Vec::new();
    }
    let (mut xmin, mut xmax, mut ymin, mut ymax) = (
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
    );
    for &(x, y) in pts {
        xmin = xmin.min(x);
        xmax = xmax.max(x);
        ymin = ymin.min(y);
        ymax = ymax.max(y);
    }
    let span = (xmax - xmin).max(ymax - ymin).max(1.0);
    let cx = 0.5 * (xmin + xmax);
    let cy = 0.5 * (ymin + ymax);
    let mut all = pts.to_vec();
    // Super-triangle vertices at n, n+1, n+2
    all.push((cx - 20.0 * span, cy - 10.0 * span));
    all.push((cx + 20.0 * span, cy - 10.0 * span));
    all.push((cx, cy + 25.0 * span));

    let mut tris = vec![[n, n + 1, n + 2]];
    for i in 0..n {
        let p = all[i];
        let mut bad = Vec::new();
        let mut keep = Vec::new();
        for t in tris {
            if in_circumcircle(p, all[t[0]], all[t[1]], all[t[2]]) {
                bad.push(t);
            } else {
                keep.push(t);
            }
        }
        // Boundary polygon edges (appear only once among bad triangles)
        let mut edges = Vec::new();
        for t in &bad {
            for e in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                if let Some(pos) = edges.iter().position(|&(u, v)| u == e.1 && v == e.0) {
                    edges.remove(pos);
                } else {
                    edges.push(e);
                }
            }
        }
        for (u, v) in edges {
            keep.push([u, v, i]);
        }
        tris = keep;
    }
    tris.retain(|t| t[0] < n && t[1] < n && t[2] < n);
    tris
}

fn triangle_strain(pts: &[GnssStation], t: [usize; 3]) -> Option<(f64, f64, TensorSummary)> {
    let (a, b, c) = (pts[t[0]], pts[t[1]], pts[t[2]]);
    let x1 = b.east - a.east;
    let y1 = b.north - a.north;
    let x2 = c.east - a.east;
    let y2 = c.north - a.north;
    let det = x1 * y2 - x2 * y1;
    if det.abs() <= 1e-6 {
        return None;
    }
    let dve1 = b.ve - a.ve;
    let dve2 = c.ve - a.ve;
    let dvn1 = b.vn - a.vn;
    let dvn2 = c.vn - a.vn;
    let l11 = (y2 * dve1 - y1 * dve2) / det;
    let l12 = (-x2 * dve1 + x1 * dve2) / det;
    let l21 = (y2 * dvn1 - y1 * dvn2) / det;
    let l22 = (-x2 * dvn1 + x1 * dvn2) / det;
    let ce = (a.east + b.east + c.east) / 3.0;
    let cn = (a.north + b.north + c.north) / 3.0;
    Some((ce, cn, TensorSummary::from_grad(l11, l12, l21, l22)))
}

fn shen_point_strain(
    stations: &[GnssStation],
    qe: f64,
    qn: f64,
    decay_m: f64,
) -> Result<TensorSummary, String> {
    // Unknowns: [u0_e, u0_n, l11, l12, l21, l22]
    let mut h = vec![vec![0.0_f64; 6]; 6];
    let mut rhs = vec![0.0_f64; 6];
    for s in stations {
        let dx = s.east - qe;
        let dy = s.north - qn;
        let d2 = dx * dx + dy * dy;
        let g_w = (-0.5 * d2 / (decay_m * decay_m)).exp();
        let we = g_w / (s.se * s.se);
        let wn = g_w / (s.sn * s.sn);
        let row_e = [1.0, 0.0, dx, dy, 0.0, 0.0];
        let row_n = [0.0, 1.0, 0.0, 0.0, dx, dy];
        for i in 0..6 {
            rhs[i] += row_e[i] * we * s.ve + row_n[i] * wn * s.vn;
            for j in 0..6 {
                h[i][j] += row_e[i] * we * row_e[j] + row_n[i] * wn * row_n[j];
            }
        }
    }
    for (i, row) in h.iter_mut().enumerate().skip(2) {
        row[i] += 1e-18;
    }
    let sol = solve_linear_system(&h, &rhs)?;
    Ok(TensorSummary::from_grad(sol[2], sol[3], sol[4], sol[5]))
}

pub(crate) fn analyze_strain(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "GNSS velocity-gradient strain analysis",
        &[
            "source",
            "mode",
            "distance_decay_m",
            "stations",
            "query_points",
        ],
    )?;
    label(request, "source")?;
    let mode = request.get("mode").and_then(Value::text).unwrap_or("both");
    if !matches!(mode, "delaunay" | "grid" | "both") {
        return Err("mode must be 'delaunay', 'grid', or 'both'.".into());
    }
    let decay_m = request
        .get("distance_decay_m")
        .map(|_| bounded(request, "distance_decay_m", 10.0, 1e7))
        .transpose()?
        .unwrap_or(50_000.0);

    let raw_st = list(
        field(request, "stations")?,
        "GNSS velocity stations",
        3,
        2000,
    )?;
    let mut stations = Vec::with_capacity(raw_st.len());
    let mut names = Vec::with_capacity(raw_st.len());
    let mut coords = Vec::with_capacity(raw_st.len());
    for (i, row) in raw_st.iter().enumerate() {
        fields(
            row,
            "GNSS station",
            &[
                "id",
                "east_m",
                "north_m",
                "ve_m_yr",
                "vn_m_yr",
                "sigma_e_m_yr",
                "sigma_n_m_yr",
            ],
        )?;
        let id = row
            .get("id")
            .and_then(Value::text)
            .map(str::to_owned)
            .unwrap_or_else(|| format!("GNSS{}", i + 1));
        let east = bounded(row, "east_m", -1e8, 1e8)?;
        let north = bounded(row, "north_m", -1e8, 1e8)?;
        let ve = bounded(row, "ve_m_yr", -10.0, 10.0)?;
        let vn = bounded(row, "vn_m_yr", -10.0, 10.0)?;
        let se = row
            .get("sigma_e_m_yr")
            .map(|_| bounded(row, "sigma_e_m_yr", 1e-6, 1.0))
            .transpose()?
            .unwrap_or(0.001);
        let sn = row
            .get("sigma_n_m_yr")
            .map(|_| bounded(row, "sigma_n_m_yr", 1e-6, 1.0))
            .transpose()?
            .unwrap_or(0.001);
        stations.push(GnssStation {
            east,
            north,
            ve,
            vn,
            se,
            sn,
        });
        names.push(id);
        coords.push((east, north));
    }

    let mut tri_rows = Vec::new();
    let mut svg_tensors = Vec::new();
    if mode == "delaunay" || mode == "both" {
        let tris = delaunay_2d(&coords);
        for t in tris {
            if let Some((ce, cn, ts)) = triangle_strain(&stations, t) {
                svg_tensors.push((ce, cn, ts));
                let mut pairs = vec![
                    (
                        "vertices",
                        Value::Array(
                            t.iter()
                                .map(|&idx| Value::from(names[idx].as_str()))
                                .collect(),
                        ),
                    ),
                    ("centroid_east_m", ce.into()),
                    ("centroid_north_m", cn.into()),
                ];
                pairs.extend(ts.to_pairs());
                tri_rows.push(Value::object(pairs));
            }
        }
    }

    let mut reg_rows = Vec::new();
    if mode == "grid" || mode == "both" {
        if let Some(qp) = request.get("query_points") {
            for (i, qrow) in list(qp, "strain query points", 1, 500)?.iter().enumerate() {
                fields(qrow, "strain query point", &["id", "east_m", "north_m"])?;
                let qid = qrow
                    .get("id")
                    .and_then(Value::text)
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("Q{}", i + 1));
                let qe = bounded(qrow, "east_m", -1e8, 1e8)?;
                let qn = bounded(qrow, "north_m", -1e8, 1e8)?;
                let ts = shen_point_strain(&stations, qe, qn, decay_m)?;
                if svg_tensors.is_empty() {
                    svg_tensors.push((qe, qn, ts));
                }
                let mut pairs = vec![
                    ("id", qid.into()),
                    ("east_m", qe.into()),
                    ("north_m", qn.into()),
                ];
                pairs.extend(ts.to_pairs());
                reg_rows.push(Value::object(pairs));
            }
        } else {
            let ce = stations.iter().map(|s| s.east).sum::<f64>() / stations.len() as f64;
            let cn = stations.iter().map(|s| s.north).sum::<f64>() / stations.len() as f64;
            let ts = shen_point_strain(&stations, ce, cn, decay_m)?;
            let mut pairs = vec![
                ("id", "network_center".into()),
                ("east_m", ce.into()),
                ("north_m", cn.into()),
            ];
            pairs.extend(ts.to_pairs());
            reg_rows.push(Value::object(pairs));
        }
    }

    let svg = strain_svg(&stations, &svg_tensors);
    Ok(receipt(
        STRAIN_FORMAT,
        request,
        Value::object([
            ("mode", mode.into()),
            ("distance_decay_m", decay_m.into()),
            ("triangles", Value::Array(tri_rows)),
            ("regularized_points", Value::Array(reg_rows)),
            (
                "citation",
                "Shen et al. (1996), J. Geophys. Res. 101, 27957-27980".into(),
            ),
            ("strain_svg", svg.into()),
        ]),
    ))
}

fn strain_svg(stations: &[GnssStation], tensors: &[(f64, f64, TensorSummary)]) -> String {
    let (w, h, pad_l, pad_r, pad_t, pad_b): (f64, f64, f64, f64, f64, f64) =
        (560.0, 380.0, 62.0, 24.0, 36.0, 48.0);
    let pw = w - pad_l - pad_r;
    let ph = h - pad_t - pad_b;
    let (mut xmin, mut xmax, mut ymin, mut ymax) = (
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
    );
    for s in stations {
        xmin = xmin.min(s.east);
        xmax = xmax.max(s.east);
        ymin = ymin.min(s.north);
        ymax = ymax.max(s.north);
    }
    let span = (xmax - xmin).max(ymax - ymin).max(1.0) * 1.16;
    let cx = 0.5 * (xmin + xmax);
    let cy = 0.5 * (ymin + ymax);
    let sx = |e: f64| pad_l + 0.5 * pw + ((e - cx) / span) * pw.min(ph);
    let sy = |n: f64| pad_t + 0.5 * ph - ((n - cy) / span) * pw.min(ph);

    let vmax = stations
        .iter()
        .map(|s| s.ve.hypot(s.vn))
        .fold(1e-12_f64, f64::max);
    let smax = tensors
        .iter()
        .map(|(_, _, t)| t.e1.abs().max(t.e2.abs()))
        .fold(1e-18_f64, f64::max);

    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\">\
         <rect width=\"{w}\" height=\"{h}\" fill=\"#ffffff\"/>\
         <text x=\"{:.1}\" y=\"22\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"13\" font-weight=\"bold\" fill=\"#1f2328\">GNSS Velocity &amp; Principal Strain Rate Axes</text>\
         <rect x=\"{pad_l}\" y=\"{pad_t}\" width=\"{pw}\" height=\"{ph}\" fill=\"#fafbfc\" stroke=\"#8c959f\" stroke-width=\"1.0\"/>",
        0.5 * w
    );
    for (ce, cn, ts) in tensors {
        let px = sx(*ce);
        let py = sy(*cn);
        for (val, az, color) in [
            (ts.e1, ts.e1_azimuth_deg, "#b34926"),
            (ts.e2, ts.e1_azimuth_deg + 90.0, "#0d5c75"),
        ] {
            let len = (val.abs() / smax) * 24.0;
            let rad = az.to_radians();
            let dx = len * rad.sin();
            let dy = len * rad.cos();
            let _ = write!(
                out,
                "<line x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"{color}\" stroke-width=\"2.0\"/>",
                px - dx,
                py + dy,
                px + dx,
                py - dy
            );
        }
    }
    for s in stations {
        let px = sx(s.east);
        let py = sy(s.north);
        let vx = (s.ve / vmax) * 28.0;
        let vy = (s.vn / vmax) * 28.0;
        let _ = write!(
            out,
            "<circle cx=\"{px:.2}\" cy=\"{py:.2}\" r=\"2.8\" fill=\"#1f2328\"/>\
             <line x1=\"{px:.2}\" y1=\"{py:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"#2c3e50\" stroke-width=\"1.3\"/>",
            px + vx,
            py - vy
        );
    }
    out.push_str("</svg>");
    out
}

#[derive(Clone)]
struct DispSta {
    id: String,
    pos: [f64; 3],
    obs: [f64; 3],
    w: [f64; 3],
}

pub(crate) fn invert_slip(request: &Value, packs: &[&Pack]) -> Result<Value, String> {
    fields(
        request,
        "bounded Okada fault-slip inversion",
        &[
            "source",
            "poisson_ratio",
            "shear_modulus_gpa",
            "patches",
            "stations",
            "damping",
            "invert_opening",
            "bounds",
        ],
    )?;
    label(request, "source")?;
    let nu = request
        .get("poisson_ratio")
        .map(|_| bounded(request, "poisson_ratio", 0.01, 0.49))
        .transpose()?
        .unwrap_or(0.25);
    let mu_gpa = request
        .get("shear_modulus_gpa")
        .map(|_| bounded(request, "shear_modulus_gpa", 0.1, 200.0))
        .transpose()?
        .unwrap_or(30.0);
    let damping = request
        .get("damping")
        .map(|_| bounded(request, "damping", 1e-8, 1e4))
        .transpose()?
        .unwrap_or(1e-3);
    let inv_open = matches!(request.get("invert_opening"), Some(Value::Bool(true)));

    let mut g_bounds = (
        -50.0_f64, 50.0_f64, -50.0_f64, 50.0_f64, -10.0_f64, 10.0_f64,
    );
    if let Some(bobj) = request.get("bounds") {
        fields(
            bobj,
            "global slip bounds",
            &[
                "min_strike_slip_m",
                "max_strike_slip_m",
                "min_dip_slip_m",
                "max_dip_slip_m",
                "min_opening_m",
                "max_opening_m",
            ],
        )?;
        g_bounds.0 = bobj
            .get("min_strike_slip_m")
            .and_then(Value::number)
            .unwrap_or(-50.0);
        g_bounds.1 = bobj
            .get("max_strike_slip_m")
            .and_then(Value::number)
            .unwrap_or(50.0);
        g_bounds.2 = bobj
            .get("min_dip_slip_m")
            .and_then(Value::number)
            .unwrap_or(-50.0);
        g_bounds.3 = bobj
            .get("max_dip_slip_m")
            .and_then(Value::number)
            .unwrap_or(50.0);
        g_bounds.4 = bobj
            .get("min_opening_m")
            .and_then(Value::number)
            .unwrap_or(-10.0);
        g_bounds.5 = bobj
            .get("max_opening_m")
            .and_then(Value::number)
            .unwrap_or(10.0);
    }

    let raw_patches = list(field(request, "patches")?, "Okada fault patches", 1, 64)?;
    struct PatchSpec {
        id: String,
        geom: PatchGeometry,
        bounds: [(f64, f64); 3],
        trace_pin: Option<Value>,
    }
    let mut patches = Vec::with_capacity(raw_patches.len());
    for (i, prow) in raw_patches.iter().enumerate() {
        fields(
            prow,
            "fault patch",
            &[
                "id",
                "center_east_m",
                "center_north_m",
                "strike_deg",
                "dip_deg",
                "top_depth_m",
                "length_m",
                "width_m",
                "mapped_fault",
                "min_strike_slip_m",
                "max_strike_slip_m",
                "min_dip_slip_m",
                "max_dip_slip_m",
                "min_opening_m",
                "max_opening_m",
            ],
        )?;
        let id = prow
            .get("id")
            .and_then(Value::text)
            .map(str::to_owned)
            .unwrap_or_else(|| format!("F{}", i + 1));
        let (strike_deg, trace_pin) = if let Some(pin) = prow.get("mapped_fault") {
            let (s, trace_rec) = mapped_fault::strike(pin, packs)?;
            (s, Some(trace_rec))
        } else {
            (bounded(prow, "strike_deg", 0.0, 360.0)?, None)
        };
        let geom = PatchGeometry {
            center_east_m: bounded(prow, "center_east_m", -1e8, 1e8)?,
            center_north_m: bounded(prow, "center_north_m", -1e8, 1e8)?,
            strike_deg,
            dip_deg: bounded(prow, "dip_deg", 0.1, 90.0)?,
            top_depth_m: bounded(prow, "top_depth_m", 0.0, 200_000.0)?,
            length_m: bounded(prow, "length_m", 10.0, 1e6)?,
            width_m: bounded(prow, "width_m", 10.0, 1e6)?,
        };
        let b0 = (
            prow.get("min_strike_slip_m")
                .and_then(Value::number)
                .unwrap_or(g_bounds.0),
            prow.get("max_strike_slip_m")
                .and_then(Value::number)
                .unwrap_or(g_bounds.1),
        );
        let b1 = (
            prow.get("min_dip_slip_m")
                .and_then(Value::number)
                .unwrap_or(g_bounds.2),
            prow.get("max_dip_slip_m")
                .and_then(Value::number)
                .unwrap_or(g_bounds.3),
        );
        let b2 = (
            prow.get("min_opening_m")
                .and_then(Value::number)
                .unwrap_or(g_bounds.4),
            prow.get("max_opening_m")
                .and_then(Value::number)
                .unwrap_or(g_bounds.5),
        );
        patches.push(PatchSpec {
            id,
            geom,
            bounds: [b0, b1, b2],
            trace_pin,
        });
    }

    let raw_st = list(
        field(request, "stations")?,
        "GNSS displacement stations",
        1,
        2000,
    )?;
    let mut stations = Vec::with_capacity(raw_st.len());
    for (i, row) in raw_st.iter().enumerate() {
        fields(
            row,
            "displacement station",
            &[
                "id",
                "east_m",
                "north_m",
                "up_m",
                "ue_m",
                "un_m",
                "uz_m",
                "sigma_e_m",
                "sigma_n_m",
                "sigma_z_m",
            ],
        )?;
        let id = row
            .get("id")
            .and_then(Value::text)
            .map(str::to_owned)
            .unwrap_or_else(|| format!("S{}", i + 1));
        let e = bounded(row, "east_m", -1e8, 1e8)?;
        let n = bounded(row, "north_m", -1e8, 1e8)?;
        let u = row
            .get("up_m")
            .map(|_| bounded(row, "up_m", -1e5, 0.0))
            .transpose()?
            .unwrap_or(0.0);
        let ue = bounded(row, "ue_m", -500.0, 500.0)?;
        let un = bounded(row, "un_m", -500.0, 500.0)?;
        let uz = bounded(row, "uz_m", -500.0, 500.0)?;
        let se = row
            .get("sigma_e_m")
            .map(|_| bounded(row, "sigma_e_m", 1e-5, 10.0))
            .transpose()?
            .unwrap_or(0.005);
        let sn = row
            .get("sigma_n_m")
            .map(|_| bounded(row, "sigma_n_m", 1e-5, 10.0))
            .transpose()?
            .unwrap_or(0.005);
        let sz = row
            .get("sigma_z_m")
            .map(|_| bounded(row, "sigma_z_m", 1e-5, 10.0))
            .transpose()?
            .unwrap_or(0.01);
        stations.push(DispSta {
            id,
            pos: [e, n, u],
            obs: [ue, un, uz],
            w: [1.0 / (se * se), 1.0 / (sn * sn), 1.0 / (sz * sz)],
        });
    }

    let comp_per_patch = if inv_open { 3usize } else { 2usize };
    let n_params = patches.len() * comp_per_patch;
    let n_obs = stations.len() * 3;
    let mut g = vec![vec![0.0_f64; n_params]; n_obs];
    for (ip, p) in patches.iter().enumerate() {
        for ic in 0..comp_per_patch {
            let mut unit_slip = [0.0_f64; 3];
            unit_slip[ic] = 1.0;
            let col = ip * comp_per_patch + ic;
            for (is, s) in stations.iter().enumerate() {
                let d = displacement_at(&p.geom, unit_slip, nu, s.pos)?;
                g[is * 3][col] = d[0];
                g[is * 3 + 1][col] = d[1];
                g[is * 3 + 2][col] = d[2];
            }
        }
    }

    // Normal equations G^T W G + damping I
    let mut gtwg = vec![vec![0.0_f64; n_params]; n_params];
    let mut gtwd = vec![0.0_f64; n_params];
    for (is, s) in stations.iter().enumerate() {
        for k in 0..3 {
            let r = is * 3 + k;
            let wk = s.w[k];
            for i in 0..n_params {
                let gi = g[r][i] * wk;
                gtwd[i] += gi * s.obs[k];
                for j in 0..n_params {
                    gtwg[i][j] += gi * g[r][j];
                }
            }
        }
    }
    for (i, row) in gtwg.iter_mut().enumerate() {
        row[i] += damping;
    }

    let mut box_bounds = Vec::with_capacity(n_params);
    for p in &patches {
        for ic in 0..comp_per_patch {
            box_bounds.push(p.bounds[ic]);
        }
    }

    let mut x = vec![0.0_f64; n_params];
    for (i, (lo, hi)) in box_bounds.iter().enumerate() {
        x[i] = 0.0_f64.clamp(*lo, *hi);
    }
    for _ in 0..400 {
        let mut max_chg = 0.0_f64;
        for i in 0..n_params {
            let diag = gtwg[i][i];
            if diag <= 1e-18 {
                continue;
            }
            let mut off = 0.0;
            for j in 0..n_params {
                if j != i {
                    off += gtwg[i][j] * x[j];
                }
            }
            let (lo, hi) = box_bounds[i];
            let next = ((gtwd[i] - off) / diag).clamp(lo, hi);
            max_chg = max_chg.max((next - x[i]).abs());
            x[i] = next;
        }
        if max_chg < 1e-10 {
            break;
        }
    }

    let mut total_m0 = 0.0_f64;
    let mu_pa = mu_gpa * 1e9;
    let mut patch_rows = Vec::with_capacity(patches.len());
    for (ip, p) in patches.iter().enumerate() {
        let ss = x[ip * comp_per_patch];
        let ds = x[ip * comp_per_patch + 1];
        let op = if inv_open {
            x[ip * comp_per_patch + 2]
        } else {
            0.0
        };
        let slip_mag = (ss * ss + ds * ds + op * op).sqrt();
        let area = p.geom.length_m * p.geom.width_m;
        let m0 = mu_pa * area * slip_mag;
        total_m0 += m0;
        let mut fields_vec = vec![
            ("id", p.id.as_str().into()),
            ("strike_deg", p.geom.strike_deg.into()),
            ("dip_deg", p.geom.dip_deg.into()),
            ("strike_slip_m", ss.into()),
            ("dip_slip_m", ds.into()),
            ("opening_m", op.into()),
            ("slip_magnitude_m", slip_mag.into()),
            ("moment_nm", m0.into()),
        ];
        if let Some(pin) = &p.trace_pin {
            fields_vec.push(("mapped_fault_trace", pin.clone()));
        }
        patch_rows.push(Value::object(fields_vec));
    }
    let mw = if total_m0 > 0.0 {
        Some((2.0 / 3.0) * (total_m0.log10() - 9.1))
    } else {
        None
    };

    let mut ss_err = 0.0;
    let mut chi2 = 0.0;
    let mut st_rows = Vec::with_capacity(stations.len());
    for (is, s) in stations.iter().enumerate() {
        let mut pred = [0.0_f64; 3];
        for (k, slot) in pred.iter_mut().enumerate() {
            let r = is * 3 + k;
            let val: f64 = g[r].iter().zip(&x).map(|(gi, xi)| gi * xi).sum();
            *slot = val;
            let diff = val - s.obs[k];
            ss_err += diff * diff;
            chi2 += s.w[k] * diff * diff;
        }
        st_rows.push(Value::object([
            ("id", s.id.as_str().into()),
            ("east_m", s.pos[0].into()),
            ("north_m", s.pos[1].into()),
            (
                "observed_enu_m",
                Value::Array(s.obs.into_iter().map(Value::from).collect()),
            ),
            (
                "predicted_enu_m",
                Value::Array(pred.into_iter().map(Value::from).collect()),
            ),
            (
                "residual_enu_m",
                Value::Array((0..3).map(|k| Value::from(pred[k] - s.obs[k])).collect()),
            ),
        ]));
    }
    let rmse_m = (ss_err / n_obs as f64).sqrt();
    let dof = n_obs.saturating_sub(n_params).max(1);
    let red_chi2 = chi2 / dof as f64;
    let svg = slip_svg(&stations, &st_rows, rmse_m);

    Ok(receipt(
        SLIP_INV_FORMAT,
        request,
        Value::object([
            ("poisson_ratio", nu.into()),
            ("shear_modulus_gpa", mu_gpa.into()),
            ("total_moment_nm", total_m0.into()),
            ("equivalent_mw", mw.map_or(Value::Null, Value::from)),
            ("rmse_m", rmse_m.into()),
            ("reduced_chi2", red_chi2.into()),
            ("slip_patches", Value::Array(patch_rows)),
            ("station_residuals", Value::Array(st_rows)),
            (
                "citation",
                "Okada (1992), BSSA 82, 1018-1040; Segall (2010) Earthquake and Volcano Deformation".into(),
            ),
            ("slip_svg", svg.into()),
        ]),
    ))
}

fn slip_svg(stations: &[DispSta], st_rows: &[Value], rmse_m: f64) -> String {
    let (w, h, pad_l, pad_r, pad_t, pad_b): (f64, f64, f64, f64, f64, f64) =
        (560.0, 380.0, 62.0, 24.0, 36.0, 48.0);
    let pw = w - pad_l - pad_r;
    let ph = h - pad_t - pad_b;
    let (mut xmin, mut xmax, mut ymin, mut ymax) = (
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
    );
    for s in stations {
        xmin = xmin.min(s.pos[0]);
        xmax = xmax.max(s.pos[0]);
        ymin = ymin.min(s.pos[1]);
        ymax = ymax.max(s.pos[1]);
    }
    let span = (xmax - xmin).max(ymax - ymin).max(1.0) * 1.18;
    let cx = 0.5 * (xmin + xmax);
    let cy = 0.5 * (ymin + ymax);
    let sx = |e: f64| pad_l + 0.5 * pw + ((e - cx) / span) * pw.min(ph);
    let sy = |n: f64| pad_t + 0.5 * ph - ((n - cy) / span) * pw.min(ph);
    let umax = stations
        .iter()
        .map(|s| s.obs[0].hypot(s.obs[1]))
        .fold(1e-12_f64, f64::max);

    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\">\
         <rect width=\"{w}\" height=\"{h}\" fill=\"#ffffff\"/>\
         <text x=\"{:.1}\" y=\"22\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"13\" font-weight=\"bold\" fill=\"#1f2328\">Observed vs. Okada Predicted Displacements (RMSE={rmse_m:.4} m)</text>\
         <rect x=\"{pad_l}\" y=\"{pad_t}\" width=\"{pw}\" height=\"{ph}\" fill=\"#fafbfc\" stroke=\"#8c959f\" stroke-width=\"1.0\"/>",
        0.5 * w
    );
    for (s, row) in stations.iter().zip(st_rows) {
        let px = sx(s.pos[0]);
        let py = sy(s.pos[1]);
        let ox = (s.obs[0] / umax) * 32.0;
        let oy = (s.obs[1] / umax) * 32.0;
        let _ = write!(
            out,
            "<circle cx=\"{px:.2}\" cy=\"{py:.2}\" r=\"2.8\" fill=\"#0d5c75\"/>\
             <line x1=\"{px:.2}\" y1=\"{py:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"#0d5c75\" stroke-width=\"1.8\"/>",
            px + ox,
            py - oy
        );
        if let Some(Value::Array(pred)) = row.get("predicted_enu_m")
            && pred.len() >= 2
            && let (Some(pe), Some(pn)) = (pred[0].number(), pred[1].number())
        {
            let rx = (pe / umax) * 32.0;
            let ry = (pn / umax) * 32.0;
            let _ = write!(
                out,
                "<line x1=\"{px:.2}\" y1=\"{py:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"#b34926\" stroke-width=\"1.5\" stroke-dasharray=\"3,2\"/>",
                px + rx,
                py - ry
            );
        }
    }
    out.push_str("</svg>");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_gradient_strain_and_noisy_okada_slip_inversion_recover_truth() {
        // 1. Constant velocity gradient: l11=2e-7, l12=1e-7, l21=-3e-7, l22=-1e-7
        let (l11, l12, l21, l22) = (2e-7_f64, 1e-7_f64, -3e-7_f64, -1e-7_f64);
        let pts = [
            ("S1", 0.0_f64, 0.0_f64),
            ("S2", 20_000.0, 0.0),
            ("S3", 0.0, 20_000.0),
            ("S4", 20_000.0, 20_000.0),
        ];
        let st_json: Vec<Value> = pts
            .iter()
            .map(|&(id, e, n)| {
                Value::object([
                    ("id", id.into()),
                    ("east_m", e.into()),
                    ("north_m", n.into()),
                    ("ve_m_yr", (0.01 + l11 * e + l12 * n).into()),
                    ("vn_m_yr", (-0.005 + l21 * e + l22 * n).into()),
                ])
            })
            .collect();
        let strain_out = analyze_strain(&Value::object([
            ("source", "constant strain".into()),
            ("mode", "both".into()),
            ("stations", Value::Array(st_json)),
        ]))
        .unwrap();
        let sr = strain_out.get("result").unwrap();
        let Value::Array(tris) = sr.get("triangles").unwrap() else {
            panic!("expected triangles");
        };
        assert_eq!(tris.len(), 2);
        let t0 = &tris[0];
        assert!(
            (t0.get("dilatation_per_yr").unwrap().number().unwrap() - (l11 + l22)).abs() < 1e-12
        );
        assert!(
            (t0.get("rotation_rad_per_yr").unwrap().number().unwrap() - 0.5 * (l12 - l21)).abs()
                < 1e-12
        );
        let Value::Array(reg) = sr.get("regularized_points").unwrap() else {
            panic!("expected regularized_points");
        };
        assert!(
            (reg[0].get("exy_per_yr").unwrap().number().unwrap() - 0.5 * (l12 + l21)).abs() < 1e-12
        );

        // 2. Synthetic noisy Okada slip recovery (strike_slip=1.8m, dip_slip=-0.9m)
        let geom = PatchGeometry {
            center_east_m: 0.0,
            center_north_m: 0.0,
            strike_deg: 25.0,
            dip_deg: 55.0,
            top_depth_m: 1500.0,
            length_m: 18_000.0,
            width_m: 10_000.0,
        };
        let slip_true = [1.8_f64, -0.9_f64, 0.0_f64];
        let mut disp_sts = Vec::new();
        let mut seed_idx = 0usize;
        for ie in [-12_000.0_f64, -4_000.0, 4_000.0, 12_000.0] {
            for ino in [-10_000.0_f64, 0.0, 10_000.0] {
                seed_idx += 1;
                let u = displacement_at(&geom, slip_true, 0.25, [ie, ino, 0.0]).unwrap();
                let noise = if seed_idx.is_multiple_of(2) {
                    0.0008
                } else {
                    -0.0008
                };
                disp_sts.push(Value::object([
                    ("id", format!("G{seed_idx}").into()),
                    ("east_m", ie.into()),
                    ("north_m", ino.into()),
                    ("ue_m", (u[0] + noise).into()),
                    ("un_m", (u[1] - noise).into()),
                    ("uz_m", (u[2] + 0.5 * noise).into()),
                    ("sigma_e_m", 0.002.into()),
                    ("sigma_n_m", 0.002.into()),
                    ("sigma_z_m", 0.004.into()),
                ]));
            }
        }
        let inv_out = invert_slip(
            &Value::object([
                ("source", "noisy Okada synthetic".into()),
                ("damping", 1e-4.into()),
                (
                    "patches",
                    Value::Array(vec![Value::object([
                        ("id", "Main".into()),
                        ("center_east_m", 0.0.into()),
                        ("center_north_m", 0.0.into()),
                        ("strike_deg", 25.0.into()),
                        ("dip_deg", 55.0.into()),
                        ("top_depth_m", 1500.0.into()),
                        ("length_m", 18_000.0.into()),
                        ("width_m", 10_000.0.into()),
                        ("min_strike_slip_m", 0.0.into()),
                        ("max_strike_slip_m", 5.0.into()),
                        ("min_dip_slip_m", (-5.0_f64).into()),
                        ("max_dip_slip_m", 0.0.into()),
                    ])]),
                ),
                ("stations", Value::Array(disp_sts)),
            ]),
            &[],
        )
        .unwrap();
        let Value::Array(rec_patches) = inv_out.get("result").unwrap().get("slip_patches").unwrap()
        else {
            panic!("expected slip_patches");
        };
        let ss_est = rec_patches[0]
            .get("strike_slip_m")
            .unwrap()
            .number()
            .unwrap();
        let ds_est = rec_patches[0].get("dip_slip_m").unwrap().number().unwrap();
        assert!((ss_est - 1.8).abs() / 1.8 < 0.05, "ss_est={ss_est}");
        assert!((ds_est + 0.9).abs() / 0.9 < 0.05, "ds_est={ds_est}");
    }
}

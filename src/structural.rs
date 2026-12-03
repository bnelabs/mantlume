//! Structural geology, stereonets, spherical fabric statistics, Angelier/Bott
//! paleostress inversion, and 3D slip/dilation tendency on mapped faults.

use std::f64::consts::PI;
use std::fmt::Write as _;

use crate::{
    experiment::{field, fields, label, list},
    geometry::Vec3,
    json::Value,
    packs::Pack,
    research::{bounded, receipt},
    tectonics::mapped_fault,
};

pub(crate) const FABRIC_FORMAT: &str = "palikoi-structural-fabric/1";
pub(crate) const PALEOSTRESS_FORMAT: &str = "palikoi-paleostress/1";

#[derive(Clone, Copy)]
enum Hemisphere {
    Lower,
    Upper,
}

impl Hemisphere {
    fn parse(text: &str) -> Result<Self, String> {
        match text {
            "lower" => Ok(Self::Lower),
            "upper" => Ok(Self::Upper),
            _ => Err("Choose lower or upper for hemisphere.".into()),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Lower => "lower",
            Self::Upper => "upper",
        }
    }
}

#[derive(Clone, Copy)]
enum ProjectionKind {
    Schmidt,
    Wulff,
}

impl ProjectionKind {
    fn parse(text: &str) -> Result<Self, String> {
        match text {
            "schmidt" | "equal-area" => Ok(Self::Schmidt),
            "wulff" | "equal-angle" => Ok(Self::Wulff),
            _ => Err("Choose schmidt or wulff for stereonet projection.".into()),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Schmidt => "schmidt",
            Self::Wulff => "wulff",
        }
    }

    /// Projects unit vector in NED (`[N, E, D]`) onto stereonet `[x_E, y_N]` in unit circle.
    fn project(self, v: Vec3, hemi: Hemisphere) -> (f64, f64) {
        let sign = match hemi {
            Hemisphere::Lower => {
                if v.2 < 0.0 {
                    -1.0
                } else {
                    1.0
                }
            }
            Hemisphere::Upper => {
                if v.2 > 0.0 {
                    -1.0
                } else {
                    1.0
                }
            }
        };
        let (vn, ve, vd_abs) = (v.0 * sign, v.1 * sign, (v.2 * sign).abs().min(1.0));
        let scale = match self {
            Self::Schmidt => 1.0 / (1.0 + vd_abs).sqrt(),
            Self::Wulff => 1.0 / (1.0 + vd_abs),
        };
        (ve * scale, vn * scale)
    }

    #[cfg(test)]
    fn unproject(self, x: f64, y: f64, hemi: Hemisphere) -> Vec3 {
        let r2 = (x * x + y * y).min(1.0);
        let (vn, ve, vd) = match self {
            Self::Schmidt => {
                let s = (2.0 - r2).max(0.0).sqrt();
                (y * s, x * s, 1.0 - r2)
            }
            Self::Wulff => {
                let denom = 1.0 + r2;
                (2.0 * y / denom, 2.0 * x / denom, (1.0 - r2) / denom)
            }
        };
        match hemi {
            Hemisphere::Lower => Vec3(vn, ve, vd),
            Hemisphere::Upper => Vec3(vn, ve, -vd),
        }
    }
}

/// Converts line `(trend_deg, plunge_deg)` in NED to a unit vector (`[N, E, D]`).
pub(crate) fn line_to_vec(trend_deg: f64, plunge_deg: f64) -> Vec3 {
    let t = trend_deg.to_radians();
    let p = plunge_deg.to_radians();
    Vec3(p.cos() * t.cos(), p.cos() * t.sin(), p.sin())
}

/// Converts unit vector in NED to downward-hemisphere `(trend_deg, plunge_deg)`.
pub(crate) fn vec_to_line(mut v: Vec3) -> (f64, f64) {
    let len = v.norm();
    if len <= 1e-15 {
        return (0.0, 90.0);
    }
    v = v / len;
    if v.2 < 0.0 {
        v = v * -1.0;
    }
    let plunge = v.2.clamp(-1.0, 1.0).asin().to_degrees();
    let mut trend = v.1.atan2(v.0).to_degrees().rem_euclid(360.0);
    if (90.0 - plunge).abs() < 1e-8 {
        trend = 0.0;
    }
    (trend, plunge)
}

/// Converts right-hand-rule plane `(strike_deg, dip_deg)` to downward pole unit vector in NED.
pub(crate) fn plane_to_pole(strike_deg: f64, dip_deg: f64) -> Vec3 {
    let s = strike_deg.to_radians();
    let d = dip_deg.to_radians();
    Vec3(s.sin() * d.sin(), -s.cos() * d.sin(), d.cos())
}

/// Converts pole unit vector in NED to right-hand-rule `(strike_deg, dip_deg)`.
pub(crate) fn pole_to_plane(mut p: Vec3) -> (f64, f64) {
    let len = p.norm();
    if len <= 1e-15 {
        return (0.0, 0.0);
    }
    p = p / len;
    if p.2 < 0.0 {
        p = p * -1.0;
    }
    let dip = p.2.clamp(-1.0, 1.0).acos().to_degrees();
    if dip < 1e-8 {
        return (0.0, 0.0);
    }
    // Since pole = (sin s * sin d, -cos s * sin d, cos d), atan2(p_N, -p_E) = s:
    let strike = p.0.atan2(-p.1).to_degrees().rem_euclid(360.0);
    (strike, dip)
}

/// Converts Aki–Richards fault `(strike_deg, dip_deg, rake_deg)` to downward fault normal
/// and hanging-wall slip unit vectors in NED.
pub(crate) fn fault_rake_vectors(strike_deg: f64, dip_deg: f64, rake_deg: f64) -> (Vec3, Vec3) {
    let s = strike_deg.to_radians();
    let d = dip_deg.to_radians();
    let r = rake_deg.to_radians();
    let u_strike = Vec3(s.cos(), s.sin(), 0.0);
    let u_dip = Vec3(-s.sin() * d.cos(), s.cos() * d.cos(), d.sin());
    let slip = (u_strike * r.cos() - u_dip * r.sin()).normalized();
    let normal = plane_to_pole(strike_deg, dip_deg);
    (normal, slip)
}

trait VecNormExt {
    fn normalized(self) -> Self;
}

impl VecNormExt for Vec3 {
    fn normalized(self) -> Self {
        let n = self.norm();
        if n > 1e-15 {
            self / n
        } else {
            Vec3(0.0, 0.0, 1.0)
        }
    }
}

/// Generates great-circle arc polyline in stereonet coordinates for a RHR plane.
fn great_circle_points(
    strike_deg: f64,
    dip_deg: f64,
    proj: ProjectionKind,
    hemi: Hemisphere,
) -> Vec<(f64, f64)> {
    let s = strike_deg.to_radians();
    let d = dip_deg.to_radians();
    let u_strike = Vec3(s.cos(), s.sin(), 0.0);
    let u_dip = Vec3(-s.sin() * d.cos(), s.cos() * d.cos(), d.sin());
    let sign = match hemi {
        Hemisphere::Lower => 1.0,
        Hemisphere::Upper => -1.0,
    };
    (0..=36)
        .map(|k| {
            let alpha = (k as f64 / 36.0) * PI;
            let pt = u_strike * alpha.cos() + (u_dip * sign) * alpha.sin();
            proj.project(pt, hemi)
        })
        .collect()
}

/// Generates small-circle cone polyline around axis `(trend_deg, plunge_deg)` with half-angle.
fn small_circle_points(
    axis_trend_deg: f64,
    axis_plunge_deg: f64,
    half_angle_deg: f64,
    proj: ProjectionKind,
    hemi: Hemisphere,
) -> Vec<Option<(f64, f64)>> {
    let axis = line_to_vec(axis_trend_deg, axis_plunge_deg);
    let seed = if axis.0.abs() < 0.8 {
        Vec3(1.0, 0.0, 0.0)
    } else {
        Vec3(0.0, 1.0, 0.0)
    };
    let e1 = axis.cross(seed).normalized();
    let e2 = axis.cross(e1).normalized();
    let th = half_angle_deg.to_radians();
    let (st, ct) = (th.sin(), th.cos());
    let target_sign = match hemi {
        Hemisphere::Lower => 1.0,
        Hemisphere::Upper => -1.0,
    };
    (0..=72)
        .map(|k| {
            let phi = (k as f64 / 72.0) * 2.0 * PI;
            let v = axis * ct + (e1 * phi.cos() + e2 * phi.sin()) * st;
            if v.2 * target_sign >= -1e-6 {
                Some(proj.project(v, hemi))
            } else {
                None
            }
        })
        .collect()
}

/// Symmetric cyclic Jacobi eigensolver for $n \times n$ matrix, sorted descending by eigenvalue.
fn symmetric_jacobi_desc(n: usize, mat: &[f64]) -> (Vec<f64>, Vec<Vec<f64>>) {
    let mut a = mat.to_vec();
    let mut v = vec![0.0; n * n];
    for i in 0..n {
        v[i * n + i] = 1.0;
    }
    for _ in 0..64 {
        let mut max_off = 0.0_f64;
        for p in 0..n {
            for q in (p + 1)..n {
                max_off = max_off.max(a[p * n + q].abs());
            }
        }
        if max_off < 1e-14 {
            break;
        }
        for p in 0..n {
            for q in (p + 1)..n {
                let apq = a[p * n + q];
                if apq.abs() < 1e-15 {
                    continue;
                }
                let tau = (a[q * n + q] - a[p * n + p]) / (2.0 * apq);
                let t = if tau >= 0.0 {
                    1.0 / (tau + (1.0 + tau * tau).sqrt())
                } else {
                    -1.0 / (-tau + (1.0 + tau * tau).sqrt())
                };
                let c = 1.0 / (1.0 + t * t).sqrt();
                let s = t * c;
                let h = t * apq;
                a[p * n + p] -= h;
                a[q * n + q] += h;
                a[p * n + q] = 0.0;
                a[q * n + p] = 0.0;
                for r in 0..n {
                    if r != p && r != q {
                        let arp = a[r * n + p];
                        let arq = a[r * n + q];
                        a[r * n + p] = c * arp - s * arq;
                        a[p * n + r] = a[r * n + p];
                        a[r * n + q] = s * arp + c * arq;
                        a[q * n + r] = a[r * n + q];
                    }
                    let vrp = v[r * n + p];
                    let vrq = v[r * n + q];
                    v[r * n + p] = c * vrp - s * vrq;
                    v[r * n + q] = s * vrp + c * vrq;
                }
            }
        }
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&i, &j| a[j * n + j].total_cmp(&a[i * n + i]));
    let evals = order.iter().map(|&i| a[i * n + i]).collect();
    let evecs = order
        .iter()
        .map(|&col| (0..n).map(|row| v[row * n + col]).collect())
        .collect();
    (evals, evecs)
}

fn bingham_stats(vecs: &[Vec3]) -> (Vec<f64>, Vec<Vec3>) {
    let inv_n = 1.0 / vecs.len().max(1) as f64;
    let mut t = [0.0; 9];
    for v in vecs {
        let a = [v.0, v.1, v.2];
        for i in 0..3 {
            for j in 0..3 {
                t[i * 3 + j] += a[i] * a[j] * inv_n;
            }
        }
    }
    let (evals, cols) = symmetric_jacobi_desc(3, &t);
    let evecs = cols.into_iter().map(|c| Vec3(c[0], c[1], c[2])).collect();
    (evals, evecs)
}

fn fisher_stats(vecs: &[Vec3]) -> (Vec3, f64, f64, Option<f64>) {
    let mut sum = Vec3(0.0, 0.0, 0.0);
    for &v in vecs {
        let oriented = if v.2 < 0.0 { v * -1.0 } else { v };
        sum = sum + oriented;
    }
    let r = sum.norm();
    let mean = if r > 1e-12 {
        sum / r
    } else {
        Vec3(0.0, 0.0, 1.0)
    };
    let n = vecs.len() as f64;
    let denom = (n - r).max(1e-12);
    let k = if n > 1.0 { (n - 1.0) / denom } else { 0.0 };
    let alpha95 = if n >= 3.0 && r > 1e-9 && r < n - 1e-9 {
        let arg = 1.0 - ((n - r) / r) * (20.0_f64.powf(1.0 / (n - 1.0)) - 1.0);
        if (-1.0..=1.0).contains(&arg) {
            Some(arg.acos().to_degrees())
        } else {
            Some(180.0)
        }
    } else if r >= n - 1e-9 && n >= 3.0 {
        Some(0.0)
    } else {
        None
    };
    (mean, r, k, alpha95)
}

struct StereonetSummary {
    pi_plane: Option<(f64, f64)>,
    beta_axis: Option<Vec3>,
    fisher_mean: Option<(Vec3, Option<f64>)>,
}

fn stereonet_svg(
    net: (ProjectionKind, Hemisphere),
    planes: &[(f64, f64)],
    lines: &[Vec3],
    summary: StereonetSummary,
    small_circles: &[Vec<Option<(f64, f64)>>],
) -> String {
    let (proj, hemi) = net;
    let StereonetSummary {
        pi_plane,
        beta_axis,
        fisher_mean,
    } = summary;
    let (cx, cy, r_net) = (210.0, 200.0, 165.0);
    let to_xy = |x: f64, y: f64| (cx + r_net * x, cy - r_net * y);

    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 420 420\" width=\"420\" height=\"420\">\
         <title>Stereonet ({} {} hemisphere)</title>\
         <rect width=\"420\" height=\"420\" fill=\"#ffffff\"/>\
         <circle cx=\"{cx}\" cy=\"{cy}\" r=\"{r_net}\" fill=\"#fafbfc\" stroke=\"#2c3e50\" stroke-width=\"1.6\"/>\
         <line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#d0d7de\" stroke-width=\"0.9\" stroke-dasharray=\"3,3\"/>\
         <line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#d0d7de\" stroke-width=\"0.9\" stroke-dasharray=\"3,3\"/>",
        proj.as_str(),
        hemi.as_str(),
        cx - r_net,
        cy,
        cx + r_net,
        cy,
        cx,
        cy - r_net,
        cx,
        cy + r_net,
    );

    // Great-circle planes
    for &(strike, dip) in planes {
        let pts = great_circle_points(strike, dip, proj, hemi);
        if let Some(first) = pts.first() {
            let p0 = to_xy(first.0, first.1);
            let _ = write!(out, "<path d=\"M {:.2} {:.2}", p0.0, p0.1);
            for pt in &pts[1..] {
                let p = to_xy(pt.0, pt.1);
                let _ = write!(out, " L {:.2} {:.2}", p.0, p.1);
            }
            out.push_str(
                "\" fill=\"none\" stroke=\"#2f6f9f\" stroke-width=\"1.1\" opacity=\"0.65\"/>",
            );
        }
    }

    // Pi-girdle best-fit great circle
    if let Some((strike, dip)) = pi_plane {
        let pts = great_circle_points(strike, dip, proj, hemi);
        if let Some(first) = pts.first() {
            let p0 = to_xy(first.0, first.1);
            let _ = write!(out, "<path d=\"M {:.2} {:.2}", p0.0, p0.1);
            for pt in &pts[1..] {
                let p = to_xy(pt.0, pt.1);
                let _ = write!(out, " L {:.2} {:.2}", p.0, p.1);
            }
            out.push_str("\" fill=\"none\" stroke=\"#b34926\" stroke-width=\"1.8\" stroke-dasharray=\"5,3\"/>");
        }
    }

    // Small circles (e.g., alpha_95 cone or user cones)
    for sc in small_circles {
        let mut active = false;
        let mut d = String::new();
        for item in sc {
            if let Some((x, y)) = item {
                let p = to_xy(*x, *y);
                if !active {
                    let _ = write!(d, " M {:.2} {:.2}", p.0, p.1);
                    active = true;
                } else {
                    let _ = write!(d, " L {:.2} {:.2}", p.0, p.1);
                }
            } else {
                active = false;
            }
        }
        if !d.is_empty() {
            let _ = write!(
                out,
                "<path d=\"{}\" fill=\"none\" stroke=\"#367356\" stroke-width=\"1.2\" stroke-dasharray=\"3,2\"/>",
                d.trim()
            );
        }
    }

    // Poles / lines
    for &v in lines {
        let (x, y) = proj.project(v, hemi);
        let (sx, sy) = to_xy(x, y);
        let _ = write!(
            out,
            "<circle cx=\"{sx:.2}\" cy=\"{sy:.2}\" r=\"3.0\" fill=\"#116686\" stroke=\"#ffffff\" stroke-width=\"0.6\"/>"
        );
    }

    // Bingham fold axis beta (diamond)
    if let Some(b) = beta_axis {
        let (x, y) = proj.project(b, hemi);
        let (sx, sy) = to_xy(x, y);
        let _ = write!(
            out,
            "<polygon points=\"{sx:.2},{:.2} {:.2},{sy:.2} {sx:.2},{:.2} {:.2},{sy:.2}\" fill=\"#b34926\" stroke=\"#ffffff\" stroke-width=\"0.9\"/>",
            sy - 6.0,
            sx + 6.0,
            sy + 6.0,
            sx - 6.0
        );
    }

    // Fisher mean (square)
    if let Some((fm, _)) = fisher_mean {
        let (x, y) = proj.project(fm, hemi);
        let (sx, sy) = to_xy(x, y);
        let _ = write!(
            out,
            "<rect x=\"{:.2}\" y=\"{:.2}\" width=\"8\" height=\"8\" fill=\"#367356\" stroke=\"#ffffff\" stroke-width=\"0.9\"/>",
            sx - 4.0,
            sy - 4.0
        );
    }

    let _ = write!(
        out,
        "<text x=\"{cx}\" y=\"{}\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"13\" font-weight=\"bold\" fill=\"#1f2328\">N</text>\
         <text x=\"{}\" y=\"{}\" text-anchor=\"start\" font-family=\"sans-serif\" font-size=\"12\" fill=\"#1f2328\">E</text>\
         <text x=\"{cx}\" y=\"{}\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"12\" fill=\"#1f2328\">S</text>\
         <text x=\"{}\" y=\"{}\" text-anchor=\"end\" font-family=\"sans-serif\" font-size=\"12\" fill=\"#1f2328\">W</text>\
         <text x=\"210\" y=\"404\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"11\" fill=\"#57606a\">{} equal-{} · {} hemisphere (n={})</text>\
         </svg>",
        cy - r_net - 8.0,
        cx + r_net + 7.0,
        cy + 4.0,
        cy + r_net + 16.0,
        cx - r_net - 7.0,
        cy + 4.0,
        if matches!(proj, ProjectionKind::Schmidt) {
            "Schmidt"
        } else {
            "Wulff"
        },
        if matches!(proj, ProjectionKind::Schmidt) {
            "area"
        } else {
            "angle"
        },
        hemi.as_str(),
        lines.len()
    );
    out
}

pub(crate) fn analyze_fabric(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "structural fabric analysis",
        &[
            "source",
            "projection",
            "hemisphere",
            "planes",
            "lines",
            "small_circles",
        ],
    )?;
    label(request, "source")?;
    let proj = request
        .get("projection")
        .and_then(Value::text)
        .map(ProjectionKind::parse)
        .transpose()?
        .unwrap_or(ProjectionKind::Schmidt);
    let hemi = request
        .get("hemisphere")
        .and_then(Value::text)
        .map(Hemisphere::parse)
        .transpose()?
        .unwrap_or(Hemisphere::Lower);

    let mut plane_pairs = Vec::new();
    let mut vecs = Vec::new();
    let mut projected_points = Vec::new();

    if let Some(p_val) = request.get("planes") {
        for row in list(p_val, "structural planes", 1, 5000)? {
            fields(row, "structural plane", &["id", "strike_deg", "dip_deg"])?;
            let strike = bounded(row, "strike_deg", 0.0, 360.0)?;
            let dip = bounded(row, "dip_deg", 0.0, 90.0)?;
            let pole = plane_to_pole(strike, dip);
            let (pt, pp) = vec_to_line(pole);
            let (x, y) = proj.project(pole, hemi);
            plane_pairs.push((strike, dip));
            vecs.push(pole);
            projected_points.push(Value::object([
                ("kind", "plane-pole".into()),
                ("id", row.get("id").cloned().unwrap_or(Value::Null)),
                ("strike_deg", strike.into()),
                ("dip_deg", dip.into()),
                ("pole_trend_deg", pt.into()),
                ("pole_plunge_deg", pp.into()),
                ("x", x.into()),
                ("y", y.into()),
            ]));
        }
    }
    if let Some(l_val) = request.get("lines") {
        for row in list(l_val, "structural lines", 1, 5000)? {
            fields(row, "structural line", &["id", "trend_deg", "plunge_deg"])?;
            let trend = bounded(row, "trend_deg", 0.0, 360.0)?;
            let plunge = bounded(row, "plunge_deg", 0.0, 90.0)?;
            let v = line_to_vec(trend, plunge);
            let (x, y) = proj.project(v, hemi);
            vecs.push(v);
            projected_points.push(Value::object([
                ("kind", "line".into()),
                ("id", row.get("id").cloned().unwrap_or(Value::Null)),
                ("trend_deg", trend.into()),
                ("plunge_deg", plunge.into()),
                ("x", x.into()),
                ("y", y.into()),
            ]));
        }
    }
    if vecs.is_empty() {
        return Err("Provide at least one structural plane or line.".into());
    }

    // Small circles
    let mut small_circles_pts = Vec::new();
    let mut small_circles_json = Vec::new();
    if let Some(sc_val) = request.get("small_circles") {
        for row in list(sc_val, "small circles", 1, 64)? {
            fields(
                row,
                "small circle",
                &["axis_trend_deg", "axis_plunge_deg", "half_angle_deg"],
            )?;
            let tr = bounded(row, "axis_trend_deg", 0.0, 360.0)?;
            let pl = bounded(row, "axis_plunge_deg", 0.0, 90.0)?;
            let ha = bounded(row, "half_angle_deg", 0.1, 89.9)?;
            let pts = small_circle_points(tr, pl, ha, proj, hemi);
            small_circles_pts.push(pts);
            small_circles_json.push(Value::object([
                ("axis_trend_deg", tr.into()),
                ("axis_plunge_deg", pl.into()),
                ("half_angle_deg", ha.into()),
            ]));
        }
    }

    // Bingham orientation tensor + pi-girdle / beta fold axis + Vollmer P/G/R
    let (evals, evecs) = bingham_stats(&vecs);
    let (l1, l2, l3) = (evals[0], evals[1], evals[2]);
    let p_idx = (l1 - l2).clamp(0.0, 1.0);
    let g_idx = (2.0 * (l2 - l3)).clamp(0.0, 1.0);
    let r_idx = (3.0 * l3).clamp(0.0, 1.0);
    let fabric_class = if p_idx >= g_idx && p_idx >= r_idx {
        "point"
    } else if g_idx >= p_idx && g_idx >= r_idx {
        "girdle"
    } else {
        "random"
    };
    let (beta_trend, beta_plunge) = vec_to_line(evecs[2]);
    let (pi_strike, pi_dip) = pole_to_plane(evecs[2]);

    // Woodcock shape & strength parameters
    let woodcock_k = if l2 > 1e-12 && l3 > 1e-12 {
        Some((l1 / l2).ln() / (l2 / l3).ln().max(1e-12))
    } else {
        None
    };
    let woodcock_c = if l3 > 1e-12 {
        Some((l1 / l3).ln())
    } else {
        None
    };

    // Fisher mean & alpha95 cone
    let (f_mean, f_r, f_k, alpha95) = fisher_stats(&vecs);
    let (f_trend, f_plunge) = vec_to_line(f_mean);
    if let Some(a95) = alpha95
        && a95 > 0.01
        && a95 < 89.9
    {
        small_circles_pts.push(small_circle_points(f_trend, f_plunge, a95, proj, hemi));
    }

    // Kamb density grid (9x9 square cells inside unit disk, E = 9N/(N+9))
    let n = vecs.len() as f64;
    let cos_cone = 1.0 - 9.0 / (n + 9.0);
    let sigma_kamb = (9.0 * n * (n / (n + 9.0)) * (1.0 - 9.0 / (n + 9.0)))
        .sqrt()
        .max(1e-9);
    let expected_kamb = 9.0 * n / (n + 9.0);
    let mut max_kamb_sigma = 0.0_f64;
    let mut kamb_cells = Vec::new();
    for iy in -6..=6 {
        for ix in -6..=6 {
            let x = ix as f64 / 6.0;
            let y = iy as f64 / 6.0;
            if x * x + y * y > 1.0 {
                continue;
            }
            let r2 = x * x + y * y;
            let s = (2.0 - r2).max(0.0).sqrt();
            let node = Vec3(y * s, x * s, 1.0 - r2);
            let cnt = vecs
                .iter()
                .filter(|v| node.dot(**v).abs() >= cos_cone)
                .count() as f64;
            let z = (cnt - expected_kamb) / sigma_kamb;
            max_kamb_sigma = max_kamb_sigma.max(z);
            kamb_cells.push(Value::object([
                ("x", x.into()),
                ("y", y.into()),
                ("count", cnt.into()),
                ("kamb_sigma", z.into()),
            ]));
        }
    }

    let svg = stereonet_svg(
        (proj, hemi),
        &plane_pairs,
        &vecs,
        StereonetSummary {
            pi_plane: Some((pi_strike, pi_dip)),
            beta_axis: Some(evecs[2]),
            fisher_mean: Some((f_mean, alpha95)),
        },
        &small_circles_pts,
    );

    Ok(receipt(
        FABRIC_FORMAT,
        request,
        Value::object([
            ("projection", proj.as_str().into()),
            ("hemisphere", hemi.as_str().into()),
            ("count", (vecs.len() as f64).into()),
            ("projected_points", Value::Array(projected_points)),
            ("small_circles", Value::Array(small_circles_json)),
            (
                "bingham",
                Value::object([
                    (
                        "eigenvalues",
                        Value::Array(vec![l1.into(), l2.into(), l3.into()]),
                    ),
                    (
                        "e1_trend_plunge",
                        Value::Array(vec![
                            vec_to_line(evecs[0]).0.into(),
                            vec_to_line(evecs[0]).1.into(),
                        ]),
                    ),
                    (
                        "e2_trend_plunge",
                        Value::Array(vec![
                            vec_to_line(evecs[1]).0.into(),
                            vec_to_line(evecs[1]).1.into(),
                        ]),
                    ),
                    (
                        "beta_fold_axis_trend_plunge",
                        Value::Array(vec![beta_trend.into(), beta_plunge.into()]),
                    ),
                    (
                        "pi_circle_strike_dip",
                        Value::Array(vec![pi_strike.into(), pi_dip.into()]),
                    ),
                    ("woodcock_k", woodcock_k.map_or(Value::Null, Value::from)),
                    ("woodcock_c", woodcock_c.map_or(Value::Null, Value::from)),
                ]),
            ),
            (
                "vollmer_pgr",
                Value::object([
                    ("point", p_idx.into()),
                    ("girdle", g_idx.into()),
                    ("random", r_idx.into()),
                    ("classification", fabric_class.into()),
                ]),
            ),
            (
                "fisher",
                Value::object([
                    ("mean_trend_deg", f_trend.into()),
                    ("mean_plunge_deg", f_plunge.into()),
                    ("resultant_r", f_r.into()),
                    ("precision_k", f_k.into()),
                    ("alpha_95_deg", alpha95.map_or(Value::Null, Value::from)),
                ]),
            ),
            (
                "kamb",
                Value::object([
                    ("expected_count", expected_kamb.into()),
                    (
                        "counting_half_angle_deg",
                        cos_cone.clamp(-1.0, 1.0).acos().to_degrees().into(),
                    ),
                    ("max_density_sigma", max_kamb_sigma.into()),
                    ("grid", Value::Array(kamb_cells)),
                ]),
            ),
            ("stereonet_svg", svg.into()),
        ]),
    ))
}

#[derive(Clone, Copy)]
struct PrincipalTensor {
    s1: Vec3,
    s2: Vec3,
    s3: Vec3,
    phi: f64,
}

impl PrincipalTensor {
    /// Constructs orthonormal triad from `(trend1_deg, plunge1_deg, roll_deg)` + `phi in [0, 1]`.
    fn from_angles(trend1_deg: f64, plunge1_deg: f64, roll_deg: f64, phi: f64) -> Self {
        let s1 = line_to_vec(trend1_deg, plunge1_deg);
        let seed = if s1.0.abs() < 0.8 {
            Vec3(1.0, 0.0, 0.0)
        } else {
            Vec3(0.0, 1.0, 0.0)
        };
        let u = s1.cross(seed).normalized();
        let w = s1.cross(u).normalized();
        let r = roll_deg.to_radians();
        let s2 = (u * r.cos() + w * r.sin()).normalized();
        let s3 = s1.cross(s2).normalized();
        Self {
            s1,
            s2,
            s3,
            phi: phi.clamp(0.0, 1.0),
        }
    }

    /// Evaluates symmetric compressive stress matrix entries `[snn, see, sdd, sne, snd, sed]`
    /// with eigenvalues `(1.0, phi, 0.0)`.
    fn reduced_matrix(self) -> [f64; 6] {
        let p = self.phi;
        let term = |i: usize| -> f64 {
            let a = [self.s1.0, self.s1.1, self.s1.2][i];
            let b = [self.s2.0, self.s2.1, self.s2.2][i];
            a * a + p * b * b
        };
        let off = |i: usize, j: usize| -> f64 {
            let a1 = [self.s1.0, self.s1.1, self.s1.2];
            let a2 = [self.s2.0, self.s2.1, self.s2.2];
            a1[i] * a1[j] + p * a2[i] * a2[j]
        };
        [term(0), term(1), term(2), off(0, 1), off(0, 2), off(1, 2)]
    }

    fn shear_traction(self, normal: Vec3) -> Vec3 {
        let [snn, see, sdd, sne, snd, sed] = self.reduced_matrix();
        let t = Vec3(
            snn * normal.0 + sne * normal.1 + snd * normal.2,
            sne * normal.0 + see * normal.1 + sed * normal.2,
            snd * normal.0 + sed * normal.1 + sdd * normal.2,
        );
        let sig_n = t.dot(normal);
        t - normal * sig_n
    }
}

fn datum_misfit_deg(tensor: PrincipalTensor, normal: Vec3, slip: Vec3) -> f64 {
    let tau = tensor.shear_traction(normal);
    let mag = tau.norm();
    if mag <= 1e-12 {
        return 180.0;
    }
    let cos_a = (tau / mag).dot(slip).clamp(-1.0, 1.0);
    cos_a.acos().to_degrees()
}

fn cost_objective(params: &[f64; 4], data: &[(Vec3, Vec3)], cutoff_rad: Option<f64>) -> f64 {
    let tensor = PrincipalTensor::from_angles(params[0], params[1], params[2], params[3]);
    let mut total = 0.0;
    for &(n, s) in data {
        let tau = tensor.shear_traction(n);
        let mag = tau.norm();
        if mag <= 1e-10 {
            total += cutoff_rad.map_or(4.0, |c| c * c);
        } else {
            let c = (tau / mag).dot(s).clamp(-1.0, 1.0);
            let ang = c.acos();
            if let Some(cut) = cutoff_rad {
                let capped = ang.min(cut);
                total += capped * capped;
            } else {
                total += ang * ang + 0.05 * (1.0 - c);
            }
        }
    }
    total / data.len().max(1) as f64
}

fn invert_subset(data: &[(Vec3, Vec3)], cutoff_deg: Option<f64>) -> PrincipalTensor {
    let cutoff_rad = cutoff_deg.map(f64::to_radians);
    // 1. Seed candidates via Angelier / Michael 5-parameter homogeneous linear system on full + sub-slices.
    let mut slices: Vec<Vec<(Vec3, Vec3)>> = vec![data.to_vec()];
    if cutoff_rad.is_some() && data.len() >= 8 {
        let mid = data.len() / 2;
        slices.push(data[..mid].to_vec());
        slices.push(data[mid..].to_vec());
        slices.push(data.iter().step_by(2).copied().collect());
        slices.push(data.iter().skip(1).step_by(2).copied().collect());
    }
    let mut seeds: Vec<[f64; 4]> = Vec::new();
    for slice in slices {
        let mut ata = vec![0.0; 25];
        for &(n, s) in &slice {
            let b = n.cross(s);
            let row = [
                b.0 * n.0 - b.2 * n.2,
                b.1 * n.1 - b.2 * n.2,
                b.0 * n.1 + b.1 * n.0,
                b.0 * n.2 + b.2 * n.0,
                b.1 * n.2 + b.2 * n.1,
            ];
            for i in 0..5 {
                for j in 0..5 {
                    ata[i * 5 + j] += row[i] * row[j];
                }
            }
        }
        let (_, cols) = symmetric_jacobi_desc(5, &ata);
        for v5 in [&cols[4], &cols[3]] {
            for sign in [1.0, -1.0] {
                let (s11, s22, s12, s13, s23) = (
                    v5[0] * sign,
                    v5[1] * sign,
                    v5[2] * sign,
                    v5[3] * sign,
                    v5[4] * sign,
                );
                let s33 = -(s11 + s22);
                let mat = [s11, s12, s13, s12, s22, s23, s13, s23, s33];
                let (ev, evec) = symmetric_jacobi_desc(3, &mat);
                let span = (ev[0] - ev[2]).max(1e-9);
                let phi = ((ev[1] - ev[2]) / span).clamp(0.02, 0.98);
                let v1 = Vec3(evec[0][0], evec[0][1], evec[0][2]);
                let v2 = Vec3(evec[1][0], evec[1][1], evec[1][2]);
                let (tr1, pl1) = vec_to_line(v1);
                let s1 = line_to_vec(tr1, pl1);
                let seed = if s1.0.abs() < 0.8 {
                    Vec3(1.0, 0.0, 0.0)
                } else {
                    Vec3(0.0, 1.0, 0.0)
                };
                let u = s1.cross(seed).normalized();
                let w = s1.cross(u).normalized();
                let roll = v2.dot(w).atan2(v2.dot(u)).to_degrees();
                seeds.push([tr1, pl1, roll, phi]);
            }
        }
    }

    // 2. Global Fibonacci hemisphere scan across rotations and phi grid to avoid local minima.
    let golden = PI * (3.0 - 5.0_f64.sqrt());
    for k in 0..24 {
        let z = (k as f64 + 0.5) / 24.0; // lower hemisphere D in [0, 1]
        let r_xy = (1.0 - z * z).sqrt();
        let az = golden * k as f64;
        let v = Vec3(r_xy * az.cos(), r_xy * az.sin(), z);
        let (tr1, pl1) = vec_to_line(v);
        for roll_idx in 0..6 {
            let roll = roll_idx as f64 * 30.0;
            for phi in [0.15, 0.50, 0.85] {
                seeds.push([tr1, pl1, roll, phi]);
            }
        }
    }

    let mut scored: Vec<(f64, [f64; 4])> = seeds
        .into_iter()
        .map(|p| (cost_objective(&p, data, cutoff_rad), p))
        .collect();
    scored.sort_by(|a, b| a.0.total_cmp(&b.0));

    // 3. Deterministic Nelder-Mead + multi-scale coordinate polish from top 6 starts.
    let mut best_cost = f64::INFINITY;
    let mut best_params = scored[0].1;

    for (_, start) in scored.into_iter().take(6) {
        let mut simplex = [start; 5];
        let deltas = [12.0, 10.0, 12.0, 0.15];
        for i in 0..4 {
            simplex[i + 1][i] += deltas[i];
            simplex[i + 1][3] = simplex[i + 1][3].clamp(0.0, 1.0);
        }
        let mut fvals = simplex.map(|s| cost_objective(&s, data, cutoff_rad));

        for _ in 0..160 {
            let mut order = [0usize, 1, 2, 3, 4];
            order.sort_by(|&a, &b| fvals[a].total_cmp(&fvals[b]));
            let (i_best, i_sec, i_worst) = (order[0], order[3], order[4]);
            if (fvals[i_worst] - fvals[i_best]).abs() < 1e-12 {
                break;
            }
            let mut cent = [0.0; 4];
            for &idx in &order[..4] {
                for j in 0..4 {
                    cent[j] += simplex[idx][j] * 0.25;
                }
            }
            let clamp_p = |mut p: [f64; 4]| -> [f64; 4] {
                p[3] = p[3].clamp(0.0, 1.0);
                p
            };
            let refl = clamp_p([
                cent[0] + (cent[0] - simplex[i_worst][0]),
                cent[1] + (cent[1] - simplex[i_worst][1]),
                cent[2] + (cent[2] - simplex[i_worst][2]),
                cent[3] + (cent[3] - simplex[i_worst][3]),
            ]);
            let f_refl = cost_objective(&refl, data, cutoff_rad);
            if f_refl < fvals[i_sec] && f_refl >= fvals[i_best] {
                simplex[i_worst] = refl;
                fvals[i_worst] = f_refl;
            } else if f_refl < fvals[i_best] {
                let exp_p = clamp_p([
                    cent[0] + 2.0 * (refl[0] - cent[0]),
                    cent[1] + 2.0 * (refl[1] - cent[1]),
                    cent[2] + 2.0 * (refl[2] - cent[2]),
                    cent[3] + 2.0 * (refl[3] - cent[3]),
                ]);
                let f_exp = cost_objective(&exp_p, data, cutoff_rad);
                if f_exp < f_refl {
                    simplex[i_worst] = exp_p;
                    fvals[i_worst] = f_exp;
                } else {
                    simplex[i_worst] = refl;
                    fvals[i_worst] = f_refl;
                }
            } else {
                let cont = clamp_p([
                    cent[0] + 0.5 * (simplex[i_worst][0] - cent[0]),
                    cent[1] + 0.5 * (simplex[i_worst][1] - cent[1]),
                    cent[2] + 0.5 * (simplex[i_worst][2] - cent[2]),
                    cent[3] + 0.5 * (simplex[i_worst][3] - cent[3]),
                ]);
                let f_cont = cost_objective(&cont, data, cutoff_rad);
                if f_cont < fvals[i_worst] {
                    simplex[i_worst] = cont;
                    fvals[i_worst] = f_cont;
                } else {
                    let best = simplex[i_best];
                    for &idx in &order[1..] {
                        for (val, b) in simplex[idx].iter_mut().zip(best) {
                            *val = b + 0.5 * (*val - b);
                        }
                        simplex[idx] = clamp_p(simplex[idx]);
                        fvals[idx] = cost_objective(&simplex[idx], data, cutoff_rad);
                    }
                }
            }
        }
        let best_idx = (0..5)
            .min_by(|&a, &b| fvals[a].total_cmp(&fvals[b]))
            .unwrap_or(0);
        if fvals[best_idx] < best_cost {
            best_cost = fvals[best_idx];
            best_params = simplex[best_idx];
        }
    }

    // Fine coordinate polish to < 1e-4 deg accuracy
    let mut step = [2.0, 2.0, 2.0, 0.05];
    for _ in 0..18 {
        for dim in 0..4 {
            for sign in [-1.0, 1.0] {
                let mut trial = best_params;
                trial[dim] += sign * step[dim];
                if dim == 3 {
                    trial[dim] = trial[dim].clamp(0.0, 1.0);
                }
                let f = cost_objective(&trial, data, cutoff_rad);
                if f < best_cost {
                    best_cost = f;
                    best_params = trial;
                }
            }
        }
        step.iter_mut().for_each(|s| *s *= 0.55);
    }

    PrincipalTensor::from_angles(
        best_params[0],
        best_params[1],
        best_params[2],
        best_params[3],
    )
}

fn andersonian_regime(tensor: PrincipalTensor) -> &'static str {
    let (_, p1) = vec_to_line(tensor.s1);
    let (_, p2) = vec_to_line(tensor.s2);
    let (_, p3) = vec_to_line(tensor.s3);
    if p1 >= p2 && p1 >= p3 {
        "normal (vertical sigma1)"
    } else if p2 >= p1 && p2 >= p3 {
        "strike-slip (vertical sigma2)"
    } else {
        "reverse / thrust (vertical sigma3)"
    }
}

fn mohr_svg(
    s1_eff: f64,
    s2_eff: f64,
    s3_eff: f64,
    faults: &[(f64, f64, f64)], // (eff_normal, tau, slip_tendency)
) -> String {
    let (w, h, pad) = (440.0, 260.0, 44.0);
    let max_s = (s1_eff * 1.15).max(1.0);
    let max_t = ((s1_eff - s3_eff) * 0.65).max(0.5);
    let min_s = (s3_eff.min(0.0) * 1.1).min(0.0);
    let map_x = |s: f64| pad + (w - 2.0 * pad) * ((s - min_s) / (max_s - min_s));
    let base_y = h - 38.0;
    let scale_y = (base_y - 26.0) / max_t;
    let scale_x = (w - 2.0 * pad) / (max_s - min_s);
    let r_scale = scale_x.min(scale_y);

    let circle = |a: f64, b: f64| -> String {
        let c = 0.5 * (a + b);
        let r = 0.5 * (a - b).abs();
        let cx = map_x(c);
        let rx = r * scale_x;
        let ry = r * scale_y.min(r_scale * 1.3);
        format!(
            "<path d=\"M {:.2} {:.2} A {rx:.2} {ry:.2} 0 0 1 {:.2} {:.2}\" fill=\"none\" stroke=\"#2f6f9f\" stroke-width=\"1.4\"/>",
            cx - rx,
            base_y,
            cx + rx,
            base_y
        )
    };

    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\">\
         <title>3D Mohr circle and fault slip tendency</title>\
         <rect width=\"{w}\" height=\"{h}\" fill=\"#ffffff\"/>\
         <line x1=\"{pad}\" y1=\"{base_y}\" x2=\"{}\" y2=\"{base_y}\" stroke=\"#2c3e50\" stroke-width=\"1.2\"/>\
         <line x1=\"{}\" y1=\"24\" x2=\"{}\" y2=\"{base_y}\" stroke=\"#2c3e50\" stroke-width=\"1.2\"/>",
        w - pad,
        map_x(0.0),
        map_x(0.0)
    );
    out.push_str(&circle(s1_eff, s3_eff));
    out.push_str(&circle(s1_eff, s2_eff));
    out.push_str(&circle(s2_eff, s3_eff));
    for &(sn, tau, ts) in faults {
        let fx = map_x(sn);
        let fy = (base_y - tau * scale_y).max(24.0);
        let color = if ts >= 0.6 { "#b34926" } else { "#116686" };
        let _ = write!(
            out,
            "<circle cx=\"{fx:.2}\" cy=\"{fy:.2}\" r=\"3.5\" fill=\"{color}\" stroke=\"#ffffff\" stroke-width=\"0.7\"/>"
        );
    }
    let _ = write!(
        out,
        "<text x=\"220\" y=\"248\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"11\" fill=\"#57606a\">Effective normal stress sigma_n' (MPa) vs. shear stress tau (MPa)</text></svg>"
    );
    out
}

pub(crate) fn needs_packs(request: &Value) -> bool {
    request
        .get("stress_evaluation")
        .and_then(|s| s.get("faults"))
        .and_then(|f| match f {
            Value::Array(items) => Some(items.iter().any(|row| row.get("mapped_trace").is_some())),
            _ => None,
        })
        .unwrap_or(false)
}

pub(crate) fn invert_paleostress(request: &Value, installed: &[&Pack]) -> Result<Value, String> {
    fields(
        request,
        "paleostress and fault-slip inversion",
        &[
            "source",
            "fault_slips",
            "max_phases",
            "misfit_threshold_deg",
            "stress_evaluation",
        ],
    )?;
    label(request, "source")?;
    let slips = list(field(request, "fault_slips")?, "fault-slip data", 4, 2000)?;
    let max_phases = request
        .get("max_phases")
        .and_then(Value::u64)
        .unwrap_or(1)
        .clamp(1, 4) as usize;
    let thresh = request
        .get("misfit_threshold_deg")
        .map(|_| bounded(request, "misfit_threshold_deg", 1.0, 60.0))
        .transpose()?
        .unwrap_or(18.0);

    let mut items = Vec::with_capacity(slips.len());
    for (idx, row) in slips.iter().enumerate() {
        fields(
            row,
            "fault-slip datum",
            &["id", "strike_deg", "dip_deg", "rake_deg"],
        )?;
        let id = row
            .get("id")
            .and_then(Value::text)
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("datum-{}", idx + 1));
        let strike = bounded(row, "strike_deg", 0.0, 360.0)?;
        let dip = bounded(row, "dip_deg", 0.0, 90.0)?;
        let rake = bounded(row, "rake_deg", -180.0, 180.0)?;
        let (normal, slip) = fault_rake_vectors(strike, dip, rake);
        items.push((id, strike, dip, rake, normal, slip));
    }

    // Invert primary tensor + iterative subset separation when multi-phase separation is requested:
    let mut remaining: Vec<usize> = (0..items.len()).collect();
    let mut phases = Vec::new();
    let mut primary_tensor = None;

    for phase_num in 0..max_phases {
        if remaining.len() < 4 {
            break;
        }
        let subset: Vec<(Vec3, Vec3)> = remaining
            .iter()
            .map(|&idx| (items[idx].4, items[idx].5))
            .collect();
        let robust_cut = (max_phases > 1 && phase_num + 1 < max_phases).then_some(thresh * 1.25);
        let tensor = invert_subset(&subset, robust_cut);
        if primary_tensor.is_none() {
            primary_tensor = Some(tensor);
        }
        let misfits: Vec<f64> = remaining
            .iter()
            .map(|&idx| datum_misfit_deg(tensor, items[idx].4, items[idx].5))
            .collect();

        let (matched, unmatched): (Vec<usize>, Vec<usize>) =
            if max_phases > 1 && phase_num + 1 < max_phases {
                let mut m = Vec::new();
                let mut u = Vec::new();
                for (&idx, &mis) in remaining.iter().zip(&misfits) {
                    if mis <= thresh {
                        m.push(idx);
                    } else {
                        u.push(idx);
                    }
                }
                if m.len() >= 4 && u.len() >= 4 {
                    (m, u)
                } else {
                    (remaining.clone(), Vec::new())
                }
            } else {
                (remaining.clone(), Vec::new())
            };

        let active_subset: Vec<(Vec3, Vec3)> = matched
            .iter()
            .map(|&idx| (items[idx].4, items[idx].5))
            .collect();
        let refined = if matched.len() != remaining.len() {
            invert_subset(&active_subset, None)
        } else {
            tensor
        };
        if phase_num == 0 {
            primary_tensor = Some(refined);
        }

        let mut phase_misfits = Vec::with_capacity(matched.len());
        let mut datum_rows = Vec::with_capacity(matched.len());
        for &idx in &matched {
            let mis = datum_misfit_deg(refined, items[idx].4, items[idx].5);
            phase_misfits.push(mis);
            datum_rows.push(Value::object([
                ("id", items[idx].0.as_str().into()),
                ("strike_deg", items[idx].1.into()),
                ("dip_deg", items[idx].2.into()),
                ("rake_deg", items[idx].3.into()),
                ("angular_misfit_deg", mis.into()),
            ]));
        }
        let mean_misfit = phase_misfits.iter().sum::<f64>() / phase_misfits.len() as f64;
        let rms_misfit =
            (phase_misfits.iter().map(|m| m * m).sum::<f64>() / phase_misfits.len() as f64).sqrt();
        let (t1, p1) = vec_to_line(refined.s1);
        let (t2, p2) = vec_to_line(refined.s2);
        let (t3, p3) = vec_to_line(refined.s3);

        phases.push(Value::object([
            ("phase_index", (phase_num as f64 + 1.0).into()),
            ("datum_count", (matched.len() as f64).into()),
            (
                "sigma1_trend_plunge",
                Value::Array(vec![t1.into(), p1.into()]),
            ),
            (
                "sigma2_trend_plunge",
                Value::Array(vec![t2.into(), p2.into()]),
            ),
            (
                "sigma3_trend_plunge",
                Value::Array(vec![t3.into(), p3.into()]),
            ),
            ("shape_ratio_phi", refined.phi.into()),
            ("regime", andersonian_regime(refined).into()),
            ("mean_angular_misfit_deg", mean_misfit.into()),
            ("rms_angular_misfit_deg", rms_misfit.into()),
            ("data", Value::Array(datum_rows)),
        ]));

        if unmatched.is_empty() {
            remaining.clear();
            break;
        }
        remaining = unmatched;
    }

    // Optional 3D stress evaluation (normal, shear, slip tendency Ts, dilation tendency Td) on explicit or mapped faults
    let tensor = primary_tensor.ok_or("No stress tensor resolved.")?;
    let stress_result = if let Some(eval) = request.get("stress_evaluation") {
        fields(
            eval,
            "3D fault stress evaluation",
            &[
                "sigma1_mpa",
                "sigma2_mpa",
                "sigma3_mpa",
                "pore_fluid_factor",
                "pore_pressure_mpa",
                "faults",
            ],
        )?;
        let s1 = bounded(eval, "sigma1_mpa", 0.0, 1e5)?;
        let s3 = bounded(eval, "sigma3_mpa", 0.0, s1)?;
        let s2 = eval
            .get("sigma2_mpa")
            .map(|_| bounded(eval, "sigma2_mpa", s3, s1))
            .transpose()?
            .unwrap_or(s3 + tensor.phi * (s1 - s3));
        let pf = if eval.get("pore_pressure_mpa").is_some() {
            bounded(eval, "pore_pressure_mpa", 0.0, 1e5)?
        } else {
            let lambda = eval
                .get("pore_fluid_factor")
                .map(|_| bounded(eval, "pore_fluid_factor", 0.0, 1.0))
                .transpose()?
                .unwrap_or(0.4);
            // Vertical principal stress approximation or sigma_1 reference under pore-fluid ratio lambda
            lambda * s1
        };

        let mut fault_rows = Vec::new();
        let mut mohr_pts = Vec::new();
        let red = tensor.reduced_matrix();
        let sig_mat = [
            s3 + (s1 - s3) * red[0],
            s3 + (s1 - s3) * red[1],
            s3 + (s1 - s3) * red[2],
            (s1 - s3) * red[3],
            (s1 - s3) * red[4],
            (s1 - s3) * red[5],
        ];

        for row in list(field(eval, "faults")?, "evaluated faults", 1, 5000)? {
            fields(
                row,
                "fault plane",
                &["id", "strike_deg", "dip_deg", "mapped_trace"],
            )?;
            let strike = if let Some(pin) = row.get("mapped_trace") {
                if row.get("strike_deg").is_some() {
                    return Err("Supply either mapped_trace or explicit strike_deg.".into());
                }
                mapped_fault::strike(pin, installed)?.0
            } else {
                bounded(row, "strike_deg", 0.0, 360.0)?
            };
            let dip = bounded(row, "dip_deg", 0.0, 90.0)?;
            let n = plane_to_pole(strike, dip);
            let t = Vec3(
                sig_mat[0] * n.0 + sig_mat[3] * n.1 + sig_mat[4] * n.2,
                sig_mat[3] * n.0 + sig_mat[1] * n.1 + sig_mat[5] * n.2,
                sig_mat[4] * n.0 + sig_mat[5] * n.1 + sig_mat[2] * n.2,
            );
            let sigma_n = t.dot(n);
            let eff_n = sigma_n - pf;
            let tau = (t - n * sigma_n).norm();
            let ts = if eff_n > 1e-9 { tau / eff_n } else { 0.0 };
            let td = if s1 - s3 > 1e-9 {
                ((s1 - sigma_n) / (s1 - s3)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            mohr_pts.push((eff_n, tau, ts));
            fault_rows.push(Value::object([
                ("id", label(row, "id")?.into()),
                ("strike_deg", strike.into()),
                ("dip_deg", dip.into()),
                ("normal_stress_mpa", sigma_n.into()),
                ("effective_normal_stress_mpa", eff_n.into()),
                ("shear_stress_mpa", tau.into()),
                ("slip_tendency", ts.into()),
                ("dilation_tendency", td.into()),
            ]));
        }
        let svg = mohr_svg(s1 - pf, s2 - pf, s3 - pf, &mohr_pts);
        Value::object([
            ("sigma1_mpa", s1.into()),
            ("sigma2_mpa", s2.into()),
            ("sigma3_mpa", s3.into()),
            ("pore_pressure_mpa", pf.into()),
            ("faults", Value::Array(fault_rows)),
            ("mohr_svg", svg.into()),
        ])
    } else {
        Value::Null
    };

    let primary = phases.first().cloned().unwrap_or(Value::Null);
    Ok(receipt(
        PALEOSTRESS_FORMAT,
        request,
        Value::object([
            (
                "method",
                "angelier-michael-bott-reduced-stress-tensor/v1".into(),
            ),
            ("total_data", (items.len() as f64).into()),
            ("unassigned_outliers", (remaining.len() as f64).into()),
            ("primary_phase", primary),
            ("phases", Value::Array(phases)),
            ("stress_evaluation", stress_result),
        ]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::experiment::number;

    #[test]
    fn analytical_plane_pole_projections_and_bingham_identities() {
        // Plane -> pole -> plane round-trip
        for (s, d) in [(0.0, 30.0), (135.0, 62.0), (275.0, 88.0), (42.0, 15.0)] {
            let p = plane_to_pole(s, d);
            let (s2, d2) = pole_to_plane(p);
            assert!((s - s2).abs() < 1e-10, "s={s} s2={s2}");
            assert!((d - d2).abs() < 1e-10, "d={d} d2={d2}");
        }

        // Schmidt and Wulff unproject round-trip
        let v = line_to_vec(123.4, 41.2);
        for proj in [ProjectionKind::Schmidt, ProjectionKind::Wulff] {
            let (x, y) = proj.project(v, Hemisphere::Lower);
            let v2 = proj.unproject(x, y, Hemisphere::Lower);
            assert!(
                (v.0 - v2.0).abs() < 1e-12
                    && (v.1 - v2.1).abs() < 1e-12
                    && (v.2 - v2.2).abs() < 1e-12
            );
        }

        // Cylindrical fold girdle around horizontal North fold axis -> beta = (0, 0), pi-circle N-dipping vertical? No, E-W vertical plane
        let mut planes = Vec::new();
        for dip in [-70.0_f64, -40.0, -10.0, 20.0, 50.0, 80.0] {
            let (strike, d) = if dip >= 0.0 {
                (0.0, dip)
            } else {
                (180.0, -dip)
            };
            planes.push(Value::object([
                ("strike_deg", strike.into()),
                ("dip_deg", d.into()),
            ]));
        }
        let req = Value::object([
            ("source", "Analytical cylindrical fold".into()),
            ("projection", "schmidt".into()),
            ("hemisphere", "lower".into()),
            ("planes", Value::Array(planes)),
        ]);
        let res = field(&analyze_fabric(&req).unwrap(), "result")
            .unwrap()
            .clone();
        let bingham = field(&res, "bingham").unwrap();
        let evals: Vec<f64> = crate::project::study::rows(bingham, "eigenvalues")
            .iter()
            .map(|v| v.number().unwrap())
            .collect();
        assert!((evals.iter().sum::<f64>() - 1.0).abs() < 1e-12);
        assert!(evals[2] < 1e-10, "exact cylindrical girdle l3={}", evals[2]);
        let beta = crate::project::study::rows(bingham, "beta_fold_axis_trend_plunge");
        let beta_plunge = beta[1].number().unwrap();
        assert!(beta_plunge.abs() < 1e-8);
        let pgr = field(&res, "vollmer_pgr").unwrap();
        let pgr_sum = number(pgr, "point").unwrap()
            + number(pgr, "girdle").unwrap()
            + number(pgr, "random").unwrap();
        assert!((pgr_sum - 1.0).abs() < 1e-12);
    }

    #[test]
    fn paleostress_recovers_noise_free_noisy_and_twophase_populations() {
        let true_tensor = PrincipalTensor::from_angles(115.0, 22.0, 38.0, 0.42);
        let faults = [
            (20.0, 65.0),
            (75.0, 52.0),
            (130.0, 78.0),
            (185.0, 44.0),
            (240.0, 68.0),
            (310.0, 58.0),
            (45.0, 35.0),
            (160.0, 82.0),
        ];

        let build_slips = |tensor: PrincipalTensor, noise_seed: Option<u64>| -> Vec<Value> {
            let mut rng = crate::uq::SplitMix64(noise_seed.unwrap_or(1));
            faults
                .iter()
                .enumerate()
                .map(|(i, &(s, d))| {
                    let n = plane_to_pole(s, d);
                    let tau = tensor.shear_traction(n).normalized();
                    let u_s = Vec3(s.to_radians().cos(), s.to_radians().sin(), 0.0);
                    let u_d = Vec3(
                        -s.to_radians().sin() * d.to_radians().cos(),
                        s.to_radians().cos() * d.to_radians().cos(),
                        d.to_radians().sin(),
                    );
                    let mut rake = (-tau.dot(u_d)).atan2(tau.dot(u_s)).to_degrees();
                    if noise_seed.is_some() {
                        rake += (rng.unit() - 0.5) * 8.0; // +/- 4 deg perturbation
                    }
                    Value::object([
                        ("id", format!("f{}", i + 1).into()),
                        ("strike_deg", s.into()),
                        ("dip_deg", d.into()),
                        ("rake_deg", rake.clamp(-180.0, 180.0).into()),
                    ])
                })
                .collect()
        };

        // 1. Noise-free recovery (< 0.1 deg axis error, < 0.01 Phi error)
        let req_clean = Value::object([
            ("source", "Synthetic noise-free slickenlines".into()),
            ("fault_slips", Value::Array(build_slips(true_tensor, None))),
        ]);
        let res_clean = field(&invert_paleostress(&req_clean, &[]).unwrap(), "result")
            .unwrap()
            .clone();
        let prim = field(&res_clean, "primary_phase").unwrap();
        let s1_tp = crate::project::study::rows(prim, "sigma1_trend_plunge");
        let rec_s1 = line_to_vec(s1_tp[0].number().unwrap(), s1_tp[1].number().unwrap());
        let ang_err_1 = rec_s1
            .dot(true_tensor.s1)
            .abs()
            .clamp(-1.0, 1.0)
            .acos()
            .to_degrees();
        let phi_err_1 = (number(prim, "shape_ratio_phi").unwrap() - 0.42).abs();
        assert!(ang_err_1 < 0.1, "clean sigma1 err={ang_err_1}");
        assert!(phi_err_1 < 0.01, "clean phi err={phi_err_1}");

        // 2. Noisy (+/- 4..5 deg) slickenlines recovery (< 2.0 deg axis error, < 0.03 Phi error)
        let req_noisy = Value::object([
            ("source", "Synthetic noisy slickenlines".into()),
            (
                "fault_slips",
                Value::Array(build_slips(true_tensor, Some(99))),
            ),
        ]);
        let res_noisy = field(&invert_paleostress(&req_noisy, &[]).unwrap(), "result")
            .unwrap()
            .clone();
        let prim_n = field(&res_noisy, "primary_phase").unwrap();
        let s1_tp_n = crate::project::study::rows(prim_n, "sigma1_trend_plunge");
        let rec_s1_n = line_to_vec(s1_tp_n[0].number().unwrap(), s1_tp_n[1].number().unwrap());
        let ang_err_n = rec_s1_n
            .dot(true_tensor.s1)
            .abs()
            .clamp(-1.0, 1.0)
            .acos()
            .to_degrees();
        let phi_err_n = (number(prim_n, "shape_ratio_phi").unwrap() - 0.42).abs();
        assert!(ang_err_n < 2.0, "noisy sigma1 err={ang_err_n}");
        assert!(phi_err_n < 0.03, "noisy phi err={phi_err_n}");

        // 3. Analytical 3D slip tendency & dilation tendency on 45-degree fault under extensional stress
        let eval_req = Value::object([
            ("source", "Synthetic 3D fault stress".into()),
            (
                "fault_slips",
                Value::Array(build_slips(
                    PrincipalTensor::from_angles(0.0, 90.0, 0.0, 0.5),
                    None,
                )),
            ),
            (
                "stress_evaluation",
                Value::object([
                    ("sigma1_mpa", 100.0.into()),
                    ("sigma2_mpa", 60.0.into()),
                    ("sigma3_mpa", 20.0.into()),
                    ("pore_pressure_mpa", 0.0.into()),
                    (
                        "faults",
                        Value::Array(vec![
                            Value::object([
                                ("id", "opt".into()),
                                ("strike_deg", 270.0.into()),
                                ("dip_deg", 45.0.into()),
                            ]),
                            Value::object([
                                ("id", "horiz".into()),
                                ("strike_deg", 0.0.into()),
                                ("dip_deg", 0.0.into()),
                            ]),
                        ]),
                    ),
                ]),
            ),
        ]);
        let eval_res = field(&invert_paleostress(&eval_req, &[]).unwrap(), "result")
            .unwrap()
            .clone();
        let se = field(&eval_res, "stress_evaluation").unwrap();
        let fe = crate::project::study::rows(se, "faults");
        // 45-deg plane between sigma1=100 and sigma3=20 has sigma_n=60, tau=40 -> Ts = 40/60 = 2/3, Td = 0.5
        assert!((number(&fe[0], "normal_stress_mpa").unwrap() - 60.0).abs() < 1e-6);
        assert!((number(&fe[0], "shear_stress_mpa").unwrap() - 40.0).abs() < 1e-6);
        assert!((number(&fe[0], "slip_tendency").unwrap() - (2.0 / 3.0)).abs() < 1e-6);
        assert!((number(&fe[0], "dilation_tendency").unwrap() - 0.5).abs() < 1e-6);
        // Horizontal plane has normal || sigma1 -> sigma_n = 100, tau = 0, Ts = 0, Td = 0
        assert!((number(&fe[1], "normal_stress_mpa").unwrap() - 100.0).abs() < 1e-6);
        assert!(number(&fe[1], "shear_stress_mpa").unwrap().abs() < 1e-6);

        // 4. Multi-phase subset separation across 2 distinct stress regimes (thrust vs normal)
        let phase2 = PrincipalTensor::from_angles(5.0, 82.0, 15.0, 0.25);
        let mut mixed = build_slips(true_tensor, None);
        mixed.extend(build_slips(phase2, None));
        let req_multi = Value::object([
            ("source", "Synthetic 2-phase slickenline separation".into()),
            ("max_phases", 2.0.into()),
            ("misfit_threshold_deg", 5.0.into()),
            ("fault_slips", Value::Array(mixed)),
        ]);
        let res_multi = field(&invert_paleostress(&req_multi, &[]).unwrap(), "result")
            .unwrap()
            .clone();
        let phases = crate::project::study::rows(&res_multi, "phases");
        assert_eq!(phases.len(), 2);
        assert!(number(&phases[0], "rms_angular_misfit_deg").unwrap() < 0.2);
        assert!(number(&phases[1], "rms_angular_misfit_deg").unwrap() < 0.2);
    }
}

//! Paleomagnetism: Zijderveld orthogonal projections, Kirschvink (1980) PCA with MAD/DANG,
//! Fisher (1953) spherical statistics, McElhinny & Tauxe–Watson nonparametric bootstrap fold
//! tests, McFadden–McElhinny reversal test, VGP/paleolatitude, and EarthByte 3.0 APWP overlay.

use std::f64::consts::PI;
use std::fmt::Write as _;

use crate::{
    data::Body,
    experiment::{field, fields, label, list},
    geometry::Vec3,
    json::Value,
    numerics::{exp, ln, ln_1p},
    packs::Pack,
    research::{bounded, count, receipt},
    science::bisect,
    uq::SplitMix64,
};

pub(crate) const DEMAG_FORMAT: &str = "palikoi-paleomag-demag/1";
pub(crate) const DIRECTION_FORMAT: &str = "palikoi-paleomag-directions/1";

fn wrap_deg_360(deg: f64) -> f64 {
    let mut d = deg % 360.0;
    if d < 0.0 {
        d += 360.0;
    }
    d
}

fn wrap_deg_180(deg: f64) -> f64 {
    let mut d = wrap_deg_360(deg);
    if d > 180.0 {
        d -= 360.0;
    }
    d
}

fn dec_inc_to_vec(dec_deg: f64, inc_deg: f64, mag: f64) -> Vec3 {
    let dr = dec_deg.to_radians();
    let ir = inc_deg.to_radians();
    let ci = ir.cos();
    Vec3(mag * ci * dr.cos(), mag * ci * dr.sin(), mag * ir.sin())
}

fn vec_to_dec_inc(v: Vec3) -> (f64, f64, f64) {
    let mag = v.norm();
    if mag <= 1e-30 {
        return (0.0, 0.0, 0.0);
    }
    let u = v / mag;
    let dec = wrap_deg_360(u.1.atan2(u.0).to_degrees());
    let inc = u.2.clamp(-1.0, 1.0).asin().to_degrees();
    (dec, inc, mag)
}

/// Exact symmetric 3x3 Jacobi eigendecomposition sorted descending `λ1 >= λ2 >= λ3`.
fn jacobi_3x3_desc(mut a: [[f64; 3]; 3]) -> ([f64; 3], [Vec3; 3]) {
    let mut v = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for _ in 0..48 {
        let mut p = 0usize;
        let mut q = 1usize;
        let mut best = a[0][1].abs();
        for (i, j) in [(0, 2), (1, 2)] {
            if a[i][j].abs() > best {
                best = a[i][j].abs();
                p = i;
                q = j;
            }
        }
        if best <= 1e-15 {
            break;
        }
        let app = a[p][p];
        let aqq = a[q][q];
        let apq = a[p][q];
        let tau = (aqq - app) / (2.0 * apq);
        let t = if tau >= 0.0 {
            1.0 / (tau + (1.0 + tau * tau).sqrt())
        } else {
            -1.0 / (-tau + (1.0 + tau * tau).sqrt())
        };
        let c = 1.0 / (1.0 + t * t).sqrt();
        let s = t * c;

        a[p][p] = app - t * apq;
        a[q][q] = aqq + t * apq;
        a[p][q] = 0.0;
        a[q][p] = 0.0;
        let r = 3 - p - q;
        let arp = a[r][p];
        let arq = a[r][q];
        let np = c * arp - s * arq;
        let nq = s * arp + c * arq;
        a[r][p] = np;
        a[p][r] = np;
        a[r][q] = nq;
        a[q][r] = nq;
        for row in &mut v {
            let vp = row[p];
            let vq = row[q];
            row[p] = c * vp - s * vq;
            row[q] = s * vp + c * vq;
        }
    }
    let mut pairs = [
        (a[0][0], Vec3(v[0][0], v[1][0], v[2][0])),
        (a[1][1], Vec3(v[0][1], v[1][1], v[2][1])),
        (a[2][2], Vec3(v[0][2], v[1][2], v[2][2])),
    ];
    pairs.sort_by(|x, y| y.0.total_cmp(&x.0));
    (
        [pairs[0].0, pairs[1].0, pairs[2].0],
        [
            pairs[0].1 / pairs[0].1.norm().max(1e-18),
            pairs[1].1 / pairs[1].1.norm().max(1e-18),
            pairs[2].1 / pairs[2].1.norm().max(1e-18),
        ],
    )
}

#[derive(Clone)]
struct DemagStep {
    label: String,
    temp_c: Option<f64>,
    af_mt: Option<f64>,
    vec: Vec3,
    dec_deg: f64,
    inc_deg: f64,
    intensity: f64,
}

struct PcaFit {
    name: String,
    start_index: usize,
    end_index: usize,
    anchored: bool,
    dec_deg: f64,
    inc_deg: f64,
    mad_deg: f64,
    dang_deg: f64,
    eigenvalues: [f64; 3],
    center: Vec3,
    dir: Vec3,
    span: f64,
}

fn fit_kirschvink_pca(
    steps: &[DemagStep],
    start: usize,
    end: usize,
    anchored: bool,
    name: String,
) -> Result<PcaFit, String> {
    if start >= end || end >= steps.len() {
        return Err(format!(
            "Invalid PCA segment indices [{start}..={end}] for {} steps.",
            steps.len()
        ));
    }
    let slice = &steps[start..=end];
    let n = slice.len() as f64;
    let center = if anchored {
        Vec3(0.0, 0.0, 0.0)
    } else {
        let sum = slice.iter().fold(Vec3(0.0, 0.0, 0.0), |acc, s| acc + s.vec);
        sum / n
    };
    let mut h = [[0.0_f64; 3]; 3];
    for s in slice {
        let d = s.vec - center;
        let arr = [d.0, d.1, d.2];
        for i in 0..3 {
            for j in 0..3 {
                h[i][j] += arr[i] * arr[j];
            }
        }
    }
    let (evals, evecs) = jacobi_3x3_desc(h);
    let mut e1 = evecs[0];
    let orient_ref = if anchored {
        slice[0].vec
    } else {
        slice[0].vec - slice[slice.len() - 1].vec
    };
    if orient_ref.dot(e1) < 0.0 {
        e1 = e1 * -1.0;
    }
    let lam1 = evals[0].max(1e-30);
    let perp = (evals[1].max(0.0) + evals[2].max(0.0)).max(0.0);
    let mad_deg = (perp / lam1).sqrt().atan().to_degrees();
    let mean_vec = slice.iter().fold(Vec3(0.0, 0.0, 0.0), |acc, s| acc + s.vec) / n;
    let dang_deg = if anchored {
        0.0
    } else if mean_vec.norm() > 1e-18 {
        (mean_vec.dot(e1) / mean_vec.norm())
            .clamp(-1.0, 1.0)
            .acos()
            .to_degrees()
    } else {
        0.0
    };
    let (dec_deg, inc_deg, _) = vec_to_dec_inc(e1);
    let span = slice
        .iter()
        .map(|s| (s.vec - center).dot(e1))
        .fold(0.0_f64, |acc, v| acc.max(v.abs()))
        .max(1e-12);
    Ok(PcaFit {
        name,
        start_index: start,
        end_index: end,
        anchored,
        dec_deg,
        inc_deg,
        mad_deg,
        dang_deg,
        eigenvalues: evals,
        center,
        dir: e1,
        span,
    })
}

fn project_zijderveld(v: Vec3, ew_vertical: bool) -> (f64, f64, f64, f64) {
    // Standard Zijderveld convention:
    // Horizontal (closed circles): x = N (right) if N-S vertical, or E (right); let's use standard:
    // +x = North (or East if ew_vertical), +y_plot = West / -East for horizontal? Wait: standard W-E / N-S:
    // Closed circles (horizontal plane): (x_h, y_h) = (E, N) in compass X=East, Y=North,
    // OR standard Zijderveld (Tauxe): X = North (right), Y = West (up) for Horizontal AND Up (-Down, up) for Vertical!
    // Either way is orthogonal & self-consistent when clearly labeled on axes!
    // Let's use clear X = East, Y = North for horizontal when vertical is E-D; OR classic Zijderveld:
    // X = N (if !ew_vertical) / E (if ew_vertical);
    // Horizontal Y = E (+down / -up -> plot Y_down = E so N-E azimuths read intuitively: let's plot North UP on horizontal, Up UP on vertical? No, Zijderveld shares the horizontal axis!):
    // Shared X axis: if ew_vertical { E } else { N }.
    // Horizontal Y (up on SVG -> math y): -E (W up) when shared X = N, or N (up) when shared X = E!
    // Vertical Y (up on SVG -> math y): -D (Up is positive!).
    if ew_vertical {
        (v.1, v.0, v.1, -v.2)
    } else {
        (v.0, -v.1, v.0, -v.2)
    }
}

fn render_zijderveld_svg(steps: &[DemagStep], fits: &[PcaFit], ew_vertical: bool) -> String {
    let width = 520.0_f64;
    let height = 480.0_f64;
    let ml = 62.0_f64;
    let mr = 32.0_f64;
    let mt = 48.0_f64;
    let mb = 56.0_f64;
    let pw = width - ml - mr;
    let ph = height - mt - mb;

    let mut xs = vec![0.0_f64];
    let mut ys = vec![0.0_f64];
    for s in steps {
        let (hx, hy, vx, vy) = project_zijderveld(s.vec, ew_vertical);
        xs.extend([hx, vx]);
        ys.extend([hy, vy]);
    }
    let min_x = xs.iter().copied().fold(0.0_f64, f64::min);
    let max_x = xs.iter().copied().fold(0.0_f64, f64::max);
    let min_y = ys.iter().copied().fold(0.0_f64, f64::min);
    let max_y = ys.iter().copied().fold(0.0_f64, f64::max);
    let half_span = (max_x - min_x).max(max_y - min_y).max(1e-6) * 0.58;
    let cx = 0.5 * (min_x + max_x);
    let cy = 0.5 * (min_y + max_y);
    let scale = pw.min(ph) / (2.0 * half_span);
    let plot_cx = ml + 0.5 * pw;
    let plot_cy = mt + 0.5 * ph;
    let sx = |x: f64| plot_cx + (x - cx) * scale;
    let sy = |y: f64| plot_cy - (y - cy) * scale;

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
        "<text x=\"{ml}\" y=\"28\" font-size=\"14\" font-weight=\"bold\" fill=\"#1f2328\">Zijderveld Orthogonal Demagnetization &amp; Kirschvink PCA</text>"
    );
    let _ = writeln!(
        svg,
        "<rect x=\"{ml}\" y=\"{mt}\" width=\"{pw}\" height=\"{ph}\" fill=\"#fafafa\" stroke=\"#d0d7de\" stroke-width=\"1\"/>"
    );
    // Origin crosshairs
    let ox = sx(0.0);
    let oy = sy(0.0);
    let _ = writeln!(
        svg,
        "<line x1=\"{ml}\" y1=\"{oy:.2}\" x2=\"{}\" y2=\"{oy:.2}\" stroke=\"#57606a\" stroke-width=\"1.1\"/>",
        ml + pw
    );
    let _ = writeln!(
        svg,
        "<line x1=\"{ox:.2}\" y1=\"{mt}\" x2=\"{ox:.2}\" y2=\"{}\" stroke=\"#57606a\" stroke-width=\"1.1\"/>",
        mt + ph
    );

    // Paths
    let mut h_poly = String::new();
    let mut v_poly = String::new();
    for s in steps {
        let (hx, hy, vx, vy) = project_zijderveld(s.vec, ew_vertical);
        let _ = write!(h_poly, "{:.2},{:.2} ", sx(hx), sy(hy));
        let _ = write!(v_poly, "{:.2},{:.2} ", sx(vx), sy(vy));
    }
    let _ = writeln!(
        svg,
        "<polyline fill=\"none\" stroke=\"#116686\" stroke-width=\"1.6\" points=\"{}\"/>",
        h_poly.trim_end()
    );
    let _ = writeln!(
        svg,
        "<polyline fill=\"none\" stroke=\"#B34926\" stroke-width=\"1.6\" stroke-dasharray=\"5,3\" points=\"{}\"/>",
        v_poly.trim_end()
    );

    // PCA rays
    for fit in fits {
        let p0 = fit.center - fit.dir * fit.span;
        let p1 = fit.center + fit.dir * fit.span;
        let (hx0, hy0, vx0, vy0) = project_zijderveld(p0, ew_vertical);
        let (hx1, hy1, vx1, vy1) = project_zijderveld(p1, ew_vertical);
        let _ = writeln!(
            svg,
            "<line x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"#0f172a\" stroke-width=\"2.0\"/>",
            sx(hx0),
            sy(hy0),
            sx(hx1),
            sy(hy1)
        );
        let _ = writeln!(
            svg,
            "<line x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"#7f1d1d\" stroke-width=\"1.8\"/>",
            sx(vx0),
            sy(vy0),
            sx(vx1),
            sy(vy1)
        );
    }

    for (idx, s) in steps.iter().enumerate() {
        let (hx, hy, vx, vy) = project_zijderveld(s.vec, ew_vertical);
        let _ = writeln!(
            svg,
            "<circle cx=\"{:.2}\" cy=\"{:.2}\" r=\"3.6\" fill=\"#116686\" stroke=\"#ffffff\" stroke-width=\"0.9\"/>",
            sx(hx),
            sy(hy)
        );
        let _ = writeln!(
            svg,
            "<circle cx=\"{:.2}\" cy=\"{:.2}\" r=\"3.6\" fill=\"#ffffff\" stroke=\"#B34926\" stroke-width=\"1.6\"/>",
            sx(vx),
            sy(vy)
        );
        if idx == 0 || idx + 1 == steps.len() || idx % (steps.len() / 4).max(1) == 0 {
            let _ = writeln!(
                svg,
                "<text x=\"{:.2}\" y=\"{:.2}\" font-size=\"9.5\" fill=\"#24292f\">{}</text>",
                sx(hx) + 5.0,
                sy(hy) - 4.0,
                s.label
            );
        }
    }

    let (x_lbl, h_lbl) = if ew_vertical {
        ("East (+X)", "North (+Y horiz.) / Up (+Y vert.)")
    } else {
        ("North (+X)", "West (+Y horiz.) / Up (+Y vert.)")
    };
    let _ = writeln!(
        svg,
        "<text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-size=\"11\" fill=\"#1f2328\">{x_lbl}</text>",
        ml + 0.5 * pw,
        height - 14.0
    );
    let _ = writeln!(
        svg,
        "<text x=\"18\" y=\"{}\" transform=\"rotate(-90 18,{})\" text-anchor=\"middle\" font-size=\"11\" fill=\"#1f2328\">{h_lbl}</text>",
        mt + 0.5 * ph,
        mt + 0.5 * ph
    );
    // Legend
    let _ = writeln!(
        svg,
        "<circle cx=\"{}\" cy=\"{}\" r=\"4\" fill=\"#116686\"/><text x=\"{}\" y=\"{}\" font-size=\"10.5\" fill=\"#1f2328\">Horizontal (closed)</text>",
        ml + 12.0,
        height - 32.0,
        ml + 20.0,
        height - 28.0
    );
    let _ = writeln!(
        svg,
        "<circle cx=\"{}\" cy=\"{}\" r=\"4\" fill=\"#ffffff\" stroke=\"#B34926\" stroke-width=\"1.6\"/><text x=\"{}\" y=\"{}\" font-size=\"10.5\" fill=\"#1f2328\">Vertical (open)</text>",
        ml + 165.0,
        height - 32.0,
        ml + 173.0,
        height - 28.0
    );
    svg.push_str("</svg>\n");
    svg
}

pub(crate) fn run_demag(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "paleomagnetic demagnetization PCA",
        &["source", "steps", "vertical_plane", "fits"],
    )?;
    label(request, "source")?;
    let ew_vertical = match request.get("vertical_plane").and_then(Value::text) {
        None | Some("ns") => false,
        Some("ew") => true,
        Some(_) => return Err("Choose ns or ew for vertical_plane.".into()),
    };

    let raw_steps = list(field(request, "steps")?, "demag steps", 2, 500)?;
    let mut steps = Vec::with_capacity(raw_steps.len());
    for (idx, row) in raw_steps.iter().enumerate() {
        fields(
            row,
            "demag step",
            &[
                "step_label",
                "temperature_c",
                "af_mt",
                "declination_deg",
                "inclination_deg",
                "intensity",
                "ned",
            ],
        )?;
        let temp_c = row
            .get("temperature_c")
            .map(|_| bounded(row, "temperature_c", -273.0, 1200.0))
            .transpose()?;
        let af_mt = row
            .get("af_mt")
            .map(|_| bounded(row, "af_mt", 0.0, 1000.0))
            .transpose()?;
        let vec = if let Some(ned_val) = row.get("ned") {
            let comps = list(ned_val, "ned vector", 3, 3)?;
            Vec3(
                comps[0]
                    .number()
                    .filter(|v| v.is_finite())
                    .ok_or("Finite N component required.")?,
                comps[1]
                    .number()
                    .filter(|v| v.is_finite())
                    .ok_or("Finite E component required.")?,
                comps[2]
                    .number()
                    .filter(|v| v.is_finite())
                    .ok_or("Finite D component required.")?,
            )
        } else {
            let dec = bounded(row, "declination_deg", -360.0, 360.0)?;
            let inc = bounded(row, "inclination_deg", -90.0, 90.0)?;
            let mag = bounded(row, "intensity", 0.0, 1e12)?;
            dec_inc_to_vec(dec, inc, mag)
        };
        let (dec_deg, inc_deg, intensity) = vec_to_dec_inc(vec);
        let label_txt = if let Some(lbl) = row.get("step_label").and_then(Value::text) {
            lbl.to_string()
        } else if let Some(t) = temp_c {
            format!("{t:.0}°C")
        } else if let Some(a) = af_mt {
            format!("{a:.0}mT")
        } else {
            format!("#{}", idx + 1)
        };
        steps.push(DemagStep {
            label: label_txt,
            temp_c,
            af_mt,
            vec,
            dec_deg,
            inc_deg,
            intensity,
        });
    }

    let mut fits = Vec::new();
    if let Some(raw_fits) = request.get("fits") {
        for (idx, f) in list(raw_fits, "PCA fits", 1, 16)?.iter().enumerate() {
            fields(
                f,
                "PCA segment",
                &["name", "start_index", "end_index", "anchored"],
            )?;
            let name = f
                .get("name")
                .and_then(Value::text)
                .map_or_else(|| format!("Component-{}", idx + 1), str::to_owned);
            let s_idx = count(f, "start_index", 0, steps.len() - 2)?;
            let e_idx = count(f, "end_index", s_idx + 1, steps.len() - 1)?;
            let anchored = matches!(f.get("anchored"), Some(Value::Bool(true)));
            fits.push(fit_kirschvink_pca(&steps, s_idx, e_idx, anchored, name)?);
        }
    } else {
        fits.push(fit_kirschvink_pca(
            &steps,
            0,
            steps.len() - 1,
            false,
            "Unanchored".into(),
        )?);
        fits.push(fit_kirschvink_pca(
            &steps,
            0,
            steps.len() - 1,
            true,
            "Anchored".into(),
        )?);
    }

    let initial_mag = steps.first().map_or(1.0, |s| s.intensity).max(1e-30);
    let step_rows: Vec<Value> = steps
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let (hx, hy, vx, vy) = project_zijderveld(s.vec, ew_vertical);
            Value::object([
                ("index", (i as f64).into()),
                ("step_label", s.label.as_str().into()),
                ("temperature_c", s.temp_c.map_or(Value::Null, Value::from)),
                ("af_mt", s.af_mt.map_or(Value::Null, Value::from)),
                ("declination_deg", s.dec_deg.into()),
                ("inclination_deg", s.inc_deg.into()),
                ("intensity", s.intensity.into()),
                ("normalized_intensity", (s.intensity / initial_mag).into()),
                ("horizontal_x", hx.into()),
                ("horizontal_y", hy.into()),
                ("vertical_x", vx.into()),
                ("vertical_y", vy.into()),
            ])
        })
        .collect();

    let fit_rows: Vec<Value> = fits
        .iter()
        .map(|fit| {
            Value::object([
                ("name", fit.name.as_str().into()),
                ("start_index", (fit.start_index as f64).into()),
                ("end_index", (fit.end_index as f64).into()),
                ("anchored", Value::Bool(fit.anchored)),
                ("declination_deg", fit.dec_deg.into()),
                ("inclination_deg", fit.inc_deg.into()),
                ("mad_deg", fit.mad_deg.into()),
                ("dang_deg", fit.dang_deg.into()),
                (
                    "eigenvalues",
                    Value::Array(fit.eigenvalues.into_iter().map(Value::from).collect()),
                ),
            ])
        })
        .collect();

    let svg = render_zijderveld_svg(&steps, &fits, ew_vertical);
    Ok(receipt(
        DEMAG_FORMAT,
        request,
        Value::object([
            (
                "vertical_plane",
                if ew_vertical { "ew" } else { "ns" }.into(),
            ),
            ("step_count", (steps.len() as f64).into()),
            ("steps", Value::Array(step_rows)),
            ("pca_fits", Value::Array(fit_rows)),
            ("zijderveld_svg", svg.into()),
        ]),
    ))
}

#[derive(Clone)]
struct PaleoSample {
    u_geo: Vec3,
    bedding: Option<(f64, f64)>,
    polarity: Option<bool>, // true = normal, false = reversed
}

/// Tilts vector from geographic to stratigraphic coordinates using right-hand-rule strike & dip.
fn tilt_correct(u: Vec3, strike_deg: f64, dip_deg: f64, unfolding_fraction: f64) -> Vec3 {
    let sr = strike_deg.to_radians();
    let axis = Vec3(sr.cos(), sr.sin(), 0.0);
    let theta = -unfolding_fraction * dip_deg.to_radians();
    let (st, ct) = theta.sin_cos();
    let v = u * ct + axis.cross(u) * st + axis * (axis.dot(u) * (1.0 - ct));
    v / v.norm().max(1e-18)
}

#[derive(Clone)]
struct FisherStats {
    n: usize,
    mean_vec: Vec3,
    dec_deg: f64,
    inc_deg: f64,
    r: f64,
    k: f64,
    alpha95_deg: f64,
    asd63_deg: f64,
}

fn fisher_stats(vecs: &[Vec3]) -> Result<FisherStats, String> {
    let n = vecs.len();
    if n < 2 {
        return Err("At least 2 unit directions are required for Fisher statistics.".into());
    }
    let sum = vecs.iter().fold(Vec3(0.0, 0.0, 0.0), |a, &b| a + b);
    let r = sum.norm();
    if r <= 1e-12 {
        return Err("Fisher resultant length is too small (opposing or uniform vectors).".into());
    }
    let mean_vec = sum / r;
    let (dec_deg, inc_deg, _) = vec_to_dec_inc(mean_vec);
    let nf = n as f64;
    let diff = (nf - r).max(1e-12);
    let k = (nf - 1.0) / diff;
    let cos_a = (1.0 - ((nf - r) / r) * (20.0_f64.powf(1.0 / (nf - 1.0)) - 1.0)).clamp(-1.0, 1.0);
    let alpha95_deg = cos_a.acos().to_degrees();
    let asd63_deg = 81.0 / k.sqrt();
    Ok(FisherStats {
        n,
        mean_vec,
        dec_deg,
        inc_deg,
        r,
        k,
        alpha95_deg,
        asd63_deg,
    })
}

impl FisherStats {
    fn to_json(&self) -> Value {
        Value::object([
            ("n", (self.n as f64).into()),
            ("declination_deg", self.dec_deg.into()),
            ("inclination_deg", self.inc_deg.into()),
            ("resultant_r", self.r.into()),
            ("precision_k", self.k.into()),
            ("alpha95_deg", self.alpha95_deg.into()),
            ("asd63_deg", self.asd63_deg.into()),
        ])
    }
}

fn log_gamma_lanczos(z: f64) -> f64 {
    const COEFF: [f64; 9] = [
        0.999_999_999_999_809_9,
        676.520_368_121_885_1,
        -1_259.139_216_722_402_8,
        771.323_428_777_653_1,
        -176.615_029_162_140_6,
        12.507_343_278_686_905,
        -0.138_571_095_265_720_12,
        9.984_369_578_019_572e-6,
        1.505_632_735_149_311_6e-7,
    ];
    let z = z - 1.0;
    let mut x = COEFF[0];
    for (i, &c) in COEFF.iter().enumerate().skip(1) {
        x += c / (z + i as f64);
    }
    let t = z + 7.5;
    0.5 * (2.0 * PI).ln() + (z + 0.5) * ln(t) - t + ln(x)
}

fn betacf(a: f64, b: f64, x: f64) -> f64 {
    let fpmin = 1e-30;
    let qab = a + b;
    let qap = a + 1.0;
    let qam = a - 1.0;
    let mut c = 1.0;
    let mut d = 1.0 - qab * x / qap;
    if d.abs() < fpmin {
        d = fpmin;
    }
    d = 1.0 / d;
    let mut h = d;
    for m in 1..=200 {
        let mf = m as f64;
        let m2 = 2.0 * mf;
        let aa = mf * (b - mf) * x / ((qam + m2) * (a + m2));
        d = 1.0 + aa * d;
        if d.abs() < fpmin {
            d = fpmin;
        }
        c = 1.0 + aa / c;
        if c.abs() < fpmin {
            c = fpmin;
        }
        d = 1.0 / d;
        h *= d * c;
        let aa = -(a + mf) * (qab + mf) * x / ((a + m2) * (qap + m2));
        d = 1.0 + aa * d;
        if d.abs() < fpmin {
            d = fpmin;
        }
        c = 1.0 + aa / c;
        if c.abs() < fpmin {
            c = fpmin;
        }
        d = 1.0 / d;
        let del = d * c;
        h *= del;
        if (del - 1.0).abs() < 3e-13 {
            break;
        }
    }
    h
}

fn regularized_beta(a: f64, b: f64, x: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let bt = exp(
        log_gamma_lanczos(a + b) - log_gamma_lanczos(a) - log_gamma_lanczos(b)
            + a * ln(x)
            + b * ln_1p(-x),
    );
    if x < (a + 1.0) / (a + b + 2.0) {
        bt * betacf(a, b, x) / a
    } else {
        1.0 - bt * betacf(b, a, 1.0 - x) / b
    }
}

fn f_critical_95_equal_dof(n_directions: usize) -> f64 {
    // df1 = df2 = 2 * (N - 1) -> beta parameters a = b = N - 1.
    let a = (n_directions.saturating_sub(1)).max(1) as f64;
    let x = bisect(1e-6, 0.5, |xv| regularized_beta(a, a, xv) - 0.05);
    (1.0 - x) / x
}

fn max_orientation_eigenvalue(vecs: &[Vec3]) -> f64 {
    let n = vecs.len().max(1) as f64;
    let mut t = [[0.0_f64; 3]; 3];
    for v in vecs {
        let arr = [v.0, v.1, v.2];
        for i in 0..3 {
            for j in 0..3 {
                t[i][j] += arr[i] * arr[j] / n;
            }
        }
    }
    let (evals, _) = jacobi_3x3_desc(t);
    evals[0]
}

fn render_fold_test_svg(
    unfolding_pct: &[f64],
    tau1_orig: &[f64],
    boot_curves: &[Vec<f64>],
    ci_low: f64,
    ci_high: f64,
    classification: &str,
) -> String {
    let width = 600.0;
    let height = 380.0;
    let ml = 68.0;
    let mr = 28.0;
    let mt = 48.0;
    let mb = 54.0;
    let pw = width - ml - mr;
    let ph = height - mt - mb;
    let x_min = unfolding_pct.first().copied().unwrap_or(-20.0);
    let x_max = unfolding_pct.last().copied().unwrap_or(120.0);
    let mut y_min = tau1_orig.iter().copied().fold(f64::INFINITY, f64::min);
    let mut y_max = tau1_orig.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    for c in boot_curves {
        for &v in c {
            y_min = y_min.min(v);
            y_max = y_max.max(v);
        }
    }
    let pad = (y_max - y_min).max(0.05) * 0.1;
    let y0 = (y_min - pad).max(0.0);
    let y1 = (y_max + pad).min(1.02);
    let sx = |x: f64| ml + ((x - x_min) / (x_max - x_min).max(1e-6)) * pw;
    let sy = |y: f64| mt + ph - ((y - y0) / (y1 - y0).max(1e-6)) * ph;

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
        "<text x=\"{ml}\" y=\"28\" font-size=\"14\" font-weight=\"bold\" fill=\"#1f2328\">Tauxe Bootstrap Fold Test ({classification}, 95% CI {ci_low:.0}–{ci_high:.0}%)</text>"
    );
    let _ = writeln!(
        svg,
        "<rect x=\"{ml}\" y=\"{mt}\" width=\"{pw}\" height=\"{ph}\" fill=\"#fafafa\" stroke=\"#1f2328\" stroke-width=\"1.2\"/>"
    );
    // 95% CI band
    let bx0 = sx(ci_low.max(x_min));
    let bx1 = sx(ci_high.min(x_max));
    if bx1 > bx0 {
        let _ = writeln!(
            svg,
            "<rect x=\"{bx0:.2}\" y=\"{mt}\" width=\"{:.2}\" height=\"{ph}\" fill=\"#367356\" fill-opacity=\"0.16\"/>",
            bx1 - bx0
        );
    }
    // 0% and 100% guides
    for (u, lbl) in [(0.0, "0%"), (100.0, "100%")] {
        let gx = sx(u);
        let _ = writeln!(
            svg,
            "<line x1=\"{gx:.2}\" y1=\"{mt}\" x2=\"{gx:.2}\" y2=\"{}\" stroke=\"#94a3b8\" stroke-dasharray=\"4,3\" stroke-width=\"1\"/>",
            mt + ph
        );
        let _ = writeln!(
            svg,
            "<text x=\"{gx:.2}\" y=\"{}\" text-anchor=\"middle\" font-size=\"10\" fill=\"#57606a\">{lbl}</text>",
            mt + ph + 16.0
        );
    }
    // Bootstrap curves
    for curve in boot_curves {
        let mut poly = String::new();
        for (&x, &y) in unfolding_pct.iter().zip(curve) {
            let _ = write!(poly, "{:.2},{:.2} ", sx(x), sy(y));
        }
        let _ = writeln!(
            svg,
            "<polyline fill=\"none\" stroke=\"#93c5fd\" stroke-opacity=\"0.5\" stroke-width=\"1.1\" points=\"{}\"/>",
            poly.trim_end()
        );
    }
    // Main tau1 curve
    let mut main_poly = String::new();
    for (&x, &y) in unfolding_pct.iter().zip(tau1_orig) {
        let _ = write!(main_poly, "{:.2},{:.2} ", sx(x), sy(y));
    }
    let _ = writeln!(
        svg,
        "<polyline fill=\"none\" stroke=\"#116686\" stroke-width=\"2.6\" points=\"{}\"/>",
        main_poly.trim_end()
    );
    let _ = writeln!(
        svg,
        "<text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-size=\"12\" fill=\"#1f2328\">Percent Unfolding (%)</text>",
        ml + 0.5 * pw,
        height - 14.0
    );
    let _ = writeln!(
        svg,
        "<text x=\"20\" y=\"{}\" transform=\"rotate(-90 20,{})\" text-anchor=\"middle\" font-size=\"12\" fill=\"#1f2328\">Principal Eigenvalue tau_1</text>",
        mt + 0.5 * ph,
        mt + 0.5 * ph
    );
    svg.push_str("</svg>\n");
    svg
}

fn render_paleolat_svg(
    curve: &[(f64, f64)],
    obs_age: Option<f64>,
    obs_age_unc: Option<f64>,
    obs_plat: f64,
    obs_plat_err: f64,
) -> String {
    let width = 600.0;
    let height = 360.0;
    let ml = 68.0;
    let mr = 28.0;
    let mt = 46.0;
    let mb = 52.0;
    let pw = width - ml - mr;
    let ph = height - mt - mb;
    let age_max = curve
        .iter()
        .map(|(a, _)| *a)
        .chain(obs_age)
        .fold(10.0_f64, f64::max);
    let age_min = 0.0_f64;
    let sx = |a: f64| ml + ((a - age_min) / (age_max - age_min).max(1.0)) * pw;
    let sy = |lat: f64| mt + ph - ((lat + 90.0) / 180.0) * ph;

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
        "<text x=\"{ml}\" y=\"26\" font-size=\"14\" font-weight=\"bold\" fill=\"#1f2328\">Predicted APWP / EarthByte Paleolatitude vs. Observed Site</text>"
    );
    let _ = writeln!(
        svg,
        "<rect x=\"{ml}\" y=\"{mt}\" width=\"{pw}\" height=\"{ph}\" fill=\"#fafafa\" stroke=\"#1f2328\" stroke-width=\"1.2\"/>"
    );
    // Equator guide
    let eq_y = sy(0.0);
    let _ = writeln!(
        svg,
        "<line x1=\"{ml}\" y1=\"{eq_y:.1}\" x2=\"{}\" y2=\"{eq_y:.1}\" stroke=\"#94a3b8\" stroke-dasharray=\"4,4\" stroke-width=\"1\"/>",
        ml + pw
    );
    for lat in [-60.0, -30.0, 0.0, 30.0, 60.0] {
        let yy = sy(lat);
        let _ = writeln!(
            svg,
            "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\" font-size=\"10\" fill=\"#57606a\">{lat:.0}°</text>",
            ml - 6.0,
            yy + 3.0
        );
    }
    if curve.len() >= 2 {
        let mut poly = String::new();
        for &(a, p) in curve {
            let _ = write!(poly, "{:.2},{:.2} ", sx(a), sy(p));
        }
        let _ = writeln!(
            svg,
            "<polyline fill=\"none\" stroke=\"#116686\" stroke-width=\"2.4\" points=\"{}\"/>",
            poly.trim_end()
        );
    }
    if let Some(age) = obs_age {
        let cx = sx(age);
        let cy = sy(obs_plat);
        let y_hi = sy((obs_plat + obs_plat_err).min(90.0));
        let y_lo = sy((obs_plat - obs_plat_err).max(-90.0));
        let _ = writeln!(
            svg,
            "<line x1=\"{cx:.1}\" y1=\"{y_hi:.1}\" x2=\"{cx:.1}\" y2=\"{y_lo:.1}\" stroke=\"#B34926\" stroke-width=\"2\"/>"
        );
        if let Some(au) = obs_age_unc {
            let x_l = sx((age - au).max(0.0));
            let x_r = sx(age + au);
            let _ = writeln!(
                svg,
                "<line x1=\"{x_l:.1}\" y1=\"{cy:.1}\" x2=\"{x_r:.1}\" y2=\"{cy:.1}\" stroke=\"#B34926\" stroke-width=\"2\"/>"
            );
        }
        let _ = writeln!(
            svg,
            "<circle cx=\"{cx:.1}\" cy=\"{cy:.1}\" r=\"5\" fill=\"#B34926\" stroke=\"#ffffff\" stroke-width=\"1.2\"/>"
        );
    }
    let _ = writeln!(
        svg,
        "<text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-size=\"12\" fill=\"#1f2328\">Age (Ma)</text>",
        ml + 0.5 * pw,
        height - 14.0
    );
    let _ = writeln!(
        svg,
        "<text x=\"18\" y=\"{}\" transform=\"rotate(-90 18,{})\" text-anchor=\"middle\" font-size=\"12\" fill=\"#1f2328\">Paleolatitude (deg)</text>",
        mt + 0.5 * ph,
        mt + 0.5 * ph
    );
    svg.push_str("</svg>\n");
    svg
}

fn vgp_and_paleolat(
    site_lat_deg: f64,
    site_lon_deg: f64,
    dec_deg: f64,
    inc_deg: f64,
    alpha95_deg: f64,
) -> (f64, f64, f64, f64, f64, f64, f64) {
    let inc_r = inc_deg.to_radians();
    let dec_r = dec_deg.to_radians();
    let slat = site_lat_deg.to_radians();
    let plat_r = (0.5 * inc_r.tan()).atan();
    let p_r = 0.5 * PI - plat_r;
    let inc_hi = (inc_deg + alpha95_deg).clamp(-89.9, 89.9).to_radians();
    let inc_lo = (inc_deg - alpha95_deg).clamp(-89.9, 89.9).to_radians();
    let plat_hi = (0.5 * inc_hi.tan()).atan().to_degrees();
    let plat_lo = (0.5 * inc_lo.tan()).atan().to_degrees();
    let plat_err = 0.5 * (plat_hi - plat_lo).abs();

    let sin_lp = (slat.sin() * p_r.cos() + slat.cos() * p_r.sin() * dec_r.cos()).clamp(-1.0, 1.0);
    let lp_r = sin_lp.asin();
    let cos_lp = lp_r.cos();
    let lon_p_deg = if cos_lp.abs() < 1e-12 {
        0.0
    } else {
        let sin_beta = (p_r.sin() * dec_r.sin() / cos_lp).clamp(-1.0, 1.0);
        let beta = sin_beta.asin();
        if p_r.cos() >= slat.sin() * sin_lp {
            wrap_deg_180(site_lon_deg + beta.to_degrees())
        } else {
            wrap_deg_180(site_lon_deg + 180.0 - beta.to_degrees())
        }
    };
    let a95_r = alpha95_deg.to_radians();
    let dp_r = a95_r * (1.0 + 3.0 * p_r.cos() * p_r.cos()) * 0.5;
    let dm_r = if inc_r.cos().abs() > 1e-12 {
        a95_r * p_r.sin() / inc_r.cos()
    } else {
        dp_r
    };
    (
        plat_r.to_degrees(),
        plat_err,
        p_r.to_degrees(),
        lp_r.to_degrees(),
        lon_p_deg,
        dp_r.to_degrees(),
        dm_r.to_degrees(),
    )
}

fn expected_direction_from_pole(
    site_lat_deg: f64,
    site_lon_deg: f64,
    pole_lat_deg: f64,
    pole_lon_deg: f64,
) -> (f64, f64, f64) {
    let slat = site_lat_deg.to_radians();
    let slon = site_lon_deg.to_radians();
    let plat = pole_lat_deg.to_radians();
    let plon = pole_lon_deg.to_radians();
    let cos_p =
        (slat.sin() * plat.sin() + slat.cos() * plat.cos() * (plon - slon).cos()).clamp(-1.0, 1.0);
    let p = cos_p.acos();
    let paleolat = 90.0 - p.to_degrees();
    let inc = (2.0 * paleolat.to_radians().tan()).atan().to_degrees();
    let sin_p = p.sin();
    let dec = if sin_p.abs() < 1e-12 {
        0.0
    } else {
        let y = (plon - slon).sin() * plat.cos();
        let x = slat.cos() * plat.sin() - slat.sin() * plat.cos() * (plon - slon).cos();
        wrap_deg_360(y.atan2(x).to_degrees())
    };
    (dec, inc, paleolat)
}

fn find_earthbyte_pack<'a>(
    request: &Value,
    installed: &[&'a Pack],
) -> Result<Option<&'a Pack>, String> {
    if let Some(sel) = request.get("plate_model") {
        if let Value::Object(_) = sel {
            let id = sel
                .get("pack_id")
                .or_else(|| sel.get("id"))
                .and_then(Value::text)
                .ok_or("Provide pack_id or id in plate_model selector.")?;
            let found = installed
                .iter()
                .copied()
                .find(|pk| pk.id == id && pk.plate_model.is_some())
                .ok_or_else(|| format!("Installed EarthByte plate model pack {id} not found."))?;
            return Ok(Some(found));
        }
        if sel.text() == Some("auto") {
            let p = installed
                .iter()
                .copied()
                .find(|pk| pk.plate_model.is_some() && pk.body == Body::Earth);
            return Ok(p);
        }
    }
    if matches!(request.get("compare_plate_model"), Some(Value::Bool(true))) {
        let p = installed
            .iter()
            .copied()
            .find(|pk| pk.plate_model.is_some() && pk.body == Body::Earth);
        return Ok(p);
    }
    Ok(None)
}

pub(crate) fn needs_packs(request: &Value) -> bool {
    request.get("plate_model").is_some()
        || matches!(request.get("compare_plate_model"), Some(Value::Bool(true)))
}

pub(crate) fn run_directions(request: &Value, installed: &[&Pack]) -> Result<Value, String> {
    fields(
        request,
        "paleomagnetic directional analysis",
        &[
            "source",
            "directions",
            "site",
            "fold_test",
            "reversal_test",
            "plate_model",
            "compare_plate_model",
            "reference_apwp",
            "reference_paleolatitudes",
        ],
    )?;
    label(request, "source")?;
    let raw_dirs = list(field(request, "directions")?, "directions", 2, 1000)?;
    let mut samples = Vec::with_capacity(raw_dirs.len());
    for row in raw_dirs {
        fields(
            row,
            "paleomagnetic direction",
            &[
                "id",
                "declination_deg",
                "inclination_deg",
                "bedding_strike_deg",
                "bedding_dip_deg",
                "polarity",
            ],
        )?;
        let dec = bounded(row, "declination_deg", -360.0, 360.0)?;
        let inc = bounded(row, "inclination_deg", -90.0, 90.0)?;
        let bedding = match (row.get("bedding_strike_deg"), row.get("bedding_dip_deg")) {
            (None, None) => None,
            (Some(_), Some(_)) => Some((
                bounded(row, "bedding_strike_deg", -360.0, 360.0)?,
                bounded(row, "bedding_dip_deg", 0.0, 180.0)?,
            )),
            _ => {
                return Err("Provide both bedding_strike_deg and bedding_dip_deg together.".into());
            }
        };
        let polarity = match row.get("polarity").and_then(Value::text) {
            None => None,
            Some("normal") => Some(true),
            Some("reversed") => Some(false),
            Some(_) => return Err("Choose normal or reversed for polarity.".into()),
        };
        samples.push(PaleoSample {
            u_geo: dec_inc_to_vec(dec, inc, 1.0),
            bedding,
            polarity,
        });
    }

    let geo_vecs: Vec<Vec3> = samples.iter().map(|s| s.u_geo).collect();
    let has_all_bedding = samples.iter().all(|s| s.bedding.is_some());
    let strat_vecs: Option<Vec<Vec3>> = has_all_bedding.then(|| {
        samples
            .iter()
            .map(|s| {
                let (st, dp) = s.bedding.unwrap_or((0.0, 0.0));
                tilt_correct(s.u_geo, st, dp, 1.0)
            })
            .collect()
    });

    let fold_enabled = match request.get("fold_test") {
        None => has_all_bedding,
        Some(ft) => {
            fields(
                ft,
                "fold_test",
                &["enabled", "bootstrap_trials", "seed", "step_percent"],
            )?;
            matches!(ft.get("enabled"), None | Some(Value::Bool(true))) && has_all_bedding
        }
    };

    // Orient vectors onto unified polarity when evaluating geographic/stratigraphic Fisher & fold test
    // if explicit dual polarities exist.
    let unified_geo: Vec<Vec3> = samples
        .iter()
        .map(|s| match s.polarity {
            Some(false) => s.u_geo * -1.0,
            _ => s.u_geo,
        })
        .collect();
    let geo_fisher = fisher_stats(&unified_geo)?;
    let strat_fisher = strat_vecs
        .as_ref()
        .map(|sv| {
            let unified_strat: Vec<Vec3> = samples
                .iter()
                .zip(sv)
                .map(|(s, &v)| match s.polarity {
                    Some(false) => v * -1.0,
                    _ => v,
                })
                .collect();
            fisher_stats(&unified_strat)
        })
        .transpose()?;

    let mut fold_svg_opt: Option<String> = None;
    let fold_val = if fold_enabled {
        let trials = request
            .get("fold_test")
            .and_then(|ft| ft.get("bootstrap_trials").and_then(Value::u64))
            .map_or(500usize, |v| (v as usize).clamp(50, 2000));
        let seed = request
            .get("fold_test")
            .and_then(|ft| ft.get("seed").and_then(Value::u64))
            .unwrap_or(42);
        let step_pct = request
            .get("fold_test")
            .and_then(|ft| ft.get("step_percent").and_then(Value::number))
            .map_or(2.0, |v| v.clamp(1.0, 10.0));
        let mut grid_u = Vec::new();
        let mut u = -20.0_f64;
        while u <= 120.0 + 1e-9 {
            grid_u.push(u);
            u += step_pct;
        }
        let tau1_curve: Vec<f64> = grid_u
            .iter()
            .map(|&pct| {
                let frac = pct / 100.0;
                let vecs: Vec<Vec3> = samples
                    .iter()
                    .map(|s| {
                        let (st, dp) = s.bedding.unwrap_or((0.0, 0.0));
                        let v = tilt_correct(s.u_geo, st, dp, frac);
                        match s.polarity {
                            Some(false) => v * -1.0,
                            _ => v,
                        }
                    })
                    .collect();
                max_orientation_eigenvalue(&vecs)
            })
            .collect();
        let best_idx = tau1_curve
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map_or(0, |(i, _)| i);
        let optimal_u = grid_u[best_idx];

        let mut rng = SplitMix64(seed);
        let n_dir = samples.len();
        let mut boot_peaks = Vec::with_capacity(trials);
        let mut boot_curves_sample = Vec::new();
        // Precompute sample vectors at each grid unfolding % for fast bootstrap
        let unfolded_matrix: Vec<Vec<Vec3>> = grid_u
            .iter()
            .map(|&pct| {
                let frac = pct / 100.0;
                samples
                    .iter()
                    .map(|s| {
                        let (st, dp) = s.bedding.unwrap_or((0.0, 0.0));
                        let v = tilt_correct(s.u_geo, st, dp, frac);
                        match s.polarity {
                            Some(false) => v * -1.0,
                            _ => v,
                        }
                    })
                    .collect()
            })
            .collect();

        for b in 0..trials {
            let indices: Vec<usize> = (0..n_dir)
                .map(|_| (rng.next() % n_dir as u64) as usize)
                .collect();
            let mut best_tau = -1.0_f64;
            let mut best_u = optimal_u;
            let mut this_curve = Vec::with_capacity(grid_u.len());
            for (ui, &pct) in grid_u.iter().enumerate() {
                let row_vecs: Vec<Vec3> = indices
                    .iter()
                    .map(|&idx| unfolded_matrix[ui][idx])
                    .collect();
                let tau1 = max_orientation_eigenvalue(&row_vecs);
                if b < 25 {
                    this_curve.push(tau1);
                }
                if tau1 > best_tau {
                    best_tau = tau1;
                    best_u = pct;
                }
            }
            if b < 25 {
                boot_curves_sample.push(this_curve);
            }
            boot_peaks.push(best_u);
        }
        boot_peaks.sort_by(f64::total_cmp);
        let lo_idx = ((0.025 * (trials - 1) as f64).floor() as usize).min(trials - 1);
        let hi_idx = ((0.975 * (trials - 1) as f64).ceil() as usize).min(trials - 1);
        let ci_low = boot_peaks[lo_idx];
        let ci_high = boot_peaks[hi_idx];

        let tauxe_class = if ci_low > 0.0 && ci_high >= 85.0 && ci_low <= 105.0 && ci_high <= 125.0
        {
            "pre-folding"
        } else if ci_high < 100.0 && ci_low <= 15.0 && ci_high >= -5.0 && ci_low >= -25.0 {
            "post-folding"
        } else if ci_low > 5.0 && ci_high < 95.0 {
            "syn-folding"
        } else {
            "indeterminate"
        };

        let ks = strat_fisher.as_ref().map_or(geo_fisher.k, |sf| sf.k);
        let ratio = ks / geo_fisher.k.max(1e-12);
        let f_crit = f_critical_95_equal_dof(samples.len());
        let mcelhinny = if ratio > f_crit {
            "positive"
        } else if ratio < 1.0 / f_crit {
            "negative"
        } else {
            "indeterminate"
        };

        fold_svg_opt = Some(render_fold_test_svg(
            &grid_u,
            &tau1_curve,
            &boot_curves_sample,
            ci_low,
            ci_high,
            tauxe_class,
        ));

        let curve_json: Vec<Value> = grid_u
            .iter()
            .zip(&tau1_curve)
            .map(|(&u_pct, &t1)| {
                Value::object([("unfolding_percent", u_pct.into()), ("tau1", t1.into())])
            })
            .collect();
        Value::object([
            ("mcelhinny_k_ratio", ratio.into()),
            ("mcelhinny_f_critical_95", f_crit.into()),
            ("mcelhinny_result", mcelhinny.into()),
            ("tauxe_optimal_unfolding_percent", optimal_u.into()),
            ("tauxe_ci95_low_percent", ci_low.into()),
            ("tauxe_ci95_high_percent", ci_high.into()),
            ("tauxe_classification", tauxe_class.into()),
            ("unfolding_curve", Value::Array(curve_json)),
        ])
    } else {
        Value::Null
    };

    // Reversal test (McFadden & McElhinny 1990)
    let active_vecs: Vec<Vec3> = if let (Some(sv), Some(ft_res)) = (
        &strat_vecs,
        fold_val.get("tauxe_classification").and_then(Value::text),
    ) {
        if ft_res == "pre-folding" {
            sv.clone()
        } else {
            geo_vecs.clone()
        }
    } else if let Some(sv) = &strat_vecs {
        sv.clone()
    } else {
        geo_vecs.clone()
    };

    let reversal_enabled = !matches!(
        request.get("reversal_test").and_then(|r| r.get("enabled")),
        Some(Value::Bool(false))
    );
    let reversal_val = if reversal_enabled {
        let has_explicit = samples.iter().any(|s| s.polarity.is_some());
        let (norm, rev): (Vec<Vec3>, Vec<Vec3>) = if has_explicit {
            let mut n_v = Vec::new();
            let mut r_v = Vec::new();
            for (s, &v) in samples.iter().zip(&active_vecs) {
                match s.polarity {
                    Some(true) => n_v.push(v),
                    Some(false) => r_v.push(v * -1.0),
                    None => {}
                }
            }
            (n_v, r_v)
        } else {
            // Auto-detect dual polarities via sign along principal eigenvector when bimodal
            let mut t = [[0.0_f64; 3]; 3];
            for v in &active_vecs {
                let arr = [v.0, v.1, v.2];
                for i in 0..3 {
                    for j in 0..3 {
                        t[i][j] += arr[i] * arr[j];
                    }
                }
            }
            let (_, evecs) = jacobi_3x3_desc(t);
            let axis = evecs[0];
            let mut n_v = Vec::new();
            let mut r_v = Vec::new();
            for &v in &active_vecs {
                if v.dot(axis) >= 0.0 {
                    n_v.push(v);
                } else {
                    r_v.push(v * -1.0);
                }
            }
            (n_v, r_v)
        };
        if norm.len() >= 2 && rev.len() >= 2 {
            let fn_s = fisher_stats(&norm)?;
            let fr_s = fisher_stats(&rev)?;
            let gamma_obs = fn_s
                .mean_vec
                .dot(fr_s.mean_vec)
                .clamp(-1.0, 1.0)
                .acos()
                .to_degrees();
            let n_tot = (norm.len() + rev.len()) as f64;
            let r1 = fn_s.r;
            let r2 = fr_s.r;
            let r_min = r1 + r2 - (n_tot - r1 - r2) * (20.0_f64.powf(1.0 / (n_tot - 2.0)) - 1.0);
            let gamma_crit = if r_min <= (r1 - r2).abs() {
                180.0
            } else {
                ((r_min * r_min - r1 * r1 - r2 * r2) / (2.0 * r1 * r2))
                    .clamp(-1.0, 1.0)
                    .acos()
                    .to_degrees()
            };
            let class = if gamma_obs > gamma_crit {
                "negative"
            } else if gamma_crit <= 5.0 {
                "A"
            } else if gamma_crit <= 10.0 {
                "B"
            } else if gamma_crit <= 20.0 {
                "C"
            } else {
                "indeterminate"
            };
            Value::object([
                ("normal_n", (norm.len() as f64).into()),
                ("reversed_n", (rev.len() as f64).into()),
                ("gamma_observed_deg", gamma_obs.into()),
                ("gamma_critical_deg", gamma_crit.into()),
                ("classification", class.into()),
            ])
        } else {
            Value::Null
        }
    } else {
        Value::Null
    };

    // Preferred coordinate frame for VGP / Paleolatitude
    let (coord_frame, preferred) = if let (Some(sf), Some(ft)) = (
        &strat_fisher,
        fold_val.get("tauxe_classification").and_then(Value::text),
    ) {
        if ft == "post-folding" {
            ("geographic", geo_fisher.clone())
        } else {
            ("stratigraphic", sf.clone())
        }
    } else if let Some(sf) = &strat_fisher {
        ("stratigraphic", sf.clone())
    } else {
        ("geographic", geo_fisher.clone())
    };

    let mut paleolat_svg_opt: Option<String> = None;
    let site_vgp = if let Some(site_obj) = request.get("site") {
        fields(
            site_obj,
            "site metadata",
            &[
                "latitude_deg",
                "longitude_deg",
                "age_ma",
                "age_uncertainty_ma",
                "plate_id",
            ],
        )?;
        let slat = bounded(site_obj, "latitude_deg", -90.0, 90.0)?;
        let slon = bounded(site_obj, "longitude_deg", -180.0, 180.0)?;
        let obs_age = site_obj
            .get("age_ma")
            .map(|_| bounded(site_obj, "age_ma", 0.0, 4600.0))
            .transpose()?;
        let obs_age_unc = site_obj
            .get("age_uncertainty_ma")
            .map(|_| bounded(site_obj, "age_uncertainty_ma", 0.0, 1000.0))
            .transpose()?;
        let req_plate = site_obj
            .get("plate_id")
            .map(|_| count(site_obj, "plate_id", 0, u32::MAX as usize))
            .transpose()?
            .map(|v| v as u32);
        let (plat, plat_err, pcolat, vgp_lat, vgp_lon, dp, dm) = vgp_and_paleolat(
            slat,
            slon,
            preferred.dec_deg,
            preferred.inc_deg,
            preferred.alpha95_deg,
        );

        // APWP / EarthByte 3.0 overlay comparison
        let mut apwp_curve: Vec<(f64, f64)> = Vec::new();
        let mut overlay = Value::Null;
        if let Some(pack_ref) = find_earthbyte_pack(request, installed)? {
            let model = pack_ref.reconstruction_model()?;
            let plate = match req_plate {
                Some(p) => Some(p),
                None => model.present_plate(slat, slon)?.map(|(p, _)| p),
            };
            if let Some(plate_id) = plate {
                let target_age = obs_age.unwrap_or(0.0);
                let max_a = (target_age + 40.0).min(f64::from(*model.age_range().end()));
                let steps_n = 25usize;
                for s in 0..=steps_n {
                    let a = max_a * s as f64 / steps_n as f64;
                    if let Some((pl_lat, pl_lon)) = model.apwp_pole(plate_id, a) {
                        let (_, _, pred_p) =
                            expected_direction_from_pole(slat, slon, pl_lat, pl_lon);
                        apwp_curve.push((a, pred_p));
                    }
                }
                if let Some((pl_lat, pl_lon)) = model.apwp_pole(plate_id, target_age) {
                    let (d_pred, i_pred, p_pred) =
                        expected_direction_from_pole(slat, slon, pl_lat, pl_lon);
                    let rot_r = wrap_deg_180(preferred.dec_deg - d_pred);
                    let flat_f = i_pred - preferred.inc_deg;
                    overlay = Value::object([
                        ("source", "earthbyte-plate-model".into()),
                        ("plate_id", f64::from(plate_id).into()),
                        ("age_ma", target_age.into()),
                        ("apwp_pole_latitude_deg", pl_lat.into()),
                        ("apwp_pole_longitude_deg", pl_lon.into()),
                        ("expected_declination_deg", d_pred.into()),
                        ("expected_inclination_deg", i_pred.into()),
                        ("expected_paleolatitude_deg", p_pred.into()),
                        ("paleolatitude_residual_deg", (plat - p_pred).into()),
                        ("tectonic_rotation_r_deg", rot_r.into()),
                        ("inclination_flattening_f_deg", flat_f.into()),
                    ]);
                }
            }
        } else if let Some(ref_apwp) = request.get("reference_apwp") {
            let rows = list(ref_apwp, "reference_apwp", 1, 200)?;
            let mut parsed = Vec::new();
            for row in rows {
                fields(
                    row,
                    "reference APWP entry",
                    &["age_ma", "pole_lat_deg", "pole_lon_deg", "a95_deg"],
                )?;
                let age = bounded(row, "age_ma", 0.0, 4600.0)?;
                let pl_lat = bounded(row, "pole_lat_deg", -90.0, 90.0)?;
                let pl_lon = bounded(row, "pole_lon_deg", -180.0, 180.0)?;
                let (_, _, p_pred) = expected_direction_from_pole(slat, slon, pl_lat, pl_lon);
                apwp_curve.push((age, p_pred));
                parsed.push((age, pl_lat, pl_lon));
            }
            parsed.sort_by(|a, b| a.0.total_cmp(&b.0));
            apwp_curve.sort_by(|a, b| a.0.total_cmp(&b.0));
            let target_age = obs_age.unwrap_or(parsed[0].0);
            let nearest = parsed.iter().min_by(|a, b| {
                (a.0 - target_age)
                    .abs()
                    .total_cmp(&(b.0 - target_age).abs())
            });
            if let Some(&(ref_age, pl_lat, pl_lon)) = nearest {
                let (d_pred, i_pred, p_pred) =
                    expected_direction_from_pole(slat, slon, pl_lat, pl_lon);
                let rot_r = wrap_deg_180(preferred.dec_deg - d_pred);
                let flat_f = i_pred - preferred.inc_deg;
                overlay = Value::object([
                    ("source", "reference-apwp".into()),
                    ("age_ma", ref_age.into()),
                    ("apwp_pole_latitude_deg", pl_lat.into()),
                    ("apwp_pole_longitude_deg", pl_lon.into()),
                    ("expected_declination_deg", d_pred.into()),
                    ("expected_inclination_deg", i_pred.into()),
                    ("expected_paleolatitude_deg", p_pred.into()),
                    ("paleolatitude_residual_deg", (plat - p_pred).into()),
                    ("tectonic_rotation_r_deg", rot_r.into()),
                    ("inclination_flattening_f_deg", flat_f.into()),
                ]);
            }
        } else if let Some(ref_plats) = request.get("reference_paleolatitudes") {
            for row in list(ref_plats, "reference_paleolatitudes", 1, 200)? {
                fields(
                    row,
                    "reference paleolatitude",
                    &["age_ma", "paleolatitude_deg"],
                )?;
                apwp_curve.push((
                    bounded(row, "age_ma", 0.0, 4600.0)?,
                    bounded(row, "paleolatitude_deg", -90.0, 90.0)?,
                ));
            }
            apwp_curve.sort_by(|a, b| a.0.total_cmp(&b.0));
            let target_age = obs_age.unwrap_or(apwp_curve[0].0);
            if let Some(&(ref_age, p_pred)) = apwp_curve.iter().min_by(|a, b| {
                (a.0 - target_age)
                    .abs()
                    .total_cmp(&(b.0 - target_age).abs())
            }) {
                overlay = Value::object([
                    ("source", "reference-paleolatitude-curve".into()),
                    ("age_ma", ref_age.into()),
                    ("expected_paleolatitude_deg", p_pred.into()),
                    ("paleolatitude_residual_deg", (plat - p_pred).into()),
                ]);
            }
        }

        if !apwp_curve.is_empty() {
            paleolat_svg_opt = Some(render_paleolat_svg(
                &apwp_curve,
                obs_age,
                obs_age_unc,
                plat,
                plat_err,
            ));
        }

        let curve_json: Vec<Value> = apwp_curve
            .iter()
            .map(|&(a, p)| Value::object([("age_ma", a.into()), ("paleolatitude_deg", p.into())]))
            .collect();

        Value::object([
            ("coordinate_frame", coord_frame.into()),
            ("site_latitude_deg", slat.into()),
            ("site_longitude_deg", slon.into()),
            ("age_ma", obs_age.map_or(Value::Null, Value::from)),
            ("paleolatitude_deg", plat.into()),
            ("paleolatitude_ci95_halfwidth_deg", plat_err.into()),
            ("paleocolatitude_deg", pcolat.into()),
            ("vgp_latitude_deg", vgp_lat.into()),
            ("vgp_longitude_deg", vgp_lon.into()),
            ("vgp_dp_deg", dp.into()),
            ("vgp_dm_deg", dm.into()),
            ("apwp_overlay", overlay),
            ("predicted_paleolatitude_curve", Value::Array(curve_json)),
        ])
    } else {
        Value::Null
    };

    Ok(receipt(
        DIRECTION_FORMAT,
        request,
        Value::object([
            ("sample_count", (samples.len() as f64).into()),
            ("preferred_frame", coord_frame.into()),
            ("geographic_fisher", geo_fisher.to_json()),
            (
                "stratigraphic_fisher",
                strat_fisher
                    .as_ref()
                    .map_or(Value::Null, FisherStats::to_json),
            ),
            ("fold_test", fold_val),
            ("reversal_test", reversal_val),
            ("vgp_and_paleolatitude", site_vgp),
            (
                "fold_test_svg",
                fold_svg_opt.map_or(Value::Null, Value::from),
            ),
            (
                "paleolatitude_svg",
                paleolat_svg_opt.map_or(Value::Null, Value::from),
            ),
        ]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kirschvink_pca_recovers_exact_chrm_and_mad() {
        // Construct an exact two-component demagnetization path:
        // Steps 0..=2: Low-T overprint decaying along (Dec=10, Inc=60) + ChRM (Dec=135, Inc=-30)
        // Steps 3..=6: Pure ChRM decaying along (Dec=135, Inc=-30) with MAD = 0 (unanchored & anchored).
        let chrm = dec_inc_to_vec(135.0, -30.0, 1.0);
        let overprint = dec_inc_to_vec(10.0, 60.0, 1.0);
        let mut steps_json = Vec::new();
        for (i, &(c_m, o_m, t)) in [
            (10.0, 6.0, 100.0),
            (10.0, 3.0, 200.0),
            (10.0, 0.5, 300.0),
            (9.0, 0.0, 350.0),
            (6.0, 0.0, 450.0),
            (3.0, 0.0, 525.0),
            (1.0, 0.0, 580.0),
        ]
        .iter()
        .enumerate()
        {
            let v = chrm * c_m + overprint * o_m;
            steps_json.push(Value::object([
                ("step_label", format!("T{i}").into()),
                ("temperature_c", t.into()),
                (
                    "ned",
                    Value::Array(vec![v.0.into(), v.1.into(), v.2.into()]),
                ),
            ]));
        }
        let req = Value::object([
            (
                "source",
                "Synthetic Kirschvink (1980) two-component ChRM benchmark".into(),
            ),
            ("steps", Value::Array(steps_json)),
            (
                "fits",
                Value::Array(vec![
                    Value::object([
                        ("name", "ChRM-unanchored".into()),
                        ("start_index", 3.0.into()),
                        ("end_index", 6.0.into()),
                        ("anchored", Value::Bool(false)),
                    ]),
                    Value::object([
                        ("name", "ChRM-anchored".into()),
                        ("start_index", 3.0.into()),
                        ("end_index", 6.0.into()),
                        ("anchored", Value::Bool(true)),
                    ]),
                ]),
            ),
        ]);
        let rec = run_demag(&req).unwrap();
        let res = field(&rec, "result").unwrap();
        let fits = list(field(res, "pca_fits").unwrap(), "fits", 2, 2).unwrap();
        for f in fits {
            let dec = f.get("declination_deg").unwrap().number().unwrap();
            let inc = f.get("inclination_deg").unwrap().number().unwrap();
            let mad = f.get("mad_deg").unwrap().number().unwrap();
            assert!((dec - 135.0).abs() < 1e-6, "dec={dec}");
            assert!((inc - (-30.0)).abs() < 1e-6, "inc={inc}");
            assert!(mad < 1e-5, "mad={mad}");
        }
        let svg = field(res, "zijderveld_svg").unwrap().text().unwrap();
        assert!(svg.contains("<svg") && svg.contains("<polyline"));
    }

    #[test]
    fn fisher_statistics_and_vgp_match_butler_reference() {
        // Test symmetric cluster around Dec=30, Inc=45 at site (40N, 30E)
        let mut dirs = Vec::new();
        for &(dd, di) in [
            (26.0, 42.0),
            (34.0, 42.0),
            (26.0, 48.0),
            (34.0, 48.0),
            (30.0, 45.0),
            (28.0, 46.0),
            (32.0, 44.0),
        ]
        .iter()
        {
            dirs.push(Value::object([
                ("declination_deg", dd.into()),
                ("inclination_deg", di.into()),
            ]));
        }
        let req = Value::object([
            ("source", "Butler (1992) Fisher & VGP benchmark".into()),
            ("directions", Value::Array(dirs)),
            (
                "site",
                Value::object([
                    ("latitude_deg", 40.0.into()),
                    ("longitude_deg", 30.0.into()),
                    ("age_ma", 50.0.into()),
                ]),
            ),
        ]);
        let rec = run_directions(&req, &[]).unwrap();
        let res = field(&rec, "result").unwrap();
        let gf = field(res, "geographic_fisher").unwrap();
        let dec = gf.get("declination_deg").unwrap().number().unwrap();
        let inc = gf.get("inclination_deg").unwrap().number().unwrap();
        let k = gf.get("precision_k").unwrap().number().unwrap();
        let a95 = gf.get("alpha95_deg").unwrap().number().unwrap();
        assert!((dec - 30.0).abs() < 0.2, "dec={dec}");
        assert!((inc - 45.0).abs() < 0.2, "inc={inc}");
        assert!(k > 200.0 && a95 > 0.0 && a95 < 5.0, "k={k}, a95={a95}");

        // Paleolatitude = atan(0.5 * tan(45)) = 26.565 deg
        let vgp = field(res, "vgp_and_paleolatitude").unwrap();
        let plat = vgp.get("paleolatitude_deg").unwrap().number().unwrap();
        assert!((plat - 26.565).abs() < 0.3, "plat={plat}");
    }

    #[test]
    fn fold_test_distinguishes_pre_syn_and_post_folding() {
        // Generate folded limbs: limb A strikes 0 deg dipping 35 E; limb B strikes 180 deg dipping 35 W.
        // Reverse-tilt an assumed target paleomagnetic direction (Dec=20, Inc=40) from
        // a target unfolding fraction f_mag (1.0=pre, 0.5=syn, 0.0=post) back to geographic.
        let target_u = dec_inc_to_vec(20.0, 40.0, 1.0);
        let beds = [
            (0.0, 35.0, 0.4, -0.5),
            (0.0, 32.0, -0.5, 0.6),
            (2.0, 38.0, 0.3, 0.4),
            (358.0, 30.0, -0.4, -0.3),
            (180.0, 35.0, 0.5, -0.4),
            (180.0, 32.0, -0.3, 0.5),
            (182.0, 38.0, -0.4, -0.5),
            (178.0, 30.0, 0.3, 0.4),
        ];

        for (frac_mag, expected_class) in [
            (1.0, "pre-folding"),
            (0.5, "syn-folding"),
            (0.0, "post-folding"),
        ] {
            let dirs: Vec<Value> = beds
                .iter()
                .enumerate()
                .map(|(i, &(strike, dip, dn, di))| {
                    // Add tiny realistic dispersion around target direction
                    let (t_d, t_i, _) = vec_to_dec_inc(target_u);
                    let noisy = dec_inc_to_vec(t_d + dn, t_i + di, 1.0);
                    // Put into geographic coords by tilting +frac_mag * dip (reverse of unfolding)
                    let u_geo = tilt_correct(noisy, strike, dip, -frac_mag);
                    let (gd, gi, _) = vec_to_dec_inc(u_geo);
                    Value::object([
                        ("id", format!("F-{i}").into()),
                        ("declination_deg", gd.into()),
                        ("inclination_deg", gi.into()),
                        ("bedding_strike_deg", strike.into()),
                        ("bedding_dip_deg", dip.into()),
                    ])
                })
                .collect();
            let req = Value::object([
                (
                    "source",
                    format!("Synthetic {expected_class} fold test").into(),
                ),
                ("directions", Value::Array(dirs)),
                (
                    "fold_test",
                    Value::object([
                        ("enabled", Value::Bool(true)),
                        ("bootstrap_trials", 300.0.into()),
                        ("seed", 7.0.into()),
                    ]),
                ),
            ]);
            let rec = run_directions(&req, &[]).unwrap();
            let ft = field(field(&rec, "result").unwrap(), "fold_test").unwrap();
            let got = ft.get("tauxe_classification").unwrap().text().unwrap();
            assert_eq!(
                got,
                expected_class,
                "frac={frac_mag}: ci=[{}, {}], peak={}",
                ft.get("tauxe_ci95_low_percent").unwrap().number().unwrap(),
                ft.get("tauxe_ci95_high_percent").unwrap().number().unwrap(),
                ft.get("tauxe_optimal_unfolding_percent")
                    .unwrap()
                    .number()
                    .unwrap()
            );
            if frac_mag == 1.0 {
                assert_eq!(ft.get("mcelhinny_result").unwrap().text(), Some("positive"));
            }
        }
    }

    #[test]
    fn reversal_test_and_apwp_paleolatitude_overlay() {
        // 5 normal around (15, 42) + 5 reversed antipodal around (195, -42)
        let mut dirs = Vec::new();
        for &(dd, di, pol) in [
            (14.0, 41.0, "normal"),
            (16.0, 43.0, "normal"),
            (15.0, 42.0, "normal"),
            (14.5, 42.5, "normal"),
            (15.5, 41.5, "normal"),
            (194.0, -41.0, "reversed"),
            (196.0, -43.0, "reversed"),
            (195.0, -42.0, "reversed"),
            (194.5, -42.5, "reversed"),
            (195.5, -41.5, "reversed"),
        ]
        .iter()
        {
            dirs.push(Value::object([
                ("declination_deg", dd.into()),
                ("inclination_deg", di.into()),
                ("polarity", pol.into()),
            ]));
        }
        let req = Value::object([
            (
                "source",
                "Synthetic reversal test + APWP overlay benchmark".into(),
            ),
            ("directions", Value::Array(dirs)),
            (
                "site",
                Value::object([
                    ("latitude_deg", 38.0.into()),
                    ("longitude_deg", 28.0.into()),
                    ("age_ma", 40.0.into()),
                    ("age_uncertainty_ma", 2.0.into()),
                ]),
            ),
            (
                "reference_apwp",
                Value::Array(vec![
                    Value::object([
                        ("age_ma", 0.0.into()),
                        ("pole_lat_deg", 90.0.into()),
                        ("pole_lon_deg", 0.0.into()),
                    ]),
                    Value::object([
                        ("age_ma", 40.0.into()),
                        ("pole_lat_deg", 82.0.into()),
                        ("pole_lon_deg", 160.0.into()),
                    ]),
                    Value::object([
                        ("age_ma", 80.0.into()),
                        ("pole_lat_deg", 75.0.into()),
                        ("pole_lon_deg", 170.0.into()),
                    ]),
                ]),
            ),
        ]);
        let rec = run_directions(&req, &[]).unwrap();
        let res = field(&rec, "result").unwrap();
        let rev = field(res, "reversal_test").unwrap();
        assert_eq!(rev.get("classification").unwrap().text(), Some("A"));
        assert!(rev.get("gamma_observed_deg").unwrap().number().unwrap() < 1.0);

        let vgp = field(res, "vgp_and_paleolatitude").unwrap();
        let ov = field(vgp, "apwp_overlay").unwrap();
        assert_eq!(ov.get("source").unwrap().text(), Some("reference-apwp"));
        assert!(
            ov.get("tectonic_rotation_r_deg")
                .unwrap()
                .number()
                .unwrap()
                .is_finite()
        );
        assert!(
            ov.get("inclination_flattening_f_deg")
                .unwrap()
                .number()
                .unwrap()
                .is_finite()
        );
        let p_svg = field(res, "paleolatitude_svg").unwrap().text().unwrap();
        assert!(p_svg.contains("<svg") && p_svg.contains("<polyline"));
    }
}

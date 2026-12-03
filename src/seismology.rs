//! Earthquake catalog Gutenberg-Richter Mc/b-value analysis, moment tensor decomposition,
//! 1D layered crustal P/S travel times, Wadati Vp/Vs regression, and H-kappa receiver-function stacking.

use crate::experiment::{field, fields, label, list};
use crate::geometry::Vec3;
use crate::json::Value;
use crate::research::{bounded, count, receipt};
use std::fmt::Write as _;

pub(crate) const CATALOG_FORMAT: &str = "palikoi-seismic-catalog/1";
pub(crate) const MOMENT_TENSOR_FORMAT: &str = "palikoi-moment-tensor/1";
pub(crate) const CRUSTAL_FORMAT: &str = "palikoi-crustal-seismology/1";

fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

pub(crate) fn analyze_catalog(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "seismic catalog Gutenberg-Richter analysis",
        &[
            "source",
            "magnitudes",
            "bin_width",
            "mc_method",
            "mc_override",
            "gft_threshold_percent",
            "bootstrap_samples",
            "seed",
        ],
    )?;
    label(request, "source")?;
    let raw = list(
        field(request, "magnitudes")?,
        "catalog magnitudes",
        10,
        200_000,
    )?;
    let mut mags = Vec::with_capacity(raw.len());
    for item in raw {
        let m = item
            .number()
            .or_else(|| item.get("magnitude").and_then(Value::number))
            .ok_or("Each magnitude entry must be a number or object with 'magnitude'.")?;
        if !(-3.0..=10.5).contains(&m) || !m.is_finite() {
            return Err(format!("Magnitude {m} outside valid range [-3, 10.5]."));
        }
        mags.push(m);
    }

    let dm = request
        .get("bin_width")
        .map(|_| bounded(request, "bin_width", 0.05, 1.0))
        .transpose()?
        .unwrap_or(0.1);
    let mc_method = request
        .get("mc_method")
        .and_then(Value::text)
        .unwrap_or("maxc");
    if !matches!(mc_method, "maxc" | "gft") {
        return Err("mc_method must be 'maxc' or 'gft'.".into());
    }
    let gft_thresh = request
        .get("gft_threshold_percent")
        .map(|_| bounded(request, "gft_threshold_percent", 50.0, 99.9))
        .transpose()?
        .unwrap_or(90.0);
    let n_boot = request
        .get("bootstrap_samples")
        .map(|_| count(request, "bootstrap_samples", 0, 2000))
        .transpose()?
        .unwrap_or(200);
    let seed = request.get("seed").and_then(Value::u64).unwrap_or(42);

    let min_m = mags.iter().copied().fold(f64::INFINITY, f64::min);
    let max_m = mags.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let start_bin = (min_m / dm).round() * dm;
    let n_bins = (((max_m - start_bin) / dm).round() as isize).max(1) as usize + 1;
    let mut inc = vec![0usize; n_bins];
    for &m in &mags {
        let idx = ((m - start_bin) / dm).round() as isize;
        if idx >= 0 && (idx as usize) < n_bins {
            inc[idx as usize] += 1;
        }
    }
    let mut cum = vec![0usize; n_bins];
    let mut run = 0usize;
    for i in (0..n_bins).rev() {
        run += inc[i];
        cum[i] = run;
    }

    // MaxC (Wiemer & Wyss 2000): bin with maximum incremental count
    let mut maxc_idx = 0usize;
    for i in 1..n_bins {
        if inc[i] >= inc[maxc_idx] {
            maxc_idx = i;
        }
    }
    let mc_maxc = start_bin + maxc_idx as f64 * dm;

    // GFT (Wiemer & Wyss 2000): lowest Mc where R = 100 - sum|F_obs - F_syn| / sum|F_obs| * 100 >= threshold
    let mut mc_gft = mc_maxc;
    for i in 0..n_bins.saturating_sub(2) {
        let mc_try = start_bin + i as f64 * dm;
        let sub: Vec<f64> = mags
            .iter()
            .copied()
            .filter(|&m| m >= mc_try - 0.5 * dm)
            .collect();
        if sub.len() < 10 {
            continue;
        }
        let mean = sub.iter().sum::<f64>() / sub.len() as f64;
        let denom = mean - (mc_try - 0.5 * dm);
        if denom <= 1e-9 {
            continue;
        }
        let b_try = std::f64::consts::LOG10_E / denom;
        let a_try = (cum[i] as f64).log10() + b_try * mc_try;
        let mut num = 0.0;
        let mut den = 0.0;
        for (j, &c_obs) in cum.iter().enumerate().skip(i) {
            let m_j = start_bin + j as f64 * dm;
            let c_syn = 10.0_f64.powf(a_try - b_try * m_j);
            num += (c_obs as f64 - c_syn).abs();
            den += c_obs as f64;
        }
        if den > 0.0 {
            let fit_pct = 100.0 * (1.0 - num / den);
            if fit_pct >= gft_thresh {
                mc_gft = mc_try;
                break;
            }
        }
    }

    let mc = request
        .get("mc_override")
        .map(|_| bounded(request, "mc_override", -3.0, 10.0))
        .transpose()?
        .unwrap_or(if mc_method == "gft" { mc_gft } else { mc_maxc });

    let compute_ab = |subset: &[f64]| -> Result<(f64, f64, f64, usize), String> {
        let complete: Vec<f64> = subset
            .iter()
            .copied()
            .filter(|&m| m >= mc - 0.5 * dm + 1e-12)
            .collect();
        if complete.len() < 3 {
            return Err(format!(
                "Fewer than 3 events remain at or above completeness Mc={mc:.2}."
            ));
        }
        let n = complete.len() as f64;
        let mean_m = complete.iter().sum::<f64>() / n;
        let denom = mean_m - (mc - 0.5 * dm);
        if denom <= 1e-9 {
            return Err("Mean magnitude too close to Mc for Aki-Utsu b-value estimation.".into());
        }
        let b = std::f64::consts::LOG10_E / denom;
        let a = n.log10() + b * mc;
        // Shi & Bolt (1982) uncertainty
        let var_m = complete.iter().map(|&m| (m - mean_m).powi(2)).sum::<f64>() / (n * (n - 1.0));
        let sigma_b = std::f64::consts::LN_10 * b * b * var_m.sqrt();
        Ok((a, b, sigma_b, complete.len()))
    };

    let (a_val, b_val, sigma_b_sb, n_complete) = compute_ab(&mags)?;

    let mut boot_bs = Vec::with_capacity(n_boot);
    let mut rng = seed;
    let total_n = mags.len();
    for _ in 0..n_boot {
        let mut draw = Vec::with_capacity(total_n);
        for _ in 0..total_n {
            let idx = (splitmix64(&mut rng) as usize) % total_n;
            draw.push(mags[idx]);
        }
        if let Ok((_, b_draw, _, _)) = compute_ab(&draw) {
            boot_bs.push(b_draw);
        }
    }
    boot_bs.sort_by(f64::total_cmp);
    let boot_stats = if boot_bs.len() >= 2 {
        let nb = boot_bs.len() as f64;
        let bm = boot_bs.iter().sum::<f64>() / nb;
        let bsd = (boot_bs.iter().map(|&x| (x - bm).powi(2)).sum::<f64>() / (nb - 1.0)).sqrt();
        let lo95 = crate::uq::quantile(&boot_bs, 0.025);
        let hi95 = crate::uq::quantile(&boot_bs, 0.975);
        Value::object([
            ("samples", (boot_bs.len() as f64).into()),
            ("b_mean", bm.into()),
            ("b_1sigma", bsd.into()),
            ("ci95_low", lo95.into()),
            ("ci95_high", hi95.into()),
        ])
    } else {
        Value::Null
    };

    let mut fmd_bins = Vec::with_capacity(n_bins);
    let mut svg_pts = Vec::with_capacity(n_bins);
    for i in 0..n_bins {
        let mag = start_bin + i as f64 * dm;
        let pred = 10.0_f64.powf(a_val - b_val * mag);
        if cum[i] > 0 {
            svg_pts.push((mag, (cum[i] as f64).log10(), pred.log10()));
        }
        fmd_bins.push(Value::object([
            ("magnitude", mag.into()),
            ("incremental_count", (inc[i] as f64).into()),
            ("cumulative_count", (cum[i] as f64).into()),
            ("predicted_cumulative", pred.into()),
        ]));
    }

    let svg = fmd_svg(&svg_pts, mc, a_val, b_val, sigma_b_sb);

    Ok(receipt(
        CATALOG_FORMAT,
        request,
        Value::object([
            ("total_events", (mags.len() as f64).into()),
            ("complete_events", (n_complete as f64).into()),
            ("bin_width", dm.into()),
            ("mc_method", mc_method.into()),
            ("mc", mc.into()),
            ("mc_maxc", mc_maxc.into()),
            ("mc_gft", mc_gft.into()),
            ("a_value", a_val.into()),
            ("b_value", b_val.into()),
            ("b_sigma_shi_bolt", sigma_b_sb.into()),
            ("bootstrap", boot_stats),
            (
                "citation",
                "Aki (1965), Bull. Earthq. Res. Inst. 43, 237-239; Shi & Bolt (1982), BSSA 72, 1677-1687; Wiemer & Wyss (2000), BSSA 90, 859-869".into(),
            ),
            ("fmd_bins", Value::Array(fmd_bins)),
            ("fmd_svg", svg.into()),
        ]),
    ))
}

fn fmd_svg(pts: &[(f64, f64, f64)], mc: f64, a_val: f64, b_val: f64, sigma_b: f64) -> String {
    let (w, h, pad_l, pad_r, pad_t, pad_b) = (560.0, 380.0, 68.0, 24.0, 36.0, 52.0);
    let pw = w - pad_l - pad_r;
    let ph = h - pad_t - pad_b;
    let xmin = pts.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
    let xmax = pts.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
    let ymin = 0.0_f64;
    let ymax = pts.iter().map(|p| p.1.max(p.2)).fold(1.0_f64, f64::max) * 1.08;
    let span_x = (xmax - xmin).max(0.5);
    let sx = |m: f64| pad_l + (m - xmin) / span_x * pw;
    let sy = |lg: f64| pad_t + ph - ((lg - ymin) / (ymax - ymin)).clamp(0.0, 1.0) * ph;

    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\">\
         <rect width=\"{w}\" height=\"{h}\" fill=\"#ffffff\"/>\
         <text x=\"{:.1}\" y=\"22\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"13\" font-weight=\"bold\" fill=\"#1f2328\">Gutenberg-Richter FMD (Mc={mc:.2}, b={b_val:.2} +- {sigma_b:.2})</text>\
         <rect x=\"{pad_l}\" y=\"{pad_t}\" width=\"{pw}\" height=\"{ph}\" fill=\"#fafbfc\" stroke=\"#8c959f\" stroke-width=\"1.0\"/>",
        0.5 * w
    );
    let x_mc = sx(mc);
    let _ = write!(
        out,
        "<line x1=\"{x_mc:.2}\" y1=\"{pad_t}\" x2=\"{x_mc:.2}\" y2=\"{:.2}\" stroke=\"#367356\" stroke-width=\"1.5\" stroke-dasharray=\"4,3\"/>",
        pad_t + ph
    );

    let y_fit_lo = a_val - b_val * mc;
    let y_fit_hi = a_val - b_val * xmax;
    let _ = write!(
        out,
        "<line x1=\"{x_mc:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"#b34926\" stroke-width=\"2.2\"/>",
        sy(y_fit_lo),
        sx(xmax),
        sy(y_fit_hi),
    );
    for &(m, lg_n, _) in pts {
        let _ = write!(
            out,
            "<circle cx=\"{:.2}\" cy=\"{:.2}\" r=\"3.2\" fill=\"#0d5c75\"/>",
            sx(m),
            sy(lg_n)
        );
    }
    let _ = write!(
        out,
        "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"11\" fill=\"#2c3e50\">Magnitude (M)</text>\
         <text x=\"16\" y=\"{:.1}\" transform=\"rotate(-90 16 {:.1})\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"11\" fill=\"#2c3e50\">log10 N(>= M)</text></svg>",
        pad_l + 0.5 * pw,
        h - 12.0,
        pad_t + 0.5 * ph,
        pad_t + 0.5 * ph,
    );
    out
}

fn jacobi_3x3(mut a: [[f64; 3]; 3]) -> ([f64; 3], [Vec3; 3]) {
    let mut v = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for _ in 0..48 {
        let mut p = 0;
        let mut q = 1;
        let mut max_off = a[0][1].abs();
        for (i, j) in [(0, 2), (1, 2)] {
            if a[i][j].abs() > max_off {
                max_off = a[i][j].abs();
                p = i;
                q = j;
            }
        }
        if max_off <= 1e-15 {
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
        for r in [0usize, 1, 2] {
            if r != p && r != q {
                let arp = a[r][p];
                let arq = a[r][q];
                a[r][p] = c * arp - s * arq;
                a[p][r] = a[r][p];
                a[r][q] = s * arp + c * arq;
                a[q][r] = a[r][q];
            }
        }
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
    let unit_v = |u: Vec3| u / u.norm().max(1e-18);
    (
        [pairs[0].0, pairs[1].0, pairs[2].0],
        [unit_v(pairs[0].1), unit_v(pairs[1].1), unit_v(pairs[2].1)],
    )
}

fn ned_to_trend_plunge(v: Vec3) -> (f64, f64) {
    let w = if v.2 < 0.0 { Vec3(-v.0, -v.1, -v.2) } else { v };
    let trend = w.1.atan2(w.0).to_degrees().rem_euclid(360.0);
    let plunge = w.2.clamp(-1.0, 1.0).asin().to_degrees();
    (trend, plunge)
}

fn normal_slip_to_sdr(mut n: Vec3, mut s: Vec3) -> (f64, f64, f64) {
    // Upward normal has n_down = n.2 <= 0 in NED (North, East, Down)
    if n.2 > 0.0 {
        n = Vec3(-n.0, -n.1, -n.2);
        s = Vec3(-s.0, -s.1, -s.2);
    }
    let cos_dip = (-n.2).clamp(-1.0, 1.0);
    let dip = cos_dip.acos();
    let strike = if dip.sin() > 1e-10 {
        (-n.0).atan2(n.1).to_degrees().rem_euclid(360.0)
    } else {
        0.0
    };
    let sr = strike.to_radians();
    let k = Vec3(sr.cos(), sr.sin(), 0.0); // along strike
    let u_updip = Vec3(dip.cos() * sr.sin(), -dip.cos() * sr.cos(), -dip.sin());
    let rake = s.dot(u_updip).atan2(s.dot(k)).to_degrees();
    (strike, dip.to_degrees(), rake)
}

pub(crate) fn decompose_moment_tensor(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "moment tensor decomposition",
        &[
            "source",
            "convention",
            "m_rr",
            "m_tt",
            "m_pp",
            "m_rt",
            "m_rp",
            "m_tp",
            "m_nn",
            "m_ee",
            "m_dd",
            "m_ne",
            "m_nd",
            "m_ed",
        ],
    )?;
    label(request, "source")?;
    let conv = request
        .get("convention")
        .and_then(Value::text)
        .unwrap_or("use");
    let (mnn, mee, mdd, mne, mnd, med) = match conv {
        "use" => (
            bounded(request, "m_tt", -1e25, 1e25)?,
            bounded(request, "m_pp", -1e25, 1e25)?,
            bounded(request, "m_rr", -1e25, 1e25)?,
            -bounded(request, "m_tp", -1e25, 1e25)?,
            bounded(request, "m_rt", -1e25, 1e25)?,
            -bounded(request, "m_rp", -1e25, 1e25)?,
        ),
        "ned" => (
            bounded(request, "m_nn", -1e25, 1e25)?,
            bounded(request, "m_ee", -1e25, 1e25)?,
            bounded(request, "m_dd", -1e25, 1e25)?,
            bounded(request, "m_ne", -1e25, 1e25)?,
            bounded(request, "m_nd", -1e25, 1e25)?,
            bounded(request, "m_ed", -1e25, 1e25)?,
        ),
        _ => return Err("convention must be 'use' (r,theta,phi) or 'ned' (N,E,D).".into()),
    };

    let m = [[mnn, mne, mnd], [mne, mee, med], [mnd, med, mdd]];
    let (lams, [t_ax, b_ax, p_ax]) = jacobi_3x3(m);
    let m_iso = (lams[0] + lams[1] + lams[2]) / 3.0;
    let dev = [lams[0] - m_iso, lams[1] - m_iso, lams[2] - m_iso];
    // Vavrycuk (2015) decomposition: |ISO%| + |CLVD%| + DC% = 100%
    let m_dev_max = dev[0].abs().max(dev[2].abs());
    let norm = m_iso.abs() + m_dev_max;
    if norm <= 0.0 {
        return Err("Moment tensor is identically zero.".into());
    }
    let iso_pct = 100.0 * (m_iso / norm);
    let clvd_pct = if m_dev_max > 0.0 {
        // Middle deviatoric eigenvalue sign controls CLVD sign
        200.0 * (dev[1] / m_dev_max) * (1.0 - m_iso.abs() / norm)
    } else {
        0.0
    };
    let dc_pct = 100.0 - iso_pct.abs() - clvd_pct.abs();

    // Bowers & Hudson (1999) total scalar moment M0 = |m_iso| + m_dev_max
    let m0_nm = norm;
    let mw = (2.0 / 3.0) * (m0_nm.log10() - 9.1);

    // Ensure t_ax, p_ax form right-handed double-couple nodal planes
    let n1 = Vec3(
        (t_ax.0 + p_ax.0) * std::f64::consts::FRAC_1_SQRT_2,
        (t_ax.1 + p_ax.1) * std::f64::consts::FRAC_1_SQRT_2,
        (t_ax.2 + p_ax.2) * std::f64::consts::FRAC_1_SQRT_2,
    );
    let s1 = Vec3(
        (t_ax.0 - p_ax.0) * std::f64::consts::FRAC_1_SQRT_2,
        (t_ax.1 - p_ax.1) * std::f64::consts::FRAC_1_SQRT_2,
        (t_ax.2 - p_ax.2) * std::f64::consts::FRAC_1_SQRT_2,
    );
    let (str1, dip1, rake1) = normal_slip_to_sdr(n1, s1);
    let (str2, dip2, rake2) = normal_slip_to_sdr(s1, n1);

    let (t_tr, t_pl) = ned_to_trend_plunge(t_ax);
    let (b_tr, b_pl) = ned_to_trend_plunge(b_ax);
    let (p_tr, p_pl) = ned_to_trend_plunge(p_ax);

    let svg = beachball_svg(m, (t_tr, t_pl), (p_tr, p_pl), (str1, dip1), (str2, dip2));

    Ok(receipt(
        MOMENT_TENSOR_FORMAT,
        request,
        Value::object([
            ("convention", conv.into()),
            ("m0_nm", m0_nm.into()),
            ("mw", mw.into()),
            ("m_iso_nm", m_iso.into()),
            ("eigenvalues_nm", Value::Array(lams.into_iter().map(Value::from).collect())),
            (
                "deviatoric_eigenvalues_nm",
                Value::Array(dev.into_iter().map(Value::from).collect()),
            ),
            ("iso_percent", iso_pct.into()),
            ("clvd_percent", clvd_pct.into()),
            ("dc_percent", dc_pct.max(0.0).into()),
            (
                "t_axis_trend_plunge_deg",
                Value::Array(vec![t_tr.into(), t_pl.into()]),
            ),
            (
                "b_axis_trend_plunge_deg",
                Value::Array(vec![b_tr.into(), b_pl.into()]),
            ),
            (
                "p_axis_trend_plunge_deg",
                Value::Array(vec![p_tr.into(), p_pl.into()]),
            ),
            (
                "nodal_plane_1",
                Value::object([
                    ("strike_deg", str1.into()),
                    ("dip_deg", dip1.into()),
                    ("rake_deg", rake1.into()),
                ]),
            ),
            (
                "nodal_plane_2",
                Value::object([
                    ("strike_deg", str2.into()),
                    ("dip_deg", dip2.into()),
                    ("rake_deg", rake2.into()),
                ]),
            ),
            (
                "citation",
                "Vavrycuk (2015), J. Seismol. 19, 231-252; Bowers & Hudson (1999), BSSA 89, 1390-1394".into(),
            ),
            ("beachball_svg", svg.into()),
        ]),
    ))
}

fn beachball_svg(
    m: [[f64; 3]; 3],
    t_tp: (f64, f64),
    p_tp: (f64, f64),
    np1: (f64, f64),
    np2: (f64, f64),
) -> String {
    let (w, h, cx, cy, r_net) = (320.0, 320.0, 160.0, 160.0, 132.0);
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\">\
         <rect width=\"{w}\" height=\"{h}\" fill=\"#ffffff\"/>\
         <circle cx=\"{cx}\" cy=\"{cy}\" r=\"{r_net}\" fill=\"#ffffff\" stroke=\"#1f2328\" stroke-width=\"1.8\"/>"
    );

    // Shade compressional polarity r^T M r > 0 on Schmidt equal-area lower-hemisphere pixel tiles
    let n_grid = 44isize;
    let step = (2.0 * r_net) / (n_grid as f64);
    let cell = step + 0.6;
    for iy in 0..n_grid {
        let ny = 1.0 - (iy as f64 + 0.5) * 2.0 / (n_grid as f64); // North (+Y up in SVG)
        for ix in 0..n_grid {
            let ex = -1.0 + (ix as f64 + 0.5) * 2.0 / (n_grid as f64); // East (+X right in SVG)
            let rho2 = ex * ex + ny * ny;
            if rho2 > 1.0 {
                continue;
            }
            // Schmidt inverse: r_horizontal = rho * sqrt(2 - rho^2), r_down = 1 - rho^2
            let s = (2.0 - rho2).max(0.0).sqrt();
            let v = [ny * s, ex * s, 1.0 - rho2]; // [N, E, D]
            let rad = v[0] * (m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2])
                + v[1] * (m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2])
                + v[2] * (m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2]);
            if rad > 0.0 {
                let px = cx + ex * r_net - 0.5 * cell;
                let py = cy - ny * r_net - 0.5 * cell;
                let _ = write!(
                    out,
                    "<rect x=\"{px:.2}\" y=\"{py:.2}\" width=\"{cell:.2}\" height=\"{cell:.2}\" fill=\"#1d4f6e\" opacity=\"0.88\"/>"
                );
            }
        }
    }

    // Nodal great-circle arcs + rim
    for (strike, dip) in [np1, np2] {
        let sr = strike.to_radians();
        let dr = dip.to_radians();
        let mut path = String::new();
        for k in 0..=72 {
            let rake = (k as f64 / 72.0) * std::f64::consts::PI;
            let (rc, rs) = (rake.cos(), rake.sin());
            let vn = rc * sr.cos() + rs * dr.cos() * (-sr.sin());
            let ve = rc * sr.sin() + rs * dr.cos() * sr.cos();
            let vd = rs * dr.sin();
            let f = (1.0 / (1.0 + vd).max(1e-9)).sqrt();
            let px = cx + r_net * ve * f;
            let py = cy - r_net * vn * f;
            let cmd = if k == 0 { "M" } else { "L" };
            let _ = write!(path, " {cmd} {px:.2} {py:.2}");
        }
        let _ = write!(
            out,
            "<path d=\"{}\" fill=\"none\" stroke=\"#1f2328\" stroke-width=\"1.6\"/>",
            path.trim()
        );
    }

    let proj_tp = |tr: f64, pl: f64| {
        let az = tr.to_radians();
        let p = pl.to_radians();
        let r_sch = (2.0_f64.sqrt() * ((std::f64::consts::FRAC_PI_4 - 0.5 * p).sin())).min(1.0);
        (cx + r_net * r_sch * az.sin(), cy - r_net * r_sch * az.cos())
    };
    let (tx, ty) = proj_tp(t_tp.0, t_tp.1);
    let (px, py) = proj_tp(p_tp.0, p_tp.1);
    let _ = write!(
        out,
        "<circle cx=\"{cx}\" cy=\"{cy}\" r=\"{r_net}\" fill=\"none\" stroke=\"#1f2328\" stroke-width=\"2.0\"/>\
         <circle cx=\"{tx:.2}\" cy=\"{ty:.2}\" r=\"4.5\" fill=\"#ffffff\" stroke=\"#1f2328\" stroke-width=\"1.2\"/>\
         <text x=\"{tx:.2}\" y=\"{:.2}\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"8.5\" font-weight=\"bold\" fill=\"#1f2328\">T</text>\
         <circle cx=\"{px:.2}\" cy=\"{py:.2}\" r=\"4.5\" fill=\"#b34926\" stroke=\"#ffffff\" stroke-width=\"1.0\"/>\
         <text x=\"{px:.2}\" y=\"{:.2}\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"8.5\" font-weight=\"bold\" fill=\"#ffffff\">P</text></svg>",
        ty + 3.0,
        py + 3.0
    );
    out
}

#[derive(Clone, Copy)]
struct Layer {
    thickness_km: f64,
    vp_km_s: f64,
    vs_km_s: f64,
}

fn eval_direct_distance(layers: &[Layer], src_depth: f64, p: f64, use_p: bool) -> (f64, f64) {
    let mut z_top = 0.0;
    let mut x = 0.0;
    let mut t = 0.0;
    for l in layers {
        let v = if use_p { l.vp_km_s } else { l.vs_km_s };
        let z_bot = z_top + l.thickness_km;
        if z_top < src_depth {
            let dz = (src_depth - z_top).min(l.thickness_km);
            let eta = (1.0 / (v * v) - p * p).max(1e-18).sqrt();
            x += p * dz / eta;
            t += dz / (v * v * eta);
        }
        z_top = z_bot;
    }
    (x, t)
}

fn min_arrival_1d(
    layers: &[Layer],
    src_depth: f64,
    dist_km: f64,
    use_p: bool,
) -> (f64, f64, &'static str) {
    // 1. Direct wave from source depth up to surface via bisection on ray parameter p in [0, 1/v_max_above)
    let mut z_top = 0.0;
    let mut v_max = 0.0_f64;
    for l in layers {
        let v = if use_p { l.vp_km_s } else { l.vs_km_s };
        if z_top < src_depth {
            v_max = v_max.max(v);
        }
        z_top += l.thickness_km;
    }
    let (mut best_t, mut best_p, mut phase) = if dist_km <= 1e-6 || v_max <= 0.0 {
        let (_, t0) = eval_direct_distance(layers, src_depth, 0.0, use_p);
        (t0, 0.0, if use_p { "Pg" } else { "Sg" })
    } else {
        let p_hi = (1.0 / v_max) * (1.0 - 1e-10);
        let p_opt = bisect_direct_ray(0.0, p_hi, dist_km, layers, src_depth, use_p);
        let (_, t_dir) = eval_direct_distance(layers, src_depth, p_opt, use_p);
        (t_dir, p_opt, if use_p { "Pg" } else { "Sg" })
    };

    // 2. Critically refracted head waves along deeper interfaces
    let mut acc_z = 0.0;
    let total_v = |l: &Layer| if use_p { l.vp_km_s } else { l.vs_km_s };
    for idx in 0..layers.len().saturating_sub(1) {
        let interface_z = acc_z + layers[idx].thickness_km;
        acc_z = interface_z;
        if interface_z <= src_depth {
            continue;
        }
        let v_refr = total_v(&layers[idx + 1]);
        let p_c = 1.0 / v_refr;
        // Must have strictly faster layer beneath all overlying traversed layers
        let mut z_cur = 0.0;
        let mut valid = true;
        let mut x_crit = 0.0;
        let mut t_int = 0.0;
        for l in &layers[..=idx] {
            let v = total_v(l);
            if v >= v_refr {
                valid = false;
                break;
            }
            let z_end = z_cur + l.thickness_km;
            let down_len = (z_end - src_depth.max(z_cur)).max(0.0);
            let up_len = l.thickness_km;
            let eta = (1.0 / (v * v) - p_c * p_c).sqrt();
            x_crit += (down_len + up_len) * p_c / eta;
            t_int += (down_len + up_len) * eta;
            z_cur = z_end;
        }
        if valid && dist_km >= x_crit {
            let t_head = p_c * dist_km + t_int;
            if t_head < best_t {
                best_t = t_head;
                best_p = p_c;
                phase = if idx + 1 == layers.len() - 1 {
                    if use_p { "Pn" } else { "Sn" }
                } else if use_p {
                    "P*"
                } else {
                    "S*"
                };
            }
        }
    }
    (best_t, best_p, phase)
}

pub(crate) fn analyze_crustal(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "crustal seismology analysis",
        &["source", "travel_times", "wadati", "hk_stack"],
    )?;
    label(request, "source")?;

    let travel_res = if let Some(tt) = request.get("travel_times") {
        fields(
            tt,
            "1D travel-time model",
            &["layers", "source_depth_km", "distances_km"],
        )?;
        let raw_layers = list(field(tt, "layers")?, "crustal velocity layers", 1, 64)?;
        let mut layers = Vec::with_capacity(raw_layers.len());
        let mut total_depth = 0.0;
        for (i, row) in raw_layers.iter().enumerate() {
            fields(
                row,
                "velocity layer",
                &["thickness_km", "vp_km_s", "vs_km_s"],
            )?;
            let thick = if i + 1 == raw_layers.len() {
                row.get("thickness_km")
                    .and_then(Value::number)
                    .unwrap_or(1000.0)
            } else {
                bounded(row, "thickness_km", 0.05, 500.0)?
            };
            let vp = bounded(row, "vp_km_s", 0.3, 15.0)?;
            let vs = bounded(row, "vs_km_s", 0.1, vp - 1e-6)?;
            total_depth += thick;
            layers.push(Layer {
                thickness_km: thick,
                vp_km_s: vp,
                vs_km_s: vs,
            });
        }
        let src_depth = bounded(tt, "source_depth_km", 0.0, total_depth.min(600.0))?;
        let dists = list(field(tt, "distances_km")?, "epicentral distances", 1, 1000)?;
        let mut rows = Vec::with_capacity(dists.len());
        for d_val in dists {
            let d = d_val
                .number()
                .filter(|x| (0.0..=5000.0).contains(x))
                .ok_or("Distances must lie in [0, 5000] km.")?;
            let (tp, pp, p_phase) = min_arrival_1d(&layers, src_depth, d, true);
            let (ts, ps, s_phase) = min_arrival_1d(&layers, src_depth, d, false);
            rows.push(Value::object([
                ("distance_km", d.into()),
                ("tp_s", tp.into()),
                ("ts_s", ts.into()),
                ("ts_minus_tp_s", (ts - tp).into()),
                ("p_phase", p_phase.into()),
                ("s_phase", s_phase.into()),
                ("p_ray_param_s_km", pp.into()),
                ("s_ray_param_s_km", ps.into()),
            ]));
        }
        Some(Value::Array(rows))
    } else {
        None
    };

    let wadati_res = if let Some(w_arr) = request.get("wadati") {
        let rows = list(w_arr, "Wadati arrivals", 2, 5000)?;
        let mut pairs = Vec::with_capacity(rows.len());
        let mut names = Vec::with_capacity(rows.len());
        for (i, row) in rows.iter().enumerate() {
            fields(row, "Wadati arrival", &["station", "tp_s", "ts_s"])?;
            let st = row
                .get("station")
                .and_then(Value::text)
                .map(str::to_owned)
                .unwrap_or_else(|| format!("ST{}", i + 1));
            let tp = bounded(row, "tp_s", 0.0, 1e6)?;
            let ts = bounded(row, "ts_s", tp + 1e-6, 1e6)?;
            pairs.push((tp, ts - tp));
            names.push(st);
        }
        let n = pairs.len() as f64;
        let mx = pairs.iter().map(|p| p.0).sum::<f64>() / n;
        let my = pairs.iter().map(|p| p.1).sum::<f64>() / n;
        let sxx = pairs.iter().map(|p| (p.0 - mx).powi(2)).sum::<f64>();
        let sxy = pairs.iter().map(|p| (p.0 - mx) * (p.1 - my)).sum::<f64>();
        let syy = pairs.iter().map(|p| (p.1 - my).powi(2)).sum::<f64>();
        if sxx <= 1e-12 {
            return Err("Wadati stations require distinct P arrival times.".into());
        }
        let slope = sxy / sxx; // Vp/Vs - 1
        let intercept = my - slope * mx;
        let vp_vs = 1.0 + slope;
        let nu = (vp_vs * vp_vs - 2.0) / (2.0 * (vp_vs * vp_vs - 1.0));
        let origin_s = if slope.abs() > 1e-12 {
            -intercept / slope
        } else {
            0.0
        };
        let ss_res: f64 = pairs
            .iter()
            .map(|(x, y)| (y - (intercept + slope * x)).powi(2))
            .sum();
        let sigma_slope = if pairs.len() > 2 {
            ((ss_res / (pairs.len() - 2) as f64) / sxx).sqrt()
        } else {
            0.0
        };
        let r2 = if syy > 0.0 { 1.0 - ss_res / syy } else { 1.0 };
        let res_rows: Vec<Value> = pairs
            .iter()
            .zip(names)
            .map(|((x, y), st)| {
                Value::object([
                    ("station", st.into()),
                    ("tp_s", (*x).into()),
                    ("ts_minus_tp_s", (*y).into()),
                    ("residual_s", (y - (intercept + slope * x)).into()),
                ])
            })
            .collect();
        Some(Value::object([
            ("vp_vs", vp_vs.into()),
            ("vp_vs_1sigma", sigma_slope.into()),
            ("poisson_ratio", nu.into()),
            ("origin_time_s", origin_s.into()),
            ("r_squared", r2.into()),
            ("stations", Value::Array(res_rows)),
        ]))
    } else {
        None
    };

    let hk_res = if let Some(hk) = request.get("hk_stack") {
        Some(run_hk_stack(hk)?)
    } else {
        None
    };

    if travel_res.is_none() && wadati_res.is_none() && hk_res.is_none() {
        return Err("Provide at least one of travel_times, wadati, or hk_stack.".into());
    }

    let mut out = Vec::new();
    if let Some(v) = travel_res {
        out.push(("travel_times", v));
    }
    if let Some(v) = wadati_res {
        out.push(("wadati", v));
    }
    if let Some(v) = hk_res {
        out.push(("hk_stack", v));
    }
    Ok(receipt(CRUSTAL_FORMAT, request, Value::object(out)))
}

fn run_hk_stack(hk: &Value) -> Result<Value, String> {
    fields(
        hk,
        "Zhu-Kanamori H-kappa receiver-function stack",
        &[
            "vp_km_s",
            "weights",
            "h_min_km",
            "h_max_km",
            "h_steps",
            "kappa_min",
            "kappa_max",
            "kappa_steps",
            "traces",
        ],
    )?;
    let vp = bounded(hk, "vp_km_s", 4.0, 9.0)?;
    let weights = if let Some(w_arr) = hk.get("weights") {
        let slice = list(w_arr, "H-kappa phase weights", 3, 3)?;
        [
            slice[0].number().ok_or("Invalid weight.")?,
            slice[1].number().ok_or("Invalid weight.")?,
            slice[2].number().ok_or("Invalid weight.")?,
        ]
    } else {
        [0.7, 0.2, 0.1]
    };
    let h_min = bounded(hk, "h_min_km", 5.0, 90.0)?;
    let h_max = bounded(hk, "h_max_km", h_min + 0.5, 100.0)?;
    let h_steps = count(hk, "h_steps", 5, 201)?;
    let k_min = bounded(hk, "kappa_min", 1.45, 2.2)?;
    let k_max = bounded(hk, "kappa_max", k_min + 0.02, 2.5)?;
    let k_steps = count(hk, "kappa_steps", 5, 201)?;

    let raw_traces = list(field(hk, "traces")?, "receiver-function traces", 1, 500)?;
    struct RfTrace {
        p: f64,
        dt: f64,
        t0: f64,
        amps: Vec<f64>,
    }
    let mut traces = Vec::with_capacity(raw_traces.len());
    for row in raw_traces {
        fields(
            row,
            "receiver function trace",
            &["ray_param_s_km", "dt_s", "t0_s", "amplitudes"],
        )?;
        let p = bounded(row, "ray_param_s_km", 0.0, 0.20)?;
        let dt = bounded(row, "dt_s", 1e-4, 2.0)?;
        let t0 = row.get("t0_s").and_then(Value::number).unwrap_or(0.0);
        let amps: Vec<f64> = list(field(row, "amplitudes")?, "RF amplitudes", 10, 50_000)?
            .iter()
            .map(|v| {
                v.number()
                    .ok_or_else(|| "RF amplitudes must be numeric.".to_owned())
            })
            .collect::<Result<_, _>>()?;
        traces.push(RfTrace { p, dt, t0, amps });
    }

    let sample_interp = |tr: &RfTrace, t: f64| -> f64 {
        let pos = (t - tr.t0) / tr.dt;
        if pos < 0.0 || pos >= (tr.amps.len() - 1) as f64 {
            return 0.0;
        }
        let i = pos.floor() as usize;
        let f = pos - i as f64;
        (1.0 - f) * tr.amps[i] + f * tr.amps[i + 1]
    };

    let mut grid = vec![vec![0.0_f64; k_steps]; h_steps];
    let mut best_val = f64::NEG_INFINITY;
    let mut best_ih = 0usize;
    let mut best_ik = 0usize;
    for (ih, row) in grid.iter_mut().enumerate() {
        let h_km = h_min + (h_max - h_min) * (ih as f64 / (h_steps - 1) as f64);
        for (ik, cell) in row.iter_mut().enumerate() {
            let kap = k_min + (k_max - k_min) * (ik as f64 / (k_steps - 1) as f64);
            let vs = vp / kap;
            let mut sum = 0.0;
            for tr in &traces {
                let eta_p = (1.0 / (vp * vp) - tr.p * tr.p).max(1e-9).sqrt();
                let eta_s = (1.0 / (vs * vs) - tr.p * tr.p).max(1e-9).sqrt();
                let t1 = h_km * (eta_s - eta_p);
                let t2 = h_km * (eta_s + eta_p);
                let t3 = 2.0 * h_km * eta_s;
                sum += weights[0] * sample_interp(tr, t1) + weights[1] * sample_interp(tr, t2)
                    - weights[2] * sample_interp(tr, t3);
            }
            let s = sum / traces.len() as f64;
            *cell = s;
            if s > best_val {
                best_val = s;
                best_ih = ih;
                best_ik = ik;
            }
        }
    }

    let dh = (h_max - h_min) / (h_steps - 1) as f64;
    let dk = (k_max - k_min) / (k_steps - 1) as f64;
    let best_h = h_min + best_ih as f64 * dh;
    let best_k = k_min + best_ik as f64 * dk;
    let nu = (best_k * best_k - 2.0) / (2.0 * (best_k * best_k - 1.0));

    // Curvature uncertainty estimate (Zhu & Kanamori 2000 Eq. 5-6)
    let h_sig = if best_ih > 0 && best_ih + 1 < h_steps {
        let d2 =
            (grid[best_ih + 1][best_ik] - 2.0 * best_val + grid[best_ih - 1][best_ik]) / (dh * dh);
        if d2 < -1e-9 {
            (-2.0 * best_val.abs() / (traces.len() as f64 * d2))
                .max(0.0)
                .sqrt()
        } else {
            dh
        }
    } else {
        dh
    };
    let k_sig = if best_ik > 0 && best_ik + 1 < k_steps {
        let d2 =
            (grid[best_ih][best_ik + 1] - 2.0 * best_val + grid[best_ih][best_ik - 1]) / (dk * dk);
        if d2 < -1e-9 {
            (-2.0 * best_val.abs() / (traces.len() as f64 * d2))
                .max(0.0)
                .sqrt()
        } else {
            dk
        }
    } else {
        dk
    };

    let svg = hk_svg(&grid, (h_min, h_max, k_min, k_max), best_h, best_k);
    Ok(Value::object([
        ("h_km", best_h.into()),
        ("kappa", best_k.into()),
        ("poisson_ratio", nu.into()),
        ("max_stack", best_val.into()),
        ("h_1sigma_km", h_sig.into()),
        ("kappa_1sigma", k_sig.into()),
        (
            "citation",
            "Zhu & Kanamori (2000), J. Geophys. Res. 105, 2969-2980".into(),
        ),
        ("hk_svg", svg.into()),
    ]))
}

fn hk_svg(grid: &[Vec<f64>], bounds: (f64, f64, f64, f64), best_h: f64, best_k: f64) -> String {
    let (h_min, h_max, k_min, k_max) = bounds;
    let (w, h, pad_l, pad_r, pad_t, pad_b) = (560.0, 380.0, 68.0, 24.0, 36.0, 52.0);
    let pw = w - pad_l - pad_r;
    let ph = h - pad_t - pad_b;
    let nh = grid.len();
    let nk = grid.first().map_or(0, Vec::len);
    let vmin = grid.iter().flatten().copied().fold(f64::INFINITY, f64::min);
    let vmax = grid
        .iter()
        .flatten()
        .copied()
        .fold(f64::NEG_INFINITY, f64::max);
    let span = (vmax - vmin).max(1e-12);

    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\">\
         <rect width=\"{w}\" height=\"{h}\" fill=\"#ffffff\"/>\
         <text x=\"{:.1}\" y=\"22\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"13\" font-weight=\"bold\" fill=\"#1f2328\">H-kappa Receiver Function Stack (H={best_h:.1} km, k={best_k:.3})</text>",
        0.5 * w
    );
    let cw = pw / nk as f64;
    let ch = ph / nh as f64;
    for (ih, row) in grid.iter().enumerate() {
        let py = pad_t + ph - (ih as f64 + 1.0) * ch;
        for (ik, &val) in row.iter().enumerate() {
            let t = ((val - vmin) / span).clamp(0.0, 1.0);
            let r = (240.0 - 210.0 * t).round() as u8;
            let g = (245.0 - 140.0 * t).round() as u8;
            let b = (250.0 - 65.0 * t).round() as u8;
            let px = pad_l + ik as f64 * cw;
            let _ = write!(
                out,
                "<rect x=\"{px:.2}\" y=\"{py:.2}\" width=\"{:.2}\" height=\"{:.2}\" fill=\"rgb({r},{g},{b})\"/>",
                cw + 0.4,
                ch + 0.4
            );
        }
    }
    let sx = pad_l + (best_k - k_min) / (k_max - k_min) * pw;
    let sy = pad_t + ph - (best_h - h_min) / (h_max - h_min) * ph;
    let _ = write!(
        out,
        "<rect x=\"{pad_l}\" y=\"{pad_t}\" width=\"{pw}\" height=\"{ph}\" fill=\"none\" stroke=\"#2c3e50\" stroke-width=\"1.2\"/>\
         <circle cx=\"{sx:.2}\" cy=\"{sy:.2}\" r=\"6.0\" fill=\"none\" stroke=\"#d62828\" stroke-width=\"2.0\"/>\
         <text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"11\" fill=\"#2c3e50\">Vp / Vs (kappa)</text>\
         <text x=\"16\" y=\"{:.1}\" transform=\"rotate(-90 16 {:.1})\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"11\" fill=\"#2c3e50\">Moho Depth H (km)</text></svg>",
        pad_l + 0.5 * pw,
        h - 12.0,
        pad_t + 0.5 * ph,
        pad_t + 0.5 * ph,
    );
    out
}

fn bisect_direct_ray(
    lo_p: f64,
    hi_p: f64,
    target_x: f64,
    layers: &[Layer],
    src_depth: f64,
    use_p: bool,
) -> f64 {
    let mut lo = lo_p;
    let mut hi = hi_p;
    for _ in 0..80 {
        let mid = 0.5 * (lo + hi);
        if mid == lo || mid == hi {
            return mid;
        }
        let (x, _) = eval_direct_distance(layers, src_depth, mid, use_p);
        if x < target_x {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::numerics::sin_cos;

    #[test]
    fn moment_tensor_decomposition_exact_iso_dc_clvd_and_nodal_roundtrip() {
        // 1. Pure isotropic explosion
        let iso = decompose_moment_tensor(&Value::object([
            ("source", "iso".into()),
            ("convention", "ned".into()),
            ("m_nn", 1e16.into()),
            ("m_ee", 1e16.into()),
            ("m_dd", 1e16.into()),
            ("m_ne", 0.0.into()),
            ("m_nd", 0.0.into()),
            ("m_ed", 0.0.into()),
        ]))
        .unwrap();
        let ir = iso.get("result").unwrap();
        assert!((ir.get("iso_percent").unwrap().number().unwrap() - 100.0).abs() < 1e-10);
        assert!(ir.get("dc_percent").unwrap().number().unwrap().abs() < 1e-10);

        // 2. Pure CLVD diag(2, -1, -1)
        let clvd = decompose_moment_tensor(&Value::object([
            ("source", "clvd".into()),
            ("convention", "ned".into()),
            ("m_nn", 2e16.into()),
            ("m_ee", (-1e16_f64).into()),
            ("m_dd", (-1e16_f64).into()),
            ("m_ne", 0.0.into()),
            ("m_nd", 0.0.into()),
            ("m_ed", 0.0.into()),
        ]))
        .unwrap();
        let cr = clvd.get("result").unwrap();
        assert!((cr.get("clvd_percent").unwrap().number().unwrap().abs() - 100.0).abs() < 1e-10);
        assert!(cr.get("dc_percent").unwrap().number().unwrap().abs() < 1e-10);

        // 3. Exact pure double-couple from known strike=35, dip=52, rake=68 (thrust-oblique)
        let (str0, dip0, rake0) = (35.0_f64, 52.0_f64, 68.0_f64);
        let (sr, cr_s) = (str0.to_radians().sin(), str0.to_radians().cos());
        let (sd, cd) = (dip0.to_radians().sin(), dip0.to_radians().cos());
        let (sl, cl) = (rake0.to_radians().sin(), rake0.to_radians().cos());
        let n = Vec3(-sd * sr, sd * cr_s, -cd);
        let s = Vec3(cl * cr_s + sl * cd * sr, cl * sr - sl * cd * cr_s, -sl * sd);
        let m0 = 1e18_f64;
        let dc = decompose_moment_tensor(&Value::object([
            ("source", "dc".into()),
            ("convention", "ned".into()),
            ("m_nn", (2.0 * m0 * s.0 * n.0).into()),
            ("m_ee", (2.0 * m0 * s.1 * n.1).into()),
            ("m_dd", (2.0 * m0 * s.2 * n.2).into()),
            ("m_ne", (m0 * (s.0 * n.1 + s.1 * n.0)).into()),
            ("m_nd", (m0 * (s.0 * n.2 + s.2 * n.0)).into()),
            ("m_ed", (m0 * (s.1 * n.2 + s.2 * n.1)).into()),
        ]))
        .unwrap();
        let dr = dc.get("result").unwrap();
        assert!((dr.get("dc_percent").unwrap().number().unwrap() - 100.0).abs() < 1e-10);
        let p1 = dr.get("nodal_plane_1").unwrap();
        let p2 = dr.get("nodal_plane_2").unwrap();
        let matches = |p: &Value| {
            (p.get("strike_deg").unwrap().number().unwrap() - str0).abs() < 1e-8
                && (p.get("dip_deg").unwrap().number().unwrap() - dip0).abs() < 1e-8
                && (p.get("rake_deg").unwrap().number().unwrap() - rake0).abs() < 1e-8
        };
        assert!(matches(p1) || matches(p2));
    }

    #[test]
    fn catalog_b_value_travel_times_wadati_and_hk_stack_recover_synthetic_truth() {
        // Synthetic GR inverse CDF: M = Mc - dm/2 - ln(1 - u) / (b * ln(10))
        let b_true = 1.0_f64;
        let mc_true = 2.0_f64;
        let dm = 0.1_f64;
        let n = 1500usize;
        let mut mags = Vec::with_capacity(n);
        for i in 0..n {
            let u = (i as f64 + 0.5) / n as f64;
            let m = mc_true - 0.5 * dm - (1.0 - u).ln() / (b_true * std::f64::consts::LN_10);
            mags.push(Value::from((m * 10.0).round() / 10.0));
        }
        let cat = analyze_catalog(&Value::object([
            ("source", "synthetic GR".into()),
            ("magnitudes", Value::Array(mags)),
            ("mc_override", mc_true.into()),
            ("bootstrap_samples", 40.0.into()),
        ]))
        .unwrap();
        let b_est = cat
            .get("result")
            .unwrap()
            .get("b_value")
            .unwrap()
            .number()
            .unwrap();
        assert!((b_est - b_true).abs() < 0.05, "b_est={b_est}");

        // 1D crustal + Wadati + H-kappa synthetic RF test
        let vp_true = 6.3_f64;
        let h_true = 35.0_f64;
        let k_true = 1.78_f64;
        let vs_true = vp_true / k_true;
        let mut traces = Vec::new();
        let dt = 0.05_f64;
        for (p, amp_ps) in [(0.05, 1.0), (0.065, 1.0), (0.08, 1.0)] {
            let eta_p = (1.0 / (vp_true * vp_true) - p * p).sqrt();
            let eta_s = (1.0 / (vs_true * vs_true) - p * p).sqrt();
            let t1 = h_true * (eta_s - eta_p);
            let t2 = h_true * (eta_s + eta_p);
            let t3 = 2.0 * h_true * eta_s;
            let mut amps = Vec::with_capacity(500);
            for k in 0..500 {
                let t = k as f64 * dt;
                let g = |tc: f64, s: f64| (-0.5 * ((t - tc) / s).powi(2)).exp();
                let val = amp_ps * g(t1, 0.25) + 0.6 * g(t2, 0.25) - 0.5 * g(t3, 0.25);
                amps.push(Value::from(val));
            }
            traces.push(Value::object([
                ("ray_param_s_km", p.into()),
                ("dt_s", dt.into()),
                ("t0_s", 0.0.into()),
                ("amplitudes", Value::Array(amps)),
            ]));
        }

        let _ = sin_cos(0.0);
        let crustal = analyze_crustal(&Value::object([
            ("source", "crustal test".into()),
            (
                "travel_times",
                Value::object([
                    (
                        "layers",
                        Value::Array(vec![
                            Value::object([
                                ("thickness_km", 30.0.into()),
                                ("vp_km_s", 6.0.into()),
                                ("vs_km_s", 3.5.into()),
                            ]),
                            Value::object([("vp_km_s", 8.0.into()), ("vs_km_s", 4.6.into())]),
                        ]),
                    ),
                    ("source_depth_km", 5.0.into()),
                    (
                        "distances_km",
                        Value::Array(vec![20.0.into(), 250.0.into()]),
                    ),
                ]),
            ),
            (
                "wadati",
                Value::Array(vec![
                    Value::object([
                        ("station", "A".into()),
                        ("tp_s", 12.0.into()),
                        ("ts_s", 13.56.into()),
                    ]),
                    Value::object([
                        ("station", "B".into()),
                        ("tp_s", 15.0.into()),
                        ("ts_s", 18.90.into()),
                    ]),
                    Value::object([
                        ("station", "C".into()),
                        ("tp_s", 20.0.into()),
                        ("ts_s", 27.80.into()),
                    ]),
                ]),
            ),
            (
                "hk_stack",
                Value::object([
                    ("vp_km_s", vp_true.into()),
                    ("h_min_km", 25.0.into()),
                    ("h_max_km", 45.0.into()),
                    ("h_steps", 41.0.into()),
                    ("kappa_min", 1.60.into()),
                    ("kappa_max", 1.96.into()),
                    ("kappa_steps", 37.0.into()),
                    ("traces", Value::Array(traces)),
                ]),
            ),
        ]))
        .unwrap();

        let cr = crustal.get("result").unwrap();
        let Value::Array(tt) = cr.get("travel_times").unwrap() else {
            panic!("expected travel_times");
        };
        assert_eq!(tt[0].get("p_phase").unwrap().text(), Some("Pg"));
        assert_eq!(tt[1].get("p_phase").unwrap().text(), Some("Pn"));
        assert!(
            (cr.get("wadati")
                .unwrap()
                .get("vp_vs")
                .unwrap()
                .number()
                .unwrap()
                - 1.78)
                .abs()
                < 1e-10
        );
        let hk_out = cr.get("hk_stack").unwrap();
        assert!((hk_out.get("h_km").unwrap().number().unwrap() - h_true).abs() < 0.5);
        assert!((hk_out.get("kappa").unwrap().number().unwrap() - k_true).abs() < 0.015);
    }
}

//! Balanced 2D cross-section restoration, bed-length conservation, Epard–Groshong (1993)
//! excess-area depth-to-detachment regression, and geometric impossibility checks.

use std::fmt::Write as _;

use crate::{
    experiment::{field, fields, label, list},
    json::Value,
    packs::Pack,
    research::{bounded, receipt},
};

use super::lithology::checked_section;

pub(crate) const RESTORE: &str = "palikoi-section-restoration/1";

struct Horizon {
    id: String,
    order: f64,
    regional_depth_m: f64,
    segments: Vec<Vec<(f64, f64)>>,
}

struct HorizonMetrics {
    id: String,
    order: f64,
    regional_depth_m: f64,
    deformed_span_m: f64,
    bed_length_m: f64,
    shortening_m: f64,
    shortening_percent: f64,
    excess_area_m2: f64,
    implied_detachment_depth_m: Option<f64>,
    restored_end_x_m: f64,
}

fn eval_seg_y_at_x(seg: &[(f64, f64)], x: f64) -> Option<f64> {
    for win in seg.windows(2) {
        let (x0, y0) = win[0];
        let (x1, y1) = win[1];
        let lo = x0.min(x1);
        let hi = x0.max(x1);
        if (lo..=hi).contains(&x) && (x1 - x0).abs() > 1e-12 {
            let t = (x - x0) / (x1 - x0);
            return Some(y0 + t * (y1 - y0));
        }
    }
    None
}

fn restoration_svg(
    horizons: &[Horizon],
    metrics: &[HorizonMetrics],
    pin_x: f64,
    detachment_m: Option<f64>,
) -> String {
    let mut min_x = pin_x;
    let mut max_x = pin_x + 1.0;
    let mut max_z = detachment_m.unwrap_or(1000.0);
    for h in horizons {
        max_z = max_z.max(h.regional_depth_m * 1.1);
        for seg in &h.segments {
            for &(x, z) in seg {
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                max_z = max_z.max(z);
            }
        }
    }
    for m in metrics {
        max_x = max_x.max(m.restored_end_x_m);
    }
    let span_x = (max_x - min_x).max(1.0);
    let span_z = max_z.max(1.0);
    let (w, h_svg, pad) = (560.0, 340.0, 42.0);
    let panel_h = 120.0;
    let map_x = |x: f64| pad + (w - 2.0 * pad) * ((x - min_x) / span_x);
    let map_z1 = |z: f64| 24.0 + panel_h * (z / span_z);
    let map_z2 = |z: f64| 184.0 + panel_h * (z / span_z);

    let colors = ["#116686", "#b34926", "#367356", "#765591", "#7d5d18"];
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h_svg}\" width=\"{w}\" height=\"{h_svg}\">\
         <title>2D Balanced Cross-Section Restoration</title>\
         <rect width=\"{w}\" height=\"{h_svg}\" fill=\"#ffffff\"/>\
         <text x=\"{pad}\" y=\"16\" font-family=\"sans-serif\" font-size=\"11\" font-weight=\"bold\" fill=\"#1f2328\">Deformed Section</text>\
         <text x=\"{pad}\" y=\"176\" font-family=\"sans-serif\" font-size=\"11\" font-weight=\"bold\" fill=\"#1f2328\">Restored Balanced Template</text>"
    );

    if let Some(zd) = detachment_m {
        let yd1 = map_z1(zd);
        let yd2 = map_z2(zd);
        let _ = write!(
            out,
            "<line x1=\"{pad}\" y1=\"{yd1:.2}\" x2=\"{}\" y2=\"{yd1:.2}\" stroke=\"#6e7781\" stroke-width=\"1.0\" stroke-dasharray=\"5,4\"/>\
             <line x1=\"{pad}\" y1=\"{yd2:.2}\" x2=\"{}\" y2=\"{yd2:.2}\" stroke=\"#6e7781\" stroke-width=\"1.0\" stroke-dasharray=\"5,4\"/>",
            w - pad,
            w - pad
        );
    }

    let px = map_x(pin_x);
    let _ = write!(
        out,
        "<line x1=\"{px:.2}\" y1=\"24\" x2=\"{px:.2}\" y2=\"{:.2}\" stroke=\"#24292f\" stroke-width=\"1.2\" stroke-dasharray=\"3,3\"/>\
         <line x1=\"{px:.2}\" y1=\"184\" x2=\"{px:.2}\" y2=\"{:.2}\" stroke=\"#24292f\" stroke-width=\"1.2\" stroke-dasharray=\"3,3\"/>",
        24.0 + panel_h,
        184.0 + panel_h
    );

    for (idx, (hor, met)) in horizons.iter().zip(metrics).enumerate() {
        let col = colors[idx % colors.len()];
        for seg in &hor.segments {
            if let Some(&(x0, z0)) = seg.first() {
                let _ = write!(out, "<path d=\"M {:.2} {:.2}", map_x(x0), map_z1(z0));
                for &(x, z) in &seg[1..] {
                    let _ = write!(out, " L {:.2} {:.2}", map_x(x), map_z1(z));
                }
                let _ = write!(
                    out,
                    "\" fill=\"none\" stroke=\"{col}\" stroke-width=\"2.0\"/>"
                );
            }
        }
        let zr = map_z2(hor.regional_depth_m);
        let _ = write!(
            out,
            "<line x1=\"{px:.2}\" y1=\"{zr:.2}\" x2=\"{:.2}\" y2=\"{zr:.2}\" stroke=\"{col}\" stroke-width=\"2.0\"/>",
            map_x(met.restored_end_x_m)
        );
    }
    out.push_str("</svg>");
    out
}

pub(crate) fn restore(request: &Value, packs: &[&Pack]) -> Result<Value, String> {
    fields(
        request,
        "2D cross-section restoration",
        &[
            "source",
            "section",
            "pin_line_x_m",
            "loose_line_x_m",
            "bed_length_tolerance_fraction",
            "shortening_agreement_tolerance_fraction",
            "horizons",
            "faults",
        ],
    )?;
    label(request, "source")?;
    let section_sha = request
        .get("section")
        .map(|sec| {
            let checked = checked_section(sec, packs)?;
            Ok::<_, String>(crate::project::study::digest(&checked))
        })
        .transpose()?;

    let pin_x = request
        .get("pin_line_x_m")
        .map(|_| bounded(request, "pin_line_x_m", -1e7, 1e7))
        .transpose()?
        .unwrap_or(0.0);
    let len_tol = request
        .get("bed_length_tolerance_fraction")
        .map(|_| bounded(request, "bed_length_tolerance_fraction", 1e-6, 0.5))
        .transpose()?
        .unwrap_or(0.02);
    let short_tol = request
        .get("shortening_agreement_tolerance_fraction")
        .map(|_| {
            bounded(
                request,
                "shortening_agreement_tolerance_fraction",
                1e-6,
                0.5,
            )
        })
        .transpose()?
        .unwrap_or(0.05);

    let mut horizons = Vec::new();
    for row in list(field(request, "horizons")?, "stratigraphic horizons", 1, 64)? {
        fields(
            row,
            "stratigraphic horizon",
            &["id", "stratigraphic_order", "regional_depth_m", "segments"],
        )?;
        let id = label(row, "id")?.to_string();
        let order = bounded(row, "stratigraphic_order", 0.0, 1000.0)?;
        let reg = bounded(row, "regional_depth_m", -1e5, 2e5)?;
        let mut segments = Vec::new();
        for seg_val in list(field(row, "segments")?, "horizon segments", 1, 64)? {
            let mut pts = Vec::new();
            for pt in list(seg_val, "horizon polyline vertices", 2, 1024)? {
                let coords = list(pt, "[x_m, depth_m]", 2, 2)?;
                let x = coords[0]
                    .number()
                    .ok_or("Expected finite x_m coordinate.")?;
                let z = coords[1]
                    .number()
                    .ok_or("Expected finite depth_m coordinate.")?;
                pts.push((x, z));
            }
            segments.push(pts);
        }
        horizons.push(Horizon {
            id,
            order,
            regional_depth_m: reg,
            segments,
        });
    }
    horizons.sort_by(|a, b| a.order.total_cmp(&b.order));

    let mut metrics = Vec::with_capacity(horizons.len());
    let mut impossibilities: Vec<Value> = Vec::new();

    for hor in &horizons {
        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut bed_length = 0.0;
        let mut excess_area = 0.0;

        for seg in &hor.segments {
            for &(x, _) in seg {
                min_x = min_x.min(x);
                max_x = max_x.max(x);
            }
            for win in seg.windows(2) {
                let (x0, z0) = win[0];
                let (x1, z1) = win[1];
                bed_length += (x1 - x0).hypot(z1 - z0);
                // Positive-downward depth: uplift above regional has (regional_depth_m - depth_m) > 0.
                let h0 = hor.regional_depth_m - z0;
                let h1 = hor.regional_depth_m - z1;
                excess_area += 0.5 * (h0 + h1) * (x1 - x0);
            }
        }
        let span = (max_x - min_x).max(0.0);
        let shortening = bed_length - span;
        let short_pct = if bed_length > 1e-9 {
            100.0 * shortening / bed_length
        } else {
            0.0
        };
        let implied_det = if shortening > 1e-6 && excess_area.abs() > 1e-9 {
            Some(hor.regional_depth_m + excess_area / shortening)
        } else {
            None
        };
        if excess_area < -1e-2 {
            impossibilities.push(Value::object([
                ("code", "negative-excess-area".into()),
                ("horizon", hor.id.as_str().into()),
                ("excess_area_m2", excess_area.into()),
                ("detail", "Deformed horizon encloses net area below its regional datum; incompatible with compressional excess-area balancing.".into()),
            ]));
        }
        metrics.push(HorizonMetrics {
            id: hor.id.clone(),
            order: hor.order,
            regional_depth_m: hor.regional_depth_m,
            deformed_span_m: span,
            bed_length_m: bed_length,
            shortening_m: shortening,
            shortening_percent: short_pct,
            excess_area_m2: excess_area,
            implied_detachment_depth_m: implied_det,
            restored_end_x_m: pin_x + bed_length,
        });
    }

    // Check bed-length consistency & loose-line alignment across horizons:
    let min_l0 = metrics
        .iter()
        .map(|m| m.bed_length_m)
        .fold(f64::INFINITY, f64::min);
    let max_l0 = metrics
        .iter()
        .map(|m| m.bed_length_m)
        .fold(f64::NEG_INFINITY, f64::max);
    let mean_l0 = metrics.iter().map(|m| m.bed_length_m).sum::<f64>() / metrics.len() as f64;
    let loose_spread_m = (max_l0 - min_l0).max(0.0);
    let rel_spread = if mean_l0 > 1e-9 {
        loose_spread_m / mean_l0
    } else {
        0.0
    };
    if metrics.len() > 1 && rel_spread > len_tol {
        impossibilities.push(Value::object([
            ("code", "bed-length-inconsistency".into()),
            ("relative_spread", rel_spread.into()),
            ("spread_m", loose_spread_m.into()),
            ("detail", "Restored bed lengths diverge across horizons beyond bed_length_tolerance_fraction (unbalanced loose line).".into()),
        ]));
    }

    if let Some(loose_val) = request.get("loose_line_x_m") {
        let loose_x = loose_val
            .number()
            .ok_or("Expected numeric loose_line_x_m.")?;
        let deformed_max = horizons
            .iter()
            .flat_map(|h| h.segments.iter().flatten().map(|(x, _)| *x))
            .fold(f64::NEG_INFINITY, f64::max);
        if max_l0 > 0.0 && (pin_x + max_l0) < deformed_max - 1e-6 {
            impossibilities.push(Value::object([
                ("code", "overhanging-loose-line".into()),
                ("expected_loose_x_m", loose_x.into()),
                (
                    "detail",
                    "Restored length cannot cover deformed end-to-end span.".into(),
                ),
            ]));
        }
    }

    // Check stratigraphic crossings / inversions between adjacent stratigraphic orders:
    for pair in horizons.windows(2) {
        let (upper, lower) = (&pair[0], &pair[1]);
        if (lower.order - upper.order).abs() < 1e-9 {
            continue;
        }
        'outer: for seg_u in &upper.segments {
            for &(x, zu) in seg_u {
                for seg_l in &lower.segments {
                    if let Some(zl) = eval_seg_y_at_x(seg_l, x)
                        && zl < zu - 1e-4
                    {
                        impossibilities.push(Value::object([
                            ("code", "stratigraphic-inversion-or-crossing".into()),
                            ("upper_horizon", upper.id.as_str().into()),
                            ("lower_horizon", lower.id.as_str().into()),
                            ("x_m", x.into()),
                            ("detail", "Older stratigraphic unit overlies or crosses younger unit at shared x outside fault cutoffs.".into()),
                        ]));
                        break 'outer;
                    }
                }
            }
        }
    }

    // Epard & Groshong (1993) linear area-depth regression: A = S_ad * (z_det - z_reg) = S_ad * z_det - S_ad * z_reg
    let mean_shortening_bl =
        metrics.iter().map(|m| m.shortening_m).sum::<f64>() / metrics.len() as f64;
    let (ad_shortening, detachment_depth, r2_ad) = if metrics.len() >= 2 {
        let x_vals: Vec<f64> = metrics.iter().map(|m| -m.regional_depth_m).collect();
        let y_vals: Vec<f64> = metrics.iter().map(|m| m.excess_area_m2).collect();
        let x_bar = x_vals.iter().sum::<f64>() / x_vals.len() as f64;
        let y_bar = y_vals.iter().sum::<f64>() / y_vals.len() as f64;
        let sxx: f64 = x_vals.iter().map(|x| (x - x_bar).powi(2)).sum();
        let sxy: f64 = x_vals
            .iter()
            .zip(&y_vals)
            .map(|(x, y)| (x - x_bar) * (y - y_bar))
            .sum();
        if sxx > 1e-6 {
            let slope = sxy / sxx;
            let intercept = y_bar - slope * x_bar;
            let zd = if slope.abs() > 1e-6 {
                Some(intercept / slope)
            } else {
                None
            };
            let syy: f64 = y_vals.iter().map(|y| (y - y_bar).powi(2)).sum();
            let sse: f64 = x_vals
                .iter()
                .zip(&y_vals)
                .map(|(x, y)| (y - (intercept + slope * x)).powi(2))
                .sum();
            let r2 = if syy > 1e-9 { 1.0 - sse / syy } else { 1.0 };
            (Some(slope), zd, Some(r2))
        } else {
            (None, metrics[0].implied_detachment_depth_m, None)
        }
    } else {
        (
            Some(metrics[0].shortening_m),
            metrics[0].implied_detachment_depth_m,
            None,
        )
    };

    if let Some(s_ad) = ad_shortening
        && mean_shortening_bl.abs() > 1e-6
    {
        let diff = (s_ad - mean_shortening_bl).abs() / mean_shortening_bl.abs();
        if diff > short_tol {
            impossibilities.push(Value::object([
                ("code", "area-depth-detachment-mismatch".into()),
                ("area_depth_shortening_m", s_ad.into()),
                ("bed_length_shortening_m", mean_shortening_bl.into()),
                ("relative_discrepancy", diff.into()),
                ("detail", "Epard–Groshong area-depth shortening diverges from mean bed-length shortening beyond tolerance.".into()),
            ]));
        }
    }

    let is_balanced = impossibilities.is_empty();
    let svg = restoration_svg(&horizons, &metrics, pin_x, detachment_depth);
    let horizon_rows: Vec<Value> = metrics
        .into_iter()
        .map(|m| {
            Value::object([
                ("id", m.id.into()),
                ("stratigraphic_order", m.order.into()),
                ("regional_depth_m", m.regional_depth_m.into()),
                ("deformed_span_m", m.deformed_span_m.into()),
                ("bed_length_m", m.bed_length_m.into()),
                ("shortening_m", m.shortening_m.into()),
                ("shortening_percent", m.shortening_percent.into()),
                ("excess_area_m2", m.excess_area_m2.into()),
                (
                    "implied_detachment_depth_m",
                    m.implied_detachment_depth_m
                        .map_or(Value::Null, Value::from),
                ),
                ("restored_start_x_m", pin_x.into()),
                ("restored_end_x_m", m.restored_end_x_m.into()),
            ])
        })
        .collect();

    Ok(receipt(
        RESTORE,
        request,
        Value::object([
            (
                "section_sha256",
                section_sha.map_or(Value::Null, Value::from),
            ),
            ("pin_line_x_m", pin_x.into()),
            ("is_balanced", Value::Bool(is_balanced)),
            ("bed_length_shortening_mean_m", mean_shortening_bl.into()),
            ("loose_line_spread_m", loose_spread_m.into()),
            ("loose_line_relative_spread", rel_spread.into()),
            (
                "area_depth_shortening_m",
                ad_shortening.map_or(Value::Null, Value::from),
            ),
            (
                "detachment_depth_m",
                detachment_depth.map_or(Value::Null, Value::from),
            ),
            ("area_depth_r2", r2_ad.map_or(Value::Null, Value::from)),
            ("horizons", Value::Array(horizon_rows)),
            ("geometric_impossibilities", Value::Array(impossibilities)),
            ("svg", svg.into()),
        ]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::experiment::number;

    #[test]
    fn analytical_kink_fold_recovers_exact_bed_length_and_detachment_depth() {
        // Exact geometric kink-band / fault-bend flat-top fold above detachment at z_det = 5000 m:
        // Total bed length L0 = 12000 m, deformed horizontal span Ld = 10000 m -> shortening S = 2000 m.
        // Trapezoidal uplift plateau [x=3000..7000] flanked by 30-deg ramps [x=2000..3000] and [x=7000..8000]?
        // Check exact kinematics: if a fold of relief h sits on base width (3000 + 4000)/2 = 3500? Even simpler:
        // Let ramp angle theta give exact arc length increment AND exact excess area = S * (z_det - z_reg)!
        // Parameterize symmetrical trapezoid above z_reg: horizontal legs a (left), slope leg r (len sqrt(w^2 + h^2)),
        // top flat t, slope leg r (len sqrt(w^2 + h^2)), right leg b, over Ld = 10000:
        // Excess area A = h * (t + w), Bed length excess S = 2 * (sqrt(w^2 + h^2) - w).
        // Set S = 2000 m -> ramp excess 1000 m each: choose w = 750 m, r = w + 1000 = 1750 m ->
        // h = sqrt(1750^2 - 750^2) = sqrt(2_500_000) = 1581.1388300841898 m? Better: Pythagorean triple!
        // Choose ratio 3:4:5 -> w = 1500, h = 2000, ramp = 2500 -> ramp excess per side = 1000 -> S = 2000 m!
        // Then excess area A = h * (t + w) = 2000 * (t + 1500).
        // For detachment depth z_det = 6000 m:
        // Horizon 1 (z_reg = 2000 m -> z_det - z_reg = 4000 m): A1 = 2000 * 4000 -> t + 1500 = 4000 -> t = 2500 m!
        // Horizon 2 (z_reg = 3500 m -> z_det - z_reg = 2500 m): A2 = 2000 * 2500 -> t + 1500 = 2500 -> t = 1000 m!
        // Deformed span Ld = 10000 m in both -> L0 = 12000 m in BOTH!
        let make_trapezoid = |z_reg: f64, t: f64| -> Value {
            let x_l = 5000.0 - t * 0.5 - 1500.0;
            let x_tl = 5000.0 - t * 0.5;
            let x_tr = 5000.0 + t * 0.5;
            let x_r = 5000.0 + t * 0.5 + 1500.0;
            Value::Array(vec![Value::Array(vec![
                Value::Array(vec![0.0.into(), z_reg.into()]),
                Value::Array(vec![x_l.into(), z_reg.into()]),
                Value::Array(vec![x_tl.into(), (z_reg - 2000.0).into()]),
                Value::Array(vec![x_tr.into(), (z_reg - 2000.0).into()]),
                Value::Array(vec![x_r.into(), z_reg.into()]),
                Value::Array(vec![10_000.0.into(), z_reg.into()]),
            ])])
        };

        let req = Value::object([
            ("source", "Analytical Pythagorean flat-top kink fold".into()),
            ("pin_line_x_m", 0.0.into()),
            (
                "horizons",
                Value::Array(vec![
                    Value::object([
                        ("id", "upper".into()),
                        ("stratigraphic_order", 1.0.into()),
                        ("regional_depth_m", 2000.0.into()),
                        ("segments", make_trapezoid(2000.0, 2500.0)),
                    ]),
                    Value::object([
                        ("id", "lower".into()),
                        ("stratigraphic_order", 2.0.into()),
                        ("regional_depth_m", 3500.0.into()),
                        ("segments", make_trapezoid(3500.0, 1000.0)),
                    ]),
                ]),
            ),
        ]);
        let res = field(&restore(&req, &[]).unwrap(), "result")
            .unwrap()
            .clone();
        assert_eq!(res.get("is_balanced"), Some(&Value::Bool(true)));
        let bl_short = number(&res, "bed_length_shortening_mean_m").unwrap();
        let ad_short = number(&res, "area_depth_shortening_m").unwrap();
        let zd = number(&res, "detachment_depth_m").unwrap();
        assert!(
            (bl_short - 2000.0).abs() / 2000.0 < 1e-4,
            "bl_short={bl_short}"
        );
        assert!(
            (ad_short - 2000.0).abs() / 2000.0 < 1e-4,
            "ad_short={ad_short}"
        );
        assert!((zd - 6000.0).abs() / 6000.0 < 1e-4, "zd={zd}");

        // Unbalanced section flags geometric impossibility cleanly:
        let bad_req = Value::object([
            (
                "source",
                "Unbalanced bed length & negative area check".into(),
            ),
            ("pin_line_x_m", 0.0.into()),
            (
                "horizons",
                Value::Array(vec![
                    Value::object([
                        ("id", "h1".into()),
                        ("stratigraphic_order", 1.0.into()),
                        ("regional_depth_m", 1000.0.into()),
                        (
                            "segments",
                            Value::Array(vec![Value::Array(vec![
                                Value::Array(vec![0.0.into(), 1000.0.into()]),
                                Value::Array(vec![500.0.into(), 1400.0.into()]),
                                Value::Array(vec![1000.0.into(), 1000.0.into()]),
                            ])]),
                        ),
                    ]),
                    Value::object([
                        ("id", "h2".into()),
                        ("stratigraphic_order", 2.0.into()),
                        ("regional_depth_m", 1200.0.into()),
                        (
                            "segments",
                            Value::Array(vec![Value::Array(vec![
                                Value::Array(vec![0.0.into(), 1200.0.into()]),
                                Value::Array(vec![500.0.into(), 900.0.into()]),
                                Value::Array(vec![1000.0.into(), 1200.0.into()]),
                            ])]),
                        ),
                    ]),
                ]),
            ),
        ]);
        let bad_res = field(&restore(&bad_req, &[]).unwrap(), "result")
            .unwrap()
            .clone();
        assert_eq!(bad_res.get("is_balanced"), Some(&Value::Bool(false)));
        let flags = crate::project::study::rows(&bad_res, "geometric_impossibilities");
        assert!(
            flags
                .iter()
                .any(|f| label(f, "code") == Ok("negative-excess-area"))
        );
        assert!(
            flags
                .iter()
                .any(|f| label(f, "code") == Ok("stratigraphic-inversion-or-crossing"))
        );
    }
}

//! Cross-disciplinary physical consistency auditor across geological, geochemical, geophysical, and QA receipts.

use crate::experiment::label;
use crate::json::Value;
use crate::packs::sha256_hex;
use std::fmt::Write as _;

pub(crate) const FORMAT: &str = "palikoi-consistency-audit/1";
const GRAVITATIONAL_CONSTANT_SI: f64 = 6.67430e-11;
const M_S2_TO_MGAL: f64 = 1e5;
const CRUSTAL_DENSITY_KG_M3: f64 = 2750.0;
const GRAVITY_M_S2: f64 = 9.80665;

struct DomainSlot<'a> {
    raw: Option<&'a Value>,
}

struct AuditCheck {
    id: String,
    domains: [String; 2],
    summary: String,
    observed_value: f64,
    observed_sigma: f64,
    expected_value: f64,
    expected_sigma: f64,
    unit: &'static str,
    residual: f64,
    combined_sigma: f64,
    z_score: f64,
    provenance: Vec<Value>,
    unmodeled_dof: Vec<String>,
    next_step_test: String,
    next_step_workflow: &'static str,
    falsification_criterion: String,
}

fn opt_nested<'a>(obj: &'a Value, k1: &str, k2: &str) -> Option<&'a Value> {
    obj.get(k1)?.get(k2)
}

fn opt_num(obj: &Value, key: &str) -> Option<f64> {
    obj.get(key)
        .and_then(Value::number)
        .filter(|v| v.is_finite())
}

fn opt_bool(obj: &Value, key: &str) -> Option<bool> {
    match obj.get(key) {
        Some(Value::Bool(v)) => Some(*v),
        _ => None,
    }
}

fn opt_str<'a>(obj: &'a Value, key: &str) -> Option<&'a str> {
    obj.get(key)
        .and_then(Value::text)
        .filter(|s| !s.trim().is_empty())
}

fn verify_receipt_digest(obj: &Value, slot: &str) -> Result<(), String> {
    if let (Some(req), Some(expected)) = (obj.get("request"), obj.get("request_sha256")) {
        let expected_hex = expected
            .text()
            .ok_or_else(|| format!("{slot}.request_sha256 must be a SHA-256 string."))?;
        let actual_hex = sha256_hex(req.encode().as_bytes());
        if expected_hex != actual_hex {
            return Err(format!(
                "{slot} receipt request_sha256 ({expected_hex}) does not match request payload ({actual_hex})."
            ));
        }
    }
    if let (Some(inner), Some(expected)) = (obj.get("analysis"), obj.get("analysis_sha256")) {
        let expected_hex = expected
            .text()
            .ok_or_else(|| format!("{slot}.analysis_sha256 must be a SHA-256 string."))?;
        let actual_hex = sha256_hex(inner.encode().as_bytes());
        if expected_hex != actual_hex {
            return Err(format!(
                "{slot} analysis_sha256 ({expected_hex}) does not match analysis payload ({actual_hex})."
            ));
        }
    }
    Ok(())
}

fn payload(val: &Value) -> &Value {
    val.get("result").unwrap_or(val)
}

fn provenance_entry(domain: &str, raw: &Value) -> Value {
    let body = payload(raw);
    let source = raw
        .get("request")
        .and_then(|r| opt_str(r, "source"))
        .or_else(|| opt_str(raw, "source"))
        .or_else(|| opt_str(body, "source"))
        .unwrap_or("explicit input");
    let digest = opt_str(raw, "request_sha256")
        .or_else(|| opt_str(raw, "receipt_sha256"))
        .or_else(|| opt_str(raw, "analysis_sha256"))
        .map_or_else(|| sha256_hex(raw.encode().as_bytes()), str::to_owned);
    let format = opt_str(raw, "format").unwrap_or("summary");
    Value::object([
        ("domain", domain.into()),
        ("format", format.into()),
        ("source", source.into()),
        ("sha256", digest.into()),
    ])
}

fn combined_sigma(s1: f64, s2: f64, floor: f64) -> f64 {
    let s = s1.hypot(s2);
    if s > 1e-12 { s } else { floor }
}

fn esc_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn render_svg(
    agreements: &[Value],
    tensions: &[Value],
    z_mod: f64,
    z_maj: f64,
) -> Result<String, String> {
    let mut rows: Vec<(String, f64, &str)> = Vec::new();
    for item in agreements {
        let id = opt_str(item, "id").unwrap_or("agreement");
        let z = opt_num(item, "z_score").unwrap_or(0.0).abs();
        rows.push((id.to_owned(), z, "#116686"));
    }
    for item in tensions {
        let id = opt_str(item, "id").unwrap_or("tension");
        let z = opt_num(item, "z_score").unwrap_or(0.0).abs();
        let sev = opt_str(item, "severity").unwrap_or("moderate");
        let color = if sev == "major" { "#b34926" } else { "#d9822b" };
        rows.push((id.to_owned(), z, color));
    }
    rows.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let width = 720.0;
    let left = 240.0;
    let right = 684.0;
    let top = 56.0;
    let row_h = 34.0;
    let chart_w = right - left;
    let height = (top + (rows.len().max(1) as f64) * row_h + 62.0).max(170.0);
    let max_z = rows
        .iter()
        .map(|(_, z, _)| *z)
        .fold(z_maj * 1.35, f64::max)
        .max(4.0);
    let x_for = |z: f64| left + (z / max_z).clamp(0.0, 1.0) * chart_w;

    let mut svg = String::new();
    let _ = writeln!(
        svg,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {width} {height:.0}\" width=\"{width}\" height=\"{height:.0}\" font-family=\"Arial, sans-serif\">"
    );
    svg.push_str(
        "<title>Cross-disciplinary physical consistency separation (|z| in sigma)</title>\n",
    );
    let _ = writeln!(
        svg,
        "<rect width=\"{width}\" height=\"{height:.0}\" fill=\"#ffffff\"/>"
    );
    svg.push_str("<text x=\"24\" y=\"28\" font-size=\"15\" font-weight=\"bold\" fill=\"#1f2328\">Cross-Disciplinary Consistency Audit (|z| sigma separation)</text>\n");

    let plot_bottom = top + (rows.len().max(1) as f64) * row_h;
    for (thresh, label_txt, col) in [
        (z_mod, format!("{z_mod:.1}σ"), "#d9822b"),
        (z_maj, format!("{z_maj:.1}σ"), "#b34926"),
    ] {
        let tx = x_for(thresh);
        let _ = writeln!(
            svg,
            "<line x1=\"{tx:.1}\" y1=\"{top:.1}\" x2=\"{tx:.1}\" y2=\"{plot_bottom:.1}\" stroke=\"{col}\" stroke-width=\"1.2\" stroke-dasharray=\"4,4\"/>"
        );
        let _ = writeln!(
            svg,
            "<text x=\"{tx:.1}\" y=\"{:.1}\" font-size=\"10\" text-anchor=\"middle\" fill=\"{col}\">{label_txt}</text>",
            top - 6.0
        );
    }

    for (idx, (id, z, color)) in rows.iter().enumerate() {
        let y = top + (idx as f64) * row_h + 6.0;
        let bar_w = (x_for(*z) - left).max(2.0);
        let _ = writeln!(
            svg,
            "<text x=\"{:.1}\" y=\"{:.1}\" font-size=\"11\" text-anchor=\"end\" fill=\"#1f2328\">{}</text>",
            left - 10.0,
            y + 15.0,
            esc_xml(id)
        );
        let _ = writeln!(
            svg,
            "<rect x=\"{left:.1}\" y=\"{y:.1}\" width=\"{bar_w:.1}\" height=\"20\" rx=\"2\" fill=\"{color}\"/>"
        );
        let _ = writeln!(
            svg,
            "<text x=\"{:.1}\" y=\"{:.1}\" font-size=\"10\" fill=\"#1f2328\">{z:.2}σ</text>",
            left + bar_w + 6.0,
            y + 14.0
        );
    }

    let axis_y = plot_bottom + 4.0;
    let _ = writeln!(
        svg,
        "<line x1=\"{left:.1}\" y1=\"{axis_y:.1}\" x2=\"{right:.1}\" y2=\"{axis_y:.1}\" stroke=\"#57606a\" stroke-width=\"1\"/>"
    );
    let _ = writeln!(
        svg,
        "<text x=\"{left:.1}\" y=\"{:.1}\" font-size=\"10\" fill=\"#57606a\">0σ</text>",
        axis_y + 16.0
    );
    let _ = writeln!(
        svg,
        "<text x=\"{right:.1}\" y=\"{:.1}\" font-size=\"10\" text-anchor=\"end\" fill=\"#57606a\">{max_z:.1}σ</text>",
        axis_y + 16.0
    );
    let leg_y = axis_y + 36.0;
    for (lx, col, lbl) in [
        (24.0, "#116686", "Verified agreement"),
        (185.0, "#d9822b", "Moderate tension"),
        (345.0, "#b34926", "Major tension"),
    ] {
        let _ = writeln!(
            svg,
            "<rect x=\"{lx}\" y=\"{:.1}\" width=\"11\" height=\"11\" fill=\"{col}\"/>",
            leg_y - 9.0
        );
        let _ = writeln!(
            svg,
            "<text x=\"{}\" y=\"{leg_y:.1}\" font-size=\"10\" fill=\"#1f2328\">{lbl}</text>",
            lx + 16.0
        );
    }
    svg.push_str("</svg>\n");
    Ok(svg)
}

fn collect_slot<'a>(request: &'a Value, key: &str) -> Result<DomainSlot<'a>, String> {
    if let Some(val) = request.get(key) {
        verify_receipt_digest(val, key)?;
        Ok(DomainSlot { raw: Some(val) })
    } else {
        Ok(DomainSlot { raw: None })
    }
}

fn route_receipt<'a>(
    receipt: &'a Value,
    slots: &mut [(&str, &mut Option<&'a Value>); 14],
) -> Result<(), String> {
    verify_receipt_digest(receipt, "receipts[]")?;
    let fmt = label(receipt, "format")?;
    let target = match fmt {
        "palikoi-data-quality/1" => "qa_report",
        "geochronology-weighted-mean/v1"
        | "geochronology-kde-provenance/v1"
        | "palikoi-york-isochron/1" => "geochronology",
        "palikoi-paleomag-directions/1" | "palikoi-paleomag-demag/1" => "paleomagnetism",
        "palikoi-section-restoration/1" => "section_restoration",
        "palikoi-thermal-inversion/1" => "thermal",
        "palikoi-stable-isotopes/1" | "palikoi-radiogenic-isotopes/1" => "isotopes",
        "palikoi-paleostress/1" | "palikoi-structural-fabric/1" => "structural",
        "palikoi-seismic-catalog/1" | "palikoi-moment-tensor/1" => "seismicity",
        "palikoi-gnss-strain/1" | "palikoi-okada-slip-inversion/1" => "geodesy",
        "mantlume-metapelite-path-result/1"
        | "mantlume-coupled-transect-result/1"
        | "mantlume-metabasite-path-result/1" => "pt_history",
        other => {
            return Err(format!(
                "Unsupported receipt format in receipts array: {other}."
            ));
        }
    };
    for (name, slot) in slots.iter_mut() {
        if *name == target && slot.is_none() {
            **slot = Some(receipt);
        }
    }
    Ok(())
}

fn check_pt_thermochron(pt_raw: &Value, th_raw: &Value) -> Option<AuditCheck> {
    let pt = payload(pt_raw);
    let th = payload(th_raw);
    let t_peak = opt_num(pt, "peak_temp_c")?;
    let sig_t = opt_num(pt, "peak_temp_sigma_c").unwrap_or(20.0);
    let age_peak = opt_num(pt, "peak_age_ma")?;
    let sig_age_peak = opt_num(pt, "peak_age_sigma_ma").unwrap_or(1.0);
    let tc = opt_num(th, "closure_temp_c")?;
    let sig_tc = opt_num(th, "closure_temp_sigma_c").unwrap_or(10.0);
    let cool_age = opt_num(th, "cooling_age_ma")?;
    let sig_cool = opt_num(th, "cooling_age_sigma_ma").unwrap_or(1.0);
    let chron = opt_str(th, "chronometer").unwrap_or("low-T chronometer");
    let reset_obs = opt_bool(th, "reset_observed").unwrap_or(cool_age <= age_peak);

    let sig_age = combined_sigma(sig_age_peak, sig_cool, 1.0);
    let prov = vec![
        provenance_entry("pt_history", pt_raw),
        provenance_entry("thermochronology", th_raw),
    ];

    if cool_age > age_peak + 2.0 * sig_age && !reset_obs && t_peak > tc {
        let dt = t_peak - tc;
        let sig_temp = combined_sigma(sig_t, sig_tc, 15.0);
        let z = dt / sig_temp;
        return Some(AuditCheck {
            id: "pt-vs-thermochronology".into(),
            domains: ["pt_history".into(), "thermochronology".into()],
            summary: format!(
                "Peak T ({t_peak:.1} ± {sig_t:.1} °C at {age_peak:.1} Ma) exceeds {chron} closure ({tc:.1} ± {sig_tc:.1} °C), yet reported cooling age ({cool_age:.1} ± {sig_cool:.1} Ma) predates peak metamorphism."
            ),
            observed_value: t_peak,
            observed_sigma: sig_t,
            expected_value: tc,
            expected_sigma: sig_tc,
            unit: "°C",
            residual: dt,
            combined_sigma: sig_temp,
            z_score: z,
            provenance: prov,
            unmodeled_dof: vec![
                "Short-lived thermal pulse / kinetic diffusion overshoot above nominal Dodson closure".into(),
                "Radiation-damage (eU) diffusivity shift or excess 4He / 40Ar retention".into(),
                "Tectonic slice / fault juxtaposition of domains with distinct P–T–t histories".into(),
            ],
            next_step_test: format!(
                "Run multi-domain radial diffusion trajectory across {chron} crystal radii and grain eU zoning vs. metamorphic P–T–t dwell time"
            ),
            next_step_workflow: "palikoi diffusion trajectory",
            falsification_criterion: format!(
                "Falsify thermal resetting paradox if diffusion modeling at {t_peak:.0} °C reproduces fractional loss < 5% without resetting {cool_age:.1} Ma, or if petrographic monazite/titanite separates domains."
            ),
        });
    }

    let margin = (age_peak - cool_age) / sig_age;
    let z = if cool_age > age_peak {
        (cool_age - age_peak) / sig_age
    } else {
        0.5 * (t_peak - tc).min(0.0).abs() / combined_sigma(sig_t, sig_tc, 15.0)
    };
    Some(AuditCheck {
        id: "pt-vs-thermochronology".into(),
        domains: ["pt_history".into(), "thermochronology".into()],
        summary: format!(
            "{chron} cooling age ({cool_age:.1} ± {sig_cool:.1} Ma) follows peak metamorphism ({age_peak:.1} ± {sig_age_peak:.1} Ma, margin {margin:.2}σ)."
        ),
        observed_value: cool_age,
        observed_sigma: sig_cool,
        expected_value: age_peak,
        expected_sigma: sig_age_peak,
        unit: "Ma",
        residual: cool_age - age_peak,
        combined_sigma: sig_age,
        z_score: z,
        provenance: prov,
        unmodeled_dof: Vec::new(),
        next_step_test: format!("Verify {chron} grain-size spread matches modeled exhumation rate"),
        next_step_workflow: "palikoi diffusion closure",
        falsification_criterion: "Falsify concordant cooling if additional aliquots show bimodal older/younger age spectra spanning peak metamorphism.".into(),
    })
}

fn check_gravity_restoration(sec_raw: &Value, grav_raw: &Value) -> Option<AuditCheck> {
    let sec = payload(sec_raw);
    let grav = payload(grav_raw);
    let obs_mgal = opt_num(grav, "bouguer_residual_mgal")?;
    let sig_g = opt_num(grav, "bouguer_sigma_mgal").unwrap_or(5.0);

    let (pred_mgal, sig_pred, detail) = if let Some(exp_g) = opt_num(grav, "expected_bouguer_mgal")
    {
        (exp_g, 2.0, "explicit expected Bouguer anomaly".to_owned())
    } else {
        let dz_km = opt_num(sec, "crustal_thickness_change_km")?;
        let sig_dz_km = opt_num(sec, "crustal_thickness_sigma_km").unwrap_or(0.8);
        let drho = opt_num(sec, "density_contrast_kg_m3").unwrap_or(-400.0);
        let factor = 2.0 * std::f64::consts::PI * GRAVITATIONAL_CONSTANT_SI * drho * M_S2_TO_MGAL;
        let pred = factor * (dz_km * 1000.0);
        let sp = (factor * (sig_dz_km * 1000.0)).abs();
        (
            pred,
            sp,
            format!("Bouguer slab Δρ={drho:.0} kg/m³, Δz={dz_km:+.2} km"),
        )
    };

    let comb = combined_sigma(sig_g, sig_pred, 2.0);
    let resid = obs_mgal - pred_mgal;
    let z = resid / comb;
    Some(AuditCheck {
        id: "gravity-vs-restoration".into(),
        domains: ["gravity".into(), "section_restoration".into()],
        summary: format!(
            "Observed Bouguer residual ({obs_mgal:+.2} ± {sig_g:.2} mGal) vs. restored crustal-thickness prediction ({pred_mgal:+.2} ± {sig_pred:.2} mGal; {detail})."
        ),
        observed_value: obs_mgal,
        observed_sigma: sig_g,
        expected_value: pred_mgal,
        expected_sigma: sig_pred,
        unit: "mGal",
        residual: resid,
        combined_sigma: comb,
        z_score: z,
        provenance: vec![
            provenance_entry("gravity", grav_raw),
            provenance_entry("section_restoration", sec_raw),
        ],
        unmodeled_dof: vec![
            "Dense lower-crustal root eclogitization, mafic underplating, or serpentinite/ophiolite slice".into(),
            "Deep Moho topography / flexural rigidity mismatch or 3D off-axis lateral mass excess".into(),
            "Non-unique density contrast Δρ or uncompensated shallow basement horst".into(),
        ],
        next_step_test: "Jointly invert Bouguer + magnetic stations across restored polygon densities with L-curve regularization".into(),
        next_step_workflow: "palikoi section invert-potential",
        falsification_criterion: format!(
            "Falsify purely crustal thickening geometry if Bouguer residual {obs_mgal:+.1} mGal cannot be fit within {comb:.1} mGal using realistic crustal densities (2650–2950 kg/m³) without a deep high-density body."
        ),
    })
}

fn check_section_balance(sec_raw: &Value) -> Option<AuditCheck> {
    let sec = payload(sec_raw);
    let balanced = opt_bool(sec, "is_balanced")?;
    let mismatch = opt_num(sec, "max_bed_length_mismatch_fraction").unwrap_or(if balanced {
        0.005
    } else {
        0.15
    });
    let tol = opt_num(sec, "bed_length_tolerance_fraction").unwrap_or(0.02);
    let comb = (tol * 0.5).max(0.01);
    let z = if balanced && mismatch <= tol {
        mismatch / comb
    } else {
        ((mismatch - tol).max(0.035)) / comb
    };
    Some(AuditCheck {
        id: "section-restoration-closure".into(),
        domains: ["section_restoration".into(), "structural".into()],
        summary: format!(
            "Cross-section bed-length balance flag: balanced={balanced}, max mismatch={:.1}% (tolerance {:.1}%).",
            mismatch * 100.0,
            tol * 100.0
        ),
        observed_value: mismatch * 100.0,
        observed_sigma: comb * 100.0,
        expected_value: tol * 100.0,
        expected_sigma: 0.0,
        unit: "%",
        residual: (mismatch - tol) * 100.0,
        combined_sigma: comb * 100.0,
        z_score: z,
        provenance: vec![provenance_entry("section_restoration", sec_raw)],
        unmodeled_dof: vec![
            "Out-of-plane transport, penetrative layer-parallel strain, or cryptic detachment ramps".into(),
            "Miscorrelated stratigraphic horizon picks across mapped fault blocks".into(),
        ],
        next_step_test: "Re-restore cross-section after adjusting fault ramp trajectories and Epard–Groshong reference detachment depth".into(),
        next_step_workflow: "palikoi section restore",
        falsification_criterion: format!(
            "Falsify in-plane rigid-bed geometry if excess-area vs. depth slopes fail to collapse bed-length mismatches below {:.1}%.",
            tol * 100.0
        ),
    })
}

fn check_paleomag_plate(pm_raw: &Value, pr_raw: Option<&Value>) -> Option<AuditCheck> {
    let pm = payload(pm_raw);
    let (obs_lat, obs_sig) = if let Some(lat) = opt_num(pm, "paleolatitude_deg").or_else(|| {
        opt_nested(pm, "apwp_comparison", "observed_paleolatitude_deg").and_then(Value::number)
    }) {
        let sig = opt_num(pm, "paleolatitude_sigma_deg")
            .or_else(|| {
                opt_nested(pm, "fisher_mean", "alpha95_deg")
                    .and_then(Value::number)
                    .map(|a95| a95 * 0.5 * (1.0 + 3.0 * lat.to_radians().sin().powi(2)))
            })
            .unwrap_or(5.0);
        (lat, sig)
    } else {
        let inc = opt_num(pm, "inclination_deg")
            .or_else(|| opt_nested(pm, "fisher_mean", "inclination_deg").and_then(Value::number))?;
        let lat = (0.5 * inc.to_radians().tan()).atan().to_degrees();
        let a95 = opt_num(pm, "alpha95_deg")
            .or_else(|| opt_nested(pm, "fisher_mean", "alpha95_deg").and_then(Value::number))
            .unwrap_or(6.0);
        let sig = opt_num(pm, "paleolatitude_sigma_deg")
            .unwrap_or_else(|| a95 * 0.5 * (1.0 + 3.0 * lat.to_radians().sin().powi(2)));
        (lat, sig)
    };

    let (exp_lat, exp_sig, prov_pr) = if let Some(pr_val) = pr_raw {
        let pr = payload(pr_val);
        let elat = opt_num(pr, "expected_paleolatitude_deg")?;
        let esig = opt_num(pr, "paleolatitude_sigma_deg").unwrap_or(3.0);
        (elat, esig, provenance_entry("plate_reconstruction", pr_val))
    } else {
        let comp = pm.get("apwp_comparison")?;
        let elat = opt_num(comp, "expected_paleolatitude_deg")?;
        let esig = opt_num(comp, "expected_sigma_deg").unwrap_or(3.0);
        (
            elat,
            esig,
            Value::object([
                ("domain", "plate_reconstruction".into()),
                ("format", "apwp_comparison".into()),
                ("source", opt_str(comp, "model").unwrap_or("APWP").into()),
                ("sha256", sha256_hex(comp.encode().as_bytes()).into()),
            ]),
        )
    };

    let comb = combined_sigma(obs_sig, exp_sig, 2.5);
    let resid = obs_lat - exp_lat;
    let z = resid / comb;
    Some(AuditCheck {
        id: "paleomag-vs-plate-model".into(),
        domains: ["paleomagnetism".into(), "plate_reconstruction".into()],
        summary: format!(
            "Paleomagnetic paleolatitude ({obs_lat:+.2} ± {obs_sig:.2}°) vs. plate reconstruction ({exp_lat:+.2} ± {exp_sig:.2}°)."
        ),
        observed_value: obs_lat,
        observed_sigma: obs_sig,
        expected_value: exp_lat,
        expected_sigma: exp_sig,
        unit: "°",
        residual: resid,
        combined_sigma: comb,
        z_score: z,
        provenance: vec![provenance_entry("paleomagnetism", pm_raw), prov_pr],
        unmodeled_dof: vec![
            "Inclination shallowing in detrital sediments (elongation/inclination factor f < 1)".into(),
            "Allochthonous suspect terrane translation or unrecognized post-magnetization block tilt".into(),
            "Secondary remagnetization overprint not isolated during demagnetization PCA".into(),
        ],
        next_step_test: "Run Tauxe fold/reversal tests, E/I inclination-shallowing check, and alternate plate-ID EarthByte rotation chain comparison".into(),
        next_step_workflow: "palikoi paleomag directions",
        falsification_criterion: format!(
            "Falsify rigid authochthonous plate assignment if post-correction paleolatitude remains > {exp_lat:+.1}° or < {exp_lat:+.1}° outside ±{:.1}° (2σ).",
            2.0 * comb
        ),
    })
}

fn check_isotopes_dry_pt(iso_raw: &Value, pt_raw: &Value) -> Option<AuditCheck> {
    let iso = payload(iso_raw);
    let pt = payload(pt_raw);
    let assumed_dry =
        opt_bool(pt, "assumed_dry").or_else(|| opt_num(pt, "h2o_wt_percent").map(|w| w <= 0.1))?;
    let (obs_val, obs_sig, unit_str, lbl) =
        if let Some(d18o) = opt_num(iso, "delta18o_shift_permil") {
            (
                d18o,
                opt_num(iso, "delta18o_sigma_permil").unwrap_or(0.5),
                "‰",
                "δ18O fluid–rock shift",
            )
        } else {
            let wr = opt_num(iso, "water_rock_ratio")?;
            (
                wr,
                opt_num(iso, "water_rock_sigma").unwrap_or(0.1),
                "ratio",
                "Water/rock mass ratio",
            )
        };

    let (exp_val, exp_sig) = if assumed_dry {
        (0.0, 0.25 * obs_sig.max(0.2))
    } else {
        (obs_val, obs_sig)
    };
    let comb = combined_sigma(obs_sig, exp_sig, 0.2);
    let resid = obs_val - exp_val;
    let z = resid / comb;
    Some(AuditCheck {
        id: "isotopes-vs-dry-petrology".into(),
        domains: ["isotopes".into(), "pt_history".into()],
        summary: if assumed_dry {
            format!(
                "Isotopic fluid-interaction signal ({lbl} = {obs_val:+.2} ± {obs_sig:.2} {unit_str}) conflicts with dry/closed-system petrological assumption."
            )
        } else {
            format!(
                "Isotopic fluid-interaction signal ({lbl} = {obs_val:+.2} ± {obs_sig:.2} {unit_str}) aligns with hydrous open-system petrological model."
            )
        },
        observed_value: obs_val,
        observed_sigma: obs_sig,
        expected_value: exp_val,
        expected_sigma: exp_sig,
        unit: unit_str,
        residual: resid,
        combined_sigma: comb,
        z_score: z,
        provenance: vec![
            provenance_entry("isotopes", iso_raw),
            provenance_entry("pt_history", pt_raw),
        ],
        unmodeled_dof: vec![
            "Externally buffered hydrothermal or metamorphic volatile infiltration (aH2O < 1 or high W/R)".into(),
            "Prograde vs. retrograde fluid channeling along shear zones altering solidus/breakdown curves".into(),
        ],
        next_step_test: "Couple Taylor open/closed water–rock δ18O trajectories with hydrous phase-equilibria water-saturation sweep".into(),
        next_step_workflow: "palikoi isotopes stable",
        falsification_criterion: format!(
            "Falsify dry closed-system petrogenesis when {lbl} = {obs_val:+.2} ± {obs_sig:.2} {unit_str} exceeds protolith variability (> 3σ)."
        ),
    })
}

fn check_fault_seismicity(st_raw: &Value, seis_raw: &Value) -> Option<AuditCheck> {
    let st = payload(st_raw);
    let seis = payload(seis_raw);
    let ts = opt_num(st, "slip_tendency").or_else(|| {
        opt_nested(st, "stress_evaluation", "max_slip_tendency").and_then(Value::number)
    })?;
    let sig_ts = opt_num(st, "slip_tendency_sigma").unwrap_or(0.06);
    let mu = opt_num(st, "friction_coefficient").unwrap_or(0.6);
    let events = opt_num(seis, "observed_events")
        .or_else(|| opt_num(seis, "total_events"))
        .unwrap_or(0.0);
    let bg = opt_num(seis, "expected_background_events").unwrap_or(2.0);
    let sig_ev = opt_num(seis, "events_sigma").unwrap_or(1.5);
    let active_obs = opt_bool(seis, "active_slip_observed").unwrap_or(events > bg + 2.0 * sig_ev);

    let fault_name = opt_str(st, "fault_name").unwrap_or("mapped fault");
    let (z, summary, dof, test, crit) = if ts < mu && active_obs {
        let z = (mu - ts) / sig_ts.max(0.02);
        (
            z,
            format!(
                "Active seismicity ({events:.0} events) occurs on {fault_name} despite sub-critical slip tendency Ts={ts:.2} ± {sig_ts:.2} < μ={mu:.2}."
            ),
            vec![
                "Near-lithostatic suprahydrostatic pore-fluid pressure (λ > 0.65) reducing effective normal stress".into(),
                "Low-friction phyllosilicate fault gouge (μ ≈ 0.25–0.40) or local stress rotation".into(),
            ],
            "Invert focal mechanisms on active segment and test fluid-pressure factor λ in 3D Mohr slip tendency",
            format!("Falsify hydrostatic Byerlee friction (μ={mu:.2}) if elevated seismicity matches Ts={ts:.2} only at λ ≥ 0.7 or μ ≤ {ts:.2}."),
        )
    } else if ts > mu && !active_obs {
        let z = (ts - mu) / sig_ts.max(0.02);
        (
            z,
            format!(
                "High slip tendency on {fault_name} (Ts={ts:.2} ± {sig_ts:.2} > μ={mu:.2}) contrasts with seismic quiescence ({events:.0} events)."
            ),
            vec![
                "Late-interseismic fault locking / healing cohesion or velocity-strengthening aseismic creep".into(),
                "Short seismic catalog duration relative to fault recurrence interval".into(),
            ],
            "Compare catalog completeness duration against GNSS strain-rate accumulation along fault trace",
            format!("Falsify aseismic stress-shadow hypothesis if GNSS shows creep or paleo-trenching finds Holocene rupture at Ts={ts:.2}."),
        )
    } else {
        let z = ((ts - mu).abs() / sig_ts.max(0.02)).min(1.5);
        (
            z,
            format!(
                "Fault slip tendency (Ts={ts:.2} ± {sig_ts:.2} vs. μ={mu:.2}) agrees with observed catalog activity ({events:.0} events, active={active_obs})."
            ),
            Vec::new(),
            "Verify paleostress shear-sense residuals across additional fault-slip measurements",
            "Re-evaluate if catalog seismicity jumps significantly relative to predicted background rates.".into(),
        )
    };

    Some(AuditCheck {
        id: "fault-slip-tendency-vs-seismicity".into(),
        domains: ["structural".into(), "seismicity".into()],
        summary,
        observed_value: ts,
        observed_sigma: sig_ts,
        expected_value: mu,
        expected_sigma: 0.05,
        unit: "ratio",
        residual: ts - mu,
        combined_sigma: sig_ts.max(0.02),
        z_score: z,
        provenance: vec![
            provenance_entry("structural", st_raw),
            provenance_entry("seismicity", seis_raw),
        ],
        unmodeled_dof: dof,
        next_step_test: test.into(),
        next_step_workflow: "palikoi structural paleostress",
        falsification_criterion: crit,
    })
}

fn check_geochron_map(gc_raw: &Value, map_raw: &Value) -> Option<AuditCheck> {
    let gc = payload(gc_raw);
    let map = payload(map_raw);
    let min_age = opt_num(map, "min_age_ma")?;
    let sig_map = opt_num(map, "age_sigma_ma").unwrap_or(1.5);
    let unit_lbl = opt_str(map, "unit_code")
        .or_else(|| opt_str(map, "unit_name"))
        .unwrap_or("mapped unit");

    let (obs_age, obs_sig, age_kind) = if let Some(mda) = opt_num(gc, "mda_ma") {
        (
            mda,
            opt_num(gc, "mda_sigma_ma").unwrap_or(1.0),
            "detrital MDA",
        )
    } else {
        let cryst = opt_num(gc, "crystallization_age_ma")
            .or_else(|| opt_nested(gc, "statistics", "mean_age_ma").and_then(Value::number))
            .or_else(|| opt_nested(gc, "york", "isochron_age_ma").and_then(Value::number))?;
        let sig = opt_num(gc, "crystallization_sigma_ma")
            .or_else(|| {
                opt_nested(gc, "statistics", "expanded_2sigma_ma")
                    .and_then(Value::number)
                    .map(|s| s * 0.5)
            })
            .unwrap_or(1.0);
        (cryst, sig, "dated horizon")
    };

    let comb = combined_sigma(obs_sig, sig_map, 1.0);
    let resid = min_age - obs_age;
    let max_age = opt_num(map, "max_age_ma");
    let z = if obs_age < min_age {
        (min_age - obs_age) / comb
    } else if let Some(max_a) = max_age.filter(|m| obs_age > *m) {
        (obs_age - max_a) / comb
    } else {
        0.0
    };

    Some(AuditCheck {
        id: "geochronology-vs-map-unit".into(),
        domains: ["geochronology".into(), "geological_map".into()],
        summary: format!(
            "{age_kind} ({obs_age:.2} ± {obs_sig:.2} Ma) compared against mapped unit {unit_lbl} minimum boundary ({min_age:.2} Ma)."
        ),
        observed_value: obs_age,
        observed_sigma: obs_sig,
        expected_value: min_age,
        expected_sigma: sig_map,
        unit: "Ma",
        residual: resid,
        combined_sigma: comb,
        z_score: z,
        provenance: vec![
            provenance_entry("geochronology", gc_raw),
            provenance_entry("geological_map", map_raw),
        ],
        unmodeled_dof: vec![
            "Pb loss / metamict zircon bias or unrecognized younger tectonic sliver within mapped unit".into(),
            "Map-unit stratigraphic correlation error across poorly exposed contact".into(),
        ],
        next_step_test: "Filter concordant U–Pb grains and re-compute weighted mean MDA / Discordia intercept".into(),
        next_step_workflow: "palikoi geochron summary",
        falsification_criterion: format!(
            "Falsify assigned stratigraphy for {unit_lbl} if youngest coherent grain population persists younger than {min_age:.2} Ma after Pb-loss screening."
        ),
    })
}

fn check_thermal_pt(th_raw: &Value, pt_raw: &Value) -> Option<AuditCheck> {
    let th = payload(th_raw);
    let pt = payload(pt_raw);
    let obs_q = opt_num(th, "surface_heat_flow_mw_m2")?;
    let sig_q = opt_num(th, "heat_flow_sigma_mw_m2").unwrap_or(6.0);
    let t_peak = opt_num(pt, "peak_temp_c")?;
    let p_peak = opt_num(pt, "peak_pressure_gpa")?;
    if p_peak <= 0.05 {
        return None;
    }
    let k = opt_num(th, "conductivity_w_m_k").unwrap_or(2.5);
    let depth_m = (p_peak * 1e9) / (CRUSTAL_DENSITY_KG_M3 * GRAVITY_M_S2);
    let pred_q = k * (t_peak - 15.0) / depth_m * 1000.0;
    let sig_t = opt_num(pt, "peak_temp_sigma_c").unwrap_or(25.0);
    let sig_pred = (k * sig_t / depth_m * 1000.0).max(5.0);
    let comb = combined_sigma(sig_q, sig_pred, 5.0);
    let resid = obs_q - pred_q;
    let z = resid / comb;
    Some(AuditCheck {
        id: "thermal-vs-pt-gradient".into(),
        domains: ["thermal".into(), "pt_history".into()],
        summary: format!(
            "Observed heat flow ({obs_q:.1} ± {sig_q:.1} mW/m²) vs. steady conductive lithostatic P–T estimate ({pred_q:.1} ± {sig_pred:.1} mW/m² at {p_peak:.2} GPa, {t_peak:.0} °C)."
        ),
        observed_value: obs_q,
        observed_sigma: sig_q,
        expected_value: pred_q,
        expected_sigma: sig_pred,
        unit: "mW/m2",
        residual: resid,
        combined_sigma: comb,
        z_score: z,
        provenance: vec![
            provenance_entry("thermal", th_raw),
            provenance_entry("pt_history", pt_raw),
        ],
        unmodeled_dof: vec![
            "Transient advection during rapid exhumation or secular basal heat-flux decay".into(),
            "Upper-crustal radiogenic heat production heterogeneity A(x,z)".into(),
        ],
        next_step_test:
            "Run 2D heterogeneous k/A thermal inversion with held-out borehole heat-flow validation"
                .into(),
        next_step_workflow: "palikoi section invert-thermal",
        falsification_criterion: format!(
            "Falsify steady conductive equivalence if coupled thermal inversion still leaves > {:.1} mW/m² residual at holdout stations.",
            2.0 * comb
        ),
    })
}

fn check_qa(qa_raw: &Value) -> Option<AuditCheck> {
    let qa = payload(qa_raw);
    let blockers = opt_nested(qa, "summary", "blockers")
        .and_then(Value::u64)
        .or_else(|| qa.get("blockers").and_then(Value::u64))?;
    let obs = blockers as f64;
    let sig = 0.25;
    let z = obs / sig;
    Some(AuditCheck {
        id: "qa-blockers-vs-models".into(),
        domains: ["qa_report".into(), "modeling_inputs".into()],
        summary: format!(
            "Input dataset QA gate reports {blockers} blocker finding(s) prior to physical modeling."
        ),
        observed_value: obs,
        observed_sigma: sig,
        expected_value: 0.0,
        expected_sigma: 0.0,
        unit: "count",
        residual: obs,
        combined_sigma: sig,
        z_score: z,
        provenance: vec![provenance_entry("qa_report", qa_raw)],
        unmodeled_dof: vec![
            "Charge-balance / oxide-closure failures, censored <DL bias, or coordinate/CRS misregistration in raw table".into(),
        ],
        next_step_test: "Inspect flagged QA blocker rows, re-verify analytical closure and CRS pins, and re-run audit".into(),
        next_step_workflow: "palikoi qa check",
        falsification_criterion: "Resolve every QA blocker before promoting downstream model outputs to publication claims.".into(),
    })
}

fn check_geodesy_seismicity(geo_raw: &Value, seis_raw: &Value) -> Option<AuditCheck> {
    let geo = payload(geo_raw);
    let seis = payload(seis_raw);
    let strain = opt_num(geo, "max_strain_rate_nstr_yr")
        .or_else(|| geo.get("max_shear_strain_nstr_yr").and_then(Value::number))?;
    let sig_s = opt_num(geo, "strain_sigma_nstr_yr").unwrap_or(15.0);
    let events = opt_num(seis, "observed_events").or_else(|| opt_num(seis, "total_events"))?;
    let expected_rate = opt_num(seis, "expected_background_events").unwrap_or(2.0);
    let comb = combined_sigma(sig_s, 15.0, 15.0);
    let z = if strain > 100.0 && events <= 1.0 {
        (strain - 100.0) / comb + 2.5
    } else if strain < 5.0 && events > expected_rate + 20.0 {
        (events - expected_rate) / 10.0
    } else {
        0.5
    };
    Some(AuditCheck {
        id: "geodesy-vs-seismicity".into(),
        domains: ["geodesy".into(), "seismicity".into()],
        summary: format!(
            "GNSS maximum strain rate ({strain:.1} ± {sig_s:.1} nstr/yr) vs. observed seismic event count ({events:.0})."
        ),
        observed_value: strain,
        observed_sigma: sig_s,
        expected_value: 100.0,
        expected_sigma: 15.0,
        unit: "nstr/yr",
        residual: strain - 100.0,
        combined_sigma: comb,
        z_score: z,
        provenance: vec![
            provenance_entry("geodesy", geo_raw),
            provenance_entry("seismicity", seis_raw),
        ],
        unmodeled_dof: vec![
            "Elastic interseismic strain deficit accumulating on locked megathrust/crustal fault or distributed aseismic creep".into(),
        ],
        next_step_test: "Compare moment-tensor seismic moment release rate against Kostrov geodetic strain tensor rate".into(),
        next_step_workflow: "palikoi tectonics strain",
        falsification_criterion: "Falsify aseismic creep partitioning if geodetic slip inversion matches locked coseismic deficit.".into(),
    })
}

pub(crate) fn run(request: &Value) -> Result<Value, String> {
    let source = label(request, "source")?;
    let _study_id = opt_str(request, "study_id").unwrap_or(source);
    let z_mod = opt_num(request, "z_moderate_threshold").unwrap_or(2.0);
    let z_maj = opt_num(request, "z_major_threshold").unwrap_or(3.0);
    if !(z_mod > 0.0 && z_maj > z_mod) {
        return Err(
            "Require 0 < z_moderate_threshold < z_major_threshold for consistency classification."
                .into(),
        );
    }

    let mut qa = collect_slot(request, "qa_report")?.raw;
    let mut map = collect_slot(request, "geological_map")?.raw;
    let mut gc = collect_slot(request, "geochronology")?.raw;
    let mut th_chron = collect_slot(request, "thermochronology")?.raw;
    let mut pt = collect_slot(request, "pt_history")?.raw;
    let mut pm = collect_slot(request, "paleomagnetism")?.raw;
    let mut plate = collect_slot(request, "plate_reconstruction")?.raw;
    let mut sec = collect_slot(request, "section_restoration")?.raw;
    let mut grav = collect_slot(request, "gravity")?.raw;
    let mut therm = collect_slot(request, "thermal")?.raw;
    let mut iso = collect_slot(request, "isotopes")?.raw;
    let mut struct_slot = collect_slot(request, "structural")?.raw;
    let mut seis = collect_slot(request, "seismicity")?.raw;
    let mut geo = collect_slot(request, "geodesy")?.raw;

    if let Some(receipts) = request.get("receipts") {
        let Value::Array(items) = receipts else {
            return Err("receipts must be an array of pinned Palikoi receipts.".into());
        };
        let mut slots = [
            ("qa_report", &mut qa),
            ("geological_map", &mut map),
            ("geochronology", &mut gc),
            ("thermochronology", &mut th_chron),
            ("pt_history", &mut pt),
            ("paleomagnetism", &mut pm),
            ("plate_reconstruction", &mut plate),
            ("section_restoration", &mut sec),
            ("gravity", &mut grav),
            ("thermal", &mut therm),
            ("isotopes", &mut iso),
            ("structural", &mut struct_slot),
            ("seismicity", &mut seis),
            ("geodesy", &mut geo),
        ];
        for r in items {
            route_receipt(r, &mut slots)?;
        }
    }

    let mut checks = Vec::new();
    if let (Some(p), Some(t)) = (pt, th_chron)
        && let Some(c) = check_pt_thermochron(p, t)
    {
        checks.push(c);
    }
    if let (Some(s), Some(g)) = (sec, grav)
        && let Some(c) = check_gravity_restoration(s, g)
    {
        checks.push(c);
    }
    if let Some(s) = sec
        && let Some(c) = check_section_balance(s)
    {
        checks.push(c);
    }
    if let Some(p) = pm
        && let Some(c) = check_paleomag_plate(p, plate)
    {
        checks.push(c);
    }
    if let (Some(i), Some(p)) = (iso, pt)
        && let Some(c) = check_isotopes_dry_pt(i, p)
    {
        checks.push(c);
    }
    if let (Some(st), Some(se)) = (struct_slot, seis)
        && let Some(c) = check_fault_seismicity(st, se)
    {
        checks.push(c);
    }
    if let (Some(g), Some(m)) = (gc, map)
        && let Some(c) = check_geochron_map(g, m)
    {
        checks.push(c);
    }
    if let (Some(t), Some(p)) = (therm, pt)
        && let Some(c) = check_thermal_pt(t, p)
    {
        checks.push(c);
    }
    if let Some(q) = qa
        && let Some(c) = check_qa(q)
    {
        checks.push(c);
    }
    if let (Some(g), Some(s)) = (geo, seis)
        && let Some(c) = check_geodesy_seismicity(g, s)
    {
        checks.push(c);
    }

    if checks.is_empty() {
        return Err(
            "Provide at least one compatible cross-disciplinary pair (or qa_report / section_restoration) to audit."
                .into(),
        );
    }

    let mut agreements = Vec::new();
    let mut tensions = Vec::new();
    let mut unmodeled = Vec::new();
    let mut next_steps_raw: Vec<(f64, String, Value)> = Vec::new();

    for c in checks {
        let abs_z = c.z_score.abs();
        let entry_base = |sev: Option<&str>| {
            let mut fields = vec![
                ("id", Value::from(c.id.as_str())),
                (
                    "domains",
                    Value::Array(vec![
                        c.domains[0].as_str().into(),
                        c.domains[1].as_str().into(),
                    ]),
                ),
                ("summary", c.summary.as_str().into()),
                ("observed_value", c.observed_value.into()),
                ("observed_sigma", c.observed_sigma.into()),
                ("expected_value", c.expected_value.into()),
                ("expected_sigma", c.expected_sigma.into()),
                ("unit", c.unit.into()),
                ("residual", c.residual.into()),
                ("combined_sigma", c.combined_sigma.into()),
                ("z_score", c.z_score.into()),
                ("abs_z_score", abs_z.into()),
                ("provenance", Value::Array(c.provenance.clone())),
            ];
            if let Some(s) = sev {
                fields.push(("severity", s.into()));
                fields.push((
                    "unmodeled_degrees_of_freedom",
                    Value::Array(c.unmodeled_dof.iter().map(|d| d.as_str().into()).collect()),
                ));
            }
            Value::object(fields)
        };

        if abs_z <= z_mod {
            agreements.push(entry_base(None));
        } else {
            let sev = if abs_z > z_maj { "major" } else { "moderate" };
            tensions.push(entry_base(Some(sev)));
            for dof in &c.unmodeled_dof {
                unmodeled.push(Value::object([
                    ("tension_id", c.id.as_str().into()),
                    ("hypothesis", dof.as_str().into()),
                ]));
            }
            let step = Value::object([
                ("tension_id", c.id.as_str().into()),
                ("severity", sev.into()),
                ("priority_sigma", abs_z.into()),
                ("recommended_test", c.next_step_test.as_str().into()),
                ("palikoi_workflow", c.next_step_workflow.into()),
                (
                    "falsification_criterion",
                    c.falsification_criterion.as_str().into(),
                ),
            ]);
            next_steps_raw.push((abs_z, c.id.clone(), step));
        }
    }

    next_steps_raw.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let ranked_next_steps: Vec<Value> = next_steps_raw
        .into_iter()
        .enumerate()
        .map(|(idx, (_, _, mut obj))| {
            if let Value::Object(fields) = &mut obj {
                fields.insert("rank".into(), ((idx + 1) as f64).into());
            }
            obj
        })
        .collect();

    let status = if tensions.is_empty() {
        "consistent"
    } else if tensions
        .iter()
        .any(|t| opt_str(t, "severity") == Some("major"))
    {
        "major_tensions"
    } else {
        "moderate_tensions"
    };

    let consistency_svg = render_svg(&agreements, &tensions, z_mod, z_maj)?;

    let mut req_for_receipt = request.clone();
    if let Value::Object(fields) = &mut req_for_receipt {
        let _ = opt_str(request, "source");
        fields
            .entry("source".to_owned())
            .or_insert_with(|| source.into());
    }

    Ok(crate::research::receipt(
        FORMAT,
        request,
        Value::object([
            (
                "study_id",
                opt_str(request, "study_id").unwrap_or(source).into(),
            ),
            ("overall_status", status.into()),
            (
                "summary",
                Value::object([
                    (
                        "checks_evaluated",
                        ((agreements.len() + tensions.len()) as f64).into(),
                    ),
                    ("agreements", (agreements.len() as f64).into()),
                    ("tensions", (tensions.len() as f64).into()),
                    (
                        "max_sigma_separation",
                        agreements
                            .iter()
                            .chain(tensions.iter())
                            .filter_map(|v| opt_num(v, "abs_z_score"))
                            .fold(0.0_f64, f64::max)
                            .into(),
                    ),
                ]),
            ),
            ("verified_agreements", Value::Array(agreements)),
            ("quantitative_tensions", Value::Array(tensions)),
            ("unmodeled_degrees_of_freedom", Value::Array(unmodeled)),
            (
                "ranked_falsifiable_next_steps",
                Value::Array(ranked_next_steps),
            ),
            ("consistency_svg", consistency_svg.into()),
        ]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;

    #[test]
    fn concordant_multidomain_study_reports_verified_agreements_only() {
        let req = parse(
            r#"{
                "source": "Concordant Alpine benchmark",
                "qa_report": {"summary": {"blockers": 0}, "source": "QA"},
                "pt_history": {"peak_temp_c": 520.0, "peak_temp_sigma_c": 20.0, "peak_pressure_gpa": 0.72, "peak_age_ma": 48.0, "peak_age_sigma_ma": 2.0, "assumed_dry": false, "h2o_wt_percent": 3.5},
                "thermochronology": {"chronometer": "muscovite Ar-Ar", "cooling_age_ma": 34.0, "cooling_age_sigma_ma": 1.0, "closure_temp_c": 410.0, "closure_temp_sigma_c": 15.0, "reset_observed": true},
                "section_restoration": {"is_balanced": true, "crustal_thickness_change_km": 6.0, "crustal_thickness_sigma_km": 0.6, "density_contrast_kg_m3": -400.0},
                "gravity": {"bouguer_residual_mgal": -98.0, "bouguer_sigma_mgal": 6.0},
                "paleomagnetism": {"paleolatitude_deg": 32.0, "paleolatitude_sigma_deg": 3.5},
                "plate_reconstruction": {"expected_paleolatitude_deg": 33.5, "paleolatitude_sigma_deg": 2.5},
                "isotopes": {"delta18o_shift_permil": -1.8, "delta18o_sigma_permil": 0.4},
                "structural": {"fault_name": "Main Thrust", "slip_tendency": 0.65, "slip_tendency_sigma": 0.05, "friction_coefficient": 0.60},
                "seismicity": {"observed_events": 18, "expected_background_events": 2, "events_sigma": 2.0, "active_slip_observed": true}
            }"#,
        )
        .unwrap();
        let receipt = run(&req).unwrap();
        assert_eq!(receipt.get("format").unwrap().text(), Some(FORMAT));
        let res = receipt.get("result").unwrap();
        assert_eq!(
            res.get("overall_status").unwrap().text(),
            Some("consistent")
        );
        assert!(matches!(res.get("verified_agreements"), Some(Value::Array(a)) if a.len() == 7));
        assert!(matches!(res.get("quantitative_tensions"), Some(Value::Array(t)) if t.is_empty()));
        assert!(
            res.get("consistency_svg")
                .unwrap()
                .text()
                .unwrap()
                .contains("<svg")
        );
    }

    #[test]
    fn planted_cross_disciplinary_tensions_are_quantified_and_ranked() {
        let req = parse(
            r#"{
                "source": "Synthetic multi-tension study",
                "pt_history": {"peak_temp_c": 620.0, "peak_temp_sigma_c": 20.0, "peak_pressure_gpa": 0.85, "peak_age_ma": 45.0, "peak_age_sigma_ma": 1.5, "assumed_dry": true, "h2o_wt_percent": 0.02},
                "thermochronology": {"chronometer": "apatite (U-Th)/He", "cooling_age_ma": 120.0, "cooling_age_sigma_ma": 3.0, "closure_temp_c": 70.0, "closure_temp_sigma_c": 10.0, "reset_observed": false},
                "section_restoration": {"is_balanced": false, "max_bed_length_mismatch_fraction": 0.14, "crustal_thickness_change_km": 10.0, "crustal_thickness_sigma_km": 0.5, "density_contrast_kg_m3": -400.0},
                "gravity": {"bouguer_residual_mgal": 45.0, "bouguer_sigma_mgal": 5.0},
                "paleomagnetism": {"paleolatitude_deg": 18.0, "paleolatitude_sigma_deg": 3.0},
                "plate_reconstruction": {"expected_paleolatitude_deg": 36.0, "paleolatitude_sigma_deg": 2.0},
                "isotopes": {"delta18o_shift_permil": -6.5, "delta18o_sigma_permil": 0.4},
                "structural": {"fault_name": "Low-Ts Fault", "slip_tendency": 0.35, "slip_tendency_sigma": 0.04, "friction_coefficient": 0.60},
                "seismicity": {"observed_events": 42, "expected_background_events": 3, "events_sigma": 2.0, "active_slip_observed": true}
            }"#,
        )
        .unwrap();
        let receipt = run(&req).unwrap();
        let res = receipt.get("result").unwrap();
        assert_eq!(
            res.get("overall_status").unwrap().text(),
            Some("major_tensions")
        );
        let tensions = match res.get("quantitative_tensions").unwrap() {
            Value::Array(items) => items,
            _ => panic!("expected array"),
        };
        assert_eq!(tensions.len(), 6);
        let steps = match res.get("ranked_falsifiable_next_steps").unwrap() {
            Value::Array(items) => items,
            _ => panic!("expected steps"),
        };
        assert_eq!(steps.len(), 6);
        let p0 = steps[0].get("priority_sigma").unwrap().number().unwrap();
        let p1 = steps[1].get("priority_sigma").unwrap().number().unwrap();
        assert!(p0 >= p1);
        assert!(
            res.get("consistency_svg")
                .unwrap()
                .text()
                .unwrap()
                .contains("pt-vs-thermochronology")
        );
    }

    #[test]
    fn tampered_embedded_receipt_digest_is_rejected() {
        let req = parse(
            r#"{
                "source": "Tamper test",
                "receipts": [
                    {
                        "format": "palikoi-data-quality/1",
                        "request": {"source": "X"},
                        "request_sha256": "0000000000000000000000000000000000000000000000000000000000000000",
                        "result": {"summary": {"blockers": 0}}
                    }
                ]
            }"#,
        )
        .unwrap();
        let err = run(&req).unwrap_err();
        assert!(err.contains("request_sha256"));
    }
}

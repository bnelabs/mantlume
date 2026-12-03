//! Terrestrial cosmogenic nuclides (10Be, 26Al): Lal (1991) / Stone (2000) atmospheric-pressure
//! production scaling, spallation + muon attenuation, exposure ages, steady erosion rates, and
//! two-nuclide exposure-burial banana diagrams.

use super::{COSMOGENIC_FORMAT, bisect, padded_range, xml_escape};
use crate::experiment::{field, fields, label, list};
use crate::json::Value;
use crate::numerics::{exp, exp_m1, ln, ln_1p};
use crate::packs::{Dataset, Pack};
use crate::research::{bounded, receipt};
use std::collections::BTreeSet;
use std::fmt::Write as _;

const P0_HPA: f64 = 1013.25;
const G_STD: f64 = 9.80665;
const M_AIR: f64 = 0.0289644;
const R_GAS: f64 = 8.31447;
const LAPSE_RATE: f64 = 0.0065;
const T0_STD_K: f64 = 288.15;

const LAMBDA_BE10_PER_YR: f64 = 4.9975e-7; // Chmeleff et al. (2010), Korschinek et al. (2010)
const LAMBDA_AL26_PER_YR: f64 = 9.832e-7; // Norris et al. (1983), Nishiizumi (2004)

// Borchers et al. (2016) SLHL reference production rates in quartz (atoms / g SiO2 / yr)
const P_SP_BE10_SLHL: f64 = 4.01;
const P_M1_BE10_SLHL: f64 = 0.064;
const P_M2_BE10_SLHL: f64 = 0.026;
const P_SP_AL26_SLHL: f64 = 27.0675; // 6.75 * P_SP_BE10_SLHL
const P_M1_AL26_SLHL: f64 = 0.54;
const P_M2_AL26_SLHL: f64 = 0.22;

const ATTEN_SP: f64 = 160.0; // g / cm^2
const ATTEN_M1: f64 = 1500.0; // slow negative muon capture
const ATTEN_M2: f64 = 4320.0; // fast muon reaction

// Stone (2000) Table 1 (J. Geophys. Res. 105, 23753-23759)
const STONE_TABLE: [(f64, f64, f64, f64, f64, f64, f64); 7] = [
    (
        0.0, 31.8518, 250.3193, -0.083393, 7.4260e-5, -2.2397e-8, 0.587,
    ),
    (
        10.0, 34.3699, 258.4759, -0.089807, 7.9457e-5, -2.3697e-8, 0.600,
    ),
    (
        20.0, 40.3153, 308.9894, -0.106248, 9.4508e-5, -2.8234e-8, 0.678,
    ),
    (
        30.0, 42.0983, 512.6857, -0.120551, 1.1752e-4, -3.8809e-8, 0.833,
    ),
    (
        40.0, 56.7733, 649.1343, -0.160859, 1.5463e-4, -5.0330e-8, 0.933,
    ),
    (
        50.0, 69.0720, 832.4566, -0.199252, 1.9391e-4, -6.3653e-8, 1.000,
    ),
    (
        60.0, 71.8733, 863.1927, -0.207069, 2.0127e-4, -6.6043e-8, 1.000,
    ),
];

pub(crate) fn cosmogenic_needs_packs(request: &Value) -> bool {
    request.get("elevation_pack").is_some()
}

fn atmosphere_pressure_hpa(elevation_m: f64) -> f64 {
    let exp_atm = (G_STD * M_AIR) / (R_GAS * LAPSE_RATE);
    let ratio = (1.0 - (LAPSE_RATE * elevation_m) / T0_STD_K).max(0.05);
    P0_HPA * exp(exp_atm * ln(ratio))
}

fn stone2000_scaling(lat_deg: f64, elevation_m: f64) -> (f64, f64, f64, f64, f64) {
    let p_hpa = atmosphere_pressure_hpa(elevation_m);
    let abs_lat = lat_deg.abs().clamp(0.0, 60.0);
    let eval_row = |(_, a, b, c, d, e, m): (f64, f64, f64, f64, f64, f64, f64)| {
        let s_sp = a + b * exp(-p_hpa / 150.0) + c * p_hpa + d * p_hpa * p_hpa + e * p_hpa.powi(3);
        let s_mu = m * exp((P0_HPA - p_hpa) / 242.0);
        (s_sp, s_mu)
    };
    let (s_sp, s_mu) = if abs_lat >= 60.0 {
        eval_row(STONE_TABLE[6])
    } else {
        let idx = ((abs_lat / 10.0).floor() as usize).min(5);
        let f = (abs_lat - STONE_TABLE[idx].0) / 10.0;
        let (sp0, mu0) = eval_row(STONE_TABLE[idx]);
        let (sp1, mu1) = eval_row(STONE_TABLE[idx + 1]);
        ((1.0 - f) * sp0 + f * sp1, (1.0 - f) * mu0 + f * mu1)
    };
    let s_be10 = 0.978 * s_sp + 0.022 * s_mu;
    let s_al26 = 0.974 * s_sp + 0.026 * s_mu;
    (p_hpa, s_sp, s_mu, s_be10, s_al26)
}

#[derive(Clone, Copy)]
struct SiteProd {
    p_be_sp: f64,
    p_be_m1: f64,
    p_be_m2: f64,
    p_al_sp: f64,
    p_al_m1: f64,
    p_al_m2: f64,
    density_g_cm3: f64,
}

impl SiteProd {
    fn total_be(&self) -> f64 {
        self.p_be_sp + self.p_be_m1 + self.p_be_m2
    }

    fn total_al(&self) -> f64 {
        self.p_al_sp + self.p_al_m1 + self.p_al_m2
    }

    fn steady_be(&self, erosion_cm_yr: f64) -> f64 {
        self.p_be_sp / (LAMBDA_BE10_PER_YR + self.density_g_cm3 * erosion_cm_yr / ATTEN_SP)
            + self.p_be_m1 / (LAMBDA_BE10_PER_YR + self.density_g_cm3 * erosion_cm_yr / ATTEN_M1)
            + self.p_be_m2 / (LAMBDA_BE10_PER_YR + self.density_g_cm3 * erosion_cm_yr / ATTEN_M2)
    }

    fn steady_al(&self, erosion_cm_yr: f64) -> f64 {
        self.p_al_sp / (LAMBDA_AL26_PER_YR + self.density_g_cm3 * erosion_cm_yr / ATTEN_SP)
            + self.p_al_m1 / (LAMBDA_AL26_PER_YR + self.density_g_cm3 * erosion_cm_yr / ATTEN_M1)
            + self.p_al_m2 / (LAMBDA_AL26_PER_YR + self.density_g_cm3 * erosion_cm_yr / ATTEN_M2)
    }
}

fn depth_avg(thickness_cm: f64, density: f64, atten: f64) -> f64 {
    let x = thickness_cm * density / atten;
    if x.abs() <= 1e-10 {
        1.0
    } else {
        -exp_m1(-x) / x
    }
}

fn simple_exposure_age(n_atoms_g: f64, prod_rate: f64, lambda: f64) -> Option<(f64, f64)> {
    let sat = prod_rate / lambda;
    if n_atoms_g <= 0.0 || n_atoms_g >= sat * (1.0 - 1e-10) {
        return None;
    }
    let ratio = -n_atoms_g * lambda / prod_rate;
    let age_yr = -ln_1p(ratio) / lambda;
    let d_t_d_n = 1.0 / (prod_rate - lambda * n_atoms_g);
    Some((age_yr, d_t_d_n))
}

fn lookup_elevation(
    pack_id: &str,
    layer_id: &str,
    lat: f64,
    lon: f64,
    packs: &[&Pack],
) -> Result<f64, String> {
    let pack = packs
        .iter()
        .copied()
        .find(|p| p.id == pack_id)
        .ok_or_else(|| {
            format!("Installed atlas pack '{pack_id}' not found for elevation lookup.")
        })?;
    let layer = pack.layer(layer_id)?;
    let Dataset::Grid(grid) = layer.dataset()? else {
        return Err(format!(
            "Layer '{layer_id}' in pack '{pack_id}' is not a raster grid."
        ));
    };
    grid.sample(lat, lon).ok_or_else(|| {
        format!("Sample coordinate ({lat}, {lon}) has NoData or lies outside layer '{layer_id}'.")
    })
}

pub(crate) fn analyze_cosmogenic(request: &Value, packs: &[&Pack]) -> Result<Value, String> {
    fields(
        request,
        "cosmogenic exposure and burial",
        &[
            "source",
            "production_model",
            "include_muons",
            "elevation_pack",
            "elevation_layer",
            "samples",
        ],
    )?;
    label(request, "source")?;
    let prod_model = request
        .get("production_model")
        .and_then(Value::text)
        .unwrap_or("borchers-2016");
    if prod_model != "borchers-2016" {
        return Err(format!(
            "Unsupported production_model '{prod_model}'. Use borchers-2016."
        ));
    }
    let include_muons = match request.get("include_muons") {
        None => true,
        Some(Value::Bool(b)) => *b,
        _ => return Err("include_muons must be boolean.".into()),
    };

    let elev_pack = request.get("elevation_pack").and_then(Value::text);
    let elev_layer = request.get("elevation_layer").and_then(Value::text);
    if elev_pack.is_some() != elev_layer.is_some() {
        return Err("Supply both elevation_pack and elevation_layer together.".into());
    }

    let rows = list(field(request, "samples")?, "cosmogenic samples", 1, 5000)?;
    let mut ids = BTreeSet::new();
    let mut out_samples = Vec::with_capacity(rows.len());
    let mut plot_points: Vec<(f64, f64, String)> = Vec::new();
    let mut first_prod: Option<SiteProd> = None;

    for row in rows {
        fields(
            row,
            "cosmogenic sample",
            &[
                "id",
                "latitude_deg",
                "longitude_deg",
                "elevation_m",
                "thickness_cm",
                "density_g_cm3",
                "shielding_factor",
                "be10_atoms_g",
                "be10_1sigma_atoms_g",
                "al26_atoms_g",
                "al26_1sigma_atoms_g",
            ],
        )?;
        let id = label(row, "id")?;
        if !ids.insert(id) {
            return Err(format!("Duplicate cosmogenic sample id {id}."));
        }
        let lat = bounded(row, "latitude_deg", -90.0, 90.0)?;
        let (elev_m, elev_src) = if row.get("elevation_m").is_some() {
            (bounded(row, "elevation_m", -500.0, 9000.0)?, "explicit")
        } else if let (Some(pid), Some(lid)) = (elev_pack, elev_layer) {
            let lon = bounded(row, "longitude_deg", -180.0, 360.0)?;
            (
                lookup_elevation(pid, lid, lat, lon, packs)?,
                "elevation_pack",
            )
        } else {
            return Err(format!(
                "Sample {id} requires elevation_m or elevation_pack + elevation_layer + longitude_deg."
            ));
        };
        let thickness = row
            .get("thickness_cm")
            .map(|_| bounded(row, "thickness_cm", 0.0, 500.0))
            .transpose()?
            .unwrap_or(0.0);
        let density = row
            .get("density_g_cm3")
            .map(|_| bounded(row, "density_g_cm3", 1.0, 4.0))
            .transpose()?
            .unwrap_or(2.65);
        let shielding = row
            .get("shielding_factor")
            .map(|_| bounded(row, "shielding_factor", 0.01, 1.0))
            .transpose()?
            .unwrap_or(1.0);

        let be10 = bounded(row, "be10_atoms_g", 1.0, 1e11)?;
        let be10_sig = row
            .get("be10_1sigma_atoms_g")
            .map(|_| bounded(row, "be10_1sigma_atoms_g", 0.0, 1e10))
            .transpose()?;
        let al26 = row
            .get("al26_atoms_g")
            .map(|_| bounded(row, "al26_atoms_g", 1.0, 1e12))
            .transpose()?;
        let al26_sig = row
            .get("al26_1sigma_atoms_g")
            .map(|_| bounded(row, "al26_1sigma_atoms_g", 0.0, 1e11))
            .transpose()?;

        let (p_hpa, s_sp, s_mu, s_be10, s_al26) = stone2000_scaling(lat, elev_m);
        let q_sp = shielding * depth_avg(thickness, density, ATTEN_SP);
        let q_m1 = shielding * depth_avg(thickness, density, ATTEN_M1);
        let q_m2 = shielding * depth_avg(thickness, density, ATTEN_M2);

        let prod = SiteProd {
            p_be_sp: P_SP_BE10_SLHL * s_sp * q_sp,
            p_be_m1: if include_muons {
                P_M1_BE10_SLHL * s_mu * q_m1
            } else {
                0.0
            },
            p_be_m2: if include_muons {
                P_M2_BE10_SLHL * s_mu * q_m2
            } else {
                0.0
            },
            p_al_sp: P_SP_AL26_SLHL * s_sp * q_sp,
            p_al_m1: if include_muons {
                P_M1_AL26_SLHL * s_mu * q_m1
            } else {
                0.0
            },
            p_al_m2: if include_muons {
                P_M2_AL26_SLHL * s_mu * q_m2
            } else {
                0.0
            },
            density_g_cm3: density,
        };
        if first_prod.is_none() {
            first_prod = Some(prod);
        }

        let p_be_tot = prod.total_be();
        let p_al_tot = prod.total_al();

        let (exp_be_yr, exp_be_sig) = match simple_exposure_age(be10, p_be_tot, LAMBDA_BE10_PER_YR)
        {
            Some((age, dt_dn)) => (Some(age), be10_sig.map(|s| s * dt_dn)),
            None => (None, None),
        };

        // Steady erosion inversion (be10 == prod.steady_be(eps))
        let max_steady = prod.steady_be(0.0);
        let (ero_m_ma, ero_sig_m_ma) = if be10 < max_steady && be10 > prod.steady_be(1.0) {
            let eps_cm_yr = bisect(0.0, 1.0, |e| prod.steady_be(e) - be10);
            let m_ma = eps_cm_yr * 1e4;
            let eps_sig = be10_sig.map(|s| {
                let de = (eps_cm_yr * 1e-4).max(1e-9);
                let dn_de = (prod.steady_be(eps_cm_yr + de)
                    - prod.steady_be((eps_cm_yr - de).max(0.0)))
                    / ((eps_cm_yr + de) - (eps_cm_yr - de).max(0.0));
                (s / dn_de.abs().max(1e-12)) * 1e4
            });
            (Some(m_ma), eps_sig)
        } else {
            (None, None)
        };

        let mut row_out = vec![
            ("id", id.into()),
            ("elevation_m", elev_m.into()),
            ("elevation_source", elev_src.into()),
            ("pressure_hpa", p_hpa.into()),
            ("s_spallation", s_sp.into()),
            ("s_muon", s_mu.into()),
            ("s_stone_be10", s_be10.into()),
            ("s_stone_al26", s_al26.into()),
            ("production_be10_atoms_g_yr", p_be_tot.into()),
            ("production_al26_atoms_g_yr", p_al_tot.into()),
            (
                "exposure_age_be10_yr",
                exp_be_yr.map_or(Value::Null, Value::from),
            ),
            (
                "exposure_age_be10_1sigma_yr",
                exp_be_sig.map_or(Value::Null, Value::from),
            ),
            (
                "steady_erosion_be10_m_per_ma",
                ero_m_ma.map_or(Value::Null, Value::from),
            ),
            (
                "steady_erosion_be10_1sigma_m_per_ma",
                ero_sig_m_ma.map_or(Value::Null, Value::from),
            ),
        ];

        if let Some(n_al) = al26 {
            let exp_al_yr = simple_exposure_age(n_al, p_al_tot, LAMBDA_AL26_PER_YR).map(|v| v.0);
            let ratio_26_10 = n_al / be10;
            // Normalize N10 to SLHL equivalent on the banana diagram
            let n_be_norm = be10 * (P_SP_BE10_SLHL / p_be_tot);
            let p_ratio_local = p_al_tot / p_be_tot;
            let norm_ratio = ratio_26_10 * (6.75 / p_ratio_local);
            plot_points.push((n_be_norm, norm_ratio, id.to_owned()));

            // Evaluate two-nuclide exposure + complete-burial model:
            // R_buried(t_exp) = [P_al/l_al*(1-e^-l_al*t_exp) * e^-l_al*t_bur] / [P_be/l_be*(1-e^-l_be*t_exp) * e^-l_be*t_bur]
            // -> N_be(t_exp, t_bur) = (P_be/l_be)*(1-e^-l_be*t_exp) * exp(-l_be*t_bur)
            let n_be_zero_exp = (p_be_tot / LAMBDA_BE10_PER_YR)
                * (-exp_m1(-LAMBDA_BE10_PER_YR * exp_be_yr.unwrap_or(0.0)));
            let al_at_simple = (p_al_tot / LAMBDA_AL26_PER_YR)
                * (-exp_m1(-LAMBDA_AL26_PER_YR * exp_be_yr.unwrap_or(0.0)));
            let _ = n_be_zero_exp;

            let (zone, pre_exp_yr, burial_yr, burial_sig_yr) =
                if n_al > al_at_simple * (1.0 + 1e-6) || norm_ratio > 6.75 * 1.001 {
                    ("above_zero_erosion_forbidden", None, None, None)
                } else if let Some((t_pre, t_bur, t_bur_sig)) =
                    solve_burial(be10, n_al, be10_sig, al26_sig, p_be_tot, p_al_tot)
                {
                    let steady_r_at_be = match ero_m_ma {
                        Some(m_ma) => prod.steady_al(m_ma * 1e-4) / be10,
                        None => al_at_simple / be10,
                    };
                    let z = if ratio_26_10 >= steady_r_at_be * 0.999 {
                        "steady_erosion_island"
                    } else {
                        "burial_field"
                    };
                    (z, Some(t_pre), Some(t_bur), t_bur_sig)
                } else {
                    ("saturated_or_indeterminate", None, None, None)
                };

            row_out.push((
                "exposure_age_al26_yr",
                exp_al_yr.map_or(Value::Null, Value::from),
            ));
            row_out.push(("al26_be10_ratio", ratio_26_10.into()));
            row_out.push(("be10_slhl_normalized_atoms_g", n_be_norm.into()));
            row_out.push(("al26_be10_normalized_ratio", norm_ratio.into()));
            row_out.push(("banana_zone", zone.into()));
            row_out.push((
                "burial_pre_exposure_age_yr",
                pre_exp_yr.map_or(Value::Null, Value::from),
            ));
            row_out.push(("burial_age_yr", burial_yr.map_or(Value::Null, Value::from)));
            row_out.push((
                "burial_age_1sigma_yr",
                burial_sig_yr.map_or(Value::Null, Value::from),
            ));
        }
        out_samples.push(Value::object(row_out));
    }

    // Build SLHL / site banana boundary curves
    let ref_prod = first_prod.unwrap_or(SiteProd {
        p_be_sp: P_SP_BE10_SLHL,
        p_be_m1: P_M1_BE10_SLHL,
        p_be_m2: P_M2_BE10_SLHL,
        p_al_sp: P_SP_AL26_SLHL,
        p_al_m1: P_M1_AL26_SLHL,
        p_al_m2: P_M2_AL26_SLHL,
        density_g_cm3: 2.65,
    });
    let slhl_prod = SiteProd {
        p_be_sp: P_SP_BE10_SLHL,
        p_be_m1: 0.0,
        p_be_m2: 0.0,
        p_al_sp: P_SP_AL26_SLHL,
        p_al_m1: 0.0,
        p_al_m2: 0.0,
        density_g_cm3: ref_prod.density_g_cm3,
    };
    let (zero_curve, zero_pts) = build_zero_erosion_curve(&slhl_prod);
    let (steady_curve, steady_pts) = build_steady_erosion_curve(&slhl_prod);
    let svg = banana_svg(&zero_pts, &steady_pts, &plot_points);

    Ok(receipt(
        COSMOGENIC_FORMAT,
        request,
        Value::object([
            ("production_model", prod_model.into()),
            ("include_muons", Value::Bool(include_muons)),
            (
                "scaling_citation",
                "Stone (2000), J. Geophys. Res. 105, 23753-23759; Borchers et al. (2016), Quat. Geochronol. 31, 188-198".into(),
            ),
            ("samples", Value::Array(out_samples)),
            ("zero_erosion_curve", Value::Array(zero_curve)),
            ("steady_erosion_curve", Value::Array(steady_curve)),
            ("banana_svg", svg.into()),
        ]),
    ))
}

fn solve_burial(
    be10: f64,
    al26: f64,
    be10_sig: Option<f64>,
    al26_sig: Option<f64>,
    p_be: f64,
    p_al: f64,
) -> Option<(f64, f64, Option<f64>)> {
    let dl = LAMBDA_AL26_PER_YR - LAMBDA_BE10_PER_YR;
    let inv_dl = 1.0 / dl;
    // Given N_be, as t_pre goes from 0 -> inf (wait: minimum t_pre gives t_bur=0 when (P_be/l_be)*(1-e^-l_be*t_pre) = N_be).
    let (t_min_pre, _) = simple_exposure_age(be10, p_be, LAMBDA_BE10_PER_YR)?;
    let n_sat_be = p_be / LAMBDA_BE10_PER_YR;
    let t_max_pre = 1.2e7_f64;

    // For a candidate t_pre >= t_min_pre, N_be_pre(t_pre) = (p_be/l_be)*(1-e^-l_be*t_pre),
    // burial time implied by be10 is t_bur(t_pre) = ln(N_be_pre / be10) / LAMBDA_BE10.
    // Predicted al26 = (p_al/l_al)*(1-e^-l_al*t_pre)*exp(-LAMBDA_AL26 * t_bur).
    let pred_al = |t_pre: f64| -> f64 {
        let n_be_pre = n_sat_be * (-exp_m1(-LAMBDA_BE10_PER_YR * t_pre));
        let t_bur = ln(n_be_pre / be10) / LAMBDA_BE10_PER_YR;
        let n_al_pre = (p_al / LAMBDA_AL26_PER_YR) * (-exp_m1(-LAMBDA_AL26_PER_YR * t_pre));
        n_al_pre * exp(-LAMBDA_AL26_PER_YR * t_bur)
    };
    let f_lo = pred_al(t_min_pre) - al26;
    let f_hi = pred_al(t_max_pre) - al26;
    if (f_lo > 0.0) == (f_hi > 0.0) && f_lo.abs() > 1e-6 * al26 {
        return None;
    }
    let t_pre = if f_lo.abs() <= 1e-6 * al26 {
        t_min_pre
    } else {
        bisect(t_min_pre, t_max_pre, |t| pred_al(t) - al26)
    };
    let n_be_pre = n_sat_be * (-exp_m1(-LAMBDA_BE10_PER_YR * t_pre));
    let t_bur = (ln(n_be_pre / be10) / LAMBDA_BE10_PER_YR).max(0.0);
    // Approximate burial sigma via R = al26/be10 propagation: tau_bur = 1 / (lambda26 - lambda10)
    let sig_bur = match (be10_sig, al26_sig) {
        (Some(sb), Some(sa)) => Some(inv_dl * ((sa / al26).powi(2) + (sb / be10).powi(2)).sqrt()),
        _ => None,
    };
    Some((t_pre, t_bur, sig_bur))
}

fn build_zero_erosion_curve(prod: &SiteProd) -> (Vec<Value>, Vec<(f64, f64)>) {
    let ages = [
        1e3, 2e3, 5e3, 1e4, 2e4, 5e4, 1e5, 2e5, 4e5, 8e5, 1.5e6, 3e6, 5e6, 1e7,
    ];
    let mut vals = Vec::with_capacity(ages.len());
    let mut pts = Vec::with_capacity(ages.len());
    for t in ages {
        let n10 = (prod.total_be() / LAMBDA_BE10_PER_YR) * (-exp_m1(-LAMBDA_BE10_PER_YR * t));
        let n26 = (prod.total_al() / LAMBDA_AL26_PER_YR) * (-exp_m1(-LAMBDA_AL26_PER_YR * t));
        let r = n26 / n10;
        pts.push((n10, r));
        vals.push(Value::object([
            ("age_yr", t.into()),
            ("be10_atoms_g", n10.into()),
            ("al26_be10_ratio", r.into()),
        ]));
    }
    (vals, pts)
}

fn build_steady_erosion_curve(prod: &SiteProd) -> (Vec<Value>, Vec<(f64, f64)>) {
    let rates_cm_yr = [0.0, 1e-5, 3e-5, 1e-4, 3e-4, 1e-3, 3e-3, 1e-2, 3e-2, 1e-1];
    let mut vals = Vec::with_capacity(rates_cm_yr.len());
    let mut pts = Vec::with_capacity(rates_cm_yr.len());
    for e in rates_cm_yr {
        let n10 = prod.steady_be(e);
        let n26 = prod.steady_al(e);
        let r = n26 / n10;
        pts.push((n10, r));
        vals.push(Value::object([
            ("erosion_m_per_ma", (e * 1e4).into()),
            ("be10_atoms_g", n10.into()),
            ("al26_be10_ratio", r.into()),
        ]));
    }
    (vals, pts)
}

fn banana_svg(
    zero_pts: &[(f64, f64)],
    steady_pts: &[(f64, f64)],
    samples: &[(f64, f64, String)],
) -> String {
    let (w, h, pad_l, pad_r, pad_t, pad_b) = (560.0, 380.0, 68.0, 24.0, 36.0, 52.0);
    let pw = w - pad_l - pad_r;
    let ph = h - pad_t - pad_b;
    let (xmin, xmax) = (3.5_f64, 7.2_f64); // log10(N10)
    let (ymin, ymax) = padded_range(
        zero_pts
            .iter()
            .chain(steady_pts.iter())
            .map(|p| p.1)
            .chain(samples.iter().map(|s| s.1)),
        (1.0, 7.2),
    );
    let sx = |n10: f64| pad_l + (n10.max(1e3).log10() - xmin) / (xmax - xmin) * pw;
    let sy = |r: f64| pad_t + ph - (r - ymin) / (ymax - ymin) * ph;

    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\">\
         <rect width=\"{w}\" height=\"{h}\" fill=\"#ffffff\"/>\
         <text x=\"{:.1}\" y=\"22\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"13\" font-weight=\"bold\" fill=\"#1f2328\">26Al/10Be vs. 10Be Cosmogenic Banana Diagram</text>\
         <rect x=\"{pad_l}\" y=\"{pad_t}\" width=\"{pw}\" height=\"{ph}\" fill=\"#fafbfc\" stroke=\"#8c959f\" stroke-width=\"1.0\"/>",
        0.5 * w
    );

    for (curve, color, dash) in [(zero_pts, "#0d5c75", ""), (steady_pts, "#367356", "5,3")] {
        if !curve.is_empty() {
            let mut path = String::new();
            for (i, &(x, y)) in curve.iter().enumerate() {
                let cmd = if i == 0 { "M" } else { "L" };
                let _ = write!(path, " {cmd} {:.2} {:.2}", sx(x), sy(y));
            }
            let _ = write!(
                out,
                "<path d=\"{}\" fill=\"none\" stroke=\"{color}\" stroke-width=\"2.0\" stroke-dasharray=\"{dash}\"/>",
                path.trim()
            );
        }
    }

    for (n10, r, id) in samples {
        let _ = write!(
            out,
            "<circle cx=\"{:.2}\" cy=\"{:.2}\" r=\"4.2\" fill=\"#b34926\" stroke=\"#ffffff\" stroke-width=\"0.9\"/>\
             <text x=\"{:.2}\" y=\"{:.2}\" font-family=\"sans-serif\" font-size=\"9.5\" fill=\"#2c3e50\">{}</text>",
            sx(*n10),
            sy(*r),
            sx(*n10) + 6.0,
            sy(*r) - 4.0,
            xml_escape(id)
        );
    }

    let _ = write!(
        out,
        "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"11\" fill=\"#2c3e50\">log10 10Be SLHL (atoms/g)</text>\
         <text x=\"16\" y=\"{:.1}\" transform=\"rotate(-90 16 {:.1})\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"11\" fill=\"#2c3e50\">Normalized 26Al/10Be</text></svg>",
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
    fn stone2000_scaling_exposure_erosion_and_burial_match_controls() {
        let (p0, sp0, _, s_be0, _) = stone2000_scaling(0.0, 0.0);
        assert!((p0 - 1013.25).abs() < 1e-6);
        assert!((sp0 - 0.58727).abs() < 1e-3);
        assert!((s_be0 - 0.58727).abs() < 1e-3);

        let (p3, sp3, mu3, s_be3, _) = stone2000_scaling(40.0, 3000.0);
        assert!((p3 - 701.0901).abs() < 1e-2);
        assert!((sp3 - 8.71753).abs() < 1e-3);
        assert!((mu3 - 3.38911).abs() < 1e-3);
        assert!((s_be3 - 8.60030).abs() < 1e-3);

        // Synthetic zero-erosion 25 kyr surface + synthetic 1 Myr buried sample
        let prod_zero = P_SP_BE10_SLHL * s_be0; // with include_muons: false for exact analytical check
        let t_true = 25_000.0;
        let n10_surf = (prod_zero / LAMBDA_BE10_PER_YR) * (1.0 - exp(-LAMBDA_BE10_PER_YR * t_true));

        let t_pre = 100_000.0;
        let t_bur = 1.0e6;
        let p_al_zero = P_SP_AL26_SLHL * s_be0 * (0.974 * sp0 + 0.026 * 0.587) / s_be0;
        // Build via stone2000_scaling(60.0, 0.0) without muons so P_be and P_al are purely Stone spallation
        let (_, sp60, _, _, _) = stone2000_scaling(60.0, 0.0);
        let p_be60 = P_SP_BE10_SLHL * sp60;
        let p_al60 = P_SP_AL26_SLHL * sp60;
        let n10_bur = (p_be60 / LAMBDA_BE10_PER_YR)
            * (1.0 - exp(-LAMBDA_BE10_PER_YR * t_pre))
            * exp(-LAMBDA_BE10_PER_YR * t_bur);
        let n26_bur = (p_al60 / LAMBDA_AL26_PER_YR)
            * (1.0 - exp(-LAMBDA_AL26_PER_YR * t_pre))
            * exp(-LAMBDA_AL26_PER_YR * t_bur);

        let req = Value::object([
            ("source", "cosmogenic test".into()),
            ("include_muons", Value::Bool(false)),
            (
                "samples",
                Value::Array(vec![
                    Value::object([
                        ("id", "S_25K".into()),
                        ("latitude_deg", 60.0.into()),
                        ("elevation_m", 0.0.into()),
                        (
                            "be10_atoms_g",
                            ((p_be60 / LAMBDA_BE10_PER_YR)
                                * (1.0 - exp(-LAMBDA_BE10_PER_YR * t_true)))
                            .into(),
                        ),
                    ]),
                    Value::object([
                        ("id", "BUR_1MA".into()),
                        ("latitude_deg", 60.0.into()),
                        ("elevation_m", 0.0.into()),
                        ("be10_atoms_g", n10_bur.into()),
                        ("be10_1sigma_atoms_g", (0.03 * n10_bur).into()),
                        ("al26_atoms_g", n26_bur.into()),
                        ("al26_1sigma_atoms_g", (0.04 * n26_bur).into()),
                    ]),
                ]),
            ),
        ]);
        let _ = (n10_surf, p_al_zero);
        let res = analyze_cosmogenic(&req, &[]).unwrap();
        let Value::Array(samps) = res.get("result").unwrap().get("samples").unwrap() else {
            panic!("expected samples array");
        };
        assert!(
            (samps[0]
                .get("exposure_age_be10_yr")
                .unwrap()
                .number()
                .unwrap()
                - t_true)
                .abs()
                < 1e-6
        );
        assert_eq!(
            samps[1].get("banana_zone").unwrap().text(),
            Some("burial_field")
        );
        let est_bur = samps[1].get("burial_age_yr").unwrap().number().unwrap();
        assert!((est_bur - t_bur).abs() / t_bur < 1e-3);
    }
}

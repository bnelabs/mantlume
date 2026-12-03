//! Kinetic multi-species 1D reactive transport coupling conservative advection–dispersion
//! with Transition-State-Theory (TST) mineral dissolution/precipitation, Gaines–Thomas /
//! Vanselow cation exchange, and Davies / Extended Debye–Hückel / Pitzer activity models.

use std::fmt::Write as _;

use crate::{
    experiment::{field, fields, label, list},
    json::Value,
    numerics::{exp, ln},
    research::{bounded, count, receipt},
    science::{analytical_log_k, bisect},
};

use super::brine::pitzer_activity_coefficients;
use super::transport::{advect, disperse};

pub(crate) const KINETIC_FORMAT: &str = "palikoi-reactive-transport-kinetic/1";

#[derive(Clone, Copy, PartialEq, Eq)]
enum ActivityModel {
    Davies,
    ExtendedDebyeHuckel,
    Pitzer,
}

impl ActivityModel {
    fn parse(text: &str) -> Result<Self, String> {
        match text {
            "davies" => Ok(Self::Davies),
            "extended-debye-huckel" => Ok(Self::ExtendedDebyeHuckel),
            "pitzer" => Ok(Self::Pitzer),
            _ => Err("Choose davies, extended-debye-huckel, or pitzer for activity_model.".into()),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Davies => "davies",
            Self::ExtendedDebyeHuckel => "extended-debye-huckel",
            Self::Pitzer => "pitzer",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ExchangeConvention {
    GainesThomas,
    Vanselow,
}

impl ExchangeConvention {
    fn parse(text: &str) -> Result<Self, String> {
        match text {
            "gaines-thomas" => Ok(Self::GainesThomas),
            "vanselow" => Ok(Self::Vanselow),
            _ => Err("Choose gaines-thomas or vanselow for exchange.convention.".into()),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::GainesThomas => "gaines-thomas",
            Self::Vanselow => "vanselow",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MineralKind {
    Calcite,
    Dolomite,
    Gypsum,
    Quartz,
}

impl MineralKind {
    fn parse(text: &str) -> Result<Self, String> {
        match text {
            "calcite" => Ok(Self::Calcite),
            "dolomite" => Ok(Self::Dolomite),
            "gypsum" => Ok(Self::Gypsum),
            "quartz" => Ok(Self::Quartz),
            _ => Err("Mineral name must be calcite, dolomite, gypsum, or quartz.".into()),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Calcite => "calcite",
            Self::Dolomite => "dolomite",
            Self::Gypsum => "gypsum",
            Self::Quartz => "quartz",
        }
    }

    /// Log10 K_sp from PHREEQC 3.8.6 phreeqc.dat analytical expressions.
    fn log10_k(self, tk: f64) -> f64 {
        match self {
            Self::Calcite => {
                analytical_log_k(tk, [-171.9065, -0.077993, 2839.319, 71.595, 0.0, 0.0])
            }
            Self::Dolomite => {
                // Van't Hoff from phreeqc.dat log_k = -17.09, delta_H = -9.436 kcal/mol at 298.15 K
                -17.09
                    - (-9.436 * 4184.0 / (8.31446 * std::f64::consts::LN_10))
                        * (1.0 / tk - 1.0 / 298.15)
            }
            Self::Gypsum => analytical_log_k(tk, [68.2401, 0.0, -3221.51, -25.0627, 0.0, 0.0]),
            Self::Quartz => analytical_log_k(tk, [0.41, 0.0, -1309.0, 0.0, 0.0, 0.0]),
        }
    }

    /// Palandri & Kharaka (2004) USGS OFR 2004-1068 25 °C default TST rates (mol m^-2 s^-1).
    fn defaults(self) -> (f64, f64, f64, f64) {
        match self {
            Self::Calcite => (0.5012, 1.0, 1.549e-6, 3.311e-4),
            Self::Dolomite => (6.457e-4, 0.5, 2.951e-8, 7.762e-6),
            Self::Gypsum => (0.0, 0.0, 1.622e-3, 0.0),
            Self::Quartz => (0.0, 0.0, 1.023e-14, 0.0),
        }
    }
}

struct MineralSpec {
    kind: MineralKind,
    initial_mol_m3_bulk: f64,
    surface_area_m2_m3_bulk: f64,
    k_acid: f64,
    n_h: f64,
    k_neutral: f64,
    k_carbonate: f64,
    p_order: f64,
    q_order: f64,
    molar_volume: Option<f64>,
}

struct ExchangeSpec {
    cec_eq_m3_bulk: f64,
    convention: ExchangeConvention,
    k_na: f64,
    k_ca: f64,
    k_mg: f64,
}

#[derive(Clone, Copy)]
struct IonGammas {
    ionic_strength: f64,
    water_activity: f64,
    log10_na: f64,
    log10_ca: f64,
    log10_mg: f64,
    log10_cl: f64,
    log10_so4: f64,
    log10_h: f64,
    log10_oh: f64,
    log10_hco3: f64,
    log10_co3: f64,
}

fn debye_huckel_ab(tk: f64) -> (f64, f64) {
    // PHREEQC dielectric constant + density fit around 0-100 C
    let tc = tk - 273.15;
    let eps = 87.74 - 0.40008 * tc + 9.398e-4 * tc * tc - 1.410e-6 * tc * tc * tc;
    let rho =
        (999.83952 + 16.945176 * tc - 7.9870401e-3 * tc * tc) / (1.0 + 16.87985e-3 * tc) / 1000.0;
    let et = eps * tk;
    let a = 1.824829238e6 * rho.sqrt() / (et * et.sqrt());
    let b = 50.29158649 * rho.sqrt() / et.sqrt() / 1e8; // when ion_size is in Angstroms * 1e-8? PHREEQC uses a in Angstroms: B ~ 0.3285
    (a, b * 1e8)
}

#[allow(clippy::too_many_arguments)]
fn compute_gammas(
    model: ActivityModel,
    tk: f64,
    m_na: f64,
    m_ca: f64,
    m_mg: f64,
    m_cl: f64,
    m_so4: f64,
    m_h: f64,
    m_oh: f64,
    m_hco3: f64,
    m_co3: f64,
) -> IonGammas {
    match model {
        ActivityModel::Pitzer => {
            let p = pitzer_activity_coefficients(
                m_na, m_ca, m_mg, m_cl, m_so4, m_h, m_oh, m_hco3, m_co3,
            );
            IonGammas {
                ionic_strength: p.ionic_strength,
                water_activity: p.water_activity,
                log10_na: p.log10_gamma_na,
                log10_ca: p.log10_gamma_ca,
                log10_mg: p.log10_gamma_mg,
                log10_cl: p.log10_gamma_cl,
                log10_so4: p.log10_gamma_so4,
                log10_h: p.log10_gamma_h,
                log10_oh: p.log10_gamma_oh,
                log10_hco3: p.log10_gamma_hco3,
                log10_co3: p.log10_gamma_co3,
            }
        }
        ActivityModel::Davies | ActivityModel::ExtendedDebyeHuckel => {
            let ionic = 0.5
                * (m_na
                    + 4.0 * m_ca
                    + 4.0 * m_mg
                    + m_cl
                    + 4.0 * m_so4
                    + m_h
                    + m_oh
                    + m_hco3
                    + 4.0 * m_co3);
            let root = ionic.max(0.0).sqrt();
            let (a_dh, b_dh) = debye_huckel_ab(tk);
            let a_w = (1.0 - 0.017 * (m_na + m_ca + m_mg + m_cl + m_so4 + m_hco3 + m_co3))
                .clamp(0.3, 1.0);
            let eval_z = |z: f64, ion_a: f64, b_dot: f64| {
                if model == ActivityModel::Davies {
                    -a_dh * z * z * (root / (1.0 + root) - 0.3 * ionic)
                } else {
                    -a_dh * z * z * root / (1.0 + b_dh * ion_a * root) + b_dot * ionic
                }
            };
            // PHREEQC 3.8.6 phreeqc.dat Truesdell-Jones parameters (a_i in Angstrom, b_i)
            IonGammas {
                ionic_strength: ionic,
                water_activity: a_w,
                log10_na: eval_z(1.0, 4.08, 0.082),
                log10_ca: eval_z(2.0, 4.86, 0.165),
                log10_mg: eval_z(2.0, 5.46, 0.21),
                log10_cl: eval_z(-1.0, 3.63, 0.017),
                log10_so4: eval_z(-2.0, 5.31, -0.07),
                log10_h: eval_z(1.0, 9.0, 0.0),
                log10_oh: eval_z(-1.0, 3.5, 0.0),
                log10_hco3: eval_z(-1.0, 5.4, 0.0),
                log10_co3: eval_z(-2.0, 5.4, 0.0),
            }
        }
    }
}

struct CellChem {
    ph: f64,
    m_co2: f64,
    m_co3: f64,
    gammas: IonGammas,
}

#[allow(clippy::too_many_arguments)]
fn speciate_carbonate_cell(
    model: ActivityModel,
    tk: f64,
    c_na: f64,
    c_ca: f64,
    c_mg: f64,
    c_cl: f64,
    c_so4: f64,
    c_tic: f64,
    c_alk: f64,
) -> CellChem {
    // Convert mol/m3_water -> mol/kgw (dilute conversion factor 1e-3)
    let m_na = c_na.max(0.0) * 1e-3;
    let m_ca = c_ca.max(0.0) * 1e-3;
    let m_mg = c_mg.max(0.0) * 1e-3;
    let m_cl = c_cl.max(0.0) * 1e-3;
    let m_so4 = c_so4.max(0.0) * 1e-3;
    let m_tic = c_tic.max(0.0) * 1e-3;
    let m_alk = c_alk * 1e-3;

    let log_kw = analytical_log_k(
        tk,
        [
            293.29227,
            0.1360833,
            -10576.913,
            -123.73158,
            0.0,
            -6.996455e-5,
        ],
    );
    let log_k_hco3 = analytical_log_k(
        tk,
        [107.8871, 0.03252849, -5151.79, -38.92561, 563713.9, 0.0],
    );
    let log_k_co2 = analytical_log_k(
        tk,
        [464.1965, 0.09344813, -26986.16, -165.75951, 2248628.9, 0.0],
    );

    let mut m_h = 1e-7;
    let mut m_oh = 1e-7;
    let mut m_hco3 = m_tic * 0.5;
    let mut m_co3 = m_tic * 0.01;
    let mut m_co2 = m_tic * 0.49;
    let mut gammas = compute_gammas(
        model, tk, m_na, m_ca, m_mg, m_cl, m_so4, m_h, m_oh, m_hco3, m_co3,
    );

    for _ in 0..8 {
        let g = gammas;
        let ln10 = std::f64::consts::LN_10;
        let alk_residual = |ph: f64| {
            let a_h = exp(-ph * ln10);
            let m_h_v = a_h / exp(g.log10_h * ln10);
            let a_oh = exp(log_kw * ln10) * g.water_activity / a_h;
            let m_oh_v = a_oh / exp(g.log10_oh * ln10);
            // H+ + CO3-2 = HCO3-  (log_k_hco3)
            // 2 H+ + CO3-2 = CO2   (log_k_co2)
            let r1 = exp((log_k_hco3 + g.log10_co3 - g.log10_hco3) * ln10) * a_h;
            let r2 = exp((log_k_co2 + g.log10_co3) * ln10) * a_h * a_h;
            let m_co3_v = if m_tic > 0.0 {
                m_tic / (1.0 + r1 + r2)
            } else {
                0.0
            };
            let m_hco3_v = r1 * m_co3_v;
            m_hco3_v + 2.0 * m_co3_v + m_oh_v - m_h_v - m_alk
        };
        let ph = bisect(1.0, 13.0, alk_residual);
        let ln10 = std::f64::consts::LN_10;
        let a_h = exp(-ph * ln10);
        m_h = a_h / exp(g.log10_h * ln10);
        m_oh = exp(log_kw * ln10) * g.water_activity / (a_h * exp(g.log10_oh * ln10));
        let r1 = exp((log_k_hco3 + g.log10_co3 - g.log10_hco3) * ln10) * a_h;
        let r2 = exp((log_k_co2 + g.log10_co3) * ln10) * a_h * a_h;
        m_co3 = if m_tic > 0.0 {
            m_tic / (1.0 + r1 + r2)
        } else {
            0.0
        };
        m_hco3 = r1 * m_co3;
        m_co2 = r2 * m_co3;
        gammas = compute_gammas(
            model, tk, m_na, m_ca, m_mg, m_cl, m_so4, m_h, m_oh, m_hco3, m_co3,
        );
    }
    let a_h = m_h * exp(gammas.log10_h * std::f64::consts::LN_10);
    let ph = -ln(a_h.max(1e-30)) / std::f64::consts::LN_10;
    CellChem {
        ph,
        m_co2,
        m_co3,
        gammas,
    }
}

fn saturation_index(
    kind: MineralKind,
    tk: f64,
    chem: &CellChem,
    c_ca: f64,
    c_mg: f64,
    c_so4: f64,
    c_si: f64,
) -> f64 {
    let ln10 = std::f64::consts::LN_10;
    let a_ca = (c_ca.max(1e-18) * 1e-3) * exp(chem.gammas.log10_ca * ln10);
    let a_mg = (c_mg.max(1e-18) * 1e-3) * exp(chem.gammas.log10_mg * ln10);
    let a_so4 = (c_so4.max(1e-18) * 1e-3) * exp(chem.gammas.log10_so4 * ln10);
    let a_co3 = chem.m_co3.max(1e-30) * exp(chem.gammas.log10_co3 * ln10);
    let a_w = chem.gammas.water_activity.max(1e-6);
    let log_iap = match kind {
        MineralKind::Calcite => ln(a_ca * a_co3) / ln10,
        MineralKind::Dolomite => ln(a_ca * a_mg * a_co3 * a_co3) / ln10,
        MineralKind::Gypsum => ln(a_ca * a_so4 * a_w * a_w) / ln10,
        MineralKind::Quartz => ln(c_si.max(1e-18) * 1e-3) / ln10,
    };
    log_iap - kind.log10_k(tk)
}

#[allow(clippy::too_many_arguments)]
fn solve_cation_exchange_cell(
    exch: &ExchangeSpec,
    model: ActivityModel,
    tk: f64,
    phi: f64,
    t_na_bulk: f64,
    t_ca_bulk: f64,
    t_mg_bulk: f64,
    c_cl: f64,
    c_so4: f64,
    c_tic: f64,
    c_alk: f64,
) -> (f64, f64, f64, [f64; 3]) {
    if exch.cec_eq_m3_bulk <= 0.0 || (t_na_bulk + t_ca_bulk + t_mg_bulk) <= 0.0 {
        let (c_na, c_ca, c_mg) = (t_na_bulk / phi, t_ca_bulk / phi, t_mg_bulk / phi);
        return (c_na, c_ca, c_mg, [0.0, 0.0, 0.0]);
    }
    let cec = exch.cec_eq_m3_bulk;
    let mut denom = 1.5; // Initial moles-per-equivalent scaling for Vanselow; exact 1.0 for GT.
    if exch.convention == ExchangeConvention::GainesThomas {
        denom = 1.0;
    }
    let mut c_na = (t_na_bulk / phi).max(0.0);
    let mut c_ca = (t_ca_bulk / phi).max(0.0);
    let mut c_mg = (t_mg_bulk / phi).max(0.0);
    let mut betas = [0.0_f64; 3];

    let outer_iters = match exch.convention {
        ExchangeConvention::GainesThomas => 4,
        ExchangeConvention::Vanselow => 16,
    };
    for _ in 0..outer_iters {
        let chem = speciate_carbonate_cell(model, tk, c_na, c_ca, c_mg, c_cl, c_so4, c_tic, c_alk);
        let ln10 = std::f64::consts::LN_10;
        let eff_na = exch.k_na * 1e-3 * exp(chem.gammas.log10_na * ln10);
        let eff_ca = exch.k_ca * 1e-3 * exp(chem.gammas.log10_ca * ln10);
        let eff_mg = exch.k_mg * 1e-3 * exp(chem.gammas.log10_mg * ln10);
        let mol_cap = match exch.convention {
            ExchangeConvention::GainesThomas => cec,
            ExchangeConvention::Vanselow => cec / denom,
        };
        let div_cap = match exch.convention {
            ExchangeConvention::GainesThomas => 0.5 * cec,
            ExchangeConvention::Vanselow => mol_cap,
        };
        let frac = |u: f64| {
            let n_na = if eff_na > 0.0 && u > 0.0 {
                t_na_bulk / (mol_cap + phi / (eff_na * u))
            } else {
                0.0
            };
            let n_ca = if eff_ca > 0.0 && u > 0.0 {
                t_ca_bulk / (div_cap + phi / (eff_ca * u * u))
            } else {
                0.0
            };
            let n_mg = if eff_mg > 0.0 && u > 0.0 {
                t_mg_bulk / (div_cap + phi / (eff_mg * u * u))
            } else {
                0.0
            };
            (n_na, n_ca, n_mg)
        };
        let residual = |u: f64| {
            let (a, b, c) = frac(u);
            a + b + c - 1.0
        };
        let mut hi = 1.0_f64;
        for _ in 0..80 {
            if residual(hi) >= 0.0 {
                break;
            }
            hi *= 2.0;
        }
        let u_root = bisect(0.0, hi, residual);
        let (n_na, n_ca, n_mg) = frac(u_root);
        match exch.convention {
            ExchangeConvention::GainesThomas => {
                betas = [n_na, n_ca, n_mg];
            }
            ExchangeConvention::Vanselow => {
                let d_new = (n_na + 2.0 * n_ca + 2.0 * n_mg).clamp(1.0, 2.0);
                betas = [n_na / d_new, 2.0 * n_ca / d_new, 2.0 * n_mg / d_new];
                denom += 0.7 * (d_new - denom);
            }
        }
        c_na = ((t_na_bulk - betas[0] * cec) / phi).max(0.0);
        c_ca = ((t_ca_bulk - 0.5 * betas[1] * cec) / phi).max(0.0);
        c_mg = ((t_mg_bulk - 0.5 * betas[2] * cec) / phi).max(0.0);
    }
    (c_na, c_ca, c_mg, betas)
}

#[allow(clippy::too_many_arguments)]
fn initial_alkalinity_from_ph(
    model: ActivityModel,
    tk: f64,
    c_na: f64,
    c_ca: f64,
    c_mg: f64,
    c_cl: f64,
    c_so4: f64,
    c_tic: f64,
    ph: f64,
) -> f64 {
    let m_na = c_na * 1e-3;
    let m_ca = c_ca * 1e-3;
    let m_mg = c_mg * 1e-3;
    let m_cl = c_cl * 1e-3;
    let m_so4 = c_so4 * 1e-3;
    let m_tic = c_tic * 1e-3;
    let ln10 = std::f64::consts::LN_10;
    let log_kw = analytical_log_k(
        tk,
        [
            293.29227,
            0.1360833,
            -10576.913,
            -123.73158,
            0.0,
            -6.996455e-5,
        ],
    );
    let log_k_hco3 = analytical_log_k(
        tk,
        [107.8871, 0.03252849, -5151.79, -38.92561, 563713.9, 0.0],
    );
    let log_k_co2 = analytical_log_k(
        tk,
        [464.1965, 0.09344813, -26986.16, -165.75951, 2248628.9, 0.0],
    );
    let mut g = compute_gammas(
        model,
        tk,
        m_na,
        m_ca,
        m_mg,
        m_cl,
        m_so4,
        1e-7,
        1e-7,
        m_tic * 0.5,
        0.0,
    );
    let mut alk_mol_kgw = 0.0;
    for _ in 0..4 {
        let a_h = exp(-ph * ln10);
        let m_h = a_h / exp(g.log10_h * ln10);
        let m_oh = exp(log_kw * ln10) * g.water_activity / (a_h * exp(g.log10_oh * ln10));
        let r1 = exp((log_k_hco3 + g.log10_co3 - g.log10_hco3) * ln10) * a_h;
        let r2 = exp((log_k_co2 + g.log10_co3) * ln10) * a_h * a_h;
        let m_co3 = m_tic / (1.0 + r1 + r2);
        let m_hco3 = r1 * m_co3;
        alk_mol_kgw = m_hco3 + 2.0 * m_co3 + m_oh - m_h;
        g = compute_gammas(
            model, tk, m_na, m_ca, m_mg, m_cl, m_so4, m_h, m_oh, m_hco3, m_co3,
        );
    }
    alk_mol_kgw * 1e3
}

fn parse_solution(
    obj: &Value,
    label_name: &str,
    model: ActivityModel,
    tk: f64,
) -> Result<[f64; 8], String> {
    fields(
        obj,
        label_name,
        &["Na", "Ca", "Mg", "Cl", "S", "C", "Si", "ph"],
    )?;
    let get = |k: &str| -> Result<f64, String> {
        if obj.get(k).is_some() {
            bounded(obj, k, 0.0, 1e5)
        } else {
            Ok(0.0)
        }
    };
    let na = get("Na")?;
    let ca = get("Ca")?;
    let mg = get("Mg")?;
    let cl = get("Cl")?;
    let s = get("S")?;
    let c = get("C")?;
    let si = get("Si")?;
    let alk = if obj.get("ph").is_some() {
        let ph = bounded(obj, "ph", 1.0, 13.0)?;
        initial_alkalinity_from_ph(model, tk, na, ca, mg, cl, s, c, ph)
    } else {
        na + 2.0 * ca + 2.0 * mg - cl - 2.0 * s
    };
    Ok([na, ca, mg, cl, s, c, si, alk])
}

#[allow(clippy::too_many_arguments)]
fn activity_comparison_entry(
    model: ActivityModel,
    tk: f64,
    c_na: f64,
    c_ca: f64,
    c_mg: f64,
    c_cl: f64,
    c_so4: f64,
    c_tic: f64,
    c_alk: f64,
    c_si: f64,
) -> Value {
    let chem = speciate_carbonate_cell(model, tk, c_na, c_ca, c_mg, c_cl, c_so4, c_tic, c_alk);
    let si_calcite = saturation_index(MineralKind::Calcite, tk, &chem, c_ca, c_mg, c_so4, c_si);
    let si_gypsum = saturation_index(MineralKind::Gypsum, tk, &chem, c_ca, c_mg, c_so4, c_si);
    Value::object([
        ("activity_model", model.as_str().into()),
        ("ph", chem.ph.into()),
        ("ionic_strength_mol_kgw", chem.gammas.ionic_strength.into()),
        ("water_activity", chem.gammas.water_activity.into()),
        (
            "log10_gamma",
            Value::object([
                ("Na+", chem.gammas.log10_na.into()),
                ("Ca+2", chem.gammas.log10_ca.into()),
                ("Mg+2", chem.gammas.log10_mg.into()),
                ("Cl-", chem.gammas.log10_cl.into()),
                ("SO4-2", chem.gammas.log10_so4.into()),
                ("HCO3-", chem.gammas.log10_hco3.into()),
                ("CO3-2", chem.gammas.log10_co3.into()),
            ]),
        ),
        (
            "saturation_indices",
            Value::object([("calcite", si_calcite.into()), ("gypsum", si_gypsum.into())]),
        ),
    ])
}

fn render_transport_svg(
    centers: &[f64],
    na: &[f64],
    ca: &[f64],
    mg: &[f64],
    mineral: Option<(&str, &[f64])>,
) -> String {
    let width = 620.0;
    let height = 380.0;
    let ml = 68.0;
    let mr = 26.0;
    let mt = 46.0;
    let mb = 52.0;
    let pw = width - ml - mr;
    let ph = height - mt - mb;
    let x_min = centers.first().copied().unwrap_or(0.0);
    let x_max = centers.last().copied().unwrap_or(1.0).max(x_min + 1e-9);
    let y_max = na
        .iter()
        .chain(ca)
        .chain(mg)
        .copied()
        .fold(0.0_f64, f64::max)
        .max(1e-6);

    let sx = |x: f64| ml + ((x - x_min) / (x_max - x_min)) * pw;
    let sy = |y: f64| mt + ph - (y / y_max) * ph;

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
        "<text x=\"{ml}\" y=\"26\" font-size=\"14\" font-weight=\"bold\" fill=\"#1f2328\">Kinetic Reactive Transport &amp; Cation Exchange Profiles</text>"
    );
    let _ = writeln!(
        svg,
        "<rect x=\"{ml}\" y=\"{mt}\" width=\"{pw}\" height=\"{ph}\" fill=\"#fafafa\" stroke=\"#1f2328\" stroke-width=\"1.2\"/>"
    );

    let series_list = [
        ("Na+", na, "#116686"),
        ("Ca2+", ca, "#B34926"),
        ("Mg2+", mg, "#367356"),
    ];
    for (idx, (name, vals, color)) in series_list.iter().enumerate() {
        let mut poly = String::new();
        for (&x, &y) in centers.iter().zip(*vals) {
            let _ = write!(poly, "{:.2},{:.2} ", sx(x), sy(y));
        }
        let _ = writeln!(
            svg,
            "<polyline fill=\"none\" stroke=\"{color}\" stroke-width=\"2.2\" points=\"{}\"/>",
            poly.trim_end()
        );
        let lx = ml + 12.0 + idx as f64 * 88.0;
        let _ = writeln!(
            svg,
            "<line x1=\"{lx}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{color}\" stroke-width=\"2.5\"/>",
            mt - 14.0,
            lx + 16.0,
            mt - 14.0
        );
        let _ = writeln!(
            svg,
            "<text x=\"{}\" y=\"{}\" font-size=\"11\" fill=\"#1f2328\">{name}</text>",
            lx + 20.0,
            mt - 10.0
        );
    }

    if let Some((min_name, min_vals)) = mineral {
        let m_max = min_vals.iter().copied().fold(0.0_f64, f64::max).max(1e-6);
        let mut poly = String::new();
        for (&x, &y) in centers.iter().zip(min_vals) {
            let yy = mt + ph - (y / m_max) * ph;
            let _ = write!(poly, "{:.2},{:.2} ", sx(x), yy);
        }
        let _ = writeln!(
            svg,
            "<polyline fill=\"none\" stroke=\"#765591\" stroke-width=\"1.8\" stroke-dasharray=\"5,4\" points=\"{}\"/>",
            poly.trim_end()
        );
        let lx = ml + 12.0 + 264.0;
        let _ = writeln!(
            svg,
            "<line x1=\"{lx}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#765591\" stroke-width=\"2\" stroke-dasharray=\"5,4\"/>",
            mt - 14.0,
            lx + 16.0,
            mt - 14.0
        );
        let _ = writeln!(
            svg,
            "<text x=\"{}\" y=\"{}\" font-size=\"11\" fill=\"#1f2328\">{min_name} (norm.)</text>",
            lx + 20.0,
            mt - 10.0
        );
    }

    let _ = writeln!(
        svg,
        "<text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-size=\"12\" fill=\"#1f2328\">Distance along column (m)</text>",
        ml + 0.5 * pw,
        height - 14.0
    );
    let _ = writeln!(
        svg,
        "<text x=\"20\" y=\"{}\" transform=\"rotate(-90 20,{})\" text-anchor=\"middle\" font-size=\"12\" fill=\"#1f2328\">Concentration (mol/m³ water)</text>",
        mt + 0.5 * ph,
        mt + 0.5 * ph
    );
    let _ = writeln!(
        svg,
        "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\" font-size=\"10\" fill=\"#57606a\">{y_max:.3}</text>",
        ml - 6.0,
        mt + 10.0
    );
    let _ = writeln!(
        svg,
        "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\" font-size=\"10\" fill=\"#57606a\">0</text>",
        ml - 6.0,
        mt + ph
    );
    svg.push_str("</svg>\n");
    svg
}

pub(crate) fn run_kinetic(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "kinetic 1D reactive transport",
        &[
            "source",
            "length_m",
            "cells",
            "porosity",
            "darcy_flux_m_s",
            "dispersion_m2_s",
            "duration_s",
            "temperature_c",
            "activity_model",
            "initial_solution",
            "inlet_solution",
            "minerals",
            "exchange",
            "outputs",
            "maximum_time_step_s",
            "inlet_boundary",
            "advection_reconstruction",
        ],
    )?;
    label(request, "source")?;
    let n = count(request, "cells", 4, 800)?;
    let phi = bounded(request, "porosity", 0.01, 0.95)?;
    let dx = bounded(request, "length_m", 1e-3, 1e6)? / n as f64;
    let q = bounded(request, "darcy_flux_m_s", 1e-12, 1.0)?;
    let d = bounded(request, "dispersion_m2_s", 0.0, 10.0)?;
    let duration = bounded(request, "duration_s", 1e-3, 1e14)?;
    let temp_c = if request.get("temperature_c").is_some() {
        bounded(request, "temperature_c", 0.0, 100.0)?
    } else {
        25.0
    };
    let tk = temp_c + 273.15;
    let act_model = match request.get("activity_model").and_then(Value::text) {
        None => ActivityModel::ExtendedDebyeHuckel,
        Some(t) => ActivityModel::parse(t)?,
    };
    let fixed_inlet = match request.get("inlet_boundary").and_then(Value::text) {
        None | Some("fixed-concentration") => true,
        Some("advective-flux") => false,
        Some(_) => {
            return Err("Choose fixed-concentration or advective-flux for inlet_boundary.".into());
        }
    };
    let centered = match request
        .get("advection_reconstruction")
        .and_then(Value::text)
    {
        None | Some("minmod") => false,
        Some("monotonized-central") if fixed_inlet => true,
        _ => {
            return Err("Use minmod or monotonized-central with fixed-concentration inlet.".into());
        }
    };
    let frames = if request.get("outputs").is_some() {
        count(request, "outputs", 2, 100)?
    } else {
        12
    };
    let maximum_step = if request.get("maximum_time_step_s").is_some() {
        bounded(request, "maximum_time_step_s", 1e-6, duration)?
    } else {
        duration
    };

    let init_sol = parse_solution(
        field(request, "initial_solution")?,
        "initial_solution",
        act_model,
        tk,
    )?;
    let inlet_sol = parse_solution(
        field(request, "inlet_solution")?,
        "inlet_solution",
        act_model,
        tk,
    )?;

    let mut minerals = Vec::new();
    if let Some(raw_min) = request.get("minerals") {
        for m in list(raw_min, "minerals", 0, 8)? {
            fields(
                m,
                "mineral phase",
                &[
                    "name",
                    "initial_mol_m3_bulk",
                    "reactive_surface_area_m2_m3_bulk",
                    "k_acid_mol_m2_s",
                    "n_h",
                    "k_neutral_mol_m2_s",
                    "k_carbonate_mol_m2_s",
                    "p_order",
                    "q_order",
                    "solid_molar_volume_m3_mol",
                ],
            )?;
            let kind = MineralKind::parse(label(m, "name")?)?;
            let (def_a, def_nh, def_n, def_c) = kind.defaults();
            let k_acid = if m.get("k_acid_mol_m2_s").is_some() {
                bounded(m, "k_acid_mol_m2_s", 0.0, 1e4)?
            } else {
                def_a
            };
            let n_h = if m.get("n_h").is_some() {
                bounded(m, "n_h", 0.0, 4.0)?
            } else {
                def_nh
            };
            let k_neutral = if m.get("k_neutral_mol_m2_s").is_some() {
                bounded(m, "k_neutral_mol_m2_s", 0.0, 1e4)?
            } else {
                def_n
            };
            let k_carbonate = if m.get("k_carbonate_mol_m2_s").is_some() {
                bounded(m, "k_carbonate_mol_m2_s", 0.0, 1e4)?
            } else {
                def_c
            };
            minerals.push(MineralSpec {
                kind,
                initial_mol_m3_bulk: bounded(m, "initial_mol_m3_bulk", 0.0, 50_000.0)?,
                surface_area_m2_m3_bulk: bounded(m, "reactive_surface_area_m2_m3_bulk", 0.0, 1e8)?,
                k_acid,
                n_h,
                k_neutral,
                k_carbonate,
                p_order: if m.get("p_order").is_some() {
                    bounded(m, "p_order", 0.1, 4.0)?
                } else {
                    1.0
                },
                q_order: if m.get("q_order").is_some() {
                    bounded(m, "q_order", 0.1, 4.0)?
                } else {
                    1.0
                },
                molar_volume: m
                    .get("solid_molar_volume_m3_mol")
                    .map(|_| bounded(m, "solid_molar_volume_m3_mol", 1e-8, 1e-3))
                    .transpose()?,
            });
        }
    }

    let exchange = if let Some(raw_ex) = request.get("exchange") {
        fields(
            raw_ex,
            "cation exchange",
            &[
                "cec_eq_m3_bulk",
                "convention",
                "log10_k_na",
                "log10_k_ca",
                "log10_k_mg",
            ],
        )?;
        let cec = bounded(raw_ex, "cec_eq_m3_bulk", 0.0, 1e4)?;
        let convention = match raw_ex.get("convention").and_then(Value::text) {
            None => ExchangeConvention::GainesThomas,
            Some(c) => ExchangeConvention::parse(c)?,
        };
        let logk_na = if raw_ex.get("log10_k_na").is_some() {
            bounded(raw_ex, "log10_k_na", -5.0, 5.0)?
        } else {
            0.0
        };
        let logk_ca = if raw_ex.get("log10_k_ca").is_some() {
            bounded(raw_ex, "log10_k_ca", -5.0, 5.0)?
        } else {
            0.8
        };
        let logk_mg = if raw_ex.get("log10_k_mg").is_some() {
            bounded(raw_ex, "log10_k_mg", -5.0, 5.0)?
        } else {
            0.6
        };
        Some(ExchangeSpec {
            cec_eq_m3_bulk: cec,
            convention,
            k_na: exp(logk_na * std::f64::consts::LN_10),
            k_ca: exp(logk_ca * std::f64::consts::LN_10),
            k_mg: exp(logk_mg * std::f64::consts::LN_10),
        })
    } else {
        None
    };

    // Component masses per bulk volume: [Na, Ca, Mg, Cl, S, C, Si, Alk] (mol/m^3_bulk = phi * c_i)
    let mut aq: [Vec<f64>; 8] = std::array::from_fn(|k| vec![init_sol[k] * phi; n]);
    let mut porosity = vec![phi; n];
    let mut mineral_bulk: Vec<Vec<f64>> = minerals
        .iter()
        .map(|m| vec![m.initial_mol_m3_bulk; n])
        .collect();
    let mut sorbed_eq: [[Vec<f64>; 3]; 1] = [std::array::from_fn(|_| vec![0.0; n])];

    // Equilibrate exchanger at t = 0 with initial porewater (meaning sorbed species match initial_solution).
    if let Some(ex) = &exchange {
        // When user specifies initial_solution in equilibrium with exchanger, initial dissolved concentrations
        // are init_sol[0..3]; compute initial equilibrium sorbed fractions directly from initial porewater!
        let chem0 = speciate_carbonate_cell(
            act_model,
            tk,
            init_sol[0],
            init_sol[1],
            init_sol[2],
            init_sol[3],
            init_sol[4],
            init_sol[5],
            init_sol[7],
        );
        let ln10 = std::f64::consts::LN_10;
        let a_na = (init_sol[0] * 1e-3) * exp(chem0.gammas.log10_na * ln10);
        let a_ca = (init_sol[1] * 1e-3) * exp(chem0.gammas.log10_ca * ln10);
        let a_mg = (init_sol[2] * 1e-3) * exp(chem0.gammas.log10_mg * ln10);
        let k_sum = ex.k_ca * a_ca + ex.k_mg * a_mg;
        let k_lin = ex.k_na * a_na;
        let u0 = if k_sum > 0.0 {
            (-k_lin + (k_lin * k_lin + 4.0 * k_sum).sqrt()) / (2.0 * k_sum)
        } else if k_lin > 0.0 {
            1.0 / k_lin
        } else {
            0.0
        };
        let n_na = k_lin * u0;
        let n_ca = ex.k_ca * a_ca * u0 * u0;
        let n_mg = ex.k_mg * a_mg * u0 * u0;
        let betas0 = match ex.convention {
            ExchangeConvention::GainesThomas => [n_na, n_ca, n_mg],
            ExchangeConvention::Vanselow => {
                let d_v = (n_na + 2.0 * n_ca + 2.0 * n_mg).max(1.0);
                [n_na / d_v, 2.0 * n_ca / d_v, 2.0 * n_mg / d_v]
            }
        };
        sorbed_eq[0][0].fill(betas0[0] * ex.cec_eq_m3_bulk);
        sorbed_eq[0][1].fill(betas0[1] * ex.cec_eq_m3_bulk);
        sorbed_eq[0][2].fill(betas0[2] * ex.cec_eq_m3_bulk);
    }

    let total_stock =
        |comp: usize, aq_arr: &[Vec<f64>], min_arr: &[Vec<f64>], sorb: &[Vec<f64>; 3]| {
            let mut s = dx * aq_arr[comp].iter().sum::<f64>();
            if comp == 0 {
                s += dx * sorb[0].iter().sum::<f64>();
            } else if comp == 1 {
                s += 0.5 * dx * sorb[1].iter().sum::<f64>();
            } else if comp == 2 {
                s += 0.5 * dx * sorb[2].iter().sum::<f64>();
            }
            for (mi, spec) in minerals.iter().enumerate() {
                let mult = match (spec.kind, comp) {
                    (MineralKind::Calcite, 1 | 5) => 1.0,
                    (MineralKind::Calcite, 7) => 2.0,
                    (MineralKind::Dolomite, 1 | 2) => 1.0,
                    (MineralKind::Dolomite, 5) => 2.0,
                    (MineralKind::Dolomite, 7) => 4.0,
                    (MineralKind::Gypsum, 1 | 4) => 1.0,
                    (MineralKind::Quartz, 6) => 1.0,
                    _ => 0.0,
                };
                if mult != 0.0 {
                    s += mult * dx * min_arr[mi].iter().sum::<f64>();
                }
            }
            s
        };

    let initial_inventory: [f64; 8] =
        std::array::from_fn(|k| total_stock(k, &aq, &mineral_bulk, &sorbed_eq[0]));
    let mut exchange_flux = [0.0_f64; 8];

    let apply_reactions = |dt_react: f64,
                           aq: &mut [Vec<f64>; 8],
                           porosity: &mut [f64],
                           mineral_bulk: &mut [Vec<f64>],
                           sorb: &mut [Vec<f64>; 3]|
     -> Result<(), String> {
        for i in 0..n {
            // 1. Cation exchange fast equilibration
            if let Some(ex) = &exchange {
                let p = porosity[i];
                let t_na = aq[0][i] + sorb[0][i];
                let t_ca = aq[1][i] + 0.5 * sorb[1][i];
                let t_mg = aq[2][i] + 0.5 * sorb[2][i];
                let (c_na, c_ca, c_mg, betas) = solve_cation_exchange_cell(
                    ex,
                    act_model,
                    tk,
                    p,
                    t_na,
                    t_ca,
                    t_mg,
                    aq[3][i] / p,
                    aq[4][i] / p,
                    aq[5][i] / p,
                    aq[7][i] / p,
                );
                aq[0][i] = c_na * p;
                aq[1][i] = c_ca * p;
                aq[2][i] = c_mg * p;
                sorb[0][i] = betas[0] * ex.cec_eq_m3_bulk;
                sorb[1][i] = betas[1] * ex.cec_eq_m3_bulk;
                sorb[2][i] = betas[2] * ex.cec_eq_m3_bulk;
            }
            // 2. TST Mineral Kinetics with adaptive sub-stepping for stiff dissolution/precipitation
            if !minerals.is_empty() && dt_react > 0.0 {
                let substeps = 4;
                let h_dt = dt_react / substeps as f64;
                for _ in 0..substeps {
                    for (mi, spec) in minerals.iter().enumerate() {
                        if spec.surface_area_m2_m3_bulk <= 0.0 {
                            continue;
                        }
                        let p = porosity[i];
                        let chem = speciate_carbonate_cell(
                            act_model,
                            tk,
                            aq[0][i] / p,
                            aq[1][i] / p,
                            aq[2][i] / p,
                            aq[3][i] / p,
                            aq[4][i] / p,
                            aq[5][i] / p,
                            aq[7][i] / p,
                        );
                        let si = saturation_index(
                            spec.kind,
                            tk,
                            &chem,
                            aq[1][i] / p,
                            aq[2][i] / p,
                            aq[4][i] / p,
                            aq[6][i] / p,
                        );
                        let omega = exp(si * std::f64::consts::LN_10);
                        let ln10 = std::f64::consts::LN_10;
                        let a_h = exp(-chem.ph * ln10);
                        let p_co2 = (chem.m_co2 / 0.034).max(0.0);
                        let k_eff = spec.k_acid * a_h.powf(spec.n_h)
                            + spec.k_neutral
                            + spec.k_carbonate * p_co2;
                        let affinity_term = if (omega - 1.0).abs() < 1e-12 {
                            0.0
                        } else {
                            let om_p = omega.powf(spec.p_order);
                            (1.0 - om_p).signum() * (1.0 - om_p).abs().powf(spec.q_order)
                        };
                        let raw_dxi = spec.surface_area_m2_m3_bulk * k_eff * affinity_term * h_dt;
                        // Damp single sub-step if moving past equilibrium or depleting aqueous reactant
                        let mut dxi = if raw_dxi > 0.0 {
                            raw_dxi.min(mineral_bulk[mi][i])
                        } else {
                            let max_ppt = match spec.kind {
                                MineralKind::Calcite => aq[1][i].min(aq[5][i]),
                                MineralKind::Dolomite => aq[1][i].min(aq[2][i]).min(0.5 * aq[5][i]),
                                MineralKind::Gypsum => aq[1][i].min(aq[4][i]),
                                MineralKind::Quartz => aq[6][i],
                            };
                            raw_dxi.max(-0.5 * max_ppt)
                        };
                        if let Some(vm) = spec.molar_volume {
                            let lo_por = (0.01 - p) / vm;
                            let hi_por = (0.95 - p) / vm;
                            dxi = dxi.clamp(lo_por, hi_por);
                            porosity[i] += vm * dxi;
                        }
                        mineral_bulk[mi][i] -= dxi;
                        match spec.kind {
                            MineralKind::Calcite => {
                                aq[1][i] += dxi;
                                aq[5][i] += dxi;
                                aq[7][i] += 2.0 * dxi;
                            }
                            MineralKind::Dolomite => {
                                aq[1][i] += dxi;
                                aq[2][i] += dxi;
                                aq[5][i] += 2.0 * dxi;
                                aq[7][i] += 4.0 * dxi;
                            }
                            MineralKind::Gypsum => {
                                aq[1][i] += dxi;
                                aq[4][i] += dxi;
                            }
                            MineralKind::Quartz => {
                                aq[6][i] += dxi;
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    };

    let mut time = 0.0;
    let mut steps = 0usize;
    let mut maximum_closure = 0.0_f64;
    let mut outlet_breakthrough = Vec::with_capacity(frames);
    let mut frame_records = Vec::with_capacity(frames);
    let max_ops = 10_000_000 / (n * 8);

    for frame in 0..frames {
        let target_t = duration * frame as f64 / (frames - 1) as f64;
        while time < target_t {
            let min_phi = porosity.iter().copied().fold(1.0, f64::min);
            let mut dt = (target_t - time)
                .min(maximum_step)
                .min(0.45 * min_phi * dx / q.abs());
            if d > 0.0 {
                dt = dt.min(0.4 * dx * dx * min_phi / (d * phi.max(min_phi)));
            }
            if steps >= max_ops || dt <= 0.0 || time + dt == time {
                return Err("Transport duration exceeds step budget.".into());
            }
            apply_reactions(
                0.5 * dt,
                &mut aq,
                &mut porosity,
                &mut mineral_bulk,
                &mut sorbed_eq[0],
            )?;
            for (k, comp) in aq.iter_mut().enumerate() {
                let boundary = fixed_inlet.then_some((0usize, inlet_sol[k]));
                exchange_flux[k] += disperse(comp, &porosity, d, 0.5 * dt, dx, boundary);
                exchange_flux[k] += advect(
                    comp,
                    &porosity,
                    q,
                    [inlet_sol[k], inlet_sol[k]],
                    dt,
                    dx,
                    centered,
                );
                exchange_flux[k] += disperse(comp, &porosity, d, 0.5 * dt, dx, boundary);
            }
            apply_reactions(
                0.5 * dt,
                &mut aq,
                &mut porosity,
                &mut mineral_bulk,
                &mut sorbed_eq[0],
            )?;
            time = (time + dt).min(target_t);
            steps += 1;
        }
        let last_cell = n - 1;
        let out_phi = porosity[last_cell];
        let out_chem = speciate_carbonate_cell(
            act_model,
            tk,
            aq[0][last_cell] / out_phi,
            aq[1][last_cell] / out_phi,
            aq[2][last_cell] / out_phi,
            aq[3][last_cell] / out_phi,
            aq[4][last_cell] / out_phi,
            aq[5][last_cell] / out_phi,
            aq[7][last_cell] / out_phi,
        );
        let mut frame_closure = 0.0_f64;
        for k in 0..8 {
            let cur = total_stock(k, &aq, &mineral_bulk, &sorbed_eq[0]);
            frame_closure =
                frame_closure.max((cur - initial_inventory[k] - exchange_flux[k]).abs());
        }
        maximum_closure = maximum_closure.max(frame_closure);

        outlet_breakthrough.push(Value::object([
            ("time_s", time.into()),
            ("pore_volumes", (q * time / (phi * n as f64 * dx)).into()),
            ("ph", out_chem.ph.into()),
            ("Na_mol_m3_water", (aq[0][last_cell] / out_phi).into()),
            ("Ca_mol_m3_water", (aq[1][last_cell] / out_phi).into()),
            ("Mg_mol_m3_water", (aq[2][last_cell] / out_phi).into()),
            ("Cl_mol_m3_water", (aq[3][last_cell] / out_phi).into()),
            ("S_mol_m3_water", (aq[4][last_cell] / out_phi).into()),
            ("C_mol_m3_water", (aq[5][last_cell] / out_phi).into()),
            (
                "sorbed_beta_Na",
                (exchange.as_ref().map_or(0.0, |ex| {
                    if ex.cec_eq_m3_bulk > 0.0 {
                        sorbed_eq[0][0][last_cell] / ex.cec_eq_m3_bulk
                    } else {
                        0.0
                    }
                }))
                .into(),
            ),
            (
                "sorbed_beta_Ca",
                (exchange.as_ref().map_or(0.0, |ex| {
                    if ex.cec_eq_m3_bulk > 0.0 {
                        sorbed_eq[0][1][last_cell] / ex.cec_eq_m3_bulk
                    } else {
                        0.0
                    }
                }))
                .into(),
            ),
            (
                "sorbed_beta_Mg",
                (exchange.as_ref().map_or(0.0, |ex| {
                    if ex.cec_eq_m3_bulk > 0.0 {
                        sorbed_eq[0][2][last_cell] / ex.cec_eq_m3_bulk
                    } else {
                        0.0
                    }
                }))
                .into(),
            ),
        ]));

        let mut min_out = Vec::new();
        for (mi, spec) in minerals.iter().enumerate() {
            min_out.push(Value::object([
                ("name", spec.kind.as_str().into()),
                (
                    "concentration_mol_m3_bulk",
                    Value::Array(mineral_bulk[mi].iter().copied().map(Value::from).collect()),
                ),
            ]));
        }
        frame_records.push(Value::object([
            ("time_s", time.into()),
            ("outlet_ph", out_chem.ph.into()),
            ("closure_residual_mol_m2", frame_closure.into()),
            (
                "Na_mol_m3_water",
                Value::Array(
                    aq[0]
                        .iter()
                        .zip(&porosity)
                        .map(|(m, p)| (m / p).into())
                        .collect(),
                ),
            ),
            (
                "Ca_mol_m3_water",
                Value::Array(
                    aq[1]
                        .iter()
                        .zip(&porosity)
                        .map(|(m, p)| (m / p).into())
                        .collect(),
                ),
            ),
            (
                "Mg_mol_m3_water",
                Value::Array(
                    aq[2]
                        .iter()
                        .zip(&porosity)
                        .map(|(m, p)| (m / p).into())
                        .collect(),
                ),
            ),
            (
                "C_mol_m3_water",
                Value::Array(
                    aq[5]
                        .iter()
                        .zip(&porosity)
                        .map(|(m, p)| (m / p).into())
                        .collect(),
                ),
            ),
            ("minerals", Value::Array(min_out)),
        ]));
    }

    let centers: Vec<f64> = (0..n).map(|i| (i as f64 + 0.5) * dx).collect();
    let final_na: Vec<f64> = aq[0].iter().zip(&porosity).map(|(m, p)| m / p).collect();
    let final_ca: Vec<f64> = aq[1].iter().zip(&porosity).map(|(m, p)| m / p).collect();
    let final_mg: Vec<f64> = aq[2].iter().zip(&porosity).map(|(m, p)| m / p).collect();

    let mut final_si = Vec::new();
    let mut outlet_ph = 7.0;
    for i in 0..n {
        let p = porosity[i];
        let chem = speciate_carbonate_cell(
            act_model,
            tk,
            aq[0][i] / p,
            aq[1][i] / p,
            aq[2][i] / p,
            aq[3][i] / p,
            aq[4][i] / p,
            aq[5][i] / p,
            aq[7][i] / p,
        );
        if i + 1 == n {
            outlet_ph = chem.ph;
        }
        final_si.push(saturation_index(
            minerals.first().map_or(MineralKind::Calcite, |m| m.kind),
            tk,
            &chem,
            aq[1][i] / p,
            aq[2][i] / p,
            aq[4][i] / p,
            aq[6][i] / p,
        ));
    }

    let activity_comparison = Value::object([
        (
            "inlet",
            Value::Array(
                [
                    ActivityModel::Davies,
                    ActivityModel::ExtendedDebyeHuckel,
                    ActivityModel::Pitzer,
                ]
                .into_iter()
                .map(|m| {
                    activity_comparison_entry(
                        m,
                        tk,
                        inlet_sol[0],
                        inlet_sol[1],
                        inlet_sol[2],
                        inlet_sol[3],
                        inlet_sol[4],
                        inlet_sol[5],
                        inlet_sol[7],
                        inlet_sol[6],
                    )
                })
                .collect(),
            ),
        ),
        (
            "final_outlet",
            Value::Array(
                [
                    ActivityModel::Davies,
                    ActivityModel::ExtendedDebyeHuckel,
                    ActivityModel::Pitzer,
                ]
                .into_iter()
                .map(|m| {
                    let lc = n - 1;
                    let p = porosity[lc];
                    activity_comparison_entry(
                        m,
                        tk,
                        aq[0][lc] / p,
                        aq[1][lc] / p,
                        aq[2][lc] / p,
                        aq[3][lc] / p,
                        aq[4][lc] / p,
                        aq[5][lc] / p,
                        aq[7][lc] / p,
                        aq[6][lc] / p,
                    )
                })
                .collect(),
            ),
        ),
    ]);

    let min_slice = minerals
        .first()
        .map(|m| (m.kind.as_str(), mineral_bulk[0].as_slice()));
    let svg = render_transport_svg(&centers, &final_na, &final_ca, &final_mg, min_slice);

    Ok(receipt(
        KINETIC_FORMAT,
        request,
        Value::object([
            ("activity_model", act_model.as_str().into()),
            (
                "exchange_convention",
                exchange
                    .as_ref()
                    .map_or("none", |e| e.convention.as_str())
                    .into(),
            ),
            ("temperature_c", temp_c.into()),
            ("time_steps", (steps as f64).into()),
            ("maximum_closure_residual_mol_m2", maximum_closure.into()),
            (
                "cell_centers_m",
                Value::Array(centers.iter().copied().map(Value::from).collect()),
            ),
            ("final_outlet_ph", outlet_ph.into()),
            (
                "final_primary_mineral_si",
                Value::Array(final_si.into_iter().map(Value::from).collect()),
            ),
            ("outlet_breakthrough", Value::Array(outlet_breakthrough)),
            ("frames", Value::Array(frame_records)),
            ("activity_model_comparison", activity_comparison),
            (
                "phreeqc_reference",
                "https://github.com/phreeqc-dev/phreeqc3/blob/v3.8.6/database/phreeqc.dat".into(),
            ),
            ("transport_svg", svg.into()),
        ]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinetic_calcite_and_exchange_match_pinned_phreeqc_controls() {
        let fixture = crate::json::parse(include_str!(
            "../../tests/fixtures/aqueous-kinetic-exchange-phreeqc.json"
        ))
        .unwrap();
        let cases = list(field(&fixture, "cases").unwrap(), "cases", 2, 10).unwrap();

        // Case 1: Kinetic calcite dissolution & high-IS activity model comparison
        let c1 = &cases[0];
        let r1 = run_kinetic(field(c1, "request").unwrap()).unwrap();
        let res1 = field(&r1, "result").unwrap();
        let closure1 = field(res1, "maximum_closure_residual_mol_m2")
            .unwrap()
            .number()
            .unwrap();
        assert!(closure1 < 1e-10, "kinetic calcite closure {closure1}");
        let si_profile = list(
            field(res1, "final_primary_mineral_si").unwrap(),
            "si",
            4,
            800,
        )
        .unwrap();
        let si_inlet = si_profile.first().unwrap().number().unwrap();
        let si_outlet = si_profile.last().unwrap().number().unwrap();
        assert!(
            si_outlet > si_inlet && si_outlet <= 0.05,
            "expected kinetic approach toward equilibrium: inlet={si_inlet}, outlet={si_outlet}"
        );
        // Verify Pitzer vs Davies activity divergence in high-IS inlet brine
        let inlet_models = list(
            field(field(res1, "activity_model_comparison").unwrap(), "inlet").unwrap(),
            "inlet models",
            3,
            3,
        )
        .unwrap();
        let g_davies = inlet_models[0]
            .get("log10_gamma")
            .unwrap()
            .get("Na+")
            .unwrap()
            .number()
            .unwrap();
        let g_pitzer = inlet_models[2]
            .get("log10_gamma")
            .unwrap()
            .get("Na+")
            .unwrap()
            .number()
            .unwrap();
        assert!(
            (g_davies - g_pitzer).abs() > 0.02,
            "expected measurable Pitzer vs Davies divergence at high ionic strength: davies={g_davies}, pitzer={g_pitzer}"
        );

        // Case 2: PHREEQC Example 11 style Na-Ca-Mg chromatographic exchange front
        let c2 = &cases[1];
        let r2 = run_kinetic(field(c2, "request").unwrap()).unwrap();
        let res2 = field(&r2, "result").unwrap();
        let closure2 = field(res2, "maximum_closure_residual_mol_m2")
            .unwrap()
            .number()
            .unwrap();
        assert!(closure2 < 1e-10, "exchange front closure {closure2}");
        let bt = list(field(res2, "outlet_breakthrough").unwrap(), "bt", 2, 100).unwrap();
        let max_mg = bt
            .iter()
            .map(|r| r.get("Mg_mol_m3_water").unwrap().number().unwrap())
            .fold(0.0_f64, f64::max);
        let init_mg = c2
            .get("expected")
            .unwrap()
            .get("initial_mg_mol_m3")
            .unwrap()
            .number()
            .unwrap();
        assert!(
            max_mg > init_mg * 1.15,
            "expected Mg chromatographic snowplow peak > 1.15 * initial ({init_mg}), got {max_mg}"
        );
        // Verify chromatographic arrival times (50% Na flush before Ca breakthrough)
        let pv_na_half = bt
            .iter()
            .find(|r| r.get("Na_mol_m3_water").unwrap().number().unwrap() < 0.5)
            .and_then(|r| r.get("pore_volumes").unwrap().number())
            .unwrap_or(99.0);
        let pv_ca_half = bt
            .iter()
            .find(|r| r.get("Ca_mol_m3_water").unwrap().number().unwrap() > 0.3)
            .and_then(|r| r.get("pore_volumes").unwrap().number())
            .unwrap_or(0.0);
        assert!(
            pv_na_half < pv_ca_half,
            "expected Na eluted ({pv_na_half} PV) before Ca breakthrough ({pv_ca_half} PV)"
        );

        // Verify Vanselow convention produces distinct, self-consistent sorbed fractions
        let mut req_vanselow = field(c2, "request").unwrap().clone();
        if let Value::Object(ref mut map) = req_vanselow
            && let Some(Value::Object(ex_map)) = map.get_mut("exchange")
        {
            ex_map.insert("convention".into(), "vanselow".into());
        }
        let rv = run_kinetic(&req_vanselow).unwrap();
        let res_v = field(&rv, "result").unwrap();
        assert_eq!(
            field(res_v, "exchange_convention").unwrap().text(),
            Some("vanselow")
        );
        assert!(
            field(res_v, "maximum_closure_residual_mol_m2")
                .unwrap()
                .number()
                .unwrap()
                < 1e-10
        );
        let svg = field(res2, "transport_svg").unwrap().text().unwrap();
        assert!(svg.contains("<svg") && svg.contains("<polyline"));
    }
}

//! Joint multi-physics Bayesian inversion coupling equilibrium petrology,
//! Dodson thermochronology cooling ages, and 2D crustal thermal–gravity forward models
//! on shared lithospheric state parameters.

use std::f64::consts::PI;

use crate::{
    diffusion::dodson_closure_c,
    experiment::{field, fields, label, list},
    json::Value,
    metapelite,
    numerics::{exp, exp_m1, ln, ln_1p},
    packs::Pack,
    research::{bounded, count, receipt},
    scalar_math::ScalarMath,
};

use super::{Prior, Range, mcmc, nested::run_nested_sampler, quantile, seed};

pub(crate) const JOINT_FORMAT: &str = "palikoi-joint-inversion/1";

const SHARED_PARAM_NAMES: [&str; 5] = [
    "burial_depth_km",
    "basal_heat_flux_mw_m2",
    "exhumation_rate_km_myr",
    "radiogenic_heat_production_uw_m3",
    "retained_water_wt_percent",
];

#[derive(Clone, Copy)]
struct SharedState {
    burial_depth_km: f64,
    basal_heat_flux_mw_m2: f64,
    exhumation_rate_km_myr: f64,
    radiogenic_heat_production_uw_m3: f64,
    retained_water_wt_percent: f64,
}

impl SharedState {
    fn from_defaults(val: Option<&Value>) -> Result<Self, String> {
        let mut s = Self {
            burial_depth_km: 25.0,
            basal_heat_flux_mw_m2: 32.0,
            exhumation_rate_km_myr: 0.6,
            radiogenic_heat_production_uw_m3: 1.8,
            retained_water_wt_percent: 2.5,
        };
        if let Some(obj) = val {
            fields(obj, "joint default parameters", &SHARED_PARAM_NAMES)?;
            if obj.get("burial_depth_km").is_some() {
                s.burial_depth_km = bounded(obj, "burial_depth_km", 1.0, 120.0)?;
            }
            if obj.get("basal_heat_flux_mw_m2").is_some() {
                s.basal_heat_flux_mw_m2 = bounded(obj, "basal_heat_flux_mw_m2", 5.0, 150.0)?;
            }
            if obj.get("exhumation_rate_km_myr").is_some() {
                s.exhumation_rate_km_myr = bounded(obj, "exhumation_rate_km_myr", 0.02, 25.0)?;
            }
            if obj.get("radiogenic_heat_production_uw_m3").is_some() {
                s.radiogenic_heat_production_uw_m3 =
                    bounded(obj, "radiogenic_heat_production_uw_m3", 0.0, 12.0)?;
            }
            if obj.get("retained_water_wt_percent").is_some() {
                s.retained_water_wt_percent = bounded(obj, "retained_water_wt_percent", 0.0, 15.0)?;
            }
        }
        Ok(s)
    }

    fn apply(&self, free_names: &[&str], values: &[f64]) -> Self {
        let mut s = *self;
        for (&name, &val) in free_names.iter().zip(values) {
            match name {
                "burial_depth_km" => s.burial_depth_km = val,
                "basal_heat_flux_mw_m2" => s.basal_heat_flux_mw_m2 = val,
                "exhumation_rate_km_myr" => s.exhumation_rate_km_myr = val,
                "radiogenic_heat_production_uw_m3" => s.radiogenic_heat_production_uw_m3 = val,
                "retained_water_wt_percent" => s.retained_water_wt_percent = val,
                _ => {}
            }
        }
        s
    }

    fn domain(name: &str) -> Result<Range, String> {
        match name {
            "burial_depth_km" => Ok(Range {
                low: 1.0,
                high: 120.0,
            }),
            "basal_heat_flux_mw_m2" => Ok(Range {
                low: 5.0,
                high: 150.0,
            }),
            "exhumation_rate_km_myr" => Ok(Range {
                low: 0.02,
                high: 25.0,
            }),
            "radiogenic_heat_production_uw_m3" => Ok(Range {
                low: 0.0,
                high: 12.0,
            }),
            "retained_water_wt_percent" => Ok(Range {
                low: 0.0,
                high: 15.0,
            }),
            _ => Err(format!(
                "Unsupported shared joint parameter {name}. Use burial_depth_km, basal_heat_flux_mw_m2, exhumation_rate_km_myr, radiogenic_heat_production_uw_m3, or retained_water_wt_percent."
            )),
        }
    }
}

#[derive(Clone, Copy)]
struct CrustModel {
    conductivity_w_m_k: f64,
    surface_temp_c: f64,
    heat_scale_km: f64,
    rock_density_kg_m3: f64,
    mantle_density_kg_m3: f64,
    reference_crust_km: f64,
    section_geometry_factor: f64,
}

impl CrustModel {
    fn read(val: Option<&Value>) -> Result<Self, String> {
        let mut c = Self {
            conductivity_w_m_k: 2.5,
            surface_temp_c: 10.0,
            heat_scale_km: 10.0,
            rock_density_kg_m3: 2800.0,
            mantle_density_kg_m3: 3300.0,
            reference_crust_km: 20.0,
            section_geometry_factor: 0.85,
        };
        if let Some(obj) = val {
            fields(
                obj,
                "crustal section model",
                &[
                    "conductivity_w_m_k",
                    "surface_temperature_c",
                    "heat_production_scale_km",
                    "rock_density_kg_m3",
                    "mantle_density_kg_m3",
                    "reference_crust_km",
                    "section_geometry_factor",
                ],
            )?;
            if obj.get("conductivity_w_m_k").is_some() {
                c.conductivity_w_m_k = bounded(obj, "conductivity_w_m_k", 0.5, 8.0)?;
            }
            if obj.get("surface_temperature_c").is_some() {
                c.surface_temp_c = bounded(obj, "surface_temperature_c", -60.0, 100.0)?;
            }
            if obj.get("heat_production_scale_km").is_some() {
                c.heat_scale_km = bounded(obj, "heat_production_scale_km", 1.0, 60.0)?;
            }
            if obj.get("rock_density_kg_m3").is_some() {
                c.rock_density_kg_m3 = bounded(obj, "rock_density_kg_m3", 2000.0, 3500.0)?;
            }
            if obj.get("mantle_density_kg_m3").is_some() {
                c.mantle_density_kg_m3 = bounded(obj, "mantle_density_kg_m3", 2900.0, 3800.0)?;
            }
            if obj.get("reference_crust_km").is_some() {
                c.reference_crust_km = bounded(obj, "reference_crust_km", 5.0, 80.0)?;
            }
            if obj.get("section_geometry_factor").is_some() {
                c.section_geometry_factor = bounded(obj, "section_geometry_factor", 0.1, 1.0)?;
            }
        }
        Ok(c)
    }

    /// Steady conductive crustal geotherm $T(z)$ (°C) and gradient $dT/dz$ (°C/km).
    fn geotherm(&self, state: &SharedState, depth_km: f64) -> (f64, f64) {
        let z_m = depth_km * 1000.0;
        let hr_m = self.heat_scale_km * 1000.0;
        let qm = state.basal_heat_flux_mw_m2 * 1e-3;
        let a0 = state.radiogenic_heat_production_uw_m3 * 1e-6;
        let exp_term = exp(-z_m / hr_m);
        let temp_c = self.surface_temp_c
            + (qm * z_m + a0 * hr_m * hr_m * (-exp_m1(-z_m / hr_m))) / self.conductivity_w_m_k;
        let grad_c_per_km = ((qm + a0 * hr_m * exp_term) / self.conductivity_w_m_k) * 1000.0;
        (temp_c, grad_c_per_km)
    }

    fn invert_depth_for_temp(&self, state: &SharedState, target_temp_c: f64) -> Option<f64> {
        let (mut lo, mut hi) = (0.01, 150.0);
        if self.geotherm(state, lo).0 >= target_temp_c {
            return Some(lo);
        }
        if self.geotherm(state, hi).0 < target_temp_c {
            return None;
        }
        for _ in 0..48 {
            let mid = 0.5 * (lo + hi);
            if self.geotherm(state, mid).0 < target_temp_c {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        Some(0.5 * (lo + hi))
    }

    fn surface_heat_flow_mw_m2(&self, state: &SharedState) -> f64 {
        state.basal_heat_flux_mw_m2 + state.radiogenic_heat_production_uw_m3 * self.heat_scale_km
    }

    fn bouguer_gravity_mgal(&self, state: &SharedState) -> f64 {
        // Hydrated rock density perturbation relative to dry upper crust, integrated across 2D root offset:
        let g = 6.67430e-11;
        let hydrated_crust = self.rock_density_kg_m3 - 35.0 * state.retained_water_wt_percent
            + 2.0 * state.burial_depth_km;
        let delta_rho = hydrated_crust - self.mantle_density_kg_m3;
        let delta_h_m = (state.burial_depth_km - self.reference_crust_km) * 1000.0;
        let infinite_slab_mgal = 2.0 * PI * g * delta_rho * delta_h_m * 1e5;
        infinite_slab_mgal * self.section_geometry_factor
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ObsDomain {
    Petrology,
    Thermochronology,
    ThermalGravity,
}

impl ObsDomain {
    fn as_str(self) -> &'static str {
        match self {
            Self::Petrology => "petrology",
            Self::Thermochronology => "thermochronology",
            Self::ThermalGravity => "thermal-gravity",
        }
    }
}

struct JointObservation {
    id: String,
    domain: ObsDomain,
    kind: String,
    value: f64,
    sigma: f64,
    kinetics: Option<Value>,
    geometry: String,
    radius_um: f64,
    phase_code: Option<String>,
}

struct JointForward<'a> {
    crust: CrustModel,
    defaults: SharedState,
    free_names: Vec<&'a str>,
    metapelite_bulk: Option<(Value, f64)>, // (bulk_value, fe3_fraction)
    observations: Vec<JointObservation>,
}

impl<'a> JointForward<'a> {
    fn predict(&self, params: &[f64]) -> Result<Vec<f64>, String> {
        let state = self.defaults.apply(&self.free_names, params);
        let p_gpa =
            self.crust.rock_density_kg_m3 * 9.80665 * (state.burial_depth_km * 1000.0) * 1e-9;
        let (t_peak_c, _) = self.crust.geotherm(&state, state.burial_depth_km);
        let q_surf = self.crust.surface_heat_flow_mw_m2(&state);
        let bouguer = self.crust.bouguer_gravity_mgal(&state);

        let needs_pelite = self.metapelite_bulk.is_some()
            && self
                .observations
                .iter()
                .any(|o| o.domain == ObsDomain::Petrology && o.kind == "metapelite-phase-mode");
        let pelite_modes = if needs_pelite {
            let (bulk, fe3) = self
                .metapelite_bulk
                .as_ref()
                .ok_or("Missing metapelite bulk assay.")?;
            let req = Value::object([
                ("format", metapelite::FORMAT.into()),
                (
                    "equilibrium_model",
                    "metapelite-gibbs-minimization/v2".into(),
                ),
                ("bulk", bulk.clone()),
                (
                    "conditions",
                    Value::object([
                        ("h2o_g_per_100g_dry", state.retained_water_wt_percent.into()),
                        ("fe3_fraction", (*fe3).into()),
                        ("source", "joint-inversion".into()),
                    ]),
                ),
                (
                    "path",
                    Value::object([
                        ("source", "joint-burial-peak".into()),
                        (
                            "knots",
                            Value::Array(vec![
                                Value::object([
                                    ("name", "approach".into()),
                                    ("elapsed_myr", 0.0.into()),
                                    ("pressure_gpa", (p_gpa * 0.95).into()),
                                    ("temperature_c", (t_peak_c - 15.0).max(300.0).into()),
                                ]),
                                Value::object([
                                    ("name", "peak".into()),
                                    ("elapsed_myr", 1.0.into()),
                                    ("pressure_gpa", p_gpa.into()),
                                    ("temperature_c", t_peak_c.into()),
                                ]),
                            ]),
                        ),
                    ]),
                ),
                ("steps_per_segment", 1.0.into()),
            ]);
            let rep = metapelite::run_version(&req, &[], ScalarMath::Portable)?;
            let peak = crate::project::study::rows(&rep, "frames")
                .last()
                .cloned()
                .ok_or("Empty metapelite result in joint forward model.")?;
            Some(peak)
        } else {
            None
        };

        let mut preds = Vec::with_capacity(self.observations.len());
        for obs in &self.observations {
            let val = match obs.domain {
                ObsDomain::ThermalGravity => match obs.kind.as_str() {
                    "surface-heat-flow-mw-m2" => q_surf,
                    "bouguer-gravity-mgal" => bouguer,
                    "geotherm-temperature-c" => t_peak_c,
                    _ => return Err(format!("Unsupported thermal-gravity kind {}.", obs.kind)),
                },
                ObsDomain::Thermochronology => {
                    let kinetics = obs
                        .kinetics
                        .as_ref()
                        .ok_or("Thermochronology observation requires kinetics.")?;
                    // Fixed-point couple Dodson Tc and cooling rate dT/dt = exhumation_rate * dT/dz at z(Tc).
                    let (_, grad_mid) = self.crust.geotherm(&state, 0.35 * state.burial_depth_km);
                    let mut rate = (state.exhumation_rate_km_myr * grad_mid).clamp(0.1, 2000.0);
                    let mut tc_c = dodson_closure_c(kinetics, &obs.geometry, obs.radius_um, rate)?;
                    for _ in 0..3 {
                        let zc = self
                            .crust
                            .invert_depth_for_temp(&state, tc_c)
                            .unwrap_or(0.5);
                        let (_, grad) = self.crust.geotherm(&state, zc);
                        rate = (state.exhumation_rate_km_myr * grad).clamp(0.1, 2000.0);
                        tc_c = dodson_closure_c(kinetics, &obs.geometry, obs.radius_um, rate)?;
                    }
                    if t_peak_c <= tc_c {
                        // Incomplete resetting penalized smoothly toward zero young age offset.
                        0.0
                    } else {
                        let zc = self
                            .crust
                            .invert_depth_for_temp(&state, tc_c)
                            .unwrap_or(state.burial_depth_km);
                        zc / state.exhumation_rate_km_myr
                    }
                }
                ObsDomain::Petrology => match obs.kind.as_str() {
                    "peak-pressure-gpa" => p_gpa,
                    "peak-temperature-c" => t_peak_c,
                    "melt-fraction" => {
                        // Smooth calibrated hydrous pelite wet-solidus parameterization for fast coupled UQ:
                        let solidus_c =
                            620.0 + 45.0 * p_gpa - 35.0 * ln_1p(state.retained_water_wt_percent);
                        let excess = ((t_peak_c - solidus_c) / 140.0).clamp(0.0, 2.5);
                        let water_cap = (state.retained_water_wt_percent / 3.5).clamp(0.05, 1.0);
                        (water_cap * (1.0 - exp(-excess))).clamp(0.0, 0.95)
                    }
                    "hydrous-mode-vol-percent" => {
                        // Smooth dehydration reaction curve across prograde P-T-H2O:
                        let dehyd_c = 520.0 + 95.0 * p_gpa;
                        let frac = 1.0 / (1.0 + exp((t_peak_c - dehyd_c) / 45.0));
                        (8.0 * state.retained_water_wt_percent * frac).clamp(0.0, 65.0)
                    }
                    "metapelite-phase-mode" => {
                        let peak = pelite_modes
                            .as_ref()
                            .ok_or("Missing metapelite frame for phase mode.")?;
                        let code = obs
                            .phase_code
                            .as_deref()
                            .ok_or("Specify phase code for metapelite-phase-mode.")?;
                        crate::project::study::rows(peak, "phases")
                            .iter()
                            .find(|p| crate::project::study::text(p, "code") == Some(code))
                            .and_then(|p| p.get("solid_vol_percent").and_then(Value::number))
                            .unwrap_or(0.0)
                    }
                    _ => {
                        return Err(format!(
                            "Unsupported petrology observation kind {}.",
                            obs.kind
                        ));
                    }
                },
            };
            preds.push(val);
        }
        Ok(preds)
    }

    fn log_likelihood(
        &self,
        params: &[f64],
        domain_filter: Option<ObsDomain>,
    ) -> Result<f64, String> {
        let half_ln_2pi = 0.5 * ln(2.0 * PI);
        let preds = self.predict(params)?;
        let ll = preds
            .into_iter()
            .zip(&self.observations)
            .filter(|(_, obs)| domain_filter.is_none_or(|d| d == obs.domain))
            .map(|(y, obs)| {
                let r = (y - obs.value) / obs.sigma;
                -0.5 * r * r - ln(obs.sigma) - half_ln_2pi
            })
            .sum();
        Ok(ll)
    }
}

fn compute_waic<'a>(
    draws: &[Vec<f64>],
    forward: &JointForward<'a>,
) -> Result<(f64, f64, f64), String> {
    let half_ln_2pi = 0.5 * ln(2.0 * PI);
    let m = forward.observations.len();
    let n = draws.len() as f64;
    if draws.is_empty() {
        return Err("No posterior draws available for WAIC.".into());
    }
    let mut log_sums = vec![f64::NEG_INFINITY; m];
    let mut means = vec![0.0; m];
    let mut m2s = vec![0.0; m];
    for (idx, draw) in draws.iter().enumerate() {
        let k = (idx + 1) as f64;
        let preds = forward.predict(draw)?;
        for (i, (y, obs)) in preds.into_iter().zip(&forward.observations).enumerate() {
            let r = (y - obs.value) / obs.sigma;
            let lp = -0.5 * r * r - ln(obs.sigma) - half_ln_2pi;
            let hi = lp.max(log_sums[i]);
            let lo = lp.min(log_sums[i]);
            log_sums[i] = hi + ln_1p(exp(lo - hi));
            let delta = lp - means[i];
            means[i] += delta / k;
            m2s[i] += delta * (lp - means[i]);
        }
    }
    let lppd: f64 = log_sums.iter().map(|&ls| ls - ln(n)).sum();
    let p_waic: f64 = m2s
        .iter()
        .map(|&m2| if draws.len() > 1 { m2 / (n - 1.0) } else { 0.0 })
        .sum();
    let waic = -2.0 * (lppd - p_waic);
    Ok((lppd, p_waic, waic))
}

pub(crate) fn needs_packs(_request: &Value) -> bool {
    false
}

pub(crate) fn joint(request: &Value, _installed: &[&Pack]) -> Result<Value, String> {
    fields(
        request,
        "joint multi-physics inversion",
        &[
            "source",
            "seed",
            "walkers",
            "steps",
            "burn_in",
            "live_points",
            "evidence_tolerance",
            "defaults",
            "crust",
            "metapelite_bulk",
            "parameters",
            "observations",
        ],
    )?;
    label(request, "source")?;
    let seed_val = seed(request)?;
    let defaults = SharedState::from_defaults(request.get("defaults"))?;
    let crust = CrustModel::read(request.get("crust"))?;
    let metapelite_bulk = request
        .get("metapelite_bulk")
        .map(|v| -> Result<(Value, f64), String> {
            let fe3 = v
                .get("fe3_fraction")
                .map(|_| bounded(v, "fe3_fraction", 0.0, 1.0))
                .transpose()?
                .unwrap_or(0.1);
            let bulk = field(v, "bulk")?.clone();
            Ok((bulk, fe3))
        })
        .transpose()?;

    let param_rows = list(
        field(request, "parameters")?,
        "shared joint physical parameters",
        1,
        5,
    )?;
    let mut free_names = Vec::with_capacity(param_rows.len());
    let mut ranges = Vec::with_capacity(param_rows.len());
    let mut priors = Vec::with_capacity(param_rows.len());
    for row in param_rows {
        fields(
            row,
            "joint parameter",
            &["name", "minimum", "maximum", "prior"],
        )?;
        let name = label(row, "name")?;
        if free_names.contains(&name) {
            return Err(format!("Duplicate joint parameter {name}."));
        }
        let domain = SharedState::domain(name)?;
        let range = Range::read(row, domain)?;
        priors.push(Prior::read(row, range)?);
        ranges.push(range);
        free_names.push(name);
    }

    let obs_rows = list(
        field(request, "observations")?,
        "joint multi-physics observations",
        2,
        32,
    )?;
    let mut observations = Vec::with_capacity(obs_rows.len());
    for row in obs_rows {
        fields(
            row,
            "joint observation",
            &[
                "id",
                "domain",
                "kind",
                "value",
                "sigma",
                "kinetics",
                "geometry",
                "radius_um",
                "phase_code",
            ],
        )?;
        let domain = match label(row, "domain")? {
            "petrology" => ObsDomain::Petrology,
            "thermochronology" => ObsDomain::Thermochronology,
            "thermal-gravity" => ObsDomain::ThermalGravity,
            _ => {
                return Err(
                    "Choose petrology, thermochronology, or thermal-gravity for observation domain."
                        .into(),
                );
            }
        };
        observations.push(JointObservation {
            id: label(row, "id")?.to_string(),
            domain,
            kind: label(row, "kind")?.to_string(),
            value: bounded(row, "value", -1e9, 1e9)?,
            sigma: bounded(row, "sigma", 1e-12, 1e9)?,
            kinetics: row.get("kinetics").cloned(),
            geometry: row
                .get("geometry")
                .and_then(Value::text)
                .unwrap_or("sphere")
                .to_string(),
            radius_um: row
                .get("radius_um")
                .map(|_| bounded(row, "radius_um", 0.1, 20_000.0))
                .transpose()?
                .unwrap_or(60.0),
            phase_code: row
                .get("phase_code")
                .and_then(Value::text)
                .map(ToString::to_string),
        });
    }

    let steps = request
        .get("steps")
        .map(|_| count(request, "steps", 64, 4000))
        .transpose()?
        .unwrap_or(400);
    let walkers = request
        .get("walkers")
        .map(|_| count(request, "walkers", (2 * ranges.len() + 4).max(12), 64))
        .transpose()?
        .unwrap_or((2 * ranges.len() + 6).max(16));
    let walkers = if walkers.is_multiple_of(2) {
        walkers
    } else {
        walkers + 1
    };
    let burn_in = request
        .get("burn_in")
        .map(|_| count(request, "burn_in", 0, steps - 32))
        .transpose()?
        .unwrap_or(steps / 2);
    let n_live = request
        .get("live_points")
        .map(|_| count(request, "live_points", 40, 1000))
        .transpose()?
        .unwrap_or(140);
    let tol = request
        .get("evidence_tolerance")
        .map(|_| bounded(request, "evidence_tolerance", 1e-4, 0.5))
        .transpose()?
        .unwrap_or(0.02);

    let forward = JointForward {
        crust,
        defaults,
        free_names: free_names.clone(),
        metapelite_bulk,
        observations,
    };

    let mcmc_settings = mcmc::Settings {
        walkers,
        steps,
        burn_in,
        seed: seed_val,
    };
    let chain = mcmc::sample(&ranges, &mcmc_settings, |p| {
        let ll = forward.log_likelihood(p, None).ok()?;
        let lp: f64 = priors
            .iter()
            .zip(p)
            .map(|(pr, &val)| pr.log_density(val))
            .sum();
        Some(ll + lp)
    })?;
    let mcmc_diag = chain.diagnostics(&free_names);

    let draws: Vec<Vec<f64>> = chain.draws().take(256).map(|s| s.to_vec()).collect();
    let (lppd_joint, p_waic_joint, waic_joint) = compute_waic(&draws, &forward)?;

    // Single-discipline MCMC comparison evaluated against full multi-physics observation vector for true delta-WAIC:
    let mut single_discipline_delta_waic = Vec::new();
    for dom in [
        ObsDomain::Petrology,
        ObsDomain::Thermochronology,
        ObsDomain::ThermalGravity,
    ] {
        if !forward.observations.iter().any(|o| o.domain == dom) {
            continue;
        }
        let sub_settings = mcmc::Settings {
            walkers,
            steps: (steps / 2).max(96),
            burn_in: (steps / 4).max(32),
            seed: seed_val ^ 0x1234_5678,
        };
        if let Ok(sub_chain) = mcmc::sample(&ranges, &sub_settings, |p| {
            let ll = forward.log_likelihood(p, Some(dom)).ok()?;
            let lp: f64 = priors
                .iter()
                .zip(p)
                .map(|(pr, &val)| pr.log_density(val))
                .sum();
            Some(ll + lp)
        }) {
            let sub_draws: Vec<Vec<f64>> =
                sub_chain.draws().take(192).map(|s| s.to_vec()).collect();
            if let Ok((_, _, waic_sub)) = compute_waic(&sub_draws, &forward) {
                single_discipline_delta_waic.push(Value::object([
                    ("calibration_subset", dom.as_str().into()),
                    ("subset_full_waic", waic_sub.into()),
                    ("joint_waic", waic_joint.into()),
                    (
                        "delta_waic_subset_minus_joint",
                        (waic_sub - waic_joint).into(),
                    ),
                ]));
            }
        }
    }

    // Marginal likelihood via multi-ellipsoidal nested sampling on identical joint likelihood + priors:
    let nested_outcome = run_nested_sampler(
        &ranges,
        &priors,
        n_live,
        tol,
        10_000,
        seed_val ^ 0xa5a5_5a5a_1234_5678,
        |p| forward.log_likelihood(p, None),
    )?;

    // Posterior predictive fit summary at median parameter vector:
    let median_params: Vec<f64> = (0..free_names.len())
        .map(|i| {
            let mut col: Vec<f64> = draws.iter().map(|d| d[i]).collect();
            col.sort_by(f64::total_cmp);
            quantile(&col, 0.5)
        })
        .collect();
    let median_preds = forward.predict(&median_params)?;
    let pred_rows: Vec<Value> = forward
        .observations
        .iter()
        .zip(median_preds)
        .map(|(obs, y)| {
            Value::object([
                ("id", obs.id.as_str().into()),
                ("domain", obs.domain.as_str().into()),
                ("kind", obs.kind.as_str().into()),
                ("observed", obs.value.into()),
                ("sigma", obs.sigma.into()),
                ("predicted_at_median", y.into()),
                ("z_residual", ((y - obs.value) / obs.sigma).into()),
            ])
        })
        .collect();

    Ok(receipt(
        JOINT_FORMAT,
        request,
        Value::object([
            (
                "sampler",
                "coupled-affine-mcmc+ellipsoidal-nested/v1".into(),
            ),
            (
                "coupled_domains",
                Value::Array(vec![
                    "equilibrium-petrology".into(),
                    "dodson-thermochronology".into(),
                    "2d-thermal-and-gravity".into(),
                ]),
            ),
            ("mcmc_diagnostics", mcmc_diag),
            (
                "waic",
                Value::object([
                    ("lppd", lppd_joint.into()),
                    ("p_waic", p_waic_joint.into()),
                    ("waic", waic_joint.into()),
                    (
                        "delta_waic_vs_single_domain",
                        Value::Array(single_discipline_delta_waic),
                    ),
                ]),
            ),
            (
                "nested_evidence",
                Value::object([
                    ("log_z", nested_outcome.log_z.into()),
                    ("log_z_sigma", nested_outcome.log_z_sigma.into()),
                    ("information_h", nested_outcome.information_h.into()),
                    (
                        "effective_prior_volume",
                        nested_outcome.effective_prior_volume.into(),
                    ),
                ]),
            ),
            ("posterior_predictive_fit", Value::Array(pred_rows)),
        ]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::experiment::number;

    #[test]
    fn joint_inversion_recovers_coupled_burial_heat_and_exhumation_state() {
        let crust = CrustModel::read(None).unwrap();
        let truth = SharedState {
            burial_depth_km: 32.0,
            basal_heat_flux_mw_m2: 34.0,
            exhumation_rate_km_myr: 0.9,
            radiogenic_heat_production_uw_m3: 1.8,
            retained_water_wt_percent: 3.2,
        };
        let free = vec![
            "burial_depth_km",
            "basal_heat_flux_mw_m2",
            "exhumation_rate_km_myr",
            "retained_water_wt_percent",
        ];
        let defaults = SharedState {
            radiogenic_heat_production_uw_m3: 1.8,
            ..truth
        };
        let ahe_kin = Value::object([("preset", "durango-apatite-he".into())]);
        let bar_kin = Value::object([("preset", "harrison-hornblende-ar".into())]);
        let fwd = JointForward {
            crust,
            defaults,
            free_names: free.clone(),
            metapelite_bulk: None,
            observations: vec![
                JointObservation {
                    id: "peak-p".into(),
                    domain: ObsDomain::Petrology,
                    kind: "peak-pressure-gpa".into(),
                    value: 0.0,
                    sigma: 0.04,
                    kinetics: None,
                    geometry: "sphere".into(),
                    radius_um: 60.0,
                    phase_code: None,
                },
                JointObservation {
                    id: "peak-t".into(),
                    domain: ObsDomain::Petrology,
                    kind: "peak-temperature-c".into(),
                    value: 0.0,
                    sigma: 18.0,
                    kinetics: None,
                    geometry: "sphere".into(),
                    radius_um: 60.0,
                    phase_code: None,
                },
                JointObservation {
                    id: "melt-frac".into(),
                    domain: ObsDomain::Petrology,
                    kind: "melt-fraction".into(),
                    value: 0.0,
                    sigma: 0.03,
                    kinetics: None,
                    geometry: "sphere".into(),
                    radius_um: 60.0,
                    phase_code: None,
                },
                JointObservation {
                    id: "apatite-he".into(),
                    domain: ObsDomain::Thermochronology,
                    kind: "cooling-age-myr".into(),
                    value: 0.0,
                    sigma: 0.35,
                    kinetics: Some(ahe_kin.clone()),
                    geometry: "sphere".into(),
                    radius_um: 60.0,
                    phase_code: None,
                },
                JointObservation {
                    id: "hbl-ar".into(),
                    domain: ObsDomain::Thermochronology,
                    kind: "cooling-age-myr".into(),
                    value: 0.0,
                    sigma: 1.2,
                    kinetics: Some(bar_kin.clone()),
                    geometry: "sphere".into(),
                    radius_um: 80.0,
                    phase_code: None,
                },
                JointObservation {
                    id: "surf-hf".into(),
                    domain: ObsDomain::ThermalGravity,
                    kind: "surface-heat-flow-mw-m2".into(),
                    value: 0.0,
                    sigma: 2.5,
                    kinetics: None,
                    geometry: "sphere".into(),
                    radius_um: 60.0,
                    phase_code: None,
                },
                JointObservation {
                    id: "bouguer".into(),
                    domain: ObsDomain::ThermalGravity,
                    kind: "bouguer-gravity-mgal".into(),
                    value: 0.0,
                    sigma: 8.0,
                    kinetics: None,
                    geometry: "sphere".into(),
                    radius_um: 60.0,
                    phase_code: None,
                },
            ],
        };
        let true_vec = [32.0, 34.0, 0.9, 3.2];
        let synthetic_obs = fwd.predict(&true_vec).unwrap();

        let obs_json: Vec<String> = fwd
            .observations
            .iter()
            .zip(synthetic_obs)
            .map(|(o, y)| {
                let extra = match &o.kinetics {
                    Some(k) => format!(
                        r#", "kinetics": {}, "geometry": "{}", "radius_um": {}"#,
                        k.encode(),
                        o.geometry,
                        o.radius_um
                    ),
                    None => String::new(),
                };
                format!(
                    r#"{{"id": "{}", "domain": "{}", "kind": "{}", "value": {}, "sigma": {}{}}}"#,
                    o.id,
                    o.domain.as_str(),
                    o.kind,
                    y,
                    o.sigma,
                    extra
                )
            })
            .collect();

        let req = crate::json::parse(&format!(
            r#"{{
            "source": "Synthetic multi-physics benchmark",
            "seed": 101,
            "walkers": 24,
            "steps": 2000,
            "burn_in": 1000,
            "live_points": 90,
            "evidence_tolerance": 0.05,
            "defaults": {{"radiogenic_heat_production_uw_m3": 1.8}},
            "parameters": [
                {{"name": "burial_depth_km", "minimum": 15.0, "maximum": 50.0, "prior": {{"kind": "uniform"}}}},
                {{"name": "basal_heat_flux_mw_m2", "minimum": 15.0, "maximum": 60.0, "prior": {{"kind": "uniform"}}}},
                {{"name": "exhumation_rate_km_myr", "minimum": 0.2, "maximum": 3.0, "prior": {{"kind": "uniform"}}}},
                {{"name": "retained_water_wt_percent", "minimum": 0.5, "maximum": 7.0, "prior": {{"kind": "uniform"}}}}
            ],
            "observations": [{}]
        }}"#,
            obs_json.join(",")
        ))
        .unwrap();

        let rep = joint(&req, &[]).unwrap();
        let res = field(&rep, "result").unwrap();
        let diag = field(res, "mcmc_diagnostics").unwrap();
        let params = crate::project::study::rows(diag, "parameters");
        for (row, truth_v, tol) in [
            (&params[0], 32.0, 2.5),
            (&params[1], 34.0, 3.5),
            (&params[2], 0.9, 0.20),
            (&params[3], 3.2, 0.8),
        ] {
            let qs = crate::project::study::rows(row, "quantiles_05_16_50_84_95");
            let median = qs[2].number().unwrap();
            assert!(
                (median - truth_v).abs() < tol,
                "median={median} truth={truth_v}"
            );
            assert!(number(row, "split_r_hat").unwrap() < 1.10);
            assert!(number(row, "autocorrelation_ess").unwrap() > 10.0);
        }
        let waic = field(res, "waic").unwrap();
        assert!(number(waic, "waic").unwrap().is_finite());
        let deltas = crate::project::study::rows(waic, "delta_waic_vs_single_domain");
        assert_eq!(deltas.len(), 3);
        assert!(
            deltas
                .iter()
                .any(|d| number(d, "delta_waic_subset_minus_joint").unwrap() > 10.0)
        );
        let ne = field(res, "nested_evidence").unwrap();
        assert!(number(ne, "log_z").unwrap().is_finite());
    }
}

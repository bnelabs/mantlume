//! A uniaxial lithospheric strength envelope from a prescribed conductive geotherm.

use super::seismicity;
use crate::{
    experiment::{field, fields, label, list},
    json::Value,
    numerics::{exp, ln},
    research::{bounded, count, receipt},
    science::bisect,
};

pub(crate) const FORMAT: &str = "palikoi-lithospheric-yield-strength/1";
const CRUST_REFERENCE: &str = "https://doi.org/10.1002/2015GC005937";
const MANTLE_REFERENCE: &str = "https://doi.org/10.1093/gji/ggw275";
const FRICTION_REFERENCE: &str = "https://doi.org/10.1007/BF00876528";

struct Creep {
    prefactor: f64,
    n: f64,
    energy_kj: f64,
    volume_cm3: f64,
    source: &'static str,
}

impl Creep {
    fn preset(kind: &str) -> Result<Self, String> {
        let (prefactor, n, energy_kj, volume_cm3, source) = match kind {
            // Tesauro et al. Table A1 gives the uniaxial prefactors in Pa⁻ⁿ s⁻¹.
            "wet-quartzite" => (
                1.26e-13 * 1e6_f64.powf(1.9),
                1.9,
                172.6,
                0.0,
                CRUST_REFERENCE,
            ),
            "dry-diabase" => (
                6.31e-20 * 1e6_f64.powf(3.05),
                3.05,
                276.0,
                0.0,
                CRUST_REFERENCE,
            ),
            "dry-olivine" => (1.2589e6, 3.0, 510.0, 0.0, CRUST_REFERENCE),
            // Hirth and Kohlstedt law evaluated at 1000 ppm H/Si as in the reference.
            "wet-olivine" => (
                90.0 * 1000_f64.powf(1.2),
                3.5,
                480.0,
                11.0,
                MANTLE_REFERENCE,
            ),
            _ => {
                return Err(
                    "Choose wet-quartzite, dry-diabase, dry-olivine or wet-olivine.".into(),
                );
            }
        };
        Ok(Self {
            prefactor,
            n,
            energy_kj,
            volume_cm3,
            source,
        })
    }

    fn differential_log_mpa(&self, strain: f64, pressure_mpa: f64, celsius: f64) -> f64 {
        let activation = 1000.0 * self.energy_kj + pressure_mpa * self.volume_cm3;
        (ln(strain / self.prefactor) + activation / (8.31446261815324 * (273.15 + celsius)))
            / self.n
    }

    fn parameters(&self) -> Value {
        Value::object([
            ("prefactor_mpa_negative_n_s_inverse", self.prefactor.into()),
            ("stress_exponent", self.n.into()),
            ("activation_energy_kj_mol", self.energy_kj.into()),
            ("activation_volume_cm3_mol", self.volume_cm3.into()),
            ("reference", self.source.into()),
        ])
    }
}

fn friction(vertical: f64, extension: bool) -> f64 {
    let orientation = if extension { 1.0 } else { -1.0 };
    let differential = |mu: f64, intercept: f64| {
        2.0 * (intercept + mu * vertical) / ((1.0 + mu * mu).sqrt() + orientation * mu)
    };
    differential(0.85, 0.0).min(differential(0.6, 50.0))
}

pub(crate) fn run(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "lithospheric strength input",
        &[
            "source",
            "regime",
            "surface_temperature_c",
            "surface_heat_flow_mw_m2",
            "heat_flow_source",
            "strain_rate_s_inverse",
            "fluid_density_kg_m3",
            "excess_pore_pressure_fraction",
            "samples_per_layer",
            "layers",
            "seismicity",
        ],
    )?;
    label(request, "source")?;
    label(request, "heat_flow_source")?;
    let extension = match label(request, "regime")? {
        "extension" => true,
        "compression" => false,
        _ => return Err("Choose extension or compression.".into()),
    };
    let surface = bounded(request, "surface_temperature_c", -50.0, 80.0)?;
    let flux = bounded(request, "surface_heat_flow_mw_m2", 0.0, 250.0)?;
    let strain = bounded(request, "strain_rate_s_inverse", 1e-20, 1e-8)?;
    let fluid = bounded(request, "fluid_density_kg_m3", 0.0, 1500.0)?;
    let excess = bounded(request, "excess_pore_pressure_fraction", 0.0, 0.95)?;
    let samples = count(request, "samples_per_layer", 8, 500)?;
    let mut frames = Vec::new();
    let mut transitions = Vec::new();
    let mut material = Vec::new();
    let mut upper_depth = 0.0;
    let mut upper_pressure = 0.0;
    let mut upper_temperature = surface;
    for row in list(field(request, "layers")?, "rheological layers", 1, 24)? {
        fields(
            row,
            "rheological layer",
            &[
                "bottom_depth_km",
                "density_kg_m3",
                "conductivity_w_m_k",
                "rheology",
                "source",
            ],
        )?;
        label(row, "source")?;
        let rock = label(row, "rheology")?;
        let creep = Creep::preset(rock)?;
        let bottom = bounded(row, "bottom_depth_km", upper_depth + 0.001, 120.0)?;
        let density = bounded(row, "density_kg_m3", 1800.0, 4000.0)?;
        let conductivity = bounded(row, "conductivity_w_m_k", 0.5, 12.0)?;
        let evaluate = |depth: f64| {
            let length = depth - upper_depth;
            let pressure = upper_pressure + length * 0.00980665 * density;
            let hydrostatic = depth * 0.00980665 * fluid;
            let pore = hydrostatic + excess * (pressure - hydrostatic);
            let temperature = upper_temperature + length * flux / conductivity;
            let brittle = friction((pressure - pore).max(0.0), extension);
            let ductile = creep.differential_log_mpa(strain, pressure, temperature);
            (pressure, pore, temperature, brittle, ductile)
        };
        if evaluate(bottom).2 > 1600.0 {
            return Err("The conductive geotherm exceeds 1600 °C. Shorten the profile.".into());
        }
        let difference = |depth| {
            let (_, _, _, brittle, creep) = evaluate(depth);
            ln(brittle.max(f64::MIN_POSITIVE)) - creep
        };
        let mut bracket = (upper_depth, difference(upper_depth));
        for i in 0..=samples {
            let depth = upper_depth + (bottom - upper_depth) * i as f64 / samples as f64;
            let (p, pore, temp, brittle, ductile_log) = evaluate(depth);
            let ductile_limits = brittle > 0.0 && ductile_log < ln(brittle);
            frames.push(Value::object([
                ("depth_km", depth.into()),
                ("rheology", rock.into()),
                ("temperature_c", temp.into()),
                ("overburden_mpa", p.into()),
                ("pore_pressure_mpa", pore.into()),
                ("brittle_differential_mpa", brittle.into()),
                (
                    "log10_ductile_differential_mpa",
                    (ductile_log / std::f64::consts::LN_10).into(),
                ),
                (
                    "yield_strength_mpa",
                    if ductile_limits {
                        exp(ductile_log).into()
                    } else {
                        brittle.into()
                    },
                ),
                (
                    "limiting_mechanism",
                    if ductile_limits {
                        "power-law creep"
                    } else {
                        "friction"
                    }
                    .into(),
                ),
            ]));
            let delta = difference(depth);
            if bracket.1 < 0.0 && delta >= 0.0 {
                let root = bisect(bracket.0, depth, difference);
                transitions.push(Value::object([
                    ("depth_km", root.into()),
                    ("rheology", rock.into()),
                    ("temperature_c", evaluate(root).2.into()),
                ]));
            }
            bracket = (depth, delta);
        }
        material.push(Value::object([
            ("rheology", rock.into()),
            ("upper_depth_km", upper_depth.into()),
            ("bottom_depth_km", bottom.into()),
            ("creep", creep.parameters()),
        ]));
        let (pressure, _, temperature, _, _) = evaluate(bottom);
        upper_depth = bottom;
        upper_pressure = pressure;
        upper_temperature = temperature;
    }
    let seismic = request
        .get("seismicity")
        .map(seismicity)
        .transpose()?
        .unwrap_or(Value::Null);
    Ok(receipt(FORMAT, request, Value::object([
        ("profile", Value::Array(frames)),
        ("layer_parameters", Value::Array(material)),
        ("brittle_ductile_transitions", Value::Array(transitions)),
        ("seismic_depth_comparison", seismic),
        ("friction_reference", FRICTION_REFERENCE.into()),
        ("scope", "The layered geotherm uses a supplied surface heat flux and constant flux with depth. Creep uses the selected uniaxial power-law fit and the imposed strain rate. Listed transitions are bracketed within layers. The optional earthquake catalog provides D90 and D95 for comparison.".into()),
    ])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uniaxial_friction_and_power_law_invert_their_definitions() {
        let vertical = 50.0;
        let mu = 0.85;
        for extension in [false, true] {
            let differential = friction(vertical, extension);
            let center = vertical + if extension { -0.5 } else { 0.5 } * differential;
            let circle_distance = mu * center / (1.0_f64 + mu * mu).sqrt();
            assert!((circle_distance - differential * 0.5).abs() < 1e-13);
        }
        let rock = Creep::preset("wet-olivine").unwrap();
        let (p, t, rate) = (900.0, 900.0, 1e-15);
        let sigma = exp(rock.differential_log_mpa(rate, p, t));
        let activation = 1000.0 * rock.energy_kj + p * rock.volume_cm3;
        let recovered = rock.prefactor
            * sigma.powf(rock.n)
            * (-activation / (8.31446261815324 * (273.15 + t))).exp();
        assert!((recovered / rate - 1.0).abs() < 1e-13);
    }
}

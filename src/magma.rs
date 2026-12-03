//! Explicit-input AFC mass balances and silicate liquid viscosity.

mod volatile;

use crate::{
    experiment::{field, fields, label, list},
    json::Value,
    numerics::{exp, exp_m1, ln_1p},
    research::{bounded, receipt},
};

pub(crate) const AFC: &str = "magma-depaolo-afc/v1";
pub(crate) const VISCOSITY: &str = "magma-grd2008-viscosity/v1";
pub(crate) const DEGASSING: &str = "magma-h2o-co2-decompression/v1";

pub(crate) fn degas(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "decompression path",
        &[
            "source",
            "calibration",
            "temperature_c",
            "mode",
            "pressures_mpa",
            "water_kg_per_kg_dry_melt",
            "co2_kg_per_kg_dry_melt",
        ],
    )?;
    label(request, "source")?;
    let calibration = field(request, "calibration")?;
    if calibration.get("kind").is_some() {
        return volatile::degas(request, calibration);
    }
    fields(
        calibration,
        "empirical solubility laws",
        &[
            "source",
            "temperature_min_c",
            "temperature_max_c",
            "pressure_min_mpa",
            "pressure_max_mpa",
            "water",
            "co2",
        ],
    )?;
    label(calibration, "source")?;
    let temp0 = bounded(calibration, "temperature_min_c", 550.0, 1900.0)?;
    let temp1 = bounded(calibration, "temperature_max_c", temp0, 1900.0)?;
    bounded(request, "temperature_c", temp0, temp1)?;
    let p0 = bounded(calibration, "pressure_min_mpa", 1e-4, 3000.0)?;
    let p1 = bounded(calibration, "pressure_max_mpa", p0, 3000.0)?;
    let law = |name: &str| -> Result<[f64; 2], String> {
        let v = field(calibration, name)?;
        fields(
            v,
            "partial-pressure solubility law",
            &["coefficient", "exponent"],
        )?;
        Ok([
            bounded(v, "coefficient", 1e-8, 1.0)?,
            bounded(v, "exponent", 0.1, 2.0)?,
        ])
    };
    let [water, carbon] = [law("water")?, law("co2")?];
    let pressure_for = |mass: f64, [k, a]: [f64; 2]| {
        if mass == 0.0 {
            0.0
        } else {
            exp(crate::numerics::ln(mass / k) / a)
        }
    };
    let capacity = |pressure: f64, [k, a]: [f64; 2]| {
        if pressure <= 0.0 {
            0.0
        } else {
            k * exp(a * crate::numerics::ln(pressure))
        }
    };
    let open = match label(request, "mode")? {
        "open" => true,
        "closed" => false,
        _ => return Err("Use open or closed degassing.".into()),
    };
    let initial = [
        bounded(request, "water_kg_per_kg_dry_melt", 0.0, 0.25)?,
        bounded(request, "co2_kg_per_kg_dry_melt", 0.0, 0.20)?,
    ];
    let mut available = initial;
    let mut removed = [0.0; 2];
    let mut frames = Vec::new();
    let mut prior = f64::INFINITY;
    for p in list(
        field(request, "pressures_mpa")?,
        "decompression pressures",
        1,
        1024,
    )? {
        let p = p
            .number()
            .filter(|v| (p0..=p1).contains(v) && *v < prior)
            .ok_or("Use strictly decreasing pressures inside the solubility fit.")?;
        prior = p;
        let pure = [
            pressure_for(available[0], water),
            pressure_for(available[1], carbon),
        ];
        let (x, dissolved, gas) = if pure[0] + pure[1] <= p {
            (None, available, [0.0; 2])
        } else {
            let composition = |x: f64| {
                [
                    capacity(p * x, water).min(available[0]),
                    capacity(p * (1.0 - x), carbon).min(available[1]),
                ]
            };
            let balance = |x: f64| {
                let d = composition(x);
                let w = (available[0] - d[0]) / 0.01801528;
                let c = (available[1] - d[1]) / 0.0440095;
                x * (w + c) - w
            };
            let x = crate::science::bisect(
                (1.0 - pure[1] / p).max(0.0),
                (pure[0] / p).min(1.0),
                balance,
            );
            let d = composition(x);
            (Some(x), d, [available[0] - d[0], available[1] - d[1]])
        };
        let retained = if open {
            removed[0] += gas[0];
            removed[1] += gas[1];
            available = dissolved;
            [0.0; 2]
        } else {
            gas
        };
        let pair = |values: [f64; 2]| {
            Value::object([("water", values[0].into()), ("co2", values[1].into())])
        };
        frames.push(Value::object([
            ("pressure_mpa", p.into()),
            (
                "equilibrium_gas_water_mole_fraction",
                x.map_or(Value::Null, Value::from),
            ),
            ("dissolved_kg_per_kg_dry", pair(dissolved)),
            ("retained_gas_kg_per_kg_dry", pair(retained)),
            (
                "gas_released_at_step_kg_per_kg_dry",
                pair(if open { gas } else { [0.0; 2] }),
            ),
            ("cumulative_gas_removed_kg_per_kg_dry", pair(removed)),
            (
                "closure_kg_per_kg_dry",
                pair(std::array::from_fn(|i| {
                    initial[i] - dissolved[i] - retained[i] - removed[i]
                })),
            ),
        ]));
    }
    Ok(receipt(DEGASSING,request,Value::object([
        ("frames",Value::Array(frames)),("estimated_bubble_point_mpa",(pressure_for(initial[0],water)+pressure_for(initial[1],carbon)).into()),
        ("scope","Ideal gas, fixed dry melt inventory and temperature, and user-supplied experimental partial-pressure power laws. Open runs remove gas after each pressure step.".into()),
    ])))
}

pub(crate) fn remaining_element(
    initial: f64,
    assimilant: f64,
    partition: f64,
    r: f64,
    s: f64,
) -> (f64, f64) {
    let delta = (r - 1.0) * s;
    let integral = if delta == 0.0 {
        s
    } else {
        s * ln_1p(delta) / delta
    };
    let k = r - 1.0 + partition;
    let exponent = -k * integral;
    let transfer = if exponent == 0.0 {
        integral
    } else {
        integral * exp_m1(exponent) / exponent
    };
    let liquid = initial * exp(exponent) + r * assimilant * transfer;
    let crystal_inventory = initial + r * s * assimilant - liquid * (1.0 + delta);
    (liquid, crystal_inventory)
}

pub(crate) fn afc(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "AFC request",
        &[
            "source",
            "assimilation_to_crystallization_ratio",
            "crystallized_mass_per_initial_magma",
            "components",
        ],
    )?;
    label(request, "source")?;
    let r = bounded(request, "assimilation_to_crystallization_ratio", 0.0, 1e6)?;
    let s = bounded(request, "crystallized_mass_per_initial_magma", 0.0, 100.0)?;
    let mass = 1.0 + (r - 1.0) * s;
    if mass < 1e-6 || mass > 100.0 {
        return Err("Keep remaining melt between 10⁻⁶ and 100 initial magma masses.".into());
    }
    let mut components = Vec::new();
    let mut ids = std::collections::BTreeSet::new();
    for row in list(field(request, "components")?, "AFC components", 1, 128)? {
        fields(
            row,
            "AFC component",
            &[
                "id",
                "unit",
                "initial",
                "assimilant",
                "bulk_partition_coefficient",
                "isotope_ratio",
            ],
        )?;
        let id = label(row, "id")?;
        let unit = label(row, "unit")?;
        if !ids.insert(id) {
            return Err(format!("Duplicate AFC component {id}."));
        }
        let initial = bounded(row, "initial", 0.0, 1e9)?;
        let assimilant = bounded(row, "assimilant", 0.0, 1e9)?;
        let partition = bounded(row, "bulk_partition_coefficient", 0.0, 500.0)?;
        let (liquid, solid) = remaining_element(initial, assimilant, partition, r, s);
        let available = initial + r * s * assimilant;
        if !liquid.is_finite() || solid < -1e-10 * available.max(1e-10) {
            return Err(format!("Component {id} exceeds the mass-balance domain."));
        }
        let ratio = row.get("isotope_ratio").map(|ratios| -> Result<Value, String> {
            fields(ratios, "isotope ratios", &["initial", "assimilant"])?;
            let a = bounded(ratios, "initial", 0.0, 1e4)?;
            let b = bounded(ratios, "assimilant", 0.0, 1e4)?;
            let (liquid_numerator, solid_numerator) = remaining_element(initial * a, assimilant * b, partition, r, s);
            Ok(Value::object([
                ("melt", if liquid > 0.0 { (liquid_numerator / liquid).into() } else { Value::Null }),
                ("crystals", if solid > 0.0 { (solid_numerator / solid).into() } else { Value::Null }),
                ("carrier_basis", "Enter concentration of the denominator isotope for exact ratio inventory bookkeeping. The partition coefficient applies to both isotopes.".into()),
            ]))
        }).transpose()?.unwrap_or(Value::Null);
        components.push(Value::object([
            ("id", id.into()),
            ("input_concentration_unit", unit.into()),
            ("melt_concentration", liquid.into()),
            (
                "melt_inventory_per_initial_magma_mass",
                (liquid * mass).into(),
            ),
            (
                "crystal_inventory_per_initial_magma_mass",
                solid.max(0.0).into(),
            ),
            (
                "assimilated_inventory_per_initial_magma_mass",
                (r * s * assimilant).into(),
            ),
            (
                "closure_residual_per_initial_magma_mass",
                (liquid * mass + solid.max(0.0) - available).into(),
            ),
            ("isotope_ratio", ratio),
        ]));
    }
    Ok(receipt(
        AFC,
        request,
        Value::object([
            ("melt_mass_per_initial_magma", mass.into()),
            ("crystals_mass_per_initial_magma", s.into()),
            ("assimilation_mass_per_initial_magma", (r * s).into()),
            ("components", Value::Array(components)),
            (
                "citation_url",
                "https://doi.org/10.1016/0012-821X(81)90153-9".into(),
            ),
        ]),
    ))
}

const OXIDES: [(&str, f64); 10] = [
    ("SiO2", 60.0843),
    ("TiO2", 79.866),
    ("Al2O3", 101.9613),
    ("FeO_total", 71.844),
    ("MnO", 70.9374),
    ("MgO", 40.3044),
    ("CaO", 56.0774),
    ("Na2O", 61.9789),
    ("K2O", 94.196),
    ("P2O5", 141.9445),
];

pub(crate) fn viscosity(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "VFT liquid viscosity",
        &[
            "source",
            "dry_oxides_wt_percent",
            "water_wt_percent",
            "fluorine_wt_percent",
            "temperature_k",
        ],
    )?;
    label(request, "source")?;
    let melt = field(request, "dry_oxides_wt_percent")?;
    fields(melt, "GRD oxide", &OXIDES.map(|(code, _)| code))?;
    let mut weight = [0.0; 10];
    for ((name, _), amount) in OXIDES.iter().zip(&mut weight) {
        if melt.get(name).is_some() {
            *amount = bounded(melt, name, 0.0, 100.0)?;
        }
    }
    let total = weight.iter().sum::<f64>();
    if !(80.0..=110.0).contains(&total) {
        return Err("Supply a dry oxide assay with a total of 80–110 wt%.".into());
    }
    let water = bounded(request, "water_wt_percent", 0.0, 15.0)?;
    let fluorine = request
        .get("fluorine_wt_percent")
        .map(|_| bounded(request, "fluorine_wt_percent", 0.0, 10.0))
        .transpose()?
        .unwrap_or(0.0);
    let dry_scale = (100.0 - water - fluorine) / total;
    let dry = std::array::from_fn::<_, 10, _>(|i| weight[i] * dry_scale / OXIDES[i].1);
    let w = water / 18.01528;
    let f = fluorine / (2.0 * 18.998403163);
    let normalized = 100.0 / (dry.iter().sum::<f64>() + w + f);
    let [si, ti, al, fe, mn, mg, ca, na, k, p] = dry.map(|x| x * normalized);
    let water_mol = w * normalized;
    let volatile = (w + f) * normalized;
    let fm = fe + mn + mg;
    let nk = na + k;
    let ta = ti + al;
    let b = 159.6 * (si + ti) - 173.3 * al + 72.1 * (fe + mn + p) + 75.7 * mg
        - 39.0 * ca
        - 84.1 * (na + volatile)
        + 141.5 * (volatile + ln_1p(water_mol))
        - 2.43 * (si + ti) * fm
        - 0.91 * (si + ta + p) * (nk + water_mol)
        + 17.6 * al * nk;
    let c = 2.75 * si + 15.7 * ta + 8.3 * fm + 10.2 * ca - 12.3 * nk - 99.5 * ln_1p(volatile)
        + 0.30 * (al + fm + ca - p) * (nk + volatile);
    let temperature = bounded(request, "temperature_k", 400.0, 2500.0)?;
    if temperature <= c + 1.0 || b <= 0.0 {
        return Err("The composition and temperature reach the singular or nonphysical region of the VFT fit.".into());
    }
    let log_eta = -4.55 + b / (temperature - c);
    Ok(receipt(
        VISCOSITY,
        request,
        Value::object([
            ("log10_viscosity_pa_s", log_eta.into()),
            ("vft_b_k", b.into()),
            ("vft_c_k", c.into()),
            ("original_dry_oxide_sum_wt_percent", total.into()),
            ("published_calibration_rmse_log10_pa_s", 0.40.into()),
            (
                "within_reported_b_c_and_viscosity_span",
                Value::Bool(
                    (4450.0..=12000.0).contains(&b)
                        && (-125.0..=668.0).contains(&c)
                        && (-1.0..=14.0).contains(&log_eta),
                ),
            ),
            (
                "citation_url",
                "https://doi.org/10.1016/j.epsl.2008.03.038".into(),
            ),
        ]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::experiment::number;

    #[test]
    fn grd_reproduces_the_table_two_andesite() {
        let control = crate::json::parse(r#"{"source":"Giordano et al. (2008), Table 2","water_wt_percent":2,"temperature_k":1273,
            "dry_oxides_wt_percent":{"SiO2":62.40,"TiO2":0.55,"Al2O3":20.01,"FeO_total":0.03,"MnO":0.02,"MgO":3.22,"CaO":9.08,"Na2O":3.52,"K2O":0.93,"P2O5":0.12}}"#).unwrap();
        let output = viscosity(&control).unwrap();
        let value = number(field(&output, "result").unwrap(), "log10_viscosity_pa_s").unwrap();
        assert!((value - 3.67).abs() < 0.01, "{value}");
    }

    #[test]
    fn afc_has_rayleigh_and_simple_mixing_limits() {
        let (rayleigh, _) = remaining_element(4.0, 20.0, 0.3, 0.0, 0.2);
        assert!((rayleigh - 4.0 * 0.8_f64.powf(-0.7)).abs() < 1e-12);
        let (mixed, _) = remaining_element(4.0, 20.0, 0.3, 1e6, 1e-6);
        assert!((mixed - 12.0).abs() < 1e-5);
    }
}

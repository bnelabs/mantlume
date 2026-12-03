//! Oxide-to-cation normalization and olivine-liquid thermometry.

mod classic;
mod pelite;

use crate::{
    experiment::{field, fields, label, list},
    json::Value,
    numerics::{ln, ln_1p},
    research::{bounded, receipt},
};

pub(crate) const FORMAT: &str = "palikoi-epma-formula-thermometry/1";

struct Oxide(&'static str, &'static str, f64, f64, f64);
const OXIDES: [Oxide; 13] = [
    Oxide("SiO2", "Si", 60.0843, 1.0, 2.0),
    Oxide("TiO2", "Ti", 79.8658, 1.0, 2.0),
    Oxide("Al2O3", "Al", 101.9613, 2.0, 3.0),
    Oxide("FeO_total", "Fe_total", 71.844, 1.0, 1.0),
    Oxide("MnO", "Mn", 70.9374, 1.0, 1.0),
    Oxide("MgO", "Mg", 40.3044, 1.0, 1.0),
    Oxide("CaO", "Ca", 56.0774, 1.0, 1.0),
    Oxide("Na2O", "Na", 61.9789, 2.0, 1.0),
    Oxide("K2O", "K", 94.196, 2.0, 1.0),
    Oxide("Cr2O3", "Cr", 151.9904, 2.0, 3.0),
    Oxide("NiO", "Ni", 74.6928, 1.0, 1.0),
    Oxide("P2O5", "P", 141.9445, 2.0, 5.0),
    Oxide("ZnO", "Zn", 81.379, 1.0, 1.0),
];

struct Assay {
    mass: f64,
    cations: [f64; OXIDES.len()],
    oxygen: f64,
}

impl Assay {
    fn read(input: &Value) -> Result<Self, String> {
        let mut keys = OXIDES.each_ref().map(|entry| entry.0);
        // Accept the standard FeO header for analyses that report total iron as FeO.
        keys.sort_unstable();
        let mut keys = keys.to_vec();
        keys.push("FeO");
        fields(input, "EPMA oxide", &keys)?;
        if input.get("FeO").is_some() && input.get("FeO_total").is_some() {
            return Err("Use a single total-iron-as-FeO column.".into());
        }
        let mut assay = Assay {
            mass: 0.0,
            cations: [0.0; OXIDES.len()],
            oxygen: 0.0,
        };
        for (i, &Oxide(oxide, _, molecular_mass, cations, oxygen)) in OXIDES.iter().enumerate() {
            let key = if oxide == "FeO_total" && input.get("FeO").is_some() {
                "FeO"
            } else {
                oxide
            };
            if input.get(key).is_some() {
                let wt = bounded(input, key, 0.0, 100.0)?;
                assay.mass += wt;
                assay.cations[i] = wt * cations / molecular_mass;
                assay.oxygen += wt * oxygen / molecular_mass;
            }
        }
        if !(60.0..=110.0).contains(&assay.mass) {
            return Err(
                "An EPMA analysis must total 60–110 wt% on the declared dry oxide basis.".into(),
            );
        }
        Ok(assay)
    }

    fn fractions(&self) -> [f64; OXIDES.len()] {
        self.cations.map(|x| x / self.cations.iter().sum::<f64>())
    }

    fn formula(&self, mineral: &str) -> Result<Value, String> {
        let (oxygen, site_total) = match mineral {
            "olivine" => (4.0, Some(3.0)),
            "pyroxene" | "clinopyroxene" => (6.0, Some(4.0)),
            "amphibole" => (23.0, None),
            "plagioclase" => (8.0, None),
            "garnet" => (12.0, Some(8.0)),
            "biotite" => (11.0, None),
            "spinel" => (4.0, Some(3.0)),
            "ilmenite" => (3.0, Some(2.0)),
            _ => return Err(format!("Unknown structural formula basis for {mineral}.")),
        };
        let apparent: f64 = self.cations.iter().sum::<f64>() * oxygen / self.oxygen;
        let provisional = site_total.map(|site| 2.0 * oxygen * (1.0 - site / apparent));
        let requested_total = site_total.filter(|_| provisional.is_some_and(|iron| iron >= -1e-9));
        let scale = requested_total.map_or(oxygen / self.oxygen, |total| {
            total / self.cations.iter().sum::<f64>()
        });
        let total_fe = self.cations[3] * scale;
        let valid = provisional.filter(|iron| (-1e-9..=total_fe + 1e-9).contains(iron));
        let (final_scale, ferric) = if let Some(iron) = valid {
            (scale, Some(iron.clamp(0.0, total_fe)))
        } else {
            (oxygen / self.oxygen, None)
        };
        let components = Value::object(
            OXIDES
                .iter()
                .zip(self.cations)
                .map(|(oxide, value)| (oxide.1, (value * final_scale).into())),
        );
        Ok(Value::object([
            ("normalization_oxygens", oxygen.into()),
            ("total_oxide_wt_percent", self.mass.into()),
            (
                "oxide_sum_within_95_to_105_wt_percent",
                Value::Bool((95.0..=105.0).contains(&self.mass)),
            ),
            ("apparent_cation_total_all_ferrous", apparent.into()),
            ("cation_target", site_total.map_or(Value::Null, Value::from)),
            ("cations_per_formula_unit", components),
            (
                "estimated_fe3_apfu",
                ferric.map_or(Value::Null, Value::from),
            ),
            (
                "estimated_fe2_apfu",
                ferric.map_or(Value::Null, |x| (total_fe - x).into()),
            ),
            (
                "iron_status",
                if site_total.is_none() {
                    "no-fixed-cation-basis"
                } else if ferric.is_none() {
                    "infeasible-stoichiometric-iron-split"
                } else {
                    "stoichiometric-estimate"
                }
                .into(),
            ),
            (
                "citation_url",
                "https://doi.org/10.1180/minmag.1987.051.361.10".into(),
            ),
        ]))
    }
}

fn putirka(input: &Value) -> Result<Value, String> {
    fields(
        input,
        "olivine-liquid pair",
        &[
            "olivine_wt_percent",
            "liquid_dry_wt_percent",
            "pressure_gpa",
            "liquid_h2o_wt_percent",
            "liquid_fe3_fraction",
        ],
    )?;
    let olivine = Assay::read(field(input, "olivine_wt_percent")?)?;
    let liquid = Assay::read(field(input, "liquid_dry_wt_percent")?)?;
    let ol = olivine.fractions();
    let liq = liquid.fractions();
    let p = bounded(input, "pressure_gpa", 0.0, 8.0)?;
    let water = bounded(input, "liquid_h2o_wt_percent", 0.0, 18.6)?;
    let ferric_fraction = bounded(input, "liquid_fe3_fraction", 0.0, 0.9)?;
    let c = liq[3] + liq[4] + liq[5] + liq[6];
    if ol[5] <= 0.0
        || liq[5] <= 0.0
        || liq[0] < 0.2
        || liq[3] <= 0.0
        || ol[3] <= 0.0
        || !(0.3..=0.36).contains(&ol[0])
        || !(80.0..=108.0).contains(&liquid.mass)
    {
        return Err(
            "Use a stoichiometric Mg–Fe olivine and a silicate melt assay with measured Mg and Fe."
                .into(),
        );
    }
    let nf = 3.5 * ln_1p(-liq[2]) + 7.0 * ln_1p(-liq[1]);
    let d_mg = ol[5] / liq[5];
    let denominator = 8.048 + 2.8352 * ln(d_mg) + 2.0971 * ln(1.5 * c) + 2.5751 * ln(3.0 * liq[0])
        - 1.41 * nf
        + 0.222 * water
        + 0.5 * p;
    let temperature = (15294.6 + 1318.8 * p + 2.4834 * p * p) / denominator;
    if !(600.0..=2200.0).contains(&temperature) {
        return Err(
            "The thermometer evaluation is outside the supported 600–2200 °C output interval."
                .into(),
        );
    }
    let kd = (ol[3] / ol[5]) / ((1.0 - ferric_fraction) * liq[3] / liq[5]);
    Ok(Value::object([
        ("equation", "putirka-2008-eq22/v1".into()), ("temperature_c", temperature.into()),
        ("published_see_c", if water == 0.0 { 45.0 } else { 29.0 }.into()),
        ("fe_mg_kd_olivine_melt", kd.into()),
        ("rhodes_screen_pass", Value::Bool((0.27..=0.33).contains(&kd))),
        ("scope", "The constant 0.30 ± 0.03 Rhodes screen is an indicative equilibrium check. Pressure and composition can shift the equilibrium coefficient.".into()),
        ("citation_url", "https://doi.org/10.2138/rmg.2008.69.3".into()),
    ]))
}

pub(crate) fn run(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "thermobarometry",
        &[
            "source",
            "analyses",
            "olivine_liquid",
            "clinopyroxene",
            "plagioclase_liquid",
            "plagioclase_hygrometry",
            "garnet_biotite",
            "gasp",
        ],
    )?;
    label(request, "source")?;
    let analyses = list(field(request, "analyses")?, "EPMA analyses", 0, 4096)?;
    let rows = analyses
        .iter()
        .map(|row| {
            fields(
                row,
                "EPMA analysis",
                &["id", "mineral", "oxides_wt_percent"],
            )?;
            let formula =
                Assay::read(field(row, "oxides_wt_percent")?)?.formula(label(row, "mineral")?)?;
            Ok(Value::object([
                ("id", label(row, "id")?.into()),
                ("formula", formula),
            ]))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let pair = request
        .get("olivine_liquid")
        .map(putirka)
        .transpose()?
        .unwrap_or(Value::Null);
    let mut results = vec![("analyses", Value::Array(rows)), ("olivine_liquid", pair)];
    if let Some(input) = request.get("clinopyroxene") {
        results.push(("clinopyroxene", classic::clinopyroxene(input)?));
    }
    if let Some(input) = request.get("plagioclase_liquid") {
        results.push(("plagioclase_liquid", classic::plagioclase(input)?));
    }
    if let Some(input) = request.get("plagioclase_hygrometry") {
        results.push(("plagioclase_hygrometry", classic::hygrometer(input)?));
    }
    if let Some(input) = request.get("garnet_biotite") {
        results.push(("garnet_biotite", pelite::garnet_biotite(input)?));
    }
    if let Some(input) = request.get("gasp") {
        results.push(("gasp", pelite::gasp(input)?));
    }
    if analyses.is_empty() && results.len() == 2 && results[1].1 == Value::Null {
        return Err("Supply a mineral analysis or a thermobarometry setup.".into());
    }
    Ok(receipt(FORMAT, request, Value::object(results)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::experiment::number;

    #[test]
    fn droop_recovers_magnetite_ilmenite_and_aegirine_stoichiometry() {
        let magnetite = Assay::read(&Value::object([(
            "FeO",
            (100.0 * 3.0 * 71.844 / 231.531).into(),
        )]))
        .unwrap();
        let result = magnetite.formula("spinel").unwrap();
        assert!((number(&result, "estimated_fe3_apfu").unwrap() - 2.0).abs() < 1e-12);
        let ilmenite = Assay::read(&Value::object([
            ("FeO", (100.0 * 71.844 / 151.7098).into()),
            ("TiO2", (100.0 * 79.8658 / 151.7098).into()),
        ]))
        .unwrap();
        assert!(
            number(&ilmenite.formula("ilmenite").unwrap(), "estimated_fe3_apfu")
                .unwrap()
                .abs()
                < 1e-12
        );
        // NaFe³⁺Si₂O₆ reported with total iron expressed as FeO.
        let molar_mass = 2.0 * 60.0843 + 71.844 + 0.5 * 61.9789 + 0.5 * 15.999;
        let aegirine = Assay::read(&Value::object([
            ("SiO2", (200.0 * 60.0843 / molar_mass).into()),
            ("FeO", (100.0 * 71.844 / molar_mass).into()),
            ("Na2O", (50.0 * 61.9789 / molar_mass).into()),
        ]))
        .unwrap()
        .formula("clinopyroxene")
        .unwrap();
        assert!((number(&aegirine, "estimated_fe3_apfu").unwrap() - 1.0).abs() < 1e-12);
    }

    #[test]
    fn putirka_and_waters_lange_match_external_controls() {
        let request = crate::json::parse(include_str!(
            "../tests/fixtures/igneous-thermobarometers-reference.json"
        ))
        .unwrap();
        let receipt = run(&request).unwrap();
        let result = field(&receipt, "result").unwrap();
        let cpx = field(result, "clinopyroxene").unwrap();
        for (key, expected) in [("cpx_only_eq32a", 0.3668079), ("liquid_eq32c", 0.3472161)] {
            assert!(
                (number(field(cpx, key).unwrap(), "pressure_gpa").unwrap() - expected).abs()
                    < 0.0002
            );
        }
        for (record, expected) in [
            (field(cpx, "liquid_eq33").unwrap(), 1352.020448 - 273.15),
            (
                field(result, "plagioclase_liquid").unwrap(),
                1295.359719 - 273.15,
            ),
        ] {
            assert!((number(record, "temperature_c").unwrap() - expected).abs() < 0.04);
        }
        let hygrometer = field(result, "plagioclase_hygrometry").unwrap();
        assert!((number(hygrometer, "liquid_h2o_wt_percent").unwrap() - 3.9171787).abs() < 0.01);
    }
}

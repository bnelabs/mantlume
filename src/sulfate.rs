//! Buffered aqueous sulfate speciation and competing pure-solid equilibria.

use crate::data::Body;
use crate::experiment::{field, fields, label, list, number, observations};
use crate::json::Value;
use crate::packs::Pack;
use crate::science::{analytical_log_k, bisect, davies_at, gamma};
use std::collections::HashSet;

pub(crate) const FORMAT: &str = "mantlume-sulfate-experiment/1";
pub(crate) const EXAMPLE: &str = include_str!("../examples/sulfate-mixing.json");
const MODEL: &str = "aqueous-sulfate-equilibrium/v1";
const SOURCE: &str = "https://github.com/phreeqc-dev/phreeqc3/blob/v3.8.6/database/phreeqc.dat";
const METALS: [&str; 3] = ["calcium_molkg", "barium_molkg", "strontium_molkg"];

struct Mineral {
    name: &'static str,
    metal: usize,
    formula: &'static str,
    log_k: [f64; 6],
}

// PHREEQC 3.8.6 dissolution reactions. Gypsum uses the final analytic entry.
const MINERALS: [Mineral; 4] = [
    Mineral {
        name: "gypsum",
        metal: 0,
        formula: "CaSO4·2H2O",
        log_k: [93.7, 0.00599, -4000.0, -35.019, 0.0, 0.0],
    },
    Mineral {
        name: "anhydrite",
        metal: 0,
        formula: "CaSO4",
        log_k: [84.9, 0.0, -3135.12, -31.79, 0.0, 0.0],
    },
    Mineral {
        name: "barite",
        metal: 1,
        formula: "BaSO4",
        log_k: [-282.43, -0.08972, 5822.0, 113.08, 0.0, 0.0],
    },
    Mineral {
        name: "celestite",
        metal: 2,
        formula: "SrSO4",
        log_k: [-7.14, 0.00611, 75.0, 0.0, 0.0, -0.0000179],
    },
];

#[derive(Clone, Copy)]
struct Amounts {
    metals: [f64; 3],
    sulfate: f64,
}

fn portions(input: &Value) -> Result<Amounts, String> {
    let amounts = Amounts {
        metals: [
            number(input, METALS[0])?,
            number(input, METALS[1])?,
            number(input, METALS[2])?,
        ],
        sulfate: number(input, "sulfate_molkg")?,
    };
    if amounts
        .metals
        .iter()
        .chain([&amounts.sulfate])
        .any(|value| !(0.0..=0.05).contains(value))
    {
        return Err("Each aqueous total must be in the 0–0.05 mol/kg water domain.".into());
    }
    Ok(amounts)
}

impl Amounts {
    fn mix(self, other: Self, fraction: f64) -> Self {
        let mix = |a, b| (1.0 - fraction) * a + fraction * b;
        Self {
            metals: std::array::from_fn(|i| mix(self.metals[i], other.metals[i])),
            sulfate: mix(self.sulfate, other.sulfate),
        }
    }

    fn include_solids(mut self, solids: &[f64; 4]) -> Self {
        for (mineral, &solid) in MINERALS.iter().zip(solids) {
            self.metals[mineral.metal] += solid;
            self.sulfate += solid;
        }
        self
    }

    fn json(self) -> Value {
        Value::object([
            (METALS[0], self.metals[0].into()),
            (METALS[1], self.metals[1].into()),
            (METALS[2], self.metals[2].into()),
            ("sulfate_molkg", self.sulfate.into()),
        ])
    }
}

struct Chemistry {
    activity_product: f64,
    pair: [f64; 3],
    acid_ratio: f64,
    calcium_bisulfate: f64,
    ksp: [f64; 4],
}

#[derive(Clone, Copy)]
struct Point {
    metal: [f64; 3],
    paired: [f64; 3],
    sulfate: f64,
    bisulfate: f64,
    calcium_bisulfate: f64,
    solids_by_metal: [f64; 3],
}

impl Chemistry {
    fn at(temperature: f64, ionic_strength: f64, ph: f64) -> Result<Self, String> {
        let davies_a = davies_at(temperature).map_err(|e| e.to_string())?;
        if !(0.0..=0.1).contains(&ionic_strength) || !(5.0..=9.0).contains(&ph) {
            return Err("Use pH 5–9 and ionic strength 0–0.1 mol/kg water.".into());
        }
        let kelvin = temperature + 273.15;
        let gamma1 = gamma(ionic_strength, 1.0, davies_a);
        let gamma2 = gamma(ionic_strength, 2.0, davies_a);
        let activity_product = gamma2 * gamma2;
        let equilibrium = |coefficients| 10.0_f64.powf(analytical_log_k(kelvin, coefficients));
        let van_t_hoff = |log_k_25: f64, enthalpy_kcal: f64| {
            10.0_f64.powf(
                log_k_25
                    + enthalpy_kcal * 4184.0 / (8.314462618 * std::f64::consts::LN_10)
                        * (1.0 / 298.15 - 1.0 / kelvin),
            )
        };
        let acid_ratio = equilibrium([-56.889, 0.006473, 2307.9, 19.8858, 0.0, 0.0]) * gamma2
            / gamma1
            * 10.0_f64.powf(-ph);
        Ok(Self {
            activity_product,
            pair: [
                van_t_hoff(2.25, 1.325) * activity_product,
                10.0_f64.powf(2.7) * activity_product,
                van_t_hoff(2.29, 2.08) * activity_product,
            ],
            acid_ratio,
            calcium_bisulfate: 10.0_f64.powf(1.08) * gamma2 * acid_ratio,
            ksp: MINERALS
                .each_ref()
                .map(|mineral| equilibrium(mineral.log_k)),
        })
    }

    fn stable(&self, enabled: [bool; 4]) -> [Option<usize>; 3] {
        std::array::from_fn(|metal| {
            (0..MINERALS.len())
                .filter(|&index| enabled[index] && MINERALS[index].metal == metal)
                .min_by(|&a, &b| self.ksp[a].total_cmp(&self.ksp[b]))
        })
    }

    fn point(&self, totals: Amounts, stable: [Option<usize>; 3], sulfate: f64) -> Point {
        let capacities = [
            1.0 + sulfate * (self.pair[0] + self.calcium_bisulfate),
            1.0 + sulfate * self.pair[1],
            1.0 + sulfate * self.pair[2],
        ];
        let metal = std::array::from_fn(|i| {
            let available = totals.metals[i] / capacities[i];
            stable[i].map_or(available, |j| {
                available.min(self.ksp[j] / (self.activity_product * sulfate))
            })
        });
        let paired = std::array::from_fn(|i| sulfate * metal[i] * self.pair[i]);
        let solids_by_metal = std::array::from_fn(|i| {
            if stable[i].is_some() {
                (totals.metals[i] - capacities[i] * metal[i]).max(0.0)
            } else {
                0.0
            }
        });
        Point {
            metal,
            paired,
            sulfate,
            bisulfate: self.acid_ratio * sulfate,
            calcium_bisulfate: self.calcium_bisulfate * sulfate * metal[0],
            solids_by_metal,
        }
    }

    fn solve(&self, totals: Amounts, stable: [Option<usize>; 3]) -> Point {
        let sulfate = bisect(0.0, totals.sulfate, |sulfate| {
            let point = self.point(totals, stable, sulfate);
            point.dissolved_sulfate() + point.solids_by_metal.iter().sum::<f64>() - totals.sulfate
        });
        self.point(totals, stable, sulfate)
    }

    fn si(&self, point: Point, index: usize) -> Value {
        let ratio = self.activity_product * point.metal[MINERALS[index].metal] * point.sulfate
            / self.ksp[index];
        if ratio > 0.0 {
            ratio.log10().into()
        } else {
            Value::Null
        }
    }
}

impl Point {
    fn dissolved_sulfate(self) -> f64 {
        self.sulfate + self.bisulfate + self.calcium_bisulfate + self.paired.iter().sum::<f64>()
    }

    fn minimum_ionic_strength(self) -> f64 {
        let metal = self.metal.iter().sum::<f64>();
        let abs_charge =
            (2.0 * (metal - self.sulfate) + self.calcium_bisulfate - self.bisulfate).abs();
        2.0 * (metal + self.sulfate) + 0.5 * (self.calcium_bisulfate + self.bisulfate + abs_charge)
    }

    fn dissolved(self) -> Amounts {
        let mut metals: [f64; 3] = std::array::from_fn(|i| self.metal[i] + self.paired[i]);
        metals[0] += self.calcium_bisulfate;
        Amounts {
            metals,
            sulfate: self.dissolved_sulfate(),
        }
    }

    fn species(self) -> Value {
        Value::object([
            ("Ca+2", self.metal[0].into()),
            ("Ba+2", self.metal[1].into()),
            ("Sr+2", self.metal[2].into()),
            ("SO4-2", self.sulfate.into()),
            ("HSO4-", self.bisulfate.into()),
            ("CaHSO4+", self.calcium_bisulfate.into()),
            ("CaSO4(aq)", self.paired[0].into()),
            ("BaSO4(aq)", self.paired[1].into()),
            ("SrSO4(aq)", self.paired[2].into()),
        ])
    }
}

fn mineral_index(name: &str) -> Result<usize, String> {
    MINERALS
        .iter()
        .position(|mineral| mineral.name == name)
        .ok_or_else(|| format!("Unsupported sulfate mineral {name}."))
}

fn assemblage(case: &Value) -> Result<([bool; 4], [f64; 4]), String> {
    let mut enabled = [true; 4];
    if let Some(selection) = case.get("equilibrate") {
        enabled.fill(false);
        for entry in list(selection, "equilibrate", 0, MINERALS.len())? {
            let index = mineral_index(
                entry
                    .text()
                    .ok_or("Provide mineral names in equilibrate.")?,
            )?;
            if std::mem::replace(&mut enabled[index], true) {
                return Err("List each mineral only once.".into());
            }
        }
    }
    let mut amounts = [0.0; 4];
    if let Some(input) = case.get("solids_molkg") {
        let keys = MINERALS.each_ref().map(|mineral| mineral.name);
        fields(input, "solids_molkg", &keys)?;
        for (index, mineral) in MINERALS.iter().enumerate() {
            if input.get(mineral.name).is_some() {
                amounts[index] = number(input, mineral.name)?;
            }
            if !(0.0..=0.05).contains(&amounts[index]) || (amounts[index] > 0.0 && !enabled[index])
            {
                return Err(format!(
                    "Enter an allowed inventory for {} in 0–0.05 mol/kg water.",
                    mineral.name
                ));
            }
        }
    }
    Ok((enabled, amounts))
}

fn run_case(case: &Value, waters: &[Amounts]) -> Result<Value, String> {
    fields(
        case,
        "case",
        &[
            "name",
            "temperature_c",
            "ph",
            "ionic_strength_molkg",
            "fraction_b",
            "equilibrate",
            "solids_molkg",
        ],
    )?;
    let name = label(case, "name")?;
    let fraction = if waters.len() == 2 || case.get("fraction_b").is_some() {
        number(case, "fraction_b")?
    } else {
        0.0
    };
    if !(0.0..=1.0).contains(&fraction) || (waters.len() == 1 && fraction != 0.0) {
        return Err("Mixing fraction must be in 0–1. A single water uses fraction zero.".into());
    }
    let mixed = waters
        .get(1)
        .map_or(waters[0], |&other| waters[0].mix(other, fraction));
    let temperature = number(case, "temperature_c")?;
    let ionic = number(case, "ionic_strength_molkg")?;
    let ph = number(case, "ph")?;
    let chemistry = Chemistry::at(temperature, ionic, ph)?;
    let (enabled, start_solids) = assemblage(case)?;
    let totals = mixed.include_solids(&start_solids);
    if totals.sulfate > 0.05 || totals.metals.iter().any(|&value| value > 0.05) {
        return Err(
            "The combined aqueous and solid inventory exceeds 0.05 mol/kg for a modeled element."
                .into(),
        );
    }
    let initial = chemistry.solve(mixed, [None; 3]);
    let stable = chemistry.stable(enabled);
    let final_point = chemistry.solve(totals, stable);
    let minimum = initial
        .minimum_ionic_strength()
        .max(final_point.minimum_ionic_strength());
    if ionic + 1e-10 < minimum {
        return Err(format!(
            "The mixture and its counterions require ionic strength of at least {minimum:.5} mol/kg in this case."
        ));
    }
    let mut final_solids = [0.0; 4];
    for (metal, &index) in stable.iter().enumerate() {
        if let Some(index) = index {
            final_solids[index] = final_point.solids_by_metal[metal];
        }
    }
    let solid_changes = MINERALS
        .iter()
        .enumerate()
        .map(|(i, mineral)| {
            Value::object([
                ("name", mineral.name.into()),
                ("formula", mineral.formula.into()),
                ("equilibrated", Value::Bool(enabled[i])),
                ("initial_molkg", start_solids[i].into()),
                ("final_molkg", final_solids[i].into()),
                (
                    "net_precipitation_molkg",
                    (final_solids[i] - start_solids[i]).into(),
                ),
                ("initial_saturation_index", chemistry.si(initial, i)),
                ("final_saturation_index", chemistry.si(final_point, i)),
                ("log10_ksp", chemistry.ksp[i].log10().into()),
            ])
        })
        .collect();
    let closed = final_point.dissolved().include_solids(&final_solids);
    let residual = closed
        .metals
        .iter()
        .zip(totals.metals)
        .map(|(actual, total)| (actual - total).abs())
        .fold((closed.sulfate - totals.sulfate).abs(), f64::max);
    let tie = enabled[0]
        && enabled[1]
        && final_solids[0] + final_solids[1] > 1e-12
        && (chemistry.ksp[0].log10() - chemistry.ksp[1].log10()).abs() < 1e-9;
    Ok(Value::object([
        ("name", name.into()),
        ("temperature_c", temperature.into()),
        ("ph", ph.into()),
        ("ionic_strength_molkg", ionic.into()),
        ("minimum_ionic_strength_molkg", minimum.into()),
        ("fraction_b", fraction.into()),
        ("mixed_aqueous_totals", mixed.json()),
        ("final_aqueous_totals", final_point.dissolved().json()),
        ("initial_aqueous_species_molkg", initial.species()),
        ("final_aqueous_species_molkg", final_point.species()),
        ("phases", Value::Array(solid_changes)),
        ("maximum_inventory_residual_molkg", residual.into()),
        (
            "calcium_sulfate_phase_split_underdetermined",
            Value::Bool(tie),
        ),
    ]))
}

pub(crate) fn run(request: &Value, installed: &[&Pack]) -> Result<Value, String> {
    fields(
        request,
        "sulfate experiment",
        &["format", "site", "evidence", "waters", "cases"],
    )?;
    if label(request, "format")? != FORMAT {
        return Err(format!("Use experiment format {FORMAT}."));
    }
    let waters = list(field(request, "waters")?, "waters", 1, 2)?;
    let amounts = waters
        .iter()
        .map(|water| {
            fields(
                water,
                "water",
                &[
                    "name",
                    "source",
                    METALS[0],
                    METALS[1],
                    METALS[2],
                    "sulfate_molkg",
                ],
            )?;
            label(water, "name")?;
            label(water, "source")?;
            portions(water)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let cases = list(field(request, "cases")?, "cases", 1, 16)?;
    let mut names = HashSet::new();
    let results = cases
        .iter()
        .map(|case| {
            let name = label(case, "name")?;
            if !names.insert(name) {
                return Err(format!("Each case needs a unique name. Duplicate: {name}."));
            }
            run_case(case, &amounts).map_err(|err| format!("{name}: {err}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Value::object([
        ("format", "mantlume-sulfate-experiment-result/1".into()),
        ("model", MODEL.into()),
        ("app_version", env!("CARGO_PKG_VERSION").into()),
        ("thermodynamic_source", SOURCE.into()),
        ("thermodynamic_reference_pressure_mpa", 0.101325.into()),
        ("request", request.clone()),
        (
            "observations",
            observations(request, installed, Body::Earth)?,
        ),
        ("cases", Value::Array(results)),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hydration_phase_switch_and_inventory_closure() {
        let request = crate::json::parse(EXAMPLE).unwrap();
        let report = run(&request, &[]).unwrap();
        let cases = list(report.get("cases").unwrap(), "cases", 3, 3).unwrap();
        for (case, expected) in cases.iter().zip([0, 1, 0]) {
            let solids = list(case.get("phases").unwrap(), "phases", 4, 4).unwrap();
            assert!(number(&solids[expected], "final_molkg").unwrap() > 0.001);
            assert_eq!(number(&solids[1 - expected], "final_molkg").unwrap(), 0.0);
            assert!(number(case, "maximum_inventory_residual_molkg").unwrap() < 1e-13);
            for phase in solids
                .iter()
                .filter(|phase| number(phase, "final_molkg").unwrap() > 0.0)
            {
                assert!(number(phase, "final_saturation_index").unwrap().abs() < 1e-12);
            }
        }
    }

    #[test]
    fn limited_stock_dissolves_in_undersaturated_water() {
        let chemistry = Chemistry::at(25.0, 0.01, 7.0).unwrap();
        let totals = Amounts {
            metals: [0.0001, 0.0, 0.0],
            sulfate: 0.0001,
        };
        let point = chemistry.solve(totals, chemistry.stable([true; 4]));
        assert!(
            point
                .solids_by_metal
                .iter()
                .all(|amount| amount.abs() < 1e-15)
        );
        assert!((point.dissolved_sulfate() - totals.sulfate).abs() < 1e-14);
    }
}

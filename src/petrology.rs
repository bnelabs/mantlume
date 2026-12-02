//! Constant-mode trace-element redistribution between solids and silicate melt.

use crate::data::Body;
use crate::experiment::{field, fields, label, list, number, observations};
use crate::json::Value;
use crate::packs::Pack;
use std::collections::{BTreeMap, HashSet};

pub(crate) const FORMAT: &str = "mantlume-trace-petrology/1";
pub(crate) const RESULT_FORMAT: &str = "mantlume-trace-petrology-result/1";
pub(crate) const EXAMPLE: &str = include_str!("../examples/apollo-15555-trace.json");
const ELEMENTS: &str = "H He Li Be B C N O F Ne Na Mg Al Si P S Cl Ar K Ca Sc Ti V Cr Mn Fe Co Ni Cu Zn Ga Ge As Se Br Kr Rb Sr Y Zr Nb Mo Tc Ru Rh Pd Ag Cd In Sn Sb Te I Xe Cs Ba La Ce Pr Nd Pm Sm Eu Gd Tb Dy Ho Er Tm Yb Lu Hf Ta W Re Os Ir Pt Au Hg Tl Pb Bi Po At Rn Fr Ra Ac Th Pa U Np Pu Am Cm Bk Cf Es Fm Md No Lr Rf Db Sg Bh Hs Mt Ds Rg Cn Nh Fl Mc Lv Ts Og";

#[derive(Clone, Copy)]
enum Process {
    BatchMelting,
    FractionalMelting,
    RayleighCrystallization,
}

impl Process {
    fn parse(text: &str) -> Result<Self, String> {
        match text {
            "batch-melting" => Ok(Self::BatchMelting),
            "fractional-melting" => Ok(Self::FractionalMelting),
            "rayleigh-crystallization" => Ok(Self::RayleighCrystallization),
            _ => Err(format!("Unknown trace-element process {text}.")),
        }
    }

    // Return trace inventory in the melt and solid, per original unit mass.
    fn redistribute(self, concentration: f64, d: f64, melt: f64) -> (f64, f64) {
        if melt == 1.0 {
            return (concentration, 0.0);
        }
        match self {
            Self::BatchMelting => {
                let solid_weight = (1.0 - melt) * d;
                let denominator = melt + solid_weight;
                (
                    concentration * melt / denominator,
                    concentration * solid_weight / denominator,
                )
            }
            Self::FractionalMelting if d == 0.0 => (concentration, 0.0),
            Self::FractionalMelting => {
                let log_residue = (-melt).ln_1p() / d;
                (
                    -concentration * log_residue.exp_m1(),
                    concentration * log_residue.exp(),
                )
            }
            Self::RayleighCrystallization => {
                let log_dissolved = d * melt.ln();
                (
                    concentration * log_dissolved.exp(),
                    -concentration * log_dissolved.exp_m1(),
                )
            }
        }
    }
}

fn concentrations(input: &Value, name: &str, limit: f64) -> Result<BTreeMap<String, f64>, String> {
    let Value::Object(values) = input else {
        return Err(format!("{name} needs an object keyed by element symbol."));
    };
    if !(1..=40).contains(&values.len()) {
        return Err(format!("Supply 1–40 elements for {name}."));
    }
    values
        .keys()
        .map(|element| {
            if !ELEMENTS
                .split_ascii_whitespace()
                .any(|symbol| symbol == element)
            {
                return Err(format!("Unknown chemical element {element}."));
            }
            let amount = number(input, element)?;
            if !(0.0..=limit).contains(&amount) {
                return Err(format!("{name} for {element} must be in 0–{limit}."));
            }
            Ok((element.clone(), amount))
        })
        .collect()
}

struct Partition {
    values: BTreeMap<String, f64>,
    errors: BTreeMap<String, f64>,
}

fn partitions(input: &Value) -> Result<BTreeMap<String, Partition>, String> {
    let mut result = BTreeMap::new();
    for entry in list(input, "partition_data", 1, 20)? {
        fields(
            entry,
            "partition record",
            &[
                "id",
                "mineral",
                "source",
                "temperature_c",
                "pressure_gpa",
                "oxygen_fugacity_iw",
                "coefficients",
                "coefficient_errors",
            ],
        )?;
        let id = label(entry, "id")?;
        label(entry, "mineral")?;
        label(entry, "source")?;
        for (key, low, high) in [
            ("temperature_c", 0.0, 3500.0),
            ("pressure_gpa", 0.0, 140.0),
            ("oxygen_fugacity_iw", -30.0, 30.0),
        ] {
            if entry.get(key).is_some() && !(low..=high).contains(&number(entry, key)?) {
                return Err(format!(
                    "Partition provenance {key} must be in {low}–{high}."
                ));
            }
        }
        let values = concentrations(
            field(entry, "coefficients")?,
            "mineral/melt coefficient",
            10_000.0,
        )?;
        let errors = entry
            .get("coefficient_errors")
            .map_or(Ok(BTreeMap::new()), |errors| {
                concentrations(errors, "coefficient error", 10_000.0)
            })?;
        if errors.keys().any(|element| !values.contains_key(element)) {
            return Err(format!(
                "A coefficient error has no corresponding value in {id}."
            ));
        }
        if result
            .insert(id.to_owned(), Partition { values, errors })
            .is_some()
        {
            return Err(format!("Duplicate partition record {id}."));
        }
    }
    Ok(result)
}

fn run_case(
    case: &Value,
    initial: &BTreeMap<String, f64>,
    partitions: &BTreeMap<String, Partition>,
) -> Result<Value, String> {
    fields(case, "case", &["name", "process", "melt_fraction", "modes"])?;
    let process_id = label(case, "process")?;
    let process = Process::parse(process_id)?;
    let melt = number(case, "melt_fraction")?;
    if !(0.0001..=1.0).contains(&melt) {
        return Err("Melt mass fraction must be in 0.0001–1.".into());
    }
    let solid = 1.0 - melt;
    let mut chosen = HashSet::new();
    let mut modes = Vec::new();
    for entry in list(field(case, "modes")?, "modes", 1, 12)? {
        fields(entry, "mode", &["partition", "mass_fraction"])?;
        let id = label(entry, "partition")?;
        let fraction = number(entry, "mass_fraction")?;
        if !(0.0 < fraction && fraction <= 1.0 && chosen.insert(id)) {
            return Err(
                "Use unique named partition records with positive mode mass fractions.".into(),
            );
        }
        let partition = partitions
            .get(id)
            .ok_or_else(|| format!("No partition record {id}."))?;
        modes.push((id, fraction, partition));
    }
    let mode_total: f64 = modes.iter().map(|(_, fraction, _)| *fraction).sum();
    if (mode_total - 1.0).abs() > 1e-8 {
        return Err("Mineral mode mass fractions must sum to one.".into());
    }
    let mut rows = Vec::with_capacity(initial.len());
    let mut max_residual: f64 = 0.0;
    let mut melt_trace = 0.0;
    let mut solid_trace = 0.0;
    for (element, &concentration) in initial {
        let mut d = 0.0;
        let mut d_bounds = Some((0.0, 0.0));
        for &(id, fraction, partition) in &modes {
            let coefficient = partition.values.get(element).ok_or_else(|| {
                format!("Partition record {id} has no coefficient for {element}.")
            })?;
            let weight = fraction / mode_total;
            d += weight * coefficient;
            d_bounds = d_bounds
                .zip(partition.errors.get(element))
                .map(|((low, high), error)| {
                    (
                        low + weight * (coefficient - error).max(0.0),
                        high + weight * (coefficient + error),
                    )
                });
        }
        let (melt_inventory, solid_inventory) = process.redistribute(concentration, d, melt);
        let melt_ppm = melt_inventory / melt;
        let solid_ppm = if solid > 0.0 {
            Some(solid_inventory / solid)
        } else {
            None
        };
        max_residual = max_residual.max((melt_inventory + solid_inventory - concentration).abs());
        melt_trace += melt_ppm;
        solid_trace += solid_ppm.unwrap_or(0.0);
        rows.push(Value::object([
            ("element", element.as_str().into()),
            ("initial_ppm", concentration.into()),
            ("bulk_mineral_melt_d", d.into()),
            ("melt_ppm", melt_ppm.into()),
            ("solid_ppm", solid_ppm.map_or(Value::Null, Value::Number)),
            (
                "melt_ppm_coefficient_sensitivity",
                d_bounds.map_or(Value::Null, |(low, high)| {
                    let minimum = process.redistribute(concentration, high, melt).0 / melt;
                    let maximum = process.redistribute(concentration, low, melt).0 / melt;
                    Value::object([("minimum", minimum.into()), ("maximum", maximum.into())])
                }),
            ),
            ("melt_inventory_mg_per_kg_initial", melt_inventory.into()),
            ("solid_inventory_mg_per_kg_initial", solid_inventory.into()),
        ]));
    }
    if melt_trace > 10_000.0 || solid_trace > 10_000.0 {
        return Err(
            "The calculated concentration exceeds the 10,000 ppm total trace-element domain."
                .into(),
        );
    }
    Ok(Value::object([
        ("name", label(case, "name")?.into()),
        ("process", process_id.into()),
        ("melt_mass_fraction", melt.into()),
        ("solid_mass_fraction", solid.into()),
        ("elements", Value::Array(rows)),
        ("maximum_balance_residual_ppm_initial", max_residual.into()),
    ]))
}

pub(crate) fn run(request: &Value, installed: &[&Pack]) -> Result<Value, String> {
    fields(
        request,
        "trace petrology experiment",
        &[
            "format",
            "body",
            "site",
            "evidence",
            "starting_material",
            "partition_data",
            "cases",
        ],
    )?;
    if label(request, "format")? != FORMAT {
        return Err(format!("Use experiment format {FORMAT}."));
    }
    let name = label(request, "body")?;
    let body = Body::ALL
        .into_iter()
        .find(|body| body.name().eq_ignore_ascii_case(name))
        .ok_or_else(|| format!("Unknown atlas body {name}."))?;
    let material = field(request, "starting_material")?;
    fields(
        material,
        "starting material",
        &["name", "source", "sample_id", "trace_elements_ppm"],
    )?;
    label(material, "name")?;
    label(material, "source")?;
    if material.get("sample_id").is_some() {
        label(material, "sample_id")?;
    }
    let trace = concentrations(
        field(material, "trace_elements_ppm")?,
        "measured trace concentration",
        10_000.0,
    )?;
    if trace.values().sum::<f64>() > 10_000.0 {
        return Err(
            "The starting material exceeds the 10,000 ppm total trace-element domain.".into(),
        );
    }
    let partition_data = partitions(field(request, "partition_data")?)?;
    let mut names = HashSet::new();
    let cases = list(field(request, "cases")?, "cases", 1, 16)?
        .iter()
        .map(|case| {
            let name = label(case, "name")?;
            if !names.insert(name) {
                return Err(format!("Each case needs a unique name. Duplicate: {name}."));
            }
            run_case(case, &trace, &partition_data).map_err(|err| format!("{name}: {err}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Value::object([
        ("format", RESULT_FORMAT.into()),
        ("model", "modal-trace-redistribution/v1".into()),
        ("app_version", env!("CARGO_PKG_VERSION").into()),
        ("request", request.clone()),
        ("observations", observations(request, installed, body)?),
        ("cases", Value::Array(cases)),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_partition_and_equal_partition_limits() {
        for process in [
            Process::BatchMelting,
            Process::FractionalMelting,
            Process::RayleighCrystallization,
        ] {
            let (liquid, solid) = process.redistribute(9.0, 0.0, 0.3);
            assert!((liquid - 9.0).abs() < 1e-14 && solid.abs() < 1e-14);
            let (liquid, solid) = process.redistribute(9.0, 1.0, 0.3);
            assert!((liquid - 2.7).abs() < 1e-14 && (solid - 6.3).abs() < 1e-14);
        }
    }

    #[test]
    fn published_apollo_case_preserves_inventory_and_error_brackets() {
        let request = crate::json::parse(EXAMPLE).unwrap();
        let result = run(&request, &[]).unwrap();
        for case in list(result.get("cases").unwrap(), "cases", 5, 5).unwrap() {
            assert!(number(case, "maximum_balance_residual_ppm_initial").unwrap() < 1e-12);
            for element in list(case.get("elements").unwrap(), "elements", 10, 10).unwrap() {
                let bounds = element.get("melt_ppm_coefficient_sensitivity").unwrap();
                let melt = number(element, "melt_ppm").unwrap();
                assert!(number(bounds, "minimum").unwrap() <= melt);
                assert!(number(bounds, "maximum").unwrap() >= melt);
            }
        }
    }
}

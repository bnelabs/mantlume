//! Dry CIPW allocation for the Jake_M APXS compositional family.

use crate::data::Body;
use crate::experiment::{field, fields, label, list, number, observations};
use crate::json::Value;
use crate::packs::Pack;

pub(crate) const FORMAT: &str = "mantlume-mars-cipw/1";
pub(crate) const RESULT_FORMAT: &str = "mantlume-mars-cipw-result/1";
const ALGORITHM: &str = "dry-cipw-jake/v1";
const OXIDES: [(&str, f64); 12] = [
    ("SiO2", 60.0843),
    ("TiO2", 79.8658),
    ("Al2O3", 101.9613),
    ("Cr2O3", 151.9904),
    ("FeO", 71.8444),
    ("MnO", 70.9374),
    ("MgO", 40.3044),
    ("CaO", 56.0774),
    ("Na2O", 61.9789),
    ("K2O", 94.1960),
    ("P2O5", 141.9445),
    ("Fe2O3", 159.6882),
];
const TRACE_EXCLUSIONS: &[&str] = &["SO3", "Cl", "Ni", "Zn", "Br"];

fn norm(input: &Value, ferric_fraction: f64) -> Result<Value, String> {
    let [
        silica,
        titanium,
        aluminium,
        chromium,
        iron,
        manganese,
        magnesium,
        calcium,
        sodium,
        potassium,
        phosphorus,
        ferric,
    ] = std::array::from_fn(|i| OXIDES[i].1);
    let [si, ti, al, cr, fe, mn, mg, ca, na, k, p, _] = std::array::from_fn(|i| {
        input
            .get(OXIDES[i].0)
            .and_then(Value::number)
            .unwrap_or(0.0)
            / OXIDES[i].1
    });

    // Free oxygen from the chosen iron split is accounted for in the norm basis.
    let fe2o3 = fe * ferric_fraction / 2.0;
    let feo = fe * (1.0 - ferric_fraction) - ti - cr - fe2o3;
    let orthoclase = k;
    let anorthite = al - k - na;
    let phosphate_ca = 10.0 * p / 3.0;
    let pyroxene = ca - phosphate_ca - anorthite;
    let mafic = feo + mn + mg;
    let excess_mafic = mafic - pyroxene;
    if feo < 0.0 || anorthite < 0.0 || pyroxene < 0.0 || excess_mafic < 0.0 || mafic <= 0.0 {
        return Err("This assay is outside the calcium, aluminium or iron range of the Jake_M CIPW calculation.".into());
    }
    let mafic_mass = (feo * iron + mn * manganese + mg * magnesium) / mafic;
    let excess_silica = si - (6.0 * (k + na) + 2.0 * (anorthite + pyroxene) + excess_mafic);
    let quartz = excess_silica.max(0.0);
    let olivine = (-excess_silica * 2.0).clamp(0.0, excess_mafic);
    let hypersthene = excess_mafic - olivine;
    let nepheline = ((-excess_silica - olivine / 2.0) / 4.0).max(0.0);
    let albite = na - nepheline;
    if albite < 0.0 {
        return Err(
            "This composition needs the more strongly silica-undersaturated CIPW branches.".into(),
        );
    }

    let phases = [
        ("albite", albite * (sodium + aluminium + 6.0 * silica)),
        (
            "anorthite",
            anorthite * (calcium + aluminium + 2.0 * silica),
        ),
        (
            "orthoclase",
            orthoclase * (potassium + aluminium + 6.0 * silica),
        ),
        ("nepheline", nepheline * (sodium + aluminium + 2.0 * silica)),
        (
            "clinopyroxene",
            pyroxene * (calcium + mafic_mass + 2.0 * silica),
        ),
        ("olivine", olivine * (mafic_mass + silica / 2.0)),
        ("hypersthene", hypersthene * (mafic_mass + silica)),
        ("quartz", quartz * silica),
        ("ilmenite", ti * (titanium + iron)),
        ("magnetite", fe2o3 * (iron + ferric)),
        ("apatite", p * phosphorus + phosphate_ca * calcium),
        ("chromite", cr * (chromium + iron)),
    ];
    let measured: f64 = OXIDES[..11]
        .iter()
        .map(|(name, _)| input.get(name).and_then(Value::number).unwrap_or(0.0))
        .sum();
    let added_oxygen = fe2o3 * (ferric - 2.0 * iron);
    let basis = measured + added_oxygen;
    let norm_mass: f64 = phases.iter().map(|(_, mass)| mass).sum();
    let plagioclase_cations = anorthite + 2.0 * albite;
    Ok(Value::object([
        ("ferric_iron_fraction", ferric_fraction.into()),
        ("input_modeled_total_g", measured.into()),
        ("additional_oxygen_g", added_oxygen.into()),
        (
            "norm_wt_percent",
            Value::object(phases.map(|(name, mass)| (name, (100.0 * mass / basis).into()))),
        ),
        (
            "plagioclase_wt_percent",
            (100.0 * (phases[0].1 + phases[1].1) / basis).into(),
        ),
        (
            "plagioclase_an_mol_percent",
            if plagioclase_cations > 0.0 {
                (100.0 * anorthite / plagioclase_cations).into()
            } else {
                Value::Null
            },
        ),
        (
            "mafic_mg_over_mg_fe_mn_mol_percent",
            (100.0 * mg / mafic).into(),
        ),
        (
            "mass_residual_wt_percent",
            (100.0 * (norm_mass - basis) / basis).into(),
        ),
    ]))
}

pub(crate) fn run(request: &Value, installed: &[&Pack]) -> Result<Value, String> {
    fields(
        request,
        "Mars norm request",
        &[
            "format",
            "body",
            "site",
            "evidence",
            "assay",
            "ferric_fractions",
        ],
    )?;
    if label(request, "format")? != FORMAT || label(request, "body")? != Body::Mars.name() {
        return Err("Use the Mars CIPW norm request format and body Mars.".into());
    }
    let assay = field(request, "assay")?;
    fields(
        assay,
        "APXS assay",
        &[
            "sample_id",
            "source",
            "oxides_wt_percent",
            "excluded_wt_percent",
        ],
    )?;
    label(assay, "sample_id")?;
    label(assay, "source")?;
    let input = field(assay, "oxides_wt_percent")?;
    let names: [&str; 11] = std::array::from_fn(|i| OXIDES[i].0);
    fields(input, "oxide weights", &names)?;
    let mut measured = 0.0;
    for name in names {
        let value = number(input, name)?;
        if !(0.0..=100.0).contains(&value) {
            return Err(format!("{name} needs a weight percentage from 0 to 100."));
        }
        measured += value;
    }
    if !(80.0..=105.0).contains(&measured) || number(input, "SiO2")? <= 0.0 {
        return Err(
            "Provide the measured anhydrous oxides with total iron as FeO, before normalization."
                .into(),
        );
    }
    if let Some(excluded) = assay.get("excluded_wt_percent") {
        fields(excluded, "excluded APXS analytes", TRACE_EXCLUSIONS)?;
        for name in TRACE_EXCLUSIONS
            .iter()
            .filter(|name| excluded.get(name).is_some())
        {
            if !(0.0..=100.0).contains(&number(excluded, name)?) {
                return Err(format!(
                    "{name} needs an excluded weight percentage from 0 to 100."
                ));
            }
        }
    }
    let cases = list(
        field(request, "ferric_fractions")?,
        "ferric fractions",
        1,
        20,
    )?
    .iter()
    .map(|value| {
        let fraction = value
            .number()
            .filter(|n| (0.0..=0.3).contains(n))
            .ok_or("Use ferric fractions from 0 to 0.30.")?;
        norm(input, fraction)
    })
    .collect::<Result<Vec<_>, _>>()?;
    Ok(Value::object([
        ("format", RESULT_FORMAT.into()),
        ("app_version", env!("CARGO_PKG_VERSION").into()),
        ("algorithm", ALGORITHM.into()),
        ("request", request.clone()),
        ("evidence", observations(request, installed, Body::Mars)?),
        ("frames", Value::Array(cases)),
        ("interpretation", "Anhydrous normative weights calculated from APXS chemistry. Iron valence is a scenario input. Normative minerals describe the stoichiometric allocation.".into()),
        ("benchmark_source", "Stolper et al. (2013), Table 1, https://doi.org/10.1126/science.1239463".into()),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jake_m_reproduces_published_dry_norm_and_ferric_sensitivity() {
        let benchmark = crate::json::parse(include_str!(
            "../tests/fixtures/mars-jake-m-stolper2013.json"
        ))
        .unwrap();
        let result = run(field(&benchmark, "request").unwrap(), &[]).unwrap();
        let frames = list(field(&result, "frames").unwrap(), "frames", 2, 2).unwrap();
        let expected = list(field(&benchmark, "norms").unwrap(), "norms", 2, 2).unwrap();
        for (frame, goal) in frames.iter().zip(expected) {
            let oxides = field(frame, "norm_wt_percent").unwrap();
            assert!(number(frame, "mass_residual_wt_percent").unwrap().abs() < 1e-12);
            for name in [
                "orthoclase",
                "nepheline",
                "clinopyroxene",
                "olivine",
                "ilmenite",
                "magnetite",
                "apatite",
                "chromite",
            ] {
                let difference = number(oxides, name).unwrap() - number(goal, name).unwrap();
                assert!(
                    difference.abs() < 0.35,
                    "{name}: {difference} weight percentage points"
                );
            }
            let plagioclase = number(frame, "plagioclase_wt_percent").unwrap();
            let anorthite = number(frame, "plagioclase_an_mol_percent").unwrap();
            assert!((plagioclase - number(goal, "plagioclase").unwrap()).abs() < 0.35);
            assert!((anorthite - number(goal, "plagioclase_an_mol_percent").unwrap()).abs() < 0.5);
        }
    }
}

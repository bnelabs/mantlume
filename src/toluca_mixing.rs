//! Conservative binary mixing of two published Nevado de Toluca whole-rock assays.

use crate::data;
use crate::experiment::{field, fields, label, list};
use crate::json::Value;
use crate::packs::sha256_hex;

pub(crate) const FORMAT: &str = "mantlume-toluca-assay-mixing/1";
const DATA: &str = include_str!("../assets/pangaea/857521.tab");
const DOI: &str = "https://doi.org/10.1594/PANGAEA.857521";
const PAPER: &str = "https://doi.org/10.1016/j.chemgeo.2014.04.002";

fn source() -> Value {
    Value::object([
        ("citation", "Cai et al. (2016), Elements, Neodymium and Hafnium analysis on lavas from Nevado de Toluca, Supplement EA1, PANGAEA".into()),
        ("dataset_doi", DOI.into()),
        ("paper_doi", PAPER.into()),
        ("license", "CC BY 3.0".into()),
        ("license_url", "https://creativecommons.org/licenses/by/3.0/".into()),
        ("raw_tsv_sha256", sha256_hex(DATA.as_bytes()).into()),
    ])
}

struct Assay<'a> {
    header: &'a [String],
    cell: &'a [String],
}

impl Assay<'_> {
    fn id(&self) -> &str {
        self.cell[0]
            .strip_prefix("Nevado_de_Toluca_")
            .expect("publisher event prefix")
    }

    fn report(&self) -> Value {
        Value::object([
            ("sample_id", self.id().into()),
            ("event", self.cell[0].as_str().into()),
            (
                "latitude",
                self.cell[1]
                    .parse::<f64>()
                    .expect("publisher latitude")
                    .into(),
            ),
            (
                "longitude",
                self.cell[2]
                    .parse::<f64>()
                    .expect("publisher longitude")
                    .into(),
            ),
            ("specimen_identifier", self.cell[3].as_str().into()),
            ("sample_comment", self.cell[4].as_str().into()),
            (
                "original_fields",
                Value::object(
                    self.header
                        .iter()
                        .zip(self.cell)
                        .map(|(heading, entry)| (heading.as_str(), entry.as_str().into())),
                ),
            ),
        ])
    }
}

fn table() -> Result<Vec<Vec<String>>, String> {
    let (_, content) = DATA.split_once("*/").ok_or("Missing PANGAEA header.")?;
    let document = data::delimited_rows(content.trim_start_matches(['\n', '\r']), '\t')?;
    if document.first().map(Vec::len) != Some(49)
        || document.len() != 14
        || document[1..]
            .iter()
            .any(|row| row.len() != 49 || !row[0].starts_with("Nevado_de_Toluca_"))
    {
        return Err(
            "The Toluca archive must contain its 13 original specimen rows and 49 columns.".into(),
        );
    }
    Ok(document)
}

fn samples(table: &[Vec<String>]) -> impl Iterator<Item = Assay<'_>> {
    table[1..].iter().map(|cell| Assay {
        header: &table[0],
        cell,
    })
}

pub(crate) fn report(sample_id: Option<&str>) -> Result<Value, String> {
    let table = table()?;
    let records = samples(&table)
        .filter(|record| sample_id.is_none_or(|key| record.id().eq_ignore_ascii_case(key)))
        .map(|record| record.report())
        .collect::<Vec<_>>();
    if records.is_empty() {
        return Err("That sample is not in the cited Toluca table.".into());
    }
    Ok(Value::object([
        ("source", source()),
        ("records", Value::Array(records)),
    ]))
}

pub(crate) fn preset(a: &str, b: &str) -> Value {
    Value::object([
        ("format", FORMAT.into()),
        ("first_sample", a.into()),
        ("second_sample", b.into()),
        (
            "mass_fractions_of_second",
            Value::Array(
                (0..=10)
                    .map(|step| (f64::from(step) / 10.0).into())
                    .collect(),
            ),
        ),
    ])
}

pub(crate) fn run(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "Toluca mixing request",
        &[
            "format",
            "first_sample",
            "second_sample",
            "mass_fractions_of_second",
        ],
    )?;
    if label(request, "format")? != FORMAT {
        return Err(format!("Use the {FORMAT} request format."));
    }
    let table = table()?;
    let selected = |field_name| {
        let sample = label(request, field_name)?;
        samples(&table)
            .find(|row| row.id().eq_ignore_ascii_case(sample))
            .ok_or_else(|| format!("The cited Toluca table has no specimen named {sample}."))
    };
    let a = selected("first_sample")?;
    let b = selected("second_sample")?;
    if a.id() == b.id() {
        return Err("Choose two distinct sampled compositions.".into());
    }
    let columns: Vec<_> = (6..39)
        .filter_map(|index| {
            let (component, _) = a.header[index].split_once(' ')?;
            let first = a.cell[index].parse::<f64>().ok()?;
            let second = b.cell[index].parse::<f64>().ok()?;
            Some((index, component, first, second))
        })
        .collect();
    let frames = list(
        field(request, "mass_fractions_of_second")?,
        "mixing fractions",
        1,
        101,
    )?
    .iter()
    .map(|value| {
        let f = value
            .number()
            .filter(|fraction| (0.0..=1.0).contains(fraction))
            .ok_or("Mass fractions of the second specimen range from 0 to 1.")?;
        let values = columns
            .iter()
            .map(|&(index, name, first, second)| {
                let result = if f == 0.0 {
                    first
                } else if f == 1.0 {
                    second
                } else {
                    (1.0 - f) * first + f * second
                };
                Value::object([
                    ("component", name.into()),
                    (
                        "unit",
                        if index < 16 {
                            "wt_percent"
                        } else {
                            "mg_per_kg"
                        }
                        .into(),
                    ),
                    ("endmember_1", first.into()),
                    ("endmember_2", second.into()),
                    ("mixture", result.into()),
                ])
            })
            .collect();
        Ok(Value::object([
            ("mass_fraction_of_second", f.into()),
            ("components", Value::Array(values)),
        ]))
    })
    .collect::<Result<Vec<_>, String>>()?;
    let omitted = (6..39)
        .filter(|&i| !columns.iter().any(|(index, _, _, _)| *index == i))
        .map(|i| a.header[i].as_str().into())
        .collect();
    Ok(Value::object([
        ("format", "mantlume-toluca-assay-mixing-result/1".into()),
        ("app_version", env!("CARGO_PKG_VERSION").into()),
        ("algorithm", "conservative-binary-whole-rock-mixing/v1".into()),
        ("body", "Earth".into()),
        ("request", request.clone()),
        ("source", source()),
        ("endmembers", Value::Array(vec![a.report(), b.report()])),
        ("omitted_columns_with_incomplete_measurements", Value::Array(omitted)),
        ("assumptions", "The calculation conserves each reported mass concentration independently. It uses the mass fractions on the published oxide and trace-element bases. Isotope ratios, ionic indices and missing values are retained in the original assays. The idealized curve does not establish a volcanic mixing history or predict phase equilibria.".into()),
        ("frames", Value::Array(frames)),
    ]))
}

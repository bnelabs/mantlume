//! Pinned GEOROC compilation files as cited petrology context.

use super::{
    MIB, Pack, point_import::VectorFile, public_data::TABLE_FILE, read_at_most, sha256_hex,
    valid_coordinate,
};
use crate::json::Value;
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

pub(super) const MAX_SOURCE_BYTES: u64 = 9 * MIB;
pub(crate) const SCHEMA: &str = "mantlume-georoc-petrology/1";
pub(crate) const DATASET: &str = "https://doi.org/10.25625/RZZ9VM";
const LICENSE: &str = "CC BY-SA 4.0 · https://creativecommons.org/licenses/by-sa/4.0/";
const CITATION: &str = "DIGIS Team (2026), GEOROC Compilation: Intraplate Volcanic Rocks, GRO.data, dataset version 13.0";

pub(crate) struct File {
    pub(crate) title: &'static str,
    pub(crate) name: &'static str,
    pub(crate) doi: &'static str,
    pub(crate) digest: &'static str,
    download: &'static str,
}

pub(crate) const FILES: [File; 2] = [
    File {
        title: "Anatolia–Iran Belt · part 1",
        name: "2026-09-RZZ9VM_ANATOLIA-IRAN_BELT_part1.csv",
        doi: "https://doi.org/10.25625/RZZ9VM/TYTZNE",
        digest: "1fad0a2dd724d2e76b5f75a741c7129c5270e63664cfc753ee92eaf8ed952a8b",
        download: "https://data.gro.uni-goettingen.de/api/access/datafile/218802",
    },
    File {
        title: "Anatolia–Iran Belt · part 2",
        name: "2026-09-RZZ9VM_ANATOLIA-IRAN_BELT_part2.csv",
        doi: "https://doi.org/10.25625/RZZ9VM/HHXLII",
        digest: "9323a77977f9829807b86761a5c633f28cfa78bb640d1844c38c46a75a427362",
        download: "https://data.gro.uni-goettingen.de/api/access/datafile/218804",
    },
];

pub(crate) fn metadata() -> Value {
    Value::Array(
        FILES
            .iter()
            .map(|file| {
                Value::object([
                    ("title", file.title.into()),
                    ("file", file.name.into()),
                    ("file_doi", file.doi.into()),
                    ("dataset_doi", DATASET.into()),
                    ("citation", CITATION.into()),
                    ("license", LICENSE.into()),
                    ("sha256", file.digest.into()),
                    ("source_url", file.download.into()),
                ])
            })
            .collect(),
    )
}

pub(crate) fn import(
    path: &Path,
    destination: &Path,
    id: &str,
    page: (usize, usize),
    expected: Option<&File>,
) -> Result<Pack, String> {
    let bytes = read_at_most(path, MAX_SOURCE_BYTES)?;
    let digest = sha256_hex(&bytes);
    let file = FILES.iter().find(|file| file.digest == digest && expected.is_none_or(|expected| expected.digest == file.digest))
        .ok_or("Choose one of the two original GEOROC Anatolia–Iran Belt CSV files from dataset version 13.0.")?;
    import_file(file, &bytes, destination, id, page)
}

fn import_file(
    file: &File,
    bytes: &[u8],
    destination: &Path,
    id: &str,
    page: (usize, usize),
) -> Result<Pack, String> {
    let (first, count) = page;
    if first == 0 || !(1..=250).contains(&count) {
        return Err("Choose a one-based GEOROC data row and a count from 1 to 250.".into());
    }
    let source = decode_windows_1252(bytes);
    let rows = crate::data::csv_rows(&source)?;
    let (headers, records) = rows.split_first().ok_or("Empty GEOROC CSV.")?;
    let column = |name| {
        headers
            .iter()
            .position(|key| key == name)
            .ok_or_else(|| format!("Missing GEOROC column {name}."))
    };
    let source_id = column("UNIQUE_ID")?;
    let sample = column("SAMPLE NAME")?;
    let references = column("CITATIONS")?;
    let latitude = [column("LATITUDE MIN")?, column("LATITUDE MAX")?];
    let longitude = [column("LONGITUDE MIN")?, column("LONGITUDE MAX")?];
    let footer = records
        .iter()
        .position(|row| row.iter().all(String::is_empty))
        .ok_or("Missing GEOROC citation footer.")?;
    let (records, footer) = records.split_at(footer);
    let citations: BTreeMap<_, _> = footer
        .iter()
        .filter_map(|row| {
            let citation = row.first()?.strip_prefix('[')?;
            let (key, text) = citation.split_once(']')?;
            key.parse::<u32>().ok().map(|id| (id, text.trim()))
        })
        .collect();
    let abbreviations = footer
        .iter()
        .filter_map(|r| r.first())
        .find(|line| line.starts_with("Abbreviations:"))
        .ok_or("Missing GEOROC abbreviations.")?;
    if first > records.len() {
        return Err(format!("This file contains {} data rows.", records.len()));
    }
    let mut vector = VectorFile::new();
    let mut identifiers = HashSet::new();
    let selected = &records[first - 1..records.len().min(first - 1 + count)];
    for (number, row) in (first..).zip(selected) {
        if row.len() != headers.len() {
            return Err(format!(
                "Unexpected field count at GEOROC data row {number}."
            ));
        }
        let feature = row[source_id]
            .parse::<u32>()
            .map_err(|_| format!("Invalid UNIQUE_ID at GEOROC data row {number}."))?;
        if !identifiers.insert(feature) {
            return Err(format!("Duplicate GEOROC UNIQUE_ID {feature}."));
        }
        let citations = row[references]
            .split('[')
            .filter_map(|part| {
                let id = part.split_once(']')?.0.parse::<u32>().ok()?;
                let citation = citations.get(&id)?;
                let doi = citation
                    .rsplit_once("doi:")
                    .map(|(_, doi)| doi.trim())
                    .filter(|doi| doi.starts_with("10.") && !doi.chars().any(char::is_whitespace));
                Some(Value::object([
                    ("reference_id", f64::from(id).into()),
                    ("citation", (*citation).into()),
                    ("doi", doi.map_or(Value::Null, Value::from)),
                ]))
            })
            .collect();
        let (bounds, parts, position_kind) = coordinates(row, latitude, longitude);
        let original = Value::object([
            ("file_doi", file.doi.into()),
            ("source_row", (number as f64).into()),
            ("position_basis", position_kind.into()),
            ("coordinate_bounds", bounds),
            ("citation_url", file.doi.into()),
            ("original_studies", Value::Array(citations)),
            ("abbreviations", abbreviations.as_str().into()),
            (
                "source_properties",
                Value::object(
                    headers
                        .iter()
                        .zip(row)
                        .filter(|(key, value)| !key.is_empty() && !value.is_empty())
                        .map(|(key, value)| (key.as_str(), value.as_str().into())),
                ),
            ),
        ]);
        let label = if row[sample].is_empty() {
            "GEOROC specimen"
        } else {
            row[sample].as_str()
        };
        let attributes = Value::object([
            ("label", label.into()),
            ("code", row[source_id].as_str().into()),
            ("original", original),
        ]);
        vector.feature(feature, [137, 205, 151], &attributes, &parts);
    }
    let layer = Value::object([
        ("id", "georoc-anatolia-iran".into()), ("title", file.title.into()), ("file", "records.mlv".into()),
        ("kind", "points".into()), ("source", CITATION.into()), ("source_url", file.doi.into()),
        ("source_product", file.name.into()), ("source_crs", "Publisher geographic coordinates in degrees · datum unspecified".into()),
        ("license", LICENSE.into()),
        ("coverage", format!("GEOROC data rows {first} through {} of {}", first - 1 + selected.len(), records.len()).into()),
        ("scale", "Published archive location or midpoint of the published coordinate ranges".into()),
        ("description", "Compilation context with original assay notation and citations. Map markers inherit the source range and coordinate precision.".into()),
        ("record_schema", SCHEMA.into()),
        ("publisher_response", Value::object([
            ("file", TABLE_FILE.into()), ("sha256", file.digest.into()), ("query_url", file.download.into()),
        ])),
        ("default_enabled", Value::Bool(true)),
    ]);
    vector.save_with_response(destination, id, file.title, layer, Some(bytes))
}

type Parts = Vec<(u32, Vec<(f64, f64)>)>;

fn coordinates(row: &[String], lat: [usize; 2], lon: [usize; 2]) -> (Value, Parts, &'static str) {
    let pair = |indices: [usize; 2]| indices.map(|i| row[i].trim().parse::<f64>().ok());
    let [Some(south), Some(north)] = pair(lat) else {
        return (Value::Null, Vec::new(), "Coordinates unreported");
    };
    let [Some(west), Some(east)] = pair(lon) else {
        return (Value::Null, Vec::new(), "Coordinates unreported");
    };
    if !valid_coordinate(south, west)
        || !valid_coordinate(north, east)
        || south > north
        || west > east
    {
        return (
            Value::Null,
            Vec::new(),
            "Source coordinate range is invalid",
        );
    }
    let bounds = Value::object([
        ("south", south.into()),
        ("north", north.into()),
        ("west", west.into()),
        ("east", east.into()),
        ("unit", "degree".into()),
    ]);
    let coords = ((west + east) * 0.5, (south + north) * 0.5);
    let basis = if south == north && west == east {
        "Published archive coordinate"
    } else {
        "Midpoint of published coordinate range"
    };
    (bounds, vec![(0, vec![coords])], basis)
}

fn decode_windows_1252(bytes: &[u8]) -> String {
    const SPECIAL: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}',
        'ž', 'Ÿ',
    ];
    bytes
        .iter()
        .map(|&byte| {
            if (0x80..0xa0).contains(&byte) {
                SPECIAL[usize::from(byte - 0x80)]
            } else {
                char::from(byte)
            }
        })
        .collect()
}

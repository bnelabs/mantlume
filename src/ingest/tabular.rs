//! Sniff a bounded tabular preview, then replay an explicit mapping.

use super::{coords, formats, units};
use crate::{
    data::read_delimited_rows,
    experiment::{field, fields, label, list},
    json::Value,
    packs::{age_table, sha256_hex},
    research::count,
};
use std::{borrow::Cow, collections::HashSet};

const RECIPE: &str = "palikoi-ingest-mapping/1";
const MAX_COLUMNS: usize = 256;
const MAX_ROWS: usize = 100_000;
const MAX_CELLS: usize = 500_000;
const ALGORITHM: &str = "geoscience-tabular/v1";
const DELIMITERS: &[(&str, char)] = &[
    ("tab", '\t'),
    ("semicolon", ';'),
    ("pipe", '|'),
    ("comma", ','),
];

pub(super) fn detect_encoding(bytes: &[u8]) -> &'static str {
    match bytes {
        [0xef, 0xbb, 0xbf, ..] => "utf-8-bom",
        [0xff, 0xfe, ..] => "utf-16le",
        [0xfe, 0xff, ..] => "utf-16be",
        _ => {
            let pairs = bytes.as_chunks::<2>().0.iter().take(128);
            let (even, odd, n) = pairs.fold((0, 0, 0), |(even, odd, n), pair| {
                (
                    even + usize::from(pair[0] == 0),
                    odd + usize::from(pair[1] == 0),
                    n + 1,
                )
            });
            if n >= 4 && odd * 3 >= n && even == 0 {
                "utf-16le"
            } else if n >= 4 && even * 3 >= n && odd == 0 {
                "utf-16be"
            } else if std::str::from_utf8(bytes).is_ok() {
                "utf-8"
            } else if bytes.iter().any(|b| (0x80..=0x9f).contains(b)) {
                "windows-1252"
            } else {
                "latin-1"
            }
        }
    }
}

pub(super) fn decode<'a>(bytes: &'a [u8], encoding: &str) -> Result<Cow<'a, str>, String> {
    match encoding {
        "utf-8" | "utf-8-bom" => {
            let bytes = if encoding == "utf-8-bom" {
                bytes
                    .strip_prefix(&[0xef, 0xbb, 0xbf])
                    .ok_or("The source has no UTF-8 BOM.")?
            } else {
                bytes
            };
            std::str::from_utf8(bytes)
                .map(Cow::Borrowed)
                .map_err(|error| error.to_string())
        }
        "utf-16le" | "utf-16be" => {
            let little = encoding == "utf-16le";
            let bom = if little { [0xff, 0xfe] } else { [0xfe, 0xff] };
            let bytes = bytes.strip_prefix(&bom).unwrap_or(bytes);
            if !bytes.len().is_multiple_of(2) {
                return Err("The UTF-16 source ends with an incomplete code unit.".into());
            }
            let units = bytes.as_chunks::<2>().0.iter().map(|&pair| {
                if little {
                    u16::from_le_bytes(pair)
                } else {
                    u16::from_be_bytes(pair)
                }
            });
            char::decode_utf16(units)
                .collect::<Result<String, _>>()
                .map(Cow::Owned)
                .map_err(|error| error.to_string())
        }
        "latin-1" => Ok(Cow::Owned(
            bytes.iter().map(|&byte| char::from(byte)).collect(),
        )),
        "windows-1252" => {
            const EXTENDED: [char; 32] = [
                '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}',
                'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›',
                'œ', '\u{9d}', 'ž', 'Ÿ',
            ];
            Ok(Cow::Owned(
                bytes
                    .iter()
                    .map(|&byte| match byte {
                        0x80..=0x9f => EXTENDED[usize::from(byte - 0x80)],
                        _ => char::from(byte),
                    })
                    .collect(),
            ))
        }
        _ => Err(format!("Unsupported source encoding {encoding}.")),
    }
}

fn widths(line: &str) -> Vec<String> {
    let mut start = 0;
    let mut width = 0;
    let mut fields = Vec::new();
    for (index, byte) in line.bytes().enumerate() {
        if matches!(byte, b' ' | b'\t') {
            width += 1;
        } else {
            if width >= 2 && index - width > start {
                fields.push(line[start..index - width].into());
                start = index;
            }
            width = 0;
        }
    }
    fields.push(line[start..].into());
    fields
}

fn parse_table(text: &str, delimiter: &str) -> Result<Vec<Vec<String>>, String> {
    if text.contains('\0') {
        return Err("Unexpected NUL in decoded table. Check its encoding.".into());
    }
    // Count physical records and separator bytes before allocating field storage.
    if text
        .bytes()
        .filter(|&byte| byte == b'\n')
        .take(MAX_ROWS + 1)
        .count()
        > MAX_ROWS
    {
        return Err("Split sources with more than 100,000 physical lines.".into());
    }
    let table = if delimiter == "fixed-width" {
        text.lines().map(|line| widths(line.trim())).collect()
    } else {
        let (_, character) = DELIMITERS
            .iter()
            .find(|(name, _)| *name == delimiter)
            .ok_or_else(|| format!("Unsupported delimiter {delimiter}."))?;
        if text
            .bytes()
            .filter(|&byte| byte == *character as u8)
            .take(MAX_CELLS + 1)
            .count()
            > MAX_CELLS
        {
            return Err("Split sources with more than 500,000 delimiter-separated fields.".into());
        }
        read_delimited_rows(text, *character, true)?
    };
    if table.len() > MAX_ROWS
        || table.iter().any(|row| row.len() > MAX_COLUMNS)
        || table.iter().map(Vec::len).sum::<usize>() > MAX_CELLS
    {
        return Err("Use at most 100,000 rows, 256 columns and 500,000 fields.".into());
    }
    Ok(table)
}

const MAJOR_OXIDES: &[&str] = &[
    "SiO2", "TiO2", "Al2O3", "FeO", "Fe2O3", "MnO", "MgO", "CaO", "Na2O", "K2O", "P2O5", "Cr2O3",
    "NiO", "H2O", "CO2",
];
const ELEMENTS: &str = "Li Be B C N F Na Mg Al Si P S Cl K Ca Sc Ti V Cr Mn Fe Co Ni Cu Zn Ga Ge As Se Br Rb Sr Y Zr Nb Mo Ru Rh Pd Ag Cd In Sn Sb Te I Cs Ba La Ce Pr Nd Sm Eu Gd Tb Dy Ho Er Tm Yb Lu Hf Ta W Re Os Ir Pt Au Hg Tl Pb Bi Th U";

fn split_unit(header: &str) -> (&str, Option<&str>) {
    for (open, close) in [('(', ')'), ('[', ']')] {
        if let Some((stem, unit)) = header
            .strip_suffix(close)
            .and_then(|text| text.rsplit_once(open))
            && units::lookup(unit).is_some()
        {
            return (stem.trim(), Some(unit.trim()));
        }
    }
    if let Some((stem, unit)) = header.rsplit_once([' ', '_'])
        && units::lookup(unit).is_some()
    {
        return (stem.trim(), Some(unit.trim()));
    }
    (header, None)
}

fn identify(header: &str, unit: Option<&str>) -> (Option<&'static str>, Option<&'static str>) {
    if header.eq_ignore_ascii_case("FeO*") {
        return (Some("oxide"), Some("FeOT"));
    }
    if header.eq_ignore_ascii_case("Fe2O3*") {
        return (Some("oxide"), Some("Fe2O3T"));
    }
    if header.eq_ignore_ascii_case("H2O+") {
        return (Some("oxide"), Some("H2O+"));
    }
    let simple: String = header
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    let recognized = match simple.as_str() {
        "sample" | "sampleid" | "specimen" | "specimenid" | "station" | "stationid" => "sample_id",
        "replicate" | "replicateid" | "duplicateid" => "replicate_id",
        "latitude" | "lat" => "latitude",
        "longitude" | "lon" | "long" => "longitude",
        "age" | "dateage" => "age",
        "ageerror" | "ageuncertainty" | "sigma" | "uncertainty" => "uncertainty",
        "depth" | "measureddepth" | "md" => "measured_depth",
        "borehole" | "boreholeid" | "coreid" | "wellid" => "borehole_id",
        "depthtop" | "topdepth" | "fromdepth" => "top_depth",
        "depthbottom" | "bottomdepth" | "todepth" => "bottom_depth",
        "crs" | "datum" | "epsg" => "crs",
        "total" | "analyticaltotal" | "oxidetotal" => "analytical_total",
        "lithology" | "rocktype" | "formation" | "unitcode" => "lithology",
        "method" | "analyticalmethod" => "method",
        "citation" | "reference" | "doi" => "citation",
        "wkt" | "geometry" => "geometry",
        "heatflow" => "heat_flow",
        "temperature" | "temp" => "temperature",
        "pressure" => "pressure",
        "elevation" | "altitude" => "elevation",
        "loi" | "lossonignition" => return (Some("oxide"), Some("LOI")),
        "feot" | "feto" | "feototal" => return (Some("oxide"), Some("FeOT")),
        "fe2o3t" | "fet2o3" | "fe2o3total" => return (Some("oxide"), Some("Fe2O3T")),
        _ => {
            let aqueous = unit.and_then(units::lookup).is_some_and(|unit| {
                matches!(
                    unit.dimension,
                    "charge_concentration" | "molality" | "mass_per_volume"
                )
            });
            if let Some(oxide) = MAJOR_OXIDES
                .iter()
                .find(|oxide| oxide.eq_ignore_ascii_case(&simple))
            {
                return (Some("oxide"), Some(oxide));
            }
            if aqueous {
                let ions = [
                    "Ca", "Mg", "Na", "K", "Cl", "SO4", "HCO3", "CO3", "NO3", "F",
                ];
                let name = header.trim_end_matches(['+', '-', '−']);
                let ion = ions.into_iter().find(|ion| ion.eq_ignore_ascii_case(name));
                return (Some("ion"), ion);
            }
            if let Some(element) = ELEMENTS
                .split_whitespace()
                .find(|e| e.eq_ignore_ascii_case(&simple))
            {
                return (Some("element"), Some(element));
            }
            return (None, None);
        }
    };
    (Some(recognized), None)
}

fn is_comment(row: &[String]) -> bool {
    row.iter().all(|cell| cell.trim().is_empty())
        || row
            .first()
            .is_some_and(|cell| cell.trim_start().starts_with(['#', '!']) || cell.starts_with("//"))
}

fn is_footer(row: &[String]) -> bool {
    row.first().is_some_and(|cell| {
        let cell = cell.trim_start().to_ascii_lowercase();
        ["note:", "notes:", "footnote:", "footnotes:", "end of data"]
            .iter()
            .any(|prefix| cell.starts_with(prefix))
    })
}

fn is_units(row: &[String]) -> bool {
    let mut entries = row
        .iter()
        .map(|cell| cell.trim())
        .filter(|cell| !matches!(*cell, "" | "-" | "—" | "units" | "unit"))
        .peekable();
    entries.peek().is_some() && entries.all(|cell| units::lookup(cell).is_some())
}

fn numerical(raw: &str, decimal: char) -> Option<f64> {
    // Common Unicode decimal digit blocks in addition to the shared age parser.
    let normalized = if raw.is_ascii() {
        Cow::Borrowed(raw)
    } else {
        const BLOCKS: [u32; 16] = [
            0x09e6, 0x0a66, 0x0ae6, 0x0b66, 0x0be6, 0x0c66, 0x0ce6, 0x0d66, 0x0e50, 0x0ed0, 0x0f20,
            0x1040, 0x17e0, 0x1810, 0x1a80, 0x1a90,
        ];
        Cow::Owned(
            raw.chars()
                .map(|ch| {
                    let code = u32::from(ch);
                    BLOCKS
                        .iter()
                        .find(|&&start| (start..start + 10).contains(&code))
                        .map_or(ch, |&start| char::from(b'0' + (code - start) as u8))
                })
                .collect(),
        )
    };
    age_table::number(&normalized, decimal)
}

fn first_quantity(raw: &str) -> &str {
    let raw = raw.trim_start_matches(['<', '>', '≤', '≥', '=']);
    raw.split_once('±')
        .or_else(|| raw.split_once("+/-"))
        .map_or(raw, |(value, _)| value)
        .trim()
}

fn decimal_from_rows(rows: &[Vec<String>]) -> char {
    let mut comma = 0;
    let mut dot = 0;
    for raw in rows.iter().flatten().map(|raw| first_quantity(raw)) {
        match (numerical(raw, '.'), numerical(raw, ',')) {
            (Some(_), None) if raw.contains('.') => dot += 1,
            (None, Some(_)) if raw.contains(',') => comma += 1,
            _ => {}
        }
    }
    if comma > dot { ',' } else { '.' }
}

fn propose(table: &[Vec<String>]) -> Option<(usize, usize, Option<usize>)> {
    let mut best = None;
    for (index, row) in table.iter().take(100).enumerate() {
        let width = row.len();
        if width < 2 || is_comment(row) || is_footer(row) || is_units(row) {
            continue;
        }
        let names = row
            .iter()
            .filter(|cell| {
                cell.chars().any(char::is_alphabetic)
                    && numerical(cell, '.').is_none()
                    && numerical(cell, ',').is_none()
            })
            .count();
        if names < 2 {
            continue;
        }
        let known = row
            .iter()
            .filter(|cell| {
                let (name, unit) = split_unit(cell.trim());
                identify(name, unit).0.is_some()
            })
            .count();
        let units_row = table
            .get(index + 1)
            .filter(|row| row.len() == width && is_units(row))
            .map(|_| index + 1);
        let data_start = units_row.unwrap_or(index) + 1;
        let data: Vec<_> = table[data_start..]
            .iter()
            .take_while(|row| !is_footer(row))
            .filter(|row| !is_comment(row))
            .take(32)
            .collect();
        let stable = data.iter().filter(|row| row.len() == width).count();
        if stable == 0 || stable * 2 < data.len() {
            continue;
        }
        let with_values = data
            .iter()
            .filter(|row| {
                row.iter().any(|cell| {
                    let value = first_quantity(cell);
                    numerical(value, '.').is_some() || numerical(value, ',').is_some()
                })
            })
            .count();
        if known == 0 && with_values == 0 {
            continue;
        }
        let score = known * 16
            + names * 2
            + with_values * 3
            + stable * 2
            + usize::from(units_row.is_some()) * 10;
        if best.is_none_or(|(prior_score, _, _)| score > prior_score) {
            best = Some((score, index, units_row));
        }
    }
    best
}

pub(super) fn sniff(bytes: &[u8]) -> Result<Value, String> {
    sniff_table(bytes, None)
}

pub(super) fn sniff_erddap(bytes: &[u8], column_types: &[Value]) -> Result<Value, String> {
    sniff_table(bytes, Some(column_types))
}

fn sniff_table(bytes: &[u8], erddap_types: Option<&[Value]>) -> Result<Value, String> {
    let encoding = detect_encoding(bytes);
    let text = decode(bytes, encoding)?;
    if erddap_types.is_some() {
        let rows = parse_table(&text, "comma")?;
        return describe_table(bytes, encoding, "comma", rows, 0, Some(1), erddap_types);
    }
    let mut sample: String = text.split_inclusive('\n').take(132).collect();
    if sample.len() > 1_000_000 {
        let end = sample.floor_char_boundary(1_000_000);
        let end = sample[..end]
            .rfind('\n')
            .ok_or("No usable header in the first megabyte.")?;
        sample.truncate(end + 1);
    }
    let table = DELIMITERS.iter().map(|&(name, _)| name).chain(["fixed-width"])
        .filter_map(|name| {
            let table = parse_table(&sample, name).ok()?;
            let (score, header, unit_row) = propose(&table)?;
            Some((score, header, unit_row, name, table))
        })
        .max_by_key(|(score, header, _, _, _)| (*score, std::cmp::Reverse(*header)))
        .ok_or("Could not identify a table. Supply an explicit encoding, delimiter and mapping recipe.")?;
    let (_, header, unit_row, delimiter, rows) = table;
    describe_table(bytes, encoding, delimiter, rows, header, unit_row, None)
}

fn describe_table(
    bytes: &[u8],
    encoding: &str,
    delimiter: &str,
    rows: Vec<Vec<String>>,
    header: usize,
    unit_row: Option<usize>,
    erddap_types: Option<&[Value]>,
) -> Result<Value, String> {
    let start = unit_row.unwrap_or(header) + 1;
    let decimal = if erddap_types.is_some() {
        '.'
    } else {
        decimal_from_rows(&rows[start..])
    };
    let mut keys = HashSet::new();
    let columns = rows[header]
        .iter()
        .enumerate()
        .map(|(index, header)| {
            let (name, embedded_unit) = split_unit(header.trim());
            let separate = unit_row
                .and_then(|row| rows[row].get(index))
                .map(|unit| unit.trim())
                .filter(|unit| {
                    !unit.is_empty() && (erddap_types.is_some() || units::lookup(unit).is_some())
                });
            let unit = separate.or(embedded_unit);
            let (role, analyte) = identify(name, unit);
            let mut key = analyte
                .or(role)
                .map(str::to_owned)
                .unwrap_or_else(|| name.split_whitespace().collect::<Vec<_>>().join("_"));
            if key.is_empty() || key.len() > 200 || !keys.insert(key.clone()) {
                key = format!("column_{}", index + 1);
                while !keys.insert(key.clone()) {
                    key.push('_');
                }
            }
            let kind = match role.unwrap_or("") {
                "latitude" => "latitude",
                "longitude" => "longitude",
                "geometry" => "wkt",
                "sample_id" | "replicate_id" | "method" | "citation" | "crs" | "lithology" => {
                    "text"
                }
                "borehole_id" => "text",
                _ if erddap_types.is_some_and(|types| {
                    matches!(types[index].text(), Some("String" | "char"))
                }) =>
                {
                    "text"
                }
                _ if role.is_some()
                    || unit.is_some()
                    || rows[start..]
                        .iter()
                        .filter_map(|row| row.get(index))
                        .any(|cell| numerical(first_quantity(cell), decimal).is_some()) =>
                {
                    "number"
                }
                _ => "text",
            };
            Value::object([
                ("index", ((index + 1) as f64).into()),
                ("key", key.into()),
                ("kind", kind.into()),
                ("role", role.map_or(Value::Null, Value::from)),
                ("analyte", analyte.map_or(Value::Null, Value::from)),
                ("source_unit", unit.map_or(Value::Null, Value::from)),
            ])
        })
        .collect();
    let mut recipe = Value::object([
        ("format", RECIPE.into()),
        ("encoding", encoding.into()),
        ("delimiter", delimiter.into()),
        ("decimal", decimal.to_string().into()),
        ("header_row", ((header + 1) as f64).into()),
        (
            "units_row",
            unit_row.map_or(Value::Null, |row| ((row + 1) as f64).into()),
        ),
        ("first_data_row", ((start + 1) as f64).into()),
        ("columns", Value::Array(columns)),
    ]);
    if erddap_types.is_some()
        && let Value::Object(fields) = &mut recipe
    {
        fields.insert("last_data_row".into(), (rows.len() as f64).into());
    }
    Ok(Value::object([
        ("format", "palikoi-ingest-sniff/1".into()),
        ("algorithm", ALGORITHM.into()),
        ("source_sha256", sha256_hex(bytes).into()),
        ("recipe", recipe),
        ("preamble", table_value(&rows[..header])),
        (
            "sample_rows",
            table_value(&rows[start..rows.len().min(start + 20)]),
        ),
    ]))
}

fn table_value(rows: &[Vec<String>]) -> Value {
    Value::Array(
        rows.iter()
            .map(|row| Value::Array(row.iter().map(|cell| cell.as_str().into()).collect()))
            .collect(),
    )
}

fn optional_note<'a>(input: &'a Value, key: &str) -> Result<Option<&'a str>, String> {
    match input.get(key) {
        None | Some(Value::Null) => Ok(None),
        _ => label(input, key).map(Some),
    }
}

struct Column<'a> {
    index: usize,
    key: &'a str,
    kind: &'a str,
    source_unit: Option<&'a str>,
    basis: Option<&'a str>,
    decimal: char,
}

fn decimal(text: &str) -> Result<char, String> {
    match text {
        "." => Ok('.'),
        "," => Ok(','),
        _ => Err("Choose a decimal point or comma.".into()),
    }
}

fn missing(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "" | "-" | "—" | "–" | "na" | "n/a" | "null" | "missing"
    )
}

fn basis_name(basis: &str) -> Option<&'static str> {
    match basis.trim().to_lowercase().replace(' ', "").as_str() {
        "1σ" | "1sigma" | "1sd" => Some("1sigma"),
        "2σ" | "2sigma" | "2sd" => Some("2sigma"),
        "1se" | "se" => Some("standard-error"),
        "95%ci" | "95%confidence" => Some("95%-confidence"),
        "unreported" | "" => Some("unreported"),
        _ => None,
    }
}

impl Column<'_> {
    fn cell(&self, raw: &str) -> Value {
        let text = raw.trim();
        let unit = self.source_unit.and_then(units::lookup);
        let mut cell = vec![("raw", raw.into())];
        if let Some(label) = self.source_unit {
            cell.push(("source_unit", label.into()));
            cell.push(("unit", unit.map_or(Value::Null, |unit| unit.name.into())));
        }
        let status = if self.kind == "text" {
            if text.is_empty() {
                "missing"
            } else {
                cell.push(("value", text.into()));
                "observed"
            }
        } else if missing(text) {
            "missing"
        } else if self.kind == "wkt" {
            match formats::wkt(text) {
                Ok(geometry) => {
                    cell.push(("value", geometry));
                    "observed"
                }
                Err(_) => "invalid",
            }
        } else if matches!(self.kind, "latitude" | "longitude") {
            if let Some(value) = coords::angle(text, self.kind == "latitude", self.decimal) {
                cell.push(("value", value.into()));
                "observed"
            } else {
                "invalid"
            }
        } else {
            let absolute = |value| unit.map_or(Some(value), |unit| unit.value(value));
            let number = |value| numerical(value, self.decimal);
            let censor = text.strip_prefix(['<', '≤', '>', '≥']).map(|after| {
                (
                    if text.starts_with(['<', '≤']) {
                        "censored_below_lod"
                    } else {
                        "censored_above_limit"
                    },
                    Some(after.trim_start_matches('=').trim()),
                )
            });
            let censor = censor.or_else(|| {
                matches!(
                    text.to_ascii_lowercase().as_str(),
                    "bdl" | "nd" | "n.d." | "n.d" | "tr" | "trace" | "not detected"
                )
                .then_some(("censored_below_lod", None))
            });
            if let Some((status, limit)) = censor {
                if limit.is_none() {
                    cell.push(("detection_limit", Value::Null));
                    status
                } else if let Some((source, canonical)) = limit
                    .and_then(number)
                    .and_then(|source| absolute(source).map(|canonical| (source, canonical)))
                {
                    cell.push(("source_detection_limit", source.into()));
                    cell.push(("detection_limit", canonical.into()));
                    status
                } else {
                    "invalid"
                }
            } else if let Some((value, raw_uncertainty)) =
                text.split_once('±').or_else(|| text.split_once("+/-"))
            {
                let uncertainty = self.uncertainty(raw_uncertainty, unit);
                if let Some((source, canonical, uncertainty)) = number(value).and_then(|source| {
                    absolute(source)
                        .zip(uncertainty)
                        .map(|(canonical, uncertainty)| (source, canonical, uncertainty))
                }) {
                    cell.push(("source_value", source.into()));
                    cell.push(("value", canonical.into()));
                    cell.push(("uncertainty", uncertainty));
                    "observed"
                } else {
                    "invalid"
                }
            } else if let Some((source, canonical)) = number(text)
                .and_then(|source| absolute(source).map(|canonical| (source, canonical)))
            {
                cell.push(("source_value", source.into()));
                cell.push(("value", canonical.into()));
                "observed"
            } else {
                "invalid"
            }
        };
        cell.push(("status", status.into()));
        Value::object(cell)
    }

    fn uncertainty(&self, raw: &str, unit: Option<units::Unit>) -> Option<Value> {
        let raw = raw.trim();
        let mut marks = raw
            .char_indices()
            .rev()
            .filter_map(|(i, ch)| (ch.is_whitespace() || ch == '(').then_some(i));
        let (number, basis) = marks
            .find_map(|i| {
                let basis = raw[i..].trim().trim_matches(['(', ')']);
                if basis.is_empty() {
                    None
                } else {
                    basis_name(basis).map(|basis| (raw[..i].trim(), basis))
                }
            })
            .unwrap_or((raw, self.basis.unwrap_or("unreported")));
        let relative = number.ends_with('%');
        let source =
            numerical(number.trim_end_matches('%'), self.decimal).filter(|value| *value >= 0.0)?;
        let canonical = if relative {
            source
        } else {
            unit.map_or(Some(source), |unit| unit.interval(source))?
        };
        Some(Value::object([
            ("value", canonical.into()),
            ("source_value", source.into()),
            ("basis", basis.into()),
            (
                "unit",
                if relative {
                    "%".into()
                } else {
                    unit.map_or(Value::Null, |unit| unit.name.into())
                },
            ),
            ("relative", Value::Bool(relative)),
        ]))
    }
}

pub(super) fn map(bytes: &[u8], recipe: &Value, preview: Option<usize>) -> Result<Value, String> {
    map_table(bytes, recipe, preview, false)
}

pub(super) fn map_erddap(
    bytes: &[u8],
    recipe: &Value,
    preview: Option<usize>,
) -> Result<Value, String> {
    map_table(bytes, recipe, preview, true)
}

fn map_table(
    bytes: &[u8],
    recipe: &Value,
    preview: Option<usize>,
    literal_rows: bool,
) -> Result<Value, String> {
    fields(
        recipe,
        "mapping recipe",
        &[
            "format",
            "encoding",
            "delimiter",
            "decimal",
            "header_row",
            "units_row",
            "first_data_row",
            "last_data_row",
            "columns",
            "source",
            "citation",
            "license",
            "method",
            "crs",
            "region_bounds",
        ],
    )?;
    if label(recipe, "format")? != RECIPE {
        return Err(format!("Use a {RECIPE} mapping."));
    }
    let encoding = label(recipe, "encoding")?;
    let input = decode(bytes, encoding)?;
    let rows = parse_table(&input, label(recipe, "delimiter")?)?;
    let until = |name| count(recipe, name, 1, rows.len()).map(|row| row - 1);
    let optional_row = |key| match recipe.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(_) => until(key).map(Some),
    };
    let header = until("header_row")?;
    let start = until("first_data_row")?;
    let unit_row = optional_row("units_row")?;
    let end = optional_row("last_data_row")?;
    if header >= start
        || unit_row.is_some_and(|row| row <= header || row >= start)
        || end.is_some_and(|row| row < start)
    {
        return Err("Use an ordered header, optional units row and data range.".into());
    }
    let convention = decimal(label(recipe, "decimal")?)?;
    let mut columns = Vec::new();
    let mut used = HashSet::new();
    let width = rows[header].len();
    let specs = list(field(recipe, "columns")?, "mapped columns", 1, MAX_COLUMNS)?;
    for spec in specs {
        fields(
            spec,
            "column mapping",
            &[
                "index",
                "key",
                "kind",
                "role",
                "analyte",
                "source_unit",
                "uncertainty_basis",
                "decimal",
            ],
        )?;
        let index = count(spec, "index", 1, width)? - 1;
        let key = label(spec, "key")?;
        if !used.insert(key) {
            return Err(format!("Column key {key} is used more than once."));
        }
        let kind = label(spec, "kind")?;
        if !matches!(kind, "text" | "number" | "latitude" | "longitude" | "wkt") {
            return Err(format!("Unknown column kind {kind}."));
        }
        let basis = optional_note(spec, "uncertainty_basis")?
            .map(|raw| basis_name(raw).ok_or("Unknown uncertainty basis."))
            .transpose()?;
        let decimal = optional_note(spec, "decimal")?
            .map(decimal)
            .transpose()?
            .unwrap_or(convention);
        columns.push(Column {
            index,
            key,
            kind,
            source_unit: optional_note(spec, "source_unit")?,
            basis,
            decimal,
        });
    }
    let end = end.map_or_else(
        || {
            rows[start..]
                .iter()
                .position(|row| !literal_rows && is_footer(row))
                .map_or(rows.len(), |index| start + index)
        },
        |row| row + 1,
    );
    let mut count_rows = 0;
    let mut budget = 0;
    let mut records = Vec::new();
    for (index, row) in rows[start..end].iter().enumerate() {
        if !literal_rows && is_comment(row) {
            continue;
        }
        count_rows += 1;
        if preview.is_some_and(|limit| records.len() >= limit) {
            continue;
        }
        let fields = columns.iter().map(|column| {
            let raw = row.get(column.index).map_or("", String::as_str);
            (column.key, column.cell(raw))
        });
        let record = Value::object([
            ("source_row", ((start + index + 1) as f64).into()),
            (
                "source_raw",
                Value::Array(row.iter().map(|raw| raw.as_str().into()).collect()),
            ),
            ("ragged", Value::Bool(row.len() != width)),
            ("cells", Value::object(fields)),
        ]);
        budget += record.encode().len();
        if budget > 120 * 1024 * 1024 {
            return Err("Split the source into smaller tables before creating a pack.".into());
        }
        records.push(record);
    }
    if count_rows == 0 {
        return Err("The recipe selects no data records.".into());
    }
    let mut provenance = ["source", "citation", "license", "method", "crs"]
        .into_iter()
        .map(|key| {
            Ok((
                key,
                optional_note(recipe, key)?.map_or(Value::Null, Value::from),
            ))
        })
        .collect::<Result<Vec<_>, String>>()?;
    if let Some(bounds) = recipe.get("region_bounds") {
        provenance.push(("region_bounds", bounds.clone()));
    }
    Ok(Value::object([
        ("format", "palikoi-normalized-table/1".into()),
        ("algorithm", ALGORITHM.into()),
        ("source_sha256", sha256_hex(bytes).into()),
        (
            "recipe_sha256",
            sha256_hex(recipe.encode().as_bytes()).into(),
        ),
        ("provenance", Value::object(provenance)),
        ("columns", Value::Array(specs.to_vec())),
        ("header", table_value(&rows[header..header + 1])),
        ("preamble", table_value(&rows[..header])),
        ("footer", table_value(&rows[end..])),
        ("total_records", (count_rows as f64).into()),
        ("preview", Value::Bool(preview.is_some())),
        ("records", Value::Array(records)),
    ]))
}

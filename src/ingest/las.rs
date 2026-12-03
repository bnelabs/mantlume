//! Well-log records preserve original depth units and null sentinel tokens.

use super::{coords, formats, units};
use crate::json::Value;
use std::collections::BTreeMap;

pub(super) const FORMAT: &str = "palikoi-las-log/1";
type Position = (f64, f64);

struct Header<'a> {
    mnemonic: &'a str,
    unit: &'a str,
    value: &'a str,
    description: &'a str,
    line: usize,
}

impl Header<'_> {
    fn record(&self) -> Value {
        Value::object([
            ("mnemonic", self.mnemonic.into()),
            ("source_unit", self.unit.into()),
            ("value", self.value.into()),
            ("description", self.description.into()),
            ("source_line", (self.line as f64).into()),
        ])
    }
}

fn read_header(text: &str, line: usize) -> Result<Header<'_>, String> {
    let (data, description) = text.split_once(':').unwrap_or((text, ""));
    let (mnemonic, rest) = data
        .split_once('.')
        .ok_or_else(|| format!("Missing LAS mnemonic separator on line {line}."))?;
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let (unit, value) = rest.split_at(end);
    Ok(Header {
        mnemonic: mnemonic.trim(),
        unit,
        value: value.trim(),
        description: description.trim(),
        line,
    })
}

pub(super) fn read(input: &str) -> Result<(Value, Option<Position>), String> {
    let mut sections = BTreeMap::<&str, Vec<(usize, &str)>>::new();
    let mut section = "";
    for (index, text) in input.lines().enumerate() {
        let text = text.trim();
        if text.is_empty() || text.starts_with('#') {
            continue;
        }
        if let Some(header) = text.strip_prefix('~') {
            let name = header
                .split(['|', ':'])
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            section = match name.as_str() {
                "v" | "version" => "version",
                "w" | "well" => "well",
                "c" | "curve" | "log_definition" => "curve",
                "a" | "ascii" | "log_data" => "ascii",
                _ => "",
            };
            if !section.is_empty() && sections.insert(section, Vec::new()).is_some() {
                return Err(format!(
                    "Repeated LAS {section} sections require separate log exports."
                ));
            }
        } else if let Some(entries) = sections.get_mut(section) {
            entries.push((index + 1, text));
        }
    }
    let headers = |key| {
        sections
            .get(key)
            .ok_or_else(|| format!("Missing LAS {key} section."))?
            .iter()
            .map(|&(line, text)| read_header(text, line))
            .collect::<Result<Vec<_>, _>>()
    };
    let version = headers("version")?;
    let well = headers("well")?;
    let curves = headers("curve")?;
    let value = |headers: &[Header<'_>], key: &str| {
        headers
            .iter()
            .position(|header| key.eq_ignore_ascii_case(header.mnemonic))
    };
    let get = |items: &[Header<'_>], key| {
        value(items, key).ok_or_else(|| format!("Missing LAS {key} field."))
    };
    let edition = version[get(&version, "VERS")?].value;
    if !matches!(edition, "2" | "2.0" | "3" | "3.0") {
        return Err("Use LAS version 2.0 or 3.0.".into());
    }
    let wrap = version[get(&version, "WRAP")?].value;
    if !wrap.eq_ignore_ascii_case("YES") && !wrap.eq_ignore_ascii_case("NO") {
        return Err("LAS WRAP must be YES or NO.".into());
    }
    let delimiter = value(&version, "DLM").map_or("SPACE", |index| version[index].value);
    let delimiter = match delimiter.to_ascii_uppercase().as_str() {
        "SPACE" => None,
        "COMMA" => Some(','),
        "TAB" => Some('\t'),
        _ => return Err("Unsupported LAS delimiter.".into()),
    };
    let null = well[get(&well, "NULL")?]
        .value
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
        .ok_or("A LAS null sentinel must be a finite number.")?;
    let elevation = |key| value(&well, key).map(|index| well[index].value);
    let latitude = elevation("LATI").or_else(|| elevation("LAT"));
    let longitude = elevation("LONG").or_else(|| elevation("LON"));
    let location = match (latitude, longitude) {
        (None, None) => None,
        (Some(lat), Some(lon)) => Some(formats::position(
            coords::angle(lon, false, '.').ok_or("Invalid LAS collar longitude.")?,
            coords::angle(lat, true, '.').ok_or("Invalid LAS collar latitude.")?,
        )?),
        _ => return Err("A georeferenced LAS collar needs both latitude and longitude.".into()),
    };
    let data = sections.get("ascii").ok_or("Missing LAS ASCII data.")?;
    if curves.is_empty() || curves.len() > 256 || data.is_empty() {
        return Err("LAS needs 1–256 curve definitions and at least one data record.".into());
    }
    let width = curves.len();
    let mut rows = Vec::new();
    let mut carry = Vec::new();
    let mut source_line = data[0].0;
    let wrapped = wrap.eq_ignore_ascii_case("YES");
    for &(line, raw) in data {
        let cells: Vec<_> = if let Some(delimiter) = delimiter {
            raw.split(delimiter).map(str::trim).collect()
        } else {
            raw.split_whitespace().collect()
        };
        if !wrapped && cells.len() != width {
            return Err(format!(
                "LAS line {line} has {} values for {width} curves.",
                cells.len()
            ));
        }
        for text in cells {
            if carry.is_empty() {
                source_line = line;
            }
            carry.push(text);
            if carry.len() == width {
                rows.push(sample(&carry, &curves, null, source_line)?);
                carry.clear();
            }
        }
    }
    if !carry.is_empty() {
        return Err("LAS ends with an incomplete wrapped record.".into());
    }
    Ok((
        Value::object([
            ("format", FORMAT.into()),
            ("las_version", edition.into()),
            ("null_sentinel", null.into()),
            (
                "well",
                Value::Array(well.iter().map(Header::record).collect()),
            ),
            (
                "curves",
                Value::Array(curves.iter().map(Header::record).collect()),
            ),
            ("records", Value::Array(rows)),
            ("index_field", curves[0].mnemonic.into()),
            ("index_unit_as_reported", curves[0].unit.into()),
        ]),
        location,
    ))
}

fn sample(raw: &[&str], curves: &[Header<'_>], null: f64, line: usize) -> Result<Value, String> {
    let mut cells = Vec::new();
    for (index, (text, curve)) in raw.iter().zip(curves).enumerate() {
        let value = text
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite())
            .ok_or_else(|| format!("Invalid {} quantity at LAS line {line}.", curve.mnemonic))?;
        if index == 0 && value == null {
            return Err(format!("LAS index is null at line {line}."));
        }
        let unit = units::lookup(curve.unit);
        let canonical = unit
            .map_or(Some(value), |unit| unit.value(value))
            .ok_or_else(|| format!("LAS quantity is outside numeric range at line {line}."))?;
        cells.push(Value::object([
            ("raw", (*text).into()),
            ("source_unit", curve.unit.into()),
            ("unit", unit.map_or(Value::Null, |unit| unit.name.into())),
            (
                "status",
                if value == null {
                    "missing".into()
                } else {
                    "observed".into()
                },
            ),
            (
                "value",
                if value == null {
                    Value::Null
                } else {
                    canonical.into()
                },
            ),
        ]));
    }
    Ok(Value::object([
        ("source_line", (line as f64).into()),
        ("values", Value::Array(cells)),
    ]))
}

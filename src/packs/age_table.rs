//! Exchange tables become ordinary offline point layers with row provenance.

use super::{Pack, geochronology, point_import::PointFile, read_at_most, valid_coordinate};
use crate::data::delimited_rows;
use crate::json::Value;
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

const REQUIRED: &[&str] = &[
    "sample_id",
    "latitude",
    "longitude",
    "age",
    "age_unit",
    "method",
    "material",
    "citation",
    "citation_url",
];

pub(crate) const FORMATS: &[(&str, &str)] = &[
    ("csv-dot", "Comma separated · decimal point"),
    ("semicolon-comma", "Semicolon separated · decimal comma"),
    ("tsv-dot", "Tab separated · decimal point"),
    ("tsv-comma", "Tab separated · decimal comma"),
    ("csv-comma", "Comma separated · quoted decimal commas"),
    ("semicolon-dot", "Semicolon separated · decimal point"),
];

pub(crate) fn number(text: &str, decimal: char) -> Option<f64> {
    let text = text
        .trim()
        .chars()
        .map(|c| match c {
            '\u{00a0}' | '\u{2009}' | '\u{202f}' | '\u{066c}' => ' ',
            '\u{066b}' => decimal,
            '−' | '－' => '-',
            '＋' => '+',
            '’' | 'ʼ' => '\'',
            '٠'..='٩' => (b'0' + (c as u32 - '٠' as u32) as u8) as char,
            '۰'..='۹' => (b'0' + (c as u32 - '۰' as u32) as u8) as char,
            '०'..='९' => (b'0' + (c as u32 - '०' as u32) as u8) as char,
            '０'..='９' => (b'0' + (c as u32 - '０' as u32) as u8) as char,
            c => c,
        })
        .collect::<String>();
    let (base, exponent) = text.split_once(['e', 'E']).unwrap_or((&text, ""));
    let (integer, fraction) = base.split_once(decimal).unwrap_or((base, ""));
    let (sign, digits) = if integer.starts_with(['+', '-']) {
        integer.split_at(1)
    } else {
        ("", integer)
    };
    let separator = if digits.contains(' ') {
        ' '
    } else if digits.contains('\'') {
        '\''
    } else if decimal == '.' {
        ','
    } else {
        '.'
    };
    let groups = digits.split(separator).collect::<Vec<_>>();
    if let [first, middle @ .., last] = groups.as_slice() {
        let western = (1..=3).contains(&first.len()) && middle.iter().all(|group| group.len() == 3);
        let indian = !middle.is_empty()
            && (1..=2).contains(&first.len())
            && middle.iter().all(|group| group.len() == 2);
        if last.len() != 3 || !(western || indian) {
            return None;
        }
    }
    let plain = groups.concat();
    if !plain.bytes().all(|c| c.is_ascii_digit())
        || !fraction.bytes().all(|c| c.is_ascii_digit())
        || (plain.is_empty() && fraction.is_empty())
        || (!exponent.is_empty() && exponent.parse::<i32>().is_err())
        || (exponent.is_empty() && text.ends_with(['e', 'E']))
    {
        return None;
    }
    let exponent = if exponent.is_empty() { "0" } else { exponent };
    let value = format!("{sign}{plain}.{fraction}e{exponent}")
        .parse::<f64>()
        .ok()?;
    value.is_finite().then_some(value)
}

fn record(
    headers: &[String],
    row: Vec<String>,
    decimal: char,
) -> Result<(f64, f64, Value), String> {
    if headers.len() != row.len() {
        return Err(format!(
            "Expected {} fields, found {}.",
            headers.len(),
            row.len()
        ));
    }
    let input = headers.iter().cloned().zip(row).collect::<BTreeMap<_, _>>();
    let get = |field: &str| input.get(field).map_or("", |s| s.trim());
    for field in REQUIRED {
        if get(field).is_empty() {
            return Err(format!("Supply {field}."));
        }
    }
    let numeric = |field| {
        number(get(field), decimal)
            .ok_or_else(|| format!("Invalid number in {field} for decimal '{decimal}'."))
    };
    let (lat, lon) = (numeric("latitude")?, numeric("longitude")?);
    if !valid_coordinate(lat, lon) {
        return Err("Use WGS84 latitude ±90° and east longitude ±180°.".into());
    }
    let age_scale = match get("age_unit") {
        "yr" => 1e-6,
        "ka" => 1e-3,
        "Ma" => 1.0,
        "Ga" => 1e3,
        _ => return Err("Use yr, ka, Ma, or Ga in age_unit.".into()),
    };
    let age = numeric("age")? * age_scale;
    let oldest = crate::timescale::chart().oldest_ma;
    if !(0.0..=oldest).contains(&age) {
        return Err(format!(
            "Age must be within the Earth timescale (0–{oldest} Ma)."
        ));
    }
    let citation_url = get("citation_url");
    if !citation_url.starts_with("https://") || citation_url.chars().any(char::is_whitespace) {
        return Err("Use an HTTPS citation URL, such as https://doi.org/….".into());
    }
    let mut original = BTreeMap::from([
        ("sample_id".into(), get("sample_id").into()),
        ("method".into(), get("method").into()),
        ("material".into(), get("material").into()),
        ("citation".into(), get("citation").into()),
        ("citation_url".into(), citation_url.into()),
        ("age_ma".into(), age.into()),
    ]);
    match (get("uncertainty"), get("uncertainty_basis")) {
        ("", "") => {}
        ("", _) | (_, "") => {
            return Err("Supply uncertainty and uncertainty_basis together.".into());
        }
        (_, basis) => {
            let error = numeric("uncertainty")? * age_scale;
            let multiplier = match basis {
                "1sigma" => 2.0,
                "2sigma" => 1.0,
                "reported" => 0.0,
                _ => return Err("Use 1sigma, 2sigma, or reported for uncertainty_basis.".into()),
            };
            if !(0.0..=oldest).contains(&error) || !(0.0..=oldest).contains(&(error * multiplier)) {
                return Err("Uncertainty is outside the supported range.".into());
            }
            original.insert("reported_uncertainty_ma".into(), error.into());
            if multiplier > 0.0 {
                original.insert("uncertainty_2sigma_ma".into(), (error * multiplier).into());
            }
        }
    }
    match (get("elevation"), get("elevation_unit")) {
        ("", "") => {}
        ("", _) => return Err("Supply elevation with elevation_unit.".into()),
        (_, unit) => {
            let scale = match unit {
                "m" => 1.0,
                "km" => 1000.0,
                "ft" => 0.3048,
                "us-ft" => 1200.0 / 3937.0,
                _ => return Err("Use m, km, ft, or us-ft in elevation_unit.".into()),
            };
            let elevation = numeric("elevation")? * scale;
            if !elevation.is_finite() {
                return Err("Elevation exceeds the supported range.".into());
            }
            original.insert("elevation_m".into(), elevation.into());
        }
    }
    let sample_id = get("sample_id").to_owned();
    original.insert(
        "source_fields".into(),
        Value::Object(
            input
                .into_iter()
                .map(|(key, text)| (key, text.into()))
                .collect(),
        ),
    );
    let attributes = Value::object([
        ("label", sample_id.as_str().into()),
        ("code", sample_id.as_str().into()),
        ("original", Value::Object(original)),
    ]);
    Ok((lat, lon, attributes))
}

pub(crate) fn import(
    source: &Path,
    destination: &Path,
    id: &str,
    format: &str,
) -> Result<Pack, String> {
    if !FORMATS.iter().any(|(name, _)| *name == format) {
        return Err(
            "Use csv-dot, csv-comma, semicolon-dot, semicolon-comma, tsv-dot, or tsv-comma.".into(),
        );
    }
    super::id(&Value::object([("id", id.into())]), "id")?;
    let delimiter = if format.starts_with("csv") {
        ','
    } else if format.starts_with("tsv") {
        '\t'
    } else {
        ';'
    };
    let decimal = if format.ends_with("comma") { ',' } else { '.' };
    let input = read_at_most(source, 16 * super::MIB)?;
    let text = std::str::from_utf8(&input).map_err(|_| "Use a UTF-8 age table.")?;
    let mut rows = delimited_rows(text.trim_start_matches('\u{feff}'), delimiter)?.into_iter();
    let headers = rows.next().ok_or("The age table needs a header.")?;
    let headers = headers
        .into_iter()
        .map(|name| name.trim().to_string())
        .collect::<Vec<_>>();
    let names = headers.iter().map(String::as_str).collect::<HashSet<_>>();
    if names.len() != headers.len() || names.contains("") {
        return Err("Give each column a unique, nonempty name.".into());
    }
    for field in REQUIRED {
        if !names.contains(field) {
            return Err(format!(
                "Missing {field} column. Check the selected separator."
            ));
        }
    }
    let mut points = PointFile::new();
    let mut count = 0_u32;
    let mut first_archive = None;
    for (index, row) in rows.enumerate() {
        if row.iter().all(|s| s.trim().is_empty()) {
            continue;
        }
        count += 1;
        if count > 20_000 {
            return Err("Use a table with at most 20,000 dated records.".into());
        }
        let (lat, lon, attributes) = record(&headers, row, decimal)
            .map_err(|error| format!("Record {}: {error}", index + 2))?;
        if count == 1 {
            first_archive = attributes
                .get("original")
                .and_then(|v| v.get("source_fields"))
                .and_then(|v| v.get("archive_url"))
                .and_then(Value::text)
                .filter(|url| url.starts_with("https://") && !url.chars().any(char::is_whitespace))
                .map(str::to_owned);
        }
        points.push(lat, lon, &attributes);
    }
    if count == 0 {
        return Err("The age table contains no dated records.".into());
    }
    let title = source.file_stem().and_then(|s| s.to_str()).unwrap_or(id);
    let digest = super::sha256::hex(&input);
    let layer = Value::object([
        ("id", "dated-specimens".into()),
        ("title", title.into()),
        ("file", "dated-specimens.mlv".into()),
        ("kind", "points".into()),
        ("record_schema", geochronology::EXCHANGE_FORMAT.into()),
        ("source", "Imported age table · citations stored with each observation".into()),
        ("source_url", first_archive.unwrap_or_else(|| "https://github.com/bnelabs/telludeck".to_owned()).into()),
        ("source_product", format!("{format} · SHA-256 {digest}").into()),
        ("source_crs", "WGS84 longitude/latitude (EPSG:4326)".into()),
        ("license", "See the original archive and the citations in each row.".into()),
        ("coverage", format!("{count} records at the supplied locations").into()),
        ("scale", "Dated specimens · Ma and m".into()),
        ("description", "Original numbers, units and all table columns remain with each record. Interpret each date using its material, method and citation.".into()),
        ("default_enabled", Value::Bool(true)),
    ]);
    points.save(destination, id, title, layer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_conventions_validate_grouping_and_decimal_marks() {
        assert_eq!(number("−1.234,5e-1", ','), Some(-123.45));
        assert_eq!(number("1\u{202f}000,25", ','), Some(1000.25));
        assert_eq!(number("1,000.25", '.'), Some(1000.25));
        assert_eq!(number("1,000", ','), Some(1.0));
        assert_eq!(number("1,7", '.'), None);
        assert_eq!(number("1.2,7", ','), None);
        assert_eq!(number("4e", '.'), None);
        assert_eq!(number("1e10000", '.'), None);
        assert_eq!(number(".5", '.'), Some(0.5));
        assert_eq!(number("١٬٢٣٤٫٥", ','), Some(1234.5));
        assert_eq!(number("−۱۲٫۵", '.'), Some(-12.5));
        assert_eq!(number("१२,३४,५६७.५", '.'), Some(1234567.5));
        assert_eq!(number("１’０００,２５", ','), Some(1000.25));
        assert_eq!(number("1,2,345", '.'), None);
    }
}

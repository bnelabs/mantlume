//! Replayable projection of the NOAA ERDDAP column-oriented table envelope.

use super::{SOURCE_LIMIT, tabular};
use crate::{
    experiment::{field, list},
    json::{self, Value},
    packs::sha256_hex,
};

pub(super) const PROJECTION: &str = "erddap-json-to-delimited-table/v1";

pub(super) fn recognizes(bytes: &[u8]) -> bool {
    if let Ok(text) = std::str::from_utf8(bytes)
        && text
            .trim_start_matches('\u{feff}')
            .trim_start()
            .starts_with('{')
    {
        return json::parse(text.trim_start_matches('\u{feff}'))
            .ok()
            .and_then(|root| {
                root.get("table")
                    .and_then(|table| table.get("columnNames"))
                    .cloned()
            })
            .is_some();
    }
    false
}

fn field_text(value: &Value) -> Result<String, String> {
    match value {
        Value::Null => Ok(String::new()),
        Value::Text(text) => Ok(text.clone()),
        Value::Number(_) | Value::ExactInteger(_) | Value::Bool(_) => Ok(value.encode()),
        _ => Err("ERDDAP table cells require scalar JSON values.".into()),
    }
}

fn row(out: &mut String, values: &[Value]) -> Result<(), String> {
    for (index, value) in values.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        let text = field_text(value)?;
        out.push('"');
        for ch in text.chars() {
            if ch == '"' {
                out.push('"');
            }
            out.push(ch);
        }
        out.push('"');
    }
    out.push('\n');
    if out.len() as u64 > SOURCE_LIMIT {
        return Err("Request a smaller ERDDAP subset for mapping.".into());
    }
    Ok(())
}

pub(super) fn project(source: &[u8]) -> Result<(Vec<u8>, Vec<Value>), String> {
    let document = json::parse(
        std::str::from_utf8(source)
            .map_err(|e| e.to_string())?
            .trim_start_matches('\u{feff}'),
    )?;
    let table = field(&document, "table")?;
    let names = list(field(table, "columnNames")?, "ERDDAP columnNames", 1, 256)?;
    let size = names.len();
    let types = list(
        field(table, "columnTypes")?,
        "ERDDAP columnTypes",
        size,
        size,
    )?;
    let units = list(
        field(table, "columnUnits")?,
        "ERDDAP columnUnits",
        size,
        size,
    )?;
    let rows = list(field(table, "rows")?, "ERDDAP rows", 1, 100_000)?;
    if names
        .iter()
        .chain(types)
        .any(|value| value.text().is_none())
        || units
            .iter()
            .any(|value| value.text().is_none() && *value != Value::Null)
    {
        return Err("ERDDAP table column metadata must contain labels and optional units.".into());
    }
    let mut csv = String::new();
    row(&mut csv, names)?;
    row(&mut csv, units)?;
    for record in rows {
        row(&mut csv, list(record, "ERDDAP cells", size, size)?)?;
    }
    Ok((csv.into_bytes(), types.to_vec()))
}

pub(super) fn sniff(bytes: &[u8]) -> Result<Value, String> {
    let (csv, types) = project(bytes)?;
    let mut preview = tabular::sniff_erddap(&csv, &types)?;
    if let Value::Object(fields) = &mut preview {
        fields.insert("source_sha256".into(), sha256_hex(bytes).into());
        fields.insert(
            "source_projection".into(),
            Value::object([
                ("algorithm", PROJECTION.into()),
                ("csv_sha256", sha256_hex(&csv).into()),
            ]),
        );
    }
    Ok(preview)
}

use std::fs::File;
use std::io::Read;
use std::path::Path;

use craft_xlsx::{Cell, CellValue, Limits, MAX_ROWS, Package, SheetKind, StringItem};
use serde_json::{Value, json};

use crate::{CRAFT_REVISION, Result, digest};

const MAX_FILE_BYTES: u64 = 40_000_000;
const MAX_SELECTED_ROWS: u32 = 4096;
const MAX_SELECTED_CELLS: usize = 100_000;

fn source_cell(cell: &Cell, strings: &[StringItem]) -> Value {
    let (kind, value) = match &cell.value {
        CellValue::Empty => ("empty", Value::Null),
        CellValue::Number(value) if value.is_finite() => ("number", json!(value)),
        CellValue::Number(_) => ("invalid", Value::Null),
        CellValue::Shared(index) => strings.get(*index as usize).map_or_else(
            || ("unresolved_shared_string", json!(index)),
            |text| ("text", json!(text.text.as_ref())),
        ),
        CellValue::Text(text) => ("text", json!(text.as_ref())),
        CellValue::Inline(text) => ("text", json!(text.text.as_ref())),
        CellValue::Bool(value) => ("boolean", json!(value)),
        CellValue::Error(value) => ("error", json!(value.as_str())),
        CellValue::Date(value) => ("date", json!(value)),
        CellValue::Invalid(value) => ("invalid", json!(value)),
    };
    json!({
        "cell": cell.at.to_string(),
        "kind": kind,
        "value": value,
        "style_index": cell.style,
        "formula": cell.formula.as_ref().map(|formula| json!({
            "text": formula.text,
            "attributes": formula.attrs,
        })),
    })
}

pub fn extract(path: &Path, sheet: &str, first: u32, last: u32) -> Result<Value> {
    if first == 0 || last < first || last > MAX_ROWS || last - first >= MAX_SELECTED_ROWS {
        return Err("Choose up to 4096 consecutive one-based worksheet rows.".into());
    }
    if !path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("xlsx"))
    {
        return Err("Choose an .xlsx workbook.".into());
    }
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err("Choose an .xlsx workbook of at most 40 MB.".into());
    }
    let mut package = Package::open(&bytes, &Limits::default())?;
    if package.is_binary() {
        return Err("Choose an XML-format .xlsx workbook.".into());
    }
    let workbook = package.workbook()?;
    let mut matching = workbook
        .sheets
        .iter()
        .filter(|entry| entry.name == sheet && entry.kind == SheetKind::Worksheet);
    let entry = matching
        .next()
        .ok_or_else(|| format!("The workbook has no worksheet named {sheet:?}."))?;
    if matching.next().is_some() {
        return Err(format!("More than one worksheet is named {sheet:?}.").into());
    }
    let strings = package.shared_strings()?;
    let mut rows = Vec::new();
    let mut cell_count = 0;
    package.sheet(entry, |row| {
        let number = row.index + 1;
        if (first..=last).contains(&number) {
            cell_count += row.cells.len();
            if cell_count > MAX_SELECTED_CELLS {
                return Err(craft_xlsx::Error::TooLarge(
                    "choose fewer rows for this workbook".into(),
                ));
            }
            let cells: Vec<_> = row
                .cells
                .iter()
                .map(|cell| source_cell(cell, &strings))
                .collect();
            rows.push(json!({"row": number, "hidden": row.hidden, "cells": cells}));
        }
        Ok(())
    })?;

    Ok(json!({
        "format": "palikoi-workbook-extract/1",
        "craft_libs_revision": CRAFT_REVISION,
        "source_sha256": digest(&bytes),
        "sheet": {"name": entry.name, "id": entry.sheet_id, "date_1904": workbook.date_1904},
        "first_row": first,
        "last_row": last,
        "rows": rows,
        "reader_warnings": package.warnings(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use craft_xlsx::{CellFormula, CellRef};

    #[test]
    fn export_preserves_cached_values_and_keeps_formulas_separate() {
        let result = source_cell(
            &Cell {
                at: CellRef::parse("BO5031").unwrap(),
                style: 4,
                value: CellValue::Number(36.3),
                formula: Some(CellFormula {
                    text: "A1/10".into(),
                    ..CellFormula::default()
                }),
                ..Cell::default()
            },
            &[],
        );
        assert_eq!(
            result,
            json!({
                "cell": "BO5031", "kind": "number", "value": 36.3, "style_index": 4,
                "formula": {"text":"A1/10", "attributes":[]},
            }),
        );
        let unresolved = source_cell(
            &Cell {
                value: CellValue::Shared(7),
                ..Cell::default()
            },
            &[],
        );
        assert_eq!(unresolved["kind"], "unresolved_shared_string");
        assert_eq!(unresolved["value"], 7);
        assert!(unresolved["formula"].is_null());
    }
}

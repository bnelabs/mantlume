use crate::{Result, digest, receipt, source, workbook_cells::source_cell};
use craft_xlsx::{Limits, MAX_ROWS, Package, SheetKind};
use serde_json::{Value, json};
use std::path::Path;

pub(super) fn extract(path: &Path, first: u32, last: u32, names: &[String]) -> Result<Value> {
    if first == 0 || last < first || last > MAX_ROWS || last - first >= 4096 {
        return Err("Select up to 4096 consecutive one-based worksheet rows.".into());
    }
    let bytes = source(path)?;
    let mut package = Package::open(&bytes, &Limits::default())?;
    if package.is_binary() {
        return Err("Choose an OOXML .xlsx workbook.".into());
    }
    let sheets = package.workbook()?;
    for name in names {
        if !sheets
            .sheets
            .iter()
            .any(|sheet| sheet.name == *name && sheet.kind == SheetKind::Worksheet)
        {
            return Err(format!("No worksheet is named {name}.").into());
        }
    }
    let strings = package.shared_strings()?;
    let mut selected = Vec::new();
    let mut total = 0;
    for sheet in sheets.sheets.iter().filter(|sheet| {
        sheet.kind == SheetKind::Worksheet && (names.is_empty() || names.contains(&sheet.name))
    }) {
        let mut rows = Vec::new();
        let detail = package.sheet(sheet, |row| {
            let number = row.index + 1;
            if (first..=last).contains(&number) {
                total += row.cells.len();
                if total > 100_000 {
                    return Err(craft_xlsx::Error::TooLarge(
                        "Select fewer workbook cells.".into(),
                    ));
                }
                let cells: Vec<_> = row
                    .cells
                    .iter()
                    .map(|cell| source_cell(cell, &strings))
                    .collect();
                rows.push(json!({"row":number, "hidden":row.hidden, "cells":cells}));
            }
            Ok(())
        })?;
        if let Some(reason) = detail.damaged {
            return Err(format!("Incomplete worksheet {}. {reason}", sheet.name).into());
        }
        let merged_ranges = detail
            .merges
            .iter()
            .map(|range| range.a1())
            .collect::<Vec<_>>();
        selected.push(json!({
            "name":sheet.name, "id":sheet.sheet_id,
            "rows":rows, "merged_ranges":merged_ranges,
            "dropped_rows":detail.dropped, "dropped_cells":detail.dropped_cells,
        }));
    }
    if selected.is_empty() {
        return Err("The workbook has no selected worksheets.".into());
    }
    receipt(
        "craft-xlsx-workbook/1",
        &digest(&bytes),
        json!({
            "craft_libs_revision":"58cc5b81edbfaaea017e72936f219cb3be603657",
            "date_1904":sheets.date_1904, "first_row":first, "last_row":last,
            "worksheets":selected, "reader_warnings":package.warnings(),
        }),
    )
}

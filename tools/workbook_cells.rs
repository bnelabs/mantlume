use craft_xlsx::{Cell, CellValue, StringItem};
use serde_json::{Value, json};

pub(crate) fn source_cell(cell: &Cell, strings: &[StringItem]) -> Value {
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

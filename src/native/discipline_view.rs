use super::scene::Projection;
use super::{Selection, State, choose, distance, open_source, show_source_records, with_state};
use crate::geometry::Vec3;
use crate::json::Value;
use crate::packs::{Dataset, Kind, Layer, public_data, subsurface};

pub(super) fn supported(layer: &Layer) -> bool {
    matches!(
        layer.record_schema.as_deref(),
        Some(
            public_data::MAP_SCHEMA
                | public_data::FOSSIL_SCHEMA
                | subsurface::INDEX_SCHEMA
                | public_data::FAULT_SCHEMA
                | public_data::EARTHQUAKE_SCHEMA
                | public_data::ROCK_SCHEMA
                | public_data::ENGINEERING_SCHEMA
                | crate::packs::georoc::SCHEMA
        )
    )
}

fn text<'a>(value: &'a Value, field: &str) -> Option<&'a str> {
    value
        .get(field)
        .and_then(Value::text)
        .filter(|s| !s.is_empty())
}

fn original(attributes: &Value) -> &Value {
    attributes.get("original").unwrap_or(&Value::Null)
}

pub(super) fn label(attributes: &Value) -> String {
    let label = text(attributes, "label").unwrap_or("Source record");
    text(attributes, "code")
        .filter(|code| *code != label)
        .map_or_else(|| label.to_owned(), |code| format!("{label} · {code}"))
}

pub(super) fn ages(attributes: &Value) -> Option<(f64, f64)> {
    let range = original(attributes).get("age_range")?;
    let older = range.get("older_ma")?.number()?;
    let younger = range.get("younger_ma")?.number()?;
    let limit = crate::timescale::chart().oldest_ma;
    (0.0 <= younger && younger <= older && older <= limit).then_some((older, younger))
}

pub(super) fn summary(attributes: &Value) -> String {
    let data = original(attributes);
    let range = ages(attributes).map_or_else(
        || "Age bounds unavailable".to_owned(),
        |(older, younger)| format!("{older}–{younger} Ma"),
    );
    if let Some(n) = data.get("occurrences_returned").and_then(Value::number) {
        return format!(
            "{n:.0} occurrences in this response\n{range}\nPBDB · position accuracy unreported"
        );
    }
    if data.get("borehole_id").is_some() {
        let length = data
            .get("reported_length_m")
            .and_then(Value::number)
            .map_or_else(
                || "Length unreported".to_string(),
                |length| format!("{length} m reported length"),
            );
        let precision = data
            .get("horizontal_accuracy_m")
            .and_then(Value::number)
            .map_or_else(
                || "Numeric position precision unreported".to_string(),
                |precision| format!("±{precision} m stated positional precision"),
            );
        return format!("{length}\n{precision}\nBritish Geological Survey");
    }
    if let Some(section) = text(data, "section_name") {
        let age = text(data, "activity_age_class").unwrap_or("Age class unreported");
        let scale = text(data, "source_map_scale").unwrap_or("Survey scale unreported");
        return format!("{section}\n{age} · {scale}");
    }
    if let Some(event_id) = text(data, "event_id") {
        let depth = data.get("depth_km").and_then(Value::number).map_or_else(
            || "Depth unreported".to_string(),
            |d| format!("{d:.1} km depth"),
        );
        let mag_type = text(data, "magnitude_type").unwrap_or("mag");
        return format!("{event_id} · {mag_type} · {depth}\nUSGS FDSN earthquake catalog");
    }
    if data.get("britrocks_sample_id").is_some() {
        let precision = text(data, "reported_precision").unwrap_or("Position precision unreported");
        let view = data
            .get("field_of_view_mm_approx")
            .and_then(Value::number)
            .map_or_else(
                || "BRITROCKS specimen record".to_owned(),
                |mm| format!("Approx. {mm} mm field of view"),
            );
        return format!("{precision}\n{view}");
    }
    if let Some(basis) = text(data, "position_basis") {
        let material = data
            .get("source_properties")
            .and_then(|fields| text(fields, "MATERIAL"))
            .unwrap_or("Material unreported");
        return format!("{material}\n{basis}");
    }
    if data.get("engineering_class").is_some() {
        return "Regional bedrock engineering class · 1:1,000,000\nBritish Geological Survey"
            .into();
    }
    let scale = text(data, "source_map_scale").unwrap_or("Survey scale unreported");
    format!("{range}\n{scale} · Macrostrat")
}

pub(super) fn links(record: &Value) -> impl Iterator<Item = (&'static str, &str)> {
    [
        ("Open source log ↗", "source_log_url"),
        ("Open AGS record ↗", "ags_log_url"),
        ("Open original survey or collection ↗", "citation_url"),
        ("Open survey metadata ↗", "survey_metadata_url"),
    ]
    .into_iter()
    .filter_map(|(label, key)| {
        let url = text(record, key)?;
        (url.starts_with("https://") && !url.chars().any(char::is_whitespace))
            .then_some((label, url))
    })
}

pub(super) fn inspect(attributes: &Value, import: bool) -> bool {
    let title = label(attributes);
    let summary = summary(attributes);
    let original = original(attributes);
    let occurrences = original
        .get("source_occurrences")
        .and_then(|rows| match rows {
            Value::Array(rows) if !rows.is_empty() => Some(rows),
            _ => None,
        });
    let mut options = vec!["View or copy full metadata…".into()];
    let thin_section_choice = (text(original, "registration") == Some("S93839")
        && original.get("britrocks_sample_id").and_then(Value::number) == Some(113799.0))
    .then(|| {
        let index = options.len();
        options.push("View BGS thin sections…".into());
        index
    });
    let occurrence_choice = occurrences.map(|rows| {
        let index = options.len();
        options.push(format!("Browse {} occurrences…", rows.len()));
        index
    });
    let import_choice = import.then(|| {
        let index = options.len();
        options.push("Add this record as an atlas layer…".into());
        index
    });
    let source_choices = links(original).collect::<Vec<_>>();
    let first_link = options.len();
    options.extend(source_choices.iter().map(|(label, _)| (*label).into()));
    while let Some(index) = choose(&title, &summary, &options) {
        if index == 0 {
            show_source_records(
                "Source record metadata",
                &title,
                &attributes.encode_pretty(),
            );
        } else if Some(index) == thin_section_choice {
            super::thin_section::browse();
            return false;
        } else if Some(index) == occurrence_choice {
            if let Some(rows) = occurrences {
                browse_occurrences(rows);
            }
        } else if Some(index) == import_choice {
            return true;
        } else if let Some((_, url)) = source_choices.get(index - first_link) {
            open_source(url);
        }
    }
    false
}

fn browse_occurrences(rows: &[Value]) {
    let labels = rows
        .iter()
        .map(|row| {
            let name = text(row, "idn")
                .or_else(|| text(row, "tna"))
                .unwrap_or("Fossil occurrence");
            format!("{name} · {}", text(row, "oid").unwrap_or(""))
        })
        .collect::<Vec<_>>();
    if let Some(index) = choose(
        "Fossil occurrences",
        "Choose a taxon to read its original age, formation and reference.",
        &labels,
    ) {
        show_source_records(
            "Fossil occurrence",
            &labels[index],
            &rows[index].encode_pretty(),
        );
    }
}

pub(super) fn records(state: &State) -> Vec<Value> {
    let Selection::Point(lat, lon) = state.selection else {
        return Vec::new();
    };
    let projection = Projection::new(state.camera, super::ui::Layout::new(state.bounds).middle);
    let marker = projection.project(Vec3::from_geo(lat, lon));
    let mut records = Vec::new();
    for layer in state.active_layers().filter(|layer| supported(layer)) {
        let Ok(Dataset::Vector(vector)) = layer.dataset() else {
            continue;
        };
        let features = match vector.kind {
            Kind::Areas => vector.containing(lat, lon).take(64).collect::<Vec<_>>(),
            Kind::Lines => {
                let tolerance = (7.0 / projection.radius).to_degrees();
                vector
                    .nearest(lat, lon, tolerance, crate::scalar_math::ScalarMath::Legacy)
                    .map(|(feature, _)| feature)
                    .into_iter()
                    .collect()
            }
            _ => vector
                .features
                .iter()
                .filter(|feature| {
                    feature.parts.iter().any(|part| {
                        vector.coordinates(part).any(|(x, y)| {
                            x == lon && y == lat
                                || marker.is_some_and(|marker| {
                                    projection
                                        .project(Vec3::from_geo(y, x))
                                        .is_some_and(|p| distance(p, marker) <= 7.0)
                                })
                        })
                    })
                })
                .collect(),
        };
        records.extend(
            features
                .into_iter()
                .filter_map(|feature| vector.properties(feature).get("attributes").cloned()),
        );
    }
    records
}

pub(super) fn open() {
    let records = with_state(|state| self::records(state));
    let first = if records.len() == 1 {
        Some(0)
    } else {
        let names = records.iter().map(label).collect::<Vec<_>>();
        choose(
            "Mapped research records",
            "Choose a source record at the selected location.",
            &names,
        )
    };
    if let Some(index) = first {
        inspect(&records[index], false);
    }
}

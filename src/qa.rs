//! Data quality checks over normalized, source-pinned observations.

mod geochem;
mod outliers;
mod plots;
mod spatial_temporal;

use crate::{
    data::Body,
    experiment::{self, field, label, list},
    ingest,
    json::{self, Value},
    packs::{Dataset, Kind, Pack, read_at_most, sha256_hex},
    project,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

pub(crate) const FORMAT: &str = "palikoi-data-quality/1";
const METHOD: &str = "geoscience-source-screening/v1";
const MAX_RECORDS: usize = 100_000;

struct Column<'a> {
    key: &'a str,
    role: Option<&'a str>,
    analyte: Option<&'a str>,
}

struct Row<'a> {
    index: u64,
    sample: &'a str,
    cells: &'a Value,
}

struct Table<'a> {
    columns: Vec<Column<'a>>,
    rows: Vec<Row<'a>>,
    metadata: &'a Value,
    body: Body,
}

impl Row<'_> {
    fn observed(&self, key: &str) -> Option<f64> {
        let cell = self.cells.get(key)?;
        (cell.get("status")?.text()? == "observed")
            .then(|| cell.get("value")?.number())
            .flatten()
    }

    fn text(&self, key: &str) -> Option<&str> {
        self.cells.get(key)?.get("value")?.text()
    }

    fn cell(&self, key: &str) -> &Value {
        self.cells.get(key).unwrap_or(&Value::Null)
    }
}

impl<'a> Table<'a> {
    fn read(input: &'a Value, body: Body) -> Result<Self, String> {
        if label(input, "format")? != "palikoi-normalized-table/1" {
            return Err(
                "Quality checks need a normalized table or a verified atlas or project.".into(),
            );
        }
        let columns = list(field(input, "columns")?, "columns", 1, 256)?
            .iter()
            .map(|column| {
                Ok(Column {
                    key: label(column, "key")?,
                    role: column.get("role").and_then(Value::text),
                    analyte: column.get("analyte").and_then(Value::text),
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let sample_id = columns
            .iter()
            .find(|column| column.role == Some("sample_id"))
            .map(|column| column.key);
        let rows = list(field(input, "records")?, "records", 0, MAX_RECORDS)?
            .iter()
            .map(|record| {
                let cells = field(record, "cells")?;
                let sample = sample_id
                    .and_then(|key| cells.get(key))
                    .and_then(|cell| cell.get("value"))
                    .and_then(Value::text)
                    .unwrap_or("");
                let index = field(record, "source_row")?
                    .u64()
                    .filter(|value| *value > 0)
                    .ok_or("Quality records require one-based source row indices.")?;
                Ok(Row {
                    index,
                    sample,
                    cells,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(Self {
            columns,
            rows,
            metadata: field(input, "provenance")?,
            body,
        })
    }

    fn role(&self, role: &str) -> Option<&str> {
        self.columns
            .iter()
            .find(|column| column.role == Some(role))
            .map(|column| column.key)
    }
}

#[derive(Clone, Copy, Ord, PartialOrd, Eq, PartialEq)]
enum Severity {
    Pass,
    Advisory,
    Warning,
    Blocker,
}

impl Severity {
    fn name(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::Advisory => "advisory",
            Self::Warning => "warning",
            Self::Blocker => "blocker",
        }
    }
}

struct Checks {
    severity: Severity,
    reports: Vec<Value>,
}

impl Checks {
    fn add(
        &mut self,
        spec: (&str, &str, Severity),
        affected: &[u64],
        metric: Value,
        threshold: Value,
        messages: (&str, &str),
    ) {
        let (id, category, severity) = spec;
        self.severity = self.severity.max(severity);
        self.reports.push(Value::object([
            ("id", id.into()),
            ("category", category.into()),
            ("severity", severity.name().into()),
            (
                "affected_rows",
                Value::Array(affected.iter().map(|row| (*row as f64).into()).collect()),
            ),
            ("metric", metric),
            ("threshold", threshold),
            ("explanation", messages.0.into()),
            ("recommended_action", messages.1.into()),
        ]));
    }
}

fn completeness(table: &Table<'_>, checks: &mut Checks) -> Value {
    if table.rows.is_empty() {
        checks.add(
            ("no-point-records", "coverage", Severity::Advisory),
            &[],
            0.0.into(),
            1.0.into(),
            (
                "The verified source contains no point or analytical records.",
                "Supply a dated, analytical or spatial point dataset for these checks.",
            ),
        );
    }
    let mut counts = vec![[0_usize; 4]; table.columns.len()];
    let mut missing_id = Vec::new();
    let mut invalid = Vec::new();
    let mut missing_uncertainty = Vec::new();
    let mut matrix = Vec::new();
    for row in &table.rows {
        if row.sample.is_empty() {
            missing_id.push(row.index);
        }
        let mut states = String::new();
        let mut row_invalid = false;
        let mut has_numeric = false;
        let mut has_uncertainty = table
            .role("uncertainty")
            .is_some_and(|key| row.observed(key).is_some());
        for (index, column) in table.columns.iter().enumerate() {
            let field = row.cell(column.key);
            let status = field.get("status").and_then(Value::text);
            let (state, code) = match status {
                Some("observed") => (0, 'O'),
                Some("censored_below_lod" | "censored_above_limit") => (1, 'C'),
                Some("invalid") => (3, 'I'),
                _ => (2, 'M'),
            };
            has_numeric |= field.get("source_value").and_then(Value::number).is_some();
            has_uncertainty |= field.get("uncertainty").is_some();
            row_invalid |= state == 3;
            counts[index][state] += 1;
            states.push(code);
        }
        if row_invalid {
            invalid.push(row.index);
        }
        if has_numeric && !has_uncertainty {
            missing_uncertainty.push(row.index);
        }
        matrix.push(Value::object([
            ("source_row", (row.index as f64).into()),
            ("sample_id", row.sample.into()),
            ("states", states.into()),
        ]));
    }
    for (id, affected, severity, description) in [
        (
            "sample-id",
            missing_id,
            Severity::Advisory,
            "Some records lack a sample identifier.",
        ),
        (
            "invalid-cell",
            invalid,
            Severity::Warning,
            "Some mapped cells could not be interpreted.",
        ),
        (
            "uncertainty",
            missing_uncertainty,
            Severity::Advisory,
            "Some measurement rows lack an uncertainty statement.",
        ),
    ] {
        if !affected.is_empty() {
            checks.add(
                (id, "completeness", severity),
                &affected,
                (affected.len() as f64).into(),
                0.0.into(),
                (
                    description,
                    "Inspect the original values and record the source metadata.",
                ),
            );
        }
    }
    let absent: Vec<Value> = ["citation", "method", "crs"]
        .into_iter()
        .filter(|key| {
            table.metadata.get(key).and_then(Value::text).is_none()
                && !table
                    .role(key)
                    .is_some_and(|column| table.rows.iter().all(|row| row.text(column).is_some()))
        })
        .map(Value::from)
        .collect();
    if !absent.is_empty() {
        checks.add(
            ("source-provenance", "provenance", Severity::Advisory),
            &[],
            Value::Array(absent),
            Value::Array(Vec::new()),
            (
                "Source metadata are incomplete.",
                "Record the citation, analytical method and applicable CRS.",
            ),
        );
    }
    let columns = table
        .columns
        .iter()
        .zip(counts)
        .map(|(column, values)| {
            let total = table.rows.len() as f64;
            let [observed, censored, missing, invalid] = values.map(|n| n as f64);
            Value::object([
                ("analyte", column.key.into()),
                ("observed", observed.into()),
                ("censored", censored.into()),
                ("missing", missing.into()),
                ("invalid", invalid.into()),
                (
                    "censored_fraction",
                    if total > 0.0 {
                        (censored / total).into()
                    } else {
                        Value::Null
                    },
                ),
                (
                    "observed_fraction",
                    if total > 0.0 {
                        (observed / total).into()
                    } else {
                        Value::Null
                    },
                ),
            ])
        })
        .collect();
    Value::object([
        ("columns", Value::Array(columns)),
        ("matrix", Value::Array(matrix)),
    ])
}

fn audit_table(input: &Value, body: Body, source: Value, packs: &[&Pack]) -> Result<Value, String> {
    let table = Table::read(input, body)?;
    let mut checks = Checks {
        severity: Severity::Pass,
        reports: Vec::new(),
    };
    let completeness = completeness(&table, &mut checks);
    let chemistry = geochem::screen(&table, &mut checks);
    let spatial = spatial_temporal::screen(&table, packs, &mut checks)?;
    let outliers = outliers::screen(&table, &mut checks);
    let flagged: BTreeSet<_> = checks
        .reports
        .iter()
        .filter(|finding| {
            matches!(
                finding.get("severity").and_then(Value::text),
                Some("warning" | "blocker")
            )
        })
        .filter_map(|finding| finding.get("affected_rows"))
        .flat_map(|rows| match rows {
            Value::Array(rows) => rows.as_slice(),
            _ => &[],
        })
        .filter_map(Value::u64)
        .collect();
    let score = if table.rows.is_empty() {
        Value::Null
    } else {
        let clear = table
            .rows
            .iter()
            .filter(|row| !flagged.contains(&row.index))
            .count();
        (100.0 * clear as f64 / table.rows.len() as f64).into()
    };
    let severity_counts =
        [Severity::Advisory, Severity::Warning, Severity::Blocker].map(|severity| {
            let count = checks
                .reports
                .iter()
                .filter(|finding| {
                    finding.get("severity").and_then(Value::text) == Some(severity.name())
                })
                .count();
            (severity.name(), (count as f64).into())
        });
    Ok(Value::object([
        ("format", FORMAT.into()),
        ("algorithm", METHOD.into()),
        ("source", source),
        ("body", body.name().into()),
        ("status", checks.severity.name().into()),
        ("score_percent_without_warning_or_blocker", score),
        ("record_count", (table.rows.len() as f64).into()),
        ("severity_counts", Value::object(severity_counts)),
        ("findings", Value::Array(checks.reports)),
        (
            "diagnostics",
            Value::object([
                ("completeness", completeness),
                ("geochemistry", chemistry),
                ("spatial", spatial),
                ("outliers", outliers),
            ]),
        ),
    ]))
}

fn column_definition(key: &str, role: &str) -> Value {
    let analyte = match key {
        "FeO_total" => "FeOT",
        "Fe2O3_total" => "Fe2O3T",
        _ => key,
    };
    Value::object([
        ("key", key.into()),
        ("role", role.into()),
        ("analyte", analyte.into()),
    ])
}

#[derive(Default)]
struct PointTable {
    columns: BTreeMap<String, Value>,
    rows: Vec<Value>,
}

impl PointTable {
    fn insert(
        &mut self,
        id: &str,
        attributes: &Value,
        location: Option<(f64, f64)>,
    ) -> Result<(), String> {
        if self.rows.len() == MAX_RECORDS {
            return Err("Audit point sources in groups of at most 100,000 records.".into());
        }
        let mut cells = BTreeMap::new();
        let mut observed = |key: &str, role: &str, value: Value, unit: Value| {
            self.columns
                .entry(key.into())
                .or_insert_with(|| column_definition(key, role));
            cells.insert(
                key.to_owned(),
                Value::object([
                    ("value", value),
                    ("status", "observed".into()),
                    ("unit", unit),
                ]),
            );
        };
        observed("sample_id", "sample_id", id.into(), Value::Null);
        if let Some((lon, lat)) = location {
            observed("latitude", "latitude", lat.into(), "°".into());
            observed("longitude", "longitude", lon.into(), "°".into());
        }
        let assay = attributes.get("assay").unwrap_or(attributes);
        if let Some(measurements) = assay.get("measurements")
            && let Some(Value::Object(values)) = measurements.get("values")
        {
            let unit = measurements.get("units").cloned().unwrap_or(Value::Null);
            let mass_percent = matches!(
                unit.text(),
                Some("wt%" | "wt_percent" | "wt-percent" | "weight-percent")
            );
            for (key, value) in values {
                let role = if !mass_percent {
                    "element"
                } else if matches!(key.as_str(), "Total" | "TOTAL" | "total") {
                    "analytical_total"
                } else {
                    "oxide"
                };
                observed(
                    key,
                    role,
                    value.clone(),
                    if mass_percent {
                        "wt%".into()
                    } else {
                        unit.clone()
                    },
                );
            }
            if mass_percent {
                if let Some(Value::Object(excluded)) = measurements.get("excluded_wt_percent") {
                    for (key, value) in excluded {
                        if !values.contains_key(key) {
                            observed(key, "oxide", value.clone(), "wt%".into());
                        }
                    }
                }
                let has_total = values
                    .keys()
                    .any(|key| matches!(key.as_str(), "Total" | "TOTAL" | "total"));
                if !has_total
                    && let Some(total) = attributes
                        .get("original")
                        .and_then(|record| record.get("source_reported_total_wt_percent"))
                        .and_then(Value::number)
                {
                    observed(
                        "source_reported_total_wt_percent",
                        "analytical_total",
                        total.into(),
                        "wt%".into(),
                    );
                }
            }
        }
        for (field, role) in [
            ("lithology", "lithology"),
            ("analysis_method", "method"),
            ("citation", "citation"),
        ] {
            if let Some(value) = assay
                .get(field)
                .or_else(|| attributes.get(field))
                .and_then(Value::text)
            {
                observed(role, role, value.into(), Value::Null);
            }
        }
        self.rows.push(Value::object([
            ("source_row", ((self.rows.len() + 1) as f64).into()),
            ("cells", Value::Object(cells)),
        ]));
        Ok(())
    }

    fn into_value(self, crs: &str) -> Value {
        Value::object([
            ("format", "palikoi-normalized-table/1".into()),
            ("provenance", Value::object([("crs", crs.into())])),
            (
                "columns",
                Value::Array(
                    self.columns
                        .into_values()
                        .chain(
                            self.rows
                                .is_empty()
                                .then_some(column_definition("sample_id", "sample_id")),
                        )
                        .collect(),
                ),
            ),
            ("records", Value::Array(self.rows)),
        ])
    }
}

pub(crate) fn assay_screen(id: &str, attributes: &Value) -> Result<Value, String> {
    let mut input = PointTable::default();
    input.insert(id, attributes, None)?;
    let normalized = input.into_value("Study source coordinates");
    let table = Table::read(&normalized, Body::Earth)?;
    let mut checks = Checks {
        severity: Severity::Pass,
        reports: Vec::new(),
    };
    let chemistry = geochem::screen(&table, &mut checks);
    let oxide_totals = field(&chemistry, "oxide_totals")?;
    let status = if checks.reports.is_empty()
        && matches!(oxide_totals, Value::Array(rows) if rows.is_empty())
    {
        "unassessed"
    } else {
        checks.severity.name()
    };
    Ok(Value::object([
        ("algorithm", METHOD.into()),
        ("scope", "individual assay chemistry".into()),
        ("status", status.into()),
        ("oxide_totals", oxide_totals.clone()),
        ("findings", Value::Array(checks.reports)),
    ]))
}

pub(crate) fn audit(path: &Path, packs: &[&Pack]) -> Result<Value, String> {
    if path.is_dir() {
        let manifest =
            experiment::read_json(&path.join("manifest.json"), 1_048_576, "data manifest")?;
        return match label(&manifest, "format")? {
            "palikoi-ingest-pack/1" => {
                let (pin, data) = ingest::verified_data(path)?;
                audit_table(&data, Body::Earth, pin, packs)
            }
            "mantlume-atlas/1" => {
                let pack = Pack::open(path)?;
                pack.verify()?;
                let mut point_table = PointTable::default();
                for layer in &pack.layers {
                    if let Dataset::Vector(vector) = layer.dataset()?
                        && vector.kind == Kind::Points
                    {
                        for feature in &vector.features {
                            let props = vector.properties(feature);
                            let attributes = field(&props, "attributes")?;
                            let id = attributes
                                .get("assay")
                                .unwrap_or(attributes)
                                .get("sample_id")
                                .and_then(Value::text)
                                .map_or_else(
                                    || format!("{}:{}", layer.id, feature.id),
                                    str::to_owned,
                                );
                            let position = feature
                                .parts
                                .first()
                                .and_then(|part| vector.coordinates(part).next());
                            point_table.insert(&id, attributes, position)?;
                        }
                    }
                }
                audit_table(
                    &point_table.into_value("Atlas east-positive degrees"),
                    pack.body,
                    pack.content_pin()?.clone(),
                    packs,
                )
            }
            _ => Err("Choose a normalized ingest pack or an atlas pack.".into()),
        };
    }
    let bytes = read_at_most(path, 128 * 1024 * 1024)?;
    let pin = Value::object([("input_sha256", sha256_hex(&bytes).into())]);
    if path
        .extension()
        .and_then(|x| x.to_str())
        .is_some_and(|suffix| suffix.eq_ignore_ascii_case("json"))
    {
        let input = json::parse(std::str::from_utf8(&bytes).map_err(|error| error.to_string())?)?;
        if matches!(
            input.get("format").and_then(Value::text),
            Some("mantlume-project/1" | "mantlume-project/2")
        ) {
            let replay = project::reopen(&input, packs)?;
            let setup = field(&replay, "setup")?;
            let body = Body::ALL
                .into_iter()
                .find(|body| setup.get("body").and_then(Value::text) == Some(body.name()))
                .ok_or("The project needs a supported body.")?;
            let assay = field(&replay, "assay")?;
            let attributes = field(field(assay, "record")?, "attributes")?;
            let observation = field(attributes, "assay")?;
            let site = experiment::locate(field(assay, "location")?)?;
            let mut table = PointTable::default();
            table.insert(
                label(observation, "sample_id")?,
                attributes,
                Some((site.lon, site.lat)),
            )?;
            return audit_table(
                &table.into_value("Atlas east-positive degrees"),
                body,
                pin,
                packs,
            );
        }
        return audit_table(&input, Body::Earth, pin, packs);
    }
    let data = ingest::auto_map(&bytes)?;
    audit_table(&data, Body::Earth, pin, packs)
}

#[cfg(target_os = "macos")]
pub(crate) fn dashboard(report: &Value) -> Result<String, String> {
    let charts = plot_files(report)?
        .into_iter()
        .map(|(name, svg)| Value::object([("id", name.into()), ("svg", svg.into())]))
        .collect();
    let archive = Value::object([
        ("status", field(report, "status")?.clone()),
        (
            "score",
            field(report, "score_percent_without_warning_or_blocker")?.clone(),
        ),
        ("findings", field(report, "findings")?.clone()),
        ("counts", field(report, "severity_counts")?.clone()),
        ("charts", Value::Array(charts)),
    ])
    .encode()
    .replace('<', "\\u003c")
    .replace('>', "\\u003e")
    .replace('&', "\\u0026");
    let (start, end) = include_str!("qa/dashboard.html")
        .split_once("PALIKOI_QUALITY_JSON")
        .ok_or("Missing Quality dashboard data slot.")?;
    Ok(format!("{start}{archive}{end}"))
}

pub(crate) fn plot_files(report: &Value) -> Result<Vec<(&'static str, String)>, String> {
    plots::render(report)
}

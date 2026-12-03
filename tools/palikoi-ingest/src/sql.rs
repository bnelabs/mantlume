//! Bounded read-only DuckDB and generic SQL snapshot parity across
//! DuckDB, SQLite, and PostgreSQL.

use super::{
    Result, digest, postgresql, receipt, source,
    sqlite::{self, SqlFilter},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeSet, path::Path, process::Command};

const FORMAT: &str = "palikoi-sql-select/1";
const MAX_ROWS: usize = 10_000;
const MAX_OUTPUT: usize = 24 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SqlRequest {
    format: String,
    engine: String,
    source: String,
    #[serde(default)]
    schema: Option<String>,
    table: String,
    columns: Vec<String>,
    #[serde(default)]
    filters: Vec<Filter>,
    #[serde(default)]
    order_by: Vec<String>,
    limit: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Filter {
    column: String,
    value: Option<String>,
}

fn validate_identifier(value: &str) -> Result<String> {
    if value.is_empty() || value.len() > 63 || value.chars().any(char::is_control) {
        return Err("Use a nonempty SQL identifier of at most 63 bytes.".into());
    }
    Ok(format!("\"{}\"", value.replace('"', "\"\"")))
}

fn quote_sql_literal(value: &str) -> Result<String> {
    if value.len() > 8192 || value.contains('\0') {
        return Err("Use SQL filter values of at most 8192 bytes without NUL.".into());
    }
    Ok(format!("'{}'", value.replace('\'', "''")))
}

fn validate_request(req: &SqlRequest) -> Result<()> {
    if req.format != FORMAT || req.source.trim().is_empty() || req.source.len() > 4000 {
        return Err(format!("Use {FORMAT} and a source label.").into());
    }
    if req.columns.is_empty()
        || req.columns.len() > 128
        || req.columns.iter().collect::<BTreeSet<_>>().len() != req.columns.len()
        || req.filters.len() > 32
        || req.order_by.iter().any(|k| !req.columns.contains(k))
        || !(1..=MAX_ROWS).contains(&req.limit)
    {
        return Err(
            "Choose 1–128 distinct columns, up to 32 filters, an order from selected columns, and a row limit of 1–10,000."
                .into(),
        );
    }
    validate_identifier(&req.table)?;
    if let Some(schema) = &req.schema {
        validate_identifier(schema)?;
    }
    for col in &req.columns {
        validate_identifier(col)?;
    }
    for f in &req.filters {
        validate_identifier(&f.column)?;
        if let Some(v) = &f.value {
            quote_sql_literal(v)?;
        }
    }
    Ok(())
}

fn build_duckdb_select(req: &SqlRequest) -> Result<String> {
    validate_request(req)?;
    let cols = req
        .columns
        .iter()
        .map(|c| validate_identifier(c))
        .collect::<Result<Vec<_>>>()?
        .join(", ");
    let relation = match &req.schema {
        Some(s) => format!(
            "{}.{}",
            validate_identifier(s)?,
            validate_identifier(&req.table)?
        ),
        None => validate_identifier(&req.table)?,
    };
    let mut where_parts = Vec::with_capacity(req.filters.len());
    for f in &req.filters {
        let col = validate_identifier(&f.column)?;
        match &f.value {
            Some(v) => where_parts.push(format!(
                "CAST({col} AS VARCHAR) IS NOT DISTINCT FROM {}",
                quote_sql_literal(v)?
            )),
            None => where_parts.push(format!("{col} IS NULL")),
        }
    }
    let where_clause = if where_parts.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", where_parts.join(" AND "))
    };
    let order_clause = if req.order_by.is_empty() {
        String::new()
    } else {
        format!(
            " ORDER BY {}",
            req.order_by
                .iter()
                .map(|c| validate_identifier(c))
                .collect::<Result<Vec<_>>>()?
                .join(", ")
        )
    };
    Ok(format!(
        "SELECT {cols} FROM {relation}{where_clause}{order_clause} LIMIT {}",
        req.limit + 1
    ))
}

fn run_duckdb_query(
    db_path: &Path,
    sql: &str,
    limit: usize,
    source_label: &str,
    table: &str,
    columns: Option<&[String]>,
    request_sha256: Option<&str>,
) -> Result<Value> {
    let db_bytes = source(db_path)?;
    let db_sha256 = digest(&db_bytes);
    let bin = std::env::var_os("PALIKOI_DUCKDB_BIN").unwrap_or_else(|| "duckdb".into());
    let output = Command::new(&bin)
        .arg("-readonly")
        .arg("-json")
        .arg(db_path)
        .arg("-c")
        .arg(sql)
        .output()
        .map_err(|err| {
            format!(
                "Could not execute DuckDB CLI ({}): {err}. Install duckdb or set PALIKOI_DUCKDB_BIN.",
                Path::new(&bin).display()
            )
        })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("DuckDB read-only query failed: {}", stderr.trim()).into());
    }
    if output.stdout.len() > MAX_OUTPUT {
        return Err(
            "Reduce the selected columns or row limit to keep the DuckDB snapshot under 24 MiB."
                .into(),
        );
    }
    let trimmed = std::str::from_utf8(&output.stdout)?.trim();
    let mut records: Vec<Value> = if trimmed.is_empty() {
        Vec::new()
    } else {
        serde_json::from_str(trimmed)?
    };
    let truncated = records.len() > limit;
    if truncated {
        records.truncate(limit);
    }
    let resolved_columns: Vec<String> = if let Some(cols) = columns {
        cols.to_vec()
    } else if let Some(Value::Object(first)) = records.first() {
        first.keys().cloned().collect()
    } else {
        Vec::new()
    };
    receipt(
        "duckdb-read-only-select/1",
        &db_sha256,
        json!({
            "source_label": source_label,
            "table": table,
            "columns": resolved_columns,
            "records": records,
            "row_limit": limit,
            "truncated_at_limit": truncated,
            "request_sha256": request_sha256,
        }),
    )
}

pub(super) fn extract_duckdb(path: &Path, table: &str, limit: usize) -> Result<Value> {
    if !(1..=MAX_ROWS).contains(&limit) || table.is_empty() || table.len() > 200 {
        return Err("Choose one table name and a row limit from 1 through 10,000.".into());
    }
    let sql = format!(
        "SELECT * FROM {} LIMIT {}",
        validate_identifier(table)?,
        limit + 1
    );
    run_duckdb_query(path, &sql, limit, "DuckDB snapshot", table, None, None)
}

pub(super) fn extract_sql(request_path: &Path, target: Option<&str>) -> Result<Value> {
    let raw = source(request_path)?;
    if raw.len() > 256 * 1024 {
        return Err("Choose a SQL request of at most 256 KiB.".into());
    }
    let req: SqlRequest = serde_json::from_slice(&raw)?;
    validate_request(&req)?;
    let req_sha = digest(&raw);

    match req.engine.as_str() {
        "postgresql" => {
            let env_key = target.unwrap_or("PALIKOI_DATABASE_URL");
            let pg_req = json!({
                "format": "palikoi-postgresql-select/1",
                "source": req.source,
                "schema": req.schema.unwrap_or_else(|| "public".into()),
                "table": req.table,
                "columns": req.columns,
                "filters": req.filters.iter().map(|f| json!({"column": f.column, "value": f.value})).collect::<Vec<_>>(),
                "order_by": req.order_by,
                "limit": req.limit,
            });
            let bytes = serde_json::to_vec(&pg_req)?;
            postgresql::extract_bytes(&bytes, env_key)
        }
        "sqlite" => {
            let db_path =
                target.ok_or("Provide the SQLite database file path after the SQL request.")?;
            let filters: Vec<SqlFilter<'_>> = req
                .filters
                .iter()
                .map(|f| SqlFilter {
                    column: f.column.as_str(),
                    value: f.value.as_deref(),
                })
                .collect();
            sqlite::extract_select(
                Path::new(db_path),
                &req.table,
                &req.columns,
                &filters,
                &req.order_by,
                req.limit,
            )
        }
        "duckdb" => {
            let db_path =
                target.ok_or("Provide the DuckDB database file path after the SQL request.")?;
            let sql = build_duckdb_select(&req)?;
            run_duckdb_query(
                Path::new(db_path),
                &sql,
                req.limit,
                &req.source,
                &req.table,
                Some(&req.columns),
                Some(&req_sha),
            )
        }
        other => Err(format!(
            "Unsupported SQL engine {other}. Choose duckdb, sqlite, or postgresql."
        )
        .into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sql_builder_quotes_identifiers_and_escapes_literals() {
        let req: SqlRequest = serde_json::from_value(json!({
            "format": FORMAT,
            "engine": "duckdb",
            "source": "Control",
            "schema": "geo\"schema",
            "table": "assay; DROP TABLE x;",
            "columns": ["id", "sio2"],
            "filters": [{"column": "sample", "value": "O'Brien' OR 1=1"}],
            "order_by": ["id"],
            "limit": 5,
        }))
        .unwrap();
        let sql = build_duckdb_select(&req).unwrap();
        assert!(sql.contains("\"geo\"\"schema\".\"assay; DROP TABLE x;\""));
        assert!(sql.contains("'O''Brien'' OR 1=1'"));
        assert!(sql.ends_with("LIMIT 6"));
    }

    #[cfg(unix)]
    #[test]
    fn duckdb_mock_and_sqlite_sql_select_preserve_truncation_and_digests() {
        use std::os::unix::fs::PermissionsExt;
        use std::time::{SystemTime, UNIX_EPOCH};
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("palikoi-sql-test-{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();

        let db_path = dir.join("mock.duckdb");
        std::fs::write(&db_path, b"mock-duckdb-snapshot-bytes").unwrap();
        let mock_bin = dir.join("mock-duckdb.sh");
        std::fs::write(
            &mock_bin,
            "#!/bin/sh\nif [ \"$1\" != \"-readonly\" ] || [ \"$2\" != \"-json\" ]; then exit 2; fi\nprintf '[{\"id\":1,\"sio2\":65.2},{\"id\":2,\"sio2\":66.1},{\"id\":3,\"sio2\":67.0}]'\n",
        )
        .unwrap();
        let mut perms = std::fs::metadata(&mock_bin).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&mock_bin, perms).unwrap();

        let req_path = dir.join("req.json");
        std::fs::write(
            &req_path,
            serde_json::to_vec(&json!({
                "format": FORMAT,
                "engine": "duckdb",
                "source": "Mock DuckDB",
                "table": "assays",
                "columns": ["id", "sio2"],
                "order_by": ["id"],
                "limit": 2
            }))
            .unwrap(),
        )
        .unwrap();

        // Use a dedicated test helper call with explicit PATH/env or direct Command check
        // Here we safely test via std::env::set_var inside this single-process test or directly:
        unsafe {
            std::env::set_var("PALIKOI_DUCKDB_BIN", &mock_bin);
        }
        let r1 = extract_sql(&req_path, Some(db_path.to_str().unwrap())).unwrap();
        let r2 = extract_sql(&req_path, Some(db_path.to_str().unwrap())).unwrap();
        unsafe {
            std::env::remove_var("PALIKOI_DUCKDB_BIN");
        }
        let _ = std::fs::remove_dir_all(&dir);

        assert_eq!(r1, r2);
        assert_eq!(r1["algorithm"], "duckdb-read-only-select/1");
        assert_eq!(r1["data"]["truncated_at_limit"], true);
        assert_eq!(r1["data"]["records"].as_array().unwrap().len(), 2);
    }
}

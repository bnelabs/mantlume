//! Explicit read-only PostgreSQL snapshots using a structured SELECT request.

use super::{Result, digest, receipt, source};
use postgres::{
    Client, Config, IsolationLevel,
    config::{Host, SslMode},
    fallible_iterator::FallibleIterator,
    types::ToSql,
};
use postgres_native_tls::MakeTlsConnector;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeSet, net::IpAddr, path::Path, time::Duration};

const FORMAT: &str = "palikoi-postgresql-select/1";
const MAX_ROWS: i64 = 10_000;
const MAX_OUTPUT: usize = 24 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    format: String,
    source: String,
    schema: String,
    table: String,
    columns: Vec<String>,
    #[serde(default)]
    filters: Vec<Filter>,
    #[serde(default)]
    order_by: Vec<String>,
    limit: i64,
    geometry: Option<Geometry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Filter {
    column: String,
    value: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Geometry {
    column: String,
    postgis_schema: String,
}

fn identifier(value: &str) -> Result<String> {
    if value.is_empty() || value.len() > 63 || value.chars().any(char::is_control) {
        return Err("Use a nonempty PostgreSQL identifier of at most 63 bytes.".into());
    }
    Ok(format!("\"{}\"", value.replace('"', "\"\"")))
}

impl Request {
    fn statement(&self) -> Result<String> {
        if self.format != FORMAT || self.source.trim().is_empty() || self.source.len() > 4000 {
            return Err(format!("Use {FORMAT} and a source label.").into());
        }
        if self.columns.is_empty()
            || self.columns.len() > 128
            || self.columns.iter().collect::<BTreeSet<_>>().len() != self.columns.len()
            || self.filters.len() > 32
            || self.order_by.iter().any(|key| !self.columns.contains(key))
            || !(1..=MAX_ROWS).contains(&self.limit)
        {
            return Err("Choose 1–128 distinct columns, up to 32 equality filters, an order from the selected columns, and a row limit of 1–10000.".into());
        }
        let mut columns = self
            .columns
            .iter()
            .map(|name| identifier(name))
            .collect::<Result<Vec<_>>>()?;
        if let Some(geometry) = &self.geometry {
            if self
                .columns
                .iter()
                .any(|column| column == "_geometry_ewkb" || column == "_geometry_srid")
            {
                return Err(
                    "The PostGIS output reserves _geometry_ewkb and _geometry_srid.".into(),
                );
            }
            let schema = identifier(&geometry.postgis_schema)?;
            let column = identifier(&geometry.column)?;
            columns.push(format!(
                "pg_catalog.encode({schema}.ST_AsEWKB({column}), 'hex') AS _geometry_ewkb"
            ));
            columns.push(format!("{schema}.ST_SRID({column}) AS _geometry_srid"));
        }
        let mut filters = Vec::new();
        for (index, filter) in self.filters.iter().enumerate() {
            if filter
                .value
                .as_ref()
                .is_some_and(|value| value.len() > 8192 || value.contains('\0'))
            {
                return Err("Use filter values of at most 8192 bytes without NUL.".into());
            }
            filters.push(format!(
                "{}::pg_catalog.text IS NOT DISTINCT FROM ${}::pg_catalog.text",
                identifier(&filter.column)?,
                index + 1,
            ));
        }
        let where_clause = if filters.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", filters.join(" AND "))
        };
        let mut order = self
            .order_by
            .iter()
            .map(|col| identifier(col))
            .collect::<Result<Vec<_>>>()?;
        order.push(
            "pg_catalog.row_to_json(selected)::pg_catalog.text COLLATE pg_catalog.\"C\"".into(),
        );
        Ok(format!(
            "SELECT pg_catalog.row_to_json(selected)::pg_catalog.text FROM (SELECT {} FROM {}.{}{}) AS selected ORDER BY {} LIMIT ${}",
            columns.join(", "),
            identifier(&self.schema)?,
            identifier(&self.table)?,
            where_clause,
            order.join(", "),
            self.filters.len() + 1,
        ))
    }
}

fn connect(environment_key: &str) -> Result<Client> {
    if environment_key.is_empty()
        || !environment_key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    {
        return Err("Provide an environment variable name for the connection.".into());
    }
    let connection = std::env::var(environment_key)
        .map_err(|_| format!("Set {environment_key} to a PostgreSQL connection string."))?;
    let mut config: Config = connection
        .parse()
        .map_err(|_| "Invalid PostgreSQL connection settings.")?;
    if config.get_hosts().is_empty() && config.get_hostaddrs().is_empty() {
        return Err("Provide an explicit PostgreSQL host.".into());
    }
    let local = config.get_hosts().iter().all(|host| match host {
        Host::Tcp(value) => value
            .parse::<IpAddr>()
            .is_ok_and(|address| address.is_loopback()),
        #[cfg(unix)]
        Host::Unix(_) => true,
    }) && config.get_hostaddrs().iter().all(IpAddr::is_loopback);
    if !local {
        config.ssl_mode(SslMode::Require);
    }
    config.connect_timeout(Duration::from_secs(8));
    config.application_name("palikoi-ingest");
    let tls = MakeTlsConnector::new(native_tls::TlsConnector::new()?);
    config.connect(tls).map_err(|_| {
        "PostgreSQL connection failed. Check the configured endpoint, credentials and TLS trust.".into()
    })
}

pub(super) fn extract(path: &Path, environment_key: &str) -> Result<Value> {
    let raw = source(path)?;
    extract_bytes(&raw, environment_key)
}

pub(super) fn extract_bytes(raw: &[u8], environment_key: &str) -> Result<Value> {
    if raw.len() > 256 * 1024 {
        return Err("Choose a PostgreSQL request of at most 256 KiB.".into());
    }
    let request: Request = serde_json::from_slice(raw)?;
    let statement = request.statement()?;
    let mut connection = connect(environment_key)?;
    let mut transaction = connection
        .build_transaction()
        .read_only(true)
        .isolation_level(IsolationLevel::RepeatableRead)
        .start()
        .map_err(|_| "Could not start a read-only PostgreSQL snapshot.")?;
    transaction.batch_execute(
        "SET LOCAL search_path = pg_catalog; SET LOCAL statement_timeout = '30s'; SET LOCAL lock_timeout = '5s'; SET LOCAL TimeZone = 'UTC'; SET LOCAL DateStyle = 'ISO, YMD'; SET LOCAL bytea_output = 'hex'; SET LOCAL extra_float_digits = 3",
    ).map_err(|_| "Could not configure the PostgreSQL snapshot.")?;

    // Fetch one additional row to report truncation without a second database scan.
    let limit = request.limit + 1;
    let mut parameters = request
        .filters
        .iter()
        .map(|filter| &filter.value as &(dyn ToSql + Sync))
        .collect::<Vec<_>>();
    parameters.push(&limit);
    let mut cursor = transaction.query_raw(&statement, parameters).map_err(
        |_| "The read-only SELECT failed. Check names, field types and table permissions.",
    )?;
    let mut records = Vec::new();
    let mut more_rows = false;
    let mut bytes = 0usize;
    while let Some(row) = cursor
        .next()
        .map_err(|_| "The read-only SELECT did not complete.")?
    {
        if records.len() == request.limit as usize {
            more_rows = true;
            break;
        }
        let encoded: &str = row.try_get(0)?;
        bytes += encoded.len();
        if bytes > MAX_OUTPUT {
            return Err("Reduce the selected columns or row limit to keep the PostgreSQL snapshot under 24 MiB.".into());
        }
        records.push(serde_json::from_str::<Value>(encoded)?);
    }
    drop(cursor);
    transaction
        .rollback()
        .map_err(|_| "Could not close the read-only snapshot.")?;
    receipt(
        "postgresql-read-only-select/v1",
        &digest(raw),
        json!({
            "source_label": request.source,
            "schema": request.schema,
            "table": request.table,
            "requested_columns": request.columns,
            "request": serde_json::from_slice::<Value>(raw)?,
            "records": records,
            "row_limit": request.limit,
            "more_rows": more_rows,
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn select_quotes_identifiers_and_binds_filters_and_limit() {
        let request: Request = serde_json::from_value(json!({
            "format": FORMAT,
            "source": "Synthetic SQL control",
            "schema": "sample",
            "table": "rock\"; DROP TABLE assay;--",
            "columns": ["id", "ppm"],
            "filters": [{"column":"name", "value":"test' OR 1=1 --"}],
            "order_by": ["id"],
            "limit": 7,
        }))
        .unwrap();
        let sql = request.statement().unwrap();
        assert!(sql.contains(r#""sample"."rock""; DROP TABLE assay;--""#));
        assert!(
            sql.contains(r#""name"::pg_catalog.text IS NOT DISTINCT FROM $1::pg_catalog.text"#)
        );
        assert!(sql.ends_with("LIMIT $2") && !sql.contains("OR 1=1"));
    }
}

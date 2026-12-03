//! Read an immutable SQLite snapshot and preserve typed values and spatial metadata.

use crate::Result;
use serde_json::Value;
use std::path::Path;

pub(super) fn extract(path: &Path, table: &str, limit: usize, geo: bool) -> Result<Value> {
    if !(1..=10_000).contains(&limit) || table.is_empty() || table.len() > 200 {
        return Err("Choose one table name and a row limit from 1 through 10,000.".into());
    }
    #[cfg(unix)]
    return native::extract(path, table, limit, geo);

    #[cfg(not(unix))]
    {
        let _ = (path, geo);
        Err("The SQLite adapter links the SQLite system library on Unix.".into())
    }
}

#[cfg_attr(not(unix), allow(dead_code))]
pub(super) struct SqlFilter<'a> {
    pub(super) column: &'a str,
    pub(super) value: Option<&'a str>,
}

pub(super) fn extract_select(
    path: &Path,
    table: &str,
    columns: &[String],
    filters: &[SqlFilter<'_>],
    order_by: &[String],
    limit: usize,
) -> Result<Value> {
    if !(1..=10_000).contains(&limit) || table.is_empty() || table.len() > 200 {
        return Err("Choose one table name and a row limit from 1 through 10,000.".into());
    }
    #[cfg(unix)]
    return native::extract_select(path, table, columns, filters, order_by, limit);

    #[cfg(not(unix))]
    {
        let _ = (path, columns, filters, order_by);
        Err("The SQLite adapter links the SQLite system library on Unix.".into())
    }
}

#[cfg(unix)]
mod native {
    use crate::{Result, digest, receipt, source};
    use serde_json::{Value, json};
    use std::{
        ffi::{CStr, CString, c_char, c_int, c_uint, c_void},
        marker::PhantomData,
        path::Path,
        ptr::{self, NonNull},
    };

    type Handle = *mut c_void;

    #[link(name = "sqlite3")]
    unsafe extern "C" {
        fn sqlite3_open_v2(
            name: *const c_char,
            db: *mut Handle,
            flags: c_int,
            vfs: *const c_char,
        ) -> c_int;
        fn sqlite3_close(db: Handle) -> c_int;
        fn sqlite3_deserialize(
            db: Handle,
            schema: *const c_char,
            data: *mut u8,
            size: i64,
            buffer: i64,
            flags: c_uint,
        ) -> c_int;
        fn sqlite3_prepare_v3(
            db: Handle,
            sql: *const c_char,
            len: c_int,
            flags: c_uint,
            stmt: *mut Handle,
            tail: *mut *const c_char,
        ) -> c_int;
        fn sqlite3_finalize(stmt: Handle) -> c_int;
        fn sqlite3_stmt_readonly(stmt: Handle) -> c_int;
        fn sqlite3_bind_text(
            stmt: Handle,
            index: c_int,
            value: *const c_char,
            len: c_int,
            destructor: Option<unsafe extern "C" fn(Handle)>,
        ) -> c_int;
        fn sqlite3_bind_int64(stmt: Handle, index: c_int, value: i64) -> c_int;
        fn sqlite3_step(stmt: Handle) -> c_int;
        fn sqlite3_column_count(stmt: Handle) -> c_int;
        fn sqlite3_column_name(stmt: Handle, index: c_int) -> *const c_char;
        fn sqlite3_column_type(stmt: Handle, index: c_int) -> c_int;
        fn sqlite3_column_int64(stmt: Handle, index: c_int) -> i64;
        fn sqlite3_column_double(stmt: Handle, index: c_int) -> f64;
        fn sqlite3_column_blob(stmt: Handle, index: c_int) -> *const u8;
        fn sqlite3_column_text(stmt: Handle, index: c_int) -> *const u8;
        fn sqlite3_column_bytes(stmt: Handle, index: c_int) -> c_int;
        fn sqlite3_errmsg(db: Handle) -> *const c_char;
        fn sqlite3_libversion() -> *const c_char;
        fn sqlite3_limit(db: Handle, category: c_int, value: c_int) -> c_int;
    }

    const OPEN_MEMORY: c_int = 0x02 | 0x04 | 0x80;
    const DESERIALIZE_READ_ONLY: c_uint = 4;
    const PREPARE_NO_VIRTUAL_TABLE: c_uint = 4;
    const LIMIT_VALUE_BYTES: c_int = 0;
    const ROW: c_int = 100;
    const DONE: c_int = 101;

    struct Database<'a> {
        handle: NonNull<c_void>,
        snapshot: PhantomData<&'a mut [u8]>,
    }

    impl Drop for Database<'_> {
        fn drop(&mut self) {
            unsafe {
                sqlite3_close(self.handle.as_ptr());
            }
        }
    }

    impl<'a> Database<'a> {
        fn open(bytes: &'a mut [u8], size: usize) -> Result<Self> {
            unsafe {
                let mut handle = ptr::null_mut();
                let status =
                    sqlite3_open_v2(c":memory:".as_ptr(), &mut handle, OPEN_MEMORY, ptr::null());
                let db = Self {
                    handle: NonNull::new(handle)
                        .ok_or("SQLite could not allocate a connection.")?,
                    snapshot: PhantomData,
                };
                db.check(status)?;
                db.check(sqlite3_deserialize(
                    handle,
                    c"main".as_ptr(),
                    bytes.as_mut_ptr(),
                    size as i64,
                    bytes.len() as i64,
                    DESERIALIZE_READ_ONLY,
                ))?;
                sqlite3_limit(handle, LIMIT_VALUE_BYTES, 4_000_000);
                Ok(db)
            }
        }

        fn check(&self, status: c_int) -> Result<()> {
            if status == 0 {
                return Ok(());
            }
            let message =
                unsafe { CStr::from_ptr(sqlite3_errmsg(self.handle.as_ptr())) }.to_string_lossy();
            Err(format!("SQLite snapshot error ({status}). {message}").into())
        }

        fn prepare(&self, sql: &str) -> Result<Statement<'_>> {
            let text = CString::new(sql)?;
            let mut statement = ptr::null_mut();
            let mut tail = ptr::null();
            unsafe {
                self.check(sqlite3_prepare_v3(
                    self.handle.as_ptr(),
                    text.as_ptr(),
                    -1,
                    PREPARE_NO_VIRTUAL_TABLE,
                    &mut statement,
                    &mut tail,
                ))?;
                let statement = Statement {
                    db: self,
                    handle: NonNull::new(statement).ok_or("No SQLite statement was prepared.")?,
                };
                if sqlite3_stmt_readonly(statement.handle.as_ptr()) == 0 || *tail != 0 {
                    return Err("The snapshot adapter requires one read-only statement.".into());
                }
                Ok(statement)
            }
        }
    }

    struct Statement<'a> {
        db: &'a Database<'a>,
        handle: NonNull<c_void>,
    }

    impl Drop for Statement<'_> {
        fn drop(&mut self) {
            unsafe {
                sqlite3_finalize(self.handle.as_ptr());
            }
        }
    }

    impl Statement<'_> {
        fn bind_text_at(&self, index: c_int, value: &CStr) -> Result<()> {
            self.db.check(unsafe {
                sqlite3_bind_text(self.handle.as_ptr(), index, value.as_ptr(), -1, None)
            })
        }

        fn bind_null_at(&self, index: c_int) -> Result<()> {
            #[link(name = "sqlite3")]
            unsafe extern "C" {
                fn sqlite3_bind_null(stmt: Handle, index: c_int) -> c_int;
            }
            self.db
                .check(unsafe { sqlite3_bind_null(self.handle.as_ptr(), index) })
        }

        fn bind_table(&self, value: &CStr) -> Result<()> {
            self.bind_text_at(1, value)
        }

        fn next(&self) -> Result<bool> {
            match unsafe { sqlite3_step(self.handle.as_ptr()) } {
                ROW => Ok(true),
                DONE => Ok(false),
                error => self.db.check(error).map(|()| false),
            }
        }

        fn value(&self, index: c_int) -> Result<Value> {
            let stmt = self.handle.as_ptr();
            unsafe {
                let kind = sqlite3_column_type(stmt, index);
                Ok(match kind {
                    1 => json!(sqlite3_column_int64(stmt, index)),
                    2 => {
                        let value = sqlite3_column_double(stmt, index);
                        if !value.is_finite() {
                            return Err("A SQLite floating point value is not finite.".into());
                        }
                        json!(value)
                    }
                    3 | 4 => {
                        let pointer = if kind == 3 {
                            sqlite3_column_text(stmt, index)
                        } else {
                            sqlite3_column_blob(stmt, index)
                        };
                        let length = sqlite3_column_bytes(stmt, index);
                        let bytes = if length > 0 && !pointer.is_null() {
                            std::slice::from_raw_parts(pointer, length as usize)
                        } else {
                            &[]
                        };
                        if kind == 3 {
                            if let Ok(text) = std::str::from_utf8(bytes) {
                                json!(text)
                            } else {
                                json!({"invalid_utf8_hex":hex(bytes)})
                            }
                        } else {
                            json!({"blob_hex":hex(bytes)})
                        }
                    }
                    5 => Value::Null,
                    _ => return Err("Unsupported SQLite storage class.".into()),
                })
            }
        }
    }

    fn hex(bytes: &[u8]) -> String {
        const DIGITS: &[u8] = b"0123456789abcdef";
        let mut text = String::with_capacity(bytes.len() * 2);
        for &byte in bytes {
            text.push(DIGITS[(byte >> 4) as usize] as char);
            text.push(DIGITS[(byte & 15) as usize] as char);
        }
        text
    }

    fn geometry_columns(db: &Database<'_>, name: &CStr) -> Result<Value> {
        let query = db.prepare(concat!(
            "SELECT g.column_name,g.geometry_type_name,g.srs_id,g.z,g.m,s.organization,",
            "s.organization_coordsys_id,s.definition FROM gpkg_geometry_columns g ",
            "LEFT JOIN gpkg_spatial_ref_sys s ON s.srs_id=g.srs_id WHERE g.table_name=?1",
        ))?;
        query.bind_table(name)?;
        let mut columns = Vec::new();
        while query.next()? {
            columns.push(json!({
                "column":query.value(0)?, "geometry_type":query.value(1)?,
                "srs_id":query.value(2)?, "z":query.value(3)?, "m":query.value(4)?,
                "organization":query.value(5)?, "organization_crs_id":query.value(6)?,
                "crs_wkt":query.value(7)?,
            }));
        }
        Ok(Value::Array(columns))
    }

    pub(super) fn extract(path: &Path, table: &str, limit: usize, geo: bool) -> Result<Value> {
        let mut bytes = source(path)?;
        if !bytes.starts_with(b"SQLite format 3\0") || bytes.len() < 100 {
            return Err("Choose a SQLite format 3 file.".into());
        }
        if bytes[18..20] != [1, 1] {
            return Err("Export a complete rollback-journal SQLite snapshot before extracting from a WAL database.".into());
        }
        if geo && &bytes[68..72] != b"GPKG" {
            return Err("Choose a GeoPackage snapshot with the GPKG application ID.".into());
        }
        let input_sha256 = digest(&bytes);
        let size = bytes.len();
        bytes.resize(size + 32, 0);
        let db = Database::open(&mut bytes, size)?;
        let name = CString::new(table)?;
        {
            let tables = db.prepare("SELECT name FROM sqlite_schema WHERE type='table' AND name=?1 AND lower(sql) NOT LIKE 'create virtual table%'")?;
            tables.bind_table(&name)?;
            if !tables.next()? {
                return Err("Select a named physical table in the snapshot.".into());
            }
        }
        let query = db.prepare(&format!(
            "SELECT * FROM \"{}\" LIMIT ?1",
            table.replace('"', "\"\"")
        ))?;
        let handle = query.handle.as_ptr();
        db.check(unsafe { sqlite3_bind_int64(handle, 1, (limit + 1) as i64) })?;
        let count = unsafe { sqlite3_column_count(handle) };
        if !(1..=256).contains(&count) {
            return Err("Select a table with 1–256 columns.".into());
        }
        let columns = (0..count)
            .map(|index| unsafe {
                CStr::from_ptr(sqlite3_column_name(handle, index))
                    .to_string_lossy()
                    .into_owned()
            })
            .collect::<Vec<_>>();
        let mut rows = Vec::new();
        let mut added = 0;
        let mut truncated = false;
        while query.next()? {
            if rows.len() == limit {
                truncated = true;
                break;
            }
            let row = Value::Array(
                (0..count)
                    .map(|index| query.value(index))
                    .collect::<Result<_>>()?,
            );
            added += serde_json::to_vec(&row)?.len();
            if added > 40_000_000 {
                return Err("Choose a smaller row limit for this table.".into());
            }
            rows.push(row);
        }
        let metadata = if geo {
            geometry_columns(&db, &name)?
        } else {
            Value::Null
        };
        let sqlite_version = unsafe { CStr::from_ptr(sqlite3_libversion()) }.to_string_lossy();
        receipt(
            if geo {
                "geopackage-snapshot-attributes-wkb/1"
            } else {
                "sqlite-snapshot/1"
            },
            &input_sha256,
            json!({
                "sqlite_version":sqlite_version, "table":table, "maximum_rows":limit,
                "columns":columns, "rows":rows, "truncated_at_limit":truncated,
                "geometry_columns":metadata,
            }),
        )
    }

    fn quote_ident(ident: &str) -> String {
        format!("\"{}\"", ident.replace('"', "\"\""))
    }

    pub(super) fn extract_select(
        path: &Path,
        table: &str,
        columns: &[String],
        filters: &[super::SqlFilter<'_>],
        order_by: &[String],
        limit: usize,
    ) -> Result<Value> {
        let mut bytes = source(path)?;
        if !bytes.starts_with(b"SQLite format 3\0") || bytes.len() < 100 {
            return Err("Choose a SQLite format 3 file.".into());
        }
        if bytes[18..20] != [1, 1] {
            return Err("Export a complete rollback-journal SQLite snapshot before extracting from a WAL database.".into());
        }
        let input_sha256 = digest(&bytes);
        let size = bytes.len();
        bytes.resize(size + 32, 0);
        let db = Database::open(&mut bytes, size)?;
        let name = CString::new(table)?;
        {
            let tables = db.prepare("SELECT name FROM sqlite_schema WHERE type='table' AND name=?1 AND lower(sql) NOT LIKE 'create virtual table%'")?;
            tables.bind_table(&name)?;
            if !tables.next()? {
                return Err("Select a named physical table in the snapshot.".into());
            }
        }
        let cols_sql = columns
            .iter()
            .map(|c| quote_ident(c))
            .collect::<Vec<_>>()
            .join(", ");
        let mut where_parts = Vec::with_capacity(filters.len());
        let mut bound_cstrs = Vec::new();
        for (idx, f) in filters.iter().enumerate() {
            let p = idx + 1;
            where_parts.push(format!("CAST({} AS TEXT) IS ?{p}", quote_ident(f.column)));
            bound_cstrs.push(
                f.value
                    .map(CString::new)
                    .transpose()
                    .map_err(|_| "Filter value cannot contain NUL.")?,
            );
        }
        let where_clause = if where_parts.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", where_parts.join(" AND "))
        };
        let order_clause = if order_by.is_empty() {
            String::new()
        } else {
            format!(
                " ORDER BY {}",
                order_by
                    .iter()
                    .map(|c| quote_ident(c))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        let limit_param = filters.len() + 1;
        let sql = format!(
            "SELECT {cols_sql} FROM {}{where_clause}{order_clause} LIMIT ?{limit_param}",
            quote_ident(table)
        );
        let query = db.prepare(&sql)?;
        for (idx, val) in bound_cstrs.iter().enumerate() {
            let param_idx = (idx + 1) as c_int;
            match val {
                Some(s) => query.bind_text_at(param_idx, s)?,
                None => query.bind_null_at(param_idx)?,
            }
        }
        let handle = query.handle.as_ptr();
        db.check(unsafe { sqlite3_bind_int64(handle, limit_param as c_int, (limit + 1) as i64) })?;
        let count = unsafe { sqlite3_column_count(handle) };
        let col_names = (0..count)
            .map(|index| unsafe {
                CStr::from_ptr(sqlite3_column_name(handle, index))
                    .to_string_lossy()
                    .into_owned()
            })
            .collect::<Vec<_>>();
        let mut records = Vec::new();
        let mut added = 0usize;
        let mut truncated = false;
        while query.next()? {
            if records.len() == limit {
                truncated = true;
                break;
            }
            let mut obj = serde_json::Map::new();
            for (idx, col) in col_names.iter().enumerate() {
                obj.insert(col.clone(), query.value(idx as c_int)?);
            }
            let val = Value::Object(obj);
            added += serde_json::to_vec(&val)?.len();
            if added > 24 * 1024 * 1024 {
                return Err("Reduce the selected columns or row limit to keep the SQLite snapshot under 24 MiB.".into());
            }
            records.push(val);
        }
        let sqlite_version = unsafe { CStr::from_ptr(sqlite3_libversion()) }.to_string_lossy();
        receipt(
            "sqlite-read-only-select/1",
            &input_sha256,
            json!({
                "sqlite_version": sqlite_version,
                "table": table,
                "columns": col_names,
                "records": records,
                "row_limit": limit,
                "more_rows": truncated,
            }),
        )
    }
}

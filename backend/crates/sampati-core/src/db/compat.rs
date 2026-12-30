//! Dual-backend connection layer: SQLite (default, Community Edition and
//! local development) and PostgreSQL (Enterprise deployments), behind the
//! small subset of the `rusqlite` API the codebase actually uses.
//!
//! Why a compatibility layer instead of rewriting every query: CE core and
//! the EE extensions issue ~700 statements through `Database::lock()`, all
//! written in the SQLite dialect (`?`/`?1` placeholders, `INSERT OR IGNORE`,
//! `BEGIN IMMEDIATE`). This module keeps those call sites unchanged and
//! translates the dialect at the boundary when the backend is PostgreSQL:
//!
//! * `?` / `?N` placeholders become `$N` (outside string literals).
//! * `INSERT OR IGNORE` becomes `INSERT ... ON CONFLICT DO NOTHING`.
//! * `INSERT OR REPLACE` is rejected on PostgreSQL (no faithful generic
//!   translation exists without knowing the conflict target).
//! * `BEGIN IMMEDIATE` becomes `BEGIN`.
//! * `PRAGMA ...` statements are no-ops on PostgreSQL.
//! * `BLOB` columns become `BYTEA` in DDL.
//!
//! Values cross the boundary as [`Value`]. Booleans are stored as integers
//! (0/1) exactly as SQLite does today, so existing `INTEGER` flag columns
//! keep working unchanged on PostgreSQL.

use std::fmt;
use std::sync::Mutex;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

#[derive(Debug)]
pub enum Error {
    Sqlite(rusqlite::Error),
    Postgres(postgres::Error),
    QueryReturnedNoRows,
    InvalidColumnType {
        index: usize,
        expected: &'static str,
        found: String,
    },
    InvalidColumnIndex(usize),
    Unsupported(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Sqlite(e) => write!(f, "{e}"),
            Error::Postgres(e) => match e.as_db_error() {
                Some(db) => write!(
                    f,
                    "PostgreSQL error: {} ({})",
                    db.message(),
                    db.code().code()
                ),
                None => write!(f, "PostgreSQL error: {e}"),
            },
            Error::QueryReturnedNoRows => write!(f, "Query returned no rows"),
            Error::InvalidColumnType {
                index,
                expected,
                found,
            } => write!(
                f,
                "Invalid column type at index {index}: expected {expected}, found {found}"
            ),
            Error::InvalidColumnIndex(i) => write!(f, "Invalid column index {i}"),
            Error::Unsupported(msg) => write!(f, "Unsupported on this backend: {msg}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        match e {
            rusqlite::Error::QueryReturnedNoRows => Error::QueryReturnedNoRows,
            other => Error::Sqlite(other),
        }
    }
}

impl From<postgres::Error> for Error {
    fn from(e: postgres::Error) -> Self {
        Error::Postgres(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Mirror of `rusqlite::OptionalExtension`: turn "no rows" into `None`.
pub trait OptionalExtension<T> {
    fn optional(self) -> Result<Option<T>>;
}

impl<T> OptionalExtension<T> for Result<T> {
    fn optional(self) -> Result<Option<T>> {
        match self {
            Ok(v) => Ok(Some(v)),
            Err(Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e),
        }
    }
}

/// Convert a Rust value into a bindable [`Value`].
pub trait ToValue {
    fn to_value(&self) -> Value;
}

macro_rules! to_value_impl {
    ($($t:ty => $conv:expr),* $(,)?) => {
        $(
            impl ToValue for $t {
                fn to_value(&self) -> Value {
                    let conv: fn(&$t) -> Value = $conv;
                    conv(self)
                }
            }
        )*
    };
}

to_value_impl! {
    str => |v| Value::Text(v.to_string()),
    String => |v| Value::Text(v.clone()),
    i64 => |v| Value::Integer(*v),
    i32 => |v| Value::Integer(*v as i64),
    u32 => |v| Value::Integer(*v as i64),
    usize => |v| Value::Integer(*v as i64),
    f64 => |v| Value::Real(*v),
    bool => |v| Value::Integer(if *v { 1 } else { 0 }),
    Vec<u8> => |v| Value::Blob(v.clone()),
    [u8] => |v| Value::Blob(v.to_vec()),
    Value => |v| v.clone(),
}

impl<T: ToValue> ToValue for Option<T> {
    fn to_value(&self) -> Value {
        match self {
            Some(v) => v.to_value(),
            None => Value::Null,
        }
    }
}

impl<T: ToValue + ?Sized> ToValue for &T {
    fn to_value(&self) -> Value {
        (*self).to_value()
    }
}

/// Parameter list accepted by `execute` / `query_row` / `query_map`.
pub trait Params {
    fn into_values(self) -> Vec<Value>;
}

impl Params for Vec<Value> {
    fn into_values(self) -> Vec<Value> {
        self
    }
}

impl<const N: usize> Params for [Value; N] {
    fn into_values(self) -> Vec<Value> {
        self.into_iter().collect()
    }
}

macro_rules! tuple_params_impl {
    ($($name:ident),+) => {
        impl<$($name: ToValue),+> Params for ($($name,)+) {
            fn into_values(self) -> Vec<Value> {
                #[allow(non_snake_case)]
                let ($($name,)+) = self;
                vec![$($name.to_value()),+]
            }
        }
    };
}

tuple_params_impl!(A);
tuple_params_impl!(A, B);
tuple_params_impl!(A, B, C);
tuple_params_impl!(A, B, C, D);
tuple_params_impl!(A, B, C, D, E);
tuple_params_impl!(A, B, C, D, E, F);
tuple_params_impl!(A, B, C, D, E, F, G);
tuple_params_impl!(A, B, C, D, E, F, G, H);

/// Drop-in replacement for `rusqlite::params!`.
#[macro_export]
macro_rules! params {
    () => {
        Vec::<$crate::db::compat::Value>::new()
    };
    ($($param:expr),+ $(,)?) => {
        vec![$($crate::db::compat::ToValue::to_value(&$param)),+]
    };
}

pub use crate::params;

/// Convert a stored [`Value`] into the type a call site asked for.
pub trait FromValue: Sized {
    fn from_value(value: &Value, index: usize) -> Result<Self>;
}

fn type_name(v: &Value) -> String {
    match v {
        Value::Null => "NULL".into(),
        Value::Integer(_) => "INTEGER".into(),
        Value::Real(_) => "REAL".into(),
        Value::Text(_) => "TEXT".into(),
        Value::Blob(_) => "BLOB".into(),
    }
}

impl FromValue for String {
    fn from_value(value: &Value, index: usize) -> Result<Self> {
        match value {
            Value::Text(s) => Ok(s.clone()),
            other => Err(Error::InvalidColumnType {
                index,
                expected: "TEXT",
                found: type_name(other),
            }),
        }
    }
}

impl FromValue for i64 {
    fn from_value(value: &Value, index: usize) -> Result<Self> {
        match value {
            Value::Integer(i) => Ok(*i),
            Value::Real(r) => Ok(*r as i64),
            other => Err(Error::InvalidColumnType {
                index,
                expected: "INTEGER",
                found: type_name(other),
            }),
        }
    }
}

impl FromValue for i32 {
    fn from_value(value: &Value, index: usize) -> Result<Self> {
        Ok(i64::from_value(value, index)? as i32)
    }
}

impl FromValue for u32 {
    fn from_value(value: &Value, index: usize) -> Result<Self> {
        Ok(i64::from_value(value, index)? as u32)
    }
}

impl FromValue for usize {
    fn from_value(value: &Value, index: usize) -> Result<Self> {
        Ok(i64::from_value(value, index)? as usize)
    }
}

impl FromValue for f64 {
    fn from_value(value: &Value, index: usize) -> Result<Self> {
        match value {
            Value::Real(r) => Ok(*r),
            Value::Integer(i) => Ok(*i as f64),
            other => Err(Error::InvalidColumnType {
                index,
                expected: "REAL",
                found: type_name(other),
            }),
        }
    }
}

impl FromValue for bool {
    fn from_value(value: &Value, index: usize) -> Result<Self> {
        Ok(i64::from_value(value, index)? != 0)
    }
}

impl FromValue for Vec<u8> {
    fn from_value(value: &Value, index: usize) -> Result<Self> {
        match value {
            Value::Blob(b) => Ok(b.clone()),
            Value::Text(s) => Ok(s.as_bytes().to_vec()),
            other => Err(Error::InvalidColumnType {
                index,
                expected: "BLOB",
                found: type_name(other),
            }),
        }
    }
}

impl<T: FromValue> FromValue for Option<T> {
    fn from_value(value: &Value, index: usize) -> Result<Self> {
        match value {
            Value::Null => Ok(None),
            other => Ok(Some(T::from_value(other, index)?)),
        }
    }
}

impl FromValue for Value {
    fn from_value(value: &Value, _index: usize) -> Result<Self> {
        Ok(value.clone())
    }
}

/// One result row, values already materialised. The lifetime mirrors
/// rusqlite's `Row<'_>` so existing decoder signatures keep compiling.
pub struct Row<'a> {
    values: Vec<Value>,
    _marker: std::marker::PhantomData<&'a ()>,
}

impl Row<'_> {
    fn new(values: Vec<Value>) -> Self {
        Self {
            values,
            _marker: std::marker::PhantomData,
        }
    }
}

/// Column index accepted by [`Row::get`], mirroring rusqlite's
/// `get::<_, T>(index)` call shape used across the codebase.
pub trait RowIndex {
    fn as_index(self) -> usize;
}

impl RowIndex for usize {
    fn as_index(self) -> usize {
        self
    }
}

impl RowIndex for i32 {
    fn as_index(self) -> usize {
        self as usize
    }
}

impl Row<'_> {
    pub fn get<I: RowIndex, T: FromValue>(&self, index: I) -> Result<T> {
        let index = index.as_index();
        let value = self
            .values
            .get(index)
            .ok_or(Error::InvalidColumnIndex(index))?;
        T::from_value(value, index)
    }
}

/// Iterator over mapped rows, mirroring `rusqlite::MappedRows`.
pub struct MappedRows<T> {
    inner: std::vec::IntoIter<Result<T>>,
}

impl<T> Iterator for MappedRows<T> {
    type Item = Result<T>;
    fn next(&mut self) -> Option<Self::Item> {
        self.inner.next()
    }
}

enum PgRequest {
    Execute {
        sql: String,
        values: Vec<Value>,
        reply: std::sync::mpsc::Sender<Result<usize>>,
    },
    Batch {
        sql: String,
        reply: std::sync::mpsc::Sender<Result<()>>,
    },
    Query {
        sql: String,
        values: Vec<Value>,
        reply: std::sync::mpsc::Sender<Result<Vec<Vec<Value>>>>,
    },
}

enum Backend {
    Sqlite(rusqlite::Connection),
    /// The synchronous `postgres` client blocks on its own runtime, so it
    /// cannot be called from async handler threads ("Cannot start a
    /// runtime from within a runtime"). It lives on a dedicated worker
    /// thread; requests are serialised through the channel, matching the
    /// single-connection semantics the codebase already assumes.
    Postgres(Mutex<std::sync::mpsc::Sender<PgRequest>>),
}

fn pg_worker(mut client: postgres::Client, rx: std::sync::mpsc::Receiver<PgRequest>) {
    while let Ok(req) = rx.recv() {
        match req {
            PgRequest::Execute { sql, values, reply } => {
                let boxed: Vec<Box<dyn postgres::types::ToSql + Sync>> =
                    values.iter().map(value_to_pg).collect();
                let refs: Vec<&(dyn postgres::types::ToSql + Sync)> =
                    boxed.iter().map(|b| b.as_ref()).collect();
                let result = client
                    .execute(sql.as_str(), &refs[..])
                    .map(|n| n as usize)
                    .map_err(Error::from);
                let _ = reply.send(result);
            }
            PgRequest::Batch { sql, reply } => {
                let result = client.batch_execute(&sql).map_err(Error::from);
                let _ = reply.send(result);
            }
            PgRequest::Query { sql, values, reply } => {
                let boxed: Vec<Box<dyn postgres::types::ToSql + Sync>> =
                    values.iter().map(value_to_pg).collect();
                let refs: Vec<&(dyn postgres::types::ToSql + Sync)> =
                    boxed.iter().map(|b| b.as_ref()).collect();
                let result = client
                    .query(sql.as_str(), &refs[..])
                    .map(|rows| rows.iter().map(pg_row_values).collect())
                    .map_err(Error::from);
                let _ = reply.send(result);
            }
        }
    }
}

/// A database connection on either backend. All methods take `&self`;
/// `Database` already serialises access behind its own mutex, and the
/// PostgreSQL client carries an interior mutex for its `&mut` API.
pub struct Connection {
    backend: Backend,
}

impl Connection {
    /// Open a SQLite database file (Community Edition default backend).
    pub fn open(path: &std::path::Path) -> Result<Self> {
        Ok(Self::from_sqlite(rusqlite::Connection::open(path)?))
    }

    pub fn open_in_memory() -> Result<Self> {
        Ok(Self::from_sqlite(rusqlite::Connection::open_in_memory()?))
    }

    pub fn from_sqlite(conn: rusqlite::Connection) -> Self {
        Self {
            backend: Backend::Sqlite(conn),
        }
    }

    pub fn from_postgres(client: postgres::Client) -> Self {
        let (tx, rx) = std::sync::mpsc::channel::<PgRequest>();
        std::thread::Builder::new()
            .name("sampati-postgres".into())
            .spawn(move || pg_worker(client, rx))
            .expect("failed spawning PostgreSQL worker thread");
        Self {
            backend: Backend::Postgres(Mutex::new(tx)),
        }
    }

    fn pg_send<T>(
        &self,
        make: impl FnOnce(std::sync::mpsc::Sender<Result<T>>) -> PgRequest,
    ) -> Result<T> {
        let Backend::Postgres(tx) = &self.backend else {
            unreachable!("pg_send on non-Postgres backend")
        };
        let (reply_tx, reply_rx) = std::sync::mpsc::channel();
        tx.lock()
            .expect("postgres channel mutex poisoned")
            .send(make(reply_tx))
            .map_err(|_| Error::Unsupported("PostgreSQL worker thread stopped".into()))?;
        reply_rx
            .recv()
            .map_err(|_| Error::Unsupported("PostgreSQL worker thread stopped".into()))?
    }

    /// SQLite PRAGMA write; a no-op on PostgreSQL.
    pub fn pragma_update(&self, _schema: Option<&str>, name: &str, value: i64) -> Result<()> {
        match &self.backend {
            Backend::Sqlite(conn) => Ok(conn.pragma_update(None, name, value)?),
            Backend::Postgres(_) => Ok(()),
        }
    }

    pub fn is_postgres(&self) -> bool {
        matches!(self.backend, Backend::Postgres(_))
    }

    pub fn execute(&self, sql: &str, params: impl Params) -> Result<usize> {
        let values = params.into_values();
        match &self.backend {
            Backend::Sqlite(conn) => {
                let refs: Vec<&dyn rusqlite::ToSql> =
                    values.iter().map(|v| v as &dyn rusqlite::ToSql).collect();
                Ok(conn.execute(sql, rusqlite::params_from_iter(refs))?)
            }
            Backend::Postgres(_) => {
                let translated = translate_sql(sql)?;
                if translated.trim().is_empty() {
                    return Ok(0);
                }
                self.pg_send(|reply| PgRequest::Execute {
                    sql: translated,
                    values,
                    reply,
                })
            }
        }
    }

    pub fn execute_batch(&self, sql: &str) -> Result<()> {
        match &self.backend {
            Backend::Sqlite(conn) => Ok(conn.execute_batch(sql)?),
            Backend::Postgres(_) => {
                let translated = translate_sql(sql)?;
                if translated.trim().is_empty() {
                    return Ok(());
                }
                self.pg_send(|reply| PgRequest::Batch {
                    sql: translated,
                    reply,
                })
            }
        }
    }

    pub fn query_row<T, F>(&self, sql: &str, params: impl Params, f: F) -> Result<T>
    where
        F: FnOnce(&Row) -> Result<T>,
    {
        let rows = self.query_values(sql, params.into_values())?;
        let first = rows.into_iter().next().ok_or(Error::QueryReturnedNoRows)?;
        f(&Row::new(first))
    }

    /// Begin a transaction, mirroring rusqlite's `unchecked_transaction`
    /// (the caller already holds the Database mutex, so no other writer
    /// can interleave). Rollback happens on drop if not committed.
    pub fn unchecked_transaction(&self) -> Result<Transaction<'_>> {
        self.execute_batch("BEGIN IMMEDIATE")?;
        Ok(Transaction {
            conn: self,
            finished: false,
        })
    }

    pub fn prepare(&self, sql: &str) -> Result<Statement<'_>> {
        Ok(Statement {
            conn: self,
            sql: sql.to_string(),
        })
    }

    fn query_values(&self, sql: &str, values: Vec<Value>) -> Result<Vec<Vec<Value>>> {
        match &self.backend {
            Backend::Sqlite(conn) => {
                let refs: Vec<&dyn rusqlite::ToSql> =
                    values.iter().map(|v| v as &dyn rusqlite::ToSql).collect();
                let mut stmt = conn.prepare(sql)?;
                let column_count = stmt.column_count();
                let rows = stmt.query_map(rusqlite::params_from_iter(refs), |row| {
                    let mut out = Vec::with_capacity(column_count);
                    for i in 0..column_count {
                        out.push(row.get::<_, rusqlite::types::Value>(i)?);
                    }
                    Ok(out)
                })?;
                let mut result = Vec::new();
                for row in rows {
                    result.push(row?.into_iter().map(Value::from).collect());
                }
                Ok(result)
            }
            Backend::Postgres(_) => {
                // PRAGMA table_info(<table>) -> information_schema lookup
                // returning (cid, name) rows like SQLite.
                let trimmed = sql.trim();
                if trimmed
                    .to_ascii_lowercase()
                    .starts_with("pragma table_info(")
                {
                    let rest = &trimmed["pragma table_info(".len()..];
                    let table = rest.trim_end_matches([')', ';', ' ']).trim().to_string();
                    return self.pg_send(|reply| PgRequest::Query {
                        sql: "SELECT ordinal_position - 1, column_name FROM information_schema.columns \
                              WHERE table_schema = current_schema() AND table_name = $1 \
                              ORDER BY ordinal_position"
                            .to_string(),
                        values: vec![Value::Text(table)],
                        reply,
                    });
                }
                let translated = translate_sql(sql)?;
                if translated.trim().is_empty() {
                    return Ok(Vec::new());
                }
                self.pg_send(|reply| PgRequest::Query {
                    sql: translated,
                    values,
                    reply,
                })
            }
        }
    }
}

pub struct Statement<'c> {
    conn: &'c Connection,
    sql: String,
}

impl Statement<'_> {
    pub fn query_map<T, F>(&mut self, params: impl Params, mut f: F) -> Result<MappedRows<T>>
    where
        F: FnMut(&Row) -> Result<T>,
    {
        let rows = self.conn.query_values(&self.sql, params.into_values())?;
        let mapped: Vec<Result<T>> = rows
            .into_iter()
            .map(|values| f(&Row::new(values)))
            .collect();
        Ok(MappedRows {
            inner: mapped.into_iter(),
        })
    }

    pub fn execute(&mut self, params: impl Params) -> Result<usize> {
        self.conn.execute(&self.sql, params)
    }
}

impl From<rusqlite::types::Value> for Value {
    fn from(v: rusqlite::types::Value) -> Self {
        match v {
            rusqlite::types::Value::Null => Value::Null,
            rusqlite::types::Value::Integer(i) => Value::Integer(i),
            rusqlite::types::Value::Real(r) => Value::Real(r),
            rusqlite::types::Value::Text(s) => Value::Text(s),
            rusqlite::types::Value::Blob(b) => Value::Blob(b),
        }
    }
}

impl rusqlite::ToSql for Value {
    fn to_sql(&self) -> rusqlite::Result<rusqlite::types::ToSqlOutput<'_>> {
        Ok(match self {
            Value::Null => rusqlite::types::ToSqlOutput::from(rusqlite::types::Null),
            Value::Integer(i) => rusqlite::types::ToSqlOutput::from(*i),
            Value::Real(r) => rusqlite::types::ToSqlOutput::from(*r),
            Value::Text(s) => rusqlite::types::ToSqlOutput::from(s.as_str()),
            Value::Blob(b) => rusqlite::types::ToSqlOutput::from(b.as_slice()),
        })
    }
}

fn value_to_pg(value: &Value) -> Box<dyn postgres::types::ToSql + Sync> {
    match value {
        Value::Null => Box::new(Option::<String>::None),
        // Schema flag/count columns are INTEGER (int4) and REAL (float4),
        // mirroring SQLite. The postgres driver refuses to serialise an
        // int8/float8 parameter into those columns, so narrow when the
        // value fits; PostgreSQL casts in comparisons either way.
        Value::Integer(i) => match i32::try_from(*i) {
            Ok(v) => Box::new(v),
            Err(_) => Box::new(*i),
        },
        Value::Real(r) => Box::new(*r as f32),
        Value::Text(s) => Box::new(s.clone()),
        Value::Blob(b) => Box::new(b.clone()),
    }
}

fn pg_row_values(row: &postgres::Row) -> Vec<Value> {
    row.columns()
        .iter()
        .enumerate()
        .map(|(i, col)| {
            use postgres::types::Type;
            match *col.type_() {
                Type::BOOL => match row.get::<_, Option<bool>>(i) {
                    Some(b) => Value::Integer(if b { 1 } else { 0 }),
                    None => Value::Null,
                },
                Type::INT2 => opt(row.get::<_, Option<i16>>(i).map(|v| v as i64)),
                Type::INT4 => opt(row.get::<_, Option<i32>>(i).map(|v| v as i64)),
                Type::INT8 => opt(row.get::<_, Option<i64>>(i)),
                Type::FLOAT4 => opt_real(row.get::<_, Option<f32>>(i).map(|v| v as f64)),
                Type::FLOAT8 => opt_real(row.get::<_, Option<f64>>(i)),
                Type::BYTEA => match row.get::<_, Option<Vec<u8>>>(i) {
                    Some(b) => Value::Blob(b),
                    None => Value::Null,
                },
                _ => match row.get::<_, Option<String>>(i) {
                    Some(s) => Value::Text(s),
                    None => Value::Null,
                },
            }
        })
        .collect()
}

fn opt(v: Option<i64>) -> Value {
    v.map(Value::Integer).unwrap_or(Value::Null)
}

fn opt_real(v: Option<f64>) -> Value {
    v.map(Value::Real).unwrap_or(Value::Null)
}

/// Translate the SQLite dialect used across CE/EE into PostgreSQL.
/// Deliberately conservative: anything it cannot translate faithfully is
/// an error, never a silent rewrite.
pub fn translate_sql(sql: &str) -> Result<String> {
    let trimmed = sql.trim();
    if trimmed.to_ascii_uppercase().starts_with("PRAGMA") {
        return Ok(String::new());
    }
    let upper = trimmed.to_ascii_uppercase();
    if upper.starts_with("INSERT OR REPLACE") {
        return Err(Error::Unsupported(
            "INSERT OR REPLACE has no generic PostgreSQL translation; \
             rewrite with an explicit ON CONFLICT target"
                .into(),
        ));
    }
    let mut out = String::with_capacity(sql.len() + 32);
    let mut chars = sql.chars().peekable();
    let mut in_string = false;
    let mut next_param = 0usize;
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            if c == '\'' {
                if chars.peek() == Some(&'\'') {
                    out.push(chars.next().unwrap());
                } else {
                    in_string = false;
                }
            }
            continue;
        }
        match c {
            '\'' => {
                in_string = true;
                out.push(c);
            }
            '?' => {
                let mut digits = String::new();
                while let Some(d) = chars.peek() {
                    if d.is_ascii_digit() {
                        digits.push(chars.next().unwrap());
                    } else {
                        break;
                    }
                }
                let n = if digits.is_empty() {
                    next_param += 1;
                    next_param
                } else {
                    digits.parse::<usize>().unwrap_or(0)
                };
                out.push_str(&format!("${n}"));
            }
            _ => out.push(c),
        }
    }
    let mut result = out;
    // Keyword rewrites. These run on the whole statement; the codebase
    // does not use these phrases inside string literals.
    result = replace_case_insensitive(&result, "BEGIN IMMEDIATE", "BEGIN");
    // `(?1 IS NULL OR col = ?1)` optional-filter idiom: PostgreSQL cannot
    // infer the parameter type from IS NULL alone. Every such parameter
    // in the codebase is text, so cast that occurrence.
    result = cast_is_null_params(&result);
    result = replace_case_insensitive(&result, " BLOB", " BYTEA");
    if upper.starts_with("INSERT OR IGNORE") {
        result = replace_case_insensitive(&result, "INSERT OR IGNORE", "INSERT");
        let trimmed_end = result.trim_end().trim_end_matches(';');
        result = format!("{trimmed_end} ON CONFLICT DO NOTHING");
    }
    Ok(result)
}

fn cast_is_null_params(sql: &str) -> String {
    let upper = sql.to_ascii_uppercase();
    let mut out = String::with_capacity(sql.len() + 16);
    let mut rest = sql;
    let mut rest_upper = upper.as_str();
    while let Some(pos) = rest_upper.find(" IS NULL") {
        // Walk back over the $n placeholder immediately before it.
        let before = &rest[..pos];
        let digits_start = before
            .rfind(|c: char| !c.is_ascii_digit())
            .map(|i| i + 1)
            .unwrap_or(0);
        if digits_start > 0 && before[..digits_start].ends_with('$') {
            out.push_str(before);
            out.push_str("::text");
        } else {
            out.push_str(before);
        }
        out.push_str(&rest[pos..pos + " IS NULL".len()]);
        rest = &rest[pos + " IS NULL".len()..];
        rest_upper = &rest_upper[pos + " IS NULL".len()..];
    }
    out.push_str(rest);
    out
}

fn replace_case_insensitive(haystack: &str, needle: &str, replacement: &str) -> String {
    let hay_upper = haystack.to_ascii_uppercase();
    let needle_upper = needle.to_ascii_uppercase();
    let mut out = String::with_capacity(haystack.len());
    let mut start = 0;
    while let Some(pos) = hay_upper[start..].find(&needle_upper) {
        let abs = start + pos;
        out.push_str(&haystack[start..abs]);
        out.push_str(replacement);
        start = abs + needle.len();
    }
    out.push_str(&haystack[start..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_placeholders() {
        assert_eq!(
            translate_sql("SELECT * FROM t WHERE a = ? AND b = ?").unwrap(),
            "SELECT * FROM t WHERE a = $1 AND b = $2"
        );
        assert_eq!(
            translate_sql("INSERT INTO t VALUES (?1, ?2, ?1)").unwrap(),
            "INSERT INTO t VALUES ($1, $2, $1)"
        );
        assert_eq!(translate_sql("SELECT '?' , ?").unwrap(), "SELECT '?' , $1");
    }

    #[test]
    fn translates_insert_or_ignore_and_begin() {
        assert_eq!(
            translate_sql("INSERT OR IGNORE INTO t (a) VALUES (?)").unwrap(),
            "INSERT INTO t (a) VALUES ($1) ON CONFLICT DO NOTHING"
        );
        assert_eq!(translate_sql("BEGIN IMMEDIATE").unwrap(), "BEGIN");
        assert_eq!(translate_sql("PRAGMA user_version").unwrap(), "");
    }

    #[test]
    fn rejects_insert_or_replace() {
        assert!(translate_sql("INSERT OR REPLACE INTO t VALUES (?)").is_err());
    }
}

/// Transaction handle returned by [`Connection::unchecked_transaction`].
/// Dereferences to the connection so existing `&Connection` helpers accept
/// `&tx` unchanged.
pub struct Transaction<'c> {
    conn: &'c Connection,
    finished: bool,
}

impl Transaction<'_> {
    pub fn commit(mut self) -> Result<()> {
        self.conn.execute_batch("COMMIT")?;
        self.finished = true;
        Ok(())
    }

    pub fn rollback(mut self) -> Result<()> {
        self.conn.execute_batch("ROLLBACK")?;
        self.finished = true;
        Ok(())
    }
}

impl std::ops::Deref for Transaction<'_> {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        self.conn
    }
}

impl Drop for Transaction<'_> {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.conn.execute_batch("ROLLBACK");
        }
    }
}

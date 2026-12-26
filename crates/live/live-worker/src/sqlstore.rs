//! The event log in SQLite reached through [`Sql`]: the same tables and
//! statements as the SQLite store on a machine (`live_server::sql`). In
//! the Worker that is the `LiveHub` Durable Object's own storage
//! (`dosql`); in the tests here it is SQLite through sqlx, so the store is
//! tested against the shared store tests and the machine's own SQLite
//! store. Any other SQLite behind an atomic batch (D1) fits the same trait.
//!
//! An append reads the streams' heads, checks them, then writes every row
//! in one atomic batch. That is safe only with one writer: the hub, which
//! holds this store and appends one call at a time (`writer`).

use std::sync::Arc;

use async_trait::async_trait;
use live_proto::sign::chain_hash;
use live_server::sql;
use live_server::store::{
    BatchDecoder, BatchRows, EventStore, TitleBlobStore, UsageStore, ImportCheck, NewEvent, Query, RecordedEvent, StoreError,
    UsageRow, Wake,
};
use serde_json::Value;
use tokio::sync::{Mutex, watch};

/// A bound parameter.
#[derive(Debug, Clone, PartialEq)]
pub enum Param {
    Null,
    Int(i64),
    Text(String),
    Bytes(Vec<u8>),
}

impl From<&str> for Param {
    fn from(s: &str) -> Self {
        Param::Text(s.to_string())
    }
}

impl From<String> for Param {
    fn from(s: String) -> Self {
        Param::Text(s)
    }
}

impl From<u64> for Param {
    fn from(n: u64) -> Self {
        Param::Int(i64::try_from(n).unwrap_or(i64::MAX))
    }
}

impl<T: Into<Param>> From<Option<T>> for Param {
    fn from(v: Option<T>) -> Self {
        v.map_or(Param::Null, Into::into)
    }
}

/// A row, by column name. Integers may come back as JSON floats (from
/// JavaScript's numbers) and blobs as arrays of byte values.
pub type Row = serde_json::Map<String, Value>;

/// A statement and its parameters.
pub type Statement = (&'static str, Vec<Param>);

/// What the store needs of a database.
#[async_trait]
pub trait Sql: Send + Sync + 'static {
    /// Every row `sql` returns.
    async fn all(&self, sql: &str, params: Vec<Param>) -> Result<Vec<Row>, StoreError>;
    /// The statements in order, all or none; each one's rows.
    async fn batch(&self, statements: Vec<Statement>) -> Result<Vec<Vec<Row>>, StoreError>;
    /// Runs a script of statements without parameters (the schema).
    async fn script(&self, sql: &str) -> Result<(), StoreError>;
}

/// A script's statements, one by one, without its comments: JavaScript's
/// SQLite bindings prepare one statement at a time.
pub fn script_statements(script: &str) -> Vec<String> {
    let code: String = script
        .lines()
        .map(|l| l.split_once("--").map_or(l, |(code, _)| code))
        .collect::<Vec<_>>()
        .join("\n");
    code.split(';')
        .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|s| !s.is_empty())
        .collect()
}

pub struct SqlStore<S> {
    sql: S,
    /// One append or import at a time (see the module's docs).
    writer: Mutex<()>,
    head: watch::Sender<u64>,
}

fn corrupt(position: u64, reason: impl Into<String>) -> StoreError {
    StoreError::Corrupt {
        position,
        reason: reason.into(),
    }
}

/// An integer column, whether it came back as an integer or a float.
fn int(row: &Row, column: &str) -> Option<u64> {
    let v = row.get(column)?;
    v.as_u64().or_else(|| {
        v.as_f64()
            .filter(|f| *f >= 0.0 && f.fract() == 0.0)
            .map(|f| f as u64)
    })
}

/// A signed integer column (a usage counter may go down), as [`int`] reads.
fn signed(row: &Row, column: &str) -> Option<i64> {
    let v = row.get(column)?;
    v.as_i64()
        .or_else(|| v.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64))
}

/// The first column of the first row, as an integer (`coalesce(max(..))`).
fn scalar(rows: &[Row]) -> u64 {
    rows.first()
        .and_then(|r| r.values().next())
        .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f as u64)))
        .unwrap_or(0)
}

fn text<'r>(row: &'r Row, column: &str) -> Option<&'r str> {
    row.get(column)?.as_str()
}

/// A blob column: an array of byte values (or, from a store that could,
/// text).
fn bytes(v: &Value) -> Option<Vec<u8>> {
    match v {
        Value::Array(items) => items
            .iter()
            .map(|b| b.as_u64().and_then(|b| u8::try_from(b).ok()))
            .collect(),
        Value::String(s) => Some(s.as_bytes().to_vec()),
        _ => None,
    }
}

fn decode(row: &Row, batches: &mut BatchDecoder) -> Result<RecordedEvent, StoreError> {
    let position = int(row, "position").ok_or_else(|| corrupt(0, "a row without a position"))?;
    let jws = text(row, "jws").ok_or_else(|| corrupt(position, "no jws"))?;
    let index = int(row, "jws_index").map(|i| i as usize);
    let e = batches
        .decode(jws, index)
        .map_err(|e| corrupt(position, e.to_string()))?;
    Ok(RecordedEvent {
        position,
        version: int(row, "version").ok_or_else(|| corrupt(position, "no version"))?,
        hash: text(row, "hash")
            .ok_or_else(|| corrupt(position, "no hash"))?
            .to_string(),
        jws: e.jws,
        jws_index: e.jws_index,
        body: e.body,
    })
}

/// An event row's parameters after its position: stream, version, type,
/// data, at, author, kid, jws, jws_index, hash, batch.
fn event_params(
    e: &NewEvent,
    version: u64,
    hash: &str,
    jws: &str,
    batch: Option<String>,
) -> Vec<Param> {
    let b = &e.body;
    vec![
        b.stream.as_str().into(),
        version.into(),
        b.kind.as_str().into(),
        b.data.to_string().into(),
        b.at.as_str().into(),
        b.author.as_str().into(),
        b.kid.as_str().into(),
        jws.into(),
        e.jws_index.map(|i| i as u64).into(),
        hash.into(),
        batch.into(),
    ]
}

impl<S: Sql> SqlStore<S> {
    /// Creates the tables if missing and reads the head.
    pub async fn open(sql: S) -> Result<Self, StoreError> {
        sql.script(sql::SCHEMA).await?;
        let head = scalar(&sql.all(sql::HEAD, vec![]).await?);
        Ok(SqlStore {
            sql,
            writer: Mutex::new(()),
            head: watch::channel(head).0,
        })
    }

    /// `stream`'s next version and last hash.
    async fn stream_head(&self, stream: &str) -> Result<(u64, Option<String>), StoreError> {
        let rows = self.sql.all(sql::STREAM_HEAD, vec![stream.into()]).await?;
        Ok(rows.first().map_or((0, None), |r| {
            (
                int(r, "version").unwrap_or(0) + 1,
                text(r, "hash").map(str::to_string),
            )
        }))
    }

    /// The `batches` row an event needs first, if any, and its row's `jws`
    /// and `batch` columns.
    fn jws_columns(
        rows: &mut BatchRows,
        e: &NewEvent,
        statements: &mut Vec<Statement>,
    ) -> (String, Option<String>) {
        match rows.key(&e.jws, e.jws_index) {
            None => (e.jws.to_string(), None),
            Some((key, first)) => {
                if first {
                    statements.push((
                        sql::INSERT_BATCH,
                        vec![key.as_str().into(), (*e.jws).into()],
                    ));
                }
                (String::new(), Some(key))
            }
        }
    }

    fn woke(&self, position: u64) {
        self.head.send_if_modified(|h| {
            let grew = position > *h;
            *h = (*h).max(position);
            grew
        });
    }
}

struct SqlWake(watch::Receiver<u64>);

#[async_trait]
impl Wake for SqlWake {
    async fn wait(&mut self) {
        if self.0.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

#[async_trait]
impl<S: Sql> EventStore for SqlStore<S> {
    fn kind(&self) -> &'static str {
        "sql"
    }

    async fn append(
        &self,
        events: Vec<NewEvent>,
        expect: &[(String, u64)],
    ) -> Result<Vec<RecordedEvent>, StoreError> {
        let _writer = self.writer.lock().await;
        let mut heads = std::collections::HashMap::new();
        let streams = expect
            .iter()
            .map(|(s, _)| s.clone())
            .chain(events.iter().map(|e| e.body.stream.clone()));
        for stream in streams {
            if let std::collections::hash_map::Entry::Vacant(v) = heads.entry(stream) {
                let head = self.stream_head(v.key()).await?;
                v.insert(head);
            }
        }
        for (stream, expected) in expect {
            let actual = heads[stream].0;
            if actual != *expected {
                return Err(StoreError::Conflict {
                    stream: stream.clone(),
                    expected: *expected,
                    actual,
                });
            }
        }
        let mut statements = Vec::new();
        let mut inserts = Vec::new();
        let mut rows = BatchRows::default();
        let mut placed = Vec::with_capacity(events.len());
        for e in &events {
            let head = heads.get_mut(&e.body.stream).expect("read above");
            let (version, hash) = (head.0, chain_hash(head.1.as_deref(), &e.jws));
            let (jws, batch) = Self::jws_columns(&mut rows, e, &mut statements);
            inserts.push(statements.len());
            statements.push((
                sql::INSERT_EVENT,
                event_params(e, version, &hash, &jws, batch),
            ));
            *head = (version + 1, Some(hash.clone()));
            placed.push((version, hash));
        }
        let results = self.sql.batch(statements).await?;
        let mut out = Vec::with_capacity(events.len());
        for ((e, (version, hash)), i) in events.into_iter().zip(placed).zip(inserts) {
            let position = results
                .get(i)
                .and_then(|r| r.first())
                .and_then(|r| int(r, "position"))
                .ok_or_else(|| StoreError::Backend("an insert returned no position".into()))?;
            out.push(RecordedEvent {
                position,
                version,
                hash,
                jws: e.jws,
                jws_index: e.jws_index,
                body: e.body,
            });
        }
        if let Some(last) = out.last() {
            self.woke(last.position);
        }
        Ok(out)
    }

    async fn read(&self, q: &Query) -> Result<Vec<RecordedEvent>, StoreError> {
        let rows = self
            .sql
            .all(
                sql::READ,
                vec![
                    q.after.into(),
                    q.stream.clone().into(),
                    sql::json_list(&q.types).into(),
                    (q.limit as u64).into(),
                    sql::json_list(&q.exclude).into(),
                ],
            )
            .await?;
        let mut batches = BatchDecoder::default();
        rows.iter().map(|row| decode(row, &mut batches)).collect()
    }

    async fn head(&self) -> Result<u64, StoreError> {
        Ok(scalar(&self.sql.all(sql::HEAD, vec![]).await?))
    }

    async fn load_checkpoint(&self, name: &str) -> Result<Option<u64>, StoreError> {
        let rows = self
            .sql
            .all(sql::LOAD_CHECKPOINT, vec![name.into()])
            .await?;
        Ok(rows.first().and_then(|r| int(r, "position")))
    }

    async fn save_checkpoint(&self, name: &str, position: u64) -> Result<(), StoreError> {
        self.sql
            .all(sql::SAVE_CHECKPOINT, vec![name.into(), position.into()])
            .await?;
        Ok(())
    }

    async fn wake(&self) -> Result<Box<dyn Wake>, StoreError> {
        Ok(Box::new(SqlWake(self.head.subscribe())))
    }

    async fn import(&self, events: &[RecordedEvent]) -> Result<(), StoreError> {
        let Some(last) = events.last().map(|e| e.position) else {
            return Ok(());
        };
        let _writer = self.writer.lock().await;
        let mut check = ImportCheck::new(self.head().await?);
        let mut statements = Vec::new();
        let mut rows = BatchRows::default();
        for e in events {
            if !check.knows(&e.body.stream) {
                let (next, hash) = self.stream_head(&e.body.stream).await?;
                check.seed(&e.body.stream, next, hash);
            }
            check.check(e)?;
            let new = NewEvent {
                jws: Arc::clone(&e.jws),
                jws_index: e.jws_index,
                body: e.body.clone(),
            };
            let (jws, batch) = Self::jws_columns(&mut rows, &new, &mut statements);
            let mut params = vec![e.position.into()];
            params.extend(event_params(&new, e.version, &e.hash, &jws, batch));
            statements.push((sql::IMPORT_EVENT, params));
        }
        self.sql.batch(statements).await?;
        self.woke(last);
        Ok(())
    }

    async fn checkpoints(&self) -> Result<Vec<(String, u64)>, StoreError> {
        let rows = self.sql.all(sql::CHECKPOINTS, vec![]).await?;
        Ok(rows
            .iter()
            .filter_map(|r| Some((text(r, "name")?.to_string(), int(r, "position")?)))
            .collect())
    }
}

#[async_trait]
impl<S: Sql> TitleBlobStore for SqlStore<S> {
    async fn put_blob(&self, sha256: &str, bytes: &[u8]) -> Result<(), StoreError> {
        self.sql
            .all(
                sql::PUT_BLOB,
                vec![sha256.into(), Param::Bytes(bytes.to_vec())],
            )
            .await?;
        Ok(())
    }

    async fn blob(&self, sha256: &str) -> Result<Option<Vec<u8>>, StoreError> {
        let rows = self.sql.all(sql::BLOB, vec![sha256.into()]).await?;
        Ok(rows.first().and_then(|r| r.get("bytes")).and_then(bytes))
    }

    async fn blob_names(&self) -> Result<Vec<String>, StoreError> {
        let rows = self.sql.all(sql::BLOB_NAMES, vec![]).await?;
        Ok(rows
            .iter()
            .filter_map(|r| text(r, "sha256").map(str::to_string))
            .collect())
    }
}

#[async_trait]
impl<S: Sql> UsageStore for SqlStore<S> {
    /// One atomic write, adding increments and applying the cutoff if it changed.
    async fn add_usage(&self, rows: &[UsageRow], keep_from: &str) -> Result<(), StoreError> {
        let mut statements: Vec<Statement> = rows
            .iter()
            .map(|r| {
                (
                    sql::ADD_USAGE,
                    vec![
                        r.day.as_str().into(),
                        r.account.as_str().into(),
                        r.metric.as_str().into(),
                        Param::Int(r.n),
                    ],
                )
            })
            .collect();
        if !keep_from.is_empty() {
            statements.push((sql::PRUNE_USAGE, vec![keep_from.into()]));
        }
        if statements.len() == 1 {
            let (sql, params) = statements.pop().unwrap();
            self.sql.all(sql, params).await?;
        } else if !statements.is_empty() {
            self.sql.batch(statements).await?;
        }
        Ok(())
    }

    async fn usage(&self) -> Result<Vec<UsageRow>, StoreError> {
        let rows = self.sql.all(sql::USAGE, vec![]).await?;
        Ok(rows
            .iter()
            .filter_map(|r| {
                Some(UsageRow {
                    day: text(r, "day")?.to_string(),
                    account: text(r, "account")?.to_string(),
                    metric: text(r, "metric")?.to_string(),
                    n: signed(r, "n")?,
                })
            })
            .collect())
    }
}

#[cfg(test)]
#[path = "../../live-server/tests/common/session_browser.rs"]
mod session_browser;

#[cfg(test)]
mod tests {
    use super::*;
    use live_server::sqlite::SqliteStore;
    use live_server::store::conformance;
    use sqlx::sqlite::{SqlitePool, SqlitePoolOptions, SqliteRow};
    use sqlx::{Column, Row as _, TypeInfo, ValueRef};

    /// The trait over sqlx's SQLite: rows come back as JavaScript hands them (JSON
    /// values by column name, blobs as byte arrays), and a batch is one
    /// transaction.
    struct Sqlite(SqlitePool);

    fn bind<'q>(
        mut q: sqlx::query::Query<'q, sqlx::Sqlite, sqlx::sqlite::SqliteArguments<'q>>,
        params: Vec<Param>,
    ) -> sqlx::query::Query<'q, sqlx::Sqlite, sqlx::sqlite::SqliteArguments<'q>> {
        for p in params {
            q = match p {
                Param::Null => q.bind(None::<i64>),
                Param::Int(n) => q.bind(n),
                Param::Text(s) => q.bind(s),
                Param::Bytes(b) => q.bind(b),
            };
        }
        q
    }

    fn row(r: &SqliteRow) -> Row {
        let mut out = Row::new();
        for (i, c) in r.columns().iter().enumerate() {
            let raw = r.try_get_raw(i).unwrap();
            let v = if raw.is_null() {
                Value::Null
            } else {
                match raw.type_info().name() {
                    "INTEGER" => Value::from(r.get::<i64, _>(i)),
                    // As JavaScript: a float that happens to be whole.
                    "REAL" => Value::from(r.get::<f64, _>(i)),
                    "BLOB" => Value::from(r.get::<Vec<u8>, _>(i)),
                    _ => Value::from(r.get::<String, _>(i)),
                }
            };
            out.insert(c.name().to_string(), v);
        }
        out
    }

    fn db(e: sqlx::Error) -> StoreError {
        StoreError::Backend(e.to_string())
    }

    #[async_trait]
    impl Sql for Sqlite {
        async fn all(&self, sql: &str, params: Vec<Param>) -> Result<Vec<Row>, StoreError> {
            let rows = bind(sqlx::query(sql), params)
                .fetch_all(&self.0)
                .await
                .map_err(db)?;
            Ok(rows.iter().map(row).collect())
        }

        async fn batch(&self, statements: Vec<Statement>) -> Result<Vec<Vec<Row>>, StoreError> {
            let mut tx = self.0.begin().await.map_err(db)?;
            let mut out = Vec::new();
            for (sql, params) in statements {
                let rows = bind(sqlx::query(sql), params)
                    .fetch_all(&mut *tx)
                    .await
                    .map_err(db)?;
                out.push(rows.iter().map(row).collect());
            }
            tx.commit().await.map_err(db)?;
            Ok(out)
        }

        async fn script(&self, sql: &str) -> Result<(), StoreError> {
            sqlx::raw_sql(sql).execute(&self.0).await.map_err(db)?;
            Ok(())
        }
    }

    fn temp_db(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "live-worker-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("live.db")
    }

    async fn pool(path: &std::path::Path) -> SqlitePool {
        let url = format!("sqlite://{}?mode=rwc", path.display());
        SqlitePoolOptions::new()
            .max_connections(1)
            .connect(&url)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn the_sql_store_conforms() {
        let path = temp_db("conforms");
        let store = SqlStore::open(Sqlite(pool(&path).await)).await.unwrap();
        conformance::run(&store, "sql").await;
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[tokio::test]
    async fn browser_filters_cover_worker_sessions() {
        use live_server::{Live, Policy, ServerIdentity, app::Timers};

        let path = temp_db("session-browser");
        let store = SqlStore::open(Sqlite(pool(&path).await)).await.unwrap();
        let identity = ServerIdentity::open(path.parent().unwrap(), Some("live.test")).unwrap();
        let live = Live::start_with(Arc::new(store), identity, Policy::default(), Timers::Driven)
            .await
            .unwrap();
        super::session_browser::run(live_server::http::router(live)).await;
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// The rows are the SQLite store's own: a log the Worker wrote opens
    /// on a machine (and the other way), which is how a log moves between
    /// them (`h2 live store copy`, docs/live/live-worker/live-worker.md).
    #[tokio::test]
    async fn its_rows_are_the_sqlite_store_s() {
        let key = live_proto::sign::KeyPair::generate();
        let path = temp_db("shared");
        let store = SqlStore::open(Sqlite(pool(&path).await)).await.unwrap();
        let (jws, bodies) = conformance::batch(&key, "game-1", 3);
        let batch: Vec<NewEvent> = bodies
            .into_iter()
            .enumerate()
            .map(|(i, body)| NewEvent {
                jws: Arc::clone(&jws),
                jws_index: Some(i),
                body,
            })
            .collect();
        let mut written = store
            .append(vec![conformance::event(&key, "acct-1", 0)], &[])
            .await
            .unwrap();
        written.extend(store.append(batch, &[("game-1".into(), 0)]).await.unwrap());
        store.save_checkpoint("stats", 4).await.unwrap();
        drop(store);

        let sqlite = SqliteStore::open(&path).await.unwrap();
        let all = sqlite.read(&Query::after(0, 100)).await.unwrap();
        assert_eq!(all, written);
        assert_eq!(sqlite.load_checkpoint("stats").await.unwrap(), Some(4));
        let more = sqlite
            .append(
                vec![conformance::event(&key, "acct-1", 1)],
                &[("acct-1".into(), 1)],
            )
            .await
            .unwrap();
        drop(sqlite);

        let store = SqlStore::open(Sqlite(pool(&path).await)).await.unwrap();
        assert_eq!(store.head().await.unwrap(), more[0].position);
        let tail = store
            .read(&Query::after(written.len() as u64, 10))
            .await
            .unwrap();
        assert_eq!(tail, more);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// The script view and a variant made from a script, on the Worker's
    /// own composition (the parity suite's variant cases).
    #[tokio::test]
    async fn worker_variant_scripts() {
        use live_server::{
            Live, Policy, ServerIdentity,
            app::Timers,
            blobs::{BlobStore, Blobs},
            titleblobs::BlobsElsewhere,
        };
        let path = temp_db("variant-scripts");
        let store = SqlStore::open(Sqlite(pool(&path).await)).await.unwrap();
        let private = BlobStore::memory();
        let store = BlobsElsewhere::new(Arc::new(store), private.clone());
        let identity = ServerIdentity::open(path.parent().unwrap(), Some("live.test")).unwrap();
        let policy = Policy {
            write_rate: (1000., 1000),
            ..Policy::default()
        };
        let live = Live::start_with(Arc::new(store), identity, policy, Timers::Driven)
            .await
            .unwrap();
        live.set_blobs(Blobs {
            private,
            public: None,
        });
        crate::variant_scripts_parity::exercise(live).await;
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// A Live as the Worker composes it, over a fresh database, with its
    /// directory (the operator's identity).
    async fn composed(name: &str) -> (Arc<live_server::Live>, std::path::PathBuf) {
        use live_server::{
            Live, Policy, ServerIdentity,
            app::Timers,
            blobs::{BlobStore, Blobs},
            titleblobs::BlobsElsewhere,
        };
        let path = temp_db(name);
        let dir = path.parent().unwrap().to_path_buf();
        let store = SqlStore::open(Sqlite(pool(&path).await)).await.unwrap();
        let private = BlobStore::memory();
        let store = BlobsElsewhere::new(Arc::new(store), private.clone());
        let identity = ServerIdentity::open(&dir, Some("live.test")).unwrap();
        let policy = Policy {
            write_rate: (1000., 1000),
            ..Policy::default()
        };
        let live = Live::start_with(Arc::new(store), identity, policy, Timers::Driven)
            .await
            .unwrap();
        live.set_blobs(Blobs {
            private,
            public: None,
        });
        (live, dir)
    }

    /// The Forge map variant routes on the Worker's own composition (the
    /// parity suite's map variant cases).
    #[tokio::test]
    async fn worker_map_variants() {
        let (live, dir) = composed("map-variants").await;
        crate::map_variants_parity::exercise(live).await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn worker_unlisted_map_variants() {
        let (live, dir) = composed("unlisted-map-variants").await;
        crate::map_variants_parity::unlisted(live).await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn worker_taken_down_map_variants() {
        let (live, dir) = composed("taken-down-map-variants").await;
        crate::map_variants_parity::taken_down(live).await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn worker_saved_map_variants() {
        let (live, dir) = composed("saved-map-variants").await;
        crate::map_variants_parity::saved(live).await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A playlist entry's map variant on the Worker's own composition (the
    /// parity suite's hopper variant cases).
    #[tokio::test]
    async fn worker_hopper_variants() {
        let (live, dir) = composed("hopper-variants").await;
        crate::hopper_variants_parity::exercise(live, operator(&dir)).await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn worker_map_variants_of_a_file_published_whole() {
        let (live, dir) = composed("hopper-variants-whole").await;
        crate::hopper_variants_parity::whole_file(live, operator(&dir)).await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Signs the operator's token for a method.
    fn operator(dir: &std::path::Path) -> impl Fn(&str) -> String + use<> {
        let operator = live_server::ServerIdentity::load(dir).unwrap();
        move |method| {
            live_proto::sign::issue_token(
                &operator.key,
                &operator.author(),
                "live.test",
                method,
                live_server::app::now(),
            )
        }
    }

    /// The package routes on the Worker's own composition (the parity
    /// suite's package cases).
    #[tokio::test]
    async fn worker_packages() {
        use live_server::{
            Live, Policy, ServerIdentity,
            app::Timers,
            blobs::{BlobStore, Blobs},
            titleblobs::BlobsElsewhere,
        };
        let path = temp_db("packages");
        let store = SqlStore::open(Sqlite(pool(&path).await)).await.unwrap();
        let private = BlobStore::memory();
        let store = BlobsElsewhere::new(Arc::new(store), private.clone());
        let identity = ServerIdentity::open(path.parent().unwrap(), Some("live.test")).unwrap();
        let policy = Policy {
            write_rate: (1000., 1000),
            ..Policy::default()
        };
        let live = Live::start_with(Arc::new(store), identity, policy, Timers::Driven)
            .await
            .unwrap();
        live.set_blobs(Blobs {
            private,
            public: None,
        });
        crate::packages_parity::exercise(live).await;
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[tokio::test]
    async fn worker_film_library() {
        use live_server::{
            Live, Policy, ServerIdentity,
            app::Timers,
            blobs::{BlobStore, Blobs},
            titleblobs::BlobsElsewhere,
        };
        let path = temp_db("film-library");
        let store = SqlStore::open(Sqlite(pool(&path).await)).await.unwrap();
        let private = BlobStore::memory();
        let store = BlobsElsewhere::new(Arc::new(store), private.clone());
        let identity = ServerIdentity::open(path.parent().unwrap(), Some("live.test")).unwrap();
        let policy = Policy {
            write_rate: (1000., 1000),
            ..Policy::default()
        };
        let live = Live::start_with(Arc::new(store), identity, policy, Timers::Driven)
            .await
            .unwrap();
        live.set_blobs(Blobs {
            private,
            public: None,
        });
        crate::film_library_parity::exercise(live).await;
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// `GET /v1/rank-stats` on the Worker's own composition: the SQL
    /// store, title files through `BlobsElsewhere`, driven timers, the
    /// shared router. No hopper file is published, so the default one
    /// names the ranked leaderboards (docs/live/live-hle/live-matchmaking.md §8.3).
    #[tokio::test]
    async fn the_games_rank_read_answers_on_the_worker() {
        use axum::{body::Body, http::Request};
        use http_body_util::BodyExt;
        use live_server::{
            Live, Policy, ServerIdentity,
            app::Timers,
            blobs::{BlobStore, Blobs},
            titleblobs::BlobsElsewhere,
        };
        use tower::ServiceExt;

        let path = temp_db("rank-stats");
        let store = SqlStore::open(Sqlite(pool(&path).await)).await.unwrap();
        let private = BlobStore::memory();
        let store = BlobsElsewhere::new(Arc::new(store), private.clone());
        let identity = ServerIdentity::open(path.parent().unwrap(), Some("live.test")).unwrap();
        let live = Live::start_with(Arc::new(store), identity, Policy::default(), Timers::Driven)
            .await
            .unwrap();
        live.set_blobs(Blobs {
            private,
            public: None,
        });
        let get = |uri: &str| {
            let live = live.clone();
            let req = Request::get(uri).body(Body::empty()).unwrap();
            async move {
                let r = live_server::http::router(live).oneshot(req).await.unwrap();
                let status = r.status();
                let body = r.into_body().collect().await.unwrap().to_bytes();
                (
                    status,
                    serde_json::from_slice::<Value>(&body).unwrap_or(Value::Null),
                )
            }
        };
        let (status, body) = get("/v1/rank-stats?leaderboards=99,2,1&xuids=0009000000000001").await;
        assert_eq!(status, 200, "{body}");
        let rows: Vec<(u64, &str, u64)> = body["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| {
                (
                    i["leaderboard"].as_u64().unwrap(),
                    i["playlist"].as_str().unwrap(),
                    i["standing"]["level"].as_u64().unwrap(),
                )
            })
            .collect();
        assert_eq!(rows, [(1, "0", 1), (2, "1", 1)]);
        let (status, _) = get("/v1/rank-stats?leaderboards=1&xuids=nope").await;
        assert_eq!(status, 400);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[tokio::test]
    async fn worker_usage_survives_hub_restart() {
        use std::time::Duration;

        use axum::{body::Body, http::Request};
        use http_body_util::BodyExt;
        use live_proto::sign::{AccountRequest, KeyPair, issue_token};
        use live_proto::{ClientMessage, lxm};
        use live_server::{
            Live, Policy, ServerIdentity,
            app::{Timers, now},
            blobs::{BlobStore, Blobs, Meta},
            ingest::IngestSession,
            titleblobs::BlobsElsewhere,
        };
        use tower::ServiceExt;

        let path = temp_db("worker-usage");
        let dir = path.parent().unwrap();
        let private = BlobStore::memory();
        let start = || async {
            let store = SqlStore::open(Sqlite(pool(&path).await)).await.unwrap();
            let store = BlobsElsewhere::new(Arc::new(store), private.clone());
            let identity = ServerIdentity::open(dir, Some("live.test")).unwrap();
            let live = Live::start_with(Arc::new(store), identity, Policy::default(), Timers::Driven)
                .await
                .unwrap();
            live.set_blobs(Blobs {
                private: private.clone(),
                public: None,
            });
            live
        };
        let call = |live: Arc<Live>, req: Request<Body>| async move {
            let r = live_server::http::router(live).oneshot(req).await.unwrap();
            let status = r.status();
            let body = r.into_body().collect().await.unwrap().to_bytes();
            (status, serde_json::from_slice::<Value>(&body).unwrap())
        };

        let live = start().await;
        // Exercise the direct upgrade's response counter immediately after
        // startup. A lone upgrade arms the sweep without writing per request.
        live.count_api_request(101).await;
        live.count_api_request(429).await;
        assert_eq!(live.usage().pending(), 1);
        assert!(live.sweep_due_with_hosts().is_some());
        assert!(live.store().usage().await.unwrap().is_empty());

        let key = KeyPair::generate();
        let req = Request::post("/v1/accounts")
            .body(Body::from(AccountRequest::sign(
                &key, "Host", None, "live.test", now(),
            )))
            .unwrap();
        let (status, account) = call(live.clone(), req).await;
        assert_eq!(status, 201, "{account}");
        let xuid = account["xuid"].as_str().unwrap();
        private
            .put(
                &format!("storage/{xuid}/blobs/aa/{}", "a".repeat(64)),
                "save-data".into(),
                &Meta::default(),
            )
            .await
            .unwrap();
        private
            .put(
                &format!("storage/{xuid}/index.json"),
                "index metadata".into(),
                &Meta::default(),
            )
            .await
            .unwrap();

        // Frame traffic uses the same ingest session as the hub.
        let mut ingest = IngestSession::new(live.clone());
        let auth = serde_json::to_string(&ClientMessage::Auth {
            token: issue_token(
                &key,
                account["id"].as_str().unwrap(),
                "live.test",
                lxm::GAMES_WRITE,
                now(),
            ),
        })
        .unwrap();
        assert!(ingest.on_text(&auth).await.is_empty());
        // Malformed frame data still traverses the authenticated socket.
        ingest.on_binary(&[0u8; 40]).await;
        drop(ingest);
        if live.usage().pending() != 0 {
            let deadline = live
                .sweep_due_with_hosts()
                .expect("a small usage batch schedules an alarm");
            tokio::time::sleep(Duration::from_secs((deadline - now()).max(0) as u64)).await;
        }
        live.sweep_with_hosts().await;
        assert_eq!(live.usage().pending(), 0);
        drop(live);

        // The idle alarm has written the request and frame batch to SQLite.
        let live = start().await;
        let usage = live.usage().overview(2);
        assert_eq!(usage.totals.requests, Some(2));
        assert_eq!(usage.totals.up["frames"], 40);

        let operator = ServerIdentity::load(dir).unwrap();
        for uri in ["/v1/admin/usage", "/v1/admin/usage/accounts?sort=stored"] {
            let bearer = issue_token(
                &operator.key,
                &operator.author(),
                "live.test",
                "admin.read",
                now(),
            );
            let req = Request::get(uri)
                .header("authorization", format!("Bearer {bearer}"))
                .body(Body::empty())
                .unwrap();
            let (status, usage) = call(live.clone(), req).await;
            assert_eq!(status, 200, "{usage}");
            assert_eq!(usage["saves_storage_measured"], true);
            if let Some(items) = usage["items"].as_array() {
                assert_eq!(items[0]["xuid"], xuid);
                assert_eq!(items[0]["stored"]["saves"], 9);
            } else {
                assert_eq!(usage["stored"]["saves"], 9);
                assert_eq!(usage["totals"]["requests"], 2);
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A host's own Clankers on the Worker's composition, as on a machine
    /// (live-server's `tests/bots.rs`, docs/live/bots/bots.md §6): `bot: true`
    /// players with no xuid are taken at the start and on a join, the game
    /// record keeps them, and the stats summary gives them no row and
    /// credits nobody's row with a kill or death against them.
    #[tokio::test]
    async fn a_hosts_own_clankers_are_game_only_bots_on_the_worker() {
        use axum::{body::Body, http::Request};
        use http_body_util::BodyExt;
        use live_proto::sign::{
            AccountRequest, EventBody, KeyPair, format_unix, issue_token, parse_time, sign_batch,
        };
        use live_proto::{Xuid, lxm};
        use live_server::{Live, Policy, ServerIdentity, app::Timers};
        use tower::ServiceExt;

        let path = temp_db("clankers");
        let store = SqlStore::open(Sqlite(pool(&path).await)).await.unwrap();
        let identity = ServerIdentity::open(path.parent().unwrap(), Some("live.test")).unwrap();
        let live = Live::start_with(Arc::new(store), identity, Policy::default(), Timers::Driven)
            .await
            .unwrap();
        let call = |method: &'static str, uri: String, auth: Option<String>, body: String| {
            let live = live.clone();
            async move {
                let mut req = Request::builder().method(method).uri(uri);
                if let Some(a) = auth {
                    req = req.header("authorization", format!("Bearer {a}"));
                }
                let r = live_server::http::router(live)
                    .oneshot(req.body(Body::from(body)).unwrap())
                    .await
                    .unwrap();
                let status = r.status().as_u16();
                let body = r.into_body().collect().await.unwrap().to_bytes();
                (
                    status,
                    serde_json::from_slice::<Value>(&body).unwrap_or(Value::Null),
                )
            }
        };
        let now = live_server::app::now;
        let key = KeyPair::generate();
        let (status, created) = call(
            "POST",
            "/v1/accounts".into(),
            None,
            AccountRequest::sign(&key, "Host", None, "live.test", now()),
        )
        .await;
        assert_eq!(status, 201, "{created}");
        let xuid = Xuid::parse(created["xuid"].as_str().unwrap()).unwrap();
        let author = created["id"].as_str().unwrap().to_string();
        let token = || issue_token(&key, &author, "live.test", lxm::GAMES_WRITE, now());
        let clanker = |index: u32| serde_json::json!({"index": index, "name": format!("Clanker {index}"), "team": 1, "local": true, "bot": true});
        let game = serde_json::json!({
            "console": "Den", "map": "lockout", "mode": "multiplayer", "variant": "Slayer",
            "team_play": false, "tick": 0, "kind": "custom",
            "players": [
                {"index": 0, "name": "Host", "xuid": xuid, "team": 0, "local": true},
                clanker(1)
            ]
        });
        let (status, started) =
            call("POST", "/v1/games".into(), Some(token()), game.to_string()).await;
        assert_eq!(status, 201, "{started}");
        let id = started["game_id"].as_str().unwrap().to_string();
        let at = parse_time(&format_unix(now())).unwrap();
        let bodies: Vec<EventBody> = [
            ("PlayerJoined", serde_json::json!({"player": clanker(2)})),
            (
                "PlayerKilled",
                serde_json::json!({"tick": 30, "victim": 1, "killer": 0, "kind": "kill", "weapon": "frag_grenade", "headshot": false}),
            ),
            (
                "PlayerKilled",
                serde_json::json!({"tick": 60, "victim": 0, "killer": 2, "kind": "kill"}),
            ),
            (
                "GameEnded",
                serde_json::json!({"tick": 900, "reason": "finished", "winner": {"player": 0}}),
            ),
        ]
        .into_iter()
        .map(|(kind, data)| EventBody::new(&key, &author, &format!("game-{id}"), kind, data, at))
        .collect();
        let (status, body) = call(
            "POST",
            format!("/v1/games/{id}/events"),
            Some(token()),
            sign_batch(&key, &bodies),
        )
        .await;
        assert_eq!(status, 201, "{body}");

        let (_, g) = call("GET", format!("/v1/games/{id}"), None, String::new()).await;
        assert_eq!(g["kills"][0]["weapon"], "frag_grenade");
        assert_eq!(g["kills"][0]["headshot"], false);
        assert!(g["kills"][1].get("weapon").is_none());
        assert!(g["kills"][1].get("headshot").is_none());
        let players = g["players"].as_array().unwrap();
        assert_eq!(players.len(), 3, "{g}");
        assert!(
            players[1..]
                .iter()
                .all(|p| p["bot"] == true && p["xuid"].is_null())
        );
        let (_, v) = call(
            "GET",
            "/v1/stats/summary?window=all".into(),
            None,
            String::new(),
        )
        .await;
        assert_eq!(v["totals"]["kills"], 2);
        let rows = v["players"].as_array().unwrap();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(
            (rows[0]["kills"].as_u64(), rows[0]["deaths"].as_u64()),
            (Some(0), Some(0))
        );
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// The Firefight summary on the Worker's composition, as on a machine
    /// (live-server's `tests/stats.rs`, docs/formats/firefight/firefight.md "Scoring and
    /// stats"): the same fixture events give the same golden summary, and
    /// the same match moves nobody's rank.
    #[tokio::test]
    async fn the_firefight_summary_is_the_same_on_the_worker() {
        use axum::{body::Body, http::Request};
        use http_body_util::BodyExt;
        use live_proto::sign::{
            AccountRequest, EventBody, KeyPair, format_unix, issue_token, parse_time, sign_batch,
        };
        use live_proto::{Xuid, lxm};
        use live_server::{Live, Policy, ServerIdentity, app::Timers};
        use tower::ServiceExt;

        let path = temp_db("firefight");
        let store = SqlStore::open(Sqlite(pool(&path).await)).await.unwrap();
        let identity = ServerIdentity::open(path.parent().unwrap(), Some("live.test")).unwrap();
        let live = Live::start_with(Arc::new(store), identity, Policy::default(), Timers::Driven)
            .await
            .unwrap();
        let call = |method: &'static str, uri: String, auth: Option<String>, body: String| {
            let live = live.clone();
            async move {
                let mut req = Request::builder().method(method).uri(uri);
                if let Some(a) = auth {
                    req = req.header("authorization", format!("Bearer {a}"));
                }
                let r = live_server::http::router(live)
                    .oneshot(req.body(Body::from(body)).unwrap())
                    .await
                    .unwrap();
                let status = r.status().as_u16();
                let body = r.into_body().collect().await.unwrap().to_bytes();
                (
                    status,
                    serde_json::from_slice::<Value>(&body).unwrap_or(Value::Null),
                )
            }
        };
        let now = live_server::app::now;
        let key = KeyPair::generate();
        let (status, created) = call(
            "POST",
            "/v1/accounts".into(),
            None,
            AccountRequest::sign(&key, "Host", None, "live.test", now()),
        )
        .await;
        assert_eq!(status, 201, "{created}");
        let xuid = Xuid::parse(created["xuid"].as_str().unwrap()).unwrap();
        let author = created["id"].as_str().unwrap().to_string();
        let token = || issue_token(&key, &author, "live.test", lxm::GAMES_WRITE, now());
        let clanker = |index: u32, team: u32| {
            serde_json::json!({"index": index, "name": format!("Clanker {index}"), "team": team, "local": true, "bot": true})
        };
        let host = serde_json::json!({"index": 0, "name": "Host", "xuid": xuid, "team": 0, "local": true});
        // The one-team match, then the two-team one (Crossfire): the same
        // fixtures as live-server's test.
        let matches = [
            (
                serde_json::json!([host.clone(), clanker(1, 0)]),
                include_str!("../../live-server/tests/fixtures/firefight-events.json"),
            ),
            (
                serde_json::json!([host, clanker(1, 0), clanker(2, 1), clanker(3, 1)]),
                include_str!("../../live-server/tests/fixtures/firefight-crossfire-events.json"),
            ),
        ];
        for (players, fixture) in matches {
            let game = serde_json::json!({
                "console": "Den", "map": "lockout", "mode": "multiplayer", "variant": "Firefight",
                "team_play": false, "tick": 0, "kind": "custom",
                "players": players
            });
            let (status, started) =
                call("POST", "/v1/games".into(), Some(token()), game.to_string()).await;
            assert_eq!(status, 201, "{started}");
            let id = started["game_id"].as_str().unwrap().to_string();
            let at = parse_time(&format_unix(now())).unwrap();
            let mut events: Vec<(String, Value)> = serde_json::from_str::<Vec<Value>>(fixture)
                .unwrap()
                .into_iter()
                .map(|e| (e["kind"].as_str().unwrap().to_string(), e["data"].clone()))
                .collect();
            events.push((
                "GameEnded".into(),
                serde_json::json!({"tick": 900, "reason": "finished", "winner": {"player": 0}}),
            ));
            let bodies: Vec<EventBody> = events
                .into_iter()
                .map(|(kind, data)| {
                    EventBody::new(&key, &author, &format!("game-{id}"), &kind, data, at)
                })
                .collect();
            let (status, body) = call(
                "POST",
                format!("/v1/games/{id}/events"),
                Some(token()),
                sign_batch(&key, &bodies),
            )
            .await;
            assert_eq!(status, 201, "{body}");
        }

        let (_, v) = call(
            "GET",
            "/v1/stats/summary?window=all".into(),
            None,
            String::new(),
        )
        .await;
        let golden: Value = serde_json::from_str(
            &include_str!("../../live-server/tests/fixtures/firefight-summary.json")
                .replace("$HOST", &xuid.to_string()),
        )
        .unwrap();
        assert_eq!(v["firefight"], golden);
        assert_eq!(v["totals"]["kills"], 0);
        let (status, ranks) = call(
            "GET",
            "/v1/accounts/Host/ranks".into(),
            None,
            String::new(),
        )
        .await;
        assert_eq!(status, 200, "{ranks}");
        assert_eq!(ranks["ranks"], serde_json::json!({}));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// Superbounces and bounce deaths on the Worker's composition, as on a
    /// machine (live-server's `tests/games.rs`,
    /// `the_host_reports_bounces_and_the_game_and_stats_serve_them`): the
    /// host's are taken, a bad one is refused, the game serves them, a
    /// bot's included, and the stats count them in the totals and in the
    /// host's row.
    #[tokio::test]
    async fn the_host_reports_bounces_on_the_worker() {
        use axum::{body::Body, http::Request};
        use http_body_util::BodyExt;
        use live_proto::sign::{
            AccountRequest, EventBody, KeyPair, format_unix, issue_token, parse_time, sign_batch,
        };
        use live_proto::{Xuid, lxm};
        use live_server::{Live, Policy, ServerIdentity, app::Timers};
        use tower::ServiceExt;

        let path = temp_db("bounces");
        let store = SqlStore::open(Sqlite(pool(&path).await)).await.unwrap();
        let identity = ServerIdentity::open(path.parent().unwrap(), Some("live.test")).unwrap();
        let live = Live::start_with(Arc::new(store), identity, Policy::default(), Timers::Driven)
            .await
            .unwrap();
        let call = |method: &'static str, uri: String, auth: Option<String>, body: String| {
            let live = live.clone();
            async move {
                let mut req = Request::builder().method(method).uri(uri);
                if let Some(a) = auth {
                    req = req.header("authorization", format!("Bearer {a}"));
                }
                let r = live_server::http::router(live)
                    .oneshot(req.body(Body::from(body)).unwrap())
                    .await
                    .unwrap();
                let status = r.status().as_u16();
                let body = r.into_body().collect().await.unwrap().to_bytes();
                (
                    status,
                    serde_json::from_slice::<Value>(&body).unwrap_or(Value::Null),
                )
            }
        };
        let now = live_server::app::now;
        let key = KeyPair::generate();
        let (status, created) = call(
            "POST",
            "/v1/accounts".into(),
            None,
            AccountRequest::sign(&key, "Host", None, "live.test", now()),
        )
        .await;
        assert_eq!(status, 201, "{created}");
        let xuid = Xuid::parse(created["xuid"].as_str().unwrap()).unwrap();
        let author = created["id"].as_str().unwrap().to_string();
        let token = || issue_token(&key, &author, "live.test", lxm::GAMES_WRITE, now());
        let game = serde_json::json!({
            "console": "Den", "map": "lockout", "mode": "multiplayer", "variant": "Slayer",
            "team_play": false, "tick": 0, "kind": "custom",
            "players": [
                {"index": 0, "name": "Host", "xuid": xuid, "team": 0, "local": true},
                {"index": 1, "name": "Clanker 1", "team": 1, "local": true, "bot": true}
            ]
        });
        let (status, started) =
            call("POST", "/v1/games".into(), Some(token()), game.to_string()).await;
        assert_eq!(status, 201, "{started}");
        let id = started["game_id"].as_str().unwrap().to_string();
        let at = parse_time(&format_unix(now())).unwrap();
        let post = |rows: Vec<(&str, Value)>| {
            let bodies: Vec<EventBody> = rows
                .into_iter()
                .map(|(kind, data)| {
                    EventBody::new(&key, &author, &format!("game-{id}"), kind, data, at)
                })
                .collect();
            call(
                "POST",
                format!("/v1/games/{id}/events"),
                Some(token()),
                sign_batch(&key, &bodies),
            )
        };
        let (status, body) = post(vec![(
            "Superbounce",
            serde_json::json!({"tick": 9, "player": 0, "chain": 0}),
        )])
        .await;
        assert_eq!(status, 400, "{body}");
        let (status, body) = post(vec![
            (
                "Superbounce",
                serde_json::json!({"tick": 40, "player": 0, "chain": 1}),
            ),
            (
                "Superbounce",
                serde_json::json!({"tick": 70, "player": 0, "chain": 2, "monster": true}),
            ),
            (
                "Superbounce",
                serde_json::json!({"tick": 80, "player": 1, "chain": 1}),
            ),
            ("Bounced", serde_json::json!({"tick": 90, "player": 1})),
            (
                "GameEnded",
                serde_json::json!({"tick": 900, "reason": "finished", "winner": {"player": 0}}),
            ),
        ])
        .await;
        assert_eq!(status, 201, "{body}");

        let (_, g) = call("GET", format!("/v1/games/{id}"), None, String::new()).await;
        let chains: Vec<_> = g["bounces"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| {
                (
                    b["player"].as_u64(),
                    b["chain"].as_u64(),
                    b["monster"].as_bool(),
                )
            })
            .collect();
        // A Monster's row carries `monster`; any other has no key.
        assert_eq!(
            chains,
            [
                (Some(0), Some(1), None),
                (Some(0), Some(2), Some(true)),
                (Some(1), Some(1), None)
            ]
        );
        assert_eq!(g["bounced"][0]["player"], 1);
        let (_, v) = call(
            "GET",
            "/v1/stats/summary?window=all".into(),
            None,
            String::new(),
        )
        .await;
        assert_eq!(
            (
                v["totals"]["bounces"].as_u64(),
                v["totals"]["bounced"].as_u64()
            ),
            (Some(3), Some(1))
        );
        let rows = v["players"].as_array().unwrap();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(
            (rows[0]["bounces"].as_u64(), rows[0]["bounced"].as_u64()),
            (Some(2), Some(0))
        );
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// Teabags on the Worker's composition, as on a machine (live-server's
    /// `tests/games.rs`,
    /// `the_host_reports_teabags_and_the_game_and_stats_serve_them`): the
    /// host's are taken, a player's own body is refused, the game serves
    /// them, a bot's included, and the stats count them in the totals and,
    /// given and received, in the host's row.
    #[tokio::test]
    async fn the_host_reports_teabags_on_the_worker() {
        use axum::{body::Body, http::Request};
        use http_body_util::BodyExt;
        use live_proto::sign::{
            AccountRequest, EventBody, KeyPair, format_unix, issue_token, parse_time, sign_batch,
        };
        use live_proto::{Xuid, lxm};
        use live_server::{Live, Policy, ServerIdentity, app::Timers};
        use tower::ServiceExt;

        let path = temp_db("teabags");
        let store = SqlStore::open(Sqlite(pool(&path).await)).await.unwrap();
        let identity = ServerIdentity::open(path.parent().unwrap(), Some("live.test")).unwrap();
        let live = Live::start_with(Arc::new(store), identity, Policy::default(), Timers::Driven)
            .await
            .unwrap();
        let call = |method: &'static str, uri: String, auth: Option<String>, body: String| {
            let live = live.clone();
            async move {
                let mut req = Request::builder().method(method).uri(uri);
                if let Some(a) = auth {
                    req = req.header("authorization", format!("Bearer {a}"));
                }
                let r = live_server::http::router(live)
                    .oneshot(req.body(Body::from(body)).unwrap())
                    .await
                    .unwrap();
                let status = r.status().as_u16();
                let body = r.into_body().collect().await.unwrap().to_bytes();
                (
                    status,
                    serde_json::from_slice::<Value>(&body).unwrap_or(Value::Null),
                )
            }
        };
        let now = live_server::app::now;
        let key = KeyPair::generate();
        let (status, created) = call(
            "POST",
            "/v1/accounts".into(),
            None,
            AccountRequest::sign(&key, "Host", None, "live.test", now()),
        )
        .await;
        assert_eq!(status, 201, "{created}");
        let xuid = Xuid::parse(created["xuid"].as_str().unwrap()).unwrap();
        let author = created["id"].as_str().unwrap().to_string();
        let token = || issue_token(&key, &author, "live.test", lxm::GAMES_WRITE, now());
        let game = serde_json::json!({
            "console": "Den", "map": "lockout", "mode": "multiplayer", "variant": "Slayer",
            "team_play": false, "tick": 0, "kind": "custom",
            "players": [
                {"index": 0, "name": "Host", "xuid": xuid, "team": 0, "local": true},
                {"index": 1, "name": "Clanker 1", "team": 1, "local": true, "bot": true}
            ]
        });
        let (status, started) =
            call("POST", "/v1/games".into(), Some(token()), game.to_string()).await;
        assert_eq!(status, 201, "{started}");
        let id = started["game_id"].as_str().unwrap().to_string();
        let at = parse_time(&format_unix(now())).unwrap();
        let post = |rows: Vec<(&str, Value)>| {
            let bodies: Vec<EventBody> = rows
                .into_iter()
                .map(|(kind, data)| {
                    EventBody::new(&key, &author, &format!("game-{id}"), kind, data, at)
                })
                .collect();
            call(
                "POST",
                format!("/v1/games/{id}/events"),
                Some(token()),
                sign_batch(&key, &bodies),
            )
        };
        let (status, body) = post(vec![(
            "Teabag",
            serde_json::json!({"tick": 9, "player": 0, "victim": 0}),
        )])
        .await;
        assert_eq!(status, 400, "{body}");
        let (status, body) = post(vec![
            (
                "Teabag",
                serde_json::json!({"tick": 40, "player": 0, "victim": 1}),
            ),
            (
                "Teabag",
                serde_json::json!({"tick": 70, "player": 1, "victim": 0}),
            ),
            (
                "GameEnded",
                serde_json::json!({"tick": 900, "reason": "finished", "winner": {"player": 0}}),
            ),
        ])
        .await;
        assert_eq!(status, 201, "{body}");

        let (_, g) = call("GET", format!("/v1/games/{id}"), None, String::new()).await;
        let bags: Vec<_> = g["teabags"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| (b["player"].as_u64(), b["victim"].as_u64()))
            .collect();
        assert_eq!(bags, [(Some(0), Some(1)), (Some(1), Some(0))]);
        let (_, v) = call(
            "GET",
            "/v1/stats/summary?window=all".into(),
            None,
            String::new(),
        )
        .await;
        assert_eq!(v["totals"]["teabags"].as_u64(), Some(2));
        let rows = v["players"].as_array().unwrap();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(
            (
                rows[0]["teabags_given"].as_u64(),
                rows[0]["teabags_received"].as_u64()
            ),
            (Some(1), Some(1))
        );
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// Medals on the Worker's composition, as on a machine (live-server's
    /// `tests/games.rs`, `the_host_reports_the_games_medals_and_live_serves_them`):
    /// the host's `GameMedal`s are taken, a made-up id is refused, and the
    /// game, the stats and the account serve the same medals: the game's
    /// own, a Superbounce game's bounce medals and Incel at the end.
    #[tokio::test]
    async fn the_host_reports_medals_on_the_worker() {
        use axum::{body::Body, http::Request};
        use http_body_util::BodyExt;
        use live_proto::sign::{
            AccountRequest, EventBody, KeyPair, format_unix, issue_token, parse_time, sign_batch,
        };
        use live_proto::{Xuid, lxm};
        use live_server::{Live, Policy, ServerIdentity, app::Timers};
        use tower::ServiceExt;

        let path = temp_db("medals");
        let store = SqlStore::open(Sqlite(pool(&path).await)).await.unwrap();
        let identity = ServerIdentity::open(path.parent().unwrap(), Some("live.test")).unwrap();
        let live = Live::start_with(Arc::new(store), identity, Policy::default(), Timers::Driven)
            .await
            .unwrap();
        let call = |method: &'static str, uri: String, auth: Option<String>, body: String| {
            let live = live.clone();
            async move {
                let mut req = Request::builder().method(method).uri(uri);
                if let Some(a) = auth {
                    req = req.header("authorization", format!("Bearer {a}"));
                }
                let r = live_server::http::router(live)
                    .oneshot(req.body(Body::from(body)).unwrap())
                    .await
                    .unwrap();
                let status = r.status().as_u16();
                let body = r.into_body().collect().await.unwrap().to_bytes();
                (
                    status,
                    serde_json::from_slice::<Value>(&body).unwrap_or(Value::Null),
                )
            }
        };
        let now = live_server::app::now;
        let key = KeyPair::generate();
        let (status, created) = call(
            "POST",
            "/v1/accounts".into(),
            None,
            AccountRequest::sign(&key, "Host", None, "live.test", now()),
        )
        .await;
        assert_eq!(status, 201, "{created}");
        let xuid = Xuid::parse(created["xuid"].as_str().unwrap()).unwrap();
        let author = created["id"].as_str().unwrap().to_string();
        let token = || issue_token(&key, &author, "live.test", lxm::GAMES_WRITE, now());
        let game = serde_json::json!({
            "console": "Den", "map": "lockout", "mode": "multiplayer", "variant": "Superbounce",
            "team_play": false, "tick": 0, "kind": "custom",
            "players": [
                {"index": 0, "name": "Host", "xuid": xuid, "team": 0, "local": true},
                {"index": 1, "name": "Clanker 1", "team": 1, "local": true, "bot": true}
            ]
        });
        let (status, started) =
            call("POST", "/v1/games".into(), Some(token()), game.to_string()).await;
        assert_eq!(status, 201, "{started}");
        let id = started["game_id"].as_str().unwrap().to_string();
        let at = parse_time(&format_unix(now())).unwrap();
        let post = |rows: Vec<(&str, Value)>| {
            let bodies: Vec<EventBody> = rows
                .into_iter()
                .map(|(kind, data)| {
                    EventBody::new(&key, &author, &format!("game-{id}"), kind, data, at)
                })
                .collect();
            call(
                "POST",
                format!("/v1/games/{id}/events"),
                Some(token()),
                sign_batch(&key, &bodies),
            )
        };
        let (status, body) = post(vec![(
            "GameMedal",
            serde_json::json!({"tick": 9, "player": 0, "medal": "hat-trick"}),
        )])
        .await;
        assert_eq!(status, 400, "{body}");
        let (status, body) = post(vec![
            (
                "PlayerKilled",
                serde_json::json!({"tick": 30, "victim": 1, "killer": 0, "kind": "kill"}),
            ),
            (
                "GameMedal",
                serde_json::json!({"tick": 30, "player": 0, "medal": "bonecracker"}),
            ),
            (
                "Superbounce",
                serde_json::json!({"tick": 40, "player": 0, "chain": 1}),
            ),
            (
                "Superbounce",
                serde_json::json!({"tick": 70, "player": 0, "chain": 2}),
            ),
            (
                "GameEnded",
                serde_json::json!({"tick": 900, "reason": "finished", "winner": {"player": 0}}),
            ),
        ])
        .await;
        assert_eq!(status, 201, "{body}");

        let mine = serde_json::json!({
            "bonecracker": 1, "superbounce": 2, "double-bounce": 1, "incel": 1
        });
        let (_, g) = call("GET", format!("/v1/games/{id}"), None, String::new()).await;
        assert_eq!(
            g["medals"],
            serde_json::json!([
                {"player": 0, "name": "Host", "xuid": xuid, "medals": mine},
                {"player": 1, "name": "Clanker 1", "medals": {"incel": 1}}
            ])
        );
        let (_, v) = call(
            "GET",
            "/v1/stats/summary?window=all".into(),
            None,
            String::new(),
        )
        .await;
        assert_eq!(
            v["totals"]["medals"],
            serde_json::json!({
                "bonecracker": 1, "superbounce": 2, "double-bounce": 1, "incel": 2
            })
        );
        let rows = v["players"].as_array().unwrap();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0]["medals"], mine);
        let (status, account) = call(
            "GET",
            format!("/v1/accounts/{xuid}/medals"),
            None,
            String::new(),
        )
        .await;
        assert_eq!(status, 200, "{account}");
        assert_eq!(account["medals"], mine);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// Bot accounts on the Worker's composition, as on a machine
    /// (live-server's `tests/bots.rs`, docs/live/bots/bots.md §9.5): a roster
    /// for the host's session issues bot accounts that read by gamertag
    /// with `bot: true` and stay out of the accounts list.
    #[tokio::test]
    async fn rostered_bots_read_as_bot_accounts_on_the_worker() {
        use axum::{body::Body, http::Request};
        use http_body_util::BodyExt;
        use live_proto::lxm;
        use live_proto::sign::{AccountRequest, KeyPair, issue_token};
        use live_server::{Live, Policy, ServerIdentity, app::Timers};
        use tower::ServiceExt;

        let path = temp_db("bot-accounts");
        let store = SqlStore::open(Sqlite(pool(&path).await)).await.unwrap();
        let identity = ServerIdentity::open(path.parent().unwrap(), Some("live.test")).unwrap();
        let live = Live::start_with(Arc::new(store), identity, Policy::default(), Timers::Driven)
            .await
            .unwrap();
        let call = |method: &'static str, uri: String, auth: Option<String>, body: String| {
            let live = live.clone();
            async move {
                let mut req = Request::builder()
                    .method(method)
                    .uri(uri)
                    .header("content-type", "application/json");
                if let Some(a) = auth {
                    req = req.header("authorization", format!("Bearer {a}"));
                }
                let r = live_server::http::router(live)
                    .oneshot(req.body(Body::from(body)).unwrap())
                    .await
                    .unwrap();
                let status = r.status().as_u16();
                let body = r.into_body().collect().await.unwrap().to_bytes();
                (
                    status,
                    serde_json::from_slice::<Value>(&body).unwrap_or(Value::Null),
                )
            }
        };
        let now = live_server::app::now;
        let key = KeyPair::generate();
        let (status, created) = call(
            "POST",
            "/v1/accounts".into(),
            None,
            AccountRequest::sign(&key, "Host", None, "live.test", now()),
        )
        .await;
        assert_eq!(status, 201, "{created}");
        let author = created["id"].as_str().unwrap().to_string();
        let token = |m: &str| issue_token(&key, &author, "live.test", m, now());
        let lobby = serde_json::to_value(live_proto::session::NewSession {
            addr: Some("192.168.2.4".parse().unwrap()),
            port: 3074,
            host_address: vec![0; 36],
            slots: live_proto::session::Slots {
                public_filled: 1,
                public_open: 7,
                ..Default::default()
            },
            attributes: Default::default(),
            flags: "custom".into(),
            hopper_id: None,
            map: Some("lockout".into()),
            name: Some("Bots".into()),
            language: None,
            visibility: Default::default(),
            map_id: None,
            skulls: None,
            campaign: None,
            ping_ms: None,
            variant_ext: None,
            rules: None,
            firefight: None,
            browser: None,
        })
        .unwrap();
        let (status, session) = call(
            "POST",
            "/v1/sessions".into(),
            Some(token(lxm::SESSIONS_WRITE)),
            lobby.to_string(),
        )
        .await;
        assert_eq!(status, 201, "{session}");
        let session_id = session["session_id"].as_str().unwrap();
        let (status, roster) = call(
            "POST",
            "/v1/games/bots".into(),
            Some(token(lxm::GAMES_WRITE)),
            serde_json::json!({"session_id": session_id, "count": 1}).to_string(),
        )
        .await;
        assert_eq!(status, 201, "{roster}");
        let bot = &roster["bots"][0];
        let tag = bot["gamertag"].as_str().unwrap();
        let (status, v) = call(
            "GET",
            format!("/v1/accounts/{}", tag.replace(' ', "%20")),
            None,
            String::new(),
        )
        .await;
        assert_eq!(status, 200, "{v}");
        assert_eq!(v["bot"], true);
        assert_eq!(v["xuid"], bot["xuid"]);
        let (_, list) = call("GET", "/v1/accounts".into(), None, String::new()).await;
        let items = list["items"].as_array().unwrap();
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0]["gamertag"], "Host");
        let (status, card) = call(
            "GET",
            format!("/v1/games/bots/{}", bot["xuid"].as_str().unwrap()),
            None,
            String::new(),
        )
        .await;
        assert_eq!(status, 200, "{card}");
        assert_eq!(card["gamertag"], bot["gamertag"]);
        assert_eq!(bot["skill"], serde_json::json!(0.33));
        assert_eq!(card["skill"], bot["skill"]);
        assert_eq!(card["seed"], bot["personality"]["seed"]);
        // The Worker routes through the same validator on its SQLite store.
        for to in [bot["xuid"].as_str().unwrap(), "000e000000000001"] {
            let from = created["xuid"].as_str().unwrap();
            for (kind, stream, data) in [
                (
                    "FriendRequested",
                    format!("account-{from}"),
                    serde_json::json!({"from": from, "to": to}),
                ),
                (
                    "GameInviteSent",
                    format!("mailbox-{to}"),
                    serde_json::json!({"from": from, "session_id": session_id}),
                ),
                (
                    "MessageSent",
                    format!("mailbox-{to}"),
                    serde_json::json!({}),
                ),
                (
                    "VoiceMessageSent",
                    format!("mailbox-{to}"),
                    serde_json::json!({}),
                ),
            ] {
                let event =
                    live_proto::sign::EventBody::at_unix(&key, &author, &stream, kind, data, now());
                let (status, body) = call(
                    "POST",
                    "/v1/events".into(),
                    Some(token(lxm::EVENTS_WRITE)),
                    event.sign(&key),
                )
                .await;
                assert_eq!(status, 403, "{body}");
                assert!(body["message"].as_str().unwrap().contains("Clankers"));
            }
        }
        // The host reports the bot it leased as one of its session's
        // players, as on the native server (live-server tests/bots.rs).
        let joined = live_proto::sign::EventBody::at_unix(
            &key,
            &author,
            &live_proto::session::stream(session_id),
            live_proto::session::JOINED,
            serde_json::json!({ "xuid": bot["xuid"] }),
            now(),
        );
        let r = live_server::http::router(live.clone())
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!("/v1/sessions/{session_id}/events"))
                    .header("content-type", "application/jose")
                    .header(
                        "authorization",
                        format!("Bearer {}", token(lxm::SESSIONS_WRITE)),
                    )
                    .body(Body::from(live_proto::sign::sign_batch(&key, &[joined])))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(r.status().as_u16(), 201);
        let (_, s) = call(
            "GET",
            format!("/v1/sessions/{session_id}"),
            None,
            String::new(),
        )
        .await;
        assert_eq!(
            s["session"]["players"].as_object().map_or(0, |p| p.len()),
            1,
            "{s}"
        );
        // A session handoff (docs/live/bots/bots.md §9.5): the lobby's session
        // deleted, a new one advertised, and the new one carries the same
        // bot, as on the native server (`a_hosts_next_session_carries_its_bots`).
        let (status, next) = call(
            "POST",
            "/v1/sessions".into(),
            Some(token(lxm::SESSIONS_WRITE)),
            lobby.to_string(),
        )
        .await;
        assert_eq!(status, 201, "{next}");
        let next_id = next["session_id"].as_str().unwrap();
        let carry =
            serde_json::json!({"session_id": next_id, "count": 1, "carry_from": session_id})
                .to_string();
        let (status, _) = call(
            "POST",
            "/v1/games/bots".into(),
            Some(token(lxm::GAMES_WRITE)),
            carry.clone(),
        )
        .await;
        assert_eq!(status, 400, "not while the lobby's session is open");
        let deleted = live_proto::sign::EventBody::at_unix(
            &key,
            &author,
            &live_proto::session::stream(session_id),
            live_proto::session::DELETED,
            serde_json::json!({"reason": "closed"}),
            now(),
        );
        let r = live_server::http::router(live.clone())
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!("/v1/sessions/{session_id}/events"))
                    .header("content-type", "application/jose")
                    .header(
                        "authorization",
                        format!("Bearer {}", token(lxm::SESSIONS_WRITE)),
                    )
                    .body(Body::from(live_proto::sign::sign_batch(&key, &[deleted])))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(r.status().as_u16(), 201);
        let (status, carried) = call(
            "POST",
            "/v1/games/bots".into(),
            Some(token(lxm::GAMES_WRITE)),
            carry,
        )
        .await;
        assert_eq!(status, 201, "{carried}");
        assert_eq!(carried["match_id"], next_id);
        assert_eq!(carried["bots"][0]["xuid"], bot["xuid"]);
        assert_eq!(carried["bots"][0]["gamertag"], bot["gamertag"]);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// Firefight sessions on the Worker's composition, as on a machine
    /// (live-server's `firefight_sessions_seat_clankers_on_player_teams_only`
    /// and `sessions_carry_the_hosts_firefight_match`, docs/game/
    /// firefight.md, "Live"): the session keeps and lists the host's match,
    /// a roster for it seats every bot on a player team, balanced across
    /// two, and once the host clears the match its bots take no team.
    #[tokio::test]
    async fn a_firefight_session_seats_balanced_clankers_on_the_worker() {
        use axum::{body::Body, http::Request};
        use http_body_util::BodyExt;
        use live_proto::lxm;
        use live_proto::sign::{AccountRequest, KeyPair, issue_token};
        use live_server::{Live, Policy, ServerIdentity, app::Timers};
        use tower::ServiceExt;

        let path = temp_db("firefight-seats");
        let store = SqlStore::open(Sqlite(pool(&path).await)).await.unwrap();
        let identity = ServerIdentity::open(path.parent().unwrap(), Some("live.test")).unwrap();
        let live = Live::start_with(Arc::new(store), identity, Policy::default(), Timers::Driven)
            .await
            .unwrap();
        let call = |method: &'static str, uri: String, auth: Option<String>, body: String| {
            let live = live.clone();
            async move {
                let mut req = Request::builder()
                    .method(method)
                    .uri(uri)
                    .header("content-type", "application/json");
                if let Some(a) = auth {
                    req = req.header("authorization", format!("Bearer {a}"));
                }
                let r = live_server::http::router(live)
                    .oneshot(req.body(Body::from(body)).unwrap())
                    .await
                    .unwrap();
                let status = r.status().as_u16();
                let body = r.into_body().collect().await.unwrap().to_bytes();
                (
                    status,
                    serde_json::from_slice::<Value>(&body).unwrap_or(Value::Null),
                )
            }
        };
        let now = live_server::app::now;
        let key = KeyPair::generate();
        let (status, created) = call(
            "POST",
            "/v1/accounts".into(),
            None,
            AccountRequest::sign(&key, "Host", None, "live.test", now()),
        )
        .await;
        assert_eq!(status, 201, "{created}");
        let author = created["id"].as_str().unwrap().to_string();
        let token = |m: &str| issue_token(&key, &author, "live.test", m, now());
        let crossfire = live_proto::session::Firefight {
            set: "Crossfire".into(),
            id: "ab".repeat(32),
            teams: 2,
            difficulty: 1,
            kit: 2,
        };
        let mut lobby = live_proto::session::NewSession {
            addr: Some("192.168.2.4".parse().unwrap()),
            port: 3074,
            host_address: vec![0; 36],
            slots: live_proto::session::Slots {
                public_filled: 1,
                public_open: 7,
                ..Default::default()
            },
            attributes: Default::default(),
            flags: "custom".into(),
            hopper_id: None,
            map: Some("beavercreek".into()),
            name: Some("Firefight".into()),
            language: None,
            visibility: Default::default(),
            map_id: None,
            skulls: None,
            campaign: None,
            ping_ms: None,
            variant_ext: None,
            rules: None,
            firefight: Some(live_proto::session::Firefight {
                teams: 9,
                ..crossfire.clone()
            }),
            browser: None,
        };
        let (status, _) = call(
            "POST",
            "/v1/sessions".into(),
            Some(token(lxm::SESSIONS_WRITE)),
            serde_json::to_string(&lobby).unwrap(),
        )
        .await;
        assert_eq!(status, 400, "three teams are refused, as on a machine");
        lobby.firefight = Some(crossfire.clone());
        let (status, session) = call(
            "POST",
            "/v1/sessions".into(),
            Some(token(lxm::SESSIONS_WRITE)),
            serde_json::to_string(&lobby).unwrap(),
        )
        .await;
        assert_eq!(status, 201, "{session}");
        let session_id = session["session_id"].as_str().unwrap().to_string();
        let (status, read) = call(
            "GET",
            format!("/v1/sessions/{session_id}"),
            None,
            String::new(),
        )
        .await;
        assert_eq!(status, 200, "{read}");
        assert_eq!(
            read["session"]["advertisement"]["firefight"],
            serde_json::to_value(&crossfire).unwrap()
        );
        let teams = |roster: &Value| -> Vec<Value> {
            roster["bots"]
                .as_array()
                .unwrap()
                .iter()
                .map(|b| b["team"].clone())
                .collect()
        };
        let ask = |count: u32| {
            call(
                "POST",
                "/v1/games/bots".into(),
                Some(token(lxm::GAMES_WRITE)),
                serde_json::json!({"session_id": session_id, "count": count}).to_string(),
            )
        };
        let (status, roster) = ask(5).await;
        assert_eq!(status, 201, "{roster}");
        assert_eq!(
            teams(&roster),
            [0, 1, 0, 1, 0].map(|t| serde_json::json!(t))
        );
        // The host leaves Firefight: the session drops the match, and a
        // roster names no team again.
        let cleared = live_proto::sign::EventBody::at_unix(
            &key,
            &author,
            &live_proto::session::stream(&session_id),
            live_proto::session::UPDATED,
            serde_json::json!({"clear_firefight": true}),
            now(),
        );
        let r = live_server::http::router(live.clone())
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!("/v1/sessions/{session_id}/events"))
                    .header("content-type", "application/jose")
                    .header(
                        "authorization",
                        format!("Bearer {}", token(lxm::SESSIONS_WRITE)),
                    )
                    .body(Body::from(live_proto::sign::sign_batch(&key, &[cleared])))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(r.status().as_u16(), 201);
        let (_, read) = call(
            "GET",
            format!("/v1/sessions/{session_id}"),
            None,
            String::new(),
        )
        .await;
        assert!(
            read["session"]["advertisement"].get("firefight").is_none(),
            "{read}"
        );
        let (status, roster) = ask(2).await;
        assert_eq!(status, 201, "{roster}");
        assert_eq!(teams(&roster), [Value::Null, Value::Null]);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// A map variant's own wave set on the Worker's composition, as on a
    /// machine (live-server's `a_session_takes_a_custom_sets_id_in_both_homes`,
    /// docs/extensions/forge/forge-firefight.md, "Playing it"): a session's
    /// `firefight` whose set name and id no built-in has is kept and read
    /// back, and one update replaces it with another.
    #[tokio::test]
    async fn a_session_takes_a_custom_sets_id_on_the_worker() {
        use axum::{body::Body, http::Request};
        use http_body_util::BodyExt;
        use live_proto::lxm;
        use live_proto::sign::{AccountRequest, KeyPair, issue_token};
        use live_server::{Live, Policy, ServerIdentity, app::Timers};
        use tower::ServiceExt;

        let path = temp_db("firefight-custom");
        let store = SqlStore::open(Sqlite(pool(&path).await)).await.unwrap();
        let identity = ServerIdentity::open(path.parent().unwrap(), Some("live.test")).unwrap();
        let live = Live::start_with(Arc::new(store), identity, Policy::default(), Timers::Driven)
            .await
            .unwrap();
        let call = |method: &'static str, uri: String, auth: Option<String>, content: &'static str, body: Vec<u8>| {
            let live = live.clone();
            async move {
                let mut req = Request::builder().method(method).uri(uri).header("content-type", content);
                if let Some(a) = auth {
                    req = req.header("authorization", format!("Bearer {a}"));
                }
                let r = live_server::http::router(live)
                    .oneshot(req.body(Body::from(body)).unwrap())
                    .await
                    .unwrap();
                let status = r.status().as_u16();
                let body = r.into_body().collect().await.unwrap().to_bytes();
                (status, serde_json::from_slice::<Value>(&body).unwrap_or(Value::Null))
            }
        };
        let now = live_server::app::now;
        let key = KeyPair::generate();
        let (status, created) = call(
            "POST",
            "/v1/accounts".into(),
            None,
            "application/json",
            AccountRequest::sign(&key, "Host", None, "live.test", now()).into_bytes(),
        )
        .await;
        assert_eq!(status, 201, "{created}");
        let author = created["id"].as_str().unwrap().to_string();
        let token = |m: &str| issue_token(&key, &author, "live.test", m, now());
        // Names and ids no built-in has (a built-in's id is a hash of its
        // definition, which these are not).
        let basin = live_proto::session::Firefight {
            set: "Invented Basin".into(),
            id: "5e".repeat(32),
            teams: 1,
            difficulty: 2,
            kit: 2,
        };
        let lobby = live_proto::session::NewSession {
            addr: Some("192.168.2.4".parse().unwrap()),
            port: 3074,
            host_address: vec![0; 36],
            slots: live_proto::session::Slots { public_filled: 1, public_open: 7, ..Default::default() },
            attributes: Default::default(),
            flags: "custom".into(),
            hopper_id: None,
            map: Some("beavercreek".into()),
            name: Some("Firefight".into()),
            language: None,
            visibility: Default::default(),
            map_id: None,
            skulls: None,
            campaign: None,
            ping_ms: None,
            variant_ext: None,
            rules: None,
            firefight: Some(basin.clone()),
            browser: None,
        };
        let (status, session) = call(
            "POST",
            "/v1/sessions".into(),
            Some(token(lxm::SESSIONS_WRITE)),
            "application/json",
            serde_json::to_vec(&lobby).unwrap(),
        )
        .await;
        assert_eq!(status, 201, "{session}");
        let session_id = session["session_id"].as_str().unwrap().to_string();
        let read = || call("GET", format!("/v1/sessions/{session_id}"), None, "application/json", Vec::new());
        let (status, got) = read().await;
        assert_eq!(status, 200, "{got}");
        assert_eq!(got["session"]["advertisement"]["firefight"], serde_json::to_value(&basin).unwrap());
        let other = live_proto::session::Firefight {
            set: "Another Invented".into(),
            id: "7a".repeat(32),
            ..basin
        };
        let update = live_proto::sign::EventBody::at_unix(
            &key,
            &author,
            &live_proto::session::stream(&session_id),
            live_proto::session::UPDATED,
            serde_json::json!({ "firefight": other }),
            now(),
        );
        let (status, _) = call(
            "POST",
            format!("/v1/sessions/{session_id}/events"),
            Some(token(lxm::SESSIONS_WRITE)),
            "application/jose",
            live_proto::sign::sign_batch(&key, &[update]).into_bytes(),
        )
        .await;
        assert_eq!(status, 201);
        let (_, got) = read().await;
        assert_eq!(got["session"]["advertisement"]["firefight"], serde_json::to_value(&other).unwrap());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// Clankermatch on the Worker's own composition, as on a machine
    /// (live-server's `tests/clankermatch.rs`, docs/live/bots/bots.md §8.2 item
    /// 1, §9.4 item 1): the default lineup's clanker hoppers are served by
    /// descriptor index, and a game recorded as `kind: "clankermatch"` in
    /// one reads back as its own kind, named from the served hopper.
    #[tokio::test]
    async fn a_clankermatch_game_reads_back_as_its_kind_on_the_worker() {
        use axum::{body::Body, http::Request};
        use http_body_util::BodyExt;
        use live_proto::lxm;
        use live_proto::sign::{AccountRequest, KeyPair, issue_token};
        use live_server::{Live, Policy, ServerIdentity, app::Timers};
        use tower::ServiceExt;

        let path = temp_db("clankermatch");
        let store = SqlStore::open(Sqlite(pool(&path).await)).await.unwrap();
        let identity = ServerIdentity::open(path.parent().unwrap(), Some("live.test")).unwrap();
        let live = Live::start_with(Arc::new(store), identity, Policy::default(), Timers::Driven)
            .await
            .unwrap();
        let call = |method: &'static str, uri: String, auth: Option<String>, body: String| {
            let live = live.clone();
            async move {
                let mut req = Request::builder()
                    .method(method)
                    .uri(uri)
                    .header("content-type", "application/json");
                if let Some(a) = auth {
                    req = req.header("authorization", format!("Bearer {a}"));
                }
                let r = live_server::http::router(live)
                    .oneshot(req.body(Body::from(body)).unwrap())
                    .await
                    .unwrap();
                let status = r.status().as_u16();
                let body = r.into_body().collect().await.unwrap().to_bytes();
                (
                    status,
                    serde_json::from_slice::<Value>(&body).unwrap_or(Value::Null),
                )
            }
        };

        let (status, marks) = call("GET", "/v1/hoppers/clankers".into(), None, String::new()).await;
        assert_eq!(status, 200, "{marks}");
        let marks: live_proto::hopper::clankers::ClankerHoppers =
            serde_json::from_value(marks).unwrap();
        let ids: Vec<(u32, u32)> = marks
            .hoppers
            .iter()
            .map(|h| (h.hopper_id, h.playlist_id))
            .collect();
        assert_eq!(
            ids,
            [
                (8, 9),
                (9, 10),
                (10, 11),
                (11, 12),
                (12, 13),
                (13, 14),
                (14, 15),
                (15, 16),
            ]
        );

        let now = live_server::app::now;
        let key = KeyPair::generate();
        let (status, created) = call(
            "POST",
            "/v1/accounts".into(),
            None,
            AccountRequest::sign(&key, "Host", None, "live.test", now()),
        )
        .await;
        assert_eq!(status, 201, "{created}");
        let author = created["id"].as_str().unwrap().to_string();
        let token = issue_token(&key, &author, "live.test", lxm::GAMES_WRITE, now());
        let game = serde_json::json!({
            "console": "Den", "map": "lockout", "mode": "multiplayer", "variant": "Rumble Slayer",
            "team_play": false, "tick": 0, "kind": "clankermatch", "playlist_id": "8",
            "players": [
                {"index": 0, "name": "Host", "xuid": created["xuid"], "team": 0, "local": true},
                {"index": 1, "name": "Clanker 1", "team": 1, "local": true, "bot": true}
            ]
        });
        let (status, started) =
            call("POST", "/v1/games".into(), Some(token), game.to_string()).await;
        assert_eq!(status, 201, "{started}");
        let id = started["game_id"].as_str().unwrap().to_string();
        let (_, g) = call("GET", format!("/v1/games/{id}"), None, String::new()).await;
        assert_eq!(g["kind"], "clankermatch", "{g}");
        assert_eq!(g["playlist"], "Clanker Rumble", "{g}");
        let (_, list) = call("GET", "/v1/games".into(), None, String::new()).await;
        let item = list["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["game_id"] == id.as_str())
            .cloned()
            .unwrap_or(Value::Null);
        assert_eq!(item["kind"], "clankermatch", "{list}");
        assert_eq!(item["playlist_id"], "8", "{list}");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// Signing a device out on the Worker's own composition: the revoked
    /// key's next request gets 401, and so it does after the hub restarts
    /// and rebuilds from its log (docs/live/live-server/api/live-api.md "Sign-ins").
    #[tokio::test]
    async fn a_signed_out_key_is_refused_on_the_worker() {
        use axum::{body::Body, http::Request};
        use http_body_util::BodyExt;
        use live_proto::recovery::{RecoverRequest, TotpSecret, format_code};
        use live_proto::sign::{AccountRequest, KeyPair, issue_token};
        use live_proto::{Xuid, lxm};
        use live_server::{Live, Policy, ServerIdentity, app::Timers};
        use tower::ServiceExt;

        let path = temp_db("signins");
        let dir = path.parent().unwrap().to_path_buf();
        let boot = || async {
            let store = SqlStore::open(Sqlite(pool(&path).await)).await.unwrap();
            let identity = ServerIdentity::open(&dir, Some("live.test")).unwrap();
            Live::start_with(Arc::new(store), identity, Policy::default(), Timers::Driven)
                .await
                .unwrap()
        };
        let call = |live: Arc<Live>,
                    method: &'static str,
                    uri: String,
                    auth: Option<String>,
                    ua: &'static str,
                    body: String| async move {
            let mut req = Request::builder()
                .method(method)
                .uri(uri)
                .header("user-agent", ua);
            if let Some(a) = auth {
                req = req.header("authorization", format!("Bearer {a}"));
            }
            let r = live_server::http::router(live)
                .oneshot(req.body(Body::from(body)).unwrap())
                .await
                .unwrap();
            let status = r.status().as_u16();
            let body = r.into_body().collect().await.unwrap().to_bytes();
            (
                status,
                serde_json::from_slice::<Value>(&body).unwrap_or(Value::Null),
            )
        };
        let now = || {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs() as i64
        };
        let browser = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Firefox/140.0";

        let live = boot().await;
        let laptop = KeyPair::generate();
        let (status, created) = call(
            live.clone(),
            "POST",
            "/v1/accounts".into(),
            None,
            browser,
            AccountRequest::sign(&laptop, "Drifter", None, "live.test", now()),
        )
        .await;
        assert_eq!(status, 201, "{created}");
        let xuid = Xuid::parse(created["xuid"].as_str().unwrap()).unwrap();
        let iss = created["id"].as_str().unwrap().to_string();
        let secret =
            TotpSecret::from_base32(created["recovery"]["secret"].as_str().unwrap()).unwrap();
        let game = KeyPair::generate();
        let recover = serde_json::json!({
            "request": RecoverRequest::sign(&game, "Drifter", "live.test", now()),
            "code": format_code(secret.code_at(now())),
        });
        let (status, body) = call(
            live.clone(),
            "POST",
            "/v1/accounts/Drifter/recover".into(),
            None,
            "ureq/2.12.1",
            recover.to_string(),
        )
        .await;
        assert_eq!(status, 201, "{body}");

        let token = |key: &KeyPair, m: &str| issue_token(key, &iss, "live.test", m, now());
        let signins = format!("/v1/accounts/by-xuid/{xuid}/signins");
        let (status, body) = call(
            live.clone(),
            "GET",
            signins.clone(),
            Some(token(&game, lxm::SIGNINS_READ)),
            "ureq/2.12.1",
            String::new(),
        )
        .await;
        assert_eq!(status, 200, "{body}");
        let kinds: Vec<&str> = body["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["kind"].as_str().unwrap())
            .collect();
        assert_eq!(kinds, ["game", "browser"], "{body}");

        let (status, body) = call(
            live.clone(),
            "DELETE",
            format!("{signins}/{}", game.kid()),
            Some(token(&laptop, lxm::SIGNINS_WRITE)),
            browser,
            String::new(),
        )
        .await;
        assert_eq!(status, 200, "{body}");
        let (status, _) = call(
            live.clone(),
            "GET",
            signins.clone(),
            Some(token(&game, lxm::SIGNINS_READ)),
            "ureq/2.12.1",
            String::new(),
        )
        .await;
        assert_eq!(status, 401);
        let (status, _) = call(
            live.clone(),
            "GET",
            signins.clone(),
            Some(token(&laptop, lxm::SIGNINS_READ)),
            browser,
            String::new(),
        )
        .await;
        assert_eq!(status, 200);

        // The hub wakes again, its read model rebuilt from its own log.
        drop(live);
        let live = boot().await;
        let (status, _) = call(
            live.clone(),
            "GET",
            signins.clone(),
            Some(token(&game, lxm::SIGNINS_READ)),
            "ureq/2.12.1",
            String::new(),
        )
        .await;
        assert_eq!(status, 401);
        let (status, body) = call(
            live.clone(),
            "GET",
            signins,
            Some(token(&laptop, lxm::SIGNINS_READ)),
            browser,
            String::new(),
        )
        .await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["items"].as_array().unwrap().len(), 1);
        assert_eq!(body["items"][0]["name"], "Firefox on Windows");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_schema_splits_into_its_statements() {
        let s = script_statements(sql::SCHEMA);
        assert_eq!(s.len(), 6, "{s:#?}");
        assert!(s[5].starts_with("create table if not exists usage ("));
        assert!(s[0].starts_with("create table if not exists events ("));
        assert!(s[1].starts_with("create index if not exists events_type_position"));
        assert!(s.iter().all(|s| !s.contains("--") && !s.contains('\n')));
    }

    #[test]
    fn javascript_numbers_read_as_integers() {
        let mut r = Row::new();
        r.insert("position".into(), Value::from(42.0));
        r.insert("version".into(), Value::from(3));
        r.insert("bad".into(), Value::from(1.5));
        assert_eq!(int(&r, "position"), Some(42));
        assert_eq!(int(&r, "version"), Some(3));
        assert_eq!(int(&r, "bad"), None);
        assert_eq!(
            bytes(&Value::from(vec![1u8, 2, 255])),
            Some(vec![1, 2, 255])
        );
    }
}

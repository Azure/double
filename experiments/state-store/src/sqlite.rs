//! SQLite: one database file per environment in write-ahead-log mode, one connection per
//! thread, and one short transaction per operation. Snapshots and restores use the online
//! backup interface.

use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::backup::{Backup, StepResult};
use rusqlite::{Connection, TransactionBehavior, params};

use crate::{Session, Store, decode};

const UPSERT: &str =
    "INSERT INTO kv (k, v) VALUES (?1, ?2) ON CONFLICT (k) DO UPDATE SET v = excluded.v";
const SELECT: &str = "SELECT v FROM kv WHERE k = ?1";

pub struct SqliteStore {
    path: PathBuf,
}

pub struct SqliteSession {
    connection: Connection,
}

impl Store for SqliteStore {
    type Session = SqliteSession;
    const NAME: &'static str = "sqlite";

    fn create(dir: &Path, name: &str) -> Self {
        let path = dir.join(format!("{name}.db"));
        let connection = Connection::open(&path).expect("open database");
        connection
            .execute_batch("PRAGMA synchronous = OFF")
            .expect("set synchronous");
        let mode: String = connection
            .query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))
            .expect("enable write-ahead log");
        assert_eq!(mode, "wal");
        connection
            .execute_batch("CREATE TABLE kv (k TEXT PRIMARY KEY, v BLOB NOT NULL) WITHOUT ROWID")
            .expect("create table");
        Self { path }
    }

    fn session(&self) -> SqliteSession {
        let connection = Connection::open(&self.path).expect("open session");
        connection
            .busy_timeout(Duration::from_secs(30))
            .expect("set busy timeout");
        connection
            .execute_batch("PRAGMA synchronous = OFF")
            .expect("set synchronous");
        SqliteSession { connection }
    }
}

fn copy(from: &Connection, to: &mut Connection) {
    let backup = Backup::new(from, to).expect("start backup");
    while backup.step(-1).expect("copy pages") != StepResult::Done {
        std::thread::yield_now();
    }
}

fn read(connection: &Connection, key: &str) -> i64 {
    let mut statement = connection.prepare_cached(SELECT).expect("prepare read");
    statement
        .query_row([key], |row| Ok(decode(row.get_ref(0)?.as_blob()?)))
        .expect("read")
}

impl Session for SqliteSession {
    type Snapshot = Connection;

    fn load(&mut self, entries: &[(String, Vec<u8>)]) {
        let transaction = self.connection.transaction().expect("begin load");
        {
            let mut statement = transaction.prepare_cached(UPSERT).expect("prepare load");
            for (key, value) in entries {
                statement.execute(params![key, value]).expect("load entry");
            }
        }
        transaction.commit().expect("commit load");
    }

    fn put(&mut self, key: &str, value: &[u8]) {
        let mut statement = self.connection.prepare_cached(UPSERT).expect("prepare put");
        statement.execute(params![key, value]).expect("put");
    }

    fn get(&mut self, key: &str) -> Option<usize> {
        let mut statement = self.connection.prepare_cached(SELECT).expect("prepare get");
        let mut rows = statement.query([key]).expect("get");
        let row = rows.next().expect("step")?;
        Some(
            row.get_ref(0)
                .and_then(|v| Ok(v.as_blob()?.len()))
                .expect("read value"),
        )
    }

    fn transfer(&mut self, from: &str, to: &str, amount: i64) {
        let behavior = TransactionBehavior::Immediate;
        let transaction = self
            .connection
            .transaction_with_behavior(behavior)
            .expect("begin");
        let debit = read(&transaction, from) - amount;
        let credit = read(&transaction, to) + amount;
        {
            let mut statement = transaction
                .prepare_cached(UPSERT)
                .expect("prepare transfer");
            statement
                .execute(params![from, debit.to_le_bytes()])
                .expect("debit");
            statement
                .execute(params![to, credit.to_le_bytes()])
                .expect("credit");
        }
        transaction.commit().expect("commit transfer");
    }

    fn snapshot(&mut self) -> Connection {
        let mut snapshot = Connection::open_in_memory().expect("open snapshot");
        copy(&self.connection, &mut snapshot);
        snapshot
    }

    fn snapshot_sum(snapshot: &Connection) -> i64 {
        let mut statement = snapshot.prepare("SELECT v FROM kv").expect("prepare sum");
        let values = statement.query_map([], |row| Ok(decode(row.get_ref(0)?.as_blob()?)));
        values
            .expect("sum")
            .map(|value| value.expect("value"))
            .sum()
    }

    fn key_by_key_sum(&mut self, keys: &[String]) -> i64 {
        keys.iter().map(|key| read(&self.connection, key)).sum()
    }

    fn restore(&mut self, snapshot: &Connection) {
        copy(snapshot, &mut self.connection);
    }

    fn reset(&mut self) {
        self.connection
            .execute("DELETE FROM kv", [])
            .expect("reset");
    }

    fn keys(&mut self) -> Vec<String> {
        let mut statement = self
            .connection
            .prepare("SELECT k FROM kv")
            .expect("prepare keys");
        let keys = statement.query_map([], |row| row.get(0)).expect("keys");
        keys.map(|key| key.expect("key")).collect()
    }
}

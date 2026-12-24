//! Launch counts in sqlite, one row per desktop entry id.
//!
//! Everything here blocks: call it through `spawn_blocking`. The database is a convenience, never
//! a requirement. The caller treats any error as "no counts" and carries on, so a read-only state
//! directory or a corrupt file stops the counting and nothing else.

use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, params};

/// How long a write waits for another process holding the file. Only a second shell instance with
/// the same app id can do that, and it is short.
const BUSY_TIMEOUT: Duration = Duration::from_millis(500);

/// The file inside the state directory.
pub const FILE: &str = "apps.sqlite";

/// An open database.
pub struct Db {
    conn: Connection,
}

impl Db {
    /// Opens `<state_dir>/apps.sqlite`, creating the directory, the file and the table.
    pub fn open(state_dir: &Path) -> rusqlite::Result<Self> {
        std::fs::create_dir_all(state_dir).map_err(|err| {
            rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CANTOPEN),
                Some(format!("creating {}: {err}", state_dir.display())),
            )
        })?;
        Self::from_connection(Connection::open(state_dir.join(FILE))?)
    }

    fn from_connection(conn: Connection) -> rusqlite::Result<Self> {
        conn.busy_timeout(BUSY_TIMEOUT)?;
        // A no-op on an existing table, so a read-only file still opens and can be read.
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS frequency (
                 id TEXT PRIMARY KEY,
                 count INTEGER NOT NULL DEFAULT 0
             )",
        )?;
        Ok(Self { conn })
    }

    /// Every stored count.
    pub fn counts(&self) -> rusqlite::Result<HashMap<String, i64>> {
        let mut statement = self.conn.prepare("SELECT id, count FROM frequency")?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect()
    }

    /// Adds one launch and returns the new count.
    pub fn increment(&self, id: &str) -> rusqlite::Result<i64> {
        self.conn.query_row(
            "INSERT INTO frequency (id, count) VALUES (?1, 1)
             ON CONFLICT (id) DO UPDATE SET count = count + 1
             RETURNING count",
            params![id],
            |row| row.get(0),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::icons::testutil::TempDir;

    #[test]
    fn counts_persist_across_opens() {
        let dir = TempDir::new("apps-db");
        let state = dir.path().join("nested").join("state");
        let db = Db::open(&state).expect("open creates the directory");
        assert_eq!(db.increment("a.desktop").unwrap(), 1);
        assert_eq!(db.increment("a.desktop").unwrap(), 2);
        assert_eq!(db.increment("b.desktop").unwrap(), 1);
        drop(db);

        let counts = Db::open(&state).unwrap().counts().unwrap();
        assert_eq!(counts.get("a.desktop"), Some(&2));
        assert_eq!(counts.get("b.desktop"), Some(&1));
    }

    #[test]
    fn a_state_directory_that_is_a_file_is_an_error_not_a_panic() {
        let dir = TempDir::new("apps-db-bad");
        let file = dir.touch("state");
        assert!(Db::open(&file).is_err());
    }

    #[test]
    fn a_corrupt_file_is_an_error() {
        let dir = TempDir::new("apps-db-corrupt");
        std::fs::write(dir.path().join(FILE), b"this is not a database at all").unwrap();
        assert!(Db::open(dir.path()).is_err());
    }

    #[test]
    fn a_read_only_database_reads_but_does_not_count() {
        use std::os::unix::fs::PermissionsExt;

        let dir = TempDir::new("apps-db-ro");
        Db::open(dir.path())
            .unwrap()
            .increment("a.desktop")
            .unwrap();
        let file = dir.path().join(FILE);
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o444)).unwrap();
        // Root ignores file modes, so the check below would not hold there.
        if std::fs::OpenOptions::new().append(true).open(&file).is_ok() {
            return;
        }

        let db = Db::open(dir.path()).expect("opens read-only");
        assert_eq!(db.counts().unwrap().get("a.desktop"), Some(&1));
        assert!(db.increment("a.desktop").is_err());
    }
}

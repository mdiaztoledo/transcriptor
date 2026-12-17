
pub mod activity;
pub mod ai;
pub mod lifecycle;
pub mod migrations;
pub mod rag;
pub mod search;
pub mod sessions;
pub mod settings;
pub mod transcripts;

use std::path::Path;
use std::sync::Once;

use rusqlite::Connection;
use serde::Serialize;

use crate::error::AppError;

static SQLITE_VEC_INIT: Once = Once::new();

fn ensure_sqlite_vec_registered() {
    SQLITE_VEC_INIT.call_once(|| {
        // SAFETY: `sqlite_vec::sqlite3_vec_init` is a static C entrypoint compiled via `sqlite-vec`
        // and matches SQLite's auto-extension entrypoint contract for `rusqlite::bundled`.
        #[allow(clippy::missing_transmute_annotations)]
        unsafe {
            rusqlite::ffi::sqlite3_auto_extension(Some(std::mem::transmute(
                sqlite_vec::sqlite3_vec_init as *const (),
            )));
        }
    });
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseStatus {
    pub sqlite_version: String,
    pub journal_mode: String,
    pub fts5_enabled: bool,
    pub vec_enabled: bool,
    pub vec_version: Option<String>,
    pub schema_version: i64,
    pub db_path: String,
}

pub struct Database {
    conn: Connection,
    db_path: String,
}

impl Database {
    /// Flushes the WAL into the main database file (before copying it elsewhere).
    pub fn checkpoint(&self) -> Result<(), AppError> {
        self.conn().execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
        Ok(())
    }

    /// Opens (or creates) a persistent SQLite database at `path` and runs migrations.
    pub fn open(path: &Path) -> Result<Self, AppError> {
        ensure_sqlite_vec_registered();
        let conn = Connection::open(path)?;
        let mut db = Self {
            conn,
            db_path: path.to_string_lossy().into_owned(),
        };
        db.configure_pragmas()?;
        migrations::run_migrations(&mut db.conn)?;
        Ok(db)
    }

    /// Opens an in-memory SQLite database for automated tests.
    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self, AppError> {
        ensure_sqlite_vec_registered();
        let conn = Connection::open_in_memory()?;
        let mut db = Self {
            conn,
            db_path: ":memory:".to_string(),
        };
        db.configure_pragmas()?;
        migrations::run_migrations(&mut db.conn)?;
        Ok(db)
    }

    pub(crate) fn conn(&self) -> &Connection {
        &self.conn
    }

    pub(crate) fn conn_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }

    fn configure_pragmas(&self) -> Result<(), AppError> {
        self.conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA foreign_keys = ON;
            PRAGMA synchronous = NORMAL;
            ",
        )?;
        Ok(())
    }

    pub fn status(&self) -> Result<DatabaseStatus, AppError> {
        let sqlite_version: String =
            self.conn
                .query_row("SELECT sqlite_version()", [], |row| row.get(0))?;

        let journal_mode: String =
            self.conn
                .query_row("PRAGMA journal_mode", [], |row| row.get(0))?;

        let fts5_enabled: bool = self.conn.query_row(
            "SELECT sqlite_compileoption_used('ENABLE_FTS5')",
            [],
            |row| {
                let val: i64 = row.get(0)?;
                Ok(val == 1)
            },
        )?;

        let vec_version: Option<String> = self
            .conn
            .query_row("SELECT vec_version()", [], |row| row.get(0))
            .ok();
        let vec_enabled = vec_version.is_some();

        let schema_version: i64 = self.conn.query_row(
            "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
            [],
            |row| row.get(0),
        )?;

        Ok(DatabaseStatus {
            sqlite_version,
            journal_mode,
            fts5_enabled,
            vec_enabled,
            vec_version,
            schema_version,
            db_path: self.db_path.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    #[test]
    fn in_memory_database_enables_fts5_vec_and_migrations() {
        let db = Database::open_in_memory().expect("in-memory db opens");
        let status = db.status().expect("status succeeds");
        assert!(status.fts5_enabled, "SQLite must be compiled with FTS5");
        assert!(status.vec_enabled, "sqlite-vec must be enabled");
        assert!(status.vec_version.is_some());
        assert_eq!(status.schema_version, migrations::LATEST_SCHEMA_VERSION);
        assert!(!status.sqlite_version.is_empty());
    }

    #[test]
    fn file_database_is_idempotent_on_reopen_and_uses_wal() {
        let dir = std::env::temp_dir().join(format!(
            "transcriptor_db_test_{}_{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        std::fs::create_dir_all(&dir).expect("temp dir created");
        let db_path = dir.join("test_transcriptor.db");

        {
            let db = Database::open(&db_path).expect("first open succeeds");
            let status = db.status().expect("status succeeds");
            assert_eq!(status.journal_mode.to_lowercase(), "wal");
            assert!(status.fts5_enabled);
            assert!(status.vec_enabled);
            assert_eq!(status.schema_version, migrations::LATEST_SCHEMA_VERSION);
        }

        {
            let db = Database::open(&db_path).expect("reopen succeeds");
            let status = db.status().expect("status succeeds");
            assert!(status.vec_enabled);
            assert_eq!(status.schema_version, migrations::LATEST_SCHEMA_VERSION);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}

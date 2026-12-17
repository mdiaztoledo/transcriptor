//! The activity queue and its history, kept in the database so a queue survives
//! closing the app.

use chrono::Utc;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::db::Database;
use crate::error::AppError;

/// How many finished tasks are kept in the history.
pub const HISTORY_LIMIT: usize = 50;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ActivityTaskRecord {
    pub id: String,
    pub kind: String,
    pub label: String,
    pub session_id: Option<String>,
    pub status: String,
    pub position: i64,
    pub message: String,
    pub result_session_id: Option<String>,
    pub created_at: String,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
}

/// A task as stored: the record plus what is needed to run it.
#[derive(Debug, Clone)]
pub struct StoredTask {
    pub record: ActivityTaskRecord,
    pub params_json: String,
}

const COLS: &str = "id, kind, label, session_id, status, position, message, result_session_id, created_at, started_at, finished_at";

fn map_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ActivityTaskRecord> {
    Ok(ActivityTaskRecord {
        id: row.get(0)?,
        kind: row.get(1)?,
        label: row.get(2)?,
        session_id: row.get(3)?,
        status: row.get(4)?,
        position: row.get(5)?,
        message: row.get(6)?,
        result_session_id: row.get(7)?,
        created_at: row.get(8)?,
        started_at: row.get(9)?,
        finished_at: row.get(10)?,
    })
}

impl Database {
    /// Adds a task at the end of the queue.
    pub fn enqueue_activity(
        &self,
        id: &str,
        kind: &str,
        label: &str,
        session_id: Option<&str>,
        params_json: &str,
    ) -> Result<ActivityTaskRecord, AppError> {
        let now = Utc::now().to_rfc3339();
        let next: i64 = self.conn().query_row(
            "SELECT COALESCE(MAX(position), 0) + 1 FROM activity_tasks WHERE status IN ('queued', 'running')",
            [],
            |r| r.get(0),
        )?;
        self.conn().execute(
            "INSERT INTO activity_tasks (id, kind, label, session_id, params_json, status, position, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 'queued', ?6, ?7)",
            params![id, kind, label, session_id, params_json, next, now],
        )?;
        self.get_activity(id)
    }

    pub fn get_activity(&self, id: &str) -> Result<ActivityTaskRecord, AppError> {
        self.conn()
            .query_row(&format!("SELECT {COLS} FROM activity_tasks WHERE id = ?1"), params![id], map_row)
            .optional()?
            .ok_or_else(|| AppError::Database("No se encontró esa actividad.".to_string()))
    }

    pub fn get_activity_params(&self, id: &str) -> Result<String, AppError> {
        self.conn()
            .query_row("SELECT params_json FROM activity_tasks WHERE id = ?1", params![id], |r| r.get(0))
            .optional()?
            .ok_or_else(|| AppError::Database("No se encontró esa actividad.".to_string()))
    }

    /// Queued and running tasks, in the order they will run.
    pub fn list_open_activity(&self) -> Result<Vec<ActivityTaskRecord>, AppError> {
        let mut stmt = self.conn().prepare(&format!(
            "SELECT {COLS} FROM activity_tasks WHERE status IN ('queued', 'running') ORDER BY CASE status WHEN 'running' THEN 0 ELSE 1 END, position ASC, created_at ASC"
        ))?;
        let rows = stmt.query_map([], map_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Finished tasks, newest first.
    pub fn list_activity_history(&self) -> Result<Vec<ActivityTaskRecord>, AppError> {
        let mut stmt = self.conn().prepare(&format!(
            "SELECT {COLS} FROM activity_tasks WHERE status IN ('done', 'failed', 'cancelled') ORDER BY finished_at DESC LIMIT {HISTORY_LIMIT}"
        ))?;
        let rows = stmt.query_map([], map_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// The first queued task (the one to run next).
    pub fn next_queued_activity(&self) -> Result<Option<ActivityTaskRecord>, AppError> {
        Ok(self
            .conn()
            .query_row(
                &format!("SELECT {COLS} FROM activity_tasks WHERE status = 'queued' ORDER BY position ASC, created_at ASC LIMIT 1"),
                [],
                map_row,
            )
            .optional()?)
    }

    /// Marks a task running only if it is still queued. Returns false when it was not
    /// (cancelled in the meantime), so the worker does not run it.
    pub fn mark_activity_running(&self, id: &str) -> Result<bool, AppError> {
        let n = self.conn().execute(
            "UPDATE activity_tasks SET status = 'running', started_at = ?1 WHERE id = ?2 AND status = 'queued'",
            params![Utc::now().to_rfc3339(), id],
        )?;
        Ok(n == 1)
    }

    pub fn finish_activity(&self, id: &str, status: &str, message: &str, result_session_id: Option<&str>) -> Result<(), AppError> {
        self.conn().execute(
            "UPDATE activity_tasks SET status = ?1, message = ?2, result_session_id = ?3, finished_at = ?4 WHERE id = ?5",
            params![status, message, result_session_id, Utc::now().to_rfc3339(), id],
        )?;
        // The history is bounded.
        self.conn().execute(
            &format!(
                "DELETE FROM activity_tasks WHERE status IN ('done', 'failed', 'cancelled') AND id NOT IN (
                   SELECT id FROM activity_tasks WHERE status IN ('done', 'failed', 'cancelled') ORDER BY finished_at DESC LIMIT {HISTORY_LIMIT})"
            ),
            [],
        )?;
        Ok(())
    }

    /// A task that was running when the app closed goes back to the queue (it starts
    /// again: results are only saved at the end).
    pub fn requeue_interrupted_activity(&self) -> Result<usize, AppError> {
        Ok(self.conn().execute("UPDATE activity_tasks SET status = 'queued', started_at = NULL WHERE status = 'running'", [])?)
    }

    pub fn clear_activity_history(&self) -> Result<usize, AppError> {
        Ok(self.conn().execute("DELETE FROM activity_tasks WHERE status IN ('done', 'failed', 'cancelled')", [])?)
    }

    /// Puts a queued task at `to` (0 = first of the queued ones). Positions stay dense.
    pub fn move_queued_activity(&mut self, id: &str, to: usize) -> Result<(), AppError> {
        let tx = self.conn_mut().transaction()?;
        let mut ids: Vec<String> = {
            let mut stmt = tx.prepare("SELECT id FROM activity_tasks WHERE status = 'queued' ORDER BY position ASC, created_at ASC")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        let Some(from) = ids.iter().position(|x| x == id) else {
            return Err(AppError::Database("Esa tarea ya no está en la cola.".to_string()));
        };
        let item = ids.remove(from);
        ids.insert(to.min(ids.len()), item);
        // The running task (if any) keeps position 0; queued ones follow it.
        let base: i64 = tx.query_row("SELECT COALESCE(MAX(position), 0) FROM activity_tasks WHERE status = 'running'", [], |r| r.get(0))?;
        for (i, qid) in ids.iter().enumerate() {
            tx.execute("UPDATE activity_tasks SET position = ?1 WHERE id = ?2", params![base + 1 + i64::try_from(i).unwrap_or(0), qid])?;
        }
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(db: &Database) -> Vec<String> {
        db.list_open_activity().expect("list").into_iter().map(|t| t.id).collect()
    }

    #[test]
    fn the_queue_keeps_order_moves_tasks_and_survives_a_restart() {
        let mut db = Database::open_in_memory().expect("db");
        for n in ["a", "b", "c"] {
            db.enqueue_activity(n, "import", n, None, "{}").expect("enqueue");
        }
        assert_eq!(ids(&db), vec!["a", "b", "c"]);
        assert_eq!(db.next_queued_activity().expect("next").map(|t| t.id), Some("a".to_string()));
        db.mark_activity_running("a").expect("run");
        // Another one jumps the queue: it goes right after the running one, not before.
        db.move_queued_activity("c", 0).expect("move");
        assert_eq!(ids(&db), vec!["a", "c", "b"]);
        assert_eq!(db.next_queued_activity().expect("next").map(|t| t.id), Some("c".to_string()));
        // The app closed while «a» ran: it is queued again, first.
        assert_eq!(db.requeue_interrupted_activity().expect("requeue"), 1);
        assert!(db.list_open_activity().expect("list").iter().all(|t| t.status == "queued"));
        db.finish_activity("a", "done", "54 fragmentos", Some("s1")).expect("finish");
        let hist = db.list_activity_history().expect("hist");
        assert_eq!((hist.len(), hist[0].result_session_id.as_deref()), (1, Some("s1")));
        assert_eq!(db.clear_activity_history().expect("clear"), 1);
        assert!(db.move_queued_activity("zzz", 0).is_err());
    }

    /// The worker's life cycle for one task, on the real schema: queued → running →
    /// done, visible in the history with its result; a restart in the middle requeues it.
    #[test]
    fn a_task_goes_queued_running_done_and_is_in_the_history() {
        let db = Database::open_in_memory().expect("db");
        db.enqueue_activity("x", "import", "reunion.m4a", None, "{}").expect("enqueue");
        let next = db.next_queued_activity().expect("next").expect("one queued");
        assert_eq!(next.id, "x");
        db.mark_activity_running("x").expect("running");
        assert_eq!(db.get_activity("x").expect("get").status, "running");
        assert!(db.next_queued_activity().expect("next").is_none(), "nothing else starts while it runs");
        db.finish_activity("x", "done", "54 fragmentos transcritos.", Some("sesion-1")).expect("done");
        let rec = db.get_activity("x").expect("get");
        assert_eq!((rec.status.as_str(), rec.result_session_id.as_deref()), ("done", Some("sesion-1")));
        assert_eq!(db.list_activity_history().expect("hist")[0].id, "x");
        assert!(db.list_open_activity().expect("open").is_empty());
    }

    /// Closing the app with a task running must not record it as cancelled: it goes back
    /// to the queue (`requeue_interrupted_activity`), and the next start runs it.
    #[test]
    fn a_task_interrupted_by_closing_is_queued_again_not_cancelled() {
        let db = Database::open_in_memory().expect("db");
        db.enqueue_activity("x", "import", "larga.m4a", None, "{}").expect("enqueue");
        db.mark_activity_running("x").expect("run");
        assert_eq!(db.requeue_interrupted_activity().expect("requeue"), 1);
        let t = db.get_activity("x").expect("get");
        assert_eq!(t.status, "queued", "back in the queue, not cancelled");
        assert!(db.list_activity_history().expect("hist").is_empty(), "and not in the history");
    }

    /// Cancelled just before the worker picks it up: it must not run. The worker marks a
    /// task running only if it is still queued, so the cancel wins.
    #[test]
    fn a_task_cancelled_before_it_starts_does_not_run() {
        let db = Database::open_in_memory().expect("db");
        db.enqueue_activity("y", "import", "y", None, "{}").expect("enqueue");
        db.finish_activity("y", "cancelled", "Cancelada antes de empezar.", None).expect("cancel");
        assert!(!db.mark_activity_running("y").expect("start"), "a cancelled task is not started");
        assert_eq!(db.get_activity("y").expect("get").status, "cancelled");
    }

    #[test]
    fn the_history_is_bounded() {
        let db = Database::open_in_memory().expect("db");
        for i in 0..(HISTORY_LIMIT + 7) {
            let id = format!("t{i}");
            db.enqueue_activity(&id, "import", &id, None, "{}").expect("enqueue");
            db.finish_activity(&id, "done", "", None).expect("finish");
        }
        assert_eq!(db.list_activity_history().expect("hist").len(), HISTORY_LIMIT);
    }
}

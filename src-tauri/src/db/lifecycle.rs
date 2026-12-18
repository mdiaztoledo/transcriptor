//! Session lifecycle: archive, trash (soft delete), batch operations, recovery of
//! sessions left "in progress", re-transcription and maintenance reports.

use chrono::Utc;
use rusqlite::{params, OptionalExtension};

use crate::db::sessions::{GapRecord, MaintenanceReport, NewSegmentInput};
use crate::db::Database;
use crate::error::AppError;

/// (id, title, audio path, duration ms, in trash).
pub type SessionAudioRow = (String, String, String, u64, bool);

impl Database {
    // --- Transcription gaps ---

    pub fn list_gaps(&self, session_id: &str) -> Result<Vec<GapRecord>, AppError> {
        let mut stmt = self.conn().prepare(
            "SELECT id, session_id, start_ms, end_ms FROM transcription_gaps WHERE session_id = ?1 ORDER BY start_ms",
        )?;
        let rows = stmt
            .query_map(params![session_id], |r| {
                Ok(GapRecord {
                    id: r.get(0)?,
                    session_id: r.get(1)?,
                    start_ms: u64::try_from(r.get::<_, i64>(2)?.max(0)).unwrap_or(0),
                    end_ms: u64::try_from(r.get::<_, i64>(3)?.max(0)).unwrap_or(0),
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Records an untranscribed stretch. Overlapping or touching gaps are merged.
    pub fn add_gap(&mut self, session_id: &str, start_ms: u64, end_ms: u64) -> Result<(), AppError> {
        if end_ms <= start_ms.saturating_add(500) {
            return Ok(()); // sub-second gaps are noise
        }
        let (mut start, mut end) = (start_ms, end_ms);
        let tx = self.conn_mut().transaction()?;
        let overlapping: Vec<(i64, i64, i64)> = {
            let mut stmt = tx.prepare(
                "SELECT id, start_ms, end_ms FROM transcription_gaps
                 WHERE session_id = ?1 AND start_ms <= ?3 AND end_ms >= ?2",
            )?;
            let rows = stmt
                .query_map(
                    params![session_id, i64::try_from(start).unwrap_or(i64::MAX), i64::try_from(end).unwrap_or(i64::MAX)],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )?
                .collect::<Result<Vec<_>, _>>()?;
            rows
        };
        for (id, s0, e0) in overlapping {
            start = start.min(u64::try_from(s0.max(0)).unwrap_or(0));
            end = end.max(u64::try_from(e0.max(0)).unwrap_or(0));
            tx.execute("DELETE FROM transcription_gaps WHERE id = ?1", params![id])?;
        }
        tx.execute(
            "INSERT INTO transcription_gaps (session_id, start_ms, end_ms, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![
                session_id,
                i64::try_from(start).unwrap_or(i64::MAX),
                i64::try_from(end).unwrap_or(i64::MAX),
                Utc::now().to_rfc3339()
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn clear_gaps(&self, session_id: &str) -> Result<(), AppError> {
        self.conn()
            .execute("DELETE FROM transcription_gaps WHERE session_id = ?1", params![session_id])?;
        Ok(())
    }

    /// Inserts segments produced for a gap and removes that gap.
    pub fn fill_gap(
        &mut self,
        gap_id: i64,
        segments: &[NewSegmentInput],
    ) -> Result<usize, AppError> {
        let session_id: String = self
            .conn()
            .query_row("SELECT session_id FROM transcription_gaps WHERE id = ?1", params![gap_id], |r| r.get(0))
            .map_err(|_| AppError::Database("Ese tramo ya no está pendiente.".to_string()))?;
        let n = self.insert_segments_batch(&session_id, segments)?;
        self.conn()
            .execute("DELETE FROM transcription_gaps WHERE id = ?1", params![gap_id])?;
        Ok(n)
    }

    pub fn set_sessions_archived(&mut self, ids: &[String], archived: bool) -> Result<usize, AppError> {
        let now = Utc::now().to_rfc3339();
        let value: Option<&str> = archived.then_some(now.as_str());
        let tx = self.conn_mut().transaction()?;
        let mut changed = 0;
        for id in ids {
            changed += tx.execute(
                "UPDATE sessions SET archived_at = ?1, updated_at = ?2 WHERE id = ?3",
                params![value, now, id],
            )?;
        }
        tx.commit()?;
        Ok(changed)
    }

    /// Moves sessions to the trash. They disappear from lists and searches and are
    /// purged after the configured retention period.
    pub fn trash_sessions(&mut self, ids: &[String]) -> Result<usize, AppError> {
        let now = Utc::now().to_rfc3339();
        let tx = self.conn_mut().transaction()?;
        let mut changed = 0;
        for id in ids {
            changed += tx.execute(
                "UPDATE sessions SET deleted_at = ?1, updated_at = ?1 WHERE id = ?2 AND deleted_at IS NULL",
                params![now, id],
            )?;
        }
        tx.commit()?;
        Ok(changed)
    }

    /// Takes sessions out of the trash and the archive.
    pub fn restore_sessions(&mut self, ids: &[String]) -> Result<usize, AppError> {
        let now = Utc::now().to_rfc3339();
        let tx = self.conn_mut().transaction()?;
        let mut changed = 0;
        for id in ids {
            changed += tx.execute(
                "UPDATE sessions SET deleted_at = NULL, archived_at = NULL, updated_at = ?1 WHERE id = ?2",
                params![now, id],
            )?;
        }
        tx.commit()?;
        Ok(changed)
    }

    /// Permanently deletes sessions; returns the audio files to remove from disk.
    pub fn delete_sessions_permanently(&mut self, ids: &[String]) -> Result<Vec<String>, AppError> {
        let mut audio = Vec::new();
        for id in ids {
            if let Some(path) = self.delete_session(id)? {
                audio.push(path);
            }
        }
        Ok(audio)
    }

    /// Detaches the audio from sessions, keeping text and notes. Returns paths to delete.
    pub fn clear_sessions_audio(&mut self, ids: &[String]) -> Result<Vec<String>, AppError> {
        let now = Utc::now().to_rfc3339();
        let tx = self.conn_mut().transaction()?;
        let mut paths = Vec::new();
        for id in ids {
            let path: Option<String> = tx
                .query_row("SELECT audio_path FROM sessions WHERE id = ?1", params![id], |r| r.get(0))
                .optional()?
                .flatten();
            if let Some(p) = path {
                tx.execute(
                    "UPDATE sessions SET audio_path = NULL, updated_at = ?1 WHERE id = ?2",
                    params![now, id],
                )?;
                paths.push(p);
            }
        }
        tx.commit()?;
        Ok(paths)
    }

    pub fn move_sessions_to_folder(&mut self, ids: &[String], folder_id: Option<&str>) -> Result<usize, AppError> {
        let now = Utc::now().to_rfc3339();
        let tx = self.conn_mut().transaction()?;
        let mut changed = 0;
        for id in ids {
            changed += tx.execute(
                "UPDATE sessions SET folder_id = ?1, updated_at = ?2 WHERE id = ?3",
                params![folder_id, now, id],
            )?;
        }
        tx.commit()?;
        Ok(changed)
    }

    pub fn add_tag_to_sessions(&mut self, ids: &[String], tag_id: &str) -> Result<usize, AppError> {
        let tx = self.conn_mut().transaction()?;
        let mut changed = 0;
        for id in ids {
            changed += tx.execute(
                "INSERT OR IGNORE INTO session_tags (session_id, tag_id) VALUES (?1, ?2)",
                params![id, tag_id],
            )?;
        }
        tx.commit()?;
        Ok(changed)
    }

    /// Adds and removes several tags on several sessions in one transaction. Tags that
    /// do not exist are ignored (never created by accident). Returns links changed.
    pub fn set_tags_on_sessions(&mut self, ids: &[String], add: &[String], remove: &[String]) -> Result<usize, AppError> {
        let tx = self.conn_mut().transaction()?;
        let mut changed = 0;
        for id in ids {
            for tag in add {
                changed += tx.execute(
                    "INSERT OR IGNORE INTO session_tags (session_id, tag_id)
                     SELECT ?1, ?2 WHERE EXISTS (SELECT 1 FROM tags WHERE id = ?2)
                       AND EXISTS (SELECT 1 FROM sessions WHERE id = ?1)",
                    params![id, tag],
                )?;
            }
            for tag in remove {
                changed += tx.execute("DELETE FROM session_tags WHERE session_id = ?1 AND tag_id = ?2", params![id, tag])?;
            }
            if !add.is_empty() || !remove.is_empty() {
                tx.execute("UPDATE sessions SET updated_at = ?1 WHERE id = ?2", params![Utc::now().to_rfc3339(), id])?;
            }
        }
        tx.commit()?;
        Ok(changed)
    }

    /// Ids of trashed sessions older than `days`.
    pub fn expired_trash_ids(&self, days: u32) -> Result<Vec<String>, AppError> {
        let cutoff = (Utc::now() - chrono::Duration::days(i64::from(days))).to_rfc3339();
        let mut stmt = self
            .conn()
            .prepare("SELECT id FROM sessions WHERE deleted_at IS NOT NULL AND deleted_at < ?1")?;
        let ids = stmt
            .query_map(params![cutoff], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ids)
    }

    pub fn trashed_ids(&self) -> Result<Vec<String>, AppError> {
        let mut stmt = self.conn().prepare("SELECT id FROM sessions WHERE deleted_at IS NOT NULL")?;
        let ids = stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ids)
    }

    /// Sessions still marked as running (`ended_at` NULL), except `exclude` (the live one).
    pub fn unfinished_sessions(&self, exclude: &[String]) -> Result<Vec<(String, Option<String>)>, AppError> {
        let mut stmt = self
            .conn()
            .prepare("SELECT id, audio_path FROM sessions WHERE ended_at IS NULL")?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows.into_iter().filter(|(id, _)| !exclude.contains(id)).collect())
    }

    /// Closes a session left "in progress" (crash or forced exit). The duration is
    /// the larger of the recovered audio length and the last transcribed segment.
    pub fn finalize_session_now(
        &self,
        session_id: &str,
        audio_duration_ms: Option<u64>,
        audio_path: Option<&str>,
    ) -> Result<(), AppError> {
        let last_segment_end: i64 = self.conn().query_row(
            "SELECT COALESCE(MAX(end_ms), 0) FROM segments WHERE session_id = ?1",
            params![session_id],
            |r| r.get(0),
        )?;
        let duration = audio_duration_ms
            .unwrap_or(0)
            .max(u64::try_from(last_segment_end.max(0)).unwrap_or(0));
        let now = Utc::now().to_rfc3339();
        self.conn().execute(
            "UPDATE sessions
             SET ended_at = ?1, updated_at = ?1,
                 duration_ms = MAX(duration_ms, ?2),
                 audio_path = COALESCE(?3, audio_path)
             WHERE id = ?4",
            params![now, i64::try_from(duration).unwrap_or(i64::MAX), audio_path, session_id],
        )?;
        Ok(())
    }

    /// Replaces every segment of a session (re-transcription). Notes, tags and AI
    /// outputs are untouched; the session's RAG chunks are dropped so they get rebuilt.
    pub fn replace_session_segments(
        &mut self,
        session_id: &str,
        segments: &[NewSegmentInput],
        stt_model: &str,
        stt_engine: &str,
        language: &str,
    ) -> Result<usize, AppError> {
        self.ensure_session_exists_pub(session_id)?;
        let now = Utc::now().to_rfc3339();
        let tx = self.conn_mut().savepoint()?; // savepoint: may run inside a larger all-or-nothing step
        tx.execute(
            "DELETE FROM chunk_embeddings WHERE chunk_id IN (SELECT id FROM chunks WHERE session_id = ?1)",
            params![session_id],
        )?;
        tx.execute("DELETE FROM chunks WHERE session_id = ?1", params![session_id])?;
        tx.execute("DELETE FROM segments WHERE session_id = ?1", params![session_id])?;
        tx.execute("DELETE FROM transcription_gaps WHERE session_id = ?1", params![session_id])?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO segments (session_id, speaker_label, channel, start_ms, end_ms, text, confidence, is_edited)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0)",
            )?;
            for seg in segments {
                stmt.execute(params![
                    session_id,
                    seg.speaker_label,
                    seg.channel,
                    i64::try_from(seg.start_ms).unwrap_or(i64::MAX),
                    i64::try_from(seg.end_ms).unwrap_or(i64::MAX),
                    seg.text,
                    seg.confidence,
                ])?;
            }
        }
        tx.execute(
            "UPDATE sessions SET stt_model = ?1, stt_engine = ?2, language = ?3, updated_at = ?4,
                    edited_at = NULL, removed_lines = 0 WHERE id = ?5",
            params![stt_model, stt_engine, language, now, session_id],
        )?;
        tx.commit()?;
        Ok(segments.len())
    }

    pub fn maintenance_report(&self) -> Result<MaintenanceReport, AppError> {
        let count = |sql: &str| -> Result<usize, AppError> {
            let n: i64 = self.conn().query_row(sql, [], |r| r.get(0))?;
            Ok(usize::try_from(n.max(0)).unwrap_or(0))
        };
        Ok(MaintenanceReport {
            active_sessions: count(
                "SELECT COUNT(*) FROM sessions WHERE deleted_at IS NULL AND archived_at IS NULL",
            )?,
            archived_sessions: count(
                "SELECT COUNT(*) FROM sessions WHERE deleted_at IS NULL AND archived_at IS NOT NULL",
            )?,
            trashed_sessions: count("SELECT COUNT(*) FROM sessions WHERE deleted_at IS NOT NULL")?,
            unfinished_sessions: count("SELECT COUNT(*) FROM sessions WHERE ended_at IS NULL")?,
            untranscribed_sessions: count(
                "SELECT COUNT(*) FROM sessions s WHERE s.deleted_at IS NULL AND s.audio_path IS NOT NULL
                 AND NOT EXISTS (SELECT 1 FROM segments g WHERE g.session_id = s.id)",
            )?,
            empty_sessions: count(
                "SELECT COUNT(*) FROM sessions s WHERE s.deleted_at IS NULL AND s.audio_path IS NULL
                 AND s.ended_at IS NOT NULL
                 AND NOT EXISTS (SELECT 1 FROM segments g WHERE g.session_id = s.id)
                 AND NOT EXISTS (SELECT 1 FROM notes n WHERE n.session_id = s.id)",
            )?,
        })
    }

    /// Ids of finished sessions with no audio, text or notes.
    pub fn empty_session_ids(&self) -> Result<Vec<String>, AppError> {
        let mut stmt = self.conn().prepare(
            "SELECT s.id FROM sessions s WHERE s.deleted_at IS NULL AND s.audio_path IS NULL AND s.ended_at IS NOT NULL
             AND NOT EXISTS (SELECT 1 FROM segments g WHERE g.session_id = s.id)
             AND NOT EXISTS (SELECT 1 FROM notes n WHERE n.session_id = s.id)",
        )?;
        let ids = stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ids)
    }

    pub fn audio_path_of(&self, session_id: &str) -> Result<Option<String>, AppError> {
        Ok(self
            .conn()
            .query_row("SELECT audio_path FROM sessions WHERE id = ?1", params![session_id], |r| r.get(0))
            .optional()?
            .flatten())
    }

/// (id, title) of every session that has text, for reindexing the whole library.
    pub fn all_indexable_sessions(&self) -> Result<Vec<(String, String)>, AppError> {
        let mut stmt = self.conn().prepare(
            "SELECT s.id, s.title FROM sessions s
             WHERE s.deleted_at IS NULL AND EXISTS (SELECT 1 FROM segments seg WHERE seg.session_id = s.id)
             ORDER BY s.started_at DESC",
        )?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Records which model and language a session was (last) transcribed with.
    pub fn set_session_stt(&self, session_id: &str, model: &str, engine: &str, language: &str) -> Result<(), AppError> {
        self.conn().execute(
            "UPDATE sessions SET stt_model = ?1, stt_engine = ?2, language = ?3, updated_at = ?4 WHERE id = ?5",
            params![model, engine, language, Utc::now().to_rfc3339(), session_id],
        )?;
        Ok(())
    }

    pub fn set_audio_path(&self, session_id: &str, path: &str) -> Result<(), AppError> {
        self.conn().execute(
            "UPDATE sessions SET audio_path = ?1, updated_at = ?2 WHERE id = ?3",
            params![path, Utc::now().to_rfc3339(), session_id],
        )?;
        Ok(())
    }

    /// (id, title, audio path, duration ms, in trash) of every session with audio.
    pub fn all_session_audio(&self) -> Result<Vec<SessionAudioRow>, AppError> {
        let mut stmt = self
            .conn()
            .prepare("SELECT id, title, audio_path, duration_ms, deleted_at IS NOT NULL FROM sessions WHERE audio_path IS NOT NULL")?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    u64::try_from(r.get::<_, i64>(3)?.max(0)).unwrap_or(0),
                    r.get::<_, bool>(4)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// (id, audio path) of every session that has audio, optionally limited to `ids`.
    pub fn sessions_with_audio(&self, ids: Option<&[String]>) -> Result<Vec<(String, String)>, AppError> {
        let mut stmt = self.conn().prepare(
            "SELECT id, audio_path FROM sessions WHERE audio_path IS NOT NULL AND deleted_at IS NULL AND ended_at IS NOT NULL",
        )?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows
            .into_iter()
            .filter(|(id, _)| ids.map(|list| list.contains(id)).unwrap_or(true))
            .collect())
    }

    /// Rewrites stored audio paths after the data folder moved.
    pub fn rebase_audio_paths(&self, old_dir: &str, new_dir: &str) -> Result<usize, AppError> {
        let changed = self.conn().execute(
            "UPDATE sessions SET audio_path = ?2 || substr(audio_path, length(?1) + 1)
             WHERE audio_path IS NOT NULL AND substr(audio_path, 1, length(?1)) = ?1",
            params![old_dir, new_dir],
        )?;
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use crate::db::sessions::{CreateSessionInput, NewSegmentInput, SessionFilter};
    use crate::db::Database;

    fn session(db: &Database, title: &str) -> String {
        db.create_session(&CreateSessionInput {
            title: title.to_string(),
            capture_mode: "dual".to_string(),
            source_app: None,
            stt_model: "whisper-tiny".to_string(),
            stt_engine: "whisper.cpp".to_string(),
            language: "es".to_string(),
            audio_path: None,
            folder_id: None,
        })
        .expect("session")
        .id
    }

    fn titles(db: &Database, view: &str) -> Vec<String> {
        db.list_sessions(&SessionFilter {
            view: Some(view.to_string()),
            ..Default::default()
        })
        .expect("list")
        .into_iter()
        .map(|s| s.title)
        .collect()
    }

    #[test]
    fn archive_trash_restore_and_purge() {
        let mut db = Database::open_in_memory().expect("db");
        let a = session(&db, "A");
        let b = session(&db, "B");
        let c = session(&db, "C");

        db.set_sessions_archived(std::slice::from_ref(&a), true).expect("archive");
        db.trash_sessions(std::slice::from_ref(&b)).expect("trash");
        assert_eq!(titles(&db, "active"), vec!["C".to_string()]);
        assert_eq!(titles(&db, "archived"), vec!["A".to_string()]);
        assert_eq!(titles(&db, "trash"), vec!["B".to_string()]);

        let report = db.maintenance_report().expect("report");
        assert_eq!(report.active_sessions, 1);
        assert_eq!(report.archived_sessions, 1);
        assert_eq!(report.trashed_sessions, 1);

        db.restore_sessions(std::slice::from_ref(&b)).expect("restore");
        assert_eq!(titles(&db, "active").len(), 2);

        db.trash_sessions(std::slice::from_ref(&c)).expect("trash c");
        assert!(db.expired_trash_ids(30).expect("expired").is_empty());
        db.delete_sessions_permanently(&db.trashed_ids().expect("ids")).expect("purge");
        assert!(titles(&db, "trash").is_empty());
        assert_eq!(titles(&db, "all").len(), 2);
    }

    #[test]
    fn retranscription_replaces_segments_but_keeps_notes() {
        let mut db = Database::open_in_memory().expect("db");
        let id = session(&db, "Reunión");
        db.insert_segment(
            &id,
            &NewSegmentInput {
                speaker_label: String::new(),
                channel: "mic".to_string(),
                start_ms: 0,
                end_ms: 1_000,
                text: "texto viejo".to_string(),
                confidence: None,
            },
        )
        .expect("seg");
        db.create_note(&id, 500, "nota importante").expect("note");

        db.replace_session_segments(
            &id,
            &[NewSegmentInput {
                speaker_label: String::new(),
                channel: "mic".to_string(),
                start_ms: 0,
                end_ms: 1_200,
                text: "texto nuevo".to_string(),
                confidence: None,
            }],
            "whisper-large",
            "whisper.cpp",
            "es",
        )
        .expect("replace");

        let detail = db.get_session_detail(&id).expect("detail");
        assert_eq!(detail.segments.len(), 1);
        assert_eq!(detail.segments[0].text, "texto nuevo");
        assert_eq!(detail.notes.len(), 1);
        assert_eq!(detail.session.stt_model, "whisper-large");
    }

    #[test]
    fn several_tags_on_several_sessions_at_once() {
        let mut db = Database::open_in_memory().expect("db");
        let mk = |db: &Database, t: &str| db.create_session(&crate::db::sessions::CreateSessionInput {
            title: t.into(), capture_mode: "micOnly".into(), source_app: None, stt_model: String::new(),
            stt_engine: String::new(), language: "es".into(), audio_path: None, folder_id: None,
        }).expect("s").id;
        let s1 = mk(&db, "a");
        let s2 = mk(&db, "b");
        let t1 = db.create_or_get_tag("cliente", None).expect("t1").id;
        let t2 = db.create_or_get_tag("urgente", None).expect("t2").id;
        let ids = vec![s1.clone(), s2.clone()];
        // 2 sessions x 2 tags, plus a tag id that does not exist (ignored, not created).
        let n = db.set_tags_on_sessions(&ids, &[t1.clone(), t2.clone(), "no-existe".into()], &[]).expect("add");
        assert_eq!(n, 4);
        assert_eq!(db.set_tags_on_sessions(&ids, std::slice::from_ref(&t1), &[]).expect("again"), 0, "adding twice is a no-op");
        let tags_of = |db: &Database, s: &str| db.get_session_summary(s).expect("sum").tags.len();
        assert_eq!((tags_of(&db, &s1), tags_of(&db, &s2)), (2, 2));
        db.set_tags_on_sessions(std::slice::from_ref(&s1), &[], std::slice::from_ref(&t2)).expect("remove");
        assert_eq!((tags_of(&db, &s1), tags_of(&db, &s2)), (1, 2));
    }

    #[test]
    fn stuck_sessions_are_finalized() {
        let db = Database::open_in_memory().expect("db");
        let id = session(&db, "Colgada");
        assert_eq!(db.unfinished_sessions(&[]).expect("unfinished").len(), 1);
        db.finalize_session_now(&id, Some(42_000), None).expect("finalize");
        assert!(db.unfinished_sessions(&[]).expect("unfinished").is_empty());
        let s = db.get_session_summary(&id).expect("summary");
        assert_eq!(s.duration_ms, 42_000);
        assert!(s.ended_at.is_some());
    }
}

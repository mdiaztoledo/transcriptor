//! Supporting transcripts of a session (Teams, other tools, earlier versions).

use chrono::Utc;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::db::sessions::NewSegmentInput;
use crate::db::Database;
use crate::error::AppError;
use crate::transcripts::parse::ParsedLine;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionTranscriptRecord {
    pub id: String,
    pub session_id: String,
    pub title: String,
    pub source: String,
    pub file_name: Option<String>,
    pub word_count: usize,
    pub has_times: bool,
    pub speakers: Vec<String>,
    pub use_in_ai: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionTranscriptDetail {
    #[serde(flatten)]
    pub record: SessionTranscriptRecord,
    pub lines: Vec<ParsedLine>,
}

pub struct NewTranscript<'a> {
    pub session_id: &'a str,
    pub title: &'a str,
    pub source: &'a str,
    pub file_name: Option<&'a str>,
    pub lines: &'a [ParsedLine],
    pub has_times: bool,
}

const COLS: &str = "id, session_id, title, source, file_name, word_count, has_times, speakers, use_in_ai, created_at, updated_at";

fn map_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SessionTranscriptRecord> {
    let speakers: String = row.get(7)?;
    Ok(SessionTranscriptRecord {
        id: row.get(0)?,
        session_id: row.get(1)?,
        title: row.get(2)?,
        source: row.get(3)?,
        file_name: row.get(4)?,
        word_count: usize::try_from(row.get::<_, i64>(5)?.max(0)).unwrap_or(0),
        has_times: row.get::<_, i64>(6)? != 0,
        speakers: speakers.split('\n').filter(|s| !s.is_empty()).map(ToString::to_string).collect(),
        use_in_ai: row.get::<_, i64>(8)? != 0,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
    })
}

pub fn plain_text(lines: &[ParsedLine]) -> String {
    let mut out = String::new();
    for l in lines {
        if !l.speaker.is_empty() {
            out.push_str(&l.speaker);
            out.push_str(": ");
        }
        out.push_str(&l.text);
        out.push('\n');
    }
    out
}

impl Database {
    /// Runs several steps as one: either all of them stay or none does. Works even when
    /// the steps open their own transactions (an outer one turns them into nested savepoints).
    pub fn all_or_nothing<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T, AppError>) -> Result<T, AppError> {
        self.conn().execute_batch("BEGIN IMMEDIATE")?;
        match f(self) {
            Ok(v) => {
                self.conn().execute_batch("COMMIT")?;
                Ok(v)
            }
            Err(e) => {
                let _ = self.conn().execute_batch("ROLLBACK");
                Err(e)
            }
        }
    }

    pub fn list_session_transcripts(&self, session_id: &str) -> Result<Vec<SessionTranscriptRecord>, AppError> {
        let mut stmt = self
            .conn()
            .prepare(&format!("SELECT {COLS} FROM session_transcripts WHERE session_id = ?1 ORDER BY created_at ASC"))?;
        let rows = stmt.query_map(params![session_id], map_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn get_session_transcript(&self, id: &str) -> Result<SessionTranscriptDetail, AppError> {
        let (record, json) = self
            .conn()
            .query_row(
                &format!("SELECT {COLS}, lines_json FROM session_transcripts WHERE id = ?1"),
                params![id],
                |row| Ok((map_row(row)?, row.get::<_, String>(11)?)),
            )
            .optional()?
            .ok_or_else(|| AppError::Database("No se encontró esa transcripción.".to_string()))?;
        let lines: Vec<ParsedLine> =
            serde_json::from_str(&json).map_err(|e| AppError::Database(format!("Transcripción dañada ({e}).")))?;
        Ok(SessionTranscriptDetail { record, lines })
    }

    pub fn insert_session_transcript(&self, t: &NewTranscript<'_>) -> Result<SessionTranscriptRecord, AppError> {
        self.ensure_session_exists_pub(t.session_id)?;
        let id = uuid::Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();
        let json = serde_json::to_string(t.lines).map_err(|e| AppError::Internal(e.to_string()))?;
        let words: usize = t.lines.iter().map(|l| l.text.split_whitespace().count()).sum();
        let mut speakers: Vec<&str> = Vec::new();
        for l in t.lines {
            if !l.speaker.is_empty() && !speakers.contains(&l.speaker.as_str()) {
                speakers.push(&l.speaker);
            }
        }
        self.conn().execute(
            "INSERT INTO session_transcripts (id, session_id, title, source, file_name, lines_json, content, word_count, has_times, speakers, use_in_ai, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 1, ?11, ?11)",
            params![
                id,
                t.session_id,
                t.title,
                t.source,
                t.file_name,
                json,
                plain_text(t.lines),
                i64::try_from(words).unwrap_or(i64::MAX),
                i64::from(t.has_times),
                speakers.join("\n"),
                now
            ],
        )?;
        self.conn()
            .query_row(&format!("SELECT {COLS} FROM session_transcripts WHERE id = ?1"), params![id], map_row)
            .map_err(Into::into)
    }

    pub fn update_session_transcript(&self, id: &str, title: Option<&str>, use_in_ai: Option<bool>) -> Result<(), AppError> {
        let now = Utc::now().to_rfc3339();
        if let Some(t) = title.map(str::trim).filter(|t| !t.is_empty()) {
            self.conn().execute("UPDATE session_transcripts SET title = ?1, updated_at = ?2 WHERE id = ?3", params![t, now, id])?;
        }
        if let Some(u) = use_in_ai {
            self.conn().execute("UPDATE session_transcripts SET use_in_ai = ?1 WHERE id = ?2", params![i64::from(u), id])?;
        }
        Ok(())
    }

    pub fn delete_session_transcript(&self, id: &str) -> Result<(), AppError> {
        self.conn().execute("DELETE FROM session_transcripts WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// Supporting transcripts the AI may read, with their lines.
    pub fn transcripts_for_ai(&self, session_id: &str) -> Result<Vec<SessionTranscriptDetail>, AppError> {
        let ids: Vec<String> = {
            let mut stmt = self
                .conn()
                .prepare("SELECT id FROM session_transcripts WHERE session_id = ?1 AND use_in_ai = 1 ORDER BY created_at")?;
            let rows = stmt.query_map(params![session_id], |r| r.get::<_, String>(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        ids.iter().map(|id| self.get_session_transcript(id)).collect()
    }

    /// Makes a supporting transcript the main one. The current main transcript is kept
    /// as a supporting one («Versión anterior»), so the swap can be undone.
    pub fn promote_session_transcript(&mut self, transcript_id: &str) -> Result<usize, AppError> {
        self.all_or_nothing(|db| db.promote_session_transcript_steps(transcript_id))
    }

    fn promote_session_transcript_steps(&mut self, transcript_id: &str) -> Result<usize, AppError> {
        let detail = self.get_session_transcript(transcript_id)?;
        let session_id = detail.record.session_id.clone();
        let current = self.list_segments(&session_id)?;
        let mut lines = detail.lines.clone();
        crate::transcripts::parse::fill_missing_times(&mut lines);
        let rows: Vec<NewSegmentInput> = lines
            .iter()
            .map(|l| NewSegmentInput {
                speaker_label: l.speaker.clone(),
                channel: "mixed".to_string(),
                start_ms: l.start_ms.unwrap_or(0),
                end_ms: l.end_ms.unwrap_or(l.start_ms.unwrap_or(0)),
                text: l.text.clone(),
                confidence: None,
            })
            .collect();
        let summary = self.get_session_summary(&session_id)?;
        // The previous main transcript becomes a supporting one first.
        if !current.is_empty() {
            let old: Vec<ParsedLine> = current
                .iter()
                .map(|s| ParsedLine { speaker: s.speaker_label.clone(), start_ms: Some(s.start_ms), end_ms: Some(s.end_ms), text: s.text.clone() })
                .collect();
            let title = if summary.stt_model.is_empty() {
                "Versión anterior".to_string()
            } else {
                format!("Versión anterior ({})", summary.stt_model)
            };
            self.insert_session_transcript(&NewTranscript {
                session_id: &session_id,
                title: &title,
                source: "previous",
                file_name: None,
                lines: &old,
                has_times: true,
            })?;
        }
        let n = self.replace_session_segments(&session_id, &rows, "", &format!("importada:{}", detail.record.source), &summary.language)?;
        self.delete_session_transcript(transcript_id)?;
        // A session without audio takes its length from the transcript.
        if summary.audio_path.is_none() {
            let end = rows.iter().map(|r| r.end_ms).max().unwrap_or(0);
            self.conn().execute(
                "UPDATE sessions SET duration_ms = MAX(duration_ms, ?1) WHERE id = ?2",
                params![i64::try_from(end).unwrap_or(i64::MAX), session_id],
            )?;
        }
        Ok(n)
    }

    /// Applies a reviewed merge: new texts and speakers on the main transcript, in one go.
    /// A copy of the transcript as it was is kept as a supporting one.
    pub fn apply_transcript_merge(
        &mut self,
        session_id: &str,
        plan: &crate::transcripts::compare::MergePlan,
        backup_title: &str,
    ) -> Result<(usize, usize), AppError> {
        self.all_or_nothing(|db| db.apply_transcript_merge_steps(session_id, plan, backup_title))
    }

    fn apply_transcript_merge_steps(
        &mut self,
        session_id: &str,
        plan: &crate::transcripts::compare::MergePlan,
        backup_title: &str,
    ) -> Result<(usize, usize), AppError> {
        let current = self.list_segments(session_id)?;
        let old: Vec<ParsedLine> = current
            .iter()
            .map(|s| ParsedLine { speaker: s.speaker_label.clone(), start_ms: Some(s.start_ms), end_ms: Some(s.end_ms), text: s.text.clone() })
            .collect();
        self.insert_session_transcript(&NewTranscript {
            session_id,
            title: backup_title,
            source: "previous",
            file_name: None,
            lines: &old,
            has_times: true,
        })?;
        let tx = self.conn_mut().savepoint()?;
        let mut texts = 0;
        for (id, text) in &plan.texts {
            if text.trim().is_empty() {
                texts += tx.execute("DELETE FROM segments WHERE id = ?1 AND session_id = ?2", params![id, session_id])?;
            } else {
                texts += tx.execute(
                    "UPDATE segments SET text = ?1, is_edited = 1 WHERE id = ?2 AND session_id = ?3",
                    params![text, id, session_id],
                )?;
            }
        }
        let mut speakers = 0;
        for (id, sp) in &plan.speakers {
            speakers += tx.execute(
                "UPDATE segments SET speaker_label = ?1 WHERE id = ?2 AND session_id = ?3",
                params![sp, id, session_id],
            )?;
        }
        // The library index of this session is rebuilt from the new text.
        tx.execute(
            "DELETE FROM chunk_embeddings WHERE chunk_id IN (SELECT id FROM chunks WHERE session_id = ?1)",
            params![session_id],
        )?;
        tx.execute("DELETE FROM chunks WHERE session_id = ?1", params![session_id])?;
        // A reviewed merge is a manual change of the transcript (lines it drops are not
        // counted as «removed»: they were duplicates or noise of the other transcript).
        tx.execute(
            "UPDATE sessions SET updated_at = ?1, edited_at = COALESCE(edited_at, ?1) WHERE id = ?2",
            params![Utc::now().to_rfc3339(), session_id],
        )?;
        tx.commit()?;
        Ok((texts, speakers))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::sessions::CreateSessionInput;

    fn db_with_session() -> (Database, String) {
        let db = Database::open_in_memory().expect("db");
        let s = db
            .create_session(&CreateSessionInput {
                title: "Reunión".into(),
                capture_mode: "manual".into(),
                source_app: None,
                stt_model: "whisper-small".into(),
                stt_engine: "whisperCpp".into(),
                language: "es".into(),
                audio_path: None,
                folder_id: None,
            })
            .expect("session");
        (db, s.id)
    }

    fn lines() -> Vec<ParsedLine> {
        vec![
            ParsedLine { speaker: "Ana".into(), start_ms: Some(0), end_ms: Some(2000), text: "Hola a todos.".into() },
            ParsedLine { speaker: "Luis".into(), start_ms: Some(2500), end_ms: Some(4000), text: "Buenos días.".into() },
        ]
    }

    #[test]
    fn transcripts_are_stored_searchable_and_promoted_without_loss() {
        let (mut db, sid) = db_with_session();
        db.insert_segments_batch(
            &sid,
            &[NewSegmentInput { speaker_label: "Hablante 1".into(), channel: "mixed".into(), start_ms: 0, end_ms: 1000, text: "ola a todos".into(), confidence: None }],
        )
        .expect("segments");
        let rec = db
            .insert_session_transcript(&NewTranscript { session_id: &sid, title: "Teams", source: "teams", file_name: Some("r.vtt"), lines: &lines(), has_times: true })
            .expect("insert");
        assert_eq!(rec.speakers, vec!["Ana", "Luis"]);
        assert_eq!(rec.word_count, 5);
        let hits: i64 = db
            .conn()
            .query_row("SELECT COUNT(*) FROM session_transcripts_fts WHERE session_transcripts_fts MATCH 'buenos'", [], |r| r.get(0))
            .expect("fts");
        assert_eq!(hits, 1);

        db.promote_session_transcript(&rec.id).expect("promote");
        let segs = db.list_segments(&sid).expect("segs");
        assert_eq!(segs.len(), 2);
        assert_eq!(segs[0].speaker_label, "Ana");
        let left = db.list_session_transcripts(&sid).expect("list");
        assert_eq!(left.len(), 1, "the old main transcript is kept");
        assert_eq!(left[0].source, "previous");
        let old = db.get_session_transcript(&left[0].id).expect("old");
        assert_eq!(old.lines[0].text, "ola a todos");
    }

    #[test]
    fn merge_applies_texts_and_speakers_and_keeps_a_backup() {
        let (mut db, sid) = db_with_session();
        db.insert_segments_batch(
            &sid,
            &[
                NewSegmentInput { speaker_label: "Hablante 1".into(), channel: "mixed".into(), start_ms: 0, end_ms: 1000, text: "uno".into(), confidence: None },
                NewSegmentInput { speaker_label: "Hablante 2".into(), channel: "mixed".into(), start_ms: 1000, end_ms: 2000, text: "dos".into(), confidence: None },
            ],
        )
        .expect("segments");
        let segs = db.list_segments(&sid).expect("segs");
        let plan = crate::transcripts::compare::MergePlan {
            texts: vec![(segs[0].id, "Uno corregido".into())],
            speakers: vec![(segs[1].id, "Luis".into())],
        };
        let (t, s) = db.apply_transcript_merge(&sid, &plan, "Antes de fusionar").expect("merge");
        assert_eq!((t, s), (1, 1));
        let after = db.list_segments(&sid).expect("segs");
        assert_eq!(after[0].text, "Uno corregido");
        assert!(after[0].is_edited);
        assert_eq!(after[1].speaker_label, "Luis");
        let backups = db.list_session_transcripts(&sid).expect("list");
        assert_eq!(backups.len(), 1);
        assert_eq!(db.get_session_transcript(&backups[0].id).expect("b").lines[0].text, "uno");
    }

    #[test]
    fn a_failed_step_undoes_everything() {
        let (mut db, sid) = db_with_session();
        db.insert_segments_batch(
            &sid,
            &[NewSegmentInput { speaker_label: "A".into(), channel: "mixed".into(), start_ms: 0, end_ms: 1000, text: "original".into(), confidence: None }],
        )
        .expect("segments");
        let r: Result<(), AppError> = db.all_or_nothing(|db| {
            db.replace_session_segments(&sid, &[], "", "", "es")?;
            db.insert_session_transcript(&NewTranscript { session_id: &sid, title: "x", source: "previous", file_name: None, lines: &lines(), has_times: true })?;
            Err(AppError::Internal("falla a mitad".into()))
        });
        assert!(r.is_err());
        assert_eq!(db.list_segments(&sid).expect("segs")[0].text, "original", "the text is back");
        assert!(db.list_session_transcripts(&sid).expect("list").is_empty(), "no half-made copy");
        // And the connection is usable again afterwards.
        db.promote_session_transcript(
            &db.insert_session_transcript(&NewTranscript { session_id: &sid, title: "T", source: "txt", file_name: None, lines: &lines(), has_times: true }).expect("ins").id,
        )
        .expect("promote after a rollback");
    }

    #[test]
    fn deleting_the_session_deletes_its_transcripts() {
        let (mut db, sid) = db_with_session();
        db.insert_session_transcript(&NewTranscript { session_id: &sid, title: "T", source: "txt", file_name: None, lines: &lines(), has_times: false })
            .expect("insert");
        db.delete_sessions_permanently(std::slice::from_ref(&sid)).expect("delete");
        let n: i64 = db.conn().query_row("SELECT COUNT(*) FROM session_transcripts", [], |r| r.get(0)).expect("count");
        assert_eq!(n, 0);
    }
}

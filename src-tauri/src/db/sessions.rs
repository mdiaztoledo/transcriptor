use std::collections::HashMap;

use chrono::Utc;
use rusqlite::{params, types::Value, OptionalExtension};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::db::Database;
use crate::error::AppError;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderRecord {
    pub id: String,
    pub name: String,
    pub parent_id: Option<String>,
    pub color: Option<String>,
    pub vocabulary_prompt: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub session_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TagRecord {
    pub id: String,
    pub name: String,
    pub color: String,
    pub created_at: String,
    pub session_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SegmentRecord {
    pub id: i64,
    pub session_id: String,
    pub speaker_label: String,
    pub channel: String,
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    pub confidence: Option<f32>,
    pub is_edited: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteRecord {
    pub id: String,
    pub session_id: String,
    pub timestamp_ms: u64,
    pub content: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSummaryRecord {
    pub id: String,
    pub title: String,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub duration_ms: u64,
    pub capture_mode: String,
    pub source_app: Option<String>,
    pub stt_model: String,
    pub stt_engine: String,
    pub language: String,
    pub audio_path: Option<String>,
    pub folder_id: Option<String>,
    pub summary: Option<String>,
    pub is_favorite: bool,
    pub created_at: String,
    pub updated_at: String,
    pub segment_count: usize,
    pub note_count: usize,
    pub tags: Vec<TagRecord>,
    /// Set when the session was moved to the archive (hidden from the main list).
    #[serde(default)]
    pub archived_at: Option<String>,
    /// Set when the session is in the trash (soft-deleted, purged later).
    #[serde(default)]
    pub deleted_at: Option<String>,
    /// Number of audio ranges without transcript (transcription was stopped meanwhile).
    #[serde(default)]
    pub gap_count: usize,
    /// When the main transcript was first changed by hand (None = untouched).
    #[serde(default)]
    pub edited_at: Option<String>,
    /// Lines of the main transcript the user deleted by hand.
    #[serde(default)]
    pub removed_lines: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionDetail {
    pub session: SessionSummaryRecord,
    pub segments: Vec<SegmentRecord>,
    pub notes: Vec<NoteRecord>,
    #[serde(default)]
    pub gaps: Vec<GapRecord>,
}

/// A stretch of audio that has no transcript.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GapRecord {
    pub id: i64,
    pub session_id: String,
    pub start_ms: u64,
    pub end_ms: u64,
}

/// Library list filter. Every field is optional on the wire: the frontend sends
/// partial objects (often `{}`), so the whole struct falls back to `Default`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SessionFilter {
    pub folder_id: Option<String>,
    pub unfiled_only: bool,
    pub tag_id: Option<String>,
    pub favorite_only: bool,
    pub search_title: Option<String>,
    pub limit: Option<usize>,
    /// "active" (default), "archived", "trash" or "all".
    pub view: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MaintenanceReport {
    pub active_sessions: usize,
    pub archived_sessions: usize,
    pub trashed_sessions: usize,
    pub unfinished_sessions: usize,
    pub untranscribed_sessions: usize,
    pub empty_sessions: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateSessionInput {
    pub title: String,
    pub capture_mode: String,
    pub source_app: Option<String>,
    pub stt_model: String,
    pub stt_engine: String,
    pub language: String,
    pub audio_path: Option<String>,
    pub folder_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewSegmentInput {
    pub speaker_label: String,
    pub channel: String,
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    pub confidence: Option<f32>,
}

fn deserialize_double_option<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Ok(Some(Option::deserialize(deserializer)?))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateSessionInput {
    pub title: Option<String>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub folder_id: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub summary: Option<Option<String>>,
    pub is_favorite: Option<bool>,
}

impl Database {
    // --- Folders ---

    pub fn list_folders(&self) -> Result<Vec<FolderRecord>, AppError> {
        let mut stmt = self.conn().prepare(
            "
            SELECT f.id, f.name, f.parent_id, f.color, f.vocabulary_prompt, f.created_at, f.updated_at,
                   COUNT(s.id) AS session_count
            FROM folders f
            LEFT JOIN sessions s
                ON s.folder_id = f.id AND s.deleted_at IS NULL AND s.archived_at IS NULL
            GROUP BY f.id
            ORDER BY f.name COLLATE NOCASE ASC
            ",
        )?;

        let rows = stmt.query_map([], |row| {
            let count: i64 = row.get(7)?;
            Ok(FolderRecord {
                id: row.get(0)?,
                name: row.get(1)?,
                parent_id: row.get(2)?,
                color: row.get(3)?,
                vocabulary_prompt: row.get(4)?,
                created_at: row.get(5)?,
                updated_at: row.get(6)?,
                session_count: usize::try_from(count.max(0)).unwrap_or(0),
            })
        })?;

        let mut folders = Vec::new();
        for row in rows {
            folders.push(row?);
        }
        Ok(folders)
    }

    pub fn get_folder_vocabulary(&self, folder_id: &str) -> Result<Option<String>, AppError> {
        let prompt: Option<String> = self
            .conn()
            .query_row(
                "SELECT vocabulary_prompt FROM folders WHERE id = ?1",
                params![folder_id],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        Ok(prompt.filter(|p| !p.trim().is_empty()))
    }

    pub fn create_folder(
        &self,
        name: &str,
        parent_id: Option<String>,
        color: Option<String>,
        vocabulary_prompt: Option<String>,
    ) -> Result<FolderRecord, AppError> {
        let clean_name = name.trim();
        if clean_name.is_empty() {
            return Err(AppError::Database(
                "El nombre de la carpeta no puede estar vacío.".to_string(),
            ));
        }

        let id = Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();
        let clean_vocab = vocabulary_prompt
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());

        self.conn().execute(
            "
            INSERT INTO folders (id, name, parent_id, color, vocabulary_prompt, created_at, updated_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
            ",
            params![id, clean_name, parent_id, color, clean_vocab, now, now],
        )?;

        Ok(FolderRecord {
            id,
            name: clean_name.to_string(),
            parent_id,
            color,
            vocabulary_prompt: clean_vocab,
            created_at: now.clone(),
            updated_at: now,
            session_count: 0,
        })
    }

    pub fn update_folder(
        &self,
        folder_id: &str,
        name: &str,
        parent_id: Option<String>,
        color: Option<String>,
        vocabulary_prompt: Option<String>,
    ) -> Result<FolderRecord, AppError> {
        let clean_name = name.trim();
        if clean_name.is_empty() {
            return Err(AppError::Database(
                "El nombre de la carpeta no puede estar vacío.".to_string(),
            ));
        }
        if parent_id.as_deref() == Some(folder_id) {
            return Err(AppError::Database(
                "Una carpeta no puede ser su propia carpeta padre.".to_string(),
            ));
        }

        let now = Utc::now().to_rfc3339();
        let clean_vocab = vocabulary_prompt
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());

        let updated = self.conn().execute(
            "
            UPDATE folders
            SET name = ?1, parent_id = ?2, color = ?3, vocabulary_prompt = ?4, updated_at = ?5
            WHERE id = ?6
            ",
            params![clean_name, parent_id, color, clean_vocab, now, folder_id],
        )?;

        if updated == 0 {
            return Err(AppError::Database(
                "No se encontró la carpeta solicitada.".to_string(),
            ));
        }

        self.list_folders()?
            .into_iter()
            .find(|f| f.id == folder_id)
            .ok_or_else(|| AppError::Database("No se encontró la carpeta actualizada.".to_string()))
    }

    pub fn delete_folder(&self, folder_id: &str) -> Result<(), AppError> {
        let deleted = self
            .conn()
            .execute("DELETE FROM folders WHERE id = ?1", params![folder_id])?;
        if deleted == 0 {
            return Err(AppError::Database(
                "No se encontró la carpeta que deseas eliminar.".to_string(),
            ));
        }
        Ok(())
    }

    // --- Tags ---

    pub fn list_tags(&self) -> Result<Vec<TagRecord>, AppError> {
        let mut stmt = self.conn().prepare(
            "
            SELECT t.id, t.name, t.color, t.created_at, COUNT(s.id) AS session_count
            FROM tags t
            LEFT JOIN session_tags st ON st.tag_id = t.id
            LEFT JOIN sessions s
                ON s.id = st.session_id AND s.deleted_at IS NULL AND s.archived_at IS NULL
            GROUP BY t.id
            ORDER BY t.name COLLATE NOCASE ASC
            ",
        )?;

        let rows = stmt.query_map([], |row| {
            let count: i64 = row.get(4)?;
            Ok(TagRecord {
                id: row.get(0)?,
                name: row.get(1)?,
                color: row.get(2)?,
                created_at: row.get(3)?,
                session_count: usize::try_from(count.max(0)).unwrap_or(0),
            })
        })?;

        let mut tags = Vec::new();
        for row in rows {
            tags.push(row?);
        }
        Ok(tags)
    }

    pub fn create_or_get_tag(&self, name: &str, color: Option<String>) -> Result<TagRecord, AppError> {
        let clean_name = name.trim();
        if clean_name.is_empty() {
            return Err(AppError::Database(
                "El nombre de la etiqueta no puede estar vacío.".to_string(),
            ));
        }

        if let Some(existing) = self
            .conn()
            .query_row(
                "
                SELECT t.id, t.name, t.color, t.created_at, COUNT(st.session_id) AS session_count
                FROM tags t
                LEFT JOIN session_tags st ON st.tag_id = t.id
                WHERE t.name = ?1 COLLATE NOCASE
                GROUP BY t.id
                ",
                params![clean_name],
                |row| {
                    let count: i64 = row.get(4)?;
                    Ok(TagRecord {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        color: row.get(2)?,
                        created_at: row.get(3)?,
                        session_count: usize::try_from(count.max(0)).unwrap_or(0),
                    })
                },
            )
            .optional()?
        {
            return Ok(existing);
        }

        let id = Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();
        let chosen_color = color.unwrap_or_else(|| "#6366f1".to_string());

        self.conn().execute(
            "INSERT INTO tags (id, name, color, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![id, clean_name, chosen_color, now],
        )?;

        Ok(TagRecord {
            id,
            name: clean_name.to_string(),
            color: chosen_color,
            created_at: now,
            session_count: 0,
        })
    }

    pub fn delete_tag(&self, tag_id: &str) -> Result<(), AppError> {
        let deleted = self
            .conn()
            .execute("DELETE FROM tags WHERE id = ?1", params![tag_id])?;
        if deleted == 0 {
            return Err(AppError::Database(
                "No se encontró la etiqueta solicitada.".to_string(),
            ));
        }
        Ok(())
    }

    pub fn set_session_tags(
        &mut self,
        session_id: &str,
        tag_ids: &[String],
    ) -> Result<Vec<TagRecord>, AppError> {
        self.ensure_session_exists(session_id)?;
        let tx = self.conn_mut().transaction()?;
        tx.execute(
            "DELETE FROM session_tags WHERE session_id = ?1",
            params![session_id],
        )?;
        for tag_id in tag_ids {
            tx.execute(
                "INSERT OR IGNORE INTO session_tags (session_id, tag_id) VALUES (?1, ?2)",
                params![session_id, tag_id],
            )?;
        }
        tx.commit()?;
        self.load_tags_for_session(session_id)
    }

    // --- Sessions ---

    pub fn create_session(&self, input: &CreateSessionInput) -> Result<SessionSummaryRecord, AppError> {
        let title = if input.title.trim().is_empty() {
            format!("Sesión {}", Utc::now().format("%d/%m/%Y %H:%M"))
        } else {
            input.title.trim().to_string()
        };

        let id = Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();

        self.conn().execute(
            "
            INSERT INTO sessions (
                id, title, started_at, ended_at, duration_ms, capture_mode, source_app,
                stt_model, stt_engine, language, audio_path, folder_id, summary, is_favorite,
                created_at, updated_at
            )
            VALUES (?1, ?2, ?3, NULL, 0, ?4, ?5, ?6, ?7, ?8, ?9, ?10, NULL, 0, ?11, ?12)
            ",
            params![
                id,
                title,
                now,
                input.capture_mode,
                input.source_app,
                input.stt_model,
                input.stt_engine,
                input.language,
                input.audio_path,
                input.folder_id,
                now,
                now,
            ],
        )?;

        self.get_session_summary(&id)
    }

    pub fn finish_session(
        &self,
        session_id: &str,
        duration_ms: u64,
        audio_path: Option<String>,
    ) -> Result<(), AppError> {
        let now = Utc::now().to_rfc3339();
        let updated = if let Some(path) = audio_path {
            self.conn().execute(
                "
                UPDATE sessions
                SET ended_at = ?1, duration_ms = ?2, audio_path = ?3, updated_at = ?4
                WHERE id = ?5
                ",
                params![now, i64::try_from(duration_ms).unwrap_or(i64::MAX), path, now, session_id],
            )?
        } else {
            self.conn().execute(
                "
                UPDATE sessions
                SET ended_at = ?1, duration_ms = ?2, updated_at = ?3
                WHERE id = ?4
                ",
                params![now, i64::try_from(duration_ms).unwrap_or(i64::MAX), now, session_id],
            )?
        };

        if updated == 0 {
            return Err(AppError::Database(
                "No se encontró la sesión para finalizar.".to_string(),
            ));
        }
        Ok(())
    }

    pub fn update_session(
        &self,
        session_id: &str,
        patch: &UpdateSessionInput,
    ) -> Result<SessionSummaryRecord, AppError> {
        let current = self.get_session_summary(session_id)?;
        let new_title = match &patch.title {
            Some(t) => {
                let trimmed = t.trim();
                if trimmed.is_empty() {
                    return Err(AppError::Database(
                        "El título de la sesión no puede estar vacío.".to_string(),
                    ));
                }
                trimmed.to_string()
            }
            None => current.title,
        };
        let new_folder_id = match &patch.folder_id {
            Some(f) => f.clone(),
            None => current.folder_id,
        };
        let new_summary = match &patch.summary {
            Some(s) => s.clone(),
            None => current.summary,
        };
        let new_favorite = patch.is_favorite.unwrap_or(current.is_favorite);
        let now = Utc::now().to_rfc3339();

        self.conn().execute(
            "
            UPDATE sessions
            SET title = ?1, folder_id = ?2, summary = ?3, is_favorite = ?4, updated_at = ?5
            WHERE id = ?6
            ",
            params![
                new_title,
                new_folder_id,
                new_summary,
                i32::from(new_favorite),
                now,
                session_id,
            ],
        )?;

        self.get_session_summary(session_id)
    }

    /// Deletes a session, removing associated vector embeddings cleanly, and returns its optional audio path.
    pub fn delete_session(&mut self, session_id: &str) -> Result<Option<String>, AppError> {
        let audio_path: Option<String> = self
            .conn()
            .query_row(
                "SELECT audio_path FROM sessions WHERE id = ?1",
                params![session_id],
                |row| row.get(0),
            )
            .optional()?
            .flatten();

        let tx = self.conn_mut().transaction()?;
        tx.execute(
            "
            DELETE FROM chunk_embeddings
            WHERE chunk_id IN (SELECT id FROM chunks WHERE session_id = ?1)
            ",
            params![session_id],
        )?;
        let deleted = tx.execute("DELETE FROM sessions WHERE id = ?1", params![session_id])?;
        if deleted == 0 {
            return Err(AppError::Database(
                "No se encontró la sesión que deseas eliminar.".to_string(),
            ));
        }
        tx.commit()?;
        Ok(audio_path)
    }

    pub fn list_sessions(&self, filter: &SessionFilter) -> Result<Vec<SessionSummaryRecord>, AppError> {
        let mut clauses: Vec<String> = Vec::new();
        let mut bind_values: Vec<Value> = Vec::new();

        match filter.view.as_deref().unwrap_or("active") {
            "archived" => clauses.push("s.deleted_at IS NULL AND s.archived_at IS NOT NULL".to_string()),
            "trash" => clauses.push("s.deleted_at IS NOT NULL".to_string()),
            "all" => {}
            _ => clauses.push("s.deleted_at IS NULL AND s.archived_at IS NULL".to_string()),
        }

        if filter.unfiled_only {
            clauses.push("s.folder_id IS NULL".to_string());
        } else if let Some(folder_id) = &filter.folder_id {
            bind_values.push(Value::Text(folder_id.clone()));
            clauses.push(format!("s.folder_id = ?{}", bind_values.len()));
        }

        if let Some(tag_id) = &filter.tag_id {
            bind_values.push(Value::Text(tag_id.clone()));
            clauses.push(format!(
                "EXISTS (SELECT 1 FROM session_tags st WHERE st.session_id = s.id AND st.tag_id = ?{})",
                bind_values.len()
            ));
        }

        if filter.favorite_only {
            clauses.push("s.is_favorite = 1".to_string());
        }

        if let Some(title_q) = filter.search_title.as_deref().map(str::trim).filter(|q| !q.is_empty()) {
            bind_values.push(Value::Text(format!("%{title_q}%")));
            clauses.push(format!("s.title LIKE ?{} COLLATE NOCASE", bind_values.len()));
        }

        let where_sql = if clauses.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", clauses.join(" AND "))
        };

        let limit = i64::try_from(filter.limit.unwrap_or(200).clamp(1, 20_000)).unwrap_or(200);
        bind_values.push(Value::Integer(limit));
        let limit_placeholder = bind_values.len();

        let sql = format!(
            "
            SELECT s.id, s.title, s.started_at, s.ended_at, s.duration_ms, s.capture_mode,
                   s.source_app, s.stt_model, s.stt_engine, s.language, s.audio_path,
                   s.folder_id, s.summary, s.is_favorite, s.created_at, s.updated_at,
                   (SELECT COUNT(*) FROM segments seg WHERE seg.session_id = s.id) AS segment_count,
                   (SELECT COUNT(*) FROM notes n WHERE n.session_id = s.id) AS note_count,
                   s.archived_at, s.deleted_at,
                   (SELECT COUNT(*) FROM transcription_gaps gp WHERE gp.session_id = s.id) AS gap_count,
                   s.edited_at, s.removed_lines
            FROM sessions s
            {where_sql}
            ORDER BY s.started_at DESC
            LIMIT ?{limit_placeholder}
            "
        );

        let mut stmt = self.conn().prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(bind_values.iter()), map_session_summary_row)?;

        let mut sessions = Vec::new();
        for row in rows {
            sessions.push(row?);
        }

        let tags_by_session = self.load_all_session_tags()?;
        for session in &mut sessions {
            if let Some(tags) = tags_by_session.get(&session.id) {
                session.tags = tags.clone();
            }
        }

        Ok(sessions)
    }

    pub fn get_session_summary(&self, session_id: &str) -> Result<SessionSummaryRecord, AppError> {
        let mut session = self
            .conn()
            .query_row(
                "
                SELECT s.id, s.title, s.started_at, s.ended_at, s.duration_ms, s.capture_mode,
                       s.source_app, s.stt_model, s.stt_engine, s.language, s.audio_path,
                       s.folder_id, s.summary, s.is_favorite, s.created_at, s.updated_at,
                       (SELECT COUNT(*) FROM segments seg WHERE seg.session_id = s.id) AS segment_count,
                       (SELECT COUNT(*) FROM notes n WHERE n.session_id = s.id) AS note_count,
                       s.archived_at, s.deleted_at,
                       (SELECT COUNT(*) FROM transcription_gaps gp WHERE gp.session_id = s.id) AS gap_count,
                   s.edited_at, s.removed_lines
                FROM sessions s
                WHERE s.id = ?1
                ",
                params![session_id],
                map_session_summary_row,
            )
            .optional()?
            .ok_or_else(|| {
                AppError::Database(format!("No se encontró la sesión con ID {session_id}."))
            })?;

        session.tags = self.load_tags_for_session(session_id)?;
        Ok(session)
    }

    pub fn get_session_detail(&self, session_id: &str) -> Result<SessionDetail, AppError> {
        let session = self.get_session_summary(session_id)?;
        let segments = self.list_segments(session_id)?;
        let notes = self.list_notes(session_id)?;
        let gaps = self.list_gaps(session_id)?;
        Ok(SessionDetail {
            session,
            segments,
            notes,
            gaps,
        })
    }

    // --- Segments ---

    pub fn list_segments(&self, session_id: &str) -> Result<Vec<SegmentRecord>, AppError> {
        let mut stmt = self.conn().prepare(
            "
            SELECT id, session_id, speaker_label, channel, start_ms, end_ms, text, confidence, is_edited
            FROM segments
            WHERE session_id = ?1
            ORDER BY start_ms ASC, id ASC
            ",
        )?;

        let rows = stmt.query_map(params![session_id], map_segment_row)?;
        let mut segments = Vec::new();
        for row in rows {
            segments.push(row?);
        }
        Ok(segments)
    }

    pub fn insert_segment(
        &self,
        session_id: &str,
        segment: &NewSegmentInput,
    ) -> Result<SegmentRecord, AppError> {
        self.conn().execute(
            "
            INSERT INTO segments (session_id, speaker_label, channel, start_ms, end_ms, text, confidence, is_edited)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0)
            ",
            params![
                session_id,
                segment.speaker_label,
                segment.channel,
                i64::try_from(segment.start_ms).unwrap_or(i64::MAX),
                i64::try_from(segment.end_ms).unwrap_or(i64::MAX),
                segment.text,
                segment.confidence,
            ],
        )?;
        let id = self.conn().last_insert_rowid();
        Ok(SegmentRecord {
            id,
            session_id: session_id.to_string(),
            speaker_label: segment.speaker_label.clone(),
            channel: segment.channel.clone(),
            start_ms: segment.start_ms,
            end_ms: segment.end_ms,
            text: segment.text.clone(),
            confidence: segment.confidence,
            is_edited: false,
        })
    }

    pub fn insert_segments_batch(
        &mut self,
        session_id: &str,
        segments: &[NewSegmentInput],
    ) -> Result<usize, AppError> {
        self.ensure_session_exists(session_id)?;
        let tx = self.conn_mut().transaction()?;
        {
            let mut stmt = tx.prepare(
                "
                INSERT INTO segments (session_id, speaker_label, channel, start_ms, end_ms, text, confidence, is_edited)
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0)
                ",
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
        tx.commit()?;
        Ok(segments.len())
    }

    pub fn update_segment(
        &self,
        segment_id: i64,
        text: &str,
        speaker_label: Option<String>,
    ) -> Result<SegmentRecord, AppError> {
        let clean_text = text.trim();
        if clean_text.is_empty() {
            return Err(AppError::Database(
                "El texto del segmento no puede quedar vacío.".to_string(),
            ));
        }

        let current = self.get_segment(segment_id)?;
        // `None` keeps the current speaker; `Some("")` explicitly removes the label.
        let next_speaker = speaker_label
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| current.speaker_label.clone());

        if clean_text == current.text && next_speaker == current.speaker_label {
            return Ok(current); // nothing changed: do not mark the transcript as edited
        }

        self.conn().execute(
            "
            UPDATE segments
            SET text = ?1, speaker_label = ?2, is_edited = 1
            WHERE id = ?3
            ",
            params![clean_text, next_speaker, segment_id],
        )?;
        self.mark_manual_edit(&current.session_id, 0)?;
        self.get_segment(segment_id)
    }

    pub fn delete_segment(&mut self, segment_id: i64) -> Result<(), AppError> {
        let seg = self.get_segment(segment_id)?;
        self.delete_segments(&seg.session_id, &[segment_id], &[])?;
        Ok(())
    }

    /// Deletes several lines of the main transcript at once (and, when the user cut a whole
    /// stretch, the untranscribed gaps inside it). Counts them as removed by hand and drops
    /// the session's search index so deleted text is no longer found. Returns lines deleted.
    pub fn delete_segments(
        &mut self,
        session_id: &str,
        segment_ids: &[i64],
        gap_ids: &[i64],
    ) -> Result<usize, AppError> {
        self.ensure_session_exists(session_id)?;
        if segment_ids.is_empty() && gap_ids.is_empty() {
            return Ok(0);
        }
        let now = Utc::now().to_rfc3339();
        let tx = self.conn_mut().transaction()?;
        let mut removed = 0usize;
        for id in segment_ids {
            removed += tx.execute(
                "DELETE FROM segments WHERE id = ?1 AND session_id = ?2",
                params![id, session_id],
            )?;
        }
        for id in gap_ids {
            tx.execute(
                "DELETE FROM transcription_gaps WHERE id = ?1 AND session_id = ?2",
                params![id, session_id],
            )?;
        }
        if removed > 0 {
            tx.execute(
                "DELETE FROM chunk_embeddings WHERE chunk_id IN (SELECT id FROM chunks WHERE session_id = ?1)",
                params![session_id],
            )?;
            tx.execute("DELETE FROM chunks WHERE session_id = ?1", params![session_id])?;
        }
        tx.execute(
            "UPDATE sessions
                SET edited_at = COALESCE(edited_at, ?1), removed_lines = removed_lines + ?2, updated_at = ?1
              WHERE id = ?3",
            params![now, i64::try_from(removed).unwrap_or(0), session_id],
        )?;
        tx.commit()?;
        Ok(removed)
    }

    pub fn rename_speaker_in_session(
        &self,
        session_id: &str,
        old_speaker: &str,
        new_speaker: &str,
    ) -> Result<usize, AppError> {
        let clean_new = new_speaker.trim();
        if clean_new.is_empty() {
            return Err(AppError::Database(
                "El nuevo nombre de hablante no puede estar vacío.".to_string(),
            ));
        }
        self.ensure_session_exists(session_id)?;
        let changed = self.conn().execute(
            "
            UPDATE segments
            SET speaker_label = ?1, is_edited = 1
            WHERE session_id = ?2 AND speaker_label = ?3
            ",
            params![clean_new, session_id, old_speaker],
        )?;
        if changed > 0 {
            self.mark_manual_edit(session_id, 0)?;
        }
        Ok(changed)
    }

    pub fn merge_segments(
        &mut self,
        session_id: &str,
        segment_ids: &[i64],
    ) -> Result<SegmentRecord, AppError> {
        if segment_ids.len() < 2 {
            return Err(AppError::Database(
                "Selecciona al menos dos segmentos para fusionarlos.".to_string(),
            ));
        }
        self.ensure_session_exists(session_id)?;

        let mut targets = Vec::with_capacity(segment_ids.len());
        for &id in segment_ids {
            let seg = self.get_segment(id)?;
            if seg.session_id != session_id {
                return Err(AppError::Database(
                    "Todos los segmentos a fusionar deben pertenecer a la misma sesión.".to_string(),
                ));
            }
            if !targets.iter().any(|existing: &SegmentRecord| existing.id == seg.id) {
                targets.push(seg);
            }
        }

        if targets.len() < 2 {
            return Err(AppError::Database(
                "Selecciona al menos dos segmentos distintos para fusionarlos.".to_string(),
            ));
        }

        targets.sort_by_key(|s| (s.start_ms, s.id));
        let first = &targets[0];
        let keep_id = first.id;
        let speaker_label = first.speaker_label.clone();
        let channel = first.channel.clone();
        let start_ms = targets.iter().map(|s| s.start_ms).min().unwrap_or(first.start_ms);
        let end_ms = targets.iter().map(|s| s.end_ms).max().unwrap_or(first.end_ms);
        let merged_text = targets
            .iter()
            .map(|s| s.text.trim())
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join(" ");

        let tx = self.conn_mut().transaction()?;
        tx.execute(
            "
            UPDATE segments
            SET text = ?1, start_ms = ?2, end_ms = ?3, speaker_label = ?4, channel = ?5, is_edited = 1
            WHERE id = ?6
            ",
            params![
                merged_text,
                i64::try_from(start_ms).unwrap_or(i64::MAX),
                i64::try_from(end_ms).unwrap_or(i64::MAX),
                speaker_label,
                channel,
                keep_id,
            ],
        )?;

        for seg in targets.iter().skip(1) {
            tx.execute("DELETE FROM segments WHERE id = ?1", params![seg.id])?;
        }
        tx.commit()?;

        self.mark_manual_edit(session_id, 0)?;
        self.get_segment(keep_id)
    }

    /// Splits a segment at character offset `split_char_index`, interpolating timestamps proportionally.
    pub fn split_segment(
        &mut self,
        segment_id: i64,
        split_char_index: usize,
    ) -> Result<Vec<SegmentRecord>, AppError> {
        let seg = self.get_segment(segment_id)?;
        let chars: Vec<(usize, char)> = seg.text.char_indices().collect();
        let total_chars = chars.len();
        if total_chars < 2 {
            return Err(AppError::Database(
                "El segmento es demasiado corto para dividirlo.".to_string(),
            ));
        }

        let clamped_idx = split_char_index.clamp(1, total_chars - 1);
        let byte_idx = chars
            .get(clamped_idx)
            .map(|(idx, _)| *idx)
            .unwrap_or(seg.text.len());

        let left_text = seg.text[..byte_idx].trim();
        let right_text = seg.text[byte_idx..].trim();
        if left_text.is_empty() || right_text.is_empty() {
            return Err(AppError::Database(
                "El punto de corte debe dejar texto en ambas mitades.".to_string(),
            ));
        }

        let span_ms = seg.end_ms.saturating_sub(seg.start_ms);
        let ratio = (clamped_idx as f64) / (total_chars as f64);
        let mid_ms = seg
            .start_ms
            .saturating_add((span_ms as f64 * ratio).round() as u64)
            .clamp(seg.start_ms, seg.end_ms);

        let tx = self.conn_mut().transaction()?;
        tx.execute(
            "
            UPDATE segments
            SET text = ?1, end_ms = ?2, is_edited = 1
            WHERE id = ?3
            ",
            params![
                left_text,
                i64::try_from(mid_ms).unwrap_or(i64::MAX),
                seg.id,
            ],
        )?;

        tx.execute(
            "
            INSERT INTO segments (session_id, speaker_label, channel, start_ms, end_ms, text, confidence, is_edited)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1)
            ",
            params![
                seg.session_id,
                seg.speaker_label,
                seg.channel,
                i64::try_from(mid_ms).unwrap_or(i64::MAX),
                i64::try_from(seg.end_ms).unwrap_or(i64::MAX),
                right_text,
                seg.confidence,
            ],
        )?;
        let new_id = tx.last_insert_rowid();
        tx.commit()?;

        self.mark_manual_edit(&seg.session_id, 0)?;
        Ok(vec![self.get_segment(seg.id)?, self.get_segment(new_id)?])
    }

    // --- Notes ---

    pub fn list_notes(&self, session_id: &str) -> Result<Vec<NoteRecord>, AppError> {
        let mut stmt = self.conn().prepare(
            "
            SELECT id, session_id, timestamp_ms, content, created_at, updated_at
            FROM notes
            WHERE session_id = ?1
            ORDER BY timestamp_ms ASC, created_at ASC
            ",
        )?;

        let rows = stmt.query_map(params![session_id], map_note_row)?;
        let mut notes = Vec::new();
        for row in rows {
            notes.push(row?);
        }
        Ok(notes)
    }

    pub fn create_note(
        &self,
        session_id: &str,
        timestamp_ms: u64,
        content: &str,
    ) -> Result<NoteRecord, AppError> {
        let clean = content.trim();
        if clean.is_empty() {
            return Err(AppError::Database(
                "El contenido de la nota no puede estar vacío.".to_string(),
            ));
        }
        self.ensure_session_exists(session_id)?;

        let id = Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();
        self.conn().execute(
            "
            INSERT INTO notes (id, session_id, timestamp_ms, content, created_at, updated_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6)
            ",
            params![
                id,
                session_id,
                i64::try_from(timestamp_ms).unwrap_or(i64::MAX),
                clean,
                now,
                now,
            ],
        )?;
        self.touch_session(session_id)?;

        Ok(NoteRecord {
            id,
            session_id: session_id.to_string(),
            timestamp_ms,
            content: clean.to_string(),
            created_at: now.clone(),
            updated_at: now,
        })
    }

    pub fn update_note(&self, note_id: &str, content: &str) -> Result<NoteRecord, AppError> {
        let clean = content.trim();
        if clean.is_empty() {
            return Err(AppError::Database(
                "El contenido de la nota no puede estar vacío.".to_string(),
            ));
        }
        let now = Utc::now().to_rfc3339();
        let updated = self.conn().execute(
            "UPDATE notes SET content = ?1, updated_at = ?2 WHERE id = ?3",
            params![clean, now, note_id],
        )?;
        if updated == 0 {
            return Err(AppError::Database(
                "No se encontró la nota solicitada.".to_string(),
            ));
        }

        let note = self.conn().query_row(
            "SELECT id, session_id, timestamp_ms, content, created_at, updated_at FROM notes WHERE id = ?1",
            params![note_id],
            map_note_row,
        )?;
        self.touch_session(&note.session_id)?;
        Ok(note)
    }

    pub fn delete_note(&self, note_id: &str) -> Result<(), AppError> {
        let session_id: Option<String> = self
            .conn()
            .query_row(
                "SELECT session_id FROM notes WHERE id = ?1",
                params![note_id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(sid) = session_id else {
            return Err(AppError::Database(
                "No se encontró la nota que deseas eliminar.".to_string(),
            ));
        };
        self.conn()
            .execute("DELETE FROM notes WHERE id = ?1", params![note_id])?;
        self.touch_session(&sid)?;
        Ok(())
    }

    pub(crate) fn ensure_session_exists_pub(&self, session_id: &str) -> Result<(), AppError> {
        self.ensure_session_exists(session_id)
    }

    // --- Internal helpers ---

    fn ensure_session_exists(&self, session_id: &str) -> Result<(), AppError> {
        let exists: bool = self.conn().query_row(
            "SELECT EXISTS(SELECT 1 FROM sessions WHERE id = ?1)",
            params![session_id],
            |row| row.get(0),
        )?;
        if !exists {
            return Err(AppError::Database(format!(
                "No existe la sesión con ID {session_id}."
            )));
        }
        Ok(())
    }

    /// Notes that the main transcript was changed by hand (first time sets `edited_at`).
    pub(crate) fn mark_manual_edit(&self, session_id: &str, removed_lines: usize) -> Result<(), AppError> {
        let now = Utc::now().to_rfc3339();
        self.conn().execute(
            "UPDATE sessions
                SET edited_at = COALESCE(edited_at, ?1), removed_lines = removed_lines + ?2, updated_at = ?1
              WHERE id = ?3",
            params![now, i64::try_from(removed_lines).unwrap_or(0), session_id],
        )?;
        Ok(())
    }

    fn touch_session(&self, session_id: &str) -> Result<(), AppError> {
        let now = Utc::now().to_rfc3339();
        self.conn().execute(
            "UPDATE sessions SET updated_at = ?1 WHERE id = ?2",
            params![now, session_id],
        )?;
        Ok(())
    }

    fn get_segment(&self, segment_id: i64) -> Result<SegmentRecord, AppError> {
        self.conn()
            .query_row(
                "
                SELECT id, session_id, speaker_label, channel, start_ms, end_ms, text, confidence, is_edited
                FROM segments
                WHERE id = ?1
                ",
                params![segment_id],
                map_segment_row,
            )
            .optional()?
            .ok_or_else(|| {
                AppError::Database(format!("No se encontró el segmento {segment_id}."))
            })
    }

    fn load_tags_for_session(&self, session_id: &str) -> Result<Vec<TagRecord>, AppError> {
        let mut stmt = self.conn().prepare(
            "
            SELECT t.id, t.name, t.color, t.created_at,
                   (SELECT COUNT(*) FROM session_tags st2 WHERE st2.tag_id = t.id) AS session_count
            FROM tags t
            INNER JOIN session_tags st ON st.tag_id = t.id
            WHERE st.session_id = ?1
            ORDER BY t.name COLLATE NOCASE ASC
            ",
        )?;

        let rows = stmt.query_map(params![session_id], |row| {
            let count: i64 = row.get(4)?;
            Ok(TagRecord {
                id: row.get(0)?,
                name: row.get(1)?,
                color: row.get(2)?,
                created_at: row.get(3)?,
                session_count: usize::try_from(count.max(0)).unwrap_or(0),
            })
        })?;

        let mut tags = Vec::new();
        for row in rows {
            tags.push(row?);
        }
        Ok(tags)
    }

    fn load_all_session_tags(&self) -> Result<HashMap<String, Vec<TagRecord>>, AppError> {
        let mut stmt = self.conn().prepare(
            "
            SELECT st.session_id, t.id, t.name, t.color, t.created_at
            FROM session_tags st
            INNER JOIN tags t ON t.id = st.tag_id
            ORDER BY t.name COLLATE NOCASE ASC
            ",
        )?;

        let mut map: HashMap<String, Vec<TagRecord>> = HashMap::new();
        let rows = stmt.query_map([], |row| {
            let session_id: String = row.get(0)?;
            let tag = TagRecord {
                id: row.get(1)?,
                name: row.get(2)?,
                color: row.get(3)?,
                created_at: row.get(4)?,
                session_count: 0,
            };
            Ok((session_id, tag))
        })?;

        for row in rows {
            let (session_id, tag) = row?;
            map.entry(session_id).or_default().push(tag);
        }
        Ok(map)
    }
}

fn map_session_summary_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SessionSummaryRecord> {
    let duration_ms: i64 = row.get(4)?;
    let is_fav: i64 = row.get(13)?;
    let seg_count: i64 = row.get(16)?;
    let note_count: i64 = row.get(17)?;

    Ok(SessionSummaryRecord {
        id: row.get(0)?,
        title: row.get(1)?,
        started_at: row.get(2)?,
        ended_at: row.get(3)?,
        duration_ms: u64::try_from(duration_ms.max(0)).unwrap_or(0),
        capture_mode: row.get(5)?,
        source_app: row.get(6)?,
        stt_model: row.get(7)?,
        stt_engine: row.get(8)?,
        language: row.get(9)?,
        audio_path: row.get(10)?,
        folder_id: row.get(11)?,
        summary: row.get(12)?,
        is_favorite: is_fav != 0,
        created_at: row.get(14)?,
        updated_at: row.get(15)?,
        segment_count: usize::try_from(seg_count.max(0)).unwrap_or(0),
        note_count: usize::try_from(note_count.max(0)).unwrap_or(0),
        tags: Vec::new(),
        archived_at: row.get(18)?,
        deleted_at: row.get(19)?,
        gap_count: usize::try_from(row.get::<_, i64>(20)?.max(0)).unwrap_or(0),
        edited_at: row.get(21)?,
        removed_lines: usize::try_from(row.get::<_, i64>(22)?.max(0)).unwrap_or(0),
    })
}

fn map_segment_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SegmentRecord> {
    let start_ms: i64 = row.get(4)?;
    let end_ms: i64 = row.get(5)?;
    let is_edited: i64 = row.get(8)?;

    Ok(SegmentRecord {
        id: row.get(0)?,
        session_id: row.get(1)?,
        speaker_label: row.get(2)?,
        channel: row.get(3)?,
        start_ms: u64::try_from(start_ms.max(0)).unwrap_or(0),
        end_ms: u64::try_from(end_ms.max(0)).unwrap_or(0),
        text: row.get(6)?,
        confidence: row.get(7)?,
        is_edited: is_edited != 0,
    })
}

fn map_note_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<NoteRecord> {
    let ts: i64 = row.get(2)?;
    Ok(NoteRecord {
        id: row.get(0)?,
        session_id: row.get(1)?,
        timestamp_ms: u64::try_from(ts.max(0)).unwrap_or(0),
        content: row.get(3)?,
        created_at: row.get(4)?,
        updated_at: row.get(5)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::search::SearchFilters;

    /// A large library: every session must be reachable by asking for more.
    #[test]
    fn large_library_is_listed_beyond_the_first_page() {
        let db = Database::open_in_memory().expect("db");
        for i in 0..1_500 {
            db.create_session(&CreateSessionInput {
                title: format!("s{i}"),
                capture_mode: "micOnly".into(),
                source_app: None,
                stt_model: String::new(),
                stt_engine: String::new(),
                language: "es".into(),
                audio_path: None,
                folder_id: None,
            })
            .expect("session");
        }
        let page = |limit| db.list_sessions(&SessionFilter { limit: Some(limit), ..Default::default() }).expect("list").len();
        assert_eq!(page(500), 500);
        assert_eq!(page(1_000), 1_000);
        assert_eq!(page(1_500), 1_500, "the whole library must be reachable");
        let t = std::time::Instant::now();
        let _ = page(1_500);
        assert!(t.elapsed().as_millis() < 2_000, "listing 1500 sessions took {:?}", t.elapsed());
    }

    #[test]
    fn hand_edits_mark_the_session_and_deleting_lines_counts_them() {
        let mut db = Database::open_in_memory().expect("db");
        let s = db
            .create_session(&CreateSessionInput {
                title: "Reunión".to_string(),
                capture_mode: "dual".to_string(),
                source_app: None,
                stt_model: "m".to_string(),
                stt_engine: "e".to_string(),
                language: "es".to_string(),
                audio_path: None,
                folder_id: None,
            })
            .expect("session");
        let mut ids = Vec::new();
        for i in 0..6u64 {
            let seg = db
                .insert_segment(
                    &s.id,
                    &NewSegmentInput {
                        speaker_label: String::new(),
                        channel: "mic".to_string(),
                        start_ms: i * 1000,
                        end_ms: i * 1000 + 900,
                        text: format!("línea {i}"),
                        confidence: None,
                    },
                )
                .expect("segment");
            ids.push(seg.id);
        }
        let fresh = db.get_session_summary(&s.id).expect("summary");
        assert!(fresh.edited_at.is_none() && fresh.removed_lines == 0);

        // Saving a line without changing it is not an edit.
        db.update_segment(ids[0], "línea 0", None).expect("same text");
        assert!(db.get_session_summary(&s.id).expect("summary").edited_at.is_none());

        db.update_segment(ids[0], "Línea cero", None).expect("edit");
        let edited = db.get_session_summary(&s.id).expect("summary");
        assert!(edited.edited_at.is_some());
        assert_eq!(edited.removed_lines, 0, "editing words is not removing lines");

        let n = db.delete_segments(&s.id, &[ids[1], ids[2], ids[3]], &[]).expect("delete");
        assert_eq!(n, 3);
        db.delete_segment(ids[4]).expect("delete one");
        let cut = db.get_session_summary(&s.id).expect("summary");
        assert_eq!(cut.removed_lines, 4);
        assert_eq!(cut.segment_count, 2);

        // Lines of another session are never touched.
        assert_eq!(db.delete_segments("otra", &[ids[5]], &[]).unwrap_or(0), 0);
        assert_eq!(db.get_session_summary(&s.id).expect("summary").segment_count, 2);

        // A new transcription starts clean.
        db.replace_session_segments(&s.id, &[], "m", "e", "es").expect("replace");
        let again = db.get_session_summary(&s.id).expect("summary");
        assert!(again.edited_at.is_none() && again.removed_lines == 0);
    }

    #[test]
    fn crud_folders_tags_sessions_segments_and_notes() {
        let mut db = Database::open_in_memory().expect("open memory db");

        let root_folder = db
            .create_folder(
                "Proyecto Iberia",
                None,
                Some("#6366f1".to_string()),
                Some("Kubernetes, WASAPI, Transcriptor".to_string()),
            )
            .expect("create root folder");
        let sub_folder = db
            .create_folder("Sprint 12", Some(root_folder.id.clone()), None, None)
            .expect("create child folder");
        assert_eq!(
            db.get_folder_vocabulary(&root_folder.id).expect("vocab"),
            Some("Kubernetes, WASAPI, Transcriptor".to_string())
        );

        let tag_arch = db
            .create_or_get_tag("Arquitectura", Some("#10b981".to_string()))
            .expect("create tag");
        let tag_dup = db
            .create_or_get_tag("arquitectura", None)
            .expect("get case-insensitive tag");
        assert_eq!(tag_arch.id, tag_dup.id);

        let session = db
            .create_session(&CreateSessionInput {
                title: "Reunión semanal".to_string(),
                capture_mode: "dual".to_string(),
                source_app: Some("Teams".to_string()),
                stt_model: "whisper-small".to_string(),
                stt_engine: "whisper.cpp".to_string(),
                language: "es".to_string(),
                audio_path: None,
                folder_id: Some(sub_folder.id.clone()),
            })
            .expect("create session");

        db.set_session_tags(&session.id, std::slice::from_ref(&tag_arch.id))
            .expect("attach tag");

        let seg1 = db
            .insert_segment(
                &session.id,
                &NewSegmentInput {
                    speaker_label: "Yo".to_string(),
                    channel: "mic".to_string(),
                    start_ms: 0,
                    end_ms: 2_500,
                    text: "Buenos días, revisamos la arquitectura.".to_string(),
                    confidence: Some(0.95),
                },
            )
            .expect("insert seg1");
        let seg2 = db
            .insert_segment(
                &session.id,
                &NewSegmentInput {
                    speaker_label: "Interlocutores".to_string(),
                    channel: "loopback".to_string(),
                    start_ms: 2_600,
                    end_ms: 5_400,
                    text: "Perfecto, validemos los límites".to_string(),
                    confidence: Some(0.91),
                },
            )
            .expect("insert seg2");
        let seg3 = db
            .insert_segment(
                &session.id,
                &NewSegmentInput {
                    speaker_label: "Interlocutores".to_string(),
                    channel: "loopback".to_string(),
                    start_ms: 5_500,
                    end_ms: 8_000,
                    text: "del módulo SQLite.".to_string(),
                    confidence: Some(0.92),
                },
            )
            .expect("insert seg3");

        let renamed = db
            .rename_speaker_in_session(&session.id, "Interlocutores", "Laura Gómez")
            .expect("rename speaker");
        assert_eq!(renamed, 2);

        let merged = db
            .merge_segments(&session.id, &[seg2.id, seg3.id])
            .expect("merge segments");
        assert_eq!(merged.text, "Perfecto, validemos los límites del módulo SQLite.");
        assert_eq!(merged.start_ms, 2_600);
        assert_eq!(merged.end_ms, 8_000);
        assert!(merged.is_edited);

        let split = db
            .split_segment(seg1.id, 13)
            .expect("split segment on UTF-8 boundary");
        assert_eq!(split.len(), 2);
        assert_eq!(split[0].text, "Buenos días,");
        assert_eq!(split[1].text, "revisamos la arquitectura.");
        assert!(split[0].end_ms <= split[1].start_ms + 1);

        let note = db
            .create_note(&session.id, 3_100, "Decisión aprobada por Laura")
            .expect("create note");
        let updated_note = db
            .update_note(&note.id, "Decisión aprobada por Laura en Q4")
            .expect("update note");
        assert!(updated_note.content.contains("Q4"));

        db.update_session(
            &session.id,
            &UpdateSessionInput {
                is_favorite: Some(true),
                ..Default::default()
            },
        )
        .expect("favorite session");
        db.finish_session(&session.id, 8_000, None)
            .expect("finish session");

        let filtered = db
            .list_sessions(&SessionFilter {
                folder_id: Some(sub_folder.id.clone()),
                tag_id: Some(tag_arch.id),
                favorite_only: true,
                ..Default::default()
            })
            .expect("filter sessions");
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].segment_count, 3);
        assert_eq!(filtered[0].note_count, 1);

        let detail = db.get_session_detail(&session.id).expect("detail");
        assert_eq!(detail.segments.len(), 3);
        assert_eq!(detail.notes.len(), 1);

        // The frontend sends partial filter objects; they must deserialize.
        let empty_filter: SessionFilter =
            serde_json::from_str("{}").expect("empty filter deserializes");
        assert!(!empty_filter.unfiled_only && !empty_filter.favorite_only);
        let partial_filter: SessionFilter =
            serde_json::from_str(r#"{"folderId":null,"tagId":"x"}"#).expect("partial filter");
        assert_eq!(partial_filter.tag_id.as_deref(), Some("x"));
        let search_filters: SearchFilters =
            serde_json::from_str(r#"{"folderId":null}"#).expect("partial search filters");
        assert!(search_filters.limit.is_none());

        let clear_folder_patch: UpdateSessionInput =
            serde_json::from_str(r#"{"folderId": null}"#).expect("parse clear folder patch");
        assert_eq!(clear_folder_patch.folder_id, Some(None));
        let cleared = db
            .update_session(&session.id, &clear_folder_patch)
            .expect("clear folderId succeeds");
        assert_eq!(cleared.folder_id, None);

        // Delete cascades cleanly and cleans up FTS5 index.
        db.delete_session(&session.id).expect("delete session");
        let hits = db
            .search_segments_fts("arquitectura", &SearchFilters::default())
            .expect("fts after delete");
        assert!(hits.is_empty());
    }
}

use chrono::Utc;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::db::search::encode_f32_le_bytes;
use crate::db::Database;
use crate::error::AppError;
use crate::security::keyring as secret_store;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbeddingSettingsRecord {
    pub provider_kind: String,
    pub base_url: String,
    pub model: String,
    pub profile_id: Option<String>,
    pub embedding_dim: usize,
    pub chunk_max_chars: usize,
    pub chunk_overlap_chars: usize,
    pub has_api_key: bool,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveEmbeddingSettingsInput {
    pub provider_kind: String,
    pub base_url: String,
    pub model: String,
    pub profile_id: Option<String>,
    pub chunk_max_chars: usize,
    pub chunk_overlap_chars: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RagIndexStats {
    pub total_sessions: usize,
    pub indexed_sessions: usize,
    pub total_chunks: usize,
    pub embedding_dim: usize,
    pub embedding_model: Option<String>,
}

#[derive(Debug, Clone)]
pub struct StoredChunkInput {
    pub chunk_index: usize,
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    pub embedding: Vec<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RagCitation {
    pub session_id: String,
    pub session_title: String,
    pub start_ms: u64,
    pub end_ms: u64,
    pub timestamp_label: String,
    pub citation_tag: String,
    pub excerpt: String,
    pub score: f64,
    pub match_source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GlobalChatMessageRecord {
    pub id: String,
    pub role: String,
    pub content: String,
    pub citations: Vec<RagCitation>,
    pub profile_id: Option<String>,
    pub model_used: Option<String>,
    pub created_at: String,
}

/// A conversation with the library, limited to a set of documents (folder, tag, dates).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryConversationRecord {
    pub id: String,
    pub title: String,
    /// The `SearchFilters` the conversation is limited to, as stored.
    pub filters: crate::db::search::SearchFilters,
    pub message_count: usize,
    pub created_at: String,
    pub updated_at: String,
}

impl Database {
    pub fn list_library_conversations(&self) -> Result<Vec<LibraryConversationRecord>, AppError> {
        let mut stmt = self.conn().prepare(
            "SELECT c.id, c.title, c.filters_json, c.created_at, c.updated_at,
                    (SELECT COUNT(*) FROM global_chat_messages m WHERE m.conversation_id = c.id)
             FROM library_conversations c ORDER BY c.updated_at DESC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                let filters_raw: String = r.get(2)?;
                let n: i64 = r.get(5)?;
                Ok(LibraryConversationRecord {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    filters: serde_json::from_str(&filters_raw).unwrap_or_default(),
                    created_at: r.get(3)?,
                    updated_at: r.get(4)?,
                    message_count: usize::try_from(n.max(0)).unwrap_or(0),
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn create_library_conversation(
        &self,
        title: &str,
        filters: &crate::db::search::SearchFilters,
    ) -> Result<LibraryConversationRecord, AppError> {
        let id = Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();
        let title = if title.trim().is_empty() { "Nueva consulta".to_string() } else { title.trim().to_string() };
        let filters_json = serde_json::to_string(filters)
            .map_err(|err| AppError::Database(format!("Error guardando los filtros ({err}).")))?;
        self.conn().execute(
            "INSERT INTO library_conversations (id, title, filters_json, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4)",
            params![id, title, filters_json, now],
        )?;
        Ok(LibraryConversationRecord { id, title, filters: filters.clone(), message_count: 0, created_at: now.clone(), updated_at: now })
    }

    pub fn update_library_conversation(
        &self,
        id: &str,
        title: Option<&str>,
        filters: Option<&crate::db::search::SearchFilters>,
    ) -> Result<(), AppError> {
        let now = Utc::now().to_rfc3339();
        if let Some(t) = title.map(str::trim).filter(|t| !t.is_empty()) {
            self.conn().execute("UPDATE library_conversations SET title = ?1, updated_at = ?2 WHERE id = ?3", params![t, now, id])?;
        }
        if let Some(f) = filters {
            let json = serde_json::to_string(f).map_err(|err| AppError::Database(format!("Error guardando los filtros ({err}).")))?;
            self.conn().execute("UPDATE library_conversations SET filters_json = ?1, updated_at = ?2 WHERE id = ?3", params![json, now, id])?;
        }
        Ok(())
    }

    pub fn delete_library_conversation(&self, id: &str) -> Result<(), AppError> {
        // Messages go with it (ON DELETE CASCADE needs foreign keys on; delete explicitly too).
        self.conn().execute("DELETE FROM global_chat_messages WHERE conversation_id = ?1", params![id])?;
        self.conn().execute("DELETE FROM library_conversations WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn get_embedding_settings(&self) -> Result<EmbeddingSettingsRecord, AppError> {
        let has_api_key = secret_store::has_embedding_api_key();
        self.conn()
            .query_row(
                "
                SELECT provider_kind, base_url, model, profile_id, embedding_dim,
                       chunk_max_chars, chunk_overlap_chars, updated_at
                FROM embedding_settings
                WHERE id = 1
                ",
                [],
                |row| {
                    let dim: i64 = row.get(4)?;
                    let max_c: i64 = row.get(5)?;
                    let ov_c: i64 = row.get(6)?;
                    Ok(EmbeddingSettingsRecord {
                        provider_kind: row.get(0)?,
                        base_url: row.get(1)?,
                        model: row.get(2)?,
                        profile_id: row.get(3)?,
                        embedding_dim: usize::try_from(dim.max(32)).unwrap_or(384),
                        chunk_max_chars: usize::try_from(max_c.max(200)).unwrap_or(900),
                        chunk_overlap_chars: usize::try_from(ov_c.max(0)).unwrap_or(150),
                        has_api_key,
                        updated_at: row.get(7)?,
                    })
                },
            )
            .optional()?
            .ok_or_else(|| {
                AppError::Database(
                    "No se encontró la configuración de embeddings en SQLite.".to_string(),
                )
            })
    }

    pub fn save_embedding_settings(
        &self,
        input: &SaveEmbeddingSettingsInput,
    ) -> Result<EmbeddingSettingsRecord, AppError> {
        let now = Utc::now().to_rfc3339();
        let max_chars = input.chunk_max_chars.clamp(250, 4000);
        let overlap_chars = input.chunk_overlap_chars.min(max_chars / 2);
        let clean_url = input.base_url.trim().trim_end_matches('/');

        self.conn().execute(
            "
            UPDATE embedding_settings
            SET provider_kind = ?1, base_url = ?2, model = ?3, profile_id = ?4,
                chunk_max_chars = ?5, chunk_overlap_chars = ?6, updated_at = ?7
            WHERE id = 1
            ",
            params![
                input.provider_kind.trim(),
                clean_url,
                input.model.trim(),
                input.profile_id,
                i64::try_from(max_chars).unwrap_or(900),
                i64::try_from(overlap_chars).unwrap_or(150),
                now,
            ],
        )?;

        self.get_embedding_settings()
    }

    /// Replaces all stored chunks and vectors for `session_id` inside one transaction.
    pub fn replace_session_chunks(
        &mut self,
        session_id: &str,
        items: &[StoredChunkInput],
        embedding_model: &str,
        embedding_dim: usize,
    ) -> Result<usize, AppError> {
        let active_dim = self.get_active_embedding_dim()?;
        if !items.is_empty() && active_dim != embedding_dim {
            return Err(AppError::Database(format!(
                "La dimensión del modelo ({embedding_dim}) difiere de la tabla vectorial ({active_dim}). Re-indexa la biblioteca completa."
            )));
        }

        let now = Utc::now().to_rfc3339();
        let tx = self.conn_mut().transaction()?;
        tx.execute(
            "DELETE FROM chunk_embeddings WHERE chunk_id IN (SELECT id FROM chunks WHERE session_id = ?1)",
            params![session_id],
        )?;
        tx.execute("DELETE FROM chunks WHERE session_id = ?1", params![session_id])?;

        {
            let mut stmt_chunk = tx.prepare(
                "
                INSERT INTO chunks (
                    session_id, chunk_index, start_ms, end_ms, text,
                    embedding_model, embedding_dim, created_at
                )
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                ",
            )?;
            let mut stmt_vec = tx.prepare(
                "INSERT INTO chunk_embeddings (chunk_id, embedding) VALUES (?1, ?2)",
            )?;

            for item in items {
                if item.embedding.len() != embedding_dim {
                    return Err(AppError::Database(format!(
                        "Vector con dimensión inconsistente ({} vs {embedding_dim}).",
                        item.embedding.len()
                    )));
                }
                stmt_chunk.execute(params![
                    session_id,
                    i64::try_from(item.chunk_index).unwrap_or(0),
                    i64::try_from(item.start_ms).unwrap_or(i64::MAX),
                    i64::try_from(item.end_ms).unwrap_or(i64::MAX),
                    item.text,
                    embedding_model,
                    i64::try_from(embedding_dim).unwrap_or(384),
                    now,
                ])?;
                let chunk_id = tx.last_insert_rowid();
                let blob = encode_f32_le_bytes(&item.embedding);
                stmt_vec.execute(params![chunk_id, blob])?;
            }
        }

        tx.commit()?;
        Ok(items.len())
    }

    pub fn session_has_chunks(&self, session_id: &str) -> Result<bool, AppError> {
        let has: bool = self.conn().query_row(
            "SELECT EXISTS(SELECT 1 FROM chunks WHERE session_id = ?1)",
            params![session_id],
            |row| row.get(0),
        )?;
        Ok(has)
    }

    pub fn get_rag_index_stats(&self) -> Result<RagIndexStats, AppError> {
        let total_sessions: i64 =
            self.conn()
                .query_row("SELECT COUNT(*) FROM sessions", [], |row| row.get(0))?;
        let indexed_sessions: i64 = self.conn().query_row(
            "SELECT COUNT(DISTINCT session_id) FROM chunks",
            [],
            |row| row.get(0),
        )?;
        let total_chunks: i64 =
            self.conn()
                .query_row("SELECT COUNT(*) FROM chunks", [], |row| row.get(0))?;
        let embedding_dim = self.get_active_embedding_dim()?;
        let embedding_model: Option<String> = self
            .conn()
            .query_row(
                "SELECT embedding_model FROM chunks ORDER BY id DESC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .optional()?;

        Ok(RagIndexStats {
            total_sessions: usize::try_from(total_sessions.max(0)).unwrap_or(0),
            indexed_sessions: usize::try_from(indexed_sessions.max(0)).unwrap_or(0),
            total_chunks: usize::try_from(total_chunks.max(0)).unwrap_or(0),
            embedding_dim,
            embedding_model,
        })
    }

    // --- Global RAG Chat History ---

    pub fn list_global_chat_messages(&self, conversation_id: &str) -> Result<Vec<GlobalChatMessageRecord>, AppError> {
        let mut stmt = self.conn().prepare(
            "
            SELECT id, role, content, citations_json, profile_id, model_used, created_at
            FROM global_chat_messages
            WHERE conversation_id = ?1
            ORDER BY created_at ASC, rowid ASC
            ",
        )?;

        let rows = stmt.query_map(params![conversation_id], |row| {
            let citations_raw: String = row.get(3)?;
            let citations: Vec<RagCitation> =
                serde_json::from_str(&citations_raw).unwrap_or_default();
            Ok(GlobalChatMessageRecord {
                id: row.get(0)?,
                role: row.get(1)?,
                content: row.get(2)?,
                citations,
                profile_id: row.get(4)?,
                model_used: row.get(5)?,
                created_at: row.get(6)?,
            })
        })?;

        let mut items = Vec::new();
        for row in rows {
            items.push(row?);
        }
        Ok(items)
    }

    pub fn insert_global_chat_message(
        &self,
        conversation_id: &str,
        role: &str,
        content: &str,
        citations: &[RagCitation],
        profile_id: Option<String>,
        model_used: Option<String>,
    ) -> Result<GlobalChatMessageRecord, AppError> {
        let id = Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();
        let citations_json = serde_json::to_string(citations).map_err(|err| {
            AppError::Database(format!("Error serializando citas RAG ({err})."))
        })?;

        self.conn().execute(
            "
            INSERT INTO global_chat_messages (
                id, role, content, citations_json, profile_id, model_used, created_at, conversation_id
            )
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
            ",
            params![id, role, content, citations_json, profile_id, model_used, now, conversation_id],
        )?;
        self.conn().execute(
            "UPDATE library_conversations SET updated_at = ?1 WHERE id = ?2",
            params![now, conversation_id],
        )?;

        Ok(GlobalChatMessageRecord {
            id,
            role: role.to_string(),
            content: content.to_string(),
            citations: citations.to_vec(),
            profile_id,
            model_used,
            created_at: now,
        })
    }

    pub fn clear_global_chat_messages(&self, conversation_id: &str) -> Result<(), AppError> {
        self.conn()
            .execute("DELETE FROM global_chat_messages WHERE conversation_id = ?1", params![conversation_id])?;
        Ok(())
    }
}

#[cfg(test)]
mod conversation_tests {
    use crate::db::search::SearchFilters;
    use crate::db::Database;

    #[test]
    fn conversations_are_isolated_keep_their_scope_and_delete_cleanly() {
        let db = Database::open_in_memory().expect("db");
        let a = db.create_library_conversation("Presupuesto", &SearchFilters { tag_id: Some("t1".into()), ..Default::default() }).expect("a");
        let b = db.create_library_conversation("", &SearchFilters::default()).expect("b");
        assert_eq!(b.title, "Nueva consulta");
        db.insert_global_chat_message(&a.id, "user", "¿Qué se decidió?", &[], None, None).expect("m1");
        db.insert_global_chat_message(&a.id, "assistant", "Revisarlo en enero.", &[], None, None).expect("m2");
        db.insert_global_chat_message(&b.id, "user", "Otra cosa", &[], None, None).expect("m3");
        assert_eq!(db.list_global_chat_messages(&a.id).expect("la").len(), 2);
        assert_eq!(db.list_global_chat_messages(&b.id).expect("lb").len(), 1);
        let listed = db.list_library_conversations().expect("list");
        let la = listed.iter().find(|c| c.id == a.id).expect("found a");
        assert_eq!(la.message_count, 2);
        assert_eq!(la.filters.tag_id.as_deref(), Some("t1"), "the scope is remembered");
        db.update_library_conversation(&a.id, Some("Presupuesto 2027"), None).expect("rename");
        db.delete_library_conversation(&b.id).expect("delete");
        assert!(db.list_global_chat_messages(&b.id).expect("gone").is_empty());
        let listed = db.list_library_conversations().expect("list2");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].title, "Presupuesto 2027");
        let md = crate::commands::rag::render_conversation_markdown(&listed[0], &db.list_global_chat_messages(&a.id).expect("m"));
        assert!(md.starts_with("# Presupuesto 2027") && md.contains("Revisarlo en enero.") && md.contains("una etiqueta"), "{md}");
    }
}

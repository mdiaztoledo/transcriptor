use std::collections::HashMap;

use rusqlite::{params, types::Value};
use serde::{Deserialize, Serialize};

use crate::db::Database;
use crate::error::AppError;

pub const DEFAULT_EMBEDDING_DIM: usize = 384;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SearchFilters {
    pub folder_id: Option<String>,
    pub tag_id: Option<String>,
    pub session_id: Option<String>,
    pub from_date: Option<String>,
    pub to_date: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    pub segment_id: i64,
    pub session_id: String,
    pub session_title: String,
    pub session_started_at: String,
    pub speaker_label: String,
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    pub snippet: String,
    pub score: f64,
}

/// A match inside a generated document (minutes, summary, translation…).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentSearchHit {
    pub output_id: String,
    pub session_id: String,
    pub session_title: String,
    pub document_title: String,
    pub snippet: String,
    pub score: f64,
    /// "document" (minutes, summaries…) or "transcript" (a supporting transcript).
    #[serde(default)]
    pub kind: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VectorSearchHit {
    pub chunk_id: i64,
    pub session_id: String,
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    pub distance: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FilteredVectorHit {
    pub chunk_id: i64,
    pub session_id: String,
    pub session_title: String,
    pub session_started_at: String,
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    pub distance: f64,
}

/// Converts arbitrary user input into a safe FTS5 prefix/term query (avoiding syntax errors on symbols).
pub fn sanitize_fts5_query(raw: &str) -> String {
    let tokens: Vec<String> = raw
        .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
        .filter_map(|part| {
            let trimmed = part.trim_matches(|c: char| c == '-' || c == '_');
            if trimmed.is_empty() {
                None
            } else {
                let escaped = trimmed.replace('"', "\"\"");
                Some(format!("\"{escaped}\"*"))
            }
        })
        .collect();

    tokens.join(" AND ")
}

pub(crate) fn encode_f32_le_bytes(vector: &[f32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(vector.len() * 4);
    for &value in vector {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

/// Spanish/English function words ignored by the "any term" RAG query.
const STOPWORDS: &[&str] = &[
    "que", "qué", "como", "cómo", "cual", "cuál", "cuales", "cuáles", "donde", "dónde", "cuando", "cuándo",
    "quien", "quién", "quienes", "por", "para", "con", "sin", "sobre", "entre", "los", "las", "del", "una",
    "uno", "unos", "unas", "the", "and", "for", "what", "who", "este", "esta", "esto", "estos", "estas",
    "ese", "esa", "eso", "fue", "son", "han", "hay", "más", "mas", "pero", "sus", "nos", "les", "dijo",
    "dije", "hemos", "habéis", "algo", "todo", "toda", "todos", "todas", "muy", "también",
];

/// Builds an OR query over the meaningful words of a natural-language question,
/// so the lexical retriever still contributes when not every word appears.
pub fn sanitize_fts5_any_terms(raw: &str) -> String {
    let tokens: Vec<String> = raw
        .split(|c: char| !c.is_alphanumeric())
        .map(str::trim)
        .filter(|t| t.chars().count() > 2)
        .filter(|t| !STOPWORDS.contains(&t.to_lowercase().as_str()))
        .map(|t| format!("\"{}\"*", t.replace('"', "\"\"")))
        .collect();
    tokens.join(" OR ")
}

impl Database {
    /// Full-text search over generated documents, optionally limited to one session.
    pub fn search_documents_fts(
        &self,
        query: &str,
        filters: &SearchFilters,
    ) -> Result<Vec<DocumentSearchHit>, AppError> {
        let fts_query = sanitize_fts5_query(query);
        if fts_query.is_empty() {
            return Ok(Vec::new());
        }
        let mut bind: Vec<Value> = vec![Value::Text(fts_query)];
        let mut extra = String::new();
        if let Some(sid) = &filters.session_id {
            bind.push(Value::Text(sid.clone()));
            extra.push_str(&format!(" AND o.session_id = ?{}", bind.len()));
        }
        if let Some(fid) = &filters.folder_id {
            bind.push(Value::Text(fid.clone()));
            extra.push_str(&format!(" AND sess.folder_id = ?{}", bind.len()));
        }
        if let Some(tid) = &filters.tag_id {
            bind.push(Value::Text(tid.clone()));
            extra.push_str(&format!(
                " AND EXISTS (SELECT 1 FROM session_tags st WHERE st.session_id = sess.id AND st.tag_id = ?{})",
                bind.len()
            ));
        }
        let limit = i64::try_from(filters.limit.unwrap_or(30).clamp(1, 200)).unwrap_or(30);
        bind.push(Value::Integer(limit));
        let sql = format!(
            "
            SELECT o.id, o.session_id, sess.title, o.title,
                   snippet(ai_outputs_fts, 1, '[[', ']]', '…', 18), bm25(ai_outputs_fts)
            FROM ai_outputs_fts
            INNER JOIN session_ai_outputs o ON o.rowid = ai_outputs_fts.rowid
            INNER JOIN sessions sess ON sess.id = o.session_id
            WHERE ai_outputs_fts MATCH ?1 AND sess.deleted_at IS NULL{extra}
            ORDER BY bm25(ai_outputs_fts) ASC
            LIMIT ?{}
            ",
            bind.len()
        );
        let mut stmt = self.conn().prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(bind.iter()), |row| {
            Ok(DocumentSearchHit {
                output_id: row.get(0)?,
                session_id: row.get(1)?,
                session_title: row.get(2)?,
                document_title: row.get(3)?,
                snippet: row.get(4)?,
                score: row.get(5)?,
                kind: "document".to_string(),
            })
        })?;
        let mut hits = rows.collect::<Result<Vec<_>, _>>()?;
        hits.extend(self.search_supporting_transcripts_fts(query, filters)?);
        hits.sort_by(|a, b| a.score.partial_cmp(&b.score).unwrap_or(std::cmp::Ordering::Equal));
        hits.truncate(usize::try_from(limit).unwrap_or(30));
        Ok(hits)
    }

    /// Full-text search over the supporting transcripts (Teams…).
    pub fn search_supporting_transcripts_fts(
        &self,
        query: &str,
        filters: &SearchFilters,
    ) -> Result<Vec<DocumentSearchHit>, AppError> {
        let fts_query = sanitize_fts5_query(query);
        if fts_query.is_empty() {
            return Ok(Vec::new());
        }
        let mut bind: Vec<Value> = vec![Value::Text(fts_query)];
        let mut extra = String::new();
        if let Some(sid) = &filters.session_id {
            bind.push(Value::Text(sid.clone()));
            extra.push_str(&format!(" AND t.session_id = ?{}", bind.len()));
        }
        if let Some(fid) = &filters.folder_id {
            bind.push(Value::Text(fid.clone()));
            extra.push_str(&format!(" AND sess.folder_id = ?{}", bind.len()));
        }
        if let Some(tid) = &filters.tag_id {
            bind.push(Value::Text(tid.clone()));
            extra.push_str(&format!(
                " AND EXISTS (SELECT 1 FROM session_tags st WHERE st.session_id = sess.id AND st.tag_id = ?{})",
                bind.len()
            ));
        }
        let limit = i64::try_from(filters.limit.unwrap_or(30).clamp(1, 200)).unwrap_or(30);
        bind.push(Value::Integer(limit));
        let sql = format!(
            "
            SELECT t.id, t.session_id, sess.title, t.title,
                   snippet(session_transcripts_fts, 1, '[[', ']]', '…', 18), bm25(session_transcripts_fts)
            FROM session_transcripts_fts
            INNER JOIN session_transcripts t ON t.rowid = session_transcripts_fts.rowid
            INNER JOIN sessions sess ON sess.id = t.session_id
            WHERE session_transcripts_fts MATCH ?1 AND sess.deleted_at IS NULL{extra}
            ORDER BY bm25(session_transcripts_fts) ASC
            LIMIT ?{}
            ",
            bind.len()
        );
        let mut stmt = self.conn().prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(bind.iter()), |row| {
            Ok(DocumentSearchHit {
                output_id: row.get(0)?,
                session_id: row.get(1)?,
                session_title: row.get(2)?,
                document_title: row.get(3)?,
                snippet: row.get(4)?,
                score: row.get(5)?,
                kind: "transcript".to_string(),
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Lexical search for RAG: matches any meaningful term, ranked by BM25.
    pub fn search_segments_fts_any(
        &self,
        query: &str,
        filters: &SearchFilters,
    ) -> Result<Vec<SearchHit>, AppError> {
        let any = sanitize_fts5_any_terms(query);
        if any.is_empty() {
            return self.search_segments_fts(query, filters);
        }
        self.search_segments_fts_raw(&any, filters)
    }

    /// Performs lexical FTS5 search with diacritic-insensitive Spanish matching (`unicode61 remove_diacritics 2`).
    pub fn search_segments_fts(
        &self,
        query: &str,
        filters: &SearchFilters,
    ) -> Result<Vec<SearchHit>, AppError> {
        self.search_segments_fts_raw(&sanitize_fts5_query(query), filters)
    }

    /// Runs an already-sanitized FTS5 MATCH expression.
    fn search_segments_fts_raw(
        &self,
        fts_query: &str,
        filters: &SearchFilters,
    ) -> Result<Vec<SearchHit>, AppError> {
        let fts_query = fts_query.to_string();
        if fts_query.is_empty() {
            return Ok(Vec::new());
        }

        let mut bind_values: Vec<Value> = vec![Value::Text(fts_query)];
        let mut extra_clauses: Vec<String> = Vec::new();

        if let Some(folder_id) = &filters.folder_id {
            bind_values.push(Value::Text(folder_id.clone()));
            extra_clauses.push(format!("sess.folder_id = ?{}", bind_values.len()));
        }

        if let Some(session_id) = &filters.session_id {
            bind_values.push(Value::Text(session_id.clone()));
            extra_clauses.push(format!("seg.session_id = ?{}", bind_values.len()));
        }

        if let Some(tag_id) = &filters.tag_id {
            bind_values.push(Value::Text(tag_id.clone()));
            extra_clauses.push(format!(
                "EXISTS (SELECT 1 FROM session_tags st WHERE st.session_id = sess.id AND st.tag_id = ?{})",
                bind_values.len()
            ));
        }

        if let Some(from_date) = &filters.from_date {
            bind_values.push(Value::Text(from_date.clone()));
            extra_clauses.push(format!("sess.started_at >= ?{}", bind_values.len()));
        }

        if let Some(to_date) = &filters.to_date {
            bind_values.push(Value::Text(to_date.clone()));
            extra_clauses.push(format!("sess.started_at <= ?{}", bind_values.len()));
        }

        let extra_where = if extra_clauses.is_empty() {
            String::new()
        } else {
            format!("AND {}", extra_clauses.join(" AND "))
        };

        let limit = i64::try_from(filters.limit.unwrap_or(40).clamp(1, 200)).unwrap_or(40);
        bind_values.push(Value::Integer(limit));
        let limit_idx = bind_values.len();

        let sql = format!(
            "
            SELECT seg.id, seg.session_id, sess.title, sess.started_at, seg.speaker_label,
                   seg.start_ms, seg.end_ms, seg.text,
                   snippet(segments_fts, 0, '[[', ']]', '…', 18) AS snippet,
                   bm25(segments_fts) AS rank
            FROM segments_fts
            INNER JOIN segments seg ON seg.id = segments_fts.rowid
            INNER JOIN sessions sess ON sess.id = seg.session_id
            WHERE segments_fts MATCH ?1
              AND sess.deleted_at IS NULL
            {extra_where}
            ORDER BY rank ASC
            LIMIT ?{limit_idx}
            "
        );

        let mut stmt = self.conn().prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(bind_values.iter()), |row| {
            let start_ms: i64 = row.get(5)?;
            let end_ms: i64 = row.get(6)?;
            Ok(SearchHit {
                segment_id: row.get(0)?,
                session_id: row.get(1)?,
                session_title: row.get(2)?,
                session_started_at: row.get(3)?,
                speaker_label: row.get(4)?,
                start_ms: u64::try_from(start_ms.max(0)).unwrap_or(0),
                end_ms: u64::try_from(end_ms.max(0)).unwrap_or(0),
                text: row.get(7)?,
                snippet: row.get(8)?,
                score: row.get(9)?,
            })
        })?;

        let mut hits = Vec::new();
        for row in rows {
            hits.push(row?);
        }
        Ok(hits)
    }

    /// Returns the configured vector dimension stored in `embedding_settings`.
    pub fn get_active_embedding_dim(&self) -> Result<usize, AppError> {
        let dim: i64 = self
            .conn()
            .query_row(
                "SELECT embedding_dim FROM embedding_settings WHERE id = 1",
                [],
                |row| row.get(0),
            )
            .unwrap_or(DEFAULT_EMBEDDING_DIM as i64);
        Ok(usize::try_from(dim.max(32)).unwrap_or(DEFAULT_EMBEDDING_DIM))
    }

    /// Rebuilds the `sqlite-vec` virtual table when switching to a model with a different vector dimension.
    pub fn reset_vector_index_for_dim(&mut self, dim: usize) -> Result<(), AppError> {
        if !(32..=4096).contains(&dim) {
            return Err(AppError::Database(format!(
                "Dimensión vectorial fuera de rango soportado ({dim})."
            )));
        }
        let now = chrono::Utc::now().to_rfc3339();
        let ddl = format!(
            "CREATE VIRTUAL TABLE chunk_embeddings USING vec0(chunk_id INTEGER PRIMARY KEY, embedding float[{dim}] distance_metric=cosine);"
        );

        let tx = self.conn_mut().transaction()?;
        tx.execute("DELETE FROM chunks", [])?;
        tx.execute("DROP TABLE IF EXISTS chunk_embeddings", [])?;
        tx.execute_batch(&ddl)?;
        tx.execute(
            "UPDATE embedding_settings SET embedding_dim = ?1, updated_at = ?2 WHERE id = 1",
            params![i64::try_from(dim).unwrap_or(384), now],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Inserts or updates a chunk embedding in `chunk_embeddings` (`sqlite-vec`).
    pub fn upsert_chunk_embedding(
        &mut self,
        chunk_id: i64,
        embedding: &[f32],
    ) -> Result<(), AppError> {
        let expected_dim = self.get_active_embedding_dim()?;
        if embedding.len() != expected_dim {
            return Err(AppError::Database(format!(
                "Dimensión de embedding inválida ({}, esperada {expected_dim}).",
                embedding.len()
            )));
        }

        let blob = encode_f32_le_bytes(embedding);
        let tx = self.conn_mut().transaction()?;
        tx.execute(
            "DELETE FROM chunk_embeddings WHERE chunk_id = ?1",
            params![chunk_id],
        )?;
        tx.execute(
            "INSERT INTO chunk_embeddings (chunk_id, embedding) VALUES (?1, ?2)",
            params![chunk_id, blob],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Queries nearest chunk neighbors via `sqlite-vec`.
    pub fn search_chunks_vector(
        &self,
        query_embedding: &[f32],
        top_k: usize,
    ) -> Result<Vec<VectorSearchHit>, AppError> {
        let expected_dim = self.get_active_embedding_dim()?;
        if query_embedding.len() != expected_dim {
            return Err(AppError::Database(format!(
                "Dimensión del vector de consulta inválida ({}, esperada {expected_dim}).",
                query_embedding.len()
            )));
        }

        let blob = encode_f32_le_bytes(query_embedding);
        let k = i64::try_from(top_k.clamp(1, 100)).unwrap_or(10);

        let mut stmt = self.conn().prepare(
            "
            SELECT ce.chunk_id, c.session_id, c.start_ms, c.end_ms, c.text, ce.distance
            FROM chunk_embeddings ce
            INNER JOIN chunks c ON c.id = ce.chunk_id
            WHERE ce.embedding MATCH ?1 AND k = ?2
            ORDER BY ce.distance ASC
            ",
        )?;

        let rows = stmt.query_map(params![blob, k], |row| {
            let start_ms: i64 = row.get(2)?;
            let end_ms: i64 = row.get(3)?;
            Ok(VectorSearchHit {
                chunk_id: row.get(0)?,
                session_id: row.get(1)?,
                start_ms: u64::try_from(start_ms.max(0)).unwrap_or(0),
                end_ms: u64::try_from(end_ms.max(0)).unwrap_or(0),
                text: row.get(4)?,
                distance: row.get(5)?,
            })
        })?;

        let mut hits = Vec::new();
        for row in rows {
            hits.push(row?);
        }
        Ok(hits)
    }

    /// Performs semantic KNN retrieval with metadata filtering (folder, tag, session, dates).
    pub fn search_chunks_vector_filtered(
        &self,
        query_embedding: &[f32],
        filters: &SearchFilters,
        top_k: usize,
    ) -> Result<Vec<FilteredVectorHit>, AppError> {
        let expected_dim = self.get_active_embedding_dim()?;
        if query_embedding.len() != expected_dim {
            return Err(AppError::Database(format!(
                "Dimensión del vector de consulta inválida ({}, esperada {expected_dim}). Re-indexa la biblioteca.",
                query_embedding.len()
            )));
        }

        let chunk_count: i64 =
            self.conn()
                .query_row("SELECT COUNT(*) FROM chunk_embeddings", [], |row| row.get(0))?;
        if chunk_count <= 0 {
            return Ok(Vec::new());
        }

        let has_filters = filters.folder_id.is_some()
            || filters.tag_id.is_some()
            || filters.session_id.is_some()
            || filters.from_date.is_some()
            || filters.to_date.is_some();

        let requested_k = if has_filters {
            // `clamp` panics when min > max: keep both bounds ≤ 500.
            let floor = top_k.min(500);
            top_k.saturating_mul(8).clamp(floor, 500)
        } else {
            top_k.clamp(1, 100)
        };
        let k = i64::try_from(requested_k).unwrap_or(50).min(chunk_count);

        let blob = encode_f32_le_bytes(query_embedding);
        let mut bind_values: Vec<Value> = vec![Value::Blob(blob), Value::Integer(k)];
        let mut extra_clauses: Vec<String> = Vec::new();

        if let Some(folder_id) = &filters.folder_id {
            bind_values.push(Value::Text(folder_id.clone()));
            extra_clauses.push(format!("sess.folder_id = ?{}", bind_values.len()));
        }

        if let Some(session_id) = &filters.session_id {
            bind_values.push(Value::Text(session_id.clone()));
            extra_clauses.push(format!("c.session_id = ?{}", bind_values.len()));
        }

        if let Some(tag_id) = &filters.tag_id {
            bind_values.push(Value::Text(tag_id.clone()));
            extra_clauses.push(format!(
                "EXISTS (SELECT 1 FROM session_tags st WHERE st.session_id = sess.id AND st.tag_id = ?{})",
                bind_values.len()
            ));
        }

        if let Some(from_date) = &filters.from_date {
            bind_values.push(Value::Text(from_date.clone()));
            extra_clauses.push(format!("sess.started_at >= ?{}", bind_values.len()));
        }

        if let Some(to_date) = &filters.to_date {
            bind_values.push(Value::Text(to_date.clone()));
            extra_clauses.push(format!("sess.started_at <= ?{}", bind_values.len()));
        }

        let extra_where = if extra_clauses.is_empty() {
            String::new()
        } else {
            format!("AND {}", extra_clauses.join(" AND "))
        };

        let sql = format!(
            "
            WITH knn AS (
                SELECT chunk_id, distance
                FROM chunk_embeddings
                WHERE embedding MATCH ?1 AND k = ?2
            )
            SELECT knn.chunk_id, c.session_id, sess.title, sess.started_at,
                   c.start_ms, c.end_ms, c.text, knn.distance
            FROM knn
            INNER JOIN chunks c ON c.id = knn.chunk_id
            INNER JOIN sessions sess ON sess.id = c.session_id
            WHERE sess.deleted_at IS NULL
            {extra_where}
            ORDER BY knn.distance ASC
            "
        );

        let mut stmt = self.conn().prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(bind_values.iter()), |row| {
            let start_ms: i64 = row.get(4)?;
            let end_ms: i64 = row.get(5)?;
            Ok(FilteredVectorHit {
                chunk_id: row.get(0)?,
                session_id: row.get(1)?,
                session_title: row.get(2)?,
                session_started_at: row.get(3)?,
                start_ms: u64::try_from(start_ms.max(0)).unwrap_or(0),
                end_ms: u64::try_from(end_ms.max(0)).unwrap_or(0),
                text: row.get(6)?,
                distance: row.get(7)?,
            })
        })?;

        let mut hits = Vec::new();
        for row in rows {
            hits.push(row?);
            if hits.len() >= top_k {
                break;
            }
        }
        Ok(hits)
    }
}

/// Combines ranked lexical and semantic IDs using Reciprocal Rank Fusion (`1 / (60 + rank)`).
pub fn reciprocal_rank_fusion<K>(lexical_ids: &[K], vector_ids: &[K]) -> Vec<(K, f64)>
where
    K: Eq + std::hash::Hash + Clone,
{
    const RRF_K: f64 = 60.0;
    let mut scores: HashMap<K, f64> = HashMap::new();

    for (idx, id) in lexical_ids.iter().enumerate() {
        let score = 1.0 / (RRF_K + (idx as f64) + 1.0);
        *scores.entry(id.clone()).or_insert(0.0) += score;
    }

    for (idx, id) in vector_ids.iter().enumerate() {
        let score = 1.0 / (RRF_K + (idx as f64) + 1.0);
        *scores.entry(id.clone()).or_insert(0.0) += score;
    }

    let mut ranked: Vec<(K, f64)> = scores.into_iter().collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
    ranked
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::db::sessions::{CreateSessionInput, NewSegmentInput};

    #[test]
    fn rag_query_uses_or_over_meaningful_terms() {
        let q = sanitize_fts5_any_terms("¿Qué se decidió sobre el presupuesto?");
        assert_eq!(q, "\"decidió\"* OR \"presupuesto\"*");
        assert_eq!(sanitize_fts5_any_terms("¿y eso?"), "");
        // Quotes cannot break out of the FTS5 string literal.
        assert!(!sanitize_fts5_any_terms("pre\"supuesto").contains("\"\"\""));
    }

    #[test]
    fn fts5_search_under_50ms_over_10000_spanish_segments() {
        let mut db = Database::open_in_memory().expect("open memory db");
        let session = db
            .create_session(&CreateSessionInput {
                title: "Benchmark 10k".to_string(),
                capture_mode: "dual".to_string(),
                source_app: None,
                stt_model: "whisper-small".to_string(),
                stt_engine: "whisper.cpp".to_string(),
                language: "es".to_string(),
                audio_path: None,
                folder_id: None,
            })
            .expect("create benchmark session");

        let mut batch = Vec::with_capacity(10_000);
        for idx in 0..10_000_u64 {
            let text = if idx == 4_321 || idx == 8_765 {
                format!("Acta de reunión extraordinaria sobre arquitectura vectorial número {idx}.")
            } else {
                format!("Seguimiento operativo rutinario del servicio de audio en Windows iteración {idx}.")
            };
            batch.push(NewSegmentInput {
                speaker_label: if idx % 2 == 0 { "Yo" } else { "Interlocutores" }.to_string(),
                channel: if idx % 2 == 0 { "mic" } else { "loopback" }.to_string(),
                start_ms: idx * 1_000,
                end_ms: (idx + 1) * 1_000,
                text,
                confidence: None,
            });
        }

        let inserted = db
            .insert_segments_batch(&session.id, &batch)
            .expect("insert 10000 segments");
        assert_eq!(inserted, 10_000);

        // Query without accent ("reunion") must match "reunión" and run in < 50 ms.
        let started = Instant::now();
        let hits = db
            .search_segments_fts("reunion vectorial", &SearchFilters::default())
            .expect("fts5 search succeeds");
        let elapsed_ms = started.elapsed().as_millis();

        assert_eq!(hits.len(), 2, "expected exact 2 matching hits");
        assert!(hits[0].snippet.contains("[[") && hits[0].snippet.contains("]]"));
        assert!(
            elapsed_ms < 50,
            "FTS5 search over 10,000 segments took {elapsed_ms} ms (>= 50 ms budget)"
        );
    }

    #[test]
    fn sqlite_vec_inserts_and_queries_384d_embeddings_with_rrf() {
        let mut db = Database::open_in_memory().expect("open memory db");
        let session = db
            .create_session(&CreateSessionInput {
                title: "Sesión vectorial".to_string(),
                capture_mode: "micOnly".to_string(),
                source_app: None,
                stt_model: "parakeet".to_string(),
                stt_engine: "sherpa-onnx".to_string(),
                language: "es".to_string(),
                audio_path: None,
                folder_id: None,
            })
            .expect("create session");

        db.conn()
            .execute(
                "
                INSERT INTO chunks (id, session_id, chunk_index, start_ms, end_ms, text, embedding_model, embedding_dim, created_at)
                VALUES (1, ?1, 0, 0, 5000, 'Presupuesto anual aprobado', 'local-e5', 384, '2026-01-01T00:00:00Z'),
                       (2, ?1, 1, 5000, 10000, 'Configuración de WASAPI loopback', 'local-e5', 384, '2026-01-01T00:00:00Z')
                ",
                params![session.id],
            )
            .expect("insert chunks");

        let mut emb1 = vec![0.0_f32; DEFAULT_EMBEDDING_DIM];
        emb1[0] = 1.0;
        let mut emb2 = vec![0.0_f32; DEFAULT_EMBEDDING_DIM];
        emb2[1] = 1.0;

        db.upsert_chunk_embedding(1, &emb1).expect("upsert vec 1");
        db.upsert_chunk_embedding(2, &emb2).expect("upsert vec 2");

        let mut query = vec![0.0_f32; DEFAULT_EMBEDDING_DIM];
        query[0] = 0.99;
        query[1] = 0.05;

        let nearest = db
            .search_chunks_vector(&query, 2)
            .expect("vector knn succeeds");
        assert_eq!(nearest.len(), 2);
        assert_eq!(nearest[0].chunk_id, 1);
        assert!(nearest[0].distance < nearest[1].distance);

        let fused = reciprocal_rank_fusion(&[2_i64, 1], &[1_i64, 2]);
        assert_eq!(fused.len(), 2);
    }
}

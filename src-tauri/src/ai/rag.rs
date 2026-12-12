use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::{Arc, Mutex};

use crate::ai::embeddings::EmbeddingProvider;
use crate::db::rag::{RagCitation, StoredChunkInput};
use crate::db::search::{reciprocal_rank_fusion, SearchFilters};
use crate::db::sessions::SessionDetail;
use crate::db::Database;
use crate::error::AppError;
use crate::export::format_hms;

#[derive(Debug, Clone)]
pub struct SessionChunkDraft {
    pub chunk_index: usize,
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

#[derive(Debug, Clone, Eq, PartialEq, Hash)]
struct BucketKey {
    session_id: String,
    bucket: u64,
}

struct CandidateRecord {
    session_id: String,
    session_title: String,
    start_ms: u64,
    end_ms: u64,
    excerpt: String,
    has_lexical: bool,
    has_semantic: bool,
}

/// Groups chronological session segments and notes into overlapping chunks tailored for RAG.
pub fn chunk_session_segments(
    detail: &SessionDetail,
    max_chars: usize,
    overlap_chars: usize,
) -> Vec<SessionChunkDraft> {
    let eff_max = max_chars.max(200);
    let eff_overlap = overlap_chars.min(eff_max / 2);

    if detail.segments.is_empty() && detail.notes.is_empty() {
        return Vec::new();
    }

    let mut entries: Vec<(u64, u64, String)> = Vec::new();
    for seg in &detail.segments {
        let text = seg.text.trim();
        if text.is_empty() {
            continue;
        }
        entries.push((
            seg.start_ms,
            seg.end_ms.max(seg.start_ms),
            format!("[{}] {}: {}", format_hms(seg.start_ms), seg.speaker_label, text),
        ));
    }

    for note in &detail.notes {
        let content = note.content.trim();
        if content.is_empty() {
            continue;
        }
        entries.push((
            note.timestamp_ms,
            note.timestamp_ms,
            format!("[{}] [Nota]: {}", format_hms(note.timestamp_ms), content),
        ));
    }

    entries.sort_by_key(|(start_ms, _, _)| *start_ms);

    let mut chunks = Vec::new();
    let mut idx = 0_usize;

    while idx < entries.len() {
        let mut current_len = 0_usize;
        let mut end_idx = idx;
        let mut buf = String::new();
        let start_ms = entries[idx].0;
        let mut end_ms = entries[idx].1;

        while end_idx < entries.len() {
            let line = &entries[end_idx].2;
            let added = line.chars().count() + 1;
            if !buf.is_empty() && current_len + added > eff_max {
                break;
            }
            if !buf.is_empty() {
                buf.push('\n');
            }
            buf.push_str(line);
            current_len += added;
            end_ms = end_ms.max(entries[end_idx].1);
            end_idx += 1;
        }

        if end_idx == idx {
            buf = entries[idx].2.chars().take(eff_max).collect();
            end_idx += 1;
        }

        chunks.push(SessionChunkDraft {
            chunk_index: chunks.len(),
            start_ms,
            end_ms,
            text: buf,
        });

        if end_idx >= entries.len() {
            break;
        }

        // Backtrack a few entries so consecutive chunks overlap cleanly (~overlap_chars).
        let mut backtrack_chars = 0_usize;
        let mut next_idx = end_idx;
        while next_idx > idx + 1 && backtrack_chars < eff_overlap {
            next_idx -= 1;
            backtrack_chars += entries[next_idx].2.chars().count() + 1;
        }
        idx = if next_idx > idx { next_idx } else { end_idx };
    }

    chunks
}

/// Runs hybrid retrieval combining FTS5 lexical matches and `sqlite-vec` semantic KNN via RRF.
pub fn hybrid_retrieve(
    db: &Database,
    query: &str,
    query_embedding: Option<&[f32]>,
    filters: &SearchFilters,
    top_k: usize,
) -> Result<Vec<RagCitation>, AppError> {
    let fetch_k = (top_k.saturating_mul(3)).clamp(10, 80);
    let mut lexical_filters = filters.clone();
    lexical_filters.limit = Some(fetch_k);

    let lexical_hits = db.search_segments_fts_any(query, &lexical_filters)?;
    let semantic_hits = match query_embedding {
        Some(emb) => db.search_chunks_vector_filtered(emb, filters, fetch_k)?,
        None => Vec::new(),
    };

    let mut candidates: HashMap<BucketKey, CandidateRecord> = HashMap::new();
    let mut lexical_keys = Vec::new();
    let mut semantic_keys = Vec::new();

    for hit in lexical_hits {
        let key = BucketKey {
            session_id: hit.session_id.clone(),
            bucket: hit.start_ms / 15_000,
        };
        if !lexical_keys.contains(&key) {
            lexical_keys.push(key.clone());
        }
        candidates
            .entry(key)
            .and_modify(|existing| {
                existing.has_lexical = true;
            })
            .or_insert_with(|| CandidateRecord {
                session_id: hit.session_id,
                session_title: hit.session_title,
                start_ms: hit.start_ms,
                end_ms: hit.end_ms,
                excerpt: format!("{}: {}", hit.speaker_label, hit.text),
                has_lexical: true,
                has_semantic: false,
            });
    }

    for hit in semantic_hits {
        let key = BucketKey {
            session_id: hit.session_id.clone(),
            bucket: hit.start_ms / 15_000,
        };
        if !semantic_keys.contains(&key) {
            semantic_keys.push(key.clone());
        }
        candidates
            .entry(key)
            .and_modify(|existing| {
                existing.has_semantic = true;
                if hit.text.len() > existing.excerpt.len() {
                    existing.excerpt = hit.text.clone();
                    existing.start_ms = hit.start_ms;
                    existing.end_ms = hit.end_ms;
                }
            })
            .or_insert_with(|| CandidateRecord {
                session_id: hit.session_id,
                session_title: hit.session_title,
                start_ms: hit.start_ms,
                end_ms: hit.end_ms,
                excerpt: hit.text,
                has_lexical: false,
                has_semantic: true,
            });
    }

    let fused = reciprocal_rank_fusion(&lexical_keys, &semantic_keys);
    let mut citations = Vec::with_capacity(top_k.min(fused.len()));

    for (key, score) in fused.into_iter().take(top_k) {
        if let Some(rec) = candidates.remove(&key) {
            let timestamp_label = format_hms(rec.start_ms);
            let citation_tag = format!("[{} | {}]", rec.session_title, timestamp_label);
            let match_source = match rec.has_hybrid_source() {
                (true, true) => "hybrid",
                (true, false) => "lexical",
                (false, true) => "semantic",
                (false, false) => "hybrid",
            };
            citations.push(RagCitation {
                session_id: rec.session_id,
                session_title: rec.session_title,
                start_ms: rec.start_ms,
                end_ms: rec.end_ms,
                timestamp_label,
                citation_tag,
                excerpt: rec.excerpt,
                score,
                match_source: match_source.to_string(),
            });
        }
    }

    Ok(citations)
}

impl CandidateRecord {
    fn has_hybrid_source(&self) -> (bool, bool) {
        (self.has_lexical, self.has_semantic)
    }
}

/// Formats retrieved RAG fragments as numbered context blocks for LLM prompting.
pub fn format_rag_context_blocks(citations: &[RagCitation]) -> String {
    if citations.is_empty() {
        return "No se encontraron fragmentos relevantes para los filtros actuales.".to_string();
    }
    let mut out = String::new();
    for (idx, cite) in citations.iter().enumerate() {
        let _ = writeln!(
            out,
            "### Fuente {}: {} ({})\n{}\n",
            idx + 1,
            cite.citation_tag,
            cite.match_source,
            cite.excerpt.trim()
        );
    }
    out
}

/// Chunks one session, generates embeddings, updates vector dimension if safe, and stores in SQLite.
pub async fn index_session_with_provider(
    db_arc: &Arc<Mutex<Database>>,
    session_id: &str,
    provider: &dyn EmbeddingProvider,
    max_chars: usize,
    overlap_chars: usize,
    allow_reset_dim_if_empty: bool,
) -> Result<(usize, usize), AppError> {
    let detail = {
        let db = db_arc
            .lock()
            .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
        db.get_session_detail(session_id)?
    };

    let drafts = chunk_session_segments(&detail, max_chars, overlap_chars);
    if drafts.is_empty() {
        let mut db = db_arc
            .lock()
            .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
        let active_dim = db.get_active_embedding_dim()?;
        db.replace_session_chunks(session_id, &[], &provider.model_label(), active_dim)?;
        return Ok((0, active_dim));
    }

    let mut all_vectors: Vec<Vec<f32>> = Vec::with_capacity(drafts.len());
    for batch in drafts.chunks(16) {
        let texts: Vec<String> = batch.iter().map(|d| d.text.clone()).collect();
        let vecs = provider.embed_passages(&texts).await?;
        all_vectors.extend(vecs);
    }

    let dim = all_vectors.first().map(Vec::len).unwrap_or(384);
    let stored: Vec<StoredChunkInput> = drafts
        .into_iter()
        .zip(all_vectors)
        .map(|(draft, embedding)| StoredChunkInput {
            chunk_index: draft.chunk_index,
            start_ms: draft.start_ms,
            end_ms: draft.end_ms,
            text: draft.text,
            embedding,
        })
        .collect();

    let model_label = provider.model_label();
    let count = {
        let mut db = db_arc
            .lock()
            .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
        let active_dim = db.get_active_embedding_dim()?;
        if active_dim != dim {
            let stats = db.get_rag_index_stats()?;
            if stats.total_chunks == 0 || allow_reset_dim_if_empty {
                db.reset_vector_index_for_dim(dim)?;
            }
        }
        db.replace_session_chunks(session_id, &stored, &model_label, dim)?
    };

    Ok((count, dim))
}

#[cfg(test)]
mod tests {
    use async_trait::async_trait;

    use super::*;
    use crate::ai::embeddings::l2_normalize;
    use crate::db::sessions::{CreateSessionInput, NewSegmentInput};

    struct ConceptSubspaceEmbedder;

    fn project_concept(text: &str) -> Vec<f32> {
        let lower = text.to_lowercase();
        let mut vec = vec![0.001_f32; 384];
        // Subspace 0: financial / Q4 budget concepts
        for kw in ["presupuesto", "coste", "financ", "trimestre", "q4", "partida", "invers"] {
            if lower.contains(kw) {
                vec[0] += 1.0;
            }
        }
        // Subspace 1: audio / WASAPI concepts
        for kw in ["wasapi", "audio", "micrófono", "loopback", "búfer", "muestra"] {
            if lower.contains(kw) {
                vec[1] += 1.0;
            }
        }
        // Subspace 2: hiring / HR concepts
        for kw in ["contrat", "candidat", "entrevista", "salario", "equipo"] {
            if lower.contains(kw) {
                vec[2] += 1.0;
            }
        }
        l2_normalize(&mut vec);
        vec
    }

    #[async_trait]
    impl EmbeddingProvider for ConceptSubspaceEmbedder {
        fn model_label(&self) -> String {
            "test:concept-384".to_string()
        }

        async fn embed_passages(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, AppError> {
            Ok(texts.iter().map(|t| project_concept(t)).collect())
        }

        async fn embed_query(&self, query: &str) -> Result<Vec<f32>, AppError> {
            Ok(project_concept(query))
        }
    }

    #[test]
    fn chunker_preserves_timestamps_overlap_and_session_notes() {
        let db = Database::open_in_memory().expect("db");
        let session = db
            .create_session(&CreateSessionInput {
                title: "Sesión Chunking".to_string(),
                capture_mode: "dual".to_string(),
                source_app: None,
                stt_model: "whisper-small".to_string(),
                stt_engine: "whisper.cpp".to_string(),
                language: "es".to_string(),
                audio_path: None,
                folder_id: None,
            })
            .expect("create session");

        for i in 0..8_u64 {
            db.insert_segment(
                &session.id,
                &NewSegmentInput {
                    speaker_label: "Yo".to_string(),
                    channel: "mic".to_string(),
                    start_ms: i * 10_000,
                    end_ms: (i + 1) * 10_000,
                    text: format!(
                        "Bloque narrativo número {i} con suficiente longitud para validar solapamiento entre fragmentos."
                    ),
                    confidence: None,
                },
            )
            .expect("insert seg");
        }
        db.create_note(&session.id, 35_000, "Marcador importante")
            .expect("create note");

        let detail = db.get_session_detail(&session.id).expect("detail");
        let chunks = chunk_session_segments(&detail, 260, 90);
        assert!(chunks.len() >= 3);
        assert!(chunks.iter().any(|c| c.text.contains("Marcador importante")));
        for win in chunks.windows(2) {
            assert!(win[0].start_ms <= win[1].start_ms);
        }
    }

    #[test]
    fn multi_session_hybrid_rag_retrieves_relevant_session_and_timestamp() {
        let rt = tokio::runtime::Runtime::new().expect("tokio");
        rt.block_on(async {
            let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));

            let (f_fin, f_tech, tag_q4, s_budget_id, _s_audio_id, s_hr_id) = {
                let guard = db.lock().expect("lock");
                let f_fin = guard
                    .create_folder("Finanzas", None, None, None)
                    .expect("folder fin");
                let f_tech = guard
                    .create_folder("Ingeniería", None, None, None)
                    .expect("folder tech");
                let tag_q4 = guard.create_or_get_tag("Q4", None).expect("tag");

                let s1 = guard
                    .create_session(&CreateSessionInput {
                        title: "Reunión de Presupuesto Q4".to_string(),
                        capture_mode: "dual".to_string(),
                        source_app: Some("Teams".to_string()),
                        stt_model: "whisper-small".to_string(),
                        stt_engine: "whisper.cpp".to_string(),
                        language: "es".to_string(),
                        audio_path: None,
                        folder_id: Some(f_fin.id.clone()),
                    })
                    .expect("s1");
                guard
                    .insert_segment(
                        &s1.id,
                        &NewSegmentInput {
                            speaker_label: "Yo".to_string(),
                            channel: "mic".to_string(),
                            start_ms: 5_000,
                            end_ms: 10_000,
                            text: "Bienvenida inicial, saludos del equipo conectado y repaso general del orden del día antes de entrar en los puntos principales.".to_string(),
                            confidence: None,
                        },
                    )
                    .expect("s1 seg0");
                guard
                    .insert_segment(
                        &s1.id,
                        &NewSegmentInput {
                            speaker_label: "Directora".to_string(),
                            channel: "loopback".to_string(),
                            start_ms: 65_000,
                            end_ms: 75_000,
                            text: "Aprobamos ampliar la partida de inversión de cierre anual en 40.000 euros.".to_string(),
                            confidence: None,
                        },
                    )
                    .expect("s1 seg1");

                let s2 = guard
                    .create_session(&CreateSessionInput {
                        title: "Arquitectura de Audio WASAPI".to_string(),
                        capture_mode: "dual".to_string(),
                        source_app: None,
                        stt_model: "parakeet".to_string(),
                        stt_engine: "sherpa-onnx".to_string(),
                        language: "es".to_string(),
                        audio_path: None,
                        folder_id: Some(f_tech.id.clone()),
                    })
                    .expect("s2");
                guard
                    .insert_segment(
                        &s2.id,
                        &NewSegmentInput {
                            speaker_label: "Yo".to_string(),
                            channel: "mic".to_string(),
                            start_ms: 20_000,
                            end_ms: 30_000,
                            text: "El búfer de loopback WASAPI captura muestras sin bloqueo.".to_string(),
                            confidence: None,
                        },
                    )
                    .expect("s2 seg0");

                let s3 = guard
                    .create_session(&CreateSessionInput {
                        title: "Planificación de Contratación".to_string(),
                        capture_mode: "micOnly".to_string(),
                        source_app: None,
                        stt_model: "whisper-small".to_string(),
                        stt_engine: "whisper.cpp".to_string(),
                        language: "es".to_string(),
                        audio_path: None,
                        folder_id: Some(f_tech.id.clone()),
                    })
                    .expect("s3");
                guard
                    .insert_segment(
                        &s3.id,
                        &NewSegmentInput {
                            speaker_label: "Yo".to_string(),
                            channel: "mic".to_string(),
                            start_ms: 42_000,
                            end_ms: 50_000,
                            text: "Programamos tres entrevistas para candidatos del equipo backend.".to_string(),
                            confidence: None,
                        },
                    )
                    .expect("s3 seg0");

                (f_fin, f_tech, tag_q4, s1.id, s2.id, s3.id)
            };

            {
                let mut guard = db.lock().expect("lock mut");
                guard
                    .set_session_tags(&s_budget_id, std::slice::from_ref(&tag_q4.id))
                    .expect("tag s1");
            }

            let embedder = ConceptSubspaceEmbedder;
            for sid in [&s_budget_id, &_s_audio_id, &s_hr_id] {
                index_session_with_provider(&db, sid, &embedder, 180, 30, true)
                    .await
                    .expect("index session");
            }

            // Semantic query without exact word match to "partida de inversión"
            let q_emb = embedder
                .embed_query("costes financieros del cuarto trimestre")
                .await
                .expect("embed query");

            let guard = db.lock().expect("lock");
            let hits = hybrid_retrieve(
                &guard,
                "costes financieros del cuarto trimestre",
                Some(&q_emb),
                &SearchFilters::default(),
                5,
            )
            .expect("hybrid retrieve");

            assert!(!hits.is_empty());
            assert_eq!(hits[0].session_id, s_budget_id);
            assert_eq!(hits[0].session_title, "Reunión de Presupuesto Q4");
            assert_eq!(hits[0].start_ms, 65_000);
            assert_eq!(hits[0].timestamp_label, "00:01:05");
            assert_eq!(hits[0].citation_tag, "[Reunión de Presupuesto Q4 | 00:01:05]");

            // Folder filter restricts results strictly to Ingeniería
            let tech_hits = hybrid_retrieve(
                &guard,
                "costes financieros del cuarto trimestre",
                Some(&q_emb),
                &SearchFilters {
                    folder_id: Some(f_tech.id),
                    ..Default::default()
                },
                5,
            )
            .expect("filtered retrieve");
            assert!(tech_hits.iter().all(|h| h.session_id != s_budget_id));

            // Tag filter restricts results strictly to Q4
            let tag_hits = hybrid_retrieve(
                &guard,
                "partida",
                Some(&q_emb),
                &SearchFilters {
                    folder_id: Some(f_fin.id),
                    tag_id: Some(tag_q4.id),
                    ..Default::default()
                },
                5,
            )
            .expect("tag retrieve");
            assert!(!tag_hits.is_empty());
            assert!(tag_hits.iter().all(|h| h.session_id == s_budget_id));
            assert_eq!(tag_hits[0].start_ms, 65_000);
        });
    }
}

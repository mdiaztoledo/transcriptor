use std::sync::atomic::Ordering;
use std::sync::Arc;

use serde::Serialize;
use tauri::{AppHandle, Emitter, State};

use crate::ai::embeddings::{build_embedding_provider, EmbeddingProviderKind};
use crate::ai::rag::{format_rag_context_blocks, hybrid_retrieve, index_session_with_provider};
use crate::ai::{
    provider_for_kind, AiStreamDeltaEvent, AiStreamDoneEvent, AiStreamErrorEvent, ChatMessage,
    ChatRequest, ChatRole, ProviderKind,
};
use crate::commands::system::AppState;
use crate::db::rag::{
    EmbeddingSettingsRecord, GlobalChatMessageRecord, RagCitation, RagIndexStats,
    SaveEmbeddingSettingsInput,
};
use crate::db::search::SearchFilters;
use crate::error::AppError;
use crate::security::keyring as secret_store;

const GLOBAL_CHAT_STREAM_SESSION_ID: &str = "__global__";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RagReindexProgressEvent {
    pub current: usize,
    pub total: usize,
    pub session_title: String,
    pub chunks_indexed: usize,
    pub status: String,
    pub error: Option<String>,
}

fn resolve_embedding_api_key(settings: &EmbeddingSettingsRecord) -> Result<Option<String>, AppError> {
    if let Some(key) = secret_store::get_embedding_api_key()? {
        return Ok(Some(key));
    }
    if let Some(pid) = settings.profile_id.as_deref() {
        return secret_store::get_api_key(pid);
    }
    Ok(None)
}

#[tauri::command]
pub fn get_embedding_settings(state: State<'_, AppState>) -> Result<EmbeddingSettingsRecord, AppError> {
    let db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
    db.get_embedding_settings()
}

#[tauri::command]
pub fn save_embedding_settings(
    state: State<'_, AppState>,
    input: SaveEmbeddingSettingsInput,
    api_key: Option<String>,
    clear_api_key: Option<bool>,
) -> Result<EmbeddingSettingsRecord, AppError> {
    let kind = EmbeddingProviderKind::parse(&input.provider_kind)?;
    let normalized = SaveEmbeddingSettingsInput {
        provider_kind: kind.as_str().to_string(),
        ..input
    };

    if clear_api_key == Some(true) {
        secret_store::delete_embedding_api_key()?;
    } else if let Some(key) = api_key.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
        secret_store::store_embedding_api_key(key)?;
    }

    let db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
    db.save_embedding_settings(&normalized)
}

#[tauri::command]
pub fn get_rag_index_stats(state: State<'_, AppState>) -> Result<RagIndexStats, AppError> {
    let db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
    db.get_rag_index_stats()
}

#[tauri::command]
pub async fn index_single_session(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<RagIndexStats, AppError> {
    let settings = {
        let db = state
            .db
            .lock()
            .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
        db.get_embedding_settings()?
    };

    let api_key = resolve_embedding_api_key(&settings)?;
    let provider = build_embedding_provider(
        &settings,
        api_key,
        &state.models_dir,
        &state.registry_path,
    )?;

    let db_arc = Arc::clone(&state.db);
    index_session_with_provider(
        &db_arc,
        &session_id,
        provider.as_ref(),
        settings.chunk_max_chars,
        settings.chunk_overlap_chars,
        false,
    )
    .await?;

    let db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
    db.get_rag_index_stats()
}

#[tauri::command]
pub async fn reindex_all_sessions(
    app: AppHandle,
    state: State<'_, AppState>,
    force_reset: Option<bool>,
) -> Result<RagIndexStats, AppError> {
    let (settings, sessions) = {
        let db = state
            .db
            .lock()
            .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
        let settings = db.get_embedding_settings()?;
        // Every session with text, not just the first page of the list.
        let sessions = db.all_indexable_sessions()?;
        (settings, sessions)
    };

    let api_key = resolve_embedding_api_key(&settings)?;
    let provider = build_embedding_provider(
        &settings,
        api_key,
        &state.models_dir,
        &state.registry_path,
    )?;

    let total = sessions.len();
    let db_arc = Arc::clone(&state.db);

    if total > 0 {
        let probe = provider.embed_query("dimension probe").await?;
        let dim = probe.len();
        let mut db = db_arc
            .lock()
            .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
        if force_reset.unwrap_or(false) || db.get_active_embedding_dim()? != dim {
            db.reset_vector_index_for_dim(dim)?;
        }
    }

    let mut total_chunks_indexed = 0_usize;
    // One failing session (a network blip, an odd transcript) must not leave the rest
    // of a freshly wiped index empty: report it and carry on with the others.
    let mut failed: Vec<String> = Vec::new();

    for (idx, sess) in sessions.iter().enumerate() {
        let _ = app.emit(
            "rag:reindex-progress",
            RagReindexProgressEvent {
                current: idx,
                total,
                session_title: sess.1.clone(),
                chunks_indexed: total_chunks_indexed,
                status: "running".to_string(),
                error: None,
            },
        );

        let (chunks_cnt, _dim) = match index_session_with_provider(
            &db_arc,
            &sess.0,
            provider.as_ref(),
            settings.chunk_max_chars,
            settings.chunk_overlap_chars,
            false,
        )
        .await
        {
            Ok(res) => res,
            Err(err) => {
                let _ = app.emit(
                    "rag:reindex-progress",
                    RagReindexProgressEvent {
                        current: idx,
                        total,
                        session_title: sess.1.clone(),
                        chunks_indexed: total_chunks_indexed,
                        status: "error".to_string(),
                        error: Some(err.to_string()),
                    },
                );
                failed.push(format!("{}: {err}", sess.1));
                continue;
            }
        };

        total_chunks_indexed = total_chunks_indexed.saturating_add(chunks_cnt);
    }

    let _ = app.emit(
        "rag:reindex-progress",
        RagReindexProgressEvent {
            current: total,
            total,
            session_title: String::new(),
            chunks_indexed: total_chunks_indexed,
            status: if failed.is_empty() { "completed".to_string() } else { "error".to_string() },
            error: (!failed.is_empty()).then(|| {
                format!(
                    "{} de {total} sesiones no se pudieron indexar (las demás sí): {}",
                    failed.len(),
                    failed.iter().take(5).cloned().collect::<Vec<_>>().join(" · ")
                )
            }),
        },
    );

    let db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
    db.get_rag_index_stats()
}

#[tauri::command]
pub async fn search_hybrid_rag(
    state: State<'_, AppState>,
    query: String,
    filters: Option<SearchFilters>,
    top_k: Option<usize>,
) -> Result<Vec<RagCitation>, AppError> {
    let clean_q = query.trim().to_string();
    if clean_q.is_empty() {
        return Ok(Vec::new());
    }

    let (settings, total_chunks) = {
        let db = state
            .db
            .lock()
            .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
        let stats = db.get_rag_index_stats()?;
        (db.get_embedding_settings()?, stats.total_chunks)
    };

    let query_vec = if total_chunks > 0 {
        let api_key = resolve_embedding_api_key(&settings).ok().flatten();
        if let Ok(provider) = build_embedding_provider(
            &settings,
            api_key,
            &state.models_dir,
            &state.registry_path,
        ) {
            provider.embed_query(&clean_q).await.ok()
        } else {
            None
        }
    } else {
        None
    };

    let db_arc = Arc::clone(&state.db);
    let eff_filters = filters.unwrap_or_default();
    let k = top_k.unwrap_or(15).clamp(1, 50);

    tokio::task::spawn_blocking(move || {
        let db = db_arc
            .lock()
            .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
        hybrid_retrieve(&db, &clean_q, query_vec.as_deref(), &eff_filters, k)
    })
    .await
    .map_err(|err| AppError::Ai(format!("Error en búsqueda híbrida ({err}).")))?
}

#[tauri::command]
pub fn list_global_rag_messages(
    state: State<'_, AppState>,
) -> Result<Vec<GlobalChatMessageRecord>, AppError> {
    let db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
    db.list_global_chat_messages()
}

#[tauri::command]
pub fn clear_global_rag_chat(state: State<'_, AppState>) -> Result<(), AppError> {
    let db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
    db.clear_global_chat_messages()
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn stream_global_rag_chat(
    app: AppHandle,
    state: State<'_, AppState>,
    request_id: String,
    profile_id: String,
    user_message: String,
    filters: Option<SearchFilters>,
    top_k: Option<usize>,
) -> Result<GlobalChatMessageRecord, AppError> {
    let clean_msg = user_message.trim().to_string();
    if clean_msg.is_empty() {
        return Err(AppError::Ai(
            "Escribe una pregunta antes de consultar a la base de conocimiento.".to_string(),
        ));
    }

    let (profile, history, emb_settings, stats, persisted_user_msg) = {
        let db = state
            .db
            .lock()
            .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;

        let profile = db.get_ai_profile(&profile_id)?;
        if profile.model.trim().is_empty() {
            return Err(AppError::Ai(
                "El perfil de IA seleccionado no tiene un modelo configurado.".to_string(),
            ));
        }

        let history = db.list_global_chat_messages()?;
        let emb_settings = db.get_embedding_settings()?;
        let stats = db.get_rag_index_stats()?;
        let user_msg = db.insert_global_chat_message(
            "user",
            &clean_msg,
            &[],
            Some(profile.id.clone()),
            Some(profile.model.clone()),
        )?;

        (profile, history, emb_settings, stats, user_msg)
    };

    let query_vec = if stats.total_chunks > 0 {
        let emb_key = resolve_embedding_api_key(&emb_settings).ok().flatten();
        if let Ok(provider) = build_embedding_provider(
            &emb_settings,
            emb_key,
            &state.models_dir,
            &state.registry_path,
        ) {
            provider.embed_query(&clean_msg).await.ok()
        } else {
            None
        }
    } else {
        None
    };

    let eff_filters = filters.unwrap_or_default();
    let retrieve_k = top_k.unwrap_or(8).clamp(1, 20);
    let citations = {
        let db = state
            .db
            .lock()
            .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
        hybrid_retrieve(&db, &clean_msg, query_vec.as_deref(), &eff_filters, retrieve_k)?
    };

    let rag_context = format_rag_context_blocks(&citations);
    let system_prompt = format!(
        "Eres un asistente de conocimiento corporativo en español que responde sobre múltiples sesiones transcritas.\n\
         Responde en Markdown claro y estructurado basándote exclusivamente en las fuentes recuperadas.\n\
         REGLA OBLIGATORIA DE CITAS: cada vez que afirmes un hecho o decisión proveniente de una fuente, incluye la cita exacta con el formato [Nombre de Sesión | HH:MM:SS] tal como aparece en la cabecera de la fuente.\n\
         Si las fuentes no contienen la respuesta, indícalo con claridad.\n\n\
         Fuentes recuperadas (búsqueda híbrida FTS5 + vectorial):\n{}",
        rag_context
    );

    let mut messages = Vec::new();
    messages.push(ChatMessage {
        role: ChatRole::System,
        content: system_prompt,
    });

    let recent_start = history.len().saturating_sub(10);
    for msg in history.into_iter().skip(recent_start) {
        let role = if msg.role == "assistant" {
            ChatRole::Assistant
        } else {
            ChatRole::User
        };
        messages.push(ChatMessage {
            role,
            content: msg.content,
        });
    }
    messages.push(ChatMessage {
        role: ChatRole::User,
        content: clean_msg,
    });

    let (profile, api_key) = crate::commands::ai::resolve_runtime_profile(&state, profile).await?;
    let kind = ProviderKind::parse(&profile.provider_kind)?;
    let chat_req = ChatRequest {
        base_url: profile.base_url.clone(),
        api_key,
        model: profile.model.clone(),
        messages,
        temperature: profile.temperature,
        max_tokens: profile.max_tokens,
        timeout_secs: profile.timeout_secs,
    };

    let cancel_flag = state.ai_streams.register(&request_id);
    let streams_ref = Arc::clone(&state.ai_streams);
    let db_arc = Arc::clone(&state.db);
    let req_id_task = request_id.clone();
    let prof_id = profile.id.clone();
    let model_name = profile.model.clone();

    tokio::spawn(async move {
        let provider = provider_for_kind(kind);
        let app_for_delta = app.clone();
        let req_delta = req_id_task.clone();

        let stream_res = provider
            .stream_chat(
                chat_req,
                Arc::clone(&cancel_flag),
                Box::new(move |delta| {
                    let _ = app_for_delta.emit(
                        "ai:stream-delta",
                        AiStreamDeltaEvent {
                            request_id: req_delta.clone(),
                            session_id: GLOBAL_CHAT_STREAM_SESSION_ID.to_string(),
                            delta: delta.to_string(),
                        },
                    );
                }),
            )
            .await;

        streams_ref.remove(&req_id_task);

        match stream_res {
            Ok(full_text) => {
                let was_cancelled = cancel_flag.load(Ordering::Acquire);
                let final_text = if full_text.trim().is_empty() && was_cancelled {
                    "[Consulta cancelada por el usuario]".to_string()
                } else {
                    full_text
                };

                if !final_text.trim().is_empty() {
                    if let Ok(db) = db_arc.lock() {
                        let _ = db.insert_global_chat_message(
                            "assistant",
                            &final_text,
                            &citations,
                            Some(prof_id),
                            Some(model_name),
                        );
                    }
                }

                let _ = app.emit(
                    "ai:stream-done",
                    AiStreamDoneEvent {
                        request_id: req_id_task,
                        session_id: GLOBAL_CHAT_STREAM_SESSION_ID.to_string(),
                        full_text: final_text,
                        output_id: None,
                        citations: Some(citations),
                    },
                );
            }
            Err(err) => {
                let _ = app.emit(
                    "ai:stream-error",
                    AiStreamErrorEvent {
                        request_id: req_id_task,
                        session_id: GLOBAL_CHAT_STREAM_SESSION_ID.to_string(),
                        message: err.to_string(),
                    },
                );
            }
        }
    });

    Ok(persisted_user_msg)
}

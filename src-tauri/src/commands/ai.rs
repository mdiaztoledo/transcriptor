use std::sync::atomic::Ordering;
use std::sync::Arc;

use serde::Serialize;
use tauri::{AppHandle, Emitter, State};

use crate::ai::embeddings::build_embedding_provider;
use crate::ai::prompts::render_user_prompt_with;
use crate::ai::rag::{format_rag_context_blocks, hybrid_retrieve};
use crate::ai::{
    build_session_context, provider_for_kind, AiContextOptions, AiStreamDeltaEvent,
    AiStreamDoneEvent, AiStreamErrorEvent, ChatMessage, ChatRequest, ChatRole,
    ConnectionTestResult, ProviderKind, SessionContextInfo,
};
use crate::commands::system::AppState;
use crate::db::ai::{
    AiProfileRecord, PromptTemplateRecord, SaveAiProfileInput, SavePromptTemplateInput,
    SessionAiOutputRecord, SessionChatMessageRecord,
};
use crate::db::search::SearchFilters;
use crate::db::sessions::UpdateSessionInput;
use crate::error::AppError;
use crate::security::keyring as secret_store;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionAiState {
    pub session_id: String,
    pub session_title: String,
    pub context_info: SessionContextInfo,
    pub outputs: Vec<SessionAiOutputRecord>,
    pub chat_messages: Vec<SessionChatMessageRecord>,
}

// --- AI Profiles ---

#[tauri::command]
pub fn list_ai_profiles(state: State<'_, AppState>) -> Result<Vec<AiProfileRecord>, AppError> {
    let db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
    db.list_ai_profiles()
}

#[tauri::command]
pub fn save_ai_profile(
    state: State<'_, AppState>,
    input: SaveAiProfileInput,
    api_key: Option<String>,
    clear_api_key: Option<bool>,
) -> Result<AiProfileRecord, AppError> {
    let kind = ProviderKind::parse(&input.provider_kind)?;
    let normalized = SaveAiProfileInput {
        provider_kind: kind.as_str().to_string(),
        ..input
    };

    let mut db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;

    let saved = db.save_ai_profile(&normalized)?;
    if clear_api_key == Some(true) {
        secret_store::delete_api_key(&saved.id)?;
    } else if let Some(key) = api_key.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
        secret_store::store_api_key(&saved.id, key)?;
    }

    db.get_ai_profile(&saved.id)
}

#[tauri::command]
pub fn delete_ai_profile(state: State<'_, AppState>, profile_id: String) -> Result<(), AppError> {
    let mut db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
    db.delete_ai_profile(&profile_id)
}

#[tauri::command]
pub async fn test_ai_profile_connection(
    profile_id: Option<String>,
    provider_kind: String,
    base_url: String,
    api_key: Option<String>,
    timeout_secs: Option<u64>,
) -> Result<ConnectionTestResult, AppError> {
    let kind = ProviderKind::parse(&provider_kind)?;
    let clean_url = base_url.trim().trim_end_matches('/').to_string();
    if clean_url.is_empty() {
        return Err(AppError::Ai(
            "Introduce una URL base válida antes de probar la conexión.".to_string(),
        ));
    }

    let explicit_key = api_key
        .as_deref()
        .map(str::trim)
        .filter(|k| !k.is_empty())
        .map(ToString::to_string);

    let effective_key = if explicit_key.is_some() {
        explicit_key
    } else if let Some(pid) = profile_id.as_deref().filter(|s| !s.trim().is_empty()) {
        secret_store::get_api_key(pid)?
    } else {
        None
    };

    let provider = provider_for_kind(kind);
    let models = provider
        .list_models(&clean_url, effective_key.as_deref(), timeout_secs.unwrap_or(30))
        .await?;

    let message = if models.is_empty() {
        format!(
            "Conexión establecida con {}, pero no devolvió modelos disponibles.",
            kind.display_name()
        )
    } else {
        format!(
            "Conexión correcta con {}: {} modelos detectados.",
            kind.display_name(),
            models.len()
        )
    };

    Ok(ConnectionTestResult {
        ok: true,
        models,
        message,
    })
}

/// Result of sending one tiny real request with the profile's own model and settings.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelProbeResult {
    pub ok: bool,
    /// What the user should read: success, or the reason and how to fix it.
    pub message: String,
    /// The model's short reply, as proof the round trip works.
    pub reply: Option<String>,
    /// Some providers only accept one temperature: when the requested one is refused
    /// and 1.0 works, this says so and the UI offers to apply it.
    pub suggested_temperature: Option<f32>,
    pub elapsed_ms: u64,
}

fn looks_like_temperature_refusal(err: &str) -> bool {
    let e = err.to_ascii_lowercase();
    e.contains("temperature") && (e.contains("support") || e.contains("only") || e.contains("unsupported") || e.contains("must be") || e.contains("invalid") || e.contains("not allowed"))
}

#[allow(clippy::too_many_arguments)]
/// Sends a tiny chat request with the model, temperature and token limit the profile
/// will really use, so a misconfiguration shows up when it is set up, not later in
/// the middle of a summary. Listing models (the connection test) does not prove that.
#[tauri::command]
pub async fn probe_ai_model(
    state: State<'_, AppState>,
    profile_id: Option<String>,
    provider_kind: String,
    base_url: String,
    model: String,
    api_key: Option<String>,
    temperature: f32,
    timeout_secs: Option<u64>,
) -> Result<ModelProbeResult, AppError> {
    let started = std::time::Instant::now();
    let kind = ProviderKind::parse(&provider_kind)?;
    let model = model.trim().to_string();
    if model.is_empty() {
        return Ok(ModelProbeResult {
            ok: false,
            message: "Elige o escribe un modelo antes de probarlo.".to_string(),
            reply: None,
            suggested_temperature: None,
            elapsed_ms: 0,
        });
    }
    let explicit_key = api_key.as_deref().map(str::trim).filter(|k| !k.is_empty()).map(ToString::to_string);
    let key = match explicit_key {
        Some(k) => Some(k),
        None => match profile_id.as_deref().filter(|s| !s.trim().is_empty()) {
            Some(pid) => secret_store::get_api_key(pid)?,
            None => None,
        },
    };
    let mut base = base_url.trim().trim_end_matches('/').to_string();
    // The built-in local engine is started on demand, like a real question would.
    if profile_id.as_deref() == Some(crate::ai::local_llm::LOCAL_PROFILE_ID) {
        let mut profile = {
            let db = state.db.lock().map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
            db.get_ai_profile(crate::ai::local_llm::LOCAL_PROFILE_ID)?
        };
        profile.model = model.clone();
        let (resolved, _) = resolve_runtime_profile(&state, profile).await?;
        base = resolved.base_url;
    }
    let request = |temp: f32| ChatRequest {
        base_url: base.clone(),
        api_key: key.clone(),
        model: model.clone(),
        messages: vec![ChatMessage { role: ChatRole::User, content: "Responde solo con la palabra: listo".to_string() }],
        temperature: temp,
        // Reasoning models spend tokens thinking before they answer: too small a limit
        // would look like a broken model. 256 is still a tiny, cheap question.
        max_tokens: 256,
        timeout_secs: timeout_secs.unwrap_or(60).clamp(10, 180),
    };
    let provider = provider_for_kind(kind);
    let first = provider
        .stream_chat(request(temperature), Arc::new(std::sync::atomic::AtomicBool::new(false)), Box::new(|_| {}))
        .await;
    let elapsed = |s: std::time::Instant| u64::try_from(s.elapsed().as_millis()).unwrap_or(u64::MAX);
    match first {
        Ok(text) => Ok(ModelProbeResult {
            ok: true,
            message: format!("El modelo responde correctamente ({:.1} s).", started.elapsed().as_secs_f32()),
            reply: Some(text.trim().chars().take(80).collect()),
            suggested_temperature: None,
            elapsed_ms: elapsed(started),
        }),
        Err(err) => {
            let text = err.to_string();
            // Common with recent cloud reasoning models: only the default temperature.
            if (temperature - 1.0).abs() > f32::EPSILON && looks_like_temperature_refusal(&text) {
                let retry = provider
                    .stream_chat(request(1.0), Arc::new(std::sync::atomic::AtomicBool::new(false)), Box::new(|_| {}))
                    .await;
                if let Ok(reply) = retry {
                    return Ok(ModelProbeResult {
                        ok: false,
                        message: format!(
                            "Este modelo no acepta la temperatura {temperature:.1}; con 1.0 sí funciona. Cámbiala a 1.0 para poder usarlo."
                        ),
                        reply: Some(reply.trim().chars().take(80).collect()),
                        suggested_temperature: Some(1.0),
                        elapsed_ms: elapsed(started),
                    });
                }
            }
            Ok(ModelProbeResult {
                ok: false,
                message: format!("El modelo no respondió: {text}"),
                reply: None,
                suggested_temperature: None,
                elapsed_ms: elapsed(started),
            })
        }
    }
}

#[cfg(test)]
mod probe_tests {
    use super::looks_like_temperature_refusal;
    use crate::ai::{provider_for_kind, ChatMessage, ChatRequest, ChatRole, ProviderKind};
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// A fake OpenAI endpoint that, like GPT-5 / o-series, only accepts temperature 1.
    /// Checks the real request/response path the probe relies on.
    #[test]
    fn a_model_that_only_accepts_temperature_one_is_detected() {
        let rt = tokio::runtime::Runtime::new().expect("rt");
        rt.block_on(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let addr = listener.local_addr().expect("addr");
            tokio::spawn(async move {
                loop {
                    let Ok((mut sock, _)) = listener.accept().await else { break };
                    let mut buf = vec![0_u8; 16_384];
                    let mut req = String::new();
                    loop {
                        match tokio::time::timeout(std::time::Duration::from_millis(200), sock.read(&mut buf)).await {
                            Ok(Ok(n)) if n > 0 => req.push_str(&String::from_utf8_lossy(&buf[..n])),
                            _ => break,
                        }
                        if let Some(i) = req.find("\r\n\r\n") {
                            let len = req[..i].lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0))).unwrap_or(0);
                            if req.len() >= i + 4 + len { break; }
                        }
                    }
                    let resp = if req.contains("\"temperature\":1.0") || req.contains("\"temperature\":1,") || req.contains("\"temperature\":1}") {
                        let sse = "data: {\"choices\":[{\"delta\":{\"content\":\"listo\"}}]}\n\ndata: [DONE]\n\n";
                        format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{sse}", sse.len())
                    } else {
                        let body = "{\"error\":{\"message\":\"Unsupported value: 'temperature' does not support 0.3 with this model. Only the default (1) value is supported.\",\"type\":\"invalid_request_error\"}}";
                        format!("HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
                    };
                    let _ = sock.write_all(resp.as_bytes()).await;
                }
            });
            let provider = provider_for_kind(ProviderKind::OpenAi);
            let req = |t: f32| ChatRequest {
                base_url: format!("http://{addr}/v1"),
                api_key: Some("sk-test".into()),
                model: "gpt-5".into(),
                messages: vec![ChatMessage { role: ChatRole::User, content: "hola".into() }],
                temperature: t,
                max_tokens: 16,
                timeout_secs: 10,
            };
            let err = provider.stream_chat(req(0.3), Arc::new(AtomicBool::new(false)), Box::new(|_| {})).await.expect_err("0.3 refused");
            assert!(looks_like_temperature_refusal(&err.to_string()), "{err}");
            let ok = provider.stream_chat(req(1.0), Arc::new(AtomicBool::new(false)), Box::new(|_| {})).await.expect("1.0 accepted");
            assert_eq!(ok.trim(), "listo");
        });
    }

    #[test]
    fn recognises_temperature_refusals_from_real_providers() {
        // OpenAI o-series / GPT-5 style
        assert!(looks_like_temperature_refusal(
            "OpenAI devolvió HTTP 400: Unsupported value: 'temperature' does not support 0.3 with this model. Only the default (1) value is supported."
        ));
        assert!(looks_like_temperature_refusal("invalid temperature: must be 1"));
        assert!(!looks_like_temperature_refusal("Autenticación rechazada (HTTP 401)"));
        assert!(!looks_like_temperature_refusal("Endpoint o modelo no encontrado (HTTP 404)"));
    }
}

// --- Prompt Templates ---

#[tauri::command]
pub fn list_prompt_templates(
    state: State<'_, AppState>,
) -> Result<Vec<PromptTemplateRecord>, AppError> {
    let db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
    db.list_prompt_templates()
}

#[tauri::command]
pub fn save_prompt_template(
    state: State<'_, AppState>,
    input: SavePromptTemplateInput,
) -> Result<PromptTemplateRecord, AppError> {
    let db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
    db.save_prompt_template(&input)
}

#[tauri::command]
pub fn delete_prompt_template(
    state: State<'_, AppState>,
    template_id: String,
) -> Result<(), AppError> {
    let db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
    db.delete_prompt_template(&template_id)
}

#[tauri::command]
pub fn reset_builtin_templates(
    state: State<'_, AppState>,
) -> Result<Vec<PromptTemplateRecord>, AppError> {
    let mut db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
    db.reset_builtin_prompt_templates()
}

// --- Session AI Workspace, Streaming Chat & Template Execution ---

#[tauri::command]
pub fn get_session_ai_state(
    state: State<'_, AppState>,
    session_id: String,
    profile_id: Option<String>,
) -> Result<SessionAiState, AppError> {
    let db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;

    let detail = db.get_session_detail(&session_id)?;
    let profile = match profile_id.as_deref().filter(|s| !s.trim().is_empty()) {
        Some(pid) => Some(db.get_ai_profile(pid)?),
        None => db.get_default_ai_profile()?,
    };

    let (context_window, max_tokens) = profile
        .as_ref()
        .map(|p| (p.context_window, p.max_tokens))
        .unwrap_or((32_768, 2_048));
    let (_ctx, context_info) = build_session_context(&detail, context_window, max_tokens);
    let outputs = db.list_session_ai_outputs(&session_id)?;
    let chat_messages = db.list_session_chat_messages(&session_id)?;

    Ok(SessionAiState {
        session_id,
        session_title: detail.session.title,
        context_info,
        outputs,
        chat_messages,
    })
}

#[tauri::command]
pub async fn stream_session_chat(
    app: AppHandle,
    state: State<'_, AppState>,
    request_id: String,
    session_id: String,
    profile_id: String,
    user_message: String,
    options: Option<AiContextOptions>,
) -> Result<SessionChatMessageRecord, AppError> {
    let opts = options.unwrap_or_default();
    let clean_msg = user_message.trim().to_string();
    if clean_msg.is_empty() {
        return Err(AppError::Ai(
            "Escribe una pregunta o instrucción antes de enviar.".to_string(),
        ));
    }

    let (profile, detail, history, persisted_user_msg, has_chunks, emb_settings, supporting) = {
        let db = state
            .db
            .lock()
            .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;

        let profile = db.get_ai_profile(&profile_id)?;
        if profile.model.trim().is_empty() {
            return Err(AppError::Ai(
                "El perfil seleccionado no tiene un modelo configurado.".to_string(),
            ));
        }
        let detail = db.get_session_detail(&session_id)?;
        let supporting = db.transcripts_for_ai(&session_id)?;
        let history = db.list_session_chat_messages(&session_id)?;
        let has_chunks = db.session_has_chunks(&session_id)?;
        let emb_settings = db.get_embedding_settings()?;
        let user_msg = db.insert_session_chat_message(
            &session_id,
            "user",
            &clean_msg,
            Some(profile.id.clone()),
            Some(profile.model.clone()),
        )?;
        (profile, detail, history, user_msg, has_chunks, emb_settings, supporting)
    };

    let (profile, api_key) = resolve_runtime_profile(&state, profile).await?;
    let kind = ProviderKind::parse(&profile.provider_kind)?;
    let (mut transcript_block, ctx_info) =
        build_session_context(&detail, profile.context_window, profile.max_tokens);

    if ctx_info.exceeds_window && has_chunks {
        let key_opt = secret_store::get_embedding_api_key()
            .ok()
            .flatten()
            .or_else(|| {
                emb_settings
                    .profile_id
                    .as_deref()
                    .and_then(|pid| secret_store::get_api_key(pid).ok().flatten())
            });
        let query_vec = if let Ok(emb_provider) = build_embedding_provider(
            &emb_settings,
            key_opt,
            &state.models_dir,
            &state.registry_path,
        ) {
            emb_provider.embed_query(&clean_msg).await.ok()
        } else {
            None
        };

        let rag_blocks = {
            let db = state
                .db
                .lock()
                .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
            let hits = hybrid_retrieve(
                &db,
                &clean_msg,
                query_vec.as_deref(),
                &SearchFilters {
                    session_id: Some(session_id.clone()),
                    ..Default::default()
                },
                10,
            )?;
            if hits.is_empty() {
                None
            } else {
                Some(format_rag_context_blocks(&hits))
            }
        };

        if let Some(rag_context) = rag_blocks {
            transcript_block = format!(
                "(Contexto recuperado automáticamente vía RAG híbrido por superar la ventana del modelo)\n\n{}",
                rag_context
            );
        }
    }

    let notes_block = if opts.include_notes && !detail.notes.is_empty() {
        let mut buf = String::from("\n\nNotas que tomó el usuario:\n");
        for n in &detail.notes {
            buf.push_str(&format!("- [{}] {}\n", crate::export::format_hms(n.timestamp_ms), n.content.trim()));
        }
        buf
    } else {
        String::new()
    };
    // Time references are always generated: the UI can hide them on screen or on
    // export, and keeping them lets the user jump to the original passage.
    let cite_rule =
        "Siempre que menciones algo dicho en la sesión, cita la marca temporal exacta con el formato [HH:MM:SS].";
    let system_prompt = format!(
        "Eres un asistente experto analizando la transcripción de la sesión «{}» en español.\n\
         Responde de forma clara en Markdown (tablas o listas cuando ayuden).\n\
         {}\n\
         Si algo no figura en la transcripción ni en las notas, dilo con honestidad.\n\n\
         Transcripción de referencia:\n{}{}{}",
        detail.session.title,
        cite_rule,
        transcript_block,
        crate::ai::format_supporting_transcripts(&supporting, &ctx_info),
        notes_block
    );

    let mut messages = Vec::new();
    messages.push(ChatMessage {
        role: ChatRole::System,
        content: system_prompt,
    });

    let recent_start = history.len().saturating_sub(12);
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
    let sess_id_task = session_id.clone();
    let prof_id = profile.id.clone();
    let model_name = profile.model.clone();

    tokio::spawn(async move {
        let provider = provider_for_kind(kind);
        let app_for_delta = app.clone();
        let req_delta = req_id_task.clone();
        let sess_delta = sess_id_task.clone();

        let stream_res = provider
            .stream_chat(
                chat_req,
                Arc::clone(&cancel_flag),
                Box::new(move |delta| {
                    let _ = app_for_delta.emit(
                        "ai:stream-delta",
                        AiStreamDeltaEvent {
                            request_id: req_delta.clone(),
                            session_id: sess_delta.clone(),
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
                    "[Respuesta cancelada por el usuario]".to_string()
                } else {
                    full_text
                };

                if !final_text.trim().is_empty() {
                    if let Ok(db) = db_arc.lock() {
                        let _ = db.insert_session_chat_message(
                            &sess_id_task,
                            "assistant",
                            &final_text,
                            Some(prof_id),
                            Some(model_name),
                        );
                    }
                }

                let _ = app.emit(
                    "ai:stream-done",
                    AiStreamDoneEvent {
                        request_id: req_id_task,
                        session_id: sess_id_task,
                        full_text: final_text,
                        output_id: None,
                        citations: None,
                    },
                );
            }
            Err(err) => {
                let _ = app.emit(
                    "ai:stream-error",
                    AiStreamErrorEvent {
                        request_id: req_id_task,
                        session_id: sess_id_task,
                        message: err.to_string(),
                    },
                );
            }
        }
    });

    Ok(persisted_user_msg)
}

#[tauri::command]
pub async fn run_prompt_template(
    app: AppHandle,
    state: State<'_, AppState>,
    request_id: String,
    session_id: String,
    template_id: String,
    profile_id: Option<String>,
    options: Option<AiContextOptions>,
) -> Result<(), AppError> {
    let opts = options.unwrap_or_default();
    let (template, profile, detail, supporting) = {
        let db = state
            .db
            .lock()
            .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;

        let template = db.get_prompt_template(&template_id)?;
        let target_profile_id = profile_id
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(ToString::to_string)
            .or_else(|| template.preferred_profile_id.clone());

        let profile = match target_profile_id {
            Some(pid) => db.get_ai_profile(&pid)?,
            None => db.get_default_ai_profile()?.ok_or_else(|| {
                AppError::Ai("No hay ningún perfil de IA configurado.".to_string())
            })?,
        };

        if profile.model.trim().is_empty() {
            return Err(AppError::Ai(
                "El perfil seleccionado no tiene un modelo configurado.".to_string(),
            ));
        }

        let detail = db.get_session_detail(&session_id)?;
        let supporting = db.transcripts_for_ai(&session_id)?;
        (template, profile, detail, supporting)
    };

    let (profile, api_key) = resolve_runtime_profile(&state, profile).await?;
    let kind = ProviderKind::parse(&profile.provider_kind)?;
    let (mut transcript_block, ctx) =
        build_session_context(&detail, profile.context_window, profile.max_tokens);
    transcript_block.push_str(&crate::ai::format_supporting_transcripts(&supporting, &ctx));
    let rendered_user =
        render_user_prompt_with(&template.user_prompt, &detail, &transcript_block, opts.include_notes);

    let mut messages = Vec::new();
    let system = template.system_prompt.clone();
    if !system.trim().is_empty() {
        messages.push(ChatMessage {
            role: ChatRole::System,
            content: system,
        });
    }
    messages.push(ChatMessage {
        role: ChatRole::User,
        content: rendered_user,
    });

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
    let sess_id_task = session_id.clone();

    tokio::spawn(async move {
        let provider = provider_for_kind(kind);
        let app_for_delta = app.clone();
        let req_delta = req_id_task.clone();
        let sess_delta = sess_id_task.clone();

        let stream_res = provider
            .stream_chat(
                chat_req,
                Arc::clone(&cancel_flag),
                Box::new(move |delta| {
                    let _ = app_for_delta.emit(
                        "ai:stream-delta",
                        AiStreamDeltaEvent {
                            request_id: req_delta.clone(),
                            session_id: sess_delta.clone(),
                            delta: delta.to_string(),
                        },
                    );
                }),
            )
            .await;

        streams_ref.remove(&req_id_task);

        match stream_res {
            Ok(full_text) => {
                let mut output_id = None;
                if !full_text.trim().is_empty() && !cancel_flag.load(Ordering::Acquire) {
                    if let Ok(db) = db_arc.lock() {
                        if let Ok(saved) = db.save_session_ai_output(
                            &sess_id_task,
                            Some(template.id.clone()),
                            &template.name,
                            Some(profile.id.clone()),
                            &profile.model,
                            &full_text,
                        ) {
                            output_id = Some(saved.id);
                        }

                        if template.id == "tpl-acta" || template.id == "tpl-resumen" {
                            let summary_excerpt: String = full_text.chars().take(600).collect();
                            let _ = db.update_session(
                                &sess_id_task,
                                &UpdateSessionInput {
                                    summary: Some(Some(summary_excerpt)),
                                    ..Default::default()
                                },
                            );
                        }
                    }
                }

                let _ = app.emit(
                    "ai:stream-done",
                    AiStreamDoneEvent {
                        request_id: req_id_task,
                        session_id: sess_id_task,
                        full_text,
                        output_id,
                        citations: None,
                    },
                );
            }
            Err(err) => {
                let _ = app.emit(
                    "ai:stream-error",
                    AiStreamErrorEvent {
                        request_id: req_id_task,
                        session_id: sess_id_task,
                        message: err.to_string(),
                    },
                );
            }
        }
    });

    Ok(())
}

#[tauri::command]
pub fn cancel_ai_stream(state: State<'_, AppState>, request_id: String) -> bool {
    state.ai_streams.cancel(&request_id)
}

#[tauri::command]
pub fn delete_session_ai_output(
    state: State<'_, AppState>,
    output_id: String,
) -> Result<(), AppError> {
    let db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
    db.delete_session_ai_output(&output_id)
}

#[tauri::command]
pub fn clear_session_chat(state: State<'_, AppState>, session_id: String) -> Result<(), AppError> {
    let db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
    db.clear_session_chat_messages(&session_id)
}

// --- Built-in local LLM (llama.cpp) ---

/// For the built-in local profile, makes sure the llama.cpp server runs the
/// selected GGUF and returns the profile pointing at it. Other profiles pass through.
pub(crate) async fn resolve_runtime_profile(
    state: &AppState,
    mut profile: AiProfileRecord,
) -> Result<(AiProfileRecord, Option<String>), AppError> {
    if profile.id != crate::ai::local_llm::LOCAL_PROFILE_ID {
        let key = secret_store::get_api_key(&profile.id)?;
        return Ok((profile, key));
    }
    let model_id = profile.model.clone();
    let (model_path, engine) = crate::models::catalog::resolve_model_with_engine(
        &model_id,
        &state.models_dir,
        &state.registry_path,
    )?;
    if engine != crate::models::ModelEngine::LlamaCpp {
        return Err(AppError::Ai("El modelo elegido no es un modelo de IA local (GGUF).".to_string()));
    }
    let gpu_allowed = crate::stt::whisper_server::gpu_allowed();
    let preferred = state
        .hardware
        .lock()
        .map(|h| crate::ai::local_llm::preferred_backends(&h, gpu_allowed))
        .unwrap_or_else(|_| vec![crate::models::catalog::LlamaBackend::Cpu]);
    let server = Arc::clone(&state.local_llm);
    let models_dir = state.models_dir.clone();
    let ctx = profile.context_window.clamp(2048, 32_768);
    let base_url = tokio::task::spawn_blocking(move || {
        server.ensure_running(&models_dir, &model_id, &model_path, ctx, &preferred)
    })
    .await
    .map_err(|err| AppError::Ai(format!("No se pudo arrancar la IA local ({err}).")))??;
    profile.base_url = base_url;
    profile.provider_kind = "custom".to_string();
    // Prompts are budgeted from this value: it must be the server's real context.
    profile.context_window = ctx;
    Ok((profile, None))
}

#[tauri::command]
pub fn get_local_llm_status(state: State<'_, AppState>) -> crate::ai::local_llm::LocalLlmStatus {
    state.local_llm.status(&state.models_dir)
}

#[tauri::command]
pub async fn stop_local_llm(state: State<'_, AppState>) -> Result<(), AppError> {
    let server = Arc::clone(&state.local_llm);
    tokio::task::spawn_blocking(move || server.stop())
        .await
        .map_err(|err| AppError::Ai(format!("No se pudo detener la IA local ({err}).")))?;
    Ok(())
}

/// Creates (or updates) the built-in "IA local" profile for a downloaded GGUF model.
#[tauri::command]
pub fn use_local_llm_model(
    state: State<'_, AppState>,
    model_id: String,
    make_default: Option<bool>,
) -> Result<AiProfileRecord, AppError> {
    let entry = crate::models::catalog::find_catalog_entry(&model_id)
        .filter(|e| e.engine == crate::models::ModelEngine::LlamaCpp)
        .ok_or_else(|| AppError::Ai("Ese modelo no es un modelo de IA local.".to_string()))?;
    let mut db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
    let existing_default = db.get_default_ai_profile()?.map(|p| p.id);
    db.save_ai_profile(&SaveAiProfileInput {
        id: Some(crate::ai::local_llm::LOCAL_PROFILE_ID.to_string()),
        name: format!("IA local · {}", entry.name),
        provider_kind: "custom".to_string(),
        base_url: "http://127.0.0.1/v1".to_string(),
        model: model_id,
        temperature: 0.3,
        max_tokens: 2048,
        context_window: 16_384,
        timeout_secs: 300,
        is_default: make_default.unwrap_or(existing_default.is_none()),
    })
}

// --- Translation ---

fn language_name(code: &str) -> &str {
    match code {
        "es" => "español",
        "en" => "inglés",
        "fr" => "francés",
        "de" => "alemán",
        "it" => "italiano",
        "pt" => "portugués",
        "ca" => "catalán",
        "eu" => "euskera",
        "gl" => "gallego",
        "nl" => "neerlandés",
        "zh" => "chino",
        "ja" => "japonés",
        other => other,
    }
}

/// Collects a full (non-UI) answer from a provider.
async fn complete(
    kind: ProviderKind,
    req: ChatRequest,
    cancel: Arc<std::sync::atomic::AtomicBool>,
) -> Result<String, AppError> {
    let provider = provider_for_kind(kind);
    provider.stream_chat(req, cancel, Box::new(|_| {})).await
}

/// One transcript line to translate: its time, optional speaker and text.
struct TranslationLine {
    start_ms: u64,
    speaker: String,
    text: String,
}

/// Parses the model's answer `"<n>| text"` lines back into translations by index.
/// Lines the model dropped or merged fall back to the original text, so the
/// document always has exactly one line per original segment.
fn parse_numbered_translation(answer: &str, count: usize) -> Vec<Option<String>> {
    let mut out = vec![None; count];
    for line in answer.lines() {
        let line = line.trim();
        let Some((num, rest)) = line.split_once('|') else {
            continue;
        };
        let num = num.trim().trim_start_matches('[').trim_end_matches(']');
        if let Ok(n) = num.parse::<usize>() {
            if (1..=count).contains(&n) {
                let text = rest.trim();
                if !text.is_empty() {
                    out[n - 1] = Some(text.to_string());
                }
            }
        }
    }
    out
}

/// Renders translated lines in the same layout as the transcript export:
/// `[HH:MM:SS] Speaker: text`, one segment per line.
fn render_translation(lines: &[TranslationLine], translated: &[Option<String>]) -> String {
    let mut out = String::new();
    for (line, tr) in lines.iter().zip(translated) {
        let text = tr.as_deref().unwrap_or(&line.text);
        out.push_str(&format!("[{}] ", crate::export::format_hms(line.start_ms)));
        if !line.speaker.is_empty() {
            out.push_str(&format!("{}: ", line.speaker));
        }
        out.push_str(text);
        out.push_str("\n\n");
    }
    out.trim_end().to_string() + "\n"
}

/// Translates a whole saved session and stores it as a generated document
/// ("Traducción al inglés") with the same layout as the original: one line per
/// segment, with its time reference. The original transcript is untouched.
#[tauri::command]
pub async fn translate_session(
    app: AppHandle,
    state: State<'_, AppState>,
    request_id: String,
    session_id: String,
    profile_id: String,
    target_language: String,
) -> Result<(), AppError> {
    let (profile, detail) = {
        let db = state
            .db
            .lock()
            .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
        (db.get_ai_profile(&profile_id)?, db.get_session_detail(&session_id)?)
    };
    let lines: Vec<TranslationLine> = detail
        .segments
        .iter()
        .filter(|s| !s.text.trim().is_empty())
        .map(|s| TranslationLine {
            start_ms: s.start_ms,
            speaker: s.speaker_label.trim().to_string(),
            text: s.text.trim().to_string(),
        })
        .collect();
    if lines.is_empty() {
        return Err(AppError::Ai("La sesión no tiene texto que traducir.".to_string()));
    }
    let (profile, api_key) = resolve_runtime_profile(&state, profile).await?;
    let kind = ProviderKind::parse(&profile.provider_kind)?;
    let target = language_name(target_language.trim()).to_string();
    let title = format!("Traducción al {target}");

    // Batches of numbered lines keep each request small enough for local models.
    let mut batches: Vec<(usize, usize)> = Vec::new();
    let mut start = 0;
    let mut chars = 0;
    for (i, l) in lines.iter().enumerate() {
        if chars + l.text.chars().count() > 2_500 && i > start {
            batches.push((start, i));
            start = i;
            chars = 0;
        }
        chars += l.text.chars().count();
    }
    batches.push((start, lines.len()));

    let cancel_flag = state.ai_streams.register(&request_id);
    let streams = Arc::clone(&state.ai_streams);
    let db_arc = Arc::clone(&state.db);
    tokio::spawn(async move {
        let mut translated: Vec<Option<String>> = vec![None; lines.len()];
        let mut failure: Option<AppError> = None;
        for &(from, to) in &batches {
            if cancel_flag.load(Ordering::Acquire) {
                break;
            }
            let numbered = lines[from..to]
                .iter()
                .enumerate()
                .map(|(i, l)| format!("{}| {}", i + 1, l.text))
                .collect::<Vec<_>>()
                .join("\n");
            let req = ChatRequest {
                base_url: profile.base_url.clone(),
                api_key: api_key.clone(),
                model: profile.model.clone(),
                messages: vec![
                    ChatMessage {
                        role: ChatRole::System,
                        content: format!(
                            "Eres un traductor profesional. Traduce al {target} cada línea que te dé el usuario. \
                             Cada línea empieza por un número y una barra vertical (\"3| texto\"). Responde con \
                             exactamente las mismas líneas y números, en el mismo orden, cambiando solo el texto \
                             por su traducción. No unas, no partas ni omitas líneas. No añadas nada más."
                        ),
                    },
                    ChatMessage { role: ChatRole::User, content: numbered },
                ],
                temperature: 0.1,
                max_tokens: profile.max_tokens.max(2048),
                timeout_secs: profile.timeout_secs,
            };
            match complete(kind, req, Arc::clone(&cancel_flag)).await {
                Ok(answer) => {
                    let parsed = parse_numbered_translation(&answer, to - from);
                    for (i, t) in parsed.into_iter().enumerate() {
                        translated[from + i] = t;
                    }
                    let partial = render_translation(&lines[from..to], &translated[from..to]);
                    let _ = app.emit(
                        "ai:stream-delta",
                        AiStreamDeltaEvent {
                            request_id: request_id.clone(),
                            session_id: session_id.clone(),
                            delta: format!("{partial}\n"),
                        },
                    );
                }
                Err(err) => {
                    failure = Some(err);
                    break;
                }
            }
        }
        streams.remove(&request_id);
        if cancel_flag.load(Ordering::Acquire) {
            // Cancelled: a document with half the lines still untranslated would be
            // misleading, so nothing is saved.
            let _ = app.emit(
                "ai:stream-error",
                AiStreamErrorEvent { request_id, session_id, message: "Traducción cancelada.".to_string() },
            );
            return;
        }
        if let Some(err) = failure {
            let _ = app.emit(
                "ai:stream-error",
                AiStreamErrorEvent { request_id, session_id, message: err.to_string() },
            );
            return;
        }
        let out = render_translation(&lines, &translated);
        let mut output_id = None;
        if let Ok(db) = db_arc.lock() {
            if let Ok(saved) =
                db.save_session_ai_output(&session_id, None, &title, Some(profile.id.clone()), &profile.model, &out)
            {
                output_id = Some(saved.id);
            }
        }
        let _ = app.emit(
            "ai:stream-done",
            AiStreamDoneEvent {
                request_id,
                session_id,
                full_text: out,
                output_id,
                citations: None,
            },
        );
    });
    Ok(())
}

#[cfg(test)]
mod translation_tests {
    use super::*;

    #[test]
    fn numbered_translation_keeps_one_line_per_segment() {
        let lines = vec![
            TranslationLine { start_ms: 2_000, speaker: "Yo".into(), text: "Buenos días.".into() },
            TranslationLine { start_ms: 16_000, speaker: String::new(), text: "Falta validar los índices.".into() },
            TranslationLine { start_ms: 30_000, speaker: String::new(), text: "El jueves.".into() },
        ];
        // The model merged nothing but skipped line 3 and added chatter.
        let answer = "Aquí tienes:\n1| Good morning.\n2| The indexes still need validating.";
        let parsed = parse_numbered_translation(answer, 3);
        let out = render_translation(&lines, &parsed);
        assert_eq!(
            out,
            "[00:00:02] Yo: Good morning.\n\n[00:00:16] The indexes still need validating.\n\n[00:00:30] El jueves.\n"
        );
    }
}

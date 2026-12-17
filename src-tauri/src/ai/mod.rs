pub mod anthropic;
pub mod embeddings;
pub mod gemini;
pub mod local_llm;
pub mod openai_compat;
pub mod prompts;
pub mod rag;

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use eventsource_stream::Eventsource;
use futures_util::StreamExt;
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};

use crate::db::sessions::SessionDetail;
use crate::error::AppError;
use crate::export::format_hms;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProviderKind {
    Ollama,
    LmStudio,
    OpenAi,
    Anthropic,
    Gemini,
    Groq,
    OpenRouter,
    Custom,
}

impl ProviderKind {
    pub fn parse(raw: &str) -> Result<Self, AppError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "ollama" => Ok(Self::Ollama),
            "lmstudio" | "lm_studio" | "lm-studio" => Ok(Self::LmStudio),
            "openai" | "open_ai" => Ok(Self::OpenAi),
            "anthropic" | "claude" => Ok(Self::Anthropic),
            "gemini" | "google" => Ok(Self::Gemini),
            "groq" => Ok(Self::Groq),
            "openrouter" | "open_router" => Ok(Self::OpenRouter),
            "custom" | "vllm" | "llama.cpp" => Ok(Self::Custom),
            other => Err(AppError::Ai(format!(
                "Proveedor de IA no soportado: «{other}»."
            ))),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ollama => "ollama",
            Self::LmStudio => "lmStudio",
            Self::OpenAi => "openai",
            Self::Anthropic => "anthropic",
            Self::Gemini => "gemini",
            Self::Groq => "groq",
            Self::OpenRouter => "openRouter",
            Self::Custom => "custom",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Ollama => "Ollama",
            Self::LmStudio => "LM Studio",
            Self::OpenAi => "OpenAI",
            Self::Anthropic => "Anthropic (Claude)",
            Self::Gemini => "Google Gemini",
            Self::Groq => "Groq",
            Self::OpenRouter => "OpenRouter",
            Self::Custom => "OpenAI-Compatible",
        }
    }

    pub fn default_base_url(self) -> &'static str {
        match self {
            Self::Ollama => "http://localhost:11434",
            Self::LmStudio => "http://localhost:1234/v1",
            Self::OpenAi => "https://api.openai.com/v1",
            Self::Anthropic => "https://api.anthropic.com",
            Self::Gemini => "https://generativelanguage.googleapis.com",
            Self::Groq => "https://api.groq.com/openai/v1",
            Self::OpenRouter => "https://openrouter.ai/api/v1",
            Self::Custom => "http://localhost:8000/v1",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatRole {
    System,
    User,
    Assistant,
}

impl ChatRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::User => "user",
            Self::Assistant => "assistant",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessage {
    pub role: ChatRole,
    pub content: String,
}

#[derive(Debug, Clone)]
pub struct ChatRequest {
    pub base_url: String,
    pub api_key: Option<String>,
    pub model: String,
    pub messages: Vec<ChatMessage>,
    pub temperature: f32,
    pub max_tokens: u32,
    pub timeout_secs: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionTestResult {
    pub ok: bool,
    pub models: Vec<String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionContextInfo {
    pub estimated_tokens: u32,
    pub budget_tokens: u32,
    pub context_window: u32,
    pub exceeds_window: bool,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiStreamDeltaEvent {
    pub request_id: String,
    pub session_id: String,
    pub delta: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiStreamDoneEvent {
    pub request_id: String,
    pub session_id: String,
    pub full_text: String,
    pub output_id: Option<String>,
    pub citations: Option<Vec<crate::db::rag::RagCitation>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiStreamErrorEvent {
    pub request_id: String,
    pub session_id: String,
    pub message: String,
}

pub type DeltaSink = Box<dyn FnMut(&str) + Send>;

#[async_trait]
pub trait LlmProvider: Send + Sync {
    async fn list_models(
        &self,
        base_url: &str,
        api_key: Option<&str>,
        timeout_secs: u64,
    ) -> Result<Vec<String>, AppError>;

    async fn stream_chat(
        &self,
        request: ChatRequest,
        cancel: Arc<AtomicBool>,
        on_delta: DeltaSink,
    ) -> Result<String, AppError>;
}

pub fn provider_for_kind(kind: ProviderKind) -> Box<dyn LlmProvider> {
    match kind {
        ProviderKind::Anthropic => Box::new(anthropic::AnthropicProvider),
        ProviderKind::Gemini => Box::new(gemini::GeminiProvider),
        ProviderKind::Ollama
        | ProviderKind::LmStudio
        | ProviderKind::OpenAi
        | ProviderKind::Groq
        | ProviderKind::OpenRouter
        | ProviderKind::Custom => Box::new(openai_compat::OpenAiCompatProvider::new(kind)),
    }
}

/// Tracks active streaming cancellation flags keyed by `request_id`.
pub struct AiStreamRegistry {
    active: Mutex<HashMap<String, Arc<AtomicBool>>>,
}

impl Default for AiStreamRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl AiStreamRegistry {
    /// Whether any AI answer is being generated right now.
    pub fn any_active(&self) -> bool {
        self.active.lock().map(|g| !g.is_empty()).unwrap_or(false)
    }

    pub fn new() -> Self {
        Self {
            active: Mutex::new(HashMap::new()),
        }
    }

    pub fn register(&self, request_id: &str) -> Arc<AtomicBool> {
        let flag = Arc::new(AtomicBool::new(false));
        if let Ok(mut guard) = self.active.lock() {
            guard.insert(request_id.to_string(), Arc::clone(&flag));
        }
        flag
    }

    pub fn cancel(&self, request_id: &str) -> bool {
        if let Ok(guard) = self.active.lock() {
            if let Some(flag) = guard.get(request_id) {
                flag.store(true, Ordering::Release);
                return true;
            }
        }
        false
    }

    pub fn remove(&self, request_id: &str) {
        if let Ok(mut guard) = self.active.lock() {
            guard.remove(request_id);
        }
    }
}

pub fn build_http_client(timeout_secs: u64) -> Result<reqwest::Client, AppError> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        // Idle timeout per read, not for the whole body: a streamed answer from a
        // local model can legitimately take several minutes to complete.
        .read_timeout(Duration::from_secs(timeout_secs.clamp(5, 600)))
        .build()
        .map_err(|err| AppError::Network(format!("No se pudo inicializar el cliente HTTP ({err}).")))
}

pub fn map_reqwest_error(err: reqwest::Error, provider: &str) -> AppError {
    if err.is_timeout() {
        AppError::Network(format!(
            "Tiempo de espera agotado conectando con {provider}. Comprueba que el servicio responda o aumenta el timeout."
        ))
    } else if err.is_connect() {
        AppError::Network(format!(
            "No se pudo conectar con {provider}. Verifica la URL base y que el servidor esté en ejecución."
        ))
    } else {
        AppError::Network(format!("Error de comunicación con {provider}: {err}"))
    }
}

pub fn map_http_status_error(status: StatusCode, body: &str, provider: &str) -> AppError {
    let preview: String = body.trim().chars().take(220).collect();
    match status {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => AppError::Ai(format!(
            "Autenticación rechazada por {provider} (HTTP {}). Verifica tu API key en el perfil.",
            status.as_u16()
        )),
        StatusCode::NOT_FOUND => AppError::Ai(format!(
            "Endpoint o modelo no encontrado en {provider} (HTTP 404). Comprueba la URL base y el nombre del modelo."
        )),
        StatusCode::TOO_MANY_REQUESTS => AppError::Ai(format!(
            "Límite de peticiones o cuota excedida en {provider} (HTTP 429). Inténtalo de nuevo más tarde."
        )),
        _ if status.is_server_error() => AppError::Ai(format!(
            "El servidor de {provider} devolvió un error interno (HTTP {}). {}",
            status.as_u16(),
            preview
        )),
        _ => AppError::Ai(format!(
            "{provider} devolvió HTTP {}: {}",
            status.as_u16(),
            if preview.is_empty() {
                "solicitud inválida"
            } else {
                &preview
            }
        )),
    }
}

/// Shared SSE reader supporting cooperative cancellation via `AtomicBool`.
/// Extracts a human-readable message from an error object sent *inside* an SSE
/// stream (`data: {"error": ...}` on OpenAI-compatible servers, `event: error` on
/// Anthropic). Without this the turn would end with a silent empty answer.
pub fn sse_error_message(event_name: &str, data: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(data.trim()).ok()?;
    let err = value.get("error")?;
    if event_name != "error" && err.is_null() {
        return None;
    }
    let msg = err
        .get("message")
        .and_then(|m| m.as_str())
        .map(ToString::to_string)
        .or_else(|| err.as_str().map(ToString::to_string))
        .unwrap_or_else(|| err.to_string());
    Some(msg)
}

pub async fn drive_sse_stream<F>(
    response: reqwest::Response,
    provider_label: &str,
    cancel: &AtomicBool,
    mut on_event: F,
) -> Result<(), AppError>
where
    F: FnMut(&str, &str) -> Result<bool, AppError>,
{
    let stream = response.bytes_stream().eventsource();
    tokio::pin!(stream);

    loop {
        if cancel.load(Ordering::Acquire) {
            break;
        }

        let next_item = tokio::select! {
            item = stream.next() => item,
            _ = tokio::time::sleep(Duration::from_millis(120)) => {
                continue;
            }
        };

        let Some(item) = next_item else {
            break;
        };

        match item {
            Ok(ev) => {
                if !on_event(&ev.event, &ev.data)? {
                    break;
                }
            }
            Err(err) => {
                if cancel.load(Ordering::Acquire) {
                    break;
                }
                return Err(AppError::Ai(format!(
                    "Se interrumpió el flujo SSE de {provider_label} ({err})."
                )));
            }
        }
    }

    Ok(())
}

/// Estimates token count for Spanish/English mixed text (~3.6 chars/token).
pub fn estimate_tokens(text: &str) -> u32 {
    let chars = text.chars().count();
    if chars == 0 {
        0
    } else {
        ((chars as f64) / 3.6).ceil() as u32
    }
}

/// How a session is presented to the model.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AiContextOptions {
    /// Give the model the user's notes and bookmarks.
    pub include_notes: bool,
}

impl Default for AiContextOptions {
    fn default() -> Self {
        Self { include_notes: true }
    }
}

/// Formats the transcript (with `[HH:MM:SS]` markers, always: the model needs them
/// to reason about order, and they are stripped from the answer on request).
fn format_transcript(detail: &SessionDetail) -> String {
    let mut full = String::new();
    for seg in &detail.segments {
        let text = seg.text.trim();
        if text.is_empty() {
            continue;
        }
        let speaker = seg.speaker_label.trim();
        if speaker.is_empty() {
            let _ = writeln!(full, "[{}] {}", format_hms(seg.start_ms), text);
        } else {
            let _ = writeln!(full, "[{}] {}: {}", format_hms(seg.start_ms), speaker, text);
        }
    }
    full
}

/// Supporting transcripts (Teams…) for the AI, within what is left of the budget once
/// the main transcript is in. They help with names and terms; the main one rules.
pub fn format_supporting_transcripts(
    transcripts: &[crate::db::transcripts::SessionTranscriptDetail],
    info: &SessionContextInfo,
) -> String {
    if transcripts.is_empty() {
        return String::new();
    }
    let left = info.budget_tokens.saturating_sub(info.estimated_tokens.min(info.budget_tokens));
    // Only half of what is left: the conversation history, the notes and the question
    // also need room, and a prompt over the window fails outright.
    let max_chars = ((left as f64) * 0.5 * 3.5) as usize;
    let mut out = String::from(
        "\n\nTranscripciones de apoyo de la misma reunión (de otras herramientas, como Teams). Úsalas para nombres de \
         personas, términos y frases que la principal entendió mal; si se contradicen, explica la diferencia. \
         Las marcas de tiempo citables son las de la transcripción principal.\n",
    );
    if max_chars < 400 {
        out.push_str("(Existen, pero no caben en el contexto de este modelo.)\n");
        return out;
    }
    let mut used = out.len();
    for t in transcripts {
        let header = format!("\n--- {} ---\n", t.record.title);
        if used + header.len() > max_chars {
            break;
        }
        out.push_str(&header);
        used += header.len();
        for l in &t.lines {
            let line = if l.speaker.is_empty() { format!("{}\n", l.text) } else { format!("{}: {}\n", l.speaker, l.text) };
            if used + line.len() > max_chars {
                out.push_str("[… resto omitido por longitud …]\n");
                return out;
            }
            used += line.len();
            out.push_str(&line);
        }
    }
    out
}

/// Formats a session transcript cleanly with `[HH:MM:SS]` markers and respects context budget.
pub fn build_session_context(
    detail: &SessionDetail,
    context_window: u32,
    max_tokens: u32,
) -> (String, SessionContextInfo) {
    let mut full = format_transcript(detail);

    if full.trim().is_empty() {
        full = "Sin segmentos de transcripción disponibles en esta sesión.".to_string();
    }

    let estimated_tokens = estimate_tokens(&full);
    let budget_tokens = context_window
        .saturating_sub(max_tokens)
        .saturating_sub(1_000)
        .max(512);
    let exceeds_window = estimated_tokens > budget_tokens;

    if !exceeds_window {
        return (
            full,
            SessionContextInfo {
                estimated_tokens,
                budget_tokens,
                context_window,
                exceeds_window: false,
                truncated: false,
            },
        );
    }

    // Keep the beginning and the end (where conclusions and next steps usually are)
    // rather than silently dropping the second half of a long meeting.
    let max_chars = ((budget_tokens as f64) * 3.5) as usize;
    let lines: Vec<&str> = full.lines().collect();
    let head_budget = max_chars * 3 / 5;
    let tail_budget = max_chars - head_budget;
    let mut head = Vec::new();
    let mut used = 0;
    for line in &lines {
        let n = line.chars().count() + 1;
        if used + n > head_budget {
            break;
        }
        used += n;
        head.push(*line);
    }
    let mut tail = Vec::new();
    let mut used_tail = 0;
    for line in lines.iter().skip(head.len()).rev() {
        let n = line.chars().count() + 1;
        if used_tail + n > tail_budget {
            break;
        }
        used_tail += n;
        tail.push(*line);
    }
    tail.reverse();
    let mut kept = head.join("\n");
    if kept.is_empty() {
        // The first line alone is longer than the head budget: cut it there, so head
        // plus tail never exceed the overall budget.
        kept = full.chars().take(head_budget).collect();
    }
    kept.push_str("\n\n[... parte central de la transcripción omitida por longitud ...]\n\n");
    kept.push_str(&tail.join("\n"));
    kept.push('\n');

    (
        kept,
        SessionContextInfo {
            estimated_tokens,
            budget_tokens,
            context_window,
            exceeds_window: true,
            truncated: true,
        },
    )
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    use crate::ai::prompts::{builtin_prompt_templates, render_user_prompt};
    use crate::db::sessions::{CreateSessionInput, NewSegmentInput};
    use crate::db::Database;

    /// Every answer kind registers in the same registry, so one check covers them all.
    #[test]
    fn an_answer_in_progress_is_seen_until_it_ends() {
        let reg = AiStreamRegistry::new();
        assert!(!reg.any_active());
        let _flag = reg.register("req-1");
        assert!(reg.any_active(), "a running answer blocks unloading the local model");
        reg.remove("req-1");
        assert!(!reg.any_active(), "and it stops blocking once it ends");
    }

    #[test]
    fn sse_in_stream_errors_are_detected() {
        assert_eq!(
            sse_error_message("", r#"{"error":{"message":"model not found"}}"#).as_deref(),
            Some("model not found")
        );
        assert_eq!(sse_error_message("", r#"{"error":"boom"}"#).as_deref(), Some("boom"));
        assert!(sse_error_message("", r#"{"choices":[{"delta":{"content":"hola"}}]}"#).is_none());
        assert!(sse_error_message("", "[DONE]").is_none());
    }

    async fn read_http_request(socket: &mut tokio::net::TcpStream) -> String {
        let mut buf = vec![0_u8; 8_192];
        let mut collected = String::new();
        loop {
            match tokio::time::timeout(Duration::from_millis(200), socket.read(&mut buf)).await {
                Ok(Ok(0)) | Err(_) => break,
                Ok(Ok(n)) => {
                    collected.push_str(&String::from_utf8_lossy(&buf[..n]));
                    if collected.contains("\r\n\r\n") {
                        break;
                    }
                }
                Ok(Err(_)) => break,
            }
        }
        collected
    }

    #[test]
    fn openai_compat_streams_sse_lists_ollama_tags_and_builds_structured_acta() {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let addr = listener.local_addr().expect("addr");

            let server = tokio::spawn(async move {
                for _ in 0..2 {
                    let (mut socket, _) = listener.accept().await.expect("accept");
                    let req = read_http_request(&mut socket).await;
                    if req.starts_with("GET /api/tags") {
                        let body = r#"{"models":[{"name":"llama3.1:8b"},{"name":"qwen2.5:14b"}]}"#;
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        socket.write_all(resp.as_bytes()).await.expect("write tags");
                    } else if req.starts_with("POST /v1/chat/completions") {
                        let header = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n";
                        socket.write_all(header.as_bytes()).await.expect("write sse header");
                        let chunks = [
                            "data: {\"choices\":[{\"delta\":{\"content\":\"## Resumen ejecutivo\\nSe aprueba el despliegue local \"}}]}\n\n",
                            "data: {\"choices\":[{\"delta\":{\"content\":\"[00:00:05].\\n\\n## Decisiones tomadas\\n- Usar SQLite + FTS5.\"}}]}\n\n",
                            "data: {\"choices\":[{\"delta\":{\"content\":\"\\n\\n## Action Items\\n- Validar pruebas SSE.\"}}]}\n\n",
                            "data: [DONE]\n\n",
                        ];
                        for chunk in chunks {
                            socket.write_all(chunk.as_bytes()).await.expect("write chunk");
                            socket.flush().await.expect("flush");
                        }
                    }
                }
            });

            let base_url = format!("http://{addr}");
            let provider = provider_for_kind(ProviderKind::Ollama);
            let models = provider
                .list_models(&base_url, None, 10)
                .await
                .expect("ollama tags");
            assert_eq!(models, vec!["llama3.1:8b".to_string(), "qwen2.5:14b".to_string()]);

            let db = Database::open_in_memory().expect("db");
            let session = db
                .create_session(&CreateSessionInput {
                    title: "Comité de Arquitectura".to_string(),
                    capture_mode: "dual".to_string(),
                    source_app: None,
                    stt_model: "whisper-small".to_string(),
                    stt_engine: "whisper.cpp".to_string(),
                    language: "es".to_string(),
                    audio_path: None,
                    folder_id: None,
                })
                .expect("create session");
            db.insert_segment(
                &session.id,
                &NewSegmentInput {
                    speaker_label: "Yo".to_string(),
                    channel: "mic".to_string(),
                    start_ms: 5_000,
                    end_ms: 9_000,
                    text: "Aprobamos el despliegue local con SQLite.".to_string(),
                    confidence: None,
                },
            )
            .expect("insert seg");
            let detail = db.get_session_detail(&session.id).expect("detail");
            let (ctx, info) = build_session_context(&detail, 32_768, 2_048);
            assert!(!info.exceeds_window);

            let acta_tpl = builtin_prompt_templates()
                .iter()
                .find(|t| t.id == "tpl-acta")
                .expect("acta template");
            let user_prompt = render_user_prompt(acta_tpl.user_prompt, &detail, &ctx);

            let deltas = Arc::new(Mutex::new(Vec::<String>::new()));
            let deltas_sink = Arc::clone(&deltas);
            let full = provider
                .stream_chat(
                    ChatRequest {
                        base_url,
                        api_key: None,
                        model: "llama3.1:8b".to_string(),
                        messages: vec![
                            ChatMessage {
                                role: ChatRole::System,
                                content: acta_tpl.system_prompt.to_string(),
                            },
                            ChatMessage {
                                role: ChatRole::User,
                                content: user_prompt,
                            },
                        ],
                        temperature: 0.2,
                        max_tokens: 1024,
                        timeout_secs: 15,
                    },
                    Arc::new(AtomicBool::new(false)),
                    Box::new(move |d| {
                        if let Ok(mut g) = deltas_sink.lock() {
                            g.push(d.to_string());
                        }
                    }),
                )
                .await
                .expect("stream chat succeeds");

            assert_eq!(deltas.lock().expect("deltas").len(), 3);
            assert!(full.contains("## Resumen ejecutivo"));
            assert!(full.contains("## Decisiones tomadas"));
            assert!(full.contains("## Action Items"));
            assert!(full.contains("[00:00:05]"));

            let saved = db
                .save_session_ai_output(
                    &session.id,
                    Some(acta_tpl.id.to_string()),
                    acta_tpl.name,
                    None,
                    "llama3.1:8b",
                    &full,
                )
                .expect("save output");
            assert_eq!(saved.content, full);
            server.await.expect("server join");
        });
    }

    #[test]
    fn anthropic_and_gemini_adapters_parse_native_sse_streams() {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let addr = listener.local_addr().expect("addr");

            let server = tokio::spawn(async move {
                for _ in 0..2 {
                    let (mut socket, _) = listener.accept().await.expect("accept");
                    let req = read_http_request(&mut socket).await;
                    let header = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
                    socket.write_all(header.as_bytes()).await.expect("header");

                    if req.starts_with("POST /v1/messages") {
                        assert!(req.to_ascii_lowercase().contains("x-api-key: sk-ant-test"));
                        let events = concat!(
                            "event: content_block_delta\n",
                            "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"Hola desde \"}}\n\n",
                            "event: content_block_delta\n",
                            "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"Claude.\"}}\n\n",
                            "event: message_stop\n",
                            "data: {\"type\":\"message_stop\"}\n\n"
                        );
                        socket.write_all(events.as_bytes()).await.expect("anthropic sse");
                    } else if req.contains(":streamGenerateContent?alt=sse") {
                        assert!(req.to_ascii_lowercase().contains("x-goog-api-key: gem-test"));
                        let events = concat!(
                            "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"Hola desde \"}]}}]}\n\n",
                            "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"Gemini.\"}]}}]}\n\n"
                        );
                        socket.write_all(events.as_bytes()).await.expect("gemini sse");
                    }
                }
            });

            let base_url = format!("http://{addr}");
            let claude = provider_for_kind(ProviderKind::Anthropic);
            let claude_text = claude
                .stream_chat(
                    ChatRequest {
                        base_url: base_url.clone(),
                        api_key: Some("sk-ant-test".to_string()),
                        model: "claude-sonnet-4-5".to_string(),
                        messages: vec![ChatMessage {
                            role: ChatRole::User,
                            content: "Resume".to_string(),
                        }],
                        temperature: 0.3,
                        max_tokens: 512,
                        timeout_secs: 15,
                    },
                    Arc::new(AtomicBool::new(false)),
                    Box::new(|_| {}),
                )
                .await
                .expect("anthropic stream");
            assert_eq!(claude_text, "Hola desde Claude.");

            let gem = provider_for_kind(ProviderKind::Gemini);
            let gem_text = gem
                .stream_chat(
                    ChatRequest {
                        base_url,
                        api_key: Some("gem-test".to_string()),
                        model: "gemini-2.5-flash".to_string(),
                        messages: vec![ChatMessage {
                            role: ChatRole::User,
                            content: "Resume".to_string(),
                        }],
                        temperature: 0.3,
                        max_tokens: 512,
                        timeout_secs: 15,
                    },
                    Arc::new(AtomicBool::new(false)),
                    Box::new(|_| {}),
                )
                .await
                .expect("gemini stream");
            assert_eq!(gem_text, "Hola desde Gemini.");
            server.await.expect("server join");
        });
    }

    #[test]
    fn handles_auth_errors_network_failures_and_stream_cancellation() {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        rt.block_on(async {
            // 1) HTTP 401 unauthorized error
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind 401");
            let addr_401 = listener.local_addr().expect("addr");
            let srv_401 = tokio::spawn(async move {
                let (mut socket, _) = listener.accept().await.expect("accept");
                let _ = read_http_request(&mut socket).await;
                let body = r#"{"error":"invalid api key"}"#;
                let resp = format!(
                    "HTTP/1.1 401 Unauthorized\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                socket.write_all(resp.as_bytes()).await.expect("write 401");
            });

            let openai = provider_for_kind(ProviderKind::OpenAi);
            let auth_err = openai
                .list_models(&format!("http://{addr_401}"), Some("bad-key"), 10)
                .await
                .expect_err("must fail with 401");
            assert!(auth_err.to_string().contains("Autenticación rechazada"));
            srv_401.await.expect("join 401");

            // 2) Closed port connection error
            let closed_listener = TcpListener::bind("127.0.0.1:0").await.expect("bind closed");
            let closed_addr = closed_listener.local_addr().expect("closed addr");
            drop(closed_listener);
            let net_err = openai
                .list_models(&format!("http://{closed_addr}"), None, 5)
                .await
                .expect_err("must fail connecting");
            assert!(net_err.to_string().contains("No se pudo conectar"));

            // 3) Cooperative cancellation interrupts a slow SSE stream immediately
            let slow_listener = TcpListener::bind("127.0.0.1:0").await.expect("bind slow");
            let slow_addr = slow_listener.local_addr().expect("slow addr");
            let srv_slow = tokio::spawn(async move {
                let (mut socket, _) = slow_listener.accept().await.expect("accept");
                let _ = read_http_request(&mut socket).await;
                let header = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
                socket.write_all(header.as_bytes()).await.expect("header");
                let first = "data: {\"choices\":[{\"delta\":{\"content\":\"Parcial\"}}]}\n\n";
                socket.write_all(first.as_bytes()).await.expect("first");
                socket.flush().await.expect("flush");
                tokio::time::sleep(Duration::from_secs(5)).await;
            });

            let cancel = Arc::new(AtomicBool::new(false));
            let cancel_on_delta = Arc::clone(&cancel);
            let started = std::time::Instant::now();
            let partial_text = openai
                .stream_chat(
                    ChatRequest {
                        base_url: format!("http://{slow_addr}"),
                        api_key: None,
                        model: "gpt-4o-mini".to_string(),
                        messages: vec![ChatMessage {
                            role: ChatRole::User,
                            content: "Hola".to_string(),
                        }],
                        temperature: 0.2,
                        max_tokens: 128,
                        timeout_secs: 15,
                    },
                    cancel,
                    Box::new(move |_| {
                        cancel_on_delta.store(true, Ordering::Release);
                    }),
                )
                .await
                .expect("cancelled cleanly");

            assert_eq!(partial_text, "Parcial");
            assert!(started.elapsed() < Duration::from_secs(2));
            srv_slow.abort();
        });
    }
}

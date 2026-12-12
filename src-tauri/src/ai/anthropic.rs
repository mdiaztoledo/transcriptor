use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::json;

use crate::ai::{
    build_http_client, drive_sse_stream, map_http_status_error, map_reqwest_error, ChatRequest,
    ChatRole, DeltaSink, LlmProvider,
};
use crate::error::AppError;

const ANTHROPIC_VERSION: &str = "2023-06-01";

const FALLBACK_CLAUDE_MODELS: &[&str] = &[
    "claude-sonnet-4-5",
    "claude-3-7-sonnet-latest",
    "claude-3-5-haiku-latest",
];

pub struct AnthropicProvider;

#[derive(Deserialize)]
struct AnthropicModelsResponse {
    #[serde(default)]
    data: Vec<AnthropicModelEntry>,
}

#[derive(Deserialize)]
struct AnthropicModelEntry {
    id: String,
}

#[derive(Deserialize)]
struct AnthropicStreamEvent {
    #[serde(rename = "type")]
    event_type: String,
    delta: Option<AnthropicDelta>,
}

#[derive(Deserialize)]
struct AnthropicDelta {
    #[serde(rename = "type")]
    delta_type: Option<String>,
    text: Option<String>,
}

fn require_api_key(api_key: Option<&str>) -> Result<&str, AppError> {
    api_key
        .map(str::trim)
        .filter(|k| !k.is_empty())
        .ok_or_else(|| {
            AppError::Ai(
                "Anthropic requiere una API key configurada en el perfil.".to_string(),
            )
        })
}

fn normalized_root(base_url: &str) -> String {
    let clean = base_url.trim().trim_end_matches('/');
    clean.strip_suffix("/v1").unwrap_or(clean).to_string()
}

#[async_trait]
impl LlmProvider for AnthropicProvider {
    async fn list_models(
        &self,
        base_url: &str,
        api_key: Option<&str>,
        timeout_secs: u64,
    ) -> Result<Vec<String>, AppError> {
        let key = require_api_key(api_key)?;
        let client = build_http_client(timeout_secs)?;
        let url = format!("{}/v1/models", normalized_root(base_url));

        let resp = client
            .get(&url)
            .header("x-api-key", key)
            .header("anthropic-version", ANTHROPIC_VERSION)
            .send()
            .await
            .map_err(|err| map_reqwest_error(err, "Anthropic"))?;

        let status = resp.status();
        if !status.is_success() {
            if status.as_u16() == 404 {
                return Ok(FALLBACK_CLAUDE_MODELS.iter().map(|s| (*s).to_string()).collect());
            }
            let body = resp.text().await.unwrap_or_default();
            return Err(map_http_status_error(status, &body, "Anthropic"));
        }

        let parsed: AnthropicModelsResponse = resp.json().await.map_err(|err| {
            AppError::Ai(format!(
                "No se pudo interpretar el listado de modelos de Anthropic ({err})."
            ))
        })?;

        let mut models: Vec<String> = parsed.data.into_iter().map(|m| m.id).collect();
        if models.is_empty() {
            models = FALLBACK_CLAUDE_MODELS
                .iter()
                .map(|s| (*s).to_string())
                .collect();
        }
        Ok(models)
    }

    async fn stream_chat(
        &self,
        request: ChatRequest,
        cancel: Arc<AtomicBool>,
        mut on_delta: DeltaSink,
    ) -> Result<String, AppError> {
        let key = require_api_key(request.api_key.as_deref())?;
        let client = build_http_client(request.timeout_secs)?;
        let url = format!("{}/v1/messages", normalized_root(&request.base_url));

        let mut system_parts = Vec::new();
        let mut messages = Vec::new();
        for msg in &request.messages {
            match msg.role {
                ChatRole::System => system_parts.push(msg.content.as_str()),
                ChatRole::User => messages.push(json!({ "role": "user", "content": msg.content })),
                ChatRole::Assistant => {
                    messages.push(json!({ "role": "assistant", "content": msg.content }))
                }
            }
        }

        let mut body = json!({
            "model": request.model,
            "max_tokens": request.max_tokens.max(64),
            "temperature": request.temperature,
            "messages": messages,
            "stream": true,
        });
        if !system_parts.is_empty() {
            body["system"] = json!(system_parts.join("\n\n"));
        }

        let resp = client
            .post(&url)
            .header("x-api-key", key)
            .header("anthropic-version", ANTHROPIC_VERSION)
            .header("Content-Type", "application/json")
            .json(&body)
            .send()
            .await
            .map_err(|err| map_reqwest_error(err, "Anthropic"))?;

        let status = resp.status();
        if !status.is_success() {
            let err_body = resp.text().await.unwrap_or_default();
            return Err(map_http_status_error(status, &err_body, "Anthropic"));
        }

        let mut full_text = String::new();
        drive_sse_stream(resp, "Anthropic", &cancel, |event_name, data| {
            let trimmed = data.trim();
            if trimmed.is_empty() || event_name == "message_stop" {
                return Ok(event_name != "message_stop");
            }
            if let Some(msg) = crate::ai::sse_error_message(event_name, trimmed) {
                return Err(AppError::Ai(format!("Anthropic devolvió un error: {msg}")));
            }
            if let Ok(evt) = serde_json::from_str::<AnthropicStreamEvent>(trimmed) {
                if evt.event_type == "content_block_delta" {
                    if let Some(delta) = evt.delta {
                        if delta.delta_type.as_deref() == Some("text_delta") || delta.delta_type.is_none() {
                            if let Some(text) = delta.text {
                                if !text.is_empty() {
                                    full_text.push_str(&text);
                                    on_delta(&text);
                                }
                            }
                        }
                    }
                } else if evt.event_type == "message_stop" {
                    return Ok(false);
                }
            }
            Ok(true)
        })
        .await?;

        Ok(full_text)
    }
}

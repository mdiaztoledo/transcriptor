use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use async_trait::async_trait;
use reqwest::RequestBuilder;
use serde::Deserialize;
use serde_json::json;

use crate::ai::{
    build_http_client, drive_sse_stream, map_http_status_error, map_reqwest_error, ChatRequest,
    DeltaSink, LlmProvider, ProviderKind,
};
use crate::error::AppError;

pub struct OpenAiCompatProvider {
    kind: ProviderKind,
}

impl OpenAiCompatProvider {
    pub fn new(kind: ProviderKind) -> Self {
        Self { kind }
    }
}

fn normalized_v1_root(base_url: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    if trimmed.ends_with("/v1") {
        trimmed.to_string()
    } else {
        format!("{trimmed}/v1")
    }
}

fn attach_auth(builder: RequestBuilder, api_key: Option<&str>) -> RequestBuilder {
    match api_key.map(str::trim).filter(|k| !k.is_empty()) {
        Some(key) => builder.bearer_auth(key),
        None => builder,
    }
}

#[derive(Deserialize)]
struct OllamaTagsResponse {
    #[serde(default)]
    models: Vec<OllamaTagModel>,
}

#[derive(Deserialize)]
struct OllamaTagModel {
    name: String,
}

#[derive(Deserialize)]
struct OpenAiModelsResponse {
    #[serde(default)]
    data: Vec<OpenAiModelEntry>,
}

#[derive(Deserialize)]
struct OpenAiModelEntry {
    id: String,
}

#[derive(Deserialize)]
struct ChatCompletionChunk {
    #[serde(default)]
    choices: Vec<ChatChoiceChunk>,
}

#[derive(Deserialize)]
struct ChatChoiceChunk {
    delta: Option<ChatDelta>,
}

#[derive(Deserialize)]
struct ChatDelta {
    content: Option<String>,
}

#[async_trait]
impl LlmProvider for OpenAiCompatProvider {
    async fn list_models(
        &self,
        base_url: &str,
        api_key: Option<&str>,
        timeout_secs: u64,
    ) -> Result<Vec<String>, AppError> {
        let client = build_http_client(timeout_secs)?;
        let clean_base = base_url.trim().trim_end_matches('/');
        let label = self.kind.display_name();

        if self.kind == ProviderKind::Ollama {
            let root = clean_base.strip_suffix("/v1").unwrap_or(clean_base);
            let tags_url = format!("{root}/api/tags");
            if let Ok(resp) = attach_auth(client.get(&tags_url), api_key).send().await {
                if resp.status().is_success() {
                    if let Ok(parsed) = resp.json::<OllamaTagsResponse>().await {
                        let mut names: Vec<String> =
                            parsed.models.into_iter().map(|m| m.name).collect();
                        names.sort();
                        names.dedup();
                        return Ok(names);
                    }
                } else if resp.status().as_u16() == 401 || resp.status().as_u16() == 403 {
                    let status = resp.status();
                    let body = resp.text().await.unwrap_or_default();
                    return Err(map_http_status_error(status, &body, label));
                }
            }
        }

        let models_url = format!("{}/models", normalized_v1_root(clean_base));
        let resp = attach_auth(client.get(&models_url), api_key)
            .send()
            .await
            .map_err(|err| map_reqwest_error(err, label))?;

        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(map_http_status_error(status, &body, label));
        }

        let parsed: OpenAiModelsResponse = resp.json().await.map_err(|err| {
            AppError::Ai(format!(
                "No se pudo interpretar el listado de modelos de {label} ({err})."
            ))
        })?;

        let mut ids: Vec<String> = parsed.data.into_iter().map(|m| m.id).collect();
        ids.sort();
        ids.dedup();
        Ok(ids)
    }

    async fn stream_chat(
        &self,
        request: ChatRequest,
        cancel: Arc<AtomicBool>,
        mut on_delta: DeltaSink,
    ) -> Result<String, AppError> {
        let label = self.kind.display_name();
        let client = build_http_client(request.timeout_secs)?;
        let url = format!("{}/chat/completions", normalized_v1_root(&request.base_url));

        let payload = json!({
            "model": request.model,
            "messages": request.messages.iter().map(|m| json!({
                "role": m.role.as_str(),
                "content": m.content,
            })).collect::<Vec<_>>(),
            "temperature": request.temperature,
            "max_tokens": request.max_tokens,
            "stream": true,
        });

        let mut req_builder = attach_auth(client.post(&url), request.api_key.as_deref())
            .header("Content-Type", "application/json");
        if self.kind == ProviderKind::OpenRouter {
            req_builder = req_builder.header("X-Title", "Transcriptor");
        }

        let resp = req_builder
            .json(&payload)
            .send()
            .await
            .map_err(|err| map_reqwest_error(err, label))?;

        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(map_http_status_error(status, &body, label));
        }

        let mut full_text = String::new();
        drive_sse_stream(resp, label, &cancel, |_event_name, data| {
            let trimmed = data.trim();
            if trimmed.is_empty() {
                return Ok(true);
            }
            if trimmed == "[DONE]" {
                return Ok(false);
            }
            if let Some(msg) = crate::ai::sse_error_message(_event_name, trimmed) {
                return Err(AppError::Ai(format!("{label} devolvió un error: {msg}")));
            }
            if let Ok(chunk) = serde_json::from_str::<ChatCompletionChunk>(trimmed) {
                for choice in chunk.choices {
                    if let Some(delta) = choice.delta.and_then(|d| d.content) {
                        if !delta.is_empty() {
                            full_text.push_str(&delta);
                            on_delta(&delta);
                        }
                    }
                }
            }
            Ok(true)
        })
        .await?;

        Ok(full_text)
    }
}

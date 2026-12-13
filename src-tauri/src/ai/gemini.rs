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

pub struct GeminiProvider;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GeminiModelsResponse {
    #[serde(default)]
    models: Vec<GeminiModelEntry>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GeminiModelEntry {
    name: String,
    #[serde(default)]
    supported_generation_methods: Vec<String>,
}

#[derive(Deserialize)]
struct GeminiStreamChunk {
    #[serde(default)]
    candidates: Vec<GeminiCandidate>,
    #[serde(default, rename = "promptFeedback")]
    prompt_feedback: Option<GeminiPromptFeedback>,
}

#[derive(Deserialize)]
struct GeminiPromptFeedback {
    #[serde(default, rename = "blockReason")]
    block_reason: Option<String>,
}

#[derive(Deserialize)]
struct GeminiCandidate {
    content: Option<GeminiContent>,
    #[serde(default, rename = "finishReason")]
    finish_reason: Option<String>,
}

#[derive(Deserialize)]
struct GeminiContent {
    #[serde(default)]
    parts: Vec<GeminiPart>,
}

#[derive(Deserialize)]
struct GeminiPart {
    text: Option<String>,
}

fn require_api_key(api_key: Option<&str>) -> Result<&str, AppError> {
    api_key
        .map(str::trim)
        .filter(|k| !k.is_empty())
        .ok_or_else(|| {
            AppError::Ai(
                "Google Gemini requiere una API key configurada en el perfil.".to_string(),
            )
        })
}

fn normalized_root(base_url: &str) -> String {
    let clean = base_url.trim().trim_end_matches('/');
    clean.strip_suffix("/v1beta").unwrap_or(clean).to_string()
}

#[async_trait]
impl LlmProvider for GeminiProvider {
    async fn list_models(
        &self,
        base_url: &str,
        api_key: Option<&str>,
        timeout_secs: u64,
    ) -> Result<Vec<String>, AppError> {
        let key = require_api_key(api_key)?;
        let client = build_http_client(timeout_secs)?;
        let url = format!("{}/v1beta/models", normalized_root(base_url));

        let resp = client
            .get(&url)
            .header("x-goog-api-key", key)
            .send()
            .await
            .map_err(|err| map_reqwest_error(err, "Google Gemini"))?;

        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(map_http_status_error(status, &body, "Google Gemini"));
        }

        let parsed: GeminiModelsResponse = resp.json().await.map_err(|err| {
            AppError::Ai(format!(
                "No se pudo interpretar el listado de modelos de Gemini ({err})."
            ))
        })?;

        let mut models: Vec<String> = parsed
            .models
            .into_iter()
            .filter(|m| {
                m.supported_generation_methods.is_empty()
                    || m.supported_generation_methods
                        .iter()
                        .any(|method| method == "generateContent")
            })
            .map(|m| m.name.strip_prefix("models/").unwrap_or(&m.name).to_string())
            .collect();
        models.sort();
        models.dedup();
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
        let clean_model = request
            .model
            .trim()
            .strip_prefix("models/")
            .unwrap_or(request.model.trim());
        let url = format!(
            "{}/v1beta/models/{clean_model}:streamGenerateContent?alt=sse",
            normalized_root(&request.base_url)
        );

        let mut system_parts = Vec::new();
        let mut contents = Vec::new();
        for msg in &request.messages {
            match msg.role {
                ChatRole::System => system_parts.push(msg.content.as_str()),
                ChatRole::User => contents.push(json!({
                    "role": "user",
                    "parts": [{ "text": msg.content }],
                })),
                ChatRole::Assistant => contents.push(json!({
                    "role": "model",
                    "parts": [{ "text": msg.content }],
                })),
            }
        }

        let mut payload = json!({
            "contents": contents,
            "generationConfig": {
                "temperature": request.temperature,
                "maxOutputTokens": request.max_tokens.max(64),
            }
        });
        if !system_parts.is_empty() {
            payload["systemInstruction"] = json!({
                "parts": [{ "text": system_parts.join("\n\n") }]
            });
        }

        let resp = client
            .post(&url)
            .header("x-goog-api-key", key)
            .header("Content-Type", "application/json")
            .json(&payload)
            .send()
            .await
            .map_err(|err| map_reqwest_error(err, "Google Gemini"))?;

        let status = resp.status();
        if !status.is_success() {
            let err_body = resp.text().await.unwrap_or_default();
            return Err(map_http_status_error(status, &err_body, "Google Gemini"));
        }

        let mut full_text = String::new();
        drive_sse_stream(resp, "Google Gemini", &cancel, |_event_name, data| {
            let trimmed = data.trim();
            if trimmed.is_empty() || trimmed == "[DONE]" {
                return Ok(trimmed != "[DONE]");
            }
            // Errors mid-stream and blocked prompts arrive as data, not as HTTP status.
            if let Some(msg) = crate::ai::sse_error_message(_event_name, trimmed) {
                return Err(AppError::Ai(format!("Google Gemini devolvió un error: {msg}")));
            }
            if let Ok(chunk) = serde_json::from_str::<GeminiStreamChunk>(trimmed) {
                if let Some(reason) = chunk.prompt_feedback.as_ref().and_then(|f| f.block_reason.as_deref()) {
                    return Err(AppError::Ai(format!(
                        "Google Gemini ha bloqueado la petición ({reason}). Reformula el texto o usa otro proveedor."
                    )));
                }
                for cand in chunk.candidates {
                    if cand.finish_reason.as_deref() == Some("SAFETY") {
                        return Err(AppError::Ai(
                            "Google Gemini ha cortado la respuesta por seguridad. Reformula la pregunta o usa otro proveedor.".to_string(),
                        ));
                    }
                    if let Some(content) = cand.content {
                        for part in content.parts {
                            if let Some(text) = part.text {
                                if !text.is_empty() {
                                    full_text.push_str(&text);
                                    on_delta(&text);
                                }
                            }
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

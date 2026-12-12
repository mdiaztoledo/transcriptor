use std::path::Path;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use ort::session::Session;
use ort::value::TensorRef;
use serde::Deserialize;
use serde_json::json;
use tokenizers::Tokenizer;

use crate::ai::{build_http_client, map_http_status_error, map_reqwest_error};
use crate::audio::vad::ort_environment;
use crate::db::rag::EmbeddingSettingsRecord;
use crate::error::AppError;
use crate::models::catalog::{resolve_model_path, EMBEDDING_E5_SMALL_MODEL_ID};

const MAX_E5_TOKENS: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmbeddingProviderKind {
    Ollama,
    OpenAiCompat,
    LocalOnnx,
}

impl EmbeddingProviderKind {
    pub fn parse(raw: &str) -> Result<Self, AppError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "ollama" => Ok(Self::Ollama),
            "openai" | "openaicompat" | "openai_compat" | "lmstudio" | "custom" => {
                Ok(Self::OpenAiCompat)
            }
            "localonnx" | "local_onnx" | "onnx" | "local" => Ok(Self::LocalOnnx),
            other => Err(AppError::Ai(format!(
                "Proveedor de embeddings no soportado: «{other}»."
            ))),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ollama => "ollama",
            Self::OpenAiCompat => "openaiCompat",
            Self::LocalOnnx => "localOnnx",
        }
    }
}

pub fn l2_normalize(vec: &mut [f32]) {
    let norm_sq: f32 = vec.iter().map(|v| v * v).sum();
    let norm = norm_sq.sqrt();
    if norm > 1e-12 {
        for val in vec.iter_mut() {
            *val /= norm;
        }
    }
}

#[async_trait]
pub trait EmbeddingProvider: Send + Sync {
    fn model_label(&self) -> String;
    async fn embed_passages(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, AppError>;
    async fn embed_query(&self, query: &str) -> Result<Vec<f32>, AppError>;
}

pub struct OllamaEmbeddingProvider {
    pub base_url: String,
    pub model: String,
    pub api_key: Option<String>,
}

#[derive(Deserialize)]
struct OllamaEmbedResponse {
    #[serde(default)]
    embeddings: Vec<Vec<f32>>,
}

#[derive(Deserialize)]
struct OllamaLegacyEmbedResponse {
    embedding: Vec<f32>,
}

#[async_trait]
impl EmbeddingProvider for OllamaEmbeddingProvider {
    fn model_label(&self) -> String {
        format!("ollama:{}", self.model)
    }

    async fn embed_passages(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, AppError> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let client = build_http_client(90)?;
        let root = self
            .base_url
            .trim()
            .trim_end_matches('/')
            .strip_suffix("/v1")
            .unwrap_or(self.base_url.trim().trim_end_matches('/'));
        let url = format!("{root}/api/embed");

        let mut req = client.post(&url).json(&json!({
            "model": self.model,
            "input": texts,
        }));
        if let Some(key) = self.api_key.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
            req = req.bearer_auth(key);
        }

        let resp = req
            .send()
            .await
            .map_err(|err| map_reqwest_error(err, "Ollama Embeddings"))?;
        let status = resp.status();

        if status.is_success() {
            let mut parsed: OllamaEmbedResponse = resp.json().await.map_err(|err| {
                AppError::Ai(format!("Respuesta inválida de Ollama /api/embed ({err})."))
            })?;
            if parsed.embeddings.len() != texts.len() {
                return Err(AppError::Ai(
                    "Ollama devolvió un número inesperado de embeddings.".to_string(),
                ));
            }
            for vec in &mut parsed.embeddings {
                l2_normalize(vec);
            }
            return Ok(parsed.embeddings);
        }

        // Legacy Ollama (<0.3) fallback using `/api/embeddings` one prompt at a time.
        if status.as_u16() == 404 {
            let legacy_url = format!("{root}/api/embeddings");
            let mut out = Vec::with_capacity(texts.len());
            for text in texts {
                let mut lreq = client.post(&legacy_url).json(&json!({
                    "model": self.model,
                    "prompt": text,
                }));
                if let Some(key) = self.api_key.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
                    lreq = lreq.bearer_auth(key);
                }
                let lresp = lreq
                    .send()
                    .await
                    .map_err(|err| map_reqwest_error(err, "Ollama Embeddings"))?;
                let lstatus = lresp.status();
                if !lstatus.is_success() {
                    let body = lresp.text().await.unwrap_or_default();
                    return Err(map_http_status_error(lstatus, &body, "Ollama Embeddings"));
                }
                let mut parsed: OllamaLegacyEmbedResponse = lresp.json().await.map_err(|err| {
                    AppError::Ai(format!("Respuesta inválida en /api/embeddings ({err})."))
                })?;
                l2_normalize(&mut parsed.embedding);
                out.push(parsed.embedding);
            }
            return Ok(out);
        }

        let body = resp.text().await.unwrap_or_default();
        Err(map_http_status_error(status, &body, "Ollama Embeddings"))
    }

    async fn embed_query(&self, query: &str) -> Result<Vec<f32>, AppError> {
        let mut results = self.embed_passages(&[query.to_string()]).await?;
        results.pop().ok_or_else(|| {
            AppError::Ai("Ollama no devolvió el embedding de la consulta.".to_string())
        })
    }
}

pub struct OpenAiCompatEmbeddingProvider {
    pub base_url: String,
    pub model: String,
    pub api_key: Option<String>,
}

#[derive(Deserialize)]
struct OpenAiEmbedResponse {
    #[serde(default)]
    data: Vec<OpenAiEmbedItem>,
}

#[derive(Deserialize)]
struct OpenAiEmbedItem {
    index: usize,
    embedding: Vec<f32>,
}

#[async_trait]
impl EmbeddingProvider for OpenAiCompatEmbeddingProvider {
    fn model_label(&self) -> String {
        format!("openai:{}", self.model)
    }

    async fn embed_passages(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, AppError> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let client = build_http_client(90)?;
        let clean_base = self.base_url.trim().trim_end_matches('/');
        let root = if clean_base.ends_with("/v1") {
            clean_base.to_string()
        } else {
            format!("{clean_base}/v1")
        };
        let url = format!("{root}/embeddings");

        let mut req = client.post(&url).json(&json!({
            "model": self.model,
            "input": texts,
        }));
        if let Some(key) = self.api_key.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
            req = req.bearer_auth(key);
        }

        let resp = req
            .send()
            .await
            .map_err(|err| map_reqwest_error(err, "OpenAI Embeddings"))?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(map_http_status_error(status, &body, "OpenAI Embeddings"));
        }

        let mut parsed: OpenAiEmbedResponse = resp.json().await.map_err(|err| {
            AppError::Ai(format!("Respuesta inválida de /v1/embeddings ({err})."))
        })?;
        parsed.data.sort_by_key(|item| item.index);
        if parsed.data.len() != texts.len() {
            return Err(AppError::Ai(
                "El servidor devolvió un número de vectores distinto al enviado.".to_string(),
            ));
        }

        let mut vectors: Vec<Vec<f32>> = parsed
            .data
            .into_iter()
            .map(|mut item| {
                l2_normalize(&mut item.embedding);
                item.embedding
            })
            .collect();
        if vectors.iter().any(Vec::is_empty) {
            return Err(AppError::Ai("El proveedor devolvió vectores vacíos.".to_string()));
        }
        vectors.shrink_to_fit();
        Ok(vectors)
    }

    async fn embed_query(&self, query: &str) -> Result<Vec<f32>, AppError> {
        let mut results = self.embed_passages(&[query.to_string()]).await?;
        results.pop().ok_or_else(|| {
            AppError::Ai("No se recibió vector de consulta desde el endpoint.".to_string())
        })
    }
}

pub struct LocalOnnxEmbeddingProvider {
    session: Arc<Mutex<Session>>,
    tokenizer: Arc<Tokenizer>,
    needs_token_type_ids: bool,
}

impl LocalOnnxEmbeddingProvider {
    pub fn load(onnx_model_path: &Path) -> Result<Self, AppError> {
        if !onnx_model_path.is_file() {
            return Err(AppError::Model(
                "No se encontró el modelo local «Multilingual-E5-Small». Descárgalo en el Gestor de modelos."
                    .to_string(),
            ));
        }

        let tokenizer_path = onnx_model_path
            .parent()
            .map(|p| p.join("tokenizer.json"))
            .ok_or_else(|| AppError::Model("Ruta inválida para tokenizer.json.".to_string()))?;

        if !tokenizer_path.is_file() {
            return Err(AppError::Model(format!(
                "Falta tokenizer.json junto al modelo en {}. Vuelve a pulsar Descargar en el Gestor de modelos.",
                tokenizer_path.display()
            )));
        }

        let tokenizer = Tokenizer::from_file(&tokenizer_path).map_err(|err| {
            AppError::Model(format!(
                "No se pudo cargar tokenizer.json de Multilingual-E5-Small ({err})."
            ))
        })?;

        let env = ort_environment()?;
        let mut builder = Session::builder(env).map_err(|err| {
            AppError::Ai(format!("No se pudo preparar sesión ONNX de embeddings ({err})."))
        })?;
        builder = builder.with_intra_threads(2).map_err(|err| {
            AppError::Ai(format!("No se pudieron configurar hilos ONNX ({err})."))
        })?;
        let session = builder.commit_from_file(onnx_model_path).map_err(|err| {
            AppError::Ai(format!(
                "No se pudo cargar el modelo ONNX de embeddings desde {}: {err}",
                onnx_model_path.display()
            ))
        })?;

        let needs_token_type_ids = session
            .inputs()
            .iter()
            .any(|input| input.name() == "token_type_ids");

        Ok(Self {
            session: Arc::new(Mutex::new(session)),
            tokenizer: Arc::new(tokenizer),
            needs_token_type_ids,
        })
    }

    fn embed_prefixed_sync(
        session_arc: &Arc<Mutex<Session>>,
        tokenizer: &Tokenizer,
        needs_token_type_ids: bool,
        prefixed_texts: Vec<String>,
    ) -> Result<Vec<Vec<f32>>, AppError> {
        if prefixed_texts.is_empty() {
            return Ok(Vec::new());
        }

        let encodings = tokenizer
            .encode_batch(prefixed_texts, true)
            .map_err(|err| AppError::Ai(format!("Error tokenizando texto para E5 ({err}).")))?;

        let batch_size = encodings.len();
        let seq_len = encodings
            .iter()
            .map(|enc| enc.get_ids().len().min(MAX_E5_TOKENS))
            .max()
            .unwrap_or(1)
            .max(1);

        let mut input_ids = vec![0_i64; batch_size * seq_len];
        let mut attention_mask = vec![0_i64; batch_size * seq_len];
        let mut token_type_ids = vec![0_i64; batch_size * seq_len];

        for (row_idx, enc) in encodings.iter().enumerate() {
            let ids = enc.get_ids();
            let mask = enc.get_attention_mask();
            let types = enc.get_type_ids();
            let len = ids.len().min(seq_len);
            let offset = row_idx * seq_len;

            for i in 0..len {
                input_ids[offset + i] = i64::from(ids[i]);
                attention_mask[offset + i] = i64::from(mask.get(i).copied().unwrap_or(1));
                token_type_ids[offset + i] = i64::from(types.get(i).copied().unwrap_or(0));
            }
        }

        let ids_tensor = TensorRef::from_array_view(([batch_size, seq_len], input_ids.as_slice()))
            .map_err(|err| AppError::Ai(format!("Error preparando input_ids ONNX ({err}).")))?;
        let mask_tensor =
            TensorRef::from_array_view(([batch_size, seq_len], attention_mask.as_slice()))
                .map_err(|err| {
                    AppError::Ai(format!("Error preparando attention_mask ONNX ({err})."))
                })?;

        let mut session = session_arc
            .lock()
            .map_err(|_| AppError::Ai("No se pudo bloquear la sesión ONNX.".to_string()))?;

        let outputs = if needs_token_type_ids {
            let type_tensor =
                TensorRef::from_array_view(([batch_size, seq_len], token_type_ids.as_slice()))
                    .map_err(|err| {
                        AppError::Ai(format!("Error preparando token_type_ids ONNX ({err})."))
                    })?;
            session
                .run(ort::inputs![
                    "input_ids" => ids_tensor,
                    "attention_mask" => mask_tensor,
                    "token_type_ids" => type_tensor,
                ])
                .map_err(|err| AppError::Ai(format!("Fallo inferencia ONNX E5 ({err}).")))?
        } else {
            session
                .run(ort::inputs![
                    "input_ids" => ids_tensor,
                    "attention_mask" => mask_tensor,
                ])
                .map_err(|err| AppError::Ai(format!("Fallo inferencia ONNX E5 ({err}).")))?
        };

        let fallback_ref;
        let output_val = match outputs
            .get("last_hidden_state")
            .or_else(|| outputs.get("sentence_embedding"))
        {
            Some(v) => v,
            None => {
                fallback_ref = outputs.values().next().ok_or_else(|| {
                    AppError::Ai(
                        "El modelo ONNX de embeddings no devolvió ningún tensor.".to_string(),
                    )
                })?;
                &*fallback_ref
            }
        };

        let (shape, raw) = output_val
            .try_extract_tensor::<f32>()
            .map_err(|err| AppError::Ai(format!("Error extrayendo tensor ONNX ({err}).")))?;

        let dims: Vec<usize> = shape
            .iter()
            .map(|&d| usize::try_from(d.max(0)).unwrap_or(0))
            .collect();

        let mut results = Vec::with_capacity(batch_size);
        if dims.len() == 2 && dims[0] == batch_size {
            let hidden = dims[1];
            for row_idx in 0..batch_size {
                let start = row_idx * hidden;
                let mut vec = raw[start..start + hidden].to_vec();
                l2_normalize(&mut vec);
                results.push(vec);
            }
            return Ok(results);
        }

        if dims.len() == 3 && dims[0] == batch_size && dims[1] == seq_len {
            let hidden = dims[2];
            for row_idx in 0..batch_size {
                let mut pooled = vec![0.0_f32; hidden];
                let mut weight_sum = 0.0_f32;
                for tok_idx in 0..seq_len {
                    if attention_mask[row_idx * seq_len + tok_idx] == 0 {
                        continue;
                    }
                    weight_sum += 1.0;
                    let base = (row_idx * seq_len + tok_idx) * hidden;
                    for d in 0..hidden {
                        pooled[d] += raw[base + d];
                    }
                }
                if weight_sum > 0.0 {
                    for val in &mut pooled {
                        *val /= weight_sum;
                    }
                }
                l2_normalize(&mut pooled);
                results.push(pooled);
            }
            return Ok(results);
        }

        Err(AppError::Ai(format!(
            "Forma inesperada de salida en embeddings ONNX: {dims:?}"
        )))
    }
}

#[async_trait]
impl EmbeddingProvider for LocalOnnxEmbeddingProvider {
    fn model_label(&self) -> String {
        "onnx:multilingual-e5-small".to_string()
    }

    async fn embed_passages(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, AppError> {
        let prefixed: Vec<String> = texts.iter().map(|t| format!("passage: {t}")).collect();
        let sess = Arc::clone(&self.session);
        let tok = Arc::clone(&self.tokenizer);
        let needs_types = self.needs_token_type_ids;

        tokio::task::spawn_blocking(move || {
            Self::embed_prefixed_sync(&sess, &tok, needs_types, prefixed)
        })
        .await
        .map_err(|err| AppError::Ai(format!("Error en tarea ONNX de embeddings ({err}).")))?
    }

    async fn embed_query(&self, query: &str) -> Result<Vec<f32>, AppError> {
        let prefixed = vec![format!("query: {query}")];
        let sess = Arc::clone(&self.session);
        let tok = Arc::clone(&self.tokenizer);
        let needs_types = self.needs_token_type_ids;

        let mut vecs = tokio::task::spawn_blocking(move || {
            Self::embed_prefixed_sync(&sess, &tok, needs_types, prefixed)
        })
        .await
        .map_err(|err| AppError::Ai(format!("Error en tarea ONNX de embeddings ({err}).")))??;

        vecs.pop()
            .ok_or_else(|| AppError::Ai("No se obtuvo vector para la consulta.".to_string()))
    }
}

pub fn build_embedding_provider(
    settings: &EmbeddingSettingsRecord,
    api_key: Option<String>,
    models_dir: &Path,
    registry_path: &Path,
) -> Result<Box<dyn EmbeddingProvider>, AppError> {
    match EmbeddingProviderKind::parse(&settings.provider_kind)? {
        EmbeddingProviderKind::Ollama => {
            if settings.model.trim().is_empty() {
                return Err(AppError::Ai(
                    "Configura el nombre del modelo de embeddings en Ollama (ej. nomic-embed-text o bge-m3)."
                        .to_string(),
                ));
            }
            Ok(Box::new(OllamaEmbeddingProvider {
                base_url: settings.base_url.clone(),
                model: settings.model.clone(),
                api_key,
            }))
        }
        EmbeddingProviderKind::OpenAiCompat => {
            if settings.model.trim().is_empty() {
                return Err(AppError::Ai(
                    "Configura el modelo de embeddings OpenAI-compatible.".to_string(),
                ));
            }
            Ok(Box::new(OpenAiCompatEmbeddingProvider {
                base_url: settings.base_url.clone(),
                model: settings.model.clone(),
                api_key,
            }))
        }
        EmbeddingProviderKind::LocalOnnx => {
            let model_path =
                resolve_model_path(EMBEDDING_E5_SMALL_MODEL_ID, models_dir, registry_path)
                    .map_err(|_| {
                        AppError::Model(
                            "El modelo local «Multilingual-E5-Small» no está descargado todavía. Descárgalo en «Gestor de modelos»."
                                .to_string(),
                        )
                    })?;
            Ok(Box::new(LocalOnnxEmbeddingProvider::load(&model_path)?))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;
    use crate::db::Database;

    async fn read_http(socket: &mut tokio::net::TcpStream) -> String {
        let mut buf = vec![0_u8; 8_192];
        let mut out = String::new();
        loop {
            match tokio::time::timeout(Duration::from_millis(150), socket.read(&mut buf)).await {
                Ok(Ok(0)) | Err(_) => break,
                Ok(Ok(n)) => {
                    out.push_str(&String::from_utf8_lossy(&buf[..n]));
                    if out.contains("\r\n\r\n") {
                        break;
                    }
                }
                Ok(Err(_)) => break,
            }
        }
        out
    }

    #[test]
    fn mock_http_embeddings_ollama_legacy_fallback_and_openai_dynamic_dim() {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let addr = listener.local_addr().expect("addr");

            let srv = tokio::spawn(async move {
                for step in 0..4 {
                    let (mut socket, _) = listener.accept().await.expect("accept");
                    let req = read_http(&mut socket).await;
                    if step == 0 && req.starts_with("POST /api/embed ") {
                        let mut v = vec![0.0_f32; 384];
                        v[0] = 3.0;
                        v[1] = 4.0;
                        let body = serde_json::json!({ "embeddings": [v] }).to_string();
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        socket.write_all(resp.as_bytes()).await.expect("write");
                    } else if req.starts_with("POST /api/embed ") {
                        let resp = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                        socket.write_all(resp.as_bytes()).await.expect("write 404");
                    } else if req.starts_with("POST /api/embeddings ") {
                        let mut v = vec![0.0_f32; 384];
                        v[2] = 5.0;
                        let body = serde_json::json!({ "embedding": v }).to_string();
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        socket.write_all(resp.as_bytes()).await.expect("write legacy");
                    } else if req.starts_with("POST /v1/embeddings ") {
                        let mut v = vec![0.0_f32; 768];
                        v[10] = 2.0;
                        let body = serde_json::json!({
                            "data": [{ "index": 0, "embedding": v }]
                        })
                        .to_string();
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        socket.write_all(resp.as_bytes()).await.expect("write openai");
                    }
                }
            });

            let base_url = format!("http://{addr}");
            let ollama = OllamaEmbeddingProvider {
                base_url: base_url.clone(),
                model: "bge-m3".to_string(),
                api_key: None,
            };

            let v1 = ollama.embed_query("hola").await.expect("ollama modern embed");
            assert_eq!(v1.len(), 384);
            assert!((v1[0] - 0.6).abs() < 1e-4);
            assert!((v1[1] - 0.8).abs() < 1e-4);

            let v2 = ollama.embed_query("hola legacy").await.expect("ollama legacy fallback");
            assert_eq!(v2.len(), 384);
            assert!((v2[2] - 1.0).abs() < 1e-4);

            let openai = OpenAiCompatEmbeddingProvider {
                base_url,
                model: "text-embedding-3-small".to_string(),
                api_key: Some("sk-test".to_string()),
            };
            let v768 = openai.embed_query("dimension 768").await.expect("openai 768d");
            assert_eq!(v768.len(), 768);
            assert!((v768[10] - 1.0).abs() < 1e-4);

            let mut db = Database::open_in_memory().expect("db");
            db.reset_vector_index_for_dim(768).expect("reset dim 768");
            assert_eq!(db.get_active_embedding_dim().expect("dim"), 768);
            srv.await.expect("server");
        });
    }
}

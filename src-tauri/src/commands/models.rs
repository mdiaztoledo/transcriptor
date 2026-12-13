use std::path::PathBuf;
use std::sync::Arc;

use tauri::{AppHandle, State};

use crate::audio::vad::VadConfig;
use crate::commands::system::AppState;
use crate::error::AppError;
use crate::models::catalog::{
    delete_model as delete_model_files, list_models, resolve_model_path, register_local_model,
    SILERO_VAD_MODEL_ID,
};
use crate::models::{ModelEngine, ModelStatusItem};
use crate::stt::whisper_engine::transcribe_wav_file;
use crate::stt::{OfflineTranscriptionResult, TranscribeOptions};

#[tauri::command]
pub fn list_model_catalog(state: State<'_, AppState>) -> Result<Vec<ModelStatusItem>, AppError> {
    let hardware = state
        .hardware
        .lock()
        .map_err(|_| AppError::Hardware("No se pudo leer el informe de hardware.".to_string()))?
        .clone();
    let states = state.downloader.snapshot_states();

    list_models(&state.models_dir, &state.registry_path, &hardware, &states)
}

#[tauri::command]
pub async fn download_model(
    app: AppHandle,
    state: State<'_, AppState>,
    model_id: String,
) -> Result<Vec<ModelStatusItem>, AppError> {
    let downloader = Arc::clone(&state.downloader);
    let models_dir = state.models_dir.clone();
    let registry_path = state.registry_path.clone();

    // Re-downloading an engine replaces its folder: make sure no server runs from it.
    // The local AI server is simply restarted on the next question.
    if crate::models::catalog::find_catalog_entry(&model_id)
        .map(|e| e.engine == crate::models::ModelEngine::LlamaRuntime)
        .unwrap_or(false)
    {
        let server = Arc::clone(&state.local_llm);
        let _ = tokio::task::spawn_blocking(move || server.stop()).await;
    }

    downloader
        .download_model(&model_id, &models_dir, &registry_path, Some(app))
        .await?;

    list_model_catalog(state)
}

#[tauri::command]
pub fn pause_model_download(state: State<'_, AppState>, model_id: String) -> Result<(), AppError> {
    state.downloader.pause(&model_id)
}

#[tauri::command]
pub fn cancel_model_download(state: State<'_, AppState>, model_id: String) -> Result<(), AppError> {
    state.downloader.cancel(&model_id, &state.models_dir, &state.registry_path)
}

#[tauri::command]
pub fn delete_model(state: State<'_, AppState>, model_id: String) -> Result<Vec<ModelStatusItem>, AppError> {
    // A model loaded by the recording in progress cannot be removed from under it.
    let live = state.live_pipeline.status();
    if live.active && live.model_id.as_deref() == Some(model_id.as_str()) {
        return Err(AppError::Model(
            "Este modelo se está usando en la grabación en curso. Detén la grabación para poder borrarlo.".to_string(),
        ));
    }
    // Free the local AI server (it keeps its engine and the model file open).
    if let Some(entry) = crate::models::catalog::find_any_entry(&model_id, &state.registry_path) {
        if matches!(
            entry.engine,
            crate::models::ModelEngine::LlamaRuntime | crate::models::ModelEngine::LlamaCpp
        ) {
            state.local_llm.stop();
        }
    }
    delete_model_files(&model_id, &state.models_dir, &state.registry_path)?;
    list_model_catalog(state)
}

#[tauri::command]
pub async fn import_local_model(
    state: State<'_, AppState>,
    file_path: String,
    name: Option<String>,
    engine: ModelEngine,
) -> Result<Vec<ModelStatusItem>, AppError> {
    // Hashing a multi-GB model takes seconds: keep it off the UI thread.
    let path = PathBuf::from(file_path.trim());
    let registry = state.registry_path.clone();
    tokio::task::spawn_blocking(move || register_local_model(&registry, &path, name, engine))
        .await
        .map_err(|err| AppError::Model(format!("No se pudo registrar el modelo ({err}).")))??;
    list_model_catalog(state)
}

#[tauri::command]
pub async fn transcribe_wav_offline(
    state: State<'_, AppState>,
    wav_path: String,
    model_id: String,
    language: Option<String>,
    initial_prompt: Option<String>,
    use_vad: Option<bool>,
) -> Result<OfflineTranscriptionResult, AppError> {
    let model_path = resolve_model_path(&model_id, &state.models_dir, &state.registry_path)?;

    let vad_path = if use_vad.unwrap_or(true) {
        Some(resolve_model_path(
            SILERO_VAD_MODEL_ID,
            &state.models_dir,
            &state.registry_path,
        ).map_err(|_| {
            AppError::Model(
                "Silero VAD v5 no está descargado todavía. Descárgalo en el catálogo o desactiva el filtro VAD."
                    .to_string(),
            )
        })?)
    } else {
        None
    };

    let use_gpu = {
        let hw = state
            .hardware
            .lock()
            .map_err(|_| AppError::Hardware("No se pudo leer el estado de GPU.".to_string()))?;
        cfg!(any(feature = "whisper-cuda", feature = "whisper-vulkan"))
            && !matches!(hw.recommended_backend, crate::stt::hardware::ComputeBackend::Cpu)
    };

    let whisper = Arc::clone(&state.whisper);
    let wav = PathBuf::from(wav_path.trim());
    let options = TranscribeOptions {
        language: language.unwrap_or_else(|| "es".to_string()),
        initial_prompt,
        translate: false,
        threads: None,
        use_gpu,
        preview: false,
    };

    tokio::task::spawn_blocking(move || {
        let mut engine = whisper.lock().map_err(|_| {
            AppError::Stt("No se pudo acceder al motor de transcripción Whisper.".to_string())
        })?;
        transcribe_wav_file(
            &mut engine,
            &model_id,
            &model_path,
            vad_path.as_deref(),
            &wav,
            &options,
            &VadConfig::default(),
        )
    })
    .await
    .map_err(|err| {
        AppError::Stt(format!(
            "No se pudo completar la transcripción offline ({err})."
        ))
    })?
}

// --- Hugging Face search (GGUF chat models for the local assistant) ---

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HubRepoHit {
    pub id: String,
    pub downloads: u64,
    pub likes: u64,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HubFile {
    pub path: String,
    pub size_bytes: u64,
    pub sha256: Option<String>,
    /// e.g. "Q4_K_M", parsed from the file name.
    pub quant: String,
}

fn hub_client() -> Result<reqwest::Client, AppError> {
    reqwest::Client::builder()
        .user_agent("Transcriptor")
        .connect_timeout(std::time::Duration::from_secs(15))
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|err| AppError::Network(format!("No se pudo preparar la conexión ({err}).")))
}

/// Searches Hugging Face for GGUF repositories (most downloaded first).
#[tauri::command]
pub async fn search_hub_models(query: String) -> Result<Vec<HubRepoHit>, AppError> {
    #[derive(serde::Deserialize)]
    struct Raw {
        id: String,
        #[serde(default)]
        downloads: u64,
        #[serde(default)]
        likes: u64,
        #[serde(default, rename = "lastModified")]
        last_modified: Option<String>,
    }
    let q = query.trim();
    if q.len() < 2 {
        return Ok(Vec::new());
    }
    let encoded: String = q
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect();
    let url = format!("https://huggingface.co/api/models?search={encoded}&filter=gguf&sort=downloads&limit=30");
    let resp = hub_client()?
        .get(url)
        .send()
        .await
        .map_err(|err| AppError::Network(format!("No se pudo conectar con Hugging Face ({err}).")))?;
    if !resp.status().is_success() {
        return Err(AppError::Network(format!("Hugging Face respondió {}.", resp.status())));
    }
    let raw: Vec<Raw> = resp
        .json()
        .await
        .map_err(|err| AppError::Network(format!("Respuesta inesperada de Hugging Face ({err}).")))?;
    Ok(raw
        .into_iter()
        .map(|r| HubRepoHit { id: r.id, downloads: r.downloads, likes: r.likes, updated_at: r.last_modified })
        .collect())
}

fn quant_of(path: &str) -> String {
    let stem = path.trim_end_matches(".gguf");
    let known = [
        "UD-Q8_K_XL", "UD-Q6_K_XL", "UD-Q5_K_XL", "UD-Q4_K_XL", "UD-Q4_K_M", "UD-Q3_K_XL", "UD-Q2_K_XL", "UD-IQ2_M",
        "IQ4_NL", "IQ4_XS", "IQ3_M", "IQ3_XS", "IQ3_XXS", "IQ2_M", "IQ2_S", "IQ2_XS", "IQ2_XXS", "Q8_0", "Q6_K_L",
        "Q6_K", "Q5_K_L", "Q5_K_M", "Q5_K_S", "Q4_K_L", "Q4_K_M", "Q4_K_S", "Q4_0", "Q3_K_XL", "Q3_K_L", "Q3_K_M",
        "Q3_K_S", "Q2_K_L", "Q2_K", "BF16", "F16",
    ];
    known
        .iter()
        .find(|k| stem.to_ascii_uppercase().ends_with(&k.to_ascii_uppercase()))
        .map(|k| (*k).to_string())
        .unwrap_or_else(|| stem.rsplit(['-', '.']).next().unwrap_or("").to_string())
}

/// Lists the single-file GGUF weights of a repository (split files and vision
/// projectors are skipped: the local server loads one file).
#[tauri::command]
pub async fn list_hub_files(repo_id: String) -> Result<Vec<HubFile>, AppError> {
    #[derive(serde::Deserialize)]
    struct Lfs {
        oid: Option<String>,
        size: Option<u64>,
    }
    #[derive(serde::Deserialize)]
    struct Raw {
        path: String,
        #[serde(default)]
        size: Option<u64>,
        #[serde(default)]
        lfs: Option<Lfs>,
    }
    let repo = repo_id.trim();
    if repo.is_empty() || repo.contains("..") || repo.matches('/').count() != 1 {
        return Err(AppError::Model("Repositorio de Hugging Face no válido.".to_string()));
    }
    let resp = hub_client()?
        .get(format!("https://huggingface.co/api/models/{repo}/tree/main"))
        .send()
        .await
        .map_err(|err| AppError::Network(format!("No se pudo conectar con Hugging Face ({err}).")))?;
    if !resp.status().is_success() {
        return Err(AppError::Network(format!("Hugging Face respondió {}.", resp.status())));
    }
    let raw: Vec<Raw> = resp
        .json()
        .await
        .map_err(|err| AppError::Network(format!("Respuesta inesperada de Hugging Face ({err}).")))?;
    let mut files: Vec<HubFile> = raw
        .into_iter()
        .filter(|f| {
            let p = f.path.to_ascii_lowercase();
            p.ends_with(".gguf") && !p.contains("mmproj") && !p.contains("-of-0") && !p.contains('/')
        })
        .map(|f| {
            let size = f.lfs.as_ref().and_then(|l| l.size).or(f.size).unwrap_or(0);
            HubFile {
                quant: quant_of(&f.path),
                sha256: f.lfs.and_then(|l| l.oid),
                size_bytes: size,
                path: f.path,
            }
        })
        .collect();
    files.sort_by_key(|f| f.size_bytes);
    Ok(files)
}

/// Adds a Hugging Face GGUF file to the local catalog so it can be downloaded,
/// verified and used like the curated ones.
#[tauri::command]
pub fn add_hub_model(
    state: State<'_, AppState>,
    repo_id: String,
    file: String,
    size_bytes: u64,
    sha256: Option<String>,
) -> Result<Vec<ModelStatusItem>, AppError> {
    let repo = repo_id.trim();
    let file = file.trim();
    if !file.to_ascii_lowercase().ends_with(".gguf") || file.contains('/') || file.contains('\\') || file.contains("..") {
        return Err(AppError::Model("Archivo de modelo no válido.".to_string()));
    }
    let slug: String = format!("{repo}-{file}")
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .collect();
    let display = repo.rsplit('/').next().unwrap_or(repo).trim_end_matches("-GGUF").trim_end_matches("-gguf");
    let ram = size_bytes / (1024 * 1024) + 1_500;
    let entry = crate::models::ModelCatalogEntry {
        id: format!("hub-{}", slug.trim_matches('-')),
        name: format!("{display} ({})", quant_of(file)),
        engine: ModelEngine::LlamaCpp,
        filename: format!("llm/{file}"),
        url: format!("https://huggingface.co/{repo}/resolve/main/{file}"),
        size_bytes,
        sha256: sha256.filter(|s| s.len() == 64),
        languages: vec!["multilingual".to_string()],
        estimated_vram_mb: ram,
        estimated_ram_mb: ram,
        spanish_quality: "Según modelo".to_string(),
        relative_speed: "Según modelo".to_string(),
        description: format!("Añadido desde Hugging Face: {repo}"),
    };
    crate::models::catalog::add_hub_model(&state.registry_path, entry)?;
    list_model_catalog(state)
}

#[cfg(test)]
mod hub_tests {
    use super::quant_of;

    #[test]
    fn parses_quantization_from_file_names() {
        assert_eq!(quant_of("Qwen3.5-4B-Q4_K_M.gguf"), "Q4_K_M");
        assert_eq!(quant_of("gemma-4-26B-A4B-it-UD-Q4_K_M.gguf"), "UD-Q4_K_M");
        assert_eq!(quant_of("Qwen4-35B-A3B-IQ2_XS.gguf"), "IQ2_XS");
    }
}

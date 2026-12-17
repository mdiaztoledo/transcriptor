use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::Serialize;
use tauri::State;

use crate::ai::AiStreamRegistry;
use crate::audio::capture::AudioManager;
use crate::db::{Database, DatabaseStatus};
use crate::error::AppError;
use crate::models::downloader::ModelDownloader;
use crate::stt::hardware::{detect_hardware, HardwareReport};
use crate::stt::pipeline::LivePipelineManager;
use crate::stt::whisper_engine::WhisperEngine;

/// Shared application state managed by Tauri.
pub struct AppState {
    pub db: Arc<Mutex<Database>>,
    pub hardware: Mutex<HardwareReport>,
    pub audio: Arc<AudioManager>,
    pub downloader: Arc<ModelDownloader>,
    pub whisper: Arc<Mutex<WhisperEngine>>,
    pub live_pipeline: Arc<LivePipelineManager>,
    pub ai_streams: Arc<AiStreamRegistry>,
    /// Imports and retranscriptions in progress (progress, cancel).
    pub jobs: Arc<crate::jobs::JobRegistry>,
    /// The transcription model kept in memory between tasks (the recording reuses it).
    pub engine_cache: Arc<crate::stt::engine_cache::EngineCache>,
    /// The activity queue: pause, recording in progress, running task.
    pub queue: Arc<crate::activity::QueueControl>,
    /// Set when the app is closing: the queue worker leaves.
    pub activity_stop: Arc<std::sync::atomic::AtomicBool>,
    pub local_llm: Arc<crate::ai::local_llm::LocalLlmServer>,
    /// `%LOCALAPPDATA%\\com.transcriptor.app`: runtime files and the bootstrap
    /// `locations.json` that points to the (movable) data and models folders.
    pub default_data_dir: PathBuf,
    pub app_data_dir: PathBuf,
    pub models_dir: PathBuf,
    pub audio_dir: PathBuf,
    pub registry_path: PathBuf,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemStatus {
    pub app_version: String,
    pub data_dir: String,
    pub models_dir: String,
    pub audio_dir: String,
    pub database: DatabaseStatus,
    pub hardware: HardwareReport,
}

#[tauri::command]
pub fn get_system_status(state: State<'_, AppState>) -> Result<SystemStatus, AppError> {
    let db_status = {
        let db = state
            .db
            .lock()
            .map_err(|_| AppError::Internal("No se pudo acceder a la base de datos.".to_string()))?;
        db.status()?
    };

    let hardware = state
        .hardware
        .lock()
        .map_err(|_| AppError::Hardware("No se pudo leer el informe de hardware.".to_string()))?
        .clone();

    Ok(SystemStatus {
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        data_dir: state.app_data_dir.to_string_lossy().into_owned(),
        models_dir: state.models_dir.to_string_lossy().into_owned(),
        audio_dir: state.audio_dir.to_string_lossy().into_owned(),
        database: db_status,
        hardware,
    })
}

#[tauri::command]
pub async fn refresh_hardware_report(
    state: State<'_, AppState>,
) -> Result<HardwareReport, AppError> {
    let report = tokio::task::spawn_blocking(detect_hardware)
        .await
        .map_err(|err| {
            AppError::Hardware(format!(
                "No se pudo completar la actualización de hardware ({err})."
            ))
        })?;

    let mut guard = state
        .hardware
        .lock()
        .map_err(|_| AppError::Hardware("No se pudo actualizar el informe de hardware.".to_string()))?;
    *guard = report.clone();

    Ok(report)
}

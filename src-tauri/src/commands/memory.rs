//! The models loaded in memory right now, what each one uses (RAM and video memory),
//! and the commands to unload them on purpose.

use serde::Serialize;
use tauri::State;

use crate::commands::system::AppState;
use crate::error::AppError;
use crate::memory::{of, vram_by_pid, ProcessMemory};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadedModel {
    /// "transcription" | "local-ai"
    pub kind: String,
    pub name: String,
    /// Used by a task (transcription) or a recording, so unloading must ask first.
    pub in_use: bool,
    /// Which task holds it, when one does.
    pub in_use_by: Option<String>,
    /// What it takes, measured when it was loaded. `None` when it could not be measured:
    /// nothing is shown rather than a misleading 0.
    pub memory: Option<ProcessMemory>,
    /// Idle models are released on their own after this many seconds (0 = not automatic).
    pub auto_release_secs: u64,
    /// Whether this is the GPU server (its memory lives in video memory).
    pub gpu: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryReport {
    pub models: Vec<LoadedModel>,
    /// The sum over the models that could be measured (not the whole app).
    pub total: Option<ProcessMemory>,
}

fn model_name(key: &crate::stt::engine_cache::EngineKey) -> String {
    key.path.file_name().and_then(|n| n.to_str()).unwrap_or("modelo").to_string()
}

#[tauri::command]
pub fn loaded_models(state: State<'_, AppState>) -> Result<MemoryReport, AppError> {
    let vram = vram_by_pid();
    let mut models = Vec::new();
    let cache = &state.engine_cache;

    // The model a running task holds: shown as in use, with the task and its size as
    // measured when it was loaded (it does not change while it runs).
    if let Some(key) = state.queue.holding() {
        let running_name = state.queue.running().and_then(|id| {
            state.db.lock().ok().and_then(|db| db.get_activity(&id).ok()).map(|t| t.label)
        });
        models.push(LoadedModel {
            kind: "transcription".into(),
            name: model_name(&key),
            in_use: true,
            in_use_by: Some(running_name.unwrap_or_else(|| "una tarea de Actividad".to_string())),
            memory: cache.footprint(&key),
            auto_release_secs: 0,
            gpu: key.use_gpu,
        });
    }
    // The idle model kept for reuse: a GPU server is measured live; else its load size.
    if let Some((key, pid, _)) = cache.idle_details() {
        let memory = match pid.map(|p| of(p, &vram)) {
            Some(m) if m.ram_bytes + m.vram_bytes > 0 => Some(m),
            _ => cache.footprint(&key),
        };
        models.push(LoadedModel {
            kind: "transcription".into(),
            name: model_name(&key),
            in_use: false,
            in_use_by: None,
            memory,
            auto_release_secs: crate::stt::engine_cache::IDLE_RELEASE.as_secs(),
            gpu: key.use_gpu,
        });
    }
    // The model the recording in progress uses (not unloadable from here).
    if state.live_pipeline.status().active {
        if let Some(key) = state.live_pipeline.recording_model() {
            models.push(LoadedModel {
                kind: "transcription".into(),
                name: model_name(&key),
                in_use: true,
                in_use_by: Some("Grabación en curso".into()),
                memory: cache.footprint(&key),
                auto_release_secs: 0,
                gpu: key.use_gpu,
            });
        }
    }

    // Local AI model: its own process, measured live.
    let llm = state.local_llm.status(&state.models_dir);
    if llm.running {
        let busy = state.ai_streams.any_active();
        let memory = state.local_llm.pid().map(|p| of(p, &vram)).filter(|m| m.ram_bytes + m.vram_bytes > 0);
        models.push(LoadedModel {
            kind: "local-ai".into(),
            name: llm.model_id.clone().unwrap_or_else(|| "modelo local".to_string()),
            in_use: busy,
            in_use_by: busy.then(|| "Respuesta de la IA".to_string()),
            memory,
            auto_release_secs: 0,
            gpu: llm.backend.as_deref().is_some_and(|b| b != "cpu"),
        });
    }

    let known: Vec<ProcessMemory> = models.iter().filter_map(|m| m.memory).collect();
    let total = (!known.is_empty()).then(|| ProcessMemory {
        ram_bytes: known.iter().map(|m| m.ram_bytes).sum(),
        vram_bytes: known.iter().map(|m| m.vram_bytes).sum(),
    });
    Ok(MemoryReport { models, total })
}

/// What a model needs to be unloaded: the task using it, if any. The UI asks the user
/// (pause the task, cancel it, or do nothing) before calling `unload_model`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnloadCheck {
    pub in_use: bool,
    pub task: Option<String>,
}

#[tauri::command]
pub fn check_unload_transcription(state: State<'_, AppState>) -> UnloadCheck {
    let task = state.queue.running();
    let recording = state.live_pipeline.status().active;
    UnloadCheck {
        in_use: task.is_some() || recording,
        task: if recording { Some("Grabación en curso".to_string()) } else { task },
    }
}

/// Frees the transcription model from memory. Refused while a recording uses it: stopping
/// a recording is the user's choice, not a side effect of this.
#[tauri::command]
pub fn unload_transcription_model(state: State<'_, AppState>) -> Result<bool, AppError> {
    if state.live_pipeline.status().active {
        return Err(AppError::Stt("Hay una grabación en curso que usa este modelo. Deténla antes de descargarlo.".to_string()));
    }
    if state.queue.holding().is_some() {
        return Err(AppError::Stt("Una tarea está usando este modelo. Pausa o cancela la tarea antes de descargarlo.".to_string()));
    }
    let was = state.engine_cache.idle_key().is_some();
    state.engine_cache.clear();
    // Said plainly: nothing to unload is not a success that hides a model still in memory.
    if !was {
        return Err(AppError::Stt("No había ningún modelo de transcripción cargado en memoria.".to_string()));
    }
    Ok(true)
}

/// Frees the local AI model from memory (it loads again on the next question).
#[tauri::command]
pub async fn unload_local_ai_model(state: State<'_, AppState>) -> Result<(), AppError> {
    if state.ai_streams.any_active() {
        return Err(AppError::Ai("La IA está respondiendo ahora. Espera a que termine o cancela la respuesta.".to_string()));
    }
    let server = std::sync::Arc::clone(&state.local_llm);
    tokio::task::spawn_blocking(move || server.stop())
        .await
        .map_err(|err| AppError::Ai(format!("No se pudo descargar la IA local ({err}).")))?;
    Ok(())
}

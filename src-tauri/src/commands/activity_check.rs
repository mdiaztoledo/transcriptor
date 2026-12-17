//! What is using this PC's models right now, for the warning shown before a recording.
//! Only the transcription model and the local AI model count: cloud AI and other
//! endpoints (LM Studio, Ollama) are the user's own, and indexing or downloads use
//! almost no compute.

use serde::Serialize;
use tauri::State;

use crate::commands::system::AppState;
use crate::error::AppError;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityLoad {
    /// Transcription tasks waiting or running in the queue.
    pub queued_transcriptions: usize,
    pub running_transcription: bool,
    /// A transcription model is loaded in memory, with its name.
    pub transcription_model_loaded: Option<String>,
    /// The local AI model is loaded in memory (idle or in use).
    pub local_ai_loaded: Option<String>,
    /// The local AI model is generating something right now.
    pub local_ai_busy: bool,
    /// The warning before a recording is needed: a task in progress would compete.
    pub conflicts: bool,
}

#[tauri::command]
pub fn activity_load(state: State<'_, AppState>) -> Result<ActivityLoad, AppError> {
    let open = {
        let db = state.db.lock().map_err(|_| AppError::Database("No se pudo acceder a SQLite.".to_string()))?;
        db.list_open_activity()?
    };
    let transcriptions: Vec<_> = open.iter().filter(|t| t.kind != "import_audio_only").collect();
    let running = open.iter().any(|t| t.status == "running");
    let transcription_model = state.engine_cache.idle_key().map(|k| k.path.file_name().and_then(|n| n.to_str()).unwrap_or("modelo").to_string());
    let llm = state.local_llm.status(&state.models_dir);
    let local_ai = llm.running.then(|| llm.model_id.clone().unwrap_or_else(|| "modelo local".to_string()));
    let local_ai_busy = state.ai_streams.any_active();
    // The warning only when there is a task in progress that would really compete: a
    // transcription in the queue or running, or a local AI answer being generated. A
    // model that is merely loaded and idle is not a reason to warn.
    let conflicts = !transcriptions.is_empty() || (local_ai.is_some() && local_ai_busy);
    Ok(ActivityLoad {
        queued_transcriptions: transcriptions.len(),
        running_transcription: running,
        transcription_model_loaded: transcription_model,
        local_ai_loaded: local_ai,
        local_ai_busy,
        conflicts,
    })
}

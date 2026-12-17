//! The activity screen's commands: list, pause and resume the queue, reorder, cancel,
//! clear the history.


use serde::Serialize;
use tauri::State;

use crate::commands::system::AppState;
use crate::db::activity::ActivityTaskRecord;
use crate::error::AppError;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityList {
    /// Running first, then the queue in order.
    pub open: Vec<ActivityTaskRecord>,
    pub history: Vec<ActivityTaskRecord>,
    pub paused: bool,
    pub running_id: Option<String>,
}

#[tauri::command]
pub fn list_activity(state: State<'_, AppState>) -> Result<ActivityList, AppError> {
    let db = state.db.lock().map_err(|_| AppError::Database("No se pudo acceder a SQLite.".to_string()))?;
    Ok(ActivityList {
        open: db.list_open_activity()?,
        history: db.list_activity_history()?,
        paused: state.queue.is_paused(),
        running_id: state.queue.running(),
    })
}

/// Pauses the queue: the running task waits between fragments and the model leaves
/// memory; nothing new starts.
#[tauri::command]
pub fn set_queue_paused(state: State<'_, AppState>, paused: bool) -> bool {
    state.queue.set_paused(paused);
    paused
}

/// Moves a queued task to position `to` among the queued ones (0 = next).
#[tauri::command]
pub fn move_activity(state: State<'_, AppState>, id: String, to: usize) -> Result<(), AppError> {
    let mut db = state.db.lock().map_err(|_| AppError::Database("No se pudo acceder a SQLite.".to_string()))?;
    db.move_queued_activity(&id, to)
}

/// Cancels a task: a running one stops at its next fragment; a queued one is dropped.
#[tauri::command]
pub fn cancel_activity(state: State<'_, AppState>, id: String) -> Result<(), AppError> {
    let was_running = state.queue.running().as_deref() == Some(id.as_str());
    if was_running {
        state.jobs.cancel(&id);
        state.queue.notify();
        return Ok(());
    }
    let db = state.db.lock().map_err(|_| AppError::Database("No se pudo acceder a SQLite.".to_string()))?;
    let task = db.get_activity(&id)?;
    if task.status != "queued" {
        return Err(AppError::Stt("Esa actividad ya no se puede cancelar.".to_string()));
    }
    db.finish_activity(&id, "cancelled", "Cancelada antes de empezar.", None)
}

#[tauri::command]
pub fn clear_activity_history(state: State<'_, AppState>) -> Result<usize, AppError> {
    let db = state.db.lock().map_err(|_| AppError::Database("No se pudo acceder a SQLite.".to_string()))?;
    db.clear_activity_history()
}

/// Queues an import: the file is transcribed later by the queue, in order.
#[tauri::command]
pub fn enqueue_import(state: State<'_, AppState>, options: crate::commands::stt::ImportOptions) -> Result<ActivityTaskRecord, AppError> {
    let id = uuid::Uuid::new_v4().to_string();
    let label = std::path::Path::new(options.file_path.trim())
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("archivo")
        .to_string();
    let params = serde_json::to_string(&options).map_err(|e| AppError::Internal(e.to_string()))?;
    let db = state.db.lock().map_err(|_| AppError::Database("No se pudo acceder a SQLite.".to_string()))?;
    let task = db.enqueue_activity(&id, "import", &label, options.target_session_id.as_deref(), &params)?;
    state.queue.notify();
    Ok(task)
}

/// Queues the missing stretches of a saved session (the ones left without text).
#[tauri::command]
pub fn enqueue_gaps(state: State<'_, AppState>, params: crate::activity::tasks::RetranscribeParams) -> Result<ActivityTaskRecord, AppError> {
    let id = uuid::Uuid::new_v4().to_string();
    let label = {
        let db = state.db.lock().map_err(|_| AppError::Database("No se pudo acceder a SQLite.".to_string()))?;
        db.get_session_summary(&params.session_id)?.title
    };
    if state.live_pipeline.is_busy(&params.session_id) {
        return Err(AppError::Stt("Esta sesión se está grabando o terminando de transcribir. Espera a que acabe.".to_string()));
    }
    let json = serde_json::to_string(&params).map_err(|e| AppError::Internal(e.to_string()))?;
    let db = state.db.lock().map_err(|_| AppError::Database("No se pudo acceder a SQLite.".to_string()))?;
    let task = db.enqueue_activity(&id, "gaps", &label, Some(&params.session_id), &json)?;
    state.queue.notify();
    Ok(task)
}

/// Queues a retranscription of a saved session.
#[tauri::command]
pub fn enqueue_retranscribe(
    state: State<'_, AppState>,
    params: crate::activity::tasks::RetranscribeParams,
) -> Result<ActivityTaskRecord, AppError> {
    let id = uuid::Uuid::new_v4().to_string();
    let label = {
        let db = state.db.lock().map_err(|_| AppError::Database("No se pudo acceder a SQLite.".to_string()))?;
        db.get_session_summary(&params.session_id)?.title
    };
    if state.live_pipeline.is_busy(&params.session_id) {
        return Err(AppError::Stt("Esta sesión se está grabando o terminando de transcribir. Espera a que acabe.".to_string()));
    }
    let json = serde_json::to_string(&params).map_err(|e| AppError::Internal(e.to_string()))?;
    let db = state.db.lock().map_err(|_| AppError::Database("No se pudo acceder a SQLite.".to_string()))?;
    let task = db.enqueue_activity(&id, "retranscribe", &label, Some(&params.session_id), &json)?;
    state.queue.notify();
    Ok(task)
}

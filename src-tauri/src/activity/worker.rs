//! The loop that runs the queue. One task at a time; between fragments of speech it
//! checks the pause and the cancel flag, so a pause takes effect within one fragment.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tauri::Manager;
use tracing::{info, warn};

use crate::activity::QueueControl;
use crate::commands::system::AppState;
use crate::db::activity::StoredTask;
use crate::error::AppError;

/// Starts the worker thread. It runs until the app exits.
pub fn spawn(app: tauri::AppHandle, control: Arc<QueueControl>, stop: Arc<AtomicBool>) {
    let _ = std::thread::Builder::new().name("activity-queue".to_string()).spawn(move || {
        loop {
            if stop.load(Ordering::Acquire) || !control.wait_while_waiting(&stop, &crate::jobs::CancelFlag::default()) {
                break;
            }
            let state = app.state::<AppState>();
            // An idle transcription model is released after the idle time, so a finished
            // import does not keep (video) memory for ever.
            if state.engine_cache.release_if_idle(crate::stt::engine_cache::IDLE_RELEASE) {
                info!("Modelo de transcripción liberado tras un rato sin usar");
            }
            let next = match state.db.lock() {
                Ok(db) => db.next_queued_activity(),
                Err(_) => Err(crate::error::AppError::Database("bloqueada".into())),
            };
            let record = match next {
                Ok(Some(r)) => r,
                Ok(None) => {
                    std::thread::sleep(Duration::from_millis(400));
                    continue;
                }
                Err(err) => {
                    // A database error must not spin the loop: back off and say so.
                    warn!(error = %err, "No se pudo leer la cola de actividades");
                    std::thread::sleep(Duration::from_secs(2));
                    continue;
                }
            };
            let params_json = match state.db.lock().map(|db| db.get_activity_params(&record.id)) {
                Ok(Ok(p)) => p,
                _ => {
                    std::thread::sleep(Duration::from_secs(1));
                    continue;
                }
            };
            let task = StoredTask { record: record.clone(), params_json };
            // Marked running only if it is still queued: a cancel that came in meanwhile
            // wins, and the task does not run.
            let started = state.db.lock().map_err(|_| AppError::Database("bloqueada".into())).and_then(|db| db.mark_activity_running(&record.id));
            if !matches!(started, Ok(true)) {
                continue;
            }
            // The cancel flag exists before any setup, so a cancel during setup is honoured.
            state.jobs.register(&record.id);
            control.set_running(Some(record.id.clone()));
            info!(task = %record.id, kind = %record.kind, "Actividad en marcha");
            // A panic in one task must not kill the worker: the task fails, the loop goes on.
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                crate::activity::tasks::run(&app, &state, &control, &task)
            }))
            .unwrap_or_else(|_| Err(AppError::Stt("La tarea falló de forma inesperada.".to_string())));
            control.set_running(None);
            // The task ended: it no longer holds a model.
            control.set_holding(None);
            state.jobs.remove(&record.id);
            // Closing the app is not a cancel: the task goes back to the queue for next time.
            if stop.load(Ordering::Acquire) && outcome.as_ref().err().is_some_and(is_cancel) {
                if let Ok(db) = state.db.lock() {
                    let _ = db.requeue_interrupted_activity();
                }
                announce(&app, &record.id);
                break;
            }
            let (status, message, session) = match outcome {
                Ok(done) => ("done", done.message, done.session_id),
                Err(err) if is_cancel(&err) => ("cancelled", "Cancelada.".to_string(), None),
                Err(err) => {
                    warn!(error = %err, "Actividad fallida");
                    ("failed", err.to_string(), None)
                }
            };
            if let Ok(db) = state.db.lock() {
                if let Err(err) = db.finish_activity(&record.id, status, &message, session.as_deref()) {
                    warn!(error = %err, "No se pudo guardar el resultado de la actividad");
                }
            }
            // The model stays only if the next task in the queue will use it; otherwise it
            // leaves memory now, as a recording's model does when the recording ends.
            if !next_task_uses_idle_model(&state) {
                state.engine_cache.clear();
            }
            announce(&app, &record.id);
        }
    });
}

/// Whether the next queued task needs the model the cache holds now.
fn next_task_uses_idle_model(state: &AppState) -> bool {
    let Some(idle) = state.engine_cache.idle_key() else { return false };
    let next = state.db.lock().ok().and_then(|db| db.next_queued_activity().ok().flatten());
    let Some(next) = next else { return false };
    let params = state.db.lock().ok().and_then(|db| db.get_activity_params(&next.id).ok());
    let Some(params) = params else { return false };
    // Every task kind stores its model id under "modelId".
    let model_id = serde_json::from_str::<serde_json::Value>(&params)
        .ok()
        .and_then(|v| v.get("modelId").and_then(|m| m.as_str()).map(ToString::to_string));
    let Some(model_id) = model_id else { return false };
    crate::models::catalog::resolve_model_with_engine(&model_id, &state.models_dir, &state.registry_path)
        .map(|(path, _)| path == idle.path)
        .unwrap_or(false)
}

/// Cancelling a task makes it stop with this error.
pub fn is_cancel(err: &AppError) -> bool {
    matches!(err, AppError::Stt(m) if m == "Cancelado.")
}

/// What a finished task reports.
pub struct Done {
    pub message: String,
    pub session_id: Option<String>,
}

/// Tells the windows that a task changed (the Activity screen refreshes on this).
pub fn announce(app: &tauri::AppHandle, id: &str) {
    use tauri::Emitter;
    let _ = app.emit("activity:changed", id.to_string());
}

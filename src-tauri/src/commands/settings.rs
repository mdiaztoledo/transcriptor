use std::sync::Arc;

use tauri::{AppHandle, State};

use crate::commands::system::AppState;
use crate::db::settings::{AppSettingsRecord, AudioRetentionReport, SaveAppSettingsInput};
use crate::desktop;
use crate::error::AppError;

#[tauri::command]
pub fn get_app_settings(state: State<'_, AppState>) -> Result<AppSettingsRecord, AppError> {
    let db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
    db.get_app_settings()
}

#[tauri::command]
pub fn save_app_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    input: SaveAppSettingsInput,
) -> Result<AppSettingsRecord, AppError> {
    let saved = {
        let db = state
            .db
            .lock()
            .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
        db.save_app_settings(&input)?
    };

    crate::stt::whisper_server::set_gpu_allowed(saved.acceleration != "cpu");
    // The settings are saved either way; a shortcut another app owns is reported, not
    // allowed to undo the rest of the save.
    let shortcuts = desktop::register_app_shortcuts(&app, &saved);
    desktop::sync_autostart(&app, saved.launch_at_login)?;
    if let Err(err) = shortcuts {
        return Err(AppError::Internal(format!("Ajustes guardados, pero: {err}")));
    }
    Ok(saved)
}

#[tauri::command]
pub async fn run_audio_retention_now(
    state: State<'_, AppState>,
) -> Result<AudioRetentionReport, AppError> {
    let db_arc = Arc::clone(&state.db);
    let audio_dir = state.audio_dir.clone();
    tokio::task::spawn_blocking(move || {
        let db = db_arc.lock().map_err(|_| {
            AppError::Database("No se pudo acceder a la base de datos.".to_string())
        })?;
        db.apply_audio_retention(&audio_dir)
    })
    .await
    .map_err(|err| {
        AppError::Database(format!("No se pudo ejecutar la retención de audio ({err})."))
    })?
}

#[tauri::command]
pub fn get_audio_storage_stats(
    state: State<'_, AppState>,
) -> Result<AudioRetentionReport, AppError> {
    let db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
    let (total_audio_files, total_audio_bytes) = db.compute_audio_storage_stats(&state.audio_dir)?;
    Ok(AudioRetentionReport {
        files_removed: 0,
        bytes_freed: 0,
        sessions_updated: 0,
        total_audio_files,
        total_audio_bytes,
    })
}

/// Must stay `async`: creating a WebView2 window from a synchronous command
/// deadlocks on Windows (blank, unclosable overlay).
#[tauri::command]
pub async fn toggle_overlay_window(app: AppHandle) -> Result<bool, AppError> {
    desktop::toggle_overlay_window(&app)
}

#[tauri::command]
pub async fn hide_overlay_window(app: AppHandle) -> Result<(), AppError> {
    desktop::hide_overlay_window(&app);
    Ok(())
}

/// Floating window with the controls; the main window goes to the tray.
#[tauri::command]
pub async fn enter_overlay_mode(app: AppHandle) -> Result<(), AppError> {
    desktop::enter_overlay_mode(&app)
}

/// Compact (controls only) or full (with subtitles) layout of the floating window.
#[tauri::command]
pub async fn set_overlay_compact(app: AppHandle, compact: bool) -> Result<(), AppError> {
    desktop::set_overlay_compact(&app, compact)
}

/// Main window back in front; the floating window is closed.
#[tauri::command]
pub async fn enter_main_mode(app: AppHandle) -> Result<(), AppError> {
    desktop::enter_main_mode(&app)
}

#[tauri::command]
pub fn show_main_window(app: AppHandle) -> Result<(), AppError> {
    desktop::show_main_window(&app)
}

// --- Storage locations (data folder and models folder) ---

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageLocations {
    pub data_dir: String,
    pub models_dir: String,
    pub default_data_dir: String,
    pub default_models_dir: String,
    pub restart_required: bool,
}

#[tauri::command]
pub fn get_storage_locations(state: State<'_, AppState>) -> StorageLocations {
    let pending = crate::paths::resolve(&state.default_data_dir);
    StorageLocations {
        data_dir: state.app_data_dir.to_string_lossy().into_owned(),
        models_dir: state.models_dir.to_string_lossy().into_owned(),
        default_data_dir: state.default_data_dir.to_string_lossy().into_owned(),
        default_models_dir: pending.data_dir.join("models").to_string_lossy().into_owned(),
        restart_required: pending.data_dir != state.app_data_dir || pending.models_dir != state.models_dir,
    }
}

/// Moves the data folder (database, audio, exports) or the models folder.
///
/// Files are *copied* to the new location while nothing writes to them (the
/// database is checkpointed first), then the new location is recorded and the
/// app must restart to use it. The old folder is left in place so nothing is lost
/// if the copy was incomplete; the UI tells the user they can delete it.
#[tauri::command]
pub async fn change_storage_location(
    state: State<'_, AppState>,
    kind: String,
    new_dir: Option<String>,
    copy_existing: bool,
) -> Result<StorageLocations, AppError> {
    if state.live_pipeline.status().active {
        return Err(AppError::Io("Detén la grabación antes de cambiar de carpeta.".to_string()));
    }
    let default_root = state.default_data_dir.clone();
    let mut loc = crate::paths::load_locations(&default_root);
    let target = new_dir
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(std::path::PathBuf::from);

    match kind.as_str() {
        "data" => {
            let from = state.app_data_dir.clone();
            let to = target.clone().unwrap_or_else(|| default_root.clone());
            if to != from {
                crate::paths::ensure_writable(&to)?;
                if crate::paths::is_within(&to, &from) && to != default_root {
                    return Err(AppError::Io(
                        "La nueva carpeta no puede estar dentro de la carpeta de datos actual.".to_string(),
                    ));
                }
                if copy_existing {
                    if to.join("transcriptor.db").exists() {
                        return Err(AppError::Io(format!(
                            "«{}» ya contiene una base de datos de Transcriptor. Elige otra carpeta o usa la existente sin copiar.",
                            to.display()
                        )));
                    }
                    {
                        let db = state.db.lock().map_err(|_| {
                            AppError::Database("No se pudo acceder a la base de datos.".to_string())
                        })?;
                        db.checkpoint()?;
                    }
                    let db_arc = Arc::clone(&state.db);
                    let (from_c, to_c) = (from.clone(), to.clone());
                    tokio::task::spawn_blocking(move || -> Result<(), AppError> {
                        // Hold the DB lock so nothing writes while the file is copied.
                        let _guard = db_arc.lock().map_err(|_| {
                            AppError::Database("No se pudo acceder a la base de datos.".to_string())
                        })?;
                        for name in ["transcriptor.db", "models_registry.json"] {
                            let src = from_c.join(name);
                            if src.is_file() {
                                std::fs::copy(&src, to_c.join(name))?;
                            }
                        }
                        for dir in ["audio", "exports"] {
                            let src = from_c.join(dir);
                            if src.is_dir() {
                                crate::paths::copy_dir_all(&src, &to_c.join(dir))?;
                            }
                        }
                        Ok(())
                    })
                    .await
                    .map_err(|err| AppError::Io(format!("No se pudieron copiar los datos ({err}).")))??;

                    // Audio paths are absolute: point them at the new folder in the copy.
                    let copied = crate::db::Database::open(&to.join("transcriptor.db"))?;
                    copied.rebase_audio_paths(
                        &from.join("audio").to_string_lossy(),
                        &to.join("audio").to_string_lossy(),
                    )?;
                }
            }
            loc.data_dir = target.filter(|t| *t != default_root).map(|t| t.to_string_lossy().into_owned());
        }
        "models" => {
            let from = state.models_dir.clone();
            if let Some(to) = target.as_ref() {
                crate::paths::ensure_writable(to)?;
                if crate::paths::is_within(to, &from) {
                    return Err(AppError::Io(
                        "La nueva carpeta no puede estar dentro de la carpeta de modelos actual.".to_string(),
                    ));
                }
                if copy_existing && from.is_dir() {
                    let (from_c, to_c) = (from.clone(), to.clone());
                    tokio::task::spawn_blocking(move || crate::paths::copy_dir_all(&from_c, &to_c))
                        .await
                        .map_err(|err| AppError::Io(format!("No se pudieron copiar los modelos ({err}).")))??;
                }
            }
            loc.models_dir = target.map(|t| t.to_string_lossy().into_owned());
        }
        other => {
            return Err(AppError::Io(format!("Tipo de carpeta desconocido: {other}.")));
        }
    }

    crate::paths::save_locations(&default_root, &loc)?;
    Ok(get_storage_locations(state))
}

/// Async on purpose: stopping a live session can take a while and a synchronous
/// command would freeze the window while it does.
#[tauri::command]
pub async fn restart_app(app: AppHandle, state: State<'_, AppState>) -> Result<(), AppError> {
    let pipeline = Arc::clone(&state.live_pipeline);
    let llm = Arc::clone(&state.local_llm);
    tokio::task::spawn_blocking(move || {
        let _ = pipeline.stop();
        pipeline.wait_for_drains();
        llm.stop();
    })
    .await
    .map_err(|err| AppError::Internal(format!("No se pudo preparar el reinicio ({err}).")))?;
    app.restart();
}

/// True when a new data or models folder has been chosen but the app has not been
/// restarted yet: anything recorded now would still go to the old folder.
pub fn storage_change_pending(state: &AppState) -> bool {
    let pending = crate::paths::resolve(&state.default_data_dir);
    pending.data_dir != state.app_data_dir || pending.models_dir != state.models_dir
}

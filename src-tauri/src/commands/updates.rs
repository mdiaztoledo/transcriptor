//! Look for a newer version on GitHub, download it and install it.

use tauri::{AppHandle, Emitter, State};

use crate::commands::system::AppState;
use crate::error::AppError;
use crate::updates::{self, UpdateInfo};

/// Compares the running version with the latest published one.
#[tauri::command]
pub async fn check_for_updates() -> Result<UpdateInfo, AppError> {
    updates::check(env!("CARGO_PKG_VERSION")).await
}

/// Downloads the installer of the latest version and verifies it. Nothing is installed yet.
#[tauri::command]
pub async fn download_update(app: AppHandle, state: State<'_, AppState>) -> Result<(), AppError> {
    // The release is read again here: the installer address never comes from the window.
    let info = updates::check(env!("CARGO_PKG_VERSION")).await?;
    if !info.is_newer {
        return Err(AppError::Network("Ya tienes la última versión.".to_string()));
    }
    let asset = info.installer.ok_or_else(|| {
        AppError::Network("Esa versión no incluye un instalador que se pueda descargar desde aquí. Ábrela en GitHub.".to_string())
    })?;
    let dir = state.app_data_dir.join("updates");
    let handle = app.clone();
    updates::download(move |p| { let _ = handle.emit("update:progress", p); }, &dir, &asset).await?;
    Ok(())
}

/// Closes the app and runs the downloaded installer, which opens the new version when done.
/// Refuses while something is being recorded or transcribed.
#[tauri::command]
pub async fn install_update(app: AppHandle, state: State<'_, AppState>) -> Result<(), AppError> {
    if state.live_pipeline.status().active {
        return Err(AppError::Internal("Hay una grabación en curso. Termínala antes de actualizar.".to_string()));
    }
    if state.queue.running().is_some() {
        return Err(AppError::Internal("Hay una tarea transcribiendo en Actividad. Espera a que termine o cancélala antes de actualizar.".to_string()));
    }
    let installer = updates::ready_installer()
        .ok_or_else(|| AppError::Internal("La actualización no está descargada. Descárgala primero.".to_string()))?;
    // Nothing new may start between this check and the exit.
    state.activity_stop.store(true, std::sync::atomic::Ordering::Release);
    state.queue.notify();
    let llm = std::sync::Arc::clone(&state.local_llm);
    tokio::task::spawn_blocking(move || llm.stop())
        .await
        .map_err(|err| AppError::Internal(format!("No se pudo preparar la actualización ({err}).")))?;
    if let Err(err) = updates::launch_installer(&installer) {
        // The installer did not start: the app goes on as before.
        state.activity_stop.store(false, std::sync::atomic::Ordering::Release);
        state.queue.notify();
        return Err(err);
    }
    crate::desktop::shutdown_app(&app);
    Ok(())
}

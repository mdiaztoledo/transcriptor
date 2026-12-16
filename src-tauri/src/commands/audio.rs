use std::sync::Arc;

use tauri::{AppHandle, State};

use crate::audio::devices::list_audio_sources as enumerate_audio_sources;
use crate::audio::{AudioCaptureStatus, AudioDevicesSnapshot, CaptureConfig, WavTestReport};
use crate::commands::system::AppState;
use crate::error::AppError;

/// Monitoring and the WAV test share the capture device with the live pipeline;
/// starting them would silently stop an ongoing transcription.
fn ensure_no_live_session(state: &AppState) -> Result<(), AppError> {
    if state.live_pipeline.status().active {
        return Err(AppError::Audio(
            "Hay una transcripción en curso. Detenla antes de probar el audio.".to_string(),
        ));
    }
    Ok(())
}

#[tauri::command]
pub async fn list_audio_sources() -> Result<AudioDevicesSnapshot, AppError> {
    tokio::task::spawn_blocking(enumerate_audio_sources)
        .await
        .map_err(|err| {
            AppError::Audio(format!(
                "No se pudo completar la enumeración de fuentes de audio ({err})."
            ))
        })?
}

#[tauri::command]
pub async fn start_audio_capture(
    app: AppHandle,
    state: State<'_, AppState>,
    config: CaptureConfig,
) -> Result<AudioCaptureStatus, AppError> {
    ensure_no_live_session(&state)?;
    let audio = Arc::clone(&state.audio);
    tokio::task::spawn_blocking(move || audio.start_monitoring(config, Some(app)))
        .await
        .map_err(|err| {
            AppError::Audio(format!(
                "No se pudo iniciar el pipeline de captura de audio ({err})."
            ))
        })?
}

#[tauri::command]
pub async fn stop_audio_capture(
    state: State<'_, AppState>,
) -> Result<AudioCaptureStatus, AppError> {
    // The level monitor and the live recording share the capture: stopping it here
    // would silently cut the audio of a session that is being recorded.
    if state.live_pipeline.status().active {
        return Err(AppError::Audio(
            "Hay una grabación en curso. Detén la grabación desde el botón «Detener».".to_string(),
        ));
    }
    let audio = Arc::clone(&state.audio);
    tokio::task::spawn_blocking(move || audio.stop())
        .await
        .map_err(|err| {
            AppError::Audio(format!(
                "No se pudo detener el pipeline de captura de audio ({err})."
            ))
        })?
}

/// The level bars are shown (true) or hidden (false). Hidden, no level is computed or sent.
#[tauri::command]
pub fn set_audio_levels_enabled(state: State<'_, AppState>, enabled: bool) {
    state.audio.set_levels_enabled(enabled);
}

#[tauri::command]
pub fn get_audio_status(state: State<'_, AppState>) -> AudioCaptureStatus {
    state.audio.status()
}

#[tauri::command]
pub async fn record_audio_test(
    app: AppHandle,
    state: State<'_, AppState>,
    config: CaptureConfig,
    duration_secs: Option<u64>,
) -> Result<WavTestReport, AppError> {
    ensure_no_live_session(&state)?;
    let audio = Arc::clone(&state.audio);
    let output_dir = state.audio_dir.clone();
    let secs = duration_secs.unwrap_or(5).clamp(1, 30);

    tokio::task::spawn_blocking(move || {
        audio.record_test_wavs(config, &output_dir, secs, Some(app))
    })
    .await
    .map_err(|err| {
        AppError::Audio(format!(
            "No se pudo completar la grabación de prueba WAV ({err})."
        ))
    })?
}

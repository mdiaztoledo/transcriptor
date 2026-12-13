use std::path::PathBuf;
use std::sync::Arc;

use chrono::Local;
use tauri::{AppHandle, State};

use crate::audio::codec::{AudioFormat, AudioOutput};
use crate::audio::importer::{transcribe_media_file, ImportedTranscriptionResult};
use crate::audio::vad::VadConfig;
use crate::audio::CaptureMode;
use crate::commands::system::AppState;
use crate::db::sessions::{CreateSessionInput, NewSegmentInput};
use crate::desktop;
use crate::error::AppError;
use crate::models::catalog::{
    resolve_model_path, resolve_model_with_engine, DIARIZATION_EMBEDDING_ID,
    DIARIZATION_SEGMENTATION_ID, SILERO_VAD_MODEL_ID,
};
use crate::stt::hardware::ComputeBackend;
use crate::stt::pipeline::{
    LiveFinalEvent, LiveSessionConfig, LiveSessionStatus, LiveSessionSummary,
};
use crate::stt::sherpa_engine::SherpaDiarizer;
use crate::stt::TranscribeOptions;

fn resolve_diarization_paths(
    state: &AppState,
    enable: bool,
) -> Result<Option<(PathBuf, PathBuf)>, AppError> {
    if !enable {
        return Ok(None);
    }

    let seg = resolve_model_path(
        DIARIZATION_SEGMENTATION_ID,
        &state.models_dir,
        &state.registry_path,
    )
    .map_err(|_| {
        AppError::Model(
            "Para activar la diarización debes descargar «Pyannote Segmentation 3.0» en el Gestor de Modelos."
                .to_string(),
        )
    })?;

    let emb = resolve_model_path(
        DIARIZATION_EMBEDDING_ID,
        &state.models_dir,
        &state.registry_path,
    )
    .map_err(|_| {
        AppError::Model(
            "Para activar la diarización debes descargar «3D-Speaker ERes2Net» en el Gestor de Modelos."
                .to_string(),
        )
    })?;

    Ok(Some((seg, emb)))
}

fn should_use_gpu(state: &AppState) -> Result<bool, AppError> {
    let hw = state
        .hardware
        .lock()
        .map_err(|_| AppError::Hardware("No se pudo leer el estado de GPU.".to_string()))?;
    let accelerated_build = cfg!(any(feature = "whisper-cuda", feature = "whisper-vulkan"));
    // The NVIDIA runtime (downloaded from Models) runs outside this process, so it
    // works with the stock build; `gpu_runtime` is `None` when the user forced the CPU.
    let gpu_runtime = crate::stt::whisper_server::gpu_runtime(&crate::stt::whisper_server::preferred_backends(&hw)).is_some();
    Ok((accelerated_build && !matches!(hw.recommended_backend, ComputeBackend::Cpu)) || gpu_runtime)
}

/// Format and bitrate chosen in Settings (Opus 24 kbps by default).
pub(crate) fn audio_format_setting(state: &AppState) -> (AudioFormat, u32) {
    let (fmt, kbps) = state
        .db
        .lock()
        .ok()
        .and_then(|db| db.get_app_settings().ok())
        .map(|s| (AudioFormat::parse(&s.audio_format), s.audio_bitrate_kbps))
        .unwrap_or((AudioFormat::Opus, 24));
    (fmt, kbps)
}

fn capture_mode_label(mode: CaptureMode) -> &'static str {
    match mode {
        CaptureMode::Dual => "dual",
        CaptureMode::ProcessLoopback => "processLoopback",
        CaptureMode::SystemLoopback => "systemLoopback",
        CaptureMode::MicOnly => "micOnly",
    }
}

#[tauri::command]
pub async fn start_live_transcription(
    app: AppHandle,
    state: State<'_, AppState>,
    mut config: LiveSessionConfig,
) -> Result<LiveSessionStatus, AppError> {
    if crate::commands::settings::storage_change_pending(&state) {
        return Err(AppError::Io(
            "Has cambiado la carpeta de datos y falta reiniciar. Reinicia Transcriptor antes de grabar: si no, la grabación se guardaría en la carpeta antigua.".to_string(),
        ));
    }
    if config.record_only {
        // Nothing to transcribe later without the audio.
        config.save_audio = true;
        config.enable_diarization = false;
    }
    let (model_path, model_engine) = if config.record_only {
        (PathBuf::new(), crate::models::ModelEngine::WhisperCpp)
    } else {
        resolve_model_with_engine(&config.model_id, &state.models_dir, &state.registry_path)?
    };

    let vad_path = resolve_model_path(
        SILERO_VAD_MODEL_ID,
        &state.models_dir,
        &state.registry_path,
    )
    .map_err(|_| {
        AppError::Model(
            "Silero VAD v5 es obligatorio para la transcripción en vivo. Descárgalo en el Gestor de Modelos."
                .to_string(),
        )
    })?;

    let diarization_paths = resolve_diarization_paths(&state, config.enable_diarization)?;
    let use_gpu = should_use_gpu(&state)?;

    let session_id = {
        let db = state
            .db
            .lock()
            .map_err(|_| AppError::Database("No se pudo acceder a SQLite.".to_string()))?;

        if config
            .initial_prompt
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .is_empty()
        {
            if let Some(folder_id) = config.folder_id.as_deref() {
                if let Some(vocab) = db.get_folder_vocabulary(folder_id)? {
                    config.initial_prompt = Some(vocab);
                }
            }
        }

        let default_title = format!("Sesión {}", Local::now().format("%d/%m/%Y %H:%M"));
        let title = config
            .session_title
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .unwrap_or(&default_title)
            .to_string();

        let created = db.create_session(&CreateSessionInput {
            title,
            capture_mode: capture_mode_label(config.capture.mode).to_string(),
            source_app: config.capture.target_pid.map(|pid| format!("PID {pid}")),
            stt_model: if config.record_only { String::new() } else { config.model_id.clone() },
            stt_engine: if config.record_only {
                "solo-audio".to_string()
            } else {
                model_engine.as_hardware_label().to_string()
            },
            language: config.language.clone(),
            audio_path: None,
            folder_id: config.folder_id.clone(),
        })?;
        created.id
    };

    let audio_output_path = if config.save_audio {
        let (format, kbps) = audio_format_setting(&state);
        Some(AudioOutput::new(&state.audio_dir, &session_id, format, kbps))
    } else {
        None
    };
    let audio = Arc::clone(&state.audio);
    let pipeline = Arc::clone(&state.live_pipeline);
    let db_arc = Arc::clone(&state.db);
    let cleanup_db = Arc::clone(&state.db);
    let sid_clone = session_id.clone();

    let start_res = tokio::task::spawn_blocking({
        let app_clone = app.clone();
        move || {
            pipeline.start(
                audio,
                config,
                model_engine,
                model_path,
                vad_path,
                diarization_paths,
                use_gpu,
                app_clone,
                Some(sid_clone),
                Some(db_arc),
                audio_output_path,
            )
        }
    })
    .await
    .map_err(|err| {
        AppError::Stt(format!(
            "No se pudo iniciar la sesión de transcripción en vivo ({err})."
        ))
    })?;

    match start_res {
        Ok(status) => {
            desktop::update_tray_recording_state(&app, true);
            Ok(status)
        }
        Err(err) => {
            if let Ok(mut db) = cleanup_db.lock() {
                let _ = db.delete_session(&session_id);
            }
            Err(err)
        }
    }
}

#[tauri::command]
pub async fn stop_live_transcription(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<LiveSessionSummary, AppError> {
    let pipeline = Arc::clone(&state.live_pipeline);
    let summary = tokio::task::spawn_blocking(move || pipeline.stop())
        .await
        .map_err(|err| {
            AppError::Stt(format!(
                "No se pudo detener la transcripción en vivo ({err})."
            ))
        })??;
    desktop::update_tray_recording_state(&app, false);
    Ok(summary)
}

#[tauri::command]
pub fn set_live_paused(
    state: State<'_, AppState>,
    paused: bool,
) -> Result<LiveSessionStatus, AppError> {
    state.live_pipeline.set_paused(paused)
}

/// Stops or resumes only the transcription; the audio keeps being recorded.
#[tauri::command]
pub fn set_live_transcription_paused(
    state: State<'_, AppState>,
    paused: bool,
) -> Result<LiveSessionStatus, AppError> {
    state.live_pipeline.set_transcription_paused(paused)
}

/// Resumes a stopped live transcription, optionally with another model or language.
/// The old model is unloaded before the new one loads; recording is never touched.
#[tauri::command]
pub async fn resume_live_transcription(
    state: State<'_, AppState>,
    model_id: Option<String>,
    language: Option<String>,
) -> Result<LiveSessionStatus, AppError> {
    let current = state.live_pipeline.status();
    let language = language.filter(|l| !l.trim().is_empty()).unwrap_or(current.language.clone());
    let model = match model_id.filter(|m| !m.is_empty() && Some(m) != current.model_id.as_ref()) {
        Some(id) => {
            let (path, engine) = resolve_model_with_engine(&id, &state.models_dir, &state.registry_path)?;
            Some((id, engine, path, should_use_gpu(&state)?))
        }
        None => None,
    };
    let pipeline = Arc::clone(&state.live_pipeline);
    tokio::task::spawn_blocking(move || pipeline.resume_transcription_with(model, language))
        .await
        .map_err(|err| AppError::Stt(format!("No se pudo reanudar la transcripción ({err}).")))?
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GapTranscriptionResult {
    pub gaps_done: usize,
    pub segments_added: usize,
    pub gaps_left: usize,
}

/// Transcribes the stretches of a session that were left without text (because live
/// transcription was stopped, or could not keep up) from the saved audio.
#[tauri::command]
pub async fn transcribe_pending_gaps(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    model_id: String,
    language: Option<String>,
    initial_prompt: Option<String>,
) -> Result<GapTranscriptionResult, AppError> {
    use tauri::Emitter;

    if state.live_pipeline.is_busy(&session_id) {
        return Err(AppError::Stt("Esta sesión se está grabando o terminando de transcribir. Espera a que acabe.".to_string()));
    }
    let (model_path, model_engine) =
        resolve_model_with_engine(&model_id, &state.models_dir, &state.registry_path)?;
    let vad_path = resolve_model_path(SILERO_VAD_MODEL_ID, &state.models_dir, &state.registry_path).ok();
    let use_gpu = should_use_gpu(&state)?;
    let db_arc = Arc::clone(&state.db);

    let (audio_path, gaps, current_language) = {
        let db = db_arc
            .lock()
            .map_err(|_| AppError::Database("No se pudo acceder a SQLite.".to_string()))?;
        let summary = db.get_session_summary(&session_id)?;
        (summary.audio_path, db.list_gaps(&session_id)?, summary.language)
    };
    if gaps.is_empty() {
        return Ok(GapTranscriptionResult { gaps_done: 0, segments_added: 0, gaps_left: 0 });
    }
    let Some(audio_path) = audio_path.filter(|p| std::path::Path::new(p).is_file()) else {
        return Err(AppError::Stt(
            "Esta sesión no tiene audio guardado, así que no se pueden transcribir los tramos pendientes.".to_string(),
        ));
    };
    let options = TranscribeOptions {
        language: language.unwrap_or(current_language),
        initial_prompt: initial_prompt.map(|p| p.trim().to_string()).filter(|p| !p.is_empty()),
        translate: false,
        threads: None,
        use_gpu,
        preview: false,
    };
    let sid = session_id.clone();
    let emit_app = app.clone();
    let total = gaps.len();

    tokio::task::spawn_blocking(move || {
        let (samples, _) = crate::audio::codec::decode_audio_file(std::path::Path::new(&audio_path))?;
        let mut engine = crate::stt::create_engine_for_model(model_engine, &model_path, options.use_gpu)?;
        let rate = u64::from(crate::audio::TARGET_SAMPLE_RATE);
        let mut done = 0;
        let mut added = 0;
        for (i, gap) in gaps.iter().enumerate() {
            let _ = emit_app.emit(
                "session:retranscribe-progress",
                RetranscribeProgressEvent {
                    session_id: sid.clone(),
                    status: "running".to_string(),
                    message: format!("Transcribiendo tramo {} de {total}…", i + 1),
                },
            );
            let from = usize::try_from(gap.start_ms * rate / 1_000).unwrap_or(usize::MAX).min(samples.len());
            let to = usize::try_from(gap.end_ms * rate / 1_000).unwrap_or(usize::MAX).min(samples.len());
            let segs = crate::audio::importer::transcribe_samples_range(
                samples[from..to].to_vec(),
                gap.start_ms,
                engine.as_mut(),
                vad_path.as_deref(),
                &options,
                &VadConfig::default(),
            )?;
            let rows: Vec<NewSegmentInput> = segs
                .into_iter()
                .map(|s| NewSegmentInput {
                    speaker_label: s.speaker_label,
                    channel: "mixed".to_string(),
                    start_ms: s.start_ms,
                    end_ms: s.end_ms,
                    text: s.text,
                    confidence: None,
                })
                .collect();
            let mut db = db_arc
                .lock()
                .map_err(|_| AppError::Database("No se pudo acceder a SQLite.".to_string()))?;
            added += db.fill_gap(gap.id, &rows)?;
            done += 1;
        }
        let _ = emit_app.emit(
            "session:retranscribe-progress",
            RetranscribeProgressEvent {
                session_id: sid.clone(),
                status: "completed".to_string(),
                message: format!("{added} fragmentos añadidos."),
            },
        );
        Ok(GapTranscriptionResult { gaps_done: done, segments_added: added, gaps_left: total - done })
    })
    .await
    .map_err(|err| AppError::Stt(format!("No se pudieron transcribir los tramos pendientes ({err}).")))?
}

#[tauri::command]
pub fn set_live_mic_muted(
    state: State<'_, AppState>,
    muted: bool,
) -> Result<LiveSessionStatus, AppError> {
    state.live_pipeline.set_mic_muted(muted)
}

#[tauri::command]
pub fn add_live_quick_bookmark(
    state: State<'_, AppState>,
    content: Option<String>,
) -> Result<u64, AppError> {
    let status = state.live_pipeline.status();
    if !status.active {
        return Err(AppError::Stt(
            "No hay ninguna transcripción en vivo activa para añadir un marcador.".to_string(),
        ));
    }
    let Some(session_id) = status.session_id.as_deref() else {
        return Err(AppError::Stt(
            "La sesión en vivo aún no tiene un ID persistido.".to_string(),
        ));
    };
    let text = content
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Marcador rápido");
    let db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
    db.create_note(session_id, status.elapsed_ms, text)?;
    Ok(status.elapsed_ms)
}

#[tauri::command]
pub fn get_live_status(state: State<'_, AppState>) -> LiveSessionStatus {
    state.live_pipeline.status()
}

#[tauri::command]
pub fn get_live_segments(state: State<'_, AppState>) -> Vec<LiveFinalEvent> {
    state.live_pipeline.recent_segments()
}

/// Imports a recording made elsewhere as an untranscribed session ("Archivo"):
/// the audio is stored in the format chosen in Settings and can be transcribed later.
#[tauri::command]
pub async fn import_audio_only(
    state: State<'_, AppState>,
    file_path: String,
    folder_id: Option<String>,
    language: Option<String>,
) -> Result<crate::db::sessions::SessionSummaryRecord, AppError> {
    let media_path = PathBuf::from(file_path.trim());
    let (format, kbps) = audio_format_setting(&state);
    let audio_dir = state.audio_dir.clone();
    let db_arc = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || {
        let (samples, duration_ms) = crate::audio::codec::decode_audio_file(&media_path)?;
        if samples.is_empty() {
            return Err(AppError::Audio("El archivo no contiene audio.".to_string()));
        }
        let out = AudioOutput::new(&audio_dir, &uuid::Uuid::new_v4().to_string(), format, kbps);
        let mut sink = crate::audio::codec::AudioSink::create(&out.live_path(), out.live_format(), out.bitrate_kbps)?;
        for block in samples.chunks(crate::audio::TARGET_SAMPLE_RATE as usize) {
            sink.write(block)?;
        }
        sink.finish()?;
        out.finalize()?;
        let saved = out.path.to_string_lossy().into_owned();
        let title = media_path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Archivo importado")
            .to_string();
        let db = db_arc
            .lock()
            .map_err(|_| AppError::Database("No se pudo acceder a SQLite.".to_string()))?;
        let session = db.create_session(&CreateSessionInput {
            title,
            capture_mode: "imported".to_string(),
            source_app: media_path.file_name().and_then(|s| s.to_str()).map(ToString::to_string),
            stt_model: String::new(),
            stt_engine: "solo-audio".to_string(),
            language: language.unwrap_or_else(|| "es".to_string()),
            audio_path: Some(saved.clone()),
            folder_id,
        })?;
        db.finish_session(&session.id, duration_ms, Some(saved))?;
        db.get_session_summary(&session.id)
    })
    .await
    .map_err(|err| AppError::Audio(format!("No se pudo importar el archivo ({err}).")))?
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn import_and_transcribe_media(
    state: State<'_, AppState>,
    file_path: String,
    model_id: String,
    language: Option<String>,
    initial_prompt: Option<String>,
    use_vad: Option<bool>,
    enable_diarization: Option<bool>,
    save_to_library: Option<bool>,
    folder_id: Option<String>,
) -> Result<ImportedTranscriptionResult, AppError> {
    let (model_path, model_engine) =
        resolve_model_with_engine(&model_id, &state.models_dir, &state.registry_path)?;

    let vad_path = if use_vad.unwrap_or(true) {
        Some(
            resolve_model_path(
                SILERO_VAD_MODEL_ID,
                &state.models_dir,
                &state.registry_path,
            )
            .map_err(|_| {
                AppError::Model(
                    "Silero VAD v5 no está descargado todavía. Descárgalo o desactiva el filtro VAD."
                        .to_string(),
                )
            })?,
        )
    } else {
        None
    };

    let diarization_paths =
        resolve_diarization_paths(&state, enable_diarization.unwrap_or(false))?;
    let use_gpu = should_use_gpu(&state)?;
    let media_path = PathBuf::from(file_path.trim());
    let should_save = save_to_library.unwrap_or(true);
    let db_arc = Arc::clone(&state.db);
    let audio_dir = state.audio_dir.clone();
    let audio_format_choice = audio_format_setting(&state);

    let resolved_prompt = if initial_prompt
        .as_deref()
        .map(str::trim)
        .unwrap_or("")
        .is_empty()
    {
        if let Some(fid) = folder_id.as_deref() {
            let db = db_arc
                .lock()
                .map_err(|_| AppError::Database("No se pudo acceder a SQLite.".to_string()))?;
            db.get_folder_vocabulary(fid)?
        } else {
            None
        }
    } else {
        initial_prompt
    };

    let options = TranscribeOptions {
        language: language.unwrap_or_else(|| "es".to_string()),
        initial_prompt: resolved_prompt,
        translate: false,
        threads: None,
        use_gpu,
        preview: false,
    };

    tokio::task::spawn_blocking(move || {
        let diarizer = match diarization_paths {
            Some((seg, emb)) => Some(SherpaDiarizer::load(&seg, &emb, 0.5)?),
            None => None,
        };

        let pending_audio = if should_save {
            let (format, kbps) = audio_format_choice;
            Some(AudioOutput::new(&audio_dir, &uuid::Uuid::new_v4().to_string(), format, kbps))
        } else {
            None
        };

        let mut result = transcribe_media_file(
            &media_path,
            &model_id,
            model_engine,
            &model_path,
            vad_path.as_deref(),
            diarizer.as_ref(),
            &options,
            &VadConfig::default(),
            pending_audio.as_ref(),
        )?;

        if should_save {
            let title = media_path
                .file_stem()
                .and_then(|s| s.to_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Archivo importado")
                .to_string();

            let mut db = db_arc
                .lock()
                .map_err(|_| AppError::Database("No se pudo acceder a SQLite.".to_string()))?;
            let session = db.create_session(&CreateSessionInput {
                title,
                capture_mode: "imported".to_string(),
                source_app: media_path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .map(ToString::to_string),
                stt_model: model_id.clone(),
                stt_engine: model_engine.as_hardware_label().to_string(),
                language: options.language.clone(),
                audio_path: result.audio_path.clone(),
                folder_id,
            })?;

            let new_segments: Vec<NewSegmentInput> = result
                .segments
                .iter()
                .map(|seg| NewSegmentInput {
                    speaker_label: seg.speaker_label.clone(),
                    channel: "imported".to_string(),
                    start_ms: seg.start_ms,
                    end_ms: seg.end_ms,
                    text: seg.text.clone(),
                    confidence: None,
                })
                .collect();

            db.insert_segments_batch(&session.id, &new_segments)?;
            db.finish_session(&session.id, result.duration_ms, result.audio_path.clone())?;
            result.session_id = Some(session.id);
        }

        Ok(result)
    })
    .await
    .map_err(|err| {
        AppError::Stt(format!(
            "No se pudo completar la importación multimedia ({err})."
        ))
    })?
}

/// Progress of a (re)transcription of a saved session.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RetranscribeProgressEvent {
    pub session_id: String,
    pub status: String,
    pub message: String,
}

/// Transcribes a saved session again from its audio, with another model or
/// options. Notes, tags, folder and AI documents are kept; only the text changes.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn retranscribe_session(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    model_id: String,
    language: Option<String>,
    initial_prompt: Option<String>,
    enable_diarization: Option<bool>,
) -> Result<crate::db::sessions::SessionDetail, AppError> {
    use tauri::Emitter;

    if state.live_pipeline.is_busy(&session_id) {
        return Err(AppError::Stt("Esta sesión se está grabando o terminando de transcribir. Espera a que acabe.".to_string()));
    }
    let (model_path, model_engine) =
        resolve_model_with_engine(&model_id, &state.models_dir, &state.registry_path)?;
    let vad_path = resolve_model_path(SILERO_VAD_MODEL_ID, &state.models_dir, &state.registry_path).ok();
    let diarization_paths = resolve_diarization_paths(&state, enable_diarization.unwrap_or(false))?;
    let use_gpu = should_use_gpu(&state)?;
    let db_arc = Arc::clone(&state.db);

    let (audio_path, capture_mode, folder_vocab, current_language) = {
        let db = db_arc
            .lock()
            .map_err(|_| AppError::Database("No se pudo acceder a SQLite.".to_string()))?;
        let summary = db.get_session_summary(&session_id)?;
        let vocab = match summary.folder_id.as_deref() {
            Some(f) => db.get_folder_vocabulary(f)?,
            None => None,
        };
        (summary.audio_path, summary.capture_mode, vocab, summary.language)
    };
    let Some(audio_path) = audio_path.filter(|p| std::path::Path::new(p).is_file()) else {
        return Err(AppError::Stt(
            "Esta sesión no tiene audio guardado, así que no se puede volver a transcribir.".to_string(),
        ));
    };

    let options = TranscribeOptions {
        language: language.unwrap_or(current_language),
        initial_prompt: initial_prompt
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty())
            .or(folder_vocab),
        translate: false,
        threads: None,
        use_gpu,
        preview: false,
    };

    let emit = {
        let app = app.clone();
        let sid = session_id.clone();
        move |status: &str, message: &str| {
            let _ = app.emit(
                "session:retranscribe-progress",
                RetranscribeProgressEvent {
                    session_id: sid.clone(),
                    status: status.to_string(),
                    message: message.to_string(),
                },
            );
        }
    };
    emit("running", "Transcribiendo el audio guardado…");

    let sid = session_id.clone();
    let result = tokio::task::spawn_blocking(move || {
        let diarizer = match diarization_paths {
            Some((seg, emb)) => Some(SherpaDiarizer::load(&seg, &emb, 0.5)?),
            None => None,
        };
        // The session WAV is a mono mix of both channels, so the you/them split of
        // live capture can't be recovered: segments are labelled only by diarization.
        let res = transcribe_media_file(
            std::path::Path::new(&audio_path),
            &model_id,
            model_engine,
            &model_path,
            vad_path.as_deref(),
            diarizer.as_ref(),
            &options,
            &VadConfig::default(),
            None,
        )?;
        let channel = if capture_mode == "micOnly" { "mic" } else { "mixed" };
        let segments: Vec<NewSegmentInput> = res
            .segments
            .iter()
            .map(|seg| NewSegmentInput {
                speaker_label: seg.speaker_label.clone(),
                channel: channel.to_string(),
                start_ms: seg.start_ms,
                end_ms: seg.end_ms,
                text: seg.text.clone(),
                confidence: None,
            })
            .collect();
        let mut db = db_arc
            .lock()
            .map_err(|_| AppError::Database("No se pudo acceder a SQLite.".to_string()))?;
        db.replace_session_segments(
            &sid,
            &segments,
            &model_id,
            model_engine.as_hardware_label(),
            &options.language,
        )?;
        if res.duration_ms > 0 {
            db.finalize_session_now(&sid, Some(res.duration_ms), None)?;
        }
        db.get_session_detail(&sid)
    })
    .await
    .map_err(|err| AppError::Stt(format!("No se pudo volver a transcribir ({err}).")))?;

    match &result {
        Ok(d) => emit("completed", &format!("{} fragmentos transcritos.", d.segments.len())),
        Err(err) => emit("error", &err.to_string()),
    }
    result
}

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

pub(crate) fn resolve_diarization_paths(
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

pub(crate) fn should_use_gpu(state: &AppState) -> Result<bool, AppError> {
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
        let mut db = state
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
        if !config.tag_ids.is_empty() {
            // Best effort: a tag that was deleted meanwhile is ignored, never blocks recording.
            if let Err(err) = db.set_tags_on_sessions(std::slice::from_ref(&created.id), &config.tag_ids, &[]) {
                tracing::warn!(error = %err, "No se pudieron poner las etiquetas a la sesión nueva");
            }
        }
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
    // The model the queue kept in memory is reused when it is the same one (no second
    // load). Otherwise the recording loads its own, as before.
    // The recording's model: reused from the cache, or loaded here (measured once, so
    // Activity can show its size), never loaded twice.
    let preloaded = if config.record_only {
        None
    } else {
        let key = crate::stt::engine_cache::EngineKey::new(model_engine, &model_path, use_gpu);
        match state.engine_cache.take(&key) {
            Some(e) => Some(e),
            None => {
                let cache = Arc::clone(&state.engine_cache);
                let k = key.clone();
                tokio::task::spawn_blocking(move || cache.load_measured(&k))
                    .await
                    .map_err(|e| AppError::Stt(format!("No se pudo cargar el modelo ({e}).")))?
                    .ok()
            }
        }
    };
    // When the recording stops, its model goes back to the queue's cache (same key only).
    let reuse_key = crate::stt::engine_cache::EngineKey::new(model_engine, &model_path, use_gpu);
    if config.record_only {
        // A record-only recording holds no model: nothing must be handed back for it.
        state.live_pipeline.clear_reuse();
    } else {
        state.live_pipeline.set_reuse(Arc::clone(&state.engine_cache), reuse_key);
    }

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
                preloaded,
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
/// Transcribes the stretches recorded without text, with progress (`job:progress`),
/// a forecast and cancellation. Each finished stretch is saved at once, so cancelling
/// keeps what was already done.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn transcribe_pending_gaps(
    app: AppHandle,
    state: State<'_, AppState>,
    job_id: Option<String>,
    session_id: String,
    model_id: String,
    language: Option<String>,
    initial_prompt: Option<String>,
) -> Result<GapTranscriptionResult, AppError> {
    if state.live_pipeline.is_busy(&session_id) {
        return Err(AppError::Stt("Esta sesión se está grabando o terminando de transcribir. Espera a que acabe.".to_string()));
    }
    let (model_path, model_engine) =
        resolve_model_with_engine(&model_id, &state.models_dir, &state.registry_path)?;
    let vad_path = resolve_model_path(SILERO_VAD_MODEL_ID, &state.models_dir, &state.registry_path).ok();
    let use_gpu = should_use_gpu(&state)?;
    let db_arc = Arc::clone(&state.db);

    let (audio_path, gaps, current_language, title) = {
        let db = db_arc
            .lock()
            .map_err(|_| AppError::Database("No se pudo acceder a SQLite.".to_string()))?;
        let summary = db.get_session_summary(&session_id)?;
        (summary.audio_path, db.list_gaps(&session_id)?, summary.language, summary.title)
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
    let job_id = job_id.filter(|j| !j.is_empty()).unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let speeds = crate::jobs::speeds_path(&state.app_data_dir);
    let key = crate::jobs::speed_key(&model_id, model_engine.as_hardware_label(), use_gpu);
    let prior = crate::jobs::SpeedBook::load(&speeds).get(&key);
    let cancel = state.jobs.register(&job_id);
    let jobs = Arc::clone(&state.jobs);
    let job_for_cleanup = job_id.clone();
    let total = gaps.len();
    let gaps_ms: u64 = gaps.iter().map(|g| g.end_ms.saturating_sub(g.start_ms)).sum();

    let result = tokio::task::spawn_blocking(move || {
        let mut tracker =
            crate::jobs::JobTracker::new(Some(app), job_id, crate::jobs::JobKind::Gaps, title, prior, cancel);
        let mut done = 0;
        let mut added = 0;
        let mut run = || -> Result<(), AppError> {
            tracker.reading_audio();
            let (samples, _) = crate::audio::codec::decode_audio_file(std::path::Path::new(&audio_path))?;
            tracker.cancel.check()?;
            tracker.audio_known(gaps_ms);
            let mut engine = crate::stt::create_engine_for_model(model_engine, &model_path, options.use_gpu)?;
            let rate = u64::from(crate::audio::TARGET_SAMPLE_RATE);
            tracker.transcription_starts();
            tracker.transcribing(0, gaps_ms);
            let mut done_ms = 0_u64;
            for gap in &gaps {
                tracker.cancel.check()?;
                let from = usize::try_from(gap.start_ms * rate / 1_000).unwrap_or(usize::MAX).min(samples.len());
                let to = usize::try_from(gap.end_ms * rate / 1_000).unwrap_or(usize::MAX).min(samples.len());
                // Progress (and cancel) inside the stretch: a single 40-minute stretch is common.
                let cancel_flag = tracker.cancel.clone();
                let base = done_ms;
                let segs = {
                    let tr = &tracker;
                    let mut report = |ms: u64| tr.transcribing(base + ms, gaps_ms);
                    crate::audio::importer::transcribe_samples_range(
                        samples[from..to].to_vec(),
                        gap.start_ms,
                        engine.as_mut(),
                        vad_path.as_deref(),
                        &options,
                        &VadConfig::default(),
                        Some(&cancel_flag),
                        Some(&mut report),
                    )?
                };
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
                {
                    let mut db = db_arc
                        .lock()
                        .map_err(|_| AppError::Database("No se pudo acceder a SQLite.".to_string()))?;
                    added += db.fill_gap(gap.id, &rows)?;
                }
                done += 1;
                done_ms += gap.end_ms.saturating_sub(gap.start_ms);
                tracker.transcribing(done_ms, gaps_ms);
            }
            if let Some(speed) = tracker.measured_speed(gaps_ms) {
                let mut book = crate::jobs::SpeedBook::load(&speeds);
                book.record(&key, speed);
                book.save(&speeds);
            }
            Ok(())
        };
        let outcome = run();
        match &outcome {
            Ok(()) => tracker.finished(None, &format!("{added} fragmentos añadidos.")),
            Err(err) => tracker.failed(&err.to_string()),
        }
        // A cancelled run keeps the stretches already done: report them, not an error.
        if outcome.is_err() && tracker.cancel.is_cancelled() && done > 0 {
            return Ok(GapTranscriptionResult { gaps_done: done, segments_added: added, gaps_left: total - done });
        }
        outcome.map(|()| GapTranscriptionResult { gaps_done: done, segments_added: added, gaps_left: total - done })
    })
    .await
    .map_err(|err| AppError::Stt(format!("No se pudieron transcribir los tramos pendientes ({err}).")));
    jobs.remove(&job_for_cleanup);
    result?
}

/// Forecast for the stretches still without text.
#[tauri::command]
pub async fn forecast_gaps(
    state: State<'_, AppState>,
    session_id: String,
    model_id: String,
) -> Result<RetranscribeForecast, AppError> {
    let (_, engine) = resolve_model_with_engine(&model_id, &state.models_dir, &state.registry_path)?;
    let gpu = should_use_gpu(&state)?;
    let key = crate::jobs::speed_key(&model_id, engine.as_hardware_label(), gpu);
    let learned = crate::jobs::SpeedBook::load(&crate::jobs::speeds_path(&state.app_data_dir)).get(&key);
    let ms: u64 = {
        let db = state.db.lock().map_err(|_| AppError::Database("No se pudo acceder a SQLite.".to_string()))?;
        db.list_gaps(&session_id)?.iter().map(|g| g.end_ms.saturating_sub(g.start_ms)).sum()
    };
    let speed = learned.unwrap_or_else(|| crate::jobs::default_speed(gpu));
    Ok(RetranscribeForecast {
        audio_ms: Some(ms),
        // Decoding the whole audio comes first, whatever the size of the stretches.
        estimate_ms: Some(crate::jobs::estimate_ms(ms, speed) + 3_000),
        estimate_is_learned: learned.is_some(),
    })
}

#[tauri::command]
pub fn set_live_mic_muted(
    state: State<'_, AppState>,
    muted: bool,
) -> Result<LiveSessionStatus, AppError> {
    state.live_pipeline.set_mic_muted(muted)
}

/// Provisional text (drafts of the phrase in progress) on or off during a recording.
/// The windows tell each other how the text is shown; this only changes the work.
#[tauri::command]
pub fn set_live_preview(state: State<'_, AppState>, enabled: bool) -> Result<LiveSessionStatus, AppError> {
    state.live_pipeline.set_live_preview(enabled)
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
    title: Option<String>,
    tag_ids: Option<Vec<String>>,
    keep_original: Option<bool>,
) -> Result<crate::db::sessions::SessionSummaryRecord, AppError> {
    let media_path = PathBuf::from(file_path.trim());
    let tag_ids = tag_ids.unwrap_or_default();
    let keep_original = keep_original.unwrap_or(false);
    let (format, kbps) = audio_format_setting(&state);
    let audio_dir = state.audio_dir.clone();
    let db_arc = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || {
        let (samples, duration_ms) = crate::audio::codec::decode_audio_file(&media_path)?;
        if samples.is_empty() {
            return Err(AppError::Audio("El archivo no contiene audio.".to_string()));
        }
        let id = uuid::Uuid::new_v4().to_string();
        let saved = if keep_original {
            let ext = media_path.extension().and_then(|e| e.to_str()).unwrap_or("bin");
            let target = audio_dir.join(format!("{id}.{ext}"));
            std::fs::create_dir_all(&audio_dir)?;
            std::fs::copy(&media_path, &target)
                .map_err(|e| AppError::Audio(format!("No se pudo copiar el audio original ({e}).")))?;
            target.to_string_lossy().into_owned()
        } else {
            let out = AudioOutput::new(&audio_dir, &id, format, kbps);
            let mut sink = crate::audio::codec::AudioSink::create(&out.live_path(), out.live_format(), out.bitrate_kbps)?;
            for block in samples.chunks(crate::audio::TARGET_SAMPLE_RATE as usize) {
                sink.write(block)?;
            }
            sink.finish()?;
            out.finalize()?;
            out.path.to_string_lossy().into_owned()
        };
        let title = title
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .or_else(|| {
                media_path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
            })
            .unwrap_or_else(|| "Archivo importado".to_string());
        let mut db = db_arc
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
        if !tag_ids.is_empty() {
            db.set_tags_on_sessions(std::slice::from_ref(&session.id), &tag_ids, &[])?;
        }
        db.get_session_summary(&session.id)
    })
    .await
    .map_err(|err| AppError::Audio(format!("No se pudo importar el archivo ({err}).")))?
}

/// What the user chose for one imported file.
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportOptions {
    pub file_path: String,
    /// Session name; empty uses the file name.
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub folder_id: Option<String>,
    #[serde(default)]
    pub tag_ids: Vec<String>,
    /// "optimised" (default), "original" or "none".
    #[serde(default)]
    pub keep_audio: Option<String>,
    pub model_id: String,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub initial_prompt: Option<String>,
    #[serde(default)]
    pub use_vad: Option<bool>,
    #[serde(default)]
    pub enable_diarization: Option<bool>,
    /// Put the audio and its transcript on this existing session instead of a new one
    /// (a session created by hand, or one that only had a Teams transcript).
    #[serde(default)]
    pub target_session_id: Option<String>,
}

/// Forecast shown in the import dialog before anything starts.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportForecast {
    pub file_path: String,
    pub file_name: String,
    pub size_bytes: u64,
    /// Audio length, read from the file (cheap for most formats, a decode for the rest).
    pub audio_ms: Option<u64>,
    /// Time to transcribe it, from this model's speed on this PC.
    pub estimate_ms: Option<u64>,
    /// Whether the estimate comes from a real earlier run ("learned") or is a cautious guess.
    pub estimate_is_learned: bool,
    pub optimised_bytes: Option<u64>,
}

/// Looks at the files and says how long each would take with the chosen model.
#[tauri::command]
pub async fn forecast_imports(
    state: State<'_, AppState>,
    file_paths: Vec<String>,
    model_id: String,
) -> Result<Vec<ImportForecast>, AppError> {
    let (_, engine) = resolve_model_with_engine(&model_id, &state.models_dir, &state.registry_path)?;
    let gpu = should_use_gpu(&state)?;
    let key = crate::jobs::speed_key(&model_id, engine.as_hardware_label(), gpu);
    let book = crate::jobs::SpeedBook::load(&crate::jobs::speeds_path(&state.app_data_dir));
    let learned = book.get(&key);
    let (fmt, kbps) = audio_format_setting(&state);
    tokio::task::spawn_blocking(move || {
        file_paths
            .into_iter()
            .map(|p| {
                let path = PathBuf::from(p.trim());
                let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                // Header first (instant); a full decode only when the container states no length.
                let audio_ms = crate::audio::importer::probe_duration_ms(&path)
                    .or_else(|| crate::audio::codec::audio_duration_ms(&path));
                let speed = learned.unwrap_or_else(|| crate::jobs::default_speed(gpu));
                // The decode and speech analysis add a small fixed share on top.
                let estimate_ms = audio_ms.map(|ms| crate::jobs::estimate_ms(ms, speed) + ms / 40);
                let optimised_bytes = audio_ms.map(|ms| match fmt {
                    AudioFormat::Opus | AudioFormat::Mp3 => ms * u64::from(kbps) / 8,
                    AudioFormat::Flac => ms * 18,
                    AudioFormat::Wav => ms * 32,
                });
                ImportForecast {
                    file_name: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                    file_path: path.to_string_lossy().into_owned(),
                    size_bytes: size,
                    audio_ms,
                    estimate_ms,
                    estimate_is_learned: learned.is_some(),
                    optimised_bytes,
                }
            })
            .collect()
    })
    .await
    .map_err(|err| AppError::Audio(format!("No se pudo calcular la previsión ({err}).")))
}

/// Imports one file as a session: transcribes it with progress the UI can follow
/// (`job:progress`) and cancel (`cancel_job`). Returns when it is finished.
#[tauri::command]
pub async fn import_and_transcribe_media(
    app: AppHandle,
    state: State<'_, AppState>,
    job_id: String,
    options: ImportOptions,
) -> Result<ImportedTranscriptionResult, AppError> {
    let (model_path, model_engine) =
        resolve_model_with_engine(&options.model_id, &state.models_dir, &state.registry_path)?;
    let vad_path = if options.use_vad.unwrap_or(true) {
        Some(
            resolve_model_path(SILERO_VAD_MODEL_ID, &state.models_dir, &state.registry_path).map_err(|_| {
                AppError::Model(
                    "Silero VAD v5 no está descargado todavía. Descárgalo o desactiva el filtro VAD.".to_string(),
                )
            })?,
        )
    } else {
        None
    };
    let diarization_paths = resolve_diarization_paths(&state, options.enable_diarization.unwrap_or(false))?;
    let use_gpu = should_use_gpu(&state)?;
    let media_path = PathBuf::from(options.file_path.trim());
    if !media_path.is_file() {
        return Err(AppError::Audio(format!("No se encuentra el archivo {}.", media_path.display())));
    }
    let db_arc = Arc::clone(&state.db);
    let audio_dir = state.audio_dir.clone();
    let (format, kbps) = audio_format_setting(&state);
    let speeds = crate::jobs::speeds_path(&state.app_data_dir);
    let key = crate::jobs::speed_key(&options.model_id, model_engine.as_hardware_label(), use_gpu);
    let prior = crate::jobs::SpeedBook::load(&speeds).get(&key);
    let cancel = state.jobs.register(&job_id);
    let jobs = Arc::clone(&state.jobs);
    let job_id_for_cleanup = job_id.clone();

    let resolved_prompt = match options.initial_prompt.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        Some(p) => Some(p.to_string()),
        None => match options.folder_id.as_deref() {
            Some(fid) => db_arc
                .lock()
                .map_err(|_| AppError::Database("No se pudo acceder a SQLite.".to_string()))?
                .get_folder_vocabulary(fid)?,
            None => None,
        },
    };
    let transcribe_options = TranscribeOptions {
        language: options.language.clone().unwrap_or_else(|| "es".to_string()),
        initial_prompt: resolved_prompt,
        translate: false,
        threads: None,
        use_gpu,
        preview: false,
    };

    let file_label = media_path.file_name().and_then(|n| n.to_str()).unwrap_or("audio").to_string();
    let title = options
        .title
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(ToString::to_string)
        .or_else(|| media_path.file_stem().and_then(|s| s.to_str()).map(str::trim).filter(|s| !s.is_empty()).map(ToString::to_string))
        .unwrap_or_else(|| "Archivo importado".to_string());
    let keep_choice = options.keep_audio.clone().unwrap_or_else(|| "optimised".to_string());
    let model_id = options.model_id.clone();
    let folder_id = options.folder_id.clone();
    let tag_ids = options.tag_ids.clone();
    let target = options.target_session_id.clone().filter(|s| !s.trim().is_empty());
    if let Some(t) = target.as_deref() {
        if state.live_pipeline.is_busy(t) {
            return Err(AppError::Stt("Esta sesión se está grabando. Espera a que termine.".to_string()));
        }
        // Checked now (not after minutes of work) so a missing session fails fast.
        let db = db_arc.lock().map_err(|_| AppError::Database("No se pudo acceder a SQLite.".to_string()))?;
        let s = db.get_session_summary(t)?;
        if s.audio_path.as_deref().is_some_and(|p| std::path::Path::new(p).is_file()) {
            return Err(AppError::Audio(
                "Esta sesión ya tiene audio. Para transcribirlo de nuevo usa «Volver a transcribir».".to_string(),
            ));
        }
    }
    let app_for_job = app.clone();

    let outcome = tokio::task::spawn_blocking(move || {
        let mut tracker = crate::jobs::JobTracker::new(
            Some(app_for_job),
            job_id.clone(),
            crate::jobs::JobKind::Import,
            file_label.clone(),
            prior,
            cancel,
        );
        let run = || -> Result<ImportedTranscriptionResult, AppError> {
            let diarizer = match diarization_paths {
                Some((seg, emb)) => Some(SherpaDiarizer::load(&seg, &emb, 0.5)?),
                None => None,
            };
            let keep = match keep_choice.as_str() {
                "none" => crate::audio::importer::KeepAudio::No,
                "original" => crate::audio::importer::KeepAudio::Original(audio_dir.clone()),
                _ => crate::audio::importer::KeepAudio::Optimised(AudioOutput::new(
                    &audio_dir,
                    &uuid::Uuid::new_v4().to_string(),
                    format,
                    kbps,
                )),
            };
            let mut result = transcribe_media_file(
                &media_path,
                &model_id,
                model_engine,
                &model_path,
                vad_path.as_deref(),
                diarizer.as_ref(),
                &transcribe_options,
                &VadConfig::default(),
                &keep,
                Some(&mut tracker),
            )?;
            let speech_ms = result.segments.iter().map(|s| s.end_ms.saturating_sub(s.start_ms)).sum::<u64>();
            if let Some(speed) = tracker.measured_speed(speech_ms.max(result.duration_ms / 2)) {
                let mut book = crate::jobs::SpeedBook::load(&speeds);
                book.record(&key, speed);
                book.save(&speeds);
            }

            let mut db = db_arc
                .lock()
                .map_err(|_| AppError::Database("No se pudo acceder a SQLite.".to_string()))?;
            if let Some(target_id) = target.as_deref() {
                // An existing session: its text (if any, e.g. from Teams) is kept as a
                // supporting transcript, and the new one from the audio becomes the main one.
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
                // One step: the old text kept as support, the new one in, the audio linked.
                db.all_or_nothing(|db| {
                let current = db.list_segments(target_id)?;
                if !current.is_empty() {
                    let old: Vec<crate::transcripts::parse::ParsedLine> = current
                        .iter()
                        .map(|s| crate::transcripts::parse::ParsedLine {
                            speaker: s.speaker_label.clone(),
                            start_ms: Some(s.start_ms),
                            end_ms: Some(s.end_ms),
                            text: s.text.clone(),
                        })
                        .collect();
                    db.insert_session_transcript(&crate::db::transcripts::NewTranscript {
                        session_id: target_id,
                        title: "Transcripción anterior (sin audio)",
                        source: "previous",
                        file_name: None,
                        lines: &old,
                        has_times: true,
                    })?;
                }
                db.replace_session_segments(target_id, &new_segments, &model_id, model_engine.as_hardware_label(), &transcribe_options.language)?;
                if let Some(path) = result.audio_path.as_deref() {
                    db.set_audio_path(target_id, path)?;
                }
                db.finalize_session_now(target_id, Some(result.duration_ms), None)
                })
                .inspect_err(|_| {
                    // Nothing was linked: the audio just written must not stay behind.
                    if let Some(p) = result.audio_path.as_deref() {
                        let _ = std::fs::remove_file(p);
                    }
                })?;
                result.session_id = Some(target_id.to_string());
                return Ok(result);
            }
            let session = db.create_session(&CreateSessionInput {
                title: title.clone(),
                capture_mode: "imported".to_string(),
                source_app: Some(file_label.clone()),
                stt_model: model_id.clone(),
                stt_engine: model_engine.as_hardware_label().to_string(),
                language: transcribe_options.language.clone(),
                audio_path: result.audio_path.clone(),
                folder_id: folder_id.clone(),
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
            if !tag_ids.is_empty() {
                db.set_tags_on_sessions(std::slice::from_ref(&session.id), &tag_ids, &[])?;
            }
            result.session_id = Some(session.id);
            Ok(result)
        };
        let outcome = run();
        match &outcome {
            Ok(r) => tracker.finished(r.session_id.clone(), &format!("{} fragmentos transcritos.", r.segments.len())),
            Err(err) => tracker.failed(&err.to_string()),
        }
        outcome
    })
    .await
    .map_err(|err| AppError::Stt(format!("No se pudo completar la importación multimedia ({err}).")));
    jobs.remove(&job_id_for_cleanup);
    outcome?
}

/// Stops a running import or retranscription. Nothing is saved for a cancelled import.
#[tauri::command]
pub fn cancel_job(state: State<'_, AppState>, job_id: String) -> bool {
    state.jobs.cancel(&job_id)
}

/// Forecast for transcribing a saved session again.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RetranscribeForecast {
    pub audio_ms: Option<u64>,
    pub estimate_ms: Option<u64>,
    pub estimate_is_learned: bool,
}

/// How long transcribing this session's audio again would take with a given model.
#[tauri::command]
pub async fn forecast_retranscribe(
    state: State<'_, AppState>,
    session_id: String,
    model_id: String,
) -> Result<RetranscribeForecast, AppError> {
    let (_, engine) = resolve_model_with_engine(&model_id, &state.models_dir, &state.registry_path)?;
    let gpu = should_use_gpu(&state)?;
    let key = crate::jobs::speed_key(&model_id, engine.as_hardware_label(), gpu);
    let learned = crate::jobs::SpeedBook::load(&crate::jobs::speeds_path(&state.app_data_dir)).get(&key);
    let (audio_path, session_ms) = {
        let db = state
            .db
            .lock()
            .map_err(|_| AppError::Database("No se pudo acceder a SQLite.".to_string()))?;
        let s = db.get_session_summary(&session_id)?;
        (s.audio_path, s.duration_ms)
    };
    // The session's own length is known without opening the audio.
    let audio_ms = if session_ms > 0 {
        Some(session_ms)
    } else {
        audio_path.as_deref().and_then(|p| crate::audio::codec::audio_duration_ms(std::path::Path::new(p)))
    };
    let speed = learned.unwrap_or_else(|| crate::jobs::default_speed(gpu));
    Ok(RetranscribeForecast {
        audio_ms,
        estimate_ms: audio_ms.map(|ms| crate::jobs::estimate_ms(ms, speed) + ms / 40),
        estimate_is_learned: learned.is_some(),
    })
}

/// Transcribes a saved session again from its audio, with another model or
/// options. Notes, tags, folder and AI documents are kept; only the text changes, and
/// only once the new transcription is complete (a cancelled run changes nothing).
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn retranscribe_session(
    app: AppHandle,
    state: State<'_, AppState>,
    job_id: String,
    session_id: String,
    model_id: String,
    language: Option<String>,
    initial_prompt: Option<String>,
    enable_diarization: Option<bool>,
) -> Result<crate::db::sessions::SessionDetail, AppError> {
    if state.live_pipeline.is_busy(&session_id) {
        return Err(AppError::Stt("Esta sesión se está grabando o terminando de transcribir. Espera a que acabe.".to_string()));
    }
    let (model_path, model_engine) =
        resolve_model_with_engine(&model_id, &state.models_dir, &state.registry_path)?;
    let vad_path = resolve_model_path(SILERO_VAD_MODEL_ID, &state.models_dir, &state.registry_path).ok();
    let diarization_paths = resolve_diarization_paths(&state, enable_diarization.unwrap_or(false))?;
    let use_gpu = should_use_gpu(&state)?;
    let db_arc = Arc::clone(&state.db);

    let (audio_path, capture_mode, folder_vocab, current_language, title) = {
        let db = db_arc
            .lock()
            .map_err(|_| AppError::Database("No se pudo acceder a SQLite.".to_string()))?;
        let summary = db.get_session_summary(&session_id)?;
        let vocab = match summary.folder_id.as_deref() {
            Some(f) => db.get_folder_vocabulary(f)?,
            None => None,
        };
        (summary.audio_path, summary.capture_mode, vocab, summary.language, summary.title)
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

    let speeds = crate::jobs::speeds_path(&state.app_data_dir);
    let key = crate::jobs::speed_key(&model_id, model_engine.as_hardware_label(), use_gpu);
    let prior = crate::jobs::SpeedBook::load(&speeds).get(&key);
    let cancel = state.jobs.register(&job_id);
    let jobs = Arc::clone(&state.jobs);
    let job_id_for_cleanup = job_id.clone();
    let sid = session_id.clone();
    let app_for_job = app.clone();

    let result = tokio::task::spawn_blocking(move || {
        let mut tracker = crate::jobs::JobTracker::new(
            Some(app_for_job),
            job_id,
            crate::jobs::JobKind::Retranscribe,
            title,
            prior,
            cancel,
        );
        let run = || -> Result<crate::db::sessions::SessionDetail, AppError> {
            let diarizer = match diarization_paths {
                Some((seg, emb)) => Some(SherpaDiarizer::load(&seg, &emb, 0.5)?),
                None => None,
            };
            // The session audio is a mono mix of both channels, so the you/them split of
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
                &crate::audio::importer::KeepAudio::No,
                Some(&mut tracker),
            )?;
            let speech_ms = res.segments.iter().map(|s| s.end_ms.saturating_sub(s.start_ms)).sum::<u64>();
            if let Some(speed) = tracker.measured_speed(speech_ms.max(res.duration_ms / 2)) {
                let mut book = crate::jobs::SpeedBook::load(&speeds);
                book.record(&key, speed);
                book.save(&speeds);
            }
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
            db.replace_session_segments(&sid, &segments, &model_id, model_engine.as_hardware_label(), &options.language)?;
            if res.duration_ms > 0 {
                db.finalize_session_now(&sid, Some(res.duration_ms), None)?;
            }
            db.get_session_detail(&sid)
        };
        let outcome = run();
        match &outcome {
            Ok(d) => tracker.finished(Some(sid.clone()), &format!("{} fragmentos transcritos.", d.segments.len())),
            Err(err) => tracker.failed(&err.to_string()),
        }
        outcome
    })
    .await
    .map_err(|err| AppError::Stt(format!("No se pudo volver a transcribir ({err}).")));
    jobs.remove(&job_id_for_cleanup);
    result?
}

//! Runs each kind of task. Every task is a transcription that can be paused between
//! fragments (through the queue control) and cancelled (through the job registry, the
//! same flag the progress bars use).

use std::path::PathBuf;
use std::sync::Arc;

use tauri::AppHandle;

use crate::activity::worker::Done;
use crate::activity::QueueControl;
use crate::audio::importer::{transcribe_media_file_with, EngineSource, KeepAudio};
use crate::audio::vad::VadConfig;
use crate::audio::codec::AudioOutput;
use crate::commands::stt::{audio_format_setting, resolve_diarization_paths, should_use_gpu, ImportOptions};
use crate::commands::system::AppState;
use crate::db::activity::StoredTask;
use crate::db::sessions::{CreateSessionInput, NewSegmentInput};
use crate::error::AppError;
use crate::models::catalog::{resolve_model_path, resolve_model_with_engine, SILERO_VAD_MODEL_ID};
use crate::stt::engine_cache::EngineKey;
use crate::stt::sherpa_engine::SherpaDiarizer;
use crate::stt::{SttEngine, TranscribeOptions};

/// Parameters of a retranscription queued from the library.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RetranscribeParams {
    pub session_id: String,
    pub model_id: String,
    pub language: Option<String>,
    pub initial_prompt: Option<String>,
    pub enable_diarization: Option<bool>,
}

pub fn run(app: &AppHandle, state: &AppState, control: &Arc<QueueControl>, task: &StoredTask) -> Result<Done, AppError> {
    match task.record.kind.as_str() {
        "import" => {
            let options: ImportOptions = serde_json::from_str(&task.params_json)
                .map_err(|e| AppError::Stt(format!("La tarea guardada no se puede leer ({e}).")))?;
            run_import(app, state, control, &task.record.id, &options)
        }
        "gaps" => {
            let p: RetranscribeParams = serde_json::from_str(&task.params_json)
                .map_err(|e| AppError::Stt(format!("La tarea guardada no se puede leer ({e}).")))?;
            run_gaps(app, state, control, &task.record.id, &p)
        }
        "retranscribe" => {
            let p: RetranscribeParams = serde_json::from_str(&task.params_json)
                .map_err(|e| AppError::Stt(format!("La tarea guardada no se puede leer ({e}).")))?;
            run_retranscribe(app, state, control, &task.record.id, &p)
        }
        other => Err(AppError::Stt(format!("Tipo de actividad desconocido: {other}."))),
    }
}


/// Transcribes a saved session again from its audio. The text is replaced only when the
/// whole run finishes (a cancelled or paused-then-cancelled run changes nothing).
fn run_retranscribe(
    app: &AppHandle,
    state: &AppState,
    control: &Arc<QueueControl>,
    id: &str,
    p: &RetranscribeParams,
) -> Result<Done, AppError> {
    let (model_path, model_engine) = resolve_model_with_engine(&p.model_id, &state.models_dir, &state.registry_path)?;
    let vad_path = resolve_model_path(SILERO_VAD_MODEL_ID, &state.models_dir, &state.registry_path).ok();
    let diarization = resolve_diarization_paths(state, p.enable_diarization.unwrap_or(false))?;
    let diarizer = match diarization {
        Some((seg, emb)) => Some(SherpaDiarizer::load(&seg, &emb, 0.5)?),
        None => None,
    };
    let use_gpu = should_use_gpu(state)?;
    let (audio_path, capture_mode, title, current_language, folder_vocab) = {
        let db = state.db.lock().map_err(|_| AppError::Database("No se pudo acceder a SQLite.".to_string()))?;
        let s = db.get_session_summary(&p.session_id)?;
        let vocab = match s.folder_id.as_deref() {
            Some(f) => db.get_folder_vocabulary(f)?,
            None => None,
        };
        (s.audio_path, s.capture_mode, s.title, s.language, vocab)
    };
    let audio = audio_path
        .filter(|a| std::path::Path::new(a).is_file())
        .ok_or_else(|| AppError::Stt("Esta sesión no tiene audio guardado, así que no se puede volver a transcribir.".to_string()))?;
    let topts = TranscribeOptions {
        language: p.language.clone().unwrap_or(current_language),
        initial_prompt: p.initial_prompt.clone().map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).or(folder_vocab),
        translate: false,
        threads: None,
        use_gpu,
        preview: false,
    };
    let key = EngineKey::new(model_engine, &model_path, use_gpu);
    let cancel = state.jobs.flag_of(id);
    let cancel_flag = cancel.clone();
    let mut tracker = crate::jobs::JobTracker::new(
        Some(app.clone()),
        id.to_string(),
        crate::jobs::JobKind::Retranscribe,
        title,
        None,
        cancel,
    );
    let cache = Arc::clone(&state.engine_cache);
    let cache_take = Arc::clone(&cache);
    let ctl = Arc::clone(control);
    let stop = Arc::clone(&state.activity_stop);
    let key_take = key.clone();
    let key_back = key.clone();
    let key_reload = key.clone();
    let holder_name = model_path.file_name().and_then(|n| n.to_str()).unwrap_or("modelo").to_string();
    let holder_ctl = Arc::clone(control);
    let mut take = move || {
        let e = cache_take.take_or_load(&key_take)?;
        holder_ctl.set_holding(Some(holder_name.clone()));
        Ok(e)
    };
    let mut between = move |engine: &mut Box<dyn SttEngine>| -> Result<(), AppError> {
        // Checked before every fragment, paused or not: an app closing or a cancelled
        // task must stop at once, not only when the queue happens to be paused.
        if stop.load(std::sync::atomic::Ordering::Acquire) || cancel_flag.is_cancelled() {
            return Err(AppError::Stt("Cancelado.".to_string()));
        }
        if ctl.must_wait() {
            engine.unload_model();
            if !ctl.wait_while_waiting(&stop, &cancel_flag) || cancel_flag.is_cancelled() {
                return Err(AppError::Stt("Cancelado.".to_string()));
            }
            if !engine.is_loaded() {
                *engine = crate::stt::create_engine_for_model(key_reload.engine, &key_reload.path, key_reload.use_gpu)?;
            }
        }
        Ok(())
    };
    let mut give_back = move |engine: Box<dyn SttEngine>| cache.put(key_back.clone(), engine);
    let res = {
        let source = crate::audio::importer::EngineSource { take: &mut take, between: &mut between, give_back: &mut give_back };
        crate::audio::importer::transcribe_media_file_with(
            std::path::Path::new(&audio),
            &p.model_id,
            model_engine,
            &model_path,
            vad_path.as_deref(),
            diarizer.as_ref(),
            &topts,
            &VadConfig::default(),
            &crate::audio::importer::KeepAudio::No,
            Some(&mut tracker),
            Some(source),
        )
    };
    state.jobs.remove(id);
    let res = res?;
    let channel = if capture_mode == "micOnly" { "mic" } else { "mixed" };
    let rows: Vec<NewSegmentInput> = res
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
    let mut db = state.db.lock().map_err(|_| AppError::Database("No se pudo acceder a SQLite.".to_string()))?;
    db.replace_session_segments(&p.session_id, &rows, &p.model_id, model_engine.as_hardware_label(), &topts.language)?;
    if res.duration_ms > 0 {
        db.finalize_session_now(&p.session_id, Some(res.duration_ms), None)?;
    }
    Ok(Done { message: format!("{} fragmentos transcritos.", rows.len()), session_id: Some(p.session_id.clone()) })
}

/// Transcribes only the stretches of a session that have no text, one by one, saving
/// each as it finishes; a pause or a cancel keeps what was done.
fn run_gaps(
    app: &AppHandle,
    state: &AppState,
    control: &Arc<QueueControl>,
    id: &str,
    p: &RetranscribeParams,
) -> Result<Done, AppError> {
    let (model_path, model_engine) = resolve_model_with_engine(&p.model_id, &state.models_dir, &state.registry_path)?;
    let vad_path = resolve_model_path(SILERO_VAD_MODEL_ID, &state.models_dir, &state.registry_path).ok();
    let use_gpu = should_use_gpu(state)?;
    let (audio_path, gaps, current_language, title) = {
        let db = state.db.lock().map_err(|_| AppError::Database("No se pudo acceder a SQLite.".to_string()))?;
        let s = db.get_session_summary(&p.session_id)?;
        (s.audio_path, db.list_gaps(&p.session_id)?, s.language, s.title)
    };
    if gaps.is_empty() {
        return Ok(Done { message: "No quedaban tramos sin transcribir.".to_string(), session_id: Some(p.session_id.clone()) });
    }
    let audio = audio_path
        .filter(|a| std::path::Path::new(a).is_file())
        .ok_or_else(|| AppError::Stt("Esta sesión no tiene audio guardado, así que no se pueden transcribir los tramos pendientes.".to_string()))?;
    let topts = TranscribeOptions {
        language: p.language.clone().unwrap_or(current_language),
        initial_prompt: p.initial_prompt.clone().map(|x| x.trim().to_string()).filter(|x| !x.is_empty()),
        translate: false,
        threads: None,
        use_gpu,
        preview: false,
    };
    let key = EngineKey::new(model_engine, &model_path, use_gpu);
    let cancel = state.jobs.flag_of(id);
    let cancel_flag = cancel.clone();
    let gaps_ms: u64 = gaps.iter().map(|g| g.end_ms.saturating_sub(g.start_ms)).sum();
    let mut tracker = crate::jobs::JobTracker::new(Some(app.clone()), id.to_string(), crate::jobs::JobKind::Gaps, title, None, cancel);
    tracker.reading_audio();
    let (samples, _) = crate::audio::codec::decode_audio_file(std::path::Path::new(&audio))?;
    tracker.audio_known(gaps_ms);
    let cache = Arc::clone(&state.engine_cache);
    let mut engine = cache.take_or_load(&key)?;
    let rate = u64::from(crate::audio::TARGET_SAMPLE_RATE);
    tracker.transcription_starts();
    tracker.transcribing(0, gaps_ms);
    let mut done_ms = 0_u64;
    let mut added = 0_usize;
    let mut result: Result<(), AppError> = Ok(());
    for gap in &gaps {
        // Each stretch checks the cancel flag and the app closing, paused or not.
        if let Err(e) = tracker.cancel.check() {
            result = Err(e);
            break;
        }
        if state.activity_stop.load(std::sync::atomic::Ordering::Acquire) || cancel_flag.is_cancelled() {
            result = Err(AppError::Stt("Cancelado.".to_string()));
            break;
        }
        // Between stretches: a pause releases the model; a cancel or app exit ends it.
        if control.must_wait() {
            engine.unload_model();
            if !control.wait_while_waiting(&state.activity_stop, &cancel_flag) {
                result = Err(AppError::Stt("Cancelado.".to_string()));
                break;
            }
            if !engine.is_loaded() {
                match crate::stt::create_engine_for_model(key.engine, &key.path, key.use_gpu) {
                    Ok(e) => engine = e,
                    Err(e) => {
                        result = Err(e);
                        break;
                    }
                }
            }
        }
        let from = usize::try_from(gap.start_ms * rate / 1_000).unwrap_or(usize::MAX).min(samples.len());
        let to = usize::try_from(gap.end_ms * rate / 1_000).unwrap_or(usize::MAX).min(samples.len());
        let segs = match crate::audio::importer::transcribe_samples_range(
            samples[from..to].to_vec(),
            gap.start_ms,
            engine.as_mut(),
            vad_path.as_deref(),
            &topts,
            &VadConfig::default(),
            Some(&tracker.cancel),
            None,
        ) {
            Ok(v) => v,
            Err(e) => {
                result = Err(e);
                break;
            }
        };
        let rows: Vec<NewSegmentInput> = segs
            .into_iter()
            .map(|s| NewSegmentInput { speaker_label: s.speaker_label, channel: "mixed".to_string(), start_ms: s.start_ms, end_ms: s.end_ms, text: s.text, confidence: None })
            .collect();
        {
            let mut db = state.db.lock().map_err(|_| AppError::Database("No se pudo acceder a SQLite.".to_string()))?;
            added += db.fill_gap(gap.id, &rows)?;
        }
        done_ms += gap.end_ms.saturating_sub(gap.start_ms);
        tracker.transcribing(done_ms, gaps_ms);
    }
    cache.put(key, engine);
    state.jobs.remove(id);
    result?;
    Ok(Done { message: format!("{added} fragmentos añadidos."), session_id: Some(p.session_id.clone()) })
}

fn run_import(
    app: &AppHandle,
    state: &AppState,
    control: &Arc<QueueControl>,
    id: &str,
    options: &ImportOptions,
) -> Result<Done, AppError> {
    let (model_path, model_engine) = resolve_model_with_engine(&options.model_id, &state.models_dir, &state.registry_path)?;
    let vad_path = if options.use_vad.unwrap_or(true) {
        Some(resolve_model_path(SILERO_VAD_MODEL_ID, &state.models_dir, &state.registry_path)?)
    } else {
        None
    };
    let diarization = resolve_diarization_paths(state, options.enable_diarization.unwrap_or(false))?;
    let diarizer = match diarization {
        Some((seg, emb)) => Some(SherpaDiarizer::load(&seg, &emb, 0.5)?),
        None => None,
    };
    let use_gpu = should_use_gpu(state)?;
    let media = PathBuf::from(options.file_path.trim());
    if !media.is_file() {
        return Err(AppError::Audio(format!("No se encuentra el archivo {}.", media.display())));
    }
    let (format, kbps) = audio_format_setting(state);
    let audio_dir = state.audio_dir.clone();
    let keep = match options.keep_audio.as_deref().unwrap_or("optimised") {
        "none" => KeepAudio::No,
        "original" => KeepAudio::Original(audio_dir.clone()),
        _ => KeepAudio::Optimised(AudioOutput::new(&audio_dir, &uuid::Uuid::new_v4().to_string(), format, kbps)),
    };
    let language = options.language.clone().unwrap_or_else(|| "es".to_string());
    let prompt = match options.initial_prompt.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        Some(p) => Some(p.to_string()),
        None => match options.folder_id.as_deref() {
            Some(f) => state.db.lock().map_err(|_| AppError::Database("No se pudo acceder a SQLite.".to_string()))?.get_folder_vocabulary(f)?,
            None => None,
        },
    };
    let topts = TranscribeOptions { language: language.clone(), initial_prompt: prompt, translate: false, threads: None, use_gpu, preview: false };
    let key = EngineKey::new(model_engine, &model_path, use_gpu);

    // The job flag is the one the progress bar and «cancel» use.
    let cancel = state.jobs.flag_of(id);
    let cancel_flag = cancel.clone();
    let file_label = media.file_name().and_then(|n| n.to_str()).unwrap_or("audio").to_string();
    let mut tracker = crate::jobs::JobTracker::new(
        Some(app.clone()),
        id.to_string(),
        crate::jobs::JobKind::Import,
        file_label.clone(),
        None,
        cancel,
    );

    let cache = Arc::clone(&state.engine_cache);
    let key_take = key.clone();
    let key_back = key.clone();
    let cache_take = Arc::clone(&cache);
    let ctl = Arc::clone(control);
    let stop = Arc::clone(&state.activity_stop);
    // The engine comes from the cache when it is the same model (no second load).
    let holder_name = model_path.file_name().and_then(|n| n.to_str()).unwrap_or("modelo").to_string();
    let holder_ctl = Arc::clone(control);
    let mut take = move || {
        let e = cache_take.take_or_load(&key_take)?;
        holder_ctl.set_holding(Some(holder_name.clone()));
        Ok(e)
    };
    // Between fragments: wait while paused or while a recording uses the model; leave
    // when the app closes or the task is cancelled (the wait returns false).
    let key_reload = key.clone();
    let mut between = move |engine: &mut Box<dyn SttEngine>| -> Result<(), AppError> {
        // Checked before every fragment, paused or not (see the import runner).
        if stop.load(std::sync::atomic::Ordering::Acquire) || cancel_flag.is_cancelled() {
            return Err(AppError::Stt("Cancelado.".to_string()));
        }
        if ctl.must_wait() {
            // Paused (or a recording needs the model): the model leaves memory now, so
            // the pause really frees the device. The recording takes it when it starts.
            engine.unload_model();
            if !ctl.wait_while_waiting(&stop, &cancel_flag) || cancel_flag.is_cancelled() {
                return Err(AppError::Stt("Cancelado.".to_string()));
            }
            // Resumed: load it again before the next fragment.
            if !engine.is_loaded() {
                *engine = crate::stt::create_engine_for_model(key_reload.engine, &key_reload.path, key_reload.use_gpu)?;
            }
        }
        Ok(())
    };
    let mut give_back = move |engine: Box<dyn SttEngine>| {
        cache.put(key_back.clone(), engine);
    };
    let outcome = {
        let source = EngineSource { take: &mut take, between: &mut between, give_back: &mut give_back };
        transcribe_media_file_with(
            &media,
            &options.model_id,
            model_engine,
            &model_path,
            vad_path.as_deref(),
            diarizer.as_ref(),
            &topts,
            &VadConfig::default(),
            &keep,
            Some(&mut tracker),
            Some(source),
        )
    };
    state.jobs.remove(id);
    let result = outcome?;

    // Save: a new session, or the target one when the import was for an existing session
    // (its earlier text is kept as a supporting transcript, in one all-or-nothing step).
    let mut db = state.db.lock().map_err(|_| AppError::Database("No se pudo acceder a SQLite.".to_string()))?;
    let rows: Vec<NewSegmentInput> = result
        .segments
        .iter()
        .map(|s| NewSegmentInput {
            speaker_label: s.speaker_label.clone(),
            channel: "imported".to_string(),
            start_ms: s.start_ms,
            end_ms: s.end_ms,
            text: s.text.clone(),
            confidence: None,
        })
        .collect();
    if let Some(target) = options.target_session_id.as_deref().filter(|t| !t.trim().is_empty()) {
        let target = target.to_string();
        let audio = result.audio_path.clone();
        let duration = result.duration_ms;
        let model = options.model_id.clone();
        let lang = language.clone();
        let engine_label = model_engine.as_hardware_label().to_string();
        db.all_or_nothing(|db| {
            let current = db.list_segments(&target)?;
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
                    session_id: &target,
                    title: "Transcripción anterior (sin audio)",
                    source: "previous",
                    file_name: None,
                    lines: &old,
                    has_times: true,
                })?;
            }
            db.replace_session_segments(&target, &rows, &model, &engine_label, &lang)?;
            if let Some(path) = audio.as_deref() {
                db.set_audio_path(&target, path)?;
            }
            db.finalize_session_now(&target, Some(duration), None)
        })?;
        return Ok(Done { message: format!("{} fragmentos transcritos.", rows.len()), session_id: Some(target) });
    }
    let session = db.create_session(&CreateSessionInput {
        title: options.title.clone().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| {
            media.file_stem().and_then(|s| s.to_str()).unwrap_or("Archivo importado").to_string()
        }),
        capture_mode: "imported".to_string(),
        source_app: Some(file_label),
        stt_model: options.model_id.clone(),
        stt_engine: model_engine.as_hardware_label().to_string(),
        language,
        audio_path: result.audio_path.clone(),
        folder_id: options.folder_id.clone(),
    })?;
    db.insert_segments_batch(&session.id, &rows)?;
    db.finish_session(&session.id, result.duration_ms, result.audio_path.clone())?;
    if !options.tag_ids.is_empty() {
        db.set_tags_on_sessions(std::slice::from_ref(&session.id), &options.tag_ids, &[])?;
    }
    Ok(Done { message: format!("{} fragmentos transcritos.", rows.len()), session_id: Some(session.id) })
}


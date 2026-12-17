use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use tracing::{info, warn};

use crate::audio::capture::{AudioManager, ResampledAudioChunk};
use crate::audio::codec::{AudioOutput, AudioSink};
use crate::audio::vad::{SileroVad, VadConfig};
use crate::audio::{AudioChannel, CaptureConfig, TARGET_SAMPLE_RATE};
use crate::db::sessions::NewSegmentInput;
use crate::db::Database;
use crate::error::AppError;
use crate::models::ModelEngine;
use crate::stt::sherpa_engine::{resolve_speaker_label, SherpaDiarizer};
use crate::stt::{create_engine_for_model, SttEngine, TranscribeOptions};

/// Capture -> VAD queue. The VAD thread never blocks, so this only fills if the
/// whole machine stalls; ~25 s of headroom at typical 10 ms WASAPI packets per channel.
const PCM_CHANNEL_CAPACITY: usize = 4_096;
const VAD_FRAME_SAMPLES: usize = 512; // 32 ms at 16 kHz
const FRAME_DURATION_MS: u64 = 32;
const DEFAULT_PARTIAL_INTERVAL_MS: u64 = 900;
/// Max audio re-transcribed for each provisional result (keeps partial cost bounded).
const PARTIAL_WINDOW_SAMPLES: usize = 8 * TARGET_SAMPLE_RATE as usize;
/// A channel whose samples lag the capture clock by more than this is padded with silence
/// (WASAPI loopback stops delivering packets while the source is silent).
const GAP_TOLERANCE_MS: u64 = 400;
/// The WAV writer waits at most this long for the slower channel before writing.
const WRITER_MAX_LAG_SAMPLES: u64 = 2 * TARGET_SAMPLE_RATE as u64;

fn default_save_audio() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveSessionConfig {
    pub capture: CaptureConfig,
    pub model_id: String,
    pub language: String,
    pub initial_prompt: Option<String>,
    pub vad: VadConfig,
    pub enable_diarization: bool,
    pub partial_interval_ms: Option<u64>,
    #[serde(default)]
    pub session_title: Option<String>,
    #[serde(default)]
    pub folder_id: Option<String>,
    /// Tags to put on the session when it is created.
    #[serde(default)]
    pub tag_ids: Vec<String>,
    #[serde(default = "default_save_audio")]
    pub save_audio: bool,
    /// Record audio only; transcribe later from the Library.
    #[serde(default)]
    pub record_only: bool,
    /// Show the provisional text while someone speaks. Off, the model only transcribes
    /// each finished phrase once (much less work); the saved text is the same.
    #[serde(default = "default_live_preview")]
    pub live_preview: bool,
}

fn default_live_preview() -> bool {
    true
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LivePartialEvent {
    /// Session the text belongs to: a stopped session can still be emitting its last
    /// lines while the next one records, and the UI must not mix them.
    pub session_id: Option<String>,
    pub utterance_id: u64,
    pub channel: AudioChannel,
    pub speaker_label: String,
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    pub latency_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveFinalEvent {
    /// Session the text belongs to (see `LivePartialEvent::session_id`).
    #[serde(default)]
    pub session_id: Option<String>,
    pub id: String,
    pub utterance_id: u64,
    pub channel: AudioChannel,
    pub speaker_label: String,
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    pub latency_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveSessionStatus {
    pub active: bool,
    pub paused: bool,
    /// Transcription stopped while the audio keeps being recorded.
    pub transcription_paused: bool,
    pub mic_muted: bool,
    pub session_id: Option<String>,
    pub elapsed_ms: u64,
    pub model_id: Option<String>,
    pub engine_id: Option<String>,
    pub language: String,
    pub diarization_active: bool,
    pub segments_count: usize,
    pub avg_latency_ms: u64,
    /// Speech audio waiting to be transcribed. Grows when the model is slower than real time.
    pub backlog_ms: u64,
    /// The audio file could not be written (disk full, folder gone): the recording is
    /// no longer being saved and the user must know at once.
    #[serde(default)]
    pub audio_write_failed: bool,
    /// Provisional text is being generated while people speak.
    #[serde(default)]
    pub live_preview: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveSessionSummary {
    pub session_id: Option<String>,
    pub audio_path: Option<String>,
    pub duration_ms: u64,
    pub segments: Vec<LiveFinalEvent>,
    pub avg_latency_ms: u64,
}

#[derive(Debug, Clone)]
pub enum PipelineEvent {
    Partial(LivePartialEvent),
    Final(LiveFinalEvent),
}

type EventSink = Arc<dyn Fn(PipelineEvent) + Send + Sync>;

/// Placeholder engine for "record only" sessions: never produces text.
struct NullEngine;

impl SttEngine for NullEngine {
    fn engine_id(&self) -> &'static str {
        "solo-audio"
    }
    fn is_loaded(&self) -> bool {
        true
    }
    fn loaded_model_path(&self) -> Option<&std::path::Path> {
        None
    }
    fn load_model(&mut self, _model_path: &std::path::Path, _use_gpu: bool) -> Result<(), AppError> {
        Ok(())
    }
    fn unload_model(&mut self) {}
    fn transcribe_segment(
        &mut self,
        _samples_16k: &[f32],
        _offset_ms: u64,
        _options: &TranscribeOptions,
    ) -> Result<Vec<crate::stt::TranscriptSegment>, AppError> {
        Ok(Vec::new())
    }
}

/// Speaker labels shown/stored when no diarization tells people apart.
///
/// Generic labels such as "Interlocutores" add nothing but noise on every line. The
/// only distinction worth labelling without diarization is "you" versus "the rest"
/// when both are captured; the UI shows the other side by colour, not by text.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SpeakerLabels {
    label_mic: bool,
}

impl SpeakerLabels {
    pub(crate) fn for_capture(capture: &CaptureConfig) -> Self {
        use crate::audio::CaptureMode;
        let both = match capture.mode {
            CaptureMode::Dual => true,
            CaptureMode::ProcessLoopback => capture.include_mic_with_process,
            CaptureMode::SystemLoopback | CaptureMode::MicOnly => false,
        };
        Self { label_mic: both }
    }

    fn base_label(self, channel: AudioChannel) -> String {
        match channel {
            AudioChannel::Mic if self.label_mic => "Yo".to_string(),
            _ => String::new(),
        }
    }
}

/// Audio for the session WAV, placed at an absolute sample position on the session timeline.
struct WriterChunk {
    channel: AudioChannel,
    start_sample: u64,
    samples: Vec<f32>,
}

/// Change of model and/or language while transcription is stopped. Handled only by
/// the inference thread: capture, VAD and the audio writer never wait for it.
struct SttReconfigure {
    /// New engine to load (the current one is unloaded first). `None` keeps it.
    load: Option<(ModelEngine, PathBuf, bool)>,
    language: String,
    reply: Sender<Result<&'static str, String>>,
}

struct SttJob {
    utterance_id: u64,
    channel: AudioChannel,
    start_ms: u64,
    end_ms: u64,
    samples_16k: Vec<f32>,
    is_final: bool,
    enqueued_at: Instant,
}

/// Wall clock that excludes paused intervals, so `elapsed_ms` (used for notes and
/// bookmarks) stays aligned with segment timestamps, which also skip paused audio.
#[derive(Debug, Default)]
struct PauseClock {
    accumulated: Duration,
    paused_since: Option<Instant>,
}

impl PauseClock {
    fn set_paused(&mut self, paused: bool) {
        match (paused, self.paused_since) {
            (true, None) => self.paused_since = Some(Instant::now()),
            (false, Some(since)) => {
                self.accumulated += since.elapsed();
                self.paused_since = None;
            }
            _ => {}
        }
    }

    fn paused_total(&self) -> Duration {
        self.accumulated + self.paused_since.map(|s| s.elapsed()).unwrap_or_default()
    }
}

struct ActiveLivePipeline {
    session_id: Option<String>,
    audio_path: Option<PathBuf>,
    db: Option<Arc<Mutex<Database>>>,
    model_id: String,
    engine_id: String,
    language: String,
    diarization_active: bool,
    started_at: Instant,
    pause_clock: Mutex<PauseClock>,
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    transcribe_paused: Arc<AtomicBool>,
    mic_muted: Arc<AtomicBool>,
    live_preview: Arc<AtomicBool>,
    segments: Arc<Mutex<Vec<LiveFinalEvent>>>,
    latency_sum_ms: Arc<AtomicU64>,
    latency_count: Arc<AtomicU64>,
    backlog_ms: Arc<AtomicU64>,
    audio_write_failed: Arc<AtomicBool>,
    audio: Option<Arc<AudioManager>>,
    pcm_tx: Option<Sender<ResampledAudioChunk>>,
    vad_handle: Option<JoinHandle<()>>,
    stt_handle: Option<JoinHandle<Option<Box<dyn SttEngine>>>>,
    audio_writer_handle: Option<JoinHandle<()>>,
    stt_control: Sender<SttReconfigure>,
}

/// Coordinates real-time Audio -> VAD -> STT -> UI streaming across isolated OS threads.
pub struct LivePipelineManager {
    active: Mutex<Option<ActiveLivePipeline>>,
    last_segments: Mutex<Vec<LiveFinalEvent>>,
    /// Session whose recording stopped but whose transcription queue is still being
    /// written. It must stay protected (no delete, convert, retranscribe) until done.
    draining: Arc<Mutex<std::collections::HashSet<String>>>,
    /// Where a stopped recording leaves its model: the activity queue's cache, and the key
    /// of the engine (only a model that matches is kept).
    reuse: Mutex<Option<(Arc<crate::stt::engine_cache::EngineCache>, crate::stt::engine_cache::EngineKey)>>,
    /// Background threads emptying the transcription queue of sessions already stopped.
    drain_handles: Mutex<Vec<JoinHandle<()>>>,
    /// Serialises start() calls: two at once would open the capture twice and drop a
    /// running pipeline without stopping it (its session would stay "in progress").
    start_lock: Mutex<()>,
    /// Held for the whole of stop(): quitting the app waits on it, so a stop that is
    /// still closing the file (a long FLAC conversion) is never cut short by exit.
    stop_lock: Mutex<()>,
}

impl Default for LivePipelineManager {
    fn default() -> Self {
        Self::new()
    }
}

impl LivePipelineManager {
    /// Tells the next stopped recording where to leave its model.
    pub fn set_reuse(&self, cache: Arc<crate::stt::engine_cache::EngineCache>, key: crate::stt::engine_cache::EngineKey) {
        if let Ok(mut g) = self.reuse.lock() {
            *g = Some((cache, key));
        }
    }

    /// Forgets where a recording leaves its model (a record-only one has no model).
    /// The model the recording in progress uses, if it transcribes (shown in Activity).
    pub fn recording_model(&self) -> Option<crate::stt::engine_cache::EngineKey> {
        self.reuse.lock().ok().and_then(|g| g.as_ref().map(|(_, k)| k.clone()))
    }

    pub fn clear_reuse(&self) {
        if let Ok(mut g) = self.reuse.lock() {
            *g = None;
        }
    }

    pub fn new() -> Self {
        Self {
            active: Mutex::new(None),
            last_segments: Mutex::new(Vec::new()),
            draining: Arc::new(Mutex::new(std::collections::HashSet::new())),
            drain_handles: Mutex::new(Vec::new()),
            reuse: Mutex::new(None),
            start_lock: Mutex::new(()),
            stop_lock: Mutex::new(()),
        }
    }

    /// The session that must not be touched: the one recording, or the one whose
    /// transcription is still being saved after it stopped.
    pub fn busy_session_id(&self) -> Option<String> {
        self.busy_session_ids().into_iter().next()
    }

    /// Every protected session: the one recording plus all still being saved.
    pub fn busy_session_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.status().session_id.into_iter().collect();
        if let Ok(g) = self.draining.lock() {
            ids.extend(g.iter().cloned());
        }
        ids
    }

    /// Whether `id` must not be deleted, converted or retranscribed right now.
    pub fn is_busy(&self, id: &str) -> bool {
        self.busy_session_ids().iter().any(|b| b == id)
    }

    /// Waits until every stopped session has saved its transcription (used on exit).
    pub fn wait_for_drains(&self) {
        // A stop() that already took the pipeline but has not registered its drain yet.
        drop(self.stop_lock.lock());
        let handles: Vec<JoinHandle<()>> = self
            .drain_handles
            .lock()
            .map(|mut h| std::mem::take(&mut *h))
            .unwrap_or_default();
        for h in handles {
            let _ = h.join();
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn start(
        &self,
        audio: Arc<AudioManager>,
        config: LiveSessionConfig,
        model_engine: ModelEngine,
        model_path: PathBuf,
        vad_path: PathBuf,
        diarization_paths: Option<(PathBuf, PathBuf)>,
        use_gpu: bool,
        app: AppHandle,
        session_id: Option<String>,
        db: Option<Arc<Mutex<Database>>>,
        audio_output_path: Option<AudioOutput>,
        preloaded: Option<Box<dyn SttEngine>>,
    ) -> Result<LiveSessionStatus, AppError> {
        let _start_guard = self
            .start_lock
            .lock()
            .map_err(|_| AppError::Stt("No se pudo iniciar la transcripción en vivo.".to_string()))?;
        let _ = self.stop()?;

        let (pcm_tx, pcm_rx) =
            crossbeam_channel::bounded::<ResampledAudioChunk>(PCM_CHANNEL_CAPACITY);

        let sink: EventSink = Arc::new(move |ev| match ev {
            PipelineEvent::Partial(p) => {
                let _ = app.emit("transcript:partial", p);
            }
            PipelineEvent::Final(f) => {
                let _ = app.emit("transcript:final", f);
            }
        });

        let capture_cfg = config.capture.clone();
        let pipeline = spawn_pipeline_threads(
            Some(Arc::clone(&audio)),
            Some(pcm_tx.clone()),
            pcm_rx,
            config,
            model_engine,
            model_path,
            vad_path,
            diarization_paths,
            use_gpu,
            sink,
            Some((&audio, capture_cfg)),
            session_id,
            db,
            audio_output_path,
            preloaded,
        )?;

        let status = pipeline_to_status(&pipeline);
        let mut guard = self.active.lock().map_err(|_| {
            AppError::Stt("No se pudo guardar el estado del pipeline en vivo.".to_string())
        })?;
        *guard = Some(pipeline);
        Ok(status)
    }

    pub fn set_paused(&self, paused: bool) -> Result<LiveSessionStatus, AppError> {
        let guard = self.active.lock().map_err(|_| {
            AppError::Stt("No se pudo acceder al estado del pipeline en vivo.".to_string())
        })?;
        let Some(pipeline) = guard.as_ref() else {
            return Err(AppError::Stt(
                "No hay ninguna transcripción en vivo activa en este momento.".to_string(),
            ));
        };
        pipeline.paused.store(paused, Ordering::Release);
        if let Ok(mut clock) = pipeline.pause_clock.lock() {
            clock.set_paused(paused);
        }
        Ok(pipeline_to_status(pipeline))
    }

    pub fn toggle_paused(&self) -> Result<LiveSessionStatus, AppError> {
        let guard = self.active.lock().map_err(|_| {
            AppError::Stt("No se pudo acceder al estado del pipeline en vivo.".to_string())
        })?;
        let Some(pipeline) = guard.as_ref() else {
            return Err(AppError::Stt(
                "No hay ninguna transcripción en vivo activa en este momento.".to_string(),
            ));
        };
        let next = !pipeline.paused.load(Ordering::Acquire);
        pipeline.paused.store(next, Ordering::Release);
        if let Ok(mut clock) = pipeline.pause_clock.lock() {
            clock.set_paused(next);
        }
        Ok(pipeline_to_status(pipeline))
    }

    /// Stops (or resumes) only the transcription: the audio keeps being recorded, and
    /// the skipped stretch is stored as a gap that can be transcribed later.
    pub fn set_transcription_paused(&self, paused: bool) -> Result<LiveSessionStatus, AppError> {
        let guard = self.active.lock().map_err(|_| {
            AppError::Stt("No se pudo acceder al estado del pipeline en vivo.".to_string())
        })?;
        let Some(pipeline) = guard.as_ref() else {
            return Err(AppError::Stt(
                "No hay ninguna transcripción en vivo activa en este momento.".to_string(),
            ));
        };
        if pipeline.engine_id == "solo-audio" {
            return Err(AppError::Stt("Esta sesión solo graba audio; no hay transcripción que detener.".to_string()));
        }
        pipeline.transcribe_paused.store(paused, Ordering::Release);
        Ok(pipeline_to_status(pipeline))
    }

    /// Resumes a stopped transcription, optionally with another model and/or language.
    /// Blocks while the model loads (call it off the UI thread); the recording goes on
    /// meanwhile and the time spent loading is part of the untranscribed gap.
    pub fn resume_transcription_with(
        &self,
        model: Option<(String, ModelEngine, PathBuf, bool)>,
        language: String,
    ) -> Result<LiveSessionStatus, AppError> {
        let control = {
            let guard = self.active.lock().map_err(|_| {
                AppError::Stt("No se pudo acceder al estado del pipeline en vivo.".to_string())
            })?;
            let Some(pipeline) = guard.as_ref() else {
                return Err(AppError::Stt("No hay ninguna transcripción en vivo activa en este momento.".to_string()));
            };
            if pipeline.engine_id == "solo-audio" {
                return Err(AppError::Stt("Esta sesión solo graba audio.".to_string()));
            }
            if !pipeline.transcribe_paused.load(Ordering::Acquire) {
                return Err(AppError::Stt("Para cambiar de modelo o idioma, para antes la transcripción.".to_string()));
            }
            pipeline.stt_control.clone()
        };
        let model_id = model.as_ref().map(|m| m.0.clone());
        let (reply_tx, reply_rx) = crossbeam_channel::bounded(1);
        control
            .send(SttReconfigure {
                load: model.map(|(_, kind, path, gpu)| (kind, path, gpu)),
                language: language.clone(),
                reply: reply_tx,
            })
            .map_err(|_| AppError::Stt("El hilo de transcripción ya no está activo.".to_string()))?;
        let outcome = reply_rx
            .recv_timeout(Duration::from_secs(300))
            .map_err(|_| AppError::Stt("El modelo tardó demasiado en cargar.".to_string()))?;

        let mut guard = self.active.lock().map_err(|_| {
            AppError::Stt("No se pudo acceder al estado del pipeline en vivo.".to_string())
        })?;
        let Some(pipeline) = guard.as_mut() else {
            return Err(AppError::Stt("La grabación terminó mientras se cargaba el modelo.".to_string()));
        };
        let engine_id = match outcome {
            Ok(id) => id,
            Err(err) => {
                // When even the previous model could not be reloaded, nothing is loaded:
                // the status must say so instead of naming a model that is gone.
                if err.contains("no hay ningún modelo cargado") {
                    pipeline.engine_id = "sin modelo".to_string();
                }
                return Err(AppError::Stt(format!(
                    "No se pudo cargar ese modelo ({err}). La transcripción continúa parada y el audio se sigue grabando."
                )));
            }
        };
        if let Some(id) = model_id {
            pipeline.model_id = id;
        }
        pipeline.engine_id = engine_id.to_string();
        pipeline.language = language;
        if let (Some(sid), Some(db)) = (pipeline.session_id.as_deref(), pipeline.db.as_ref()) {
            if let Ok(db) = db.lock() {
                let _ = db.set_session_stt(sid, &pipeline.model_id, &pipeline.engine_id, &pipeline.language);
            }
        }
        pipeline.transcribe_paused.store(false, Ordering::Release);
        Ok(pipeline_to_status(pipeline))
    }

    pub fn set_mic_muted(&self, muted: bool) -> Result<LiveSessionStatus, AppError> {
        let guard = self.active.lock().map_err(|_| {
            AppError::Stt("No se pudo acceder al estado del pipeline en vivo.".to_string())
        })?;
        let Some(pipeline) = guard.as_ref() else {
            return Err(AppError::Stt(
                "No hay ninguna transcripción en vivo activa en este momento.".to_string(),
            ));
        };
        pipeline.mic_muted.store(muted, Ordering::Release);
        Ok(pipeline_to_status(pipeline))
    }

    /// Turns the provisional text on or off during a recording. Off, the jobs already
    /// queued are dropped too, so the effect is immediate.
    pub fn set_live_preview(&self, on: bool) -> Result<LiveSessionStatus, AppError> {
        let guard = self.active.lock().map_err(|_| {
            AppError::Stt("No se pudo acceder al estado del pipeline en vivo.".to_string())
        })?;
        let Some(pipeline) = guard.as_ref() else {
            return Err(AppError::Stt(
                "No hay ninguna transcripción en vivo activa en este momento.".to_string(),
            ));
        };
        pipeline.live_preview.store(on && pipeline.engine_id != "solo-audio", Ordering::Release);
        Ok(pipeline_to_status(pipeline))
    }

    pub fn toggle_mic_muted(&self) -> Result<LiveSessionStatus, AppError> {
        let guard = self.active.lock().map_err(|_| {
            AppError::Stt("No se pudo acceder al estado del pipeline en vivo.".to_string())
        })?;
        let Some(pipeline) = guard.as_ref() else {
            return Err(AppError::Stt(
                "No hay ninguna transcripción en vivo activa en este momento.".to_string(),
            ));
        };
        let next = !pipeline.mic_muted.load(Ordering::Acquire);
        pipeline.mic_muted.store(next, Ordering::Release);
        Ok(pipeline_to_status(pipeline))
    }

    pub fn status(&self) -> LiveSessionStatus {
        let Ok(guard) = self.active.lock() else {
            return empty_live_status();
        };
        match guard.as_ref() {
            Some(pipeline) => pipeline_to_status(pipeline),
            None => empty_live_status(),
        }
    }

    pub fn recent_segments(&self) -> Vec<LiveFinalEvent> {
        if let Ok(guard) = self.active.lock() {
            if let Some(pipeline) = guard.as_ref() {
                return pipeline
                    .segments
                    .lock()
                    .map(|s| s.clone())
                    .unwrap_or_default();
            }
        }
        self.last_segments
            .lock()
            .map(|s| s.clone())
            .unwrap_or_default()
    }

    pub fn stop(&self) -> Result<LiveSessionSummary, AppError> {
        let _stopping = self.stop_lock.lock().map_err(|_| {
            AppError::Stt("No se pudo acceder al estado del pipeline en vivo.".to_string())
        })?;
        let existing = {
            let mut guard = self.active.lock().map_err(|_| {
                AppError::Stt("No se pudo acceder al estado del pipeline en vivo.".to_string())
            })?;
            guard.take()
        };

        let Some(mut pipeline) = existing else {
            return Ok(LiveSessionSummary {
                session_id: None,
                audio_path: None,
                duration_ms: 0,
                segments: Vec::new(),
                avg_latency_ms: 0,
            });
        };

        if let Some(audio) = pipeline.audio.take() {
            let _ = audio.stop();
        }
        drop(pipeline.pcm_tx.take());
        pipeline.stop.store(true, Ordering::Release);

        if let Some(handle) = pipeline.vad_handle.take() {
            let _ = handle.join();
        }
        if let Some(handle) = pipeline.audio_writer_handle.take() {
            let _ = handle.join();
        }

        // The recording is complete on disk now. Link it and close the session
        // *before* waiting for the transcription queue, which can take minutes with a
        // slow model: a crash or forced exit in that time must not orphan the audio.
        let duration_ms = active_elapsed_ms(&pipeline);
        // FLAC is recorded as a WAV and converted at the end; if that conversion
        // failed, the WAV is still the recording and must be linked, never dropped.
        let has_audio = |p: &PathBuf| std::fs::metadata(p).map(|m| m.len() > 44).unwrap_or(false);
        let saved_audio_path = pipeline.audio_path.as_ref().and_then(|path| {
            if has_audio(path) {
                return Some(path.to_string_lossy().into_owned());
            }
            let staging = path.with_extension("wav");
            if staging != *path && has_audio(&staging) {
                warn!(path = %staging.display(), "No se pudo convertir a FLAC; se conserva el WAV");
                return Some(staging.to_string_lossy().into_owned());
            }
            // The folder itself is unreachable (an unplugged drive, a lost share): the
            // file may well exist. Link the expected path so the audio is there again
            // when the drive returns, instead of closing the session without audio.
            match std::fs::metadata(path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    warn!(error = %e, path = %path.display(), "Audio no accesible al terminar; se enlaza la ruta prevista");
                    return Some(path.to_string_lossy().into_owned());
                }
                _ => {}
            }
            let _ = std::fs::remove_file(path);
            None
        });

        if let (Some(sid), Some(db_arc)) = (pipeline.session_id.as_deref(), pipeline.db.as_ref()) {
            if let Ok(db) = db_arc.lock() {
                if let Err(err) = db.finish_session(sid, duration_ms, saved_audio_path.clone()) {
                    warn!(error = %err, session_id = %sid, "No se pudo finalizar la sesión en SQLite");
                }
            }
        }

        // What is transcribed right now is returned at once. Finals still queued are
        // transcribed and saved by a background thread: waiting for them here would keep
        // the UI on "stopping" (and block the next recording) for minutes with a slow
        // model. The session stays protected until that thread ends.
        let segments_now = pipeline.segments.lock().map(|s| s.clone()).unwrap_or_default();
        let count = pipeline.latency_count.load(Ordering::Acquire);
        let avg_latency_ms = pipeline
            .latency_sum_ms
            .load(Ordering::Acquire)
            .checked_div(count)
            .unwrap_or(0);
        if let Ok(mut last) = self.last_segments.lock() {
            *last = segments_now.clone();
        }
        if let Some(handle) = pipeline.stt_handle.take() {
            // Its engine comes back at the join; `stop` keeps it for the activity queue.
            let sid = pipeline.session_id.clone();
            if let Some(id) = sid.as_ref() {
                if let Ok(mut d) = self.draining.lock() {
                    d.insert(id.clone());
                }
            }
            let draining = Arc::clone(&self.draining);
            let reuse = self.reuse.lock().ok().and_then(|g| g.clone());
            let spawned = std::thread::Builder::new().name("stt-drain".to_string()).spawn(move || {
                let engine = handle.join().ok().flatten();
                // The model goes back for the activity queue (same model) when there is a cache.
                if let (Some((cache, key)), Some(engine)) = (reuse, engine) {
                    cache.put(key, engine);
                }
                if let (Some(id), Ok(mut d)) = (sid, draining.lock()) {
                    d.remove(&id);
                }
            });
            match spawned {
                Ok(h) => {
                    if let Ok(mut hs) = self.drain_handles.lock() {
                        hs.retain(|h| !h.is_finished());
                        hs.push(h);
                    }
                }
                Err(err) => warn!(error = %err, "No se pudo vigilar el final de la transcripción"),
            }
        }
        let segments = segments_now;

        Ok(LiveSessionSummary {
            session_id: pipeline.session_id.clone(),
            audio_path: saved_audio_path,
            duration_ms,
            segments,
            avg_latency_ms,
        })
    }
}

fn empty_live_status() -> LiveSessionStatus {
    LiveSessionStatus {
        active: false,
        paused: false,
        transcription_paused: false,
        mic_muted: false,
        session_id: None,
        elapsed_ms: 0,
        model_id: None,
        engine_id: None,
        language: "es".to_string(),
        diarization_active: false,
        segments_count: 0,
        avg_latency_ms: 0,
        backlog_ms: 0,
        audio_write_failed: false,
        live_preview: false,
    }
}

fn active_elapsed_ms(p: &ActiveLivePipeline) -> u64 {
    let paused = p
        .pause_clock
        .lock()
        .map(|c| c.paused_total())
        .unwrap_or_default();
    u64::try_from(p.started_at.elapsed().saturating_sub(paused).as_millis()).unwrap_or(u64::MAX)
}

fn pipeline_to_status(p: &ActiveLivePipeline) -> LiveSessionStatus {
    let count = p.latency_count.load(Ordering::Acquire);
    let avg_latency_ms = p
        .latency_sum_ms
        .load(Ordering::Acquire)
        .checked_div(count)
        .unwrap_or(0);
    let segments_count = p.segments.lock().map(|s| s.len()).unwrap_or(0);

    LiveSessionStatus {
        active: !p.stop.load(Ordering::Acquire),
        paused: p.paused.load(Ordering::Acquire),
        transcription_paused: p.transcribe_paused.load(Ordering::Acquire),
        mic_muted: p.mic_muted.load(Ordering::Acquire),
        session_id: p.session_id.clone(),
        elapsed_ms: active_elapsed_ms(p),
        model_id: Some(p.model_id.clone()),
        engine_id: Some(p.engine_id.clone()),
        language: p.language.clone(),
        diarization_active: p.diarization_active,
        segments_count,
        avg_latency_ms,
        backlog_ms: p.backlog_ms.load(Ordering::Acquire),
        audio_write_failed: p.audio_write_failed.load(Ordering::Acquire),
        live_preview: p.live_preview.load(Ordering::Acquire),
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_pipeline_threads(
    audio: Option<Arc<AudioManager>>,
    pcm_tx: Option<Sender<ResampledAudioChunk>>,
    pcm_rx: Receiver<ResampledAudioChunk>,
    config: LiveSessionConfig,
    model_engine: ModelEngine,
    model_path: PathBuf,
    vad_path: PathBuf,
    diarization_paths: Option<(PathBuf, PathBuf)>,
    use_gpu: bool,
    sink: EventSink,
    start_capture: Option<(&Arc<AudioManager>, CaptureConfig)>,
    session_id: Option<String>,
    db: Option<Arc<Mutex<Database>>>,
    audio_output_path: Option<AudioOutput>,
    preloaded: Option<Box<dyn SttEngine>>,
) -> Result<ActiveLivePipeline, AppError> {
    let mic_vad = SileroVad::load(&vad_path)?;
    let loopback_vad = SileroVad::load(&vad_path)?;

    // "Record only" skips loading the STT model entirely (saves RAM/VRAM and CPU).
    // A model already in memory (the activity queue paused to make room) is reused.
    let engine: Box<dyn SttEngine> = if config.record_only {
        Box::new(NullEngine)
    } else if let Some(e) = preloaded {
        e
    } else {
        create_engine_for_model(model_engine, &model_path, use_gpu)?
    };
    let engine_id = engine.engine_id().to_string();

    let diarizer = if config.enable_diarization {
        match diarization_paths {
            Some((seg_path, emb_path)) => match SherpaDiarizer::load(&seg_path, &emb_path, 0.5) {
                Ok(d) => Some(d),
                Err(err) => {
                    warn!(error = %err, "No se pudo cargar diarización Sherpa-ONNX; se continuará sin diarizar");
                    None
                }
            },
            None => None,
        }
    } else {
        None
    };
    let diarization_active = diarizer.is_some();

    let stop = Arc::new(AtomicBool::new(false));
    let paused = Arc::new(AtomicBool::new(false));
    let transcribe_paused = Arc::new(AtomicBool::new(false));
    let mic_muted = Arc::new(AtomicBool::new(false));
    let live_preview = Arc::new(AtomicBool::new(config.live_preview && !config.record_only));
    let vad_live_preview = Arc::clone(&live_preview);
    let segments = Arc::new(Mutex::new(Vec::new()));
    let latency_sum_ms = Arc::new(AtomicU64::new(0));
    let latency_count = Arc::new(AtomicU64::new(0));
    let latest_mic_utt = Arc::new(AtomicU64::new(0));
    let latest_lb_utt = Arc::new(AtomicU64::new(0));

    let backlog_ms = Arc::new(AtomicU64::new(0));

    // Unbounded on purpose: the VAD thread must never block, otherwise capture drops
    // audio. Finals are small (one utterance each) and stale partials are skipped by
    // the STT thread, so the queue only grows if the model is slower than real time,
    // which is surfaced to the UI through `backlog_ms`.
    let (job_tx, job_rx) = crossbeam_channel::unbounded::<SttJob>();

    let writer_channels = {
        use crate::audio::CaptureMode;
        let cap = &config.capture;
        let mic = matches!(cap.mode, CaptureMode::Dual | CaptureMode::MicOnly)
            || (cap.mode == CaptureMode::ProcessLoopback && cap.include_mic_with_process);
        let lb = cap.mode != CaptureMode::MicOnly;
        [mic, lb]
    };

    let audio_write_failed = Arc::new(AtomicBool::new(false));
    let (audio_writer_tx, audio_writer_handle) = if let Some(output) = audio_output_path.clone() {
        let (tx, rx) = crossbeam_channel::unbounded::<WriterChunk>();
        let failed = Arc::clone(&audio_write_failed);
        let writer_handle = std::thread::Builder::new()
            .name("audio-writer".to_string())
            .spawn(move || {
                if !run_audio_writer_thread(rx, &output, writer_channels) {
                    failed.store(true, Ordering::Release);
                }
            })
            .map_err(|err| {
                AppError::Audio(format!(
                    "No se pudo iniciar el grabador WAV de sesión ({err})."
                ))
            })?;
        (Some(tx), Some(writer_handle))
    } else {
        (None, None)
    };

    let vad_stop = Arc::clone(&stop);
    let vad_paused = Arc::clone(&paused);
    let vad_transcribe_paused = Arc::clone(&transcribe_paused);
    let vad_gap_db = session_id.clone().zip(db.clone());
    let vad_mic_muted = Arc::clone(&mic_muted);
    let vad_latest_mic = Arc::clone(&latest_mic_utt);
    let vad_latest_lb = Arc::clone(&latest_lb_utt);
    let vad_backlog = Arc::clone(&backlog_ms);
    let vad_cfg = config.vad.clone();
    let partial_interval_ms = config
        .partial_interval_ms
        .unwrap_or(DEFAULT_PARTIAL_INTERVAL_MS)
        .max(300);

    let vad_handle = match std::thread::Builder::new()
        .name("vad-segmenter".to_string())
        .spawn(move || {
            run_vad_segmenter_thread(
                pcm_rx,
                job_tx,
                audio_writer_tx,
                mic_vad,
                loopback_vad,
                vad_cfg,
                partial_interval_ms,
                vad_stop,
                vad_paused,
                vad_transcribe_paused,
                vad_gap_db,
                vad_mic_muted,
                vad_latest_mic,
                vad_latest_lb,
                vad_backlog,
                vad_live_preview,
            );
        }) {
        Ok(handle) => handle,
        Err(err) => {
            stop.store(true, Ordering::Release);
            if let Some(wh) = audio_writer_handle {
                let _ = wh.join();
            }
            return Err(AppError::Stt(format!("No se pudo lanzar el hilo VAD ({err}).")));
        }
    };

    let stt_segments = Arc::clone(&segments);
    let stt_sum = Arc::clone(&latency_sum_ms);
    let stt_cnt = Arc::clone(&latency_count);
    let stt_latest_mic = Arc::clone(&latest_mic_utt);
    let stt_latest_lb = Arc::clone(&latest_lb_utt);
    let stt_backlog = Arc::clone(&backlog_ms);
    let stt_session_id = session_id.clone();
    let stt_transcribe_paused = Arc::clone(&transcribe_paused);
    let stt_live_preview = Arc::clone(&live_preview);
    let labels = SpeakerLabels::for_capture(&config.capture);
    let stt_db = db.clone();
    let options = TranscribeOptions {
        language: config.language.clone(),
        initial_prompt: config.initial_prompt.clone(),
        translate: false,
        threads: None,
        use_gpu,
        preview: false,
    };

    let (stt_control, control_rx) = crossbeam_channel::unbounded::<SttReconfigure>();
    let loaded = (model_engine, model_path.clone(), use_gpu);
    let stt_handle = match std::thread::Builder::new()
        .name("stt-inference".to_string())
        .spawn(move || -> Option<Box<dyn SttEngine>> {
            Some(run_stt_inference_thread(
                job_rx,
                control_rx,
                loaded,
                engine,
                diarizer,
                options,
                sink,
                stt_segments,
                stt_sum,
                stt_cnt,
                stt_latest_mic,
                stt_latest_lb,
                stt_backlog,
                stt_transcribe_paused,
                stt_live_preview,
                stt_session_id,
                stt_db,
                labels,
            ))
        }) {
        Ok(handle) => handle,
        Err(err) => {
            stop.store(true, Ordering::Release);
            drop(pcm_tx);
            let _ = vad_handle.join();
            if let Some(wh) = audio_writer_handle {
                let _ = wh.join();
            }
            return Err(AppError::Stt(format!(
                "No se pudo lanzar el hilo de inferencia STT ({err})."
            )));
        }
    };

    if let (Some((audio_mgr, capture_cfg)), Some(tx)) = (start_capture, pcm_tx.as_ref()) {
        if let Err(err) = audio_mgr.start_with_sink(capture_cfg, None, Some(tx.clone())) {
            stop.store(true, Ordering::Release);
            drop(pcm_tx);
            let _ = vad_handle.join();
            if let Some(wh) = audio_writer_handle {
                let _ = wh.join();
            }
            let _ = stt_handle.join();
            return Err(err);
        }
    }

    info!(
        model_id = %config.model_id,
        engine_id = %engine_id,
        diarization = diarization_active,
        session_id = ?session_id,
        "Pipeline de transcripción en tiempo real iniciado"
    );

    Ok(ActiveLivePipeline {
        session_id,
        audio_path: audio_output_path.map(|o| o.path),
        db,
        model_id: config.model_id,
        engine_id,
        language: config.language,
        diarization_active,
        started_at: Instant::now(),
        pause_clock: Mutex::new(PauseClock::default()),
        stop,
        paused,
        transcribe_paused,
        mic_muted,
        live_preview,
        segments,
        latency_sum_ms,
        latency_count,
        backlog_ms,
        audio_write_failed,
        audio,
        pcm_tx,
        vad_handle: Some(vad_handle),
        stt_handle: Some(stt_handle),
        audio_writer_handle,
        stt_control,
    })
}

struct ChannelSegmenter {
    channel: AudioChannel,
    vad: SileroVad,
    pending_frames: Vec<f32>,
    pre_pad_ring: VecDeque<f32>,
    pre_pad_cap: usize,
    in_speech: bool,
    active_samples: Vec<f32>,
    utterance_id: u64,
    utterance_start_ms: u64,
    processed_ms: u64,
    silence_run_frames: usize,
    speech_frames: usize,
    last_partial_emit: Instant,
    partial_interval: Duration,
    /// Provisional text wanted: without it no preview job is ever queued.
    preview: bool,
    min_silence_frames: usize,
    min_speech_frames: usize,
    max_segment_frames: usize,
    threshold: f32,
}

impl ChannelSegmenter {
    fn new(
        channel: AudioChannel,
        vad: SileroVad,
        config: &VadConfig,
        partial_interval_ms: u64,
    ) -> Self {
        let frame_ms = FRAME_DURATION_MS as u32;
        let min_silence_frames = config.min_silence_ms.div_ceil(frame_ms).max(1) as usize;
        let min_speech_frames = config.min_speech_ms.div_ceil(frame_ms).max(1) as usize;
        let max_segment_frames = config
            .max_segment_ms
            .div_ceil(frame_ms)
            .max(min_speech_frames as u32) as usize;
        let pre_pad_cap =
            ((u64::from(config.speech_pad_ms) * u64::from(TARGET_SAMPLE_RATE)) / 1_000) as usize;

        Self {
            channel,
            vad,
            pending_frames: Vec::with_capacity(VAD_FRAME_SAMPLES * 2),
            pre_pad_ring: VecDeque::with_capacity(pre_pad_cap + VAD_FRAME_SAMPLES),
            pre_pad_cap,
            in_speech: false,
            active_samples: Vec::new(),
            utterance_id: 0,
            utterance_start_ms: 0,
            processed_ms: 0,
            silence_run_frames: 0,
            speech_frames: 0,
            last_partial_emit: Instant::now(),
            partial_interval: Duration::from_millis(partial_interval_ms),
            preview: true,
            min_silence_frames,
            min_speech_frames,
            max_segment_frames,
            threshold: config.threshold,
        }
    }

    fn push_samples(
        &mut self,
        samples_16k: &[f32],
        next_utt_id: &AtomicU64,
        latest_channel_utt: &AtomicU64,
        job_tx: &Sender<SttJob>,
        backlog_ms: &AtomicU64,
    ) {
        self.pending_frames.extend_from_slice(samples_16k);

        let mut offset = 0_usize;
        while self.pending_frames.len().saturating_sub(offset) >= VAD_FRAME_SAMPLES {
            let frame = &self.pending_frames[offset..offset + VAD_FRAME_SAMPLES];
            offset += VAD_FRAME_SAMPLES;

            let prob = self.vad.process_frame(frame).unwrap_or(0.0);
            let is_speech = prob >= self.threshold;

            if !self.in_speech {
                for &s in frame {
                    if self.pre_pad_ring.len() >= self.pre_pad_cap {
                        self.pre_pad_ring.pop_front();
                    }
                    self.pre_pad_ring.push_back(s);
                }

                if is_speech {
                    self.in_speech = true;
                    self.utterance_id = next_utt_id.fetch_add(1, Ordering::AcqRel) + 1;
                    latest_channel_utt.store(self.utterance_id, Ordering::Release);
                    let pre_ms = ((self.pre_pad_ring.len() as u64) * 1_000)
                        / u64::from(TARGET_SAMPLE_RATE);
                    self.utterance_start_ms = self.processed_ms.saturating_sub(pre_ms);
                    self.active_samples.clear();
                    self.active_samples.extend(self.pre_pad_ring.iter().copied());
                    self.silence_run_frames = 0;
                    self.speech_frames = 1;
                    self.last_partial_emit = Instant::now();
                }
            } else {
                self.active_samples.extend_from_slice(frame);
                self.speech_frames += 1;

                if is_speech {
                    self.silence_run_frames = 0;
                } else {
                    self.silence_run_frames += 1;
                }

                let reached_silence = self.silence_run_frames >= self.min_silence_frames;
                let reached_max = self.speech_frames >= self.max_segment_frames;

                if reached_silence || reached_max {
                    self.emit_final(job_tx, backlog_ms);
                } else if self.preview
                    && self.last_partial_emit.elapsed() >= self.partial_interval
                    && self.active_samples.len() >= 8_000
                {
                    // Only the tail of a long utterance is re-transcribed for the preview,
                    // so the cost of each partial stays bounded.
                    let skip = self.active_samples.len().saturating_sub(PARTIAL_WINDOW_SAMPLES);
                    let skip_ms = (skip as u64 * 1_000) / u64::from(TARGET_SAMPLE_RATE);
                    let end_ms = self.processed_ms + FRAME_DURATION_MS;
                    let _ = job_tx.send(SttJob {
                        utterance_id: self.utterance_id,
                        channel: self.channel,
                        start_ms: self.utterance_start_ms + skip_ms,
                        end_ms,
                        samples_16k: self.active_samples[skip..].to_vec(),
                        is_final: false,
                        enqueued_at: Instant::now(),
                    });
                    self.last_partial_emit = Instant::now();
                }
            }

            self.processed_ms += FRAME_DURATION_MS;
        }

        if offset > 0 {
            self.pending_frames.drain(..offset);
        }
    }

    fn emit_final(&mut self, job_tx: &Sender<SttJob>, backlog_ms: &AtomicU64) {
        if self.in_speech && self.speech_frames >= self.min_speech_frames {
            let duration_ms = ((self.active_samples.len() as u64) * 1_000)
                / u64::from(TARGET_SAMPLE_RATE);
            backlog_ms.fetch_add(duration_ms, Ordering::AcqRel);
            let job = SttJob {
                utterance_id: self.utterance_id,
                channel: self.channel,
                start_ms: self.utterance_start_ms,
                end_ms: self.utterance_start_ms.saturating_add(duration_ms),
                samples_16k: std::mem::take(&mut self.active_samples),
                is_final: true,
                enqueued_at: Instant::now(),
            };
            let _ = job_tx.send(job);
        } else {
            self.active_samples.clear();
        }
        self.in_speech = false;
        self.silence_run_frames = 0;
        self.speech_frames = 0;
        self.pre_pad_ring.clear();
    }

    fn flush(&mut self, job_tx: &Sender<SttJob>, backlog_ms: &AtomicU64) {
        if !self.pending_frames.is_empty() && self.in_speech {
            self.active_samples.append(&mut self.pending_frames);
        } else {
            self.pending_frames.clear();
        }
        self.emit_final(job_tx, backlog_ms);
    }

    /// Closes the current utterance at a pause, so speech before and after the
    /// pause is never merged. Pending sub-frame samples are kept (timeline stays exact).
    fn close_for_pause(&mut self, job_tx: &Sender<SttJob>, backlog_ms: &AtomicU64) {
        if self.in_speech {
            self.emit_final(job_tx, backlog_ms);
        }
        self.pre_pad_ring.clear();
        self.vad.reset();
    }

    /// Moves the timeline to an absolute sample position (used after a pause).
    fn realign_to(&mut self, sample_pos: u64) {
        self.pending_frames.clear();
        self.processed_ms = sample_pos * 1_000 / u64::from(TARGET_SAMPLE_RATE);
    }

    /// Advances the timeline by `samples` of silence (a gap in the device stream).
    /// Long gaps are fast-forwarded instead of running the VAD on every zero frame.
    fn advance_silence(
        &mut self,
        mut samples: usize,
        next_utt_id: &AtomicU64,
        latest_channel_utt: &AtomicU64,
        job_tx: &Sender<SttJob>,
        backlog_ms: &AtomicU64,
    ) {
        if self.in_speech {
            // Feed enough real silence for the VAD to close the utterance naturally.
            let close = (self.min_silence_frames + 1) * VAD_FRAME_SAMPLES;
            let n = close.min(samples);
            self.push_samples(&vec![0.0; n], next_utt_id, latest_channel_utt, job_tx, backlog_ms);
            samples -= n;
            if self.in_speech && samples > 0 {
                self.emit_final(job_tx, backlog_ms);
            }
        }
        if samples == 0 {
            return;
        }
        let total = self.pending_frames.len() + samples;
        self.processed_ms += (total / VAD_FRAME_SAMPLES) as u64 * FRAME_DURATION_MS;
        self.pending_frames.clear();
        self.pending_frames.resize(total % VAD_FRAME_SAMPLES, 0.0);
        self.pre_pad_ring.clear();
        self.vad.reset();
    }
}

/// Per-channel position on the session timeline (16 kHz samples, pauses excluded).
#[derive(Default)]
struct ChannelClock {
    written_samples: u64,
}

fn ms_to_samples(ms: u64) -> u64 {
    ms * u64::from(TARGET_SAMPLE_RATE) / 1_000
}

#[allow(clippy::too_many_arguments)]
fn run_vad_segmenter_thread(
    pcm_rx: Receiver<ResampledAudioChunk>,
    job_tx: Sender<SttJob>,
    audio_writer_tx: Option<Sender<WriterChunk>>,
    mic_vad: SileroVad,
    loopback_vad: SileroVad,
    vad_config: VadConfig,
    partial_interval_ms: u64,
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    transcribe_paused: Arc<AtomicBool>,
    gap_db: Option<(String, Arc<Mutex<Database>>)>,
    mic_muted: Arc<AtomicBool>,
    latest_mic_utt: Arc<AtomicU64>,
    latest_lb_utt: Arc<AtomicU64>,
    backlog_ms: Arc<AtomicU64>,
    live_preview: Arc<AtomicBool>,
) {
    let next_utt_id = AtomicU64::new(0);
    let mut mic_seg = ChannelSegmenter::new(AudioChannel::Mic, mic_vad, &vad_config, partial_interval_ms);
    let mut lb_seg =
        ChannelSegmenter::new(AudioChannel::Loopback, loopback_vad, &vad_config, partial_interval_ms);
    let mut mic_clock = ChannelClock::default();
    let mut lb_clock = ChannelClock::default();

    // Capture timestamps include paused time; subtract it to get the session timeline.
    let mut paused_capture_ms = 0_u64;
    let mut pause_started_at: Option<u64> = None;
    let mut was_paused = false;
    // Start (session ms) of the stretch recorded while transcription was stopped.
    let mut was_transcribe_paused = false;
    let mut gap_start_ms: Option<u64> = None;
    let record_gap = |from_ms: u64, to_ms: u64| {
        if let Some((sid, db)) = gap_db.as_ref() {
            if let Ok(mut guard) = db.lock() {
                if let Err(err) = guard.add_gap(sid, from_ms, to_ms) {
                    warn!(error = %err, "No se pudo guardar el tramo sin transcribir");
                }
            }
        }
    };

    loop {
        if stop.load(Ordering::Acquire) && pcm_rx.is_empty() {
            break;
        }

        let is_paused = paused.load(Ordering::Acquire);
        if is_paused && !was_paused {
            mic_seg.close_for_pause(&job_tx, &backlog_ms);
            lb_seg.close_for_pause(&job_tx, &backlog_ms);
        }
        was_paused = is_paused;

        let timeline_ms =
            mic_clock.written_samples.max(lb_clock.written_samples) * 1_000 / u64::from(TARGET_SAMPLE_RATE);
        let transcribing_stopped = transcribe_paused.load(Ordering::Acquire);
        if transcribing_stopped && !was_transcribe_paused {
            // Whatever was being spoken is still queued as a final, which the STT
            // thread turns into a gap too, so nothing is silently lost.
            mic_seg.close_for_pause(&job_tx, &backlog_ms);
            lb_seg.close_for_pause(&job_tx, &backlog_ms);
            gap_start_ms = Some(timeline_ms);
        } else if !transcribing_stopped && was_transcribe_paused {
            if let Some(from) = gap_start_ms.take() {
                record_gap(from, timeline_ms);
            }
        }
        was_transcribe_paused = transcribing_stopped;

        match pcm_rx.recv_timeout(Duration::from_millis(25)) {
            Ok(mut chunk) => {
                if paused.load(Ordering::Acquire) {
                    pause_started_at.get_or_insert(chunk.timestamp_ms);
                    continue;
                }
                if let Some(began) = pause_started_at.take() {
                    paused_capture_ms += chunk.timestamp_ms.saturating_sub(began);
                    // Both channels resume from the same point after a pause.
                    let resume_at = ms_to_samples(chunk.timestamp_ms.saturating_sub(paused_capture_ms))
                        .saturating_sub(chunk.samples_16k.len() as u64);
                    let target = resume_at.max(mic_clock.written_samples).max(lb_clock.written_samples);
                    mic_clock.written_samples = target;
                    lb_clock.written_samples = target;
                    mic_seg.realign_to(target);
                    lb_seg.realign_to(target);
                }

                if chunk.channel == AudioChannel::Mic && mic_muted.load(Ordering::Acquire) {
                    // Keep the mic timeline advancing (silence) so its timestamps stay
                    // aligned with the loopback channel and the recorded WAV.
                    chunk.samples_16k.iter_mut().for_each(|s| *s = 0.0);
                }

                let (seg, clock, latest) = match chunk.channel {
                    AudioChannel::Mic => (&mut mic_seg, &mut mic_clock, &latest_mic_utt),
                    AudioChannel::Loopback => (&mut lb_seg, &mut lb_clock, &latest_lb_utt),
                };

                // `timestamp_ms` marks when the chunk *ended* on the capture clock.
                let chunk_len = chunk.samples_16k.len() as u64;
                let expected_start =
                    ms_to_samples(chunk.timestamp_ms.saturating_sub(paused_capture_ms)).saturating_sub(chunk_len);
                let gap = expected_start.saturating_sub(clock.written_samples);
                if gap > ms_to_samples(GAP_TOLERANCE_MS) {
                    // The device stopped delivering audio (silent loopback source, or a
                    // stall): insert the missing time as silence so timestamps stay real.
                    // The WAV writer zero-fills it on its own, since chunks carry positions.
                    seg.advance_silence(gap as usize, &next_utt_id, latest, &job_tx, &backlog_ms);
                    clock.written_samples += gap;
                }

                if let Some(writer_tx) = audio_writer_tx.as_ref() {
                    let _ = writer_tx.send(WriterChunk {
                        channel: chunk.channel,
                        start_sample: clock.written_samples,
                        samples: chunk.samples_16k.clone(),
                    });
                }
                clock.written_samples += chunk_len;
                if transcribing_stopped {
                    // Recording continues; the timeline just moves forward untranscribed.
                    seg.advance_silence(chunk_len as usize, &next_utt_id, latest, &job_tx, &backlog_ms);
                } else {
                    seg.preview = live_preview.load(Ordering::Acquire);
                    seg.push_samples(&chunk.samples_16k, &next_utt_id, latest, &job_tx, &backlog_ms);
                }
            }
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
        }
    }

    if let Some(from) = gap_start_ms.take() {
        let end = mic_clock.written_samples.max(lb_clock.written_samples) * 1_000 / u64::from(TARGET_SAMPLE_RATE);
        record_gap(from, end);
    }
    if transcribe_paused.load(Ordering::Acquire) {
        mic_seg.close_for_pause(&job_tx, &backlog_ms);
        lb_seg.close_for_pause(&job_tx, &backlog_ms);
    } else {
        mic_seg.flush(&job_tx, &backlog_ms);
        lb_seg.flush(&job_tx, &backlog_ms);
    }
    drop(audio_writer_tx);
}

/// Mixes both channels into a mono WAV, placing every chunk at its timeline
/// position so gaps and drift never shift one channel against the other.
/// Returns `false` if the audio could not be saved completely (the caller warns the UI).
fn run_audio_writer_thread(rx: Receiver<WriterChunk>, output: &AudioOutput, channels: [bool; 2]) -> bool {
    let path = output.live_path();
    let mut sink = match AudioSink::create(&path, output.live_format(), output.bitrate_kbps) {
        Ok(s) => s,
        Err(err) => {
            warn!(error = %err, path = %path.display(), "No se pudo abrir el archivo de audio de la sesión");
            return false;
        }
    };
    let mut write_ok = true;

    // Mix buffer starting at absolute sample `base`.
    let mut base: u64 = 0;
    let mut mix: VecDeque<f32> = VecDeque::new();
    // Highest absolute sample each channel has reached.
    let mut reached = [0_u64; 2];
    // Channels this session captures (index 0 = mic, 1 = loopback). Known up front, so
    // the writer waits for the second channel even before its first packet arrives.
    let active = channels;

    let mut since_checkpoint: u64 = 0;
    // At most 1 s per write: a long gap (a stalled device, a suspended PC) is filled
    // with silence in steps instead of one huge allocation.
    let block_len = TARGET_SAMPLE_RATE as u64;
    let mut write_until = |mix: &mut VecDeque<f32>, base: &mut u64, upto: u64| -> bool {
        while *base < upto {
            let n = usize::try_from((upto - *base).min(block_len)).unwrap_or(0);
            if n == 0 {
                return false; // cannot make progress: never spin
            }
            let block: Vec<f32> = (0..n).map(|_| mix.pop_front().unwrap_or(0.0)).collect();
            if let Err(err) = sink.write(&block) {
                warn!(error = %err, "No se pudo escribir el audio de la sesión (¿disco lleno?)");
                return false;
            }
            *base += n as u64;
            since_checkpoint += n as u64;
            // Flush every ~2 s so a crash or forced exit still leaves a playable file
            // covering almost the whole recording (a flush is a few KB of disk I/O).
            if since_checkpoint >= 2 * u64::from(TARGET_SAMPLE_RATE) {
                since_checkpoint = 0;
                sink.checkpoint();
            }
        }
        true
    };

    while let Ok(chunk) = rx.recv() {
        let idx = usize::from(chunk.channel == AudioChannel::Loopback);
        let end = chunk.start_sample + chunk.samples.len() as u64;
        // A chunk far ahead of everything written (a suspended PC, a stalled device):
        // the hole is silence and nothing else can land in it, so write it out now in
        // 1 s blocks instead of allocating hours of samples in `mix`.
        let buffered_until = base + mix.len() as u64;
        if chunk.start_sample > buffered_until + WRITER_MAX_LAG_SAMPLES {
            let fill_to = chunk.start_sample - WRITER_MAX_LAG_SAMPLES;
            // Everything already buffered goes first, then silence up to `fill_to`.
            if !write_until(&mut mix, &mut base, fill_to) {
                write_ok = false;
                break;
            }
            reached[0] = reached[0].max(base);
            reached[1] = reached[1].max(base);
        }
        let start = chunk.start_sample.max(base);
        let skip = usize::try_from(start - chunk.start_sample).unwrap_or(usize::MAX);
        let needed = usize::try_from(end.saturating_sub(base)).unwrap_or(0);
        if mix.len() < needed {
            mix.resize(needed, 0.0);
        }
        for (i, v) in chunk.samples.iter().enumerate().skip(skip) {
            let pos = (chunk.start_sample + i as u64 - base) as usize;
            if let Some(slot) = mix.get_mut(pos) {
                *slot += *v;
            }
        }
        reached[idx] = reached[idx].max(end);

        // Safe to write everything both active channels have covered; never let the
        // slower one hold back more than WRITER_MAX_LAG_SAMPLES.
        let fastest = reached[0].max(reached[1]);
        let slowest = match (active[0], active[1]) {
            (true, true) => reached[0].min(reached[1]),
            _ => fastest,
        };
        let upto = slowest.max(fastest.saturating_sub(WRITER_MAX_LAG_SAMPLES));
        if !write_until(&mut mix, &mut base, upto) {
            // Stop writing but keep what is on disk: fall through to close the file.
            write_ok = false;
            break;
        }
    }

    if write_ok {
        let end = reached[0].max(reached[1]);
        write_ok = write_until(&mut mix, &mut base, end);
    }
    drop(write_until);

    if let Err(err) = sink.finish() {
        warn!(error = %err, path = %path.display(), "Error al cerrar el audio de la sesión");
        write_ok = false;
    }
    if let Err(err) = output.finalize() {
        // The staging WAV is kept and linked by `stop()`: not a loss of audio.
        warn!(error = %err, "No se pudo convertir el audio de la sesión a su formato final");
    }
    write_ok
}

/// Swaps the model in place. The old model is unloaded *before* the new one is loaded
/// so two large models never sit in RAM/VRAM at once. If the new one fails to load,
/// the previous one is loaded back so the session can carry on as before.
fn reconfigure_engine(
    engine: &mut Box<dyn SttEngine>,
    loaded: &mut (ModelEngine, PathBuf, bool),
    options: &mut TranscribeOptions,
    cmd: SttReconfigure,
) {
    let result = match cmd.load {
        // Changing only the language needs a loaded model: a null engine would accept
        // it and then transcribe nothing, silently.
        None if engine.engine_id() == "solo-audio" && !loaded.1.as_os_str().is_empty() => {
            Err("no hay ningún modelo cargado: elige un modelo de transcripción".to_string())
        }
        None => Ok(engine.engine_id()),
        Some((kind, path, use_gpu)) => {
            engine.unload_model();
            *engine = Box::new(NullEngine);
            match create_engine_for_model(kind, &path, use_gpu) {
                Ok(new_engine) => {
                    *engine = new_engine;
                    *loaded = (kind, path, use_gpu);
                    options.use_gpu = use_gpu;
                    Ok(engine.engine_id())
                }
                Err(err) => {
                    warn!(error = %err, "No se pudo cargar el nuevo modelo; se recupera el anterior");
                    match create_engine_for_model(loaded.0, &loaded.1, loaded.2) {
                        Ok(previous) => {
                            *engine = previous;
                            Err(err.to_string())
                        }
                        Err(err2) => {
                            // Both failed: no model is loaded. Say so plainly; the audio is
                            // still being recorded and the stretch stays pending.
                            warn!(error = %err2, "Tampoco se pudo recuperar el modelo anterior");
                            Err(format!(
                                "{err}. Tampoco se pudo volver a cargar el modelo anterior ({err2}): no hay ningún modelo cargado. Prueba con otro modelo"
                            ))
                        }
                    }
                }
            }
        }
    };
    if result.is_ok() {
        options.language = cmd.language;
    }
    let _ = cmd.reply.send(result);
}

#[allow(clippy::too_many_arguments)]
fn run_stt_inference_thread(
    job_rx: Receiver<SttJob>,
    control_rx: Receiver<SttReconfigure>,
    mut loaded: (ModelEngine, PathBuf, bool),
    mut engine: Box<dyn SttEngine>,
    diarizer: Option<SherpaDiarizer>,
    mut options: TranscribeOptions,
    sink: EventSink,
    segments: Arc<Mutex<Vec<LiveFinalEvent>>>,
    latency_sum_ms: Arc<AtomicU64>,
    latency_count: Arc<AtomicU64>,
    latest_mic_utt: Arc<AtomicU64>,
    latest_lb_utt: Arc<AtomicU64>,
    backlog_ms: Arc<AtomicU64>,
    transcribe_paused: Arc<AtomicBool>,
    live_preview: Arc<AtomicBool>,
    session_id: Option<String>,
    db: Option<Arc<Mutex<Database>>>,
    labels: SpeakerLabels,
) -> Box<dyn SttEngine> {
    let mut seq = 0_u64;
    let mut queue: VecDeque<SttJob> = VecDeque::new();

    loop {
        // Pull everything already waiting so stale previews can be skipped in bulk.
        if queue.is_empty() {
            crossbeam_channel::select! {
                recv(job_rx) -> msg => match msg {
                    Ok(job) => queue.push_back(job),
                    Err(_) => break,
                },
                recv(control_rx) -> msg => {
                    if let Ok(cmd) = msg {
                        reconfigure_engine(&mut engine, &mut loaded, &mut options, cmd);
                    }
                    continue;
                },
            }
        }
        while let Ok(cmd) = control_rx.try_recv() {
            reconfigure_engine(&mut engine, &mut loaded, &mut options, cmd);
        }
        queue.extend(job_rx.try_iter());
        let Some(job) = queue.pop_front() else {
            continue;
        };

        if job.is_final {
            let dur = job.end_ms.saturating_sub(job.start_ms);
            let mut current = backlog_ms.load(Ordering::Acquire);
            while let Err(actual) = backlog_ms.compare_exchange_weak(
                current,
                current.saturating_sub(dur),
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                current = actual;
            }
            // Finals queued before "stop transcription" are still transcribed: that speech
            // was said while transcription was on. Silence after the stop is recorded as
            // a gap by the segmenter thread.
        } else {
            // Previews already queued are dropped once the live text is turned off.
            if transcribe_paused.load(Ordering::Acquire) || !live_preview.load(Ordering::Acquire) {
                continue;
            }
            let latest_for_channel = match job.channel {
                AudioChannel::Mic => latest_mic_utt.load(Ordering::Acquire),
                AudioChannel::Loopback => latest_lb_utt.load(Ordering::Acquire),
            };
            // A preview is useless if a newer utterance started, or if a newer preview
            // or the final result for the same utterance is already queued.
            let superseded = job.utterance_id < latest_for_channel
                || queue
                    .iter()
                    .any(|j| j.channel == job.channel && j.utterance_id >= job.utterance_id);
            if superseded {
                continue;
            }
        }

        let preview_options;
        let job_options = if job.is_final {
            &options
        } else {
            preview_options = TranscribeOptions { preview: true, ..options.clone() };
            &preview_options
        };
        let transcribed = match engine.transcribe_segment(&job.samples_16k, job.start_ms, job_options)
        {
            Ok(segs) => segs,
            Err(err) => {
                warn!(error = %err, channel = ?job.channel, "Error en inferencia STT en tiempo real");
                // The audio of a failed final is recorded: mark it as pending so it can
                // be transcribed later instead of silently missing from the text.
                if job.is_final {
                    if let (Some(sid), Some(db_arc)) = (session_id.as_deref(), db.as_ref()) {
                        if let Ok(mut guard) = db_arc.lock() {
                            let _ = guard.add_gap(sid, job.start_ms, job.end_ms);
                        }
                    }
                }
                continue;
            }
        };

        if transcribed.is_empty() {
            continue;
        }

        let latency_ms = job.enqueued_at.elapsed().as_millis() as u64;
        let combined_text = transcribed
            .iter()
            .map(|s| s.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        // A preview with more words than the audio could hold is a loop of the model:
        // it is dropped (the final text replaces previews anyway), never shown.
        if !job.is_final && !crate::stt::fits_in_audio(&combined_text, job.end_ms.saturating_sub(job.start_ms)) {
            warn!(words = combined_text.split_whitespace().count(), audio_ms = job.end_ms.saturating_sub(job.start_ms), "Borrador descartado: más texto del que cabe en el audio");
            continue;
        }

        if !job.is_final {
            let speaker_label = labels.base_label(job.channel);
            sink(PipelineEvent::Partial(LivePartialEvent {
                session_id: session_id.clone(),
                utterance_id: job.utterance_id,
                channel: job.channel,
                speaker_label,
                start_ms: job.start_ms,
                end_ms: job.end_ms,
                text: combined_text,
                latency_ms,
            }));
            continue;
        }

        let diarized_spans = if job.channel == AudioChannel::Loopback {
            diarizer
                .as_ref()
                .map(|d| d.diarize(&job.samples_16k))
                .unwrap_or_default()
        } else {
            Vec::new()
        };

        for seg in transcribed {
            let speaker_label = match job.channel {
                AudioChannel::Loopback if !diarized_spans.is_empty() => {
                    let rel_start = seg.start_ms.saturating_sub(job.start_ms);
                    let rel_end = seg.end_ms.saturating_sub(job.start_ms).max(rel_start + 1);
                    resolve_speaker_label(&diarized_spans, rel_start, rel_end, "")
                }
                channel => labels.base_label(channel),
            };

            seq = seq.saturating_add(1);
            let event = LiveFinalEvent {
                session_id: session_id.clone(),
                id: format!("seg-{}-{}", job.utterance_id, seq),
                utterance_id: job.utterance_id,
                channel: job.channel,
                speaker_label,
                start_ms: seg.start_ms,
                end_ms: seg.end_ms,
                text: seg.text,
                latency_ms,
            };

            if let (Some(sid), Some(db_arc)) = (session_id.as_deref(), db.as_ref()) {
                let channel_name = match event.channel {
                    AudioChannel::Mic => "mic",
                    AudioChannel::Loopback => "loopback",
                };
                if let Ok(db_guard) = db_arc.lock() {
                    if let Err(err) = db_guard.insert_segment(
                        sid,
                        &NewSegmentInput {
                            speaker_label: event.speaker_label.clone(),
                            channel: channel_name.to_string(),
                            start_ms: event.start_ms,
                            end_ms: event.end_ms,
                            text: event.text.clone(),
                            confidence: None,
                        },
                    ) {
                        warn!(error = %err, session_id = %sid, "No se pudo guardar segmento en vivo en SQLite");
                    }
                }
            }

            if let Ok(mut guard) = segments.lock() {
                guard.push(event.clone());
            }
            sink(PipelineEvent::Final(event));
        }

        latency_sum_ms.fetch_add(latency_ms, Ordering::AcqRel);
        latency_count.fetch_add(1, Ordering::AcqRel);
    }

    // The engine is handed back, not unloaded: the activity queue can reuse it.
    engine
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::audio::importer::decode_media_to_16k_mono;
    use crate::models::catalog::{find_catalog_entry, SILERO_VAD_MODEL_ID};
    use crate::models::downloader::download_entry_to_dir;

    fn read_wav(path: &Path) -> Vec<i16> {
        hound::WavReader::open(path)
            .expect("open wav")
            .samples::<i16>()
            .map(|s| s.expect("sample"))
            .collect()
    }

    #[test]
    fn wav_writer_keeps_channels_aligned_and_zero_fills_gaps() {
        let dir = std::env::temp_dir().join(format!("transcriptor_wav_{}", uuid::Uuid::new_v4()));
        let path = dir.join("mix.wav");
        let (tx, rx) = crossbeam_channel::unbounded::<WriterChunk>();
        let p = path.clone();
        let out = AudioOutput { path: p, format: crate::audio::codec::AudioFormat::Wav, bitrate_kbps: 0 };
        let handle = std::thread::spawn(move || { run_audio_writer_thread(rx, &out, [true, true]); });

        // Mic speaks at samples 0..1000; loopback is silent (no packets) until 4000..5000.
        tx.send(WriterChunk { channel: AudioChannel::Mic, start_sample: 0, samples: vec![0.25; 1_000] }).expect("send");
        tx.send(WriterChunk { channel: AudioChannel::Loopback, start_sample: 4_000, samples: vec![0.5; 1_000] }).expect("send");
        drop(tx);
        handle.join().expect("writer thread");

        let wav = read_wav(&path);
        assert_eq!(wav.len(), 5_000, "gap must be filled so the WAV spans the full timeline");
        let quarter = (0.25 * f32::from(i16::MAX)).round() as i16;
        let half = (0.5 * f32::from(i16::MAX)).round() as i16;
        assert_eq!(wav[500], quarter);
        assert_eq!(wav[2_000], 0, "silent gap");
        assert_eq!(wav[4_500], half);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn wav_writer_mixes_overlapping_channels() {
        let dir = std::env::temp_dir().join(format!("transcriptor_wav_{}", uuid::Uuid::new_v4()));
        let path = dir.join("mix.wav");
        let (tx, rx) = crossbeam_channel::unbounded::<WriterChunk>();
        let p = path.clone();
        let out = AudioOutput { path: p, format: crate::audio::codec::AudioFormat::Wav, bitrate_kbps: 0 };
        let handle = std::thread::spawn(move || { run_audio_writer_thread(rx, &out, [true, true]); });
        tx.send(WriterChunk { channel: AudioChannel::Mic, start_sample: 0, samples: vec![0.2; 800] }).expect("send");
        tx.send(WriterChunk { channel: AudioChannel::Loopback, start_sample: 0, samples: vec![0.3; 800] }).expect("send");
        drop(tx);
        handle.join().expect("writer thread");
        let wav = read_wav(&path);
        assert_eq!(wav.len(), 800);
        let mixed = (0.5 * f32::from(i16::MAX)).round() as i16;
        assert!((i32::from(wav[400]) - i32::from(mixed)).abs() <= 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn failed_model_swap_keeps_language_and_reports_error() {
        let mut engine: Box<dyn SttEngine> = Box::new(NullEngine);
        let missing = std::env::temp_dir().join("transcriptor_no_such_model.bin");
        let mut loaded = (ModelEngine::WhisperCpp, missing.clone(), false);
        let mut options = TranscribeOptions { language: "es".to_string(), ..TranscribeOptions::default() };
        let (tx, rx) = crossbeam_channel::bounded(1);
        reconfigure_engine(
            &mut engine,
            &mut loaded,
            &mut options,
            SttReconfigure { load: Some((ModelEngine::WhisperCpp, missing, false)), language: "en".to_string(), reply: tx },
        );
        assert!(rx.recv().expect("reply").is_err());
        assert_eq!(options.language, "es", "a failed swap must not change the language");
    }

    #[test]
    fn language_only_change_needs_no_reload() {
        let mut engine: Box<dyn SttEngine> = Box::new(NullEngine);
        let mut loaded = (ModelEngine::WhisperCpp, PathBuf::new(), false);
        let mut options = TranscribeOptions::default();
        let (tx, rx) = crossbeam_channel::bounded(1);
        reconfigure_engine(&mut engine, &mut loaded, &mut options, SttReconfigure { load: None, language: "fr".to_string(), reply: tx });
        assert_eq!(rx.recv().expect("reply"), Ok("solo-audio"));
        assert_eq!(options.language, "fr");
    }

    #[test]
    fn language_change_without_a_loaded_model_is_refused() {
        // A real model was configured (non-empty path) but the engine is the null one:
        // the state after a failed swap whose rollback also failed.
        let mut engine: Box<dyn SttEngine> = Box::new(NullEngine);
        let mut loaded = (ModelEngine::WhisperCpp, PathBuf::from("C:/models/x.bin"), false);
        let mut options = TranscribeOptions::default();
        let (tx, rx) = crossbeam_channel::bounded(1);
        reconfigure_engine(&mut engine, &mut loaded, &mut options, SttReconfigure { load: None, language: "en".to_string(), reply: tx });
        assert!(rx.recv().expect("reply").is_err());
        assert_eq!(options.language, "es");
    }

    /// Records 6 s through the real pipeline (record-only, no STT model), stops it and
    /// checks what matters most: the session is closed, linked to its audio, and the
    /// file holds the whole recording.
    fn record_through_pipeline(format: crate::audio::codec::AudioFormat) -> (String, crate::db::sessions::SessionSummaryRecord) {
        let vad = PathBuf::from(std::env::var("LOCALAPPDATA").expect("LOCALAPPDATA"))
            .join("com.transcriptor.app")
            .join("models")
            .join("silero_vad.onnx");
        assert!(vad.is_file(), "needs the Silero VAD model downloaded by the app");
        let dir = std::env::temp_dir().join(format!("transcriptor_rec_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        let session = db
            .lock()
            .expect("lock")
            .create_session(&crate::db::sessions::CreateSessionInput {
                title: "prueba".into(),
                capture_mode: "micOnly".into(),
                source_app: None,
                stt_model: String::new(),
                stt_engine: "solo-audio".into(),
                language: "es".into(),
                audio_path: None,
                folder_id: None,
            })
            .expect("session");
        let output = AudioOutput::new(&dir, &session.id, format, format.default_bitrate_kbps());
        let config = LiveSessionConfig {
            capture: CaptureConfig { mode: crate::audio::CaptureMode::MicOnly, ..CaptureConfig::default() },
            model_id: String::new(),
            language: "es".into(),
            initial_prompt: None,
            vad: VadConfig::default(),
            enable_diarization: false,
            partial_interval_ms: None,
            session_title: None,
            folder_id: None,
            tag_ids: Vec::new(),
            save_audio: true,
            record_only: true,
            live_preview: false,
        };
        let (tx, rx) = crossbeam_channel::bounded::<ResampledAudioChunk>(PCM_CHANNEL_CAPACITY);
        let sink: EventSink = Arc::new(|_| {});
        let pipeline = spawn_pipeline_threads(
            None,
            Some(tx.clone()),
            rx,
            config,
            ModelEngine::WhisperCpp,
            PathBuf::new(),
            vad,
            None,
            false,
            sink,
            None,
            Some(session.id.clone()),
            Some(Arc::clone(&db)),
            Some(output), None,
        )
        .expect("pipeline");
        let manager = LivePipelineManager::new();
        *manager.active.lock().expect("lock") = Some(pipeline);
        let tone: Vec<f32> = (0..16_000 * 6).map(|i| 0.3 * (i as f32 * 0.05).sin()).collect();
        for (i, chunk) in tone.chunks(1_600).enumerate() {
            tx.send(ResampledAudioChunk {
                channel: AudioChannel::Mic,
                samples_16k: chunk.to_vec(),
                timestamp_ms: (i as u64 + 1) * 100,
            })
            .expect("send");
        }
        drop(tx);
        let summary = manager.stop().expect("stop");
        let path = summary.audio_path.expect("the recording must be linked");
        let rec = db.lock().expect("lock").get_session_summary(&session.id).expect("summary");
        (path, rec)
    }

    #[test]
    #[ignore = "needs the Silero VAD model downloaded by the app"]
    fn recording_is_linked_and_complete_for_every_format() {
        use crate::audio::codec::{audio_duration_ms, AudioFormat};
        for format in [AudioFormat::Opus, AudioFormat::Mp3, AudioFormat::Flac, AudioFormat::Wav] {
            let (path, rec) = record_through_pipeline(format);
            assert!(rec.ended_at.is_some(), "{format:?}: session must be closed");
            assert_eq!(rec.audio_path.as_deref(), Some(path.as_str()), "{format:?}: audio must be linked");
            assert_eq!(AudioFormat::from_path(Path::new(&path)), Some(format), "{format:?}: final format");
            let ms = audio_duration_ms(Path::new(&path)).unwrap_or(0);
            assert!((5_700..=6_300).contains(&ms), "{format:?}: expected ~6 s of audio, got {ms} ms");
            if let Some(dir) = Path::new(&path).parent() {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    }

    /// The scenario the user fears most: the app dies in the middle of a recording.
    /// The writer thread never gets to close the file, nobody calls `stop()`; on the
    /// next start the session must be closed and its audio found and playable.
    #[test]
    #[ignore = "needs the Silero VAD model downloaded by the app"]
    fn killed_recording_is_recovered_on_next_start() {
        use crate::audio::codec::{audio_duration_ms, AudioFormat};
        for format in [AudioFormat::Opus, AudioFormat::Mp3, AudioFormat::Wav] {
            let vad = PathBuf::from(std::env::var("LOCALAPPDATA").expect("LOCALAPPDATA"))
                .join("com.transcriptor.app").join("models").join("silero_vad.onnx");
            assert!(vad.is_file(), "needs the Silero VAD model");
            let dir = std::env::temp_dir().join(format!("transcriptor_kill_{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).expect("dir");
            let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
            let session = db.lock().expect("lock").create_session(&crate::db::sessions::CreateSessionInput {
                title: "se corta".into(), capture_mode: "micOnly".into(), source_app: None, stt_model: String::new(),
                stt_engine: "solo-audio".into(), language: "es".into(), audio_path: None, folder_id: None,
            }).expect("session");
            let output = AudioOutput::new(&dir, &session.id, format, format.default_bitrate_kbps());
            let config = LiveSessionConfig {
                capture: CaptureConfig { mode: crate::audio::CaptureMode::MicOnly, ..CaptureConfig::default() },
                model_id: String::new(), language: "es".into(), initial_prompt: None, vad: VadConfig::default(),
                enable_diarization: false, partial_interval_ms: None, session_title: None, folder_id: None, tag_ids: Vec::new(),
                save_audio: true, record_only: true, live_preview: false,
            };
            let (tx, rx) = crossbeam_channel::bounded::<ResampledAudioChunk>(PCM_CHANNEL_CAPACITY);
            let pipeline = spawn_pipeline_threads(
                None, Some(tx.clone()), rx, config, ModelEngine::WhisperCpp, PathBuf::new(), vad, None, false,
                Arc::new(|_| {}), None, Some(session.id.clone()), Some(Arc::clone(&db)), Some(output), None,
            ).expect("pipeline");
            // 25 s of audio: past the 10 s checkpoints, so a crash leaves a flushed file.
            let tone: Vec<f32> = (0..16_000 * 25).map(|i| 0.3 * (i as f32 * 0.05).sin()).collect();
            for (i, chunk) in tone.chunks(1_600).enumerate() {
                tx.send(ResampledAudioChunk { channel: AudioChannel::Mic, samples_16k: chunk.to_vec(), timestamp_ms: (i as u64 + 1) * 100 }).expect("send");
            }
            // Wait until the writer has flushed its checkpoints, then "kill the app":
            // never call stop(), never join the threads, just leak the pipeline.
            std::thread::sleep(Duration::from_millis(1500));
            std::mem::forget(pipeline);

            // --- next start of the app ---
            assert!(db.lock().expect("lock").get_session_summary(&session.id).expect("s").ended_at.is_none());
            crate::recover_stuck_sessions(&db.lock().expect("lock"), &dir);
            let rec = db.lock().expect("lock").get_session_summary(&session.id).expect("summary");
            assert!(rec.ended_at.is_some(), "{format:?}: the stuck session must be closed");
            let path = rec.audio_path.clone().unwrap_or_else(|| panic!("{format:?}: the audio must be linked"));
            let ms = audio_duration_ms(Path::new(&path)).unwrap_or(0);
            assert!(ms >= 15_000, "{format:?}: expected most of the 25 s to survive the crash, got {ms} ms");
            println!("{format:?}: recuperados {ms} ms de 25000 tras el cierre forzado");
        }
    }

    /// Quitting while a stop() is still closing the recording must wait for it.
    #[test]
    fn wait_for_drains_waits_for_a_stop_in_progress() {
        let manager = Arc::new(LivePipelineManager::new());
        let held = manager.stop_lock.lock().expect("lock"); // a stop() is "in progress"
        let m2 = Arc::clone(&manager);
        let done = Arc::new(AtomicBool::new(false));
        let d2 = Arc::clone(&done);
        let waiter = std::thread::spawn(move || {
            m2.wait_for_drains();
            d2.store(true, Ordering::Release);
        });
        std::thread::sleep(Duration::from_millis(300));
        assert!(!done.load(Ordering::Acquire), "exit must wait while stop() is still working");
        drop(held);
        waiter.join().expect("waiter");
        assert!(done.load(Ordering::Acquire));
    }

    /// stop() followed by start()-style stop() again, and wait_for_drains in between,
    /// must never deadlock (lock order is start_lock -> stop_lock, never reversed).
    #[test]
    fn stop_start_and_exit_locks_do_not_deadlock() {
        let manager = Arc::new(LivePipelineManager::new());
        let handles: Vec<_> = (0..4)
            .map(|i| {
                let m = Arc::clone(&manager);
                std::thread::spawn(move || {
                    for _ in 0..50 {
                        let _ = m.stop();
                        if i % 2 == 0 {
                            m.wait_for_drains();
                        }
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().expect("no deadlock, no panic");
        }
    }

    #[test]
    fn writer_reports_failure_instead_of_failing_silently() {
        // A regular file where the audio folder should be: nothing can be created in it.
        let blocker = std::env::temp_dir().join(format!("transcriptor_blocker_{}", uuid::Uuid::new_v4()));
        std::fs::write(&blocker, b"x").expect("blocker");
        let bad = blocker.join("a.wav");
        let out = AudioOutput { path: bad, format: crate::audio::codec::AudioFormat::Wav, bitrate_kbps: 0 };
        let (tx, rx) = crossbeam_channel::unbounded::<WriterChunk>();
        tx.send(WriterChunk { channel: AudioChannel::Mic, start_sample: 0, samples: vec![0.1; 1600] }).expect("send");
        drop(tx);
        assert!(!run_audio_writer_thread(rx, &out, [true, false]), "a file that cannot be created must be reported");
        let _ = std::fs::remove_file(blocker);
    }

    /// A 3 h hole (a suspended PC) must not be held in memory: the writer flushes it as
    /// silence in blocks. Peak memory is read from Windows to prove it.
    #[test]
    fn writer_keeps_memory_flat_across_a_three_hour_gap() {
        use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
        use windows::Win32::System::Threading::GetCurrentProcess;
        let peak_mb = || {
            let mut c = PROCESS_MEMORY_COUNTERS::default();
            // SAFETY: valid pseudo-handle and a correctly sized, writable struct.
            unsafe {
                let _ = GetProcessMemoryInfo(GetCurrentProcess(), &mut c, std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32);
            }
            c.PeakWorkingSetSize / (1024 * 1024)
        };
        let dir = std::env::temp_dir().join(format!("transcriptor_gap3h_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("g.wav");
        let out = AudioOutput { path: path.clone(), format: crate::audio::codec::AudioFormat::Wav, bitrate_kbps: 0 };
        let (tx, rx) = crossbeam_channel::unbounded::<WriterChunk>();
        tx.send(WriterChunk { channel: AudioChannel::Mic, start_sample: 0, samples: vec![0.2; 1600] }).expect("send");
        let later = 16_000 * 3 * 3600;
        tx.send(WriterChunk { channel: AudioChannel::Mic, start_sample: later, samples: vec![0.2; 1600] }).expect("send");
        drop(tx);
        let before = peak_mb();
        assert!(run_audio_writer_thread(rx, &out, [true, false]));
        let growth = peak_mb().saturating_sub(before);
        // The file is ~330 MB of silence on disk; memory must stay far below that.
        assert!(growth < 100, "peak memory grew by {growth} MB writing a 3 h gap");
        let n = hound::WavReader::open(&path).expect("wav").duration() as u64;
        assert_eq!(n, later + 1600);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn writer_fills_a_long_gap_in_small_steps() {
        let dir = std::env::temp_dir().join(format!("transcriptor_gap_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("g.wav");
        let out = AudioOutput { path: path.clone(), format: crate::audio::codec::AudioFormat::Wav, bitrate_kbps: 0 };
        let (tx, rx) = crossbeam_channel::unbounded::<WriterChunk>();
        tx.send(WriterChunk { channel: AudioChannel::Mic, start_sample: 0, samples: vec![0.2; 1600] }).expect("send");
        // 10 minutes later (a suspended PC): the hole must become silence, not a crash.
        let later = 16_000 * 600;
        tx.send(WriterChunk { channel: AudioChannel::Mic, start_sample: later, samples: vec![0.2; 1600] }).expect("send");
        drop(tx);
        assert!(run_audio_writer_thread(rx, &out, [true, false]));
        let n = hound::WavReader::open(&path).expect("wav").duration() as u64;
        assert_eq!(n, later + 1600);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn pause_clock_excludes_paused_time() {
        let mut clock = PauseClock::default();
        clock.set_paused(true);
        std::thread::sleep(Duration::from_millis(40));
        clock.set_paused(false);
        assert!(clock.paused_total() >= Duration::from_millis(40));
        let before = clock.paused_total();
        std::thread::sleep(Duration::from_millis(10));
        assert_eq!(clock.paused_total(), before, "no growth while running");
    }

    #[test]
    fn live_pipeline_separates_mic_and_loopback_with_low_latency() {
        let (finals, partials) = run_live_fixture(true);
        assert!(partials > 0, "with the live text on, provisional text is produced");
        check_live_finals(&finals);
    }

    /// Without the live text the model works only on finished phrases: no provisional
    /// text at all, and the saved text is the same.
    #[test]
    fn without_live_text_no_preview_is_computed_and_the_text_is_the_same() {
        let t0 = Instant::now();
        let (with_preview, with_partials) = run_live_fixture(true);
        let t_with = t0.elapsed();
        let t1 = Instant::now();
        let (without, partials) = run_live_fixture(false);
        let t_without = t1.elapsed();
        println!(
            "con texto en vivo: {} borradores, {} finales, {:?}; sin él: {} borradores, {} finales, {:?}",
            with_partials,
            with_preview.len(),
            t_with,
            partials,
            without.len(),
            t_without
        );
        assert_eq!(partials, 0, "no provisional text may be computed");
        check_live_finals(&without);
        let words = |v: &[LiveFinalEvent]| v.iter().map(|f| f.text.split_whitespace().count()).sum::<usize>();
        let (a, b) = (words(&with_preview), words(&without));
        assert!(b * 10 >= a * 8 && a * 10 >= b * 8, "the final text must not change: {a} vs {b} words");
    }

    fn check_live_finals(finals: &[LiveFinalEvent]) {
        let has_yo = finals.iter().any(|f| f.channel == AudioChannel::Mic && f.speaker_label == "Yo");
        let has_other = finals.iter().any(|f| f.channel == AudioChannel::Loopback && f.speaker_label.is_empty());
        assert!(has_yo, "expected final segment labeled 'Yo': {finals:?}");
        assert!(has_other, "expected an unlabelled loopback segment: {finals:?}");
        for f in finals {
            assert!(f.latency_ms < 2_000, "inference latency exceeded 2000 ms budget: {} ms for '{}'", f.latency_ms, f.text);
        }
    }

    /// Feeds the Spanish fixture through a live pipeline; returns the finals and the
    /// number of provisional texts produced.
    fn run_live_fixture(live_preview: bool) -> (Vec<LiveFinalEvent>, usize) {
        let fixture_wav = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join("spanish_test.wav");
        assert!(fixture_wav.is_file());

        let (samples_16k, _) = decode_media_to_16k_mono(&fixture_wav).expect("decode spanish wav");

        let models_dir = std::env::var_os("LOCALAPPDATA")
            .map(|p| PathBuf::from(p).join("com.transcriptor.app").join("models"))
            .unwrap_or_else(|| std::env::temp_dir().join("transcriptor_test_models"));
        let registry_path = models_dir
            .parent()
            .unwrap_or(&models_dir)
            .join("models_registry.json");

        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let vad_entry = find_catalog_entry(SILERO_VAD_MODEL_ID).expect("vad entry");
        let tiny_entry = find_catalog_entry("whisper-tiny").expect("tiny entry");

        let vad_path = rt
            .block_on(download_entry_to_dir(
                &vad_entry,
                &models_dir,
                &registry_path,
                None,
                None,
            ))
            .expect("vad downloaded");
        let tiny_path = rt
            .block_on(download_entry_to_dir(
                &tiny_entry,
                &models_dir,
                &registry_path,
                None,
                None,
            ))
            .expect("tiny downloaded");

        let (pcm_tx, pcm_rx) = crossbeam_channel::bounded::<ResampledAudioChunk>(PCM_CHANNEL_CAPACITY);
        let events: Arc<Mutex<Vec<PipelineEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let events_sink = Arc::clone(&events);
        let sink: EventSink = Arc::new(move |ev| {
            if let Ok(mut g) = events_sink.lock() {
                g.push(ev);
            }
        });

        let config = LiveSessionConfig {
            capture: CaptureConfig::default(),
            model_id: "whisper-tiny".to_string(),
            language: "es".to_string(),
            initial_prompt: Some("Transcripción en español sin servidores externos.".to_string()),
            vad: VadConfig::default(),
            enable_diarization: false,
            partial_interval_ms: Some(450),
            session_title: None,
            folder_id: None,
            tag_ids: Vec::new(),
            save_audio: false,
            record_only: false,
            live_preview,
        };

        let mut pipeline = spawn_pipeline_threads(
            None,
            Some(pcm_tx.clone()),
            pcm_rx,
            config,
            ModelEngine::WhisperCpp,
            tiny_path,
            vad_path,
            None,
            false,
            sink,
            None,
            None,
            None,
            None, None,
        )
        .expect("spawn live pipeline");

        // Feed first sentence on Mic ("Yo") and second half on Loopback ("Interlocutores")
        // in 100 ms (1600-sample) chunks.
        let split_point = samples_16k.len() / 2;
        let mic_slice = &samples_16k[..split_point];
        let lb_slice = &samples_16k[split_point..];

        let mut ts = 0_u64;
        for chunk in mic_slice.chunks(1_600) {
            pcm_tx
                .send(ResampledAudioChunk {
                    channel: AudioChannel::Mic,
                    samples_16k: chunk.to_vec(),
                    timestamp_ms: ts,
                })
                .expect("send mic chunk");
            ts += 100;
            std::thread::sleep(Duration::from_millis(20));
        }

        for chunk in lb_slice.chunks(1_600) {
            pcm_tx
                .send(ResampledAudioChunk {
                    channel: AudioChannel::Loopback,
                    samples_16k: chunk.to_vec(),
                    timestamp_ms: ts,
                })
                .expect("send loopback chunk");
            ts += 100;
            std::thread::sleep(Duration::from_millis(20));
        }

        // Append brief silence so VAD closes final segments cleanly, then close channel.
        for channel in [AudioChannel::Mic, AudioChannel::Loopback] {
            pcm_tx
                .send(ResampledAudioChunk {
                    channel,
                    samples_16k: vec![0.0_f32; 9_600],
                    timestamp_ms: ts,
                })
                .expect("send trailing silence");
        }
        drop(pcm_tx);
        drop(pipeline.pcm_tx.take());
        pipeline.stop.store(true, Ordering::Release);
        if let Some(h) = pipeline.vad_handle.take() {
            let _ = h.join();
        }
        if let Some(h) = pipeline.stt_handle.take() {
            let _ = h.join();
        }

        let captured = events.lock().expect("lock events").clone();
        let finals: Vec<LiveFinalEvent> = captured
            .iter()
            .filter_map(|e| match e {
                PipelineEvent::Final(f) => Some(f.clone()),
                _ => None,
            })
            .collect();

        let partials = captured.iter().filter(|e| matches!(e, PipelineEvent::Partial(_))).count();
        (finals, partials)
    }
}

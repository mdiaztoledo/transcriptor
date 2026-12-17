//! Long jobs (importing audio, transcribing it again) with real progress.
//!
//! A job reports the phase it is in and how much of the audio is done. Time left is
//! never a guess from a fixed number: it comes from the speed measured *during* the
//! job, and, before the job starts, from the speed this model had in earlier jobs on
//! this PC (remembered in `speeds.json`). Nothing here touches the database.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

use crate::error::AppError;

/// What a job is doing right now.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum JobPhase {
    /// Waiting for the models and the file.
    Preparing,
    /// Decoding and converting the audio file.
    ReadingAudio,
    /// Finding the speech and who speaks.
    Analysing,
    Transcribing,
    /// Writing the audio and the session.
    Saving,
    Done,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum JobKind {
    Import,
    Retranscribe,
    /// Transcribing the stretches left without text.
    Gaps,
    /// Comparing transcripts with the AI.
    Review,
}

/// Snapshot sent to the UI on every change (`job:progress`).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobProgress {
    pub job_id: String,
    pub kind: JobKind,
    /// File name or session title, for display.
    pub label: String,
    pub phase: JobPhase,
    /// 0.0 to 1.0 across the whole job (phases are weighted by how long they take).
    pub fraction: f32,
    pub audio_ms: u64,
    pub elapsed_ms: u64,
    /// Estimated time left, `None` until there is enough to estimate it from.
    pub remaining_ms: Option<u64>,
    /// Speed so far, in seconds of audio per second of work (≥ 1 is faster than real time).
    pub speed_x: Option<f32>,
    pub message: String,
    /// Set once finished: the session created or updated.
    pub session_id: Option<String>,
}

/// Cooperative cancellation shared with the worker.
#[derive(Debug, Clone, Default)]
pub struct CancelFlag(Arc<AtomicBool>);

impl CancelFlag {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
    /// `Err` when the user cancelled, so workers can bail out with `?`.
    pub fn check(&self) -> Result<(), AppError> {
        if self.is_cancelled() {
            Err(AppError::Stt("Cancelado.".to_string()))
        } else {
            Ok(())
        }
    }
}

/// Weight of each phase in the overall bar. Decoding and analysis are quick next to the
/// transcription, which is why the bar must not give them half of the way.
const W_READ: f32 = 0.04;
const W_ANALYSE: f32 = 0.08;
const W_TRANSCRIBE: f32 = 0.84;
// The rest (0.04) is saving.

/// Speeds seen on this PC, by model: seconds of audio per second of transcription.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct SpeedBook {
    #[serde(default)]
    speeds: HashMap<String, f32>,
}

impl SpeedBook {
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn get(&self, key: &str) -> Option<f32> {
        self.speeds.get(key).copied().filter(|s| s.is_finite() && *s > 0.0)
    }

    /// Blends a new measurement with the old one, so one odd job (a busy PC) does not
    /// rewrite the estimate.
    pub fn record(&mut self, key: &str, measured: f32) {
        if !measured.is_finite() || measured <= 0.0 {
            return;
        }
        let next = match self.get(key) {
            Some(old) => old * 0.6 + measured * 0.4,
            None => measured,
        };
        self.speeds.insert(key.to_string(), next);
    }

    pub fn save(&self, path: &Path) {
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, json);
        }
    }
}

/// Key under which a speed is remembered: the engine and model, plus whether the GPU is used.
pub fn speed_key(model_id: &str, engine: &str, gpu: bool) -> String {
    format!("{model_id}|{engine}|{}", if gpu { "gpu" } else { "cpu" })
}

/// Rough time to transcribe `audio_ms` of audio with no history: pessimistic on purpose,
/// because finishing early is a nicer surprise than running late.
pub fn default_speed(gpu: bool) -> f32 {
    if gpu {
        8.0
    } else {
        1.5
    }
}

/// Seconds-of-audio per second of work → milliseconds needed for `audio_ms`.
pub fn estimate_ms(audio_ms: u64, speed_x: f32) -> u64 {
    if speed_x <= 0.0 || !speed_x.is_finite() {
        return 0;
    }
    (audio_ms as f64 / f64::from(speed_x)) as u64
}

/// Tracks one job and emits its progress.
pub struct JobTracker {
    app: Option<AppHandle>,
    job_id: String,
    kind: JobKind,
    label: String,
    audio_ms: u64,
    started: Instant,
    /// When the transcription phase started, to measure its real speed.
    transcribe_started: Option<Instant>,
    /// Speed expected before measuring anything (from the speed book).
    prior_speed: Option<f32>,
    last: Mutex<JobProgress>,
    pub cancel: CancelFlag,
    /// Tests only: sees every fraction reported, in order.
    #[cfg(test)]
    observer: Option<Box<dyn Fn(f32) + Send + Sync>>,
}

impl JobTracker {
    pub fn new(
        app: Option<AppHandle>,
        job_id: String,
        kind: JobKind,
        label: String,
        prior_speed: Option<f32>,
        cancel: CancelFlag,
    ) -> Self {
        let first = JobProgress {
            job_id: job_id.clone(),
            kind,
            label: label.clone(),
            phase: JobPhase::Preparing,
            fraction: 0.0,
            audio_ms: 0,
            elapsed_ms: 0,
            remaining_ms: None,
            speed_x: None,
            message: "Preparando…".to_string(),
            session_id: None,
        };
        Self {
            app,
            job_id,
            kind,
            label,
            audio_ms: 0,
            started: Instant::now(),
            transcribe_started: None,
            prior_speed,
            last: Mutex::new(first),
            cancel,
            #[cfg(test)]
            observer: None,
        }
    }

    fn elapsed_ms(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    #[cfg(test)]
    pub fn set_observer(&mut self, f: Box<dyn Fn(f32) + Send + Sync>) {
        self.observer = Some(f);
    }

    fn publish(&self, mut p: JobProgress) {
        #[cfg(test)]
        if let Some(f) = &self.observer {
            f(p.fraction);
        }
        p.elapsed_ms = self.elapsed_ms();
        if let Ok(mut last) = self.last.lock() {
            *last = p.clone();
        }
        if let Some(app) = &self.app {
            let _ = app.emit("job:progress", p);
        }
    }

    fn base(&self, phase: JobPhase, fraction: f32, message: &str) -> JobProgress {
        JobProgress {
            job_id: self.job_id.clone(),
            kind: self.kind,
            label: self.label.clone(),
            phase,
            fraction: fraction.clamp(0.0, 1.0),
            audio_ms: self.audio_ms,
            elapsed_ms: 0,
            remaining_ms: None,
            speed_x: None,
            message: message.to_string(),
            session_id: None,
        }
    }

    pub fn reading_audio(&self) {
        self.publish(self.base(JobPhase::ReadingAudio, 0.0, "Leyendo el audio…"));
    }

    /// Audio length is known once decoded: from here a forecast can be given.
    pub fn audio_known(&mut self, audio_ms: u64) {
        self.audio_ms = audio_ms;
        let mut p = self.base(JobPhase::Analysing, W_READ, "Buscando dónde se habla…");
        p.remaining_ms = self.prior_speed.map(|s| estimate_ms(audio_ms, s) + estimate_ms(audio_ms, 40.0));
        self.publish(p);
    }

    pub fn analysing(&self) {
        self.analysing_at(0.0);
    }

    /// Analysis `share` done (0 to 1): the bar moves inside the analysis part, instead of
    /// standing still for the minutes a long audio takes to be scanned.
    pub fn analysing_at(&self, share: f32) {
        let share = share.clamp(0.0, 1.0);
        let mut p = self.base(JobPhase::Analysing, W_READ + W_ANALYSE * share, "Buscando dónde se habla…");
        p.remaining_ms = self.prior_speed.map(|s| estimate_ms(self.audio_ms, s));
        self.publish(p);
    }

    /// `speech_ms`: total speech to transcribe (silence is skipped, so it is what counts).
    pub fn transcription_starts(&mut self) {
        self.transcribe_started = Some(Instant::now());
    }

    /// Reports `done_ms` of `total_ms` of speech transcribed.
    pub fn transcribing(&self, done_ms: u64, total_ms: u64) {
        let ratio = if total_ms == 0 { 1.0 } else { (done_ms as f32 / total_ms as f32).clamp(0.0, 1.0) };
        let fraction = W_READ + W_ANALYSE + W_TRANSCRIBE * ratio;
        let mut p = self.base(JobPhase::Transcribing, fraction, "Transcribiendo…");
        if let Some(t0) = self.transcribe_started {
            let secs = t0.elapsed().as_secs_f32();
            // Needs a few seconds of real work before the measured speed is trusted.
            if done_ms > 0 && secs >= 3.0 {
                let measured = (done_ms as f32 / 1_000.0) / secs;
                p.speed_x = Some(measured);
                p.remaining_ms = Some(estimate_ms(total_ms.saturating_sub(done_ms), measured));
            } else if let Some(prior) = self.prior_speed {
                p.remaining_ms = Some(estimate_ms(total_ms.saturating_sub(done_ms), prior));
            }
        }
        self.publish(p);
    }

    /// Speed measured over the whole transcription, to remember for next time.
    pub fn measured_speed(&self, speech_ms: u64) -> Option<f32> {
        let secs = self.transcribe_started?.elapsed().as_secs_f32();
        (secs >= 2.0 && speech_ms > 0).then(|| (speech_ms as f32 / 1_000.0) / secs)
    }

    /// A step-based job (AI review, say): `done` of `total` steps, with its own message.
    /// Time left comes from the average time per step so far.
    pub fn step(&self, done: usize, total: usize, message: &str) {
        let total = total.max(1);
        let ratio = (done as f32 / total as f32).clamp(0.0, 1.0);
        let mut p = self.base(JobPhase::Analysing, 0.05 + 0.9 * ratio, message);
        let elapsed = self.elapsed_ms();
        if done > 0 && elapsed >= 2_000 {
            p.remaining_ms = Some(elapsed / done as u64 * (total - done.min(total)) as u64);
        } else {
            p.remaining_ms = self.prior_speed.map(|per_step_s| (per_step_s * 1000.0) as u64 * total as u64);
        }
        self.publish(p);
    }

    pub fn saving(&self) {
        self.publish(self.base(JobPhase::Saving, 0.97, "Guardando…"));
    }

    pub fn finished(&self, session_id: Option<String>, message: &str) {
        let mut p = self.base(JobPhase::Done, 1.0, message);
        p.session_id = session_id;
        p.remaining_ms = Some(0);
        self.publish(p);
    }

    pub fn failed(&self, message: &str) {
        let phase = if self.cancel.is_cancelled() { JobPhase::Cancelled } else { JobPhase::Failed };
        let msg = if phase == JobPhase::Cancelled { "Cancelado." } else { message };
        self.publish(self.base(phase, 0.0, msg));
    }

    pub fn snapshot(&self) -> Option<JobProgress> {
        self.last.lock().ok().map(|g| g.clone())
    }
}

/// Jobs in flight, so the UI can cancel them and ask for their state after a reload.
#[derive(Default)]
pub struct JobRegistry {
    jobs: Mutex<HashMap<String, (CancelFlag, Option<JobProgress>)>>,
}

impl JobRegistry {
    pub fn register(&self, job_id: &str) -> CancelFlag {
        let flag = CancelFlag::default();
        if let Ok(mut g) = self.jobs.lock() {
            g.insert(job_id.to_string(), (flag.clone(), None));
        }
        flag
    }

    /// The cancel flag of a job (registered before the job starts), creating it if it is
    /// not there yet. Used by the activity queue, so a cancel during setup is honoured.
    pub fn flag_of(&self, job_id: &str) -> CancelFlag {
        if let Ok(mut g) = self.jobs.lock() {
            if let Some((f, _)) = g.get(job_id) {
                return f.clone();
            }
            let flag = CancelFlag::default();
            g.insert(job_id.to_string(), (flag.clone(), None));
            return flag;
        }
        CancelFlag::default()
    }

    pub fn cancel(&self, job_id: &str) -> bool {
        self.jobs
            .lock()
            .ok()
            .and_then(|g| g.get(job_id).map(|(f, _)| f.cancel()))
            .is_some()
    }

    pub fn remove(&self, job_id: &str) {
        if let Ok(mut g) = self.jobs.lock() {
            g.remove(job_id);
        }
    }

    pub fn active_count(&self) -> usize {
        self.jobs.lock().map(|g| g.len()).unwrap_or(0)
    }
}

pub fn speeds_path(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join("speeds.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimate_is_audio_over_speed() {
        assert_eq!(estimate_ms(60_000, 2.0), 30_000);
        assert_eq!(estimate_ms(60_000, 0.0), 0);
        assert_eq!(estimate_ms(60_000, f32::NAN), 0);
    }

    #[test]
    fn speed_book_blends_measurements_and_ignores_garbage() {
        let mut b = SpeedBook::default();
        b.record("m|whisper|gpu", 10.0);
        assert_eq!(b.get("m|whisper|gpu"), Some(10.0));
        b.record("m|whisper|gpu", 20.0);
        let blended = b.get("m|whisper|gpu").expect("speed");
        assert!((blended - 14.0).abs() < 0.01, "0.6*10 + 0.4*20 = 14, got {blended}");
        b.record("m|whisper|gpu", -3.0);
        b.record("m|whisper|gpu", f32::INFINITY);
        assert!((b.get("m|whisper|gpu").expect("speed") - 14.0).abs() < 0.01, "garbage must not change it");
        assert_eq!(b.get("otro"), None);
    }

    #[test]
    fn speed_book_round_trips_through_disk() {
        let dir = std::env::temp_dir().join(format!("transcriptor_speeds_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let path = speeds_path(&dir);
        let mut b = SpeedBook::default();
        b.record(&speed_key("whisper-small", "whisper.cpp", false), 2.5);
        b.save(&path);
        let again = SpeedBook::load(&path);
        assert_eq!(again.get(&speed_key("whisper-small", "whisper.cpp", false)), Some(2.5));
        assert_eq!(SpeedBook::load(&dir.join("missing.json")).get("x"), None, "a missing file is just empty");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn progress_never_goes_backwards_across_phases() {
        // Weights add up to the whole bar, and each phase starts where the last ended.
        assert!((W_READ + W_ANALYSE + W_TRANSCRIBE + 0.04 - 1.0).abs() < 1e-6);
        let t = JobTracker::new(None, "j".into(), JobKind::Import, "a.mp3".into(), None, CancelFlag::default());
        let mut last = 0.0_f32;
        let mut push = |p: JobProgress| {
            assert!(p.fraction >= last, "fraction went back from {last} to {}", p.fraction);
            last = p.fraction;
        };
        push(t.base(JobPhase::ReadingAudio, 0.0, ""));
        push(t.base(JobPhase::Analysing, W_READ, ""));
        for d in [0, 25, 50, 75, 100] {
            let ratio = d as f32 / 100.0;
            push(t.base(JobPhase::Transcribing, W_READ + W_ANALYSE + W_TRANSCRIBE * ratio, ""));
        }
        push(t.base(JobPhase::Saving, 0.97, ""));
        push(t.base(JobPhase::Done, 1.0, ""));
    }

    #[test]
    fn remaining_time_uses_the_prior_before_measuring_and_the_measurement_after() {
        let mut t = JobTracker::new(None, "j".into(), JobKind::Import, "a.mp3".into(), Some(2.0), CancelFlag::default());
        t.audio_known(600_000); // 10 min of audio
        t.transcription_starts();
        t.transcribing(0, 600_000);
        let p = t.snapshot().expect("snapshot");
        assert_eq!(p.phase, JobPhase::Transcribing);
        assert_eq!(p.remaining_ms, Some(300_000), "10 min at the remembered 2x = 5 min");
        assert!(p.speed_x.is_none(), "nothing is measured yet");
    }

    #[test]
    fn cancel_flag_stops_workers() {
        let reg = JobRegistry::default();
        let flag = reg.register("a");
        assert!(flag.check().is_ok());
        assert!(reg.cancel("a"));
        assert!(flag.check().is_err());
        assert!(!reg.cancel("unknown"));
        reg.remove("a");
        assert_eq!(reg.active_count(), 0);
    }
}

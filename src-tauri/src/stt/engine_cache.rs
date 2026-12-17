//! The transcription model loaded in memory, shared by the job queue and the live
//! recording.
//!
//! Loading a large model takes seconds and gigabytes of (video) memory. When the
//! recording starts with the same model the queue was using, it takes that copy
//! instead of loading another one; when the recording ends, the queue takes it back.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::error::AppError;
use crate::models::ModelEngine;
use crate::stt::{create_engine_for_model, SttEngine};

/// Stands in for an engine that was handed over or unloaded while a job is paused.
pub struct UnloadedEngine;

impl SttEngine for UnloadedEngine {
    fn engine_id(&self) -> &'static str {
        "unloaded"
    }
    fn is_loaded(&self) -> bool {
        false
    }
    fn loaded_model_path(&self) -> Option<&Path> {
        None
    }
    fn load_model(&mut self, _: &Path, _: bool) -> Result<(), AppError> {
        Ok(())
    }
    fn unload_model(&mut self) {}
    fn transcribe_segment(
        &mut self,
        _: &[f32],
        _: u64,
        _: &crate::stt::TranscribeOptions,
    ) -> Result<Vec<crate::stt::TranscriptSegment>, AppError> {
        Err(AppError::Stt("El modelo está descargado de la memoria (la tarea está en pausa).".to_string()))
    }
}

/// What a loaded engine is: model file, engine kind and CPU/GPU.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineKey {
    pub engine: ModelEngine,
    pub path: PathBuf,
    pub use_gpu: bool,
}

impl EngineKey {
    pub fn new(engine: ModelEngine, path: &Path, use_gpu: bool) -> Self {
        Self { engine, path: path.to_path_buf(), use_gpu }
    }
}

/// An idle model is released after this long unused, so it does not hold (video)
/// memory for ever after a single import.
pub const IDLE_RELEASE: Duration = Duration::from_secs(5 * 60);

/// A real transcription engine with its model in memory.
fn is_usable(e: &dyn SttEngine) -> bool {
    e.is_loaded() && e.engine_id() != "solo-audio" && e.engine_id() != "unloaded"
}

/// An idle engine with its key and when it became idle.
type IdleEngine = (EngineKey, Box<dyn SttEngine>, Instant);

/// At most one idle engine, waiting to be reused.
#[derive(Default)]
pub struct EngineCache {
    idle: Mutex<Option<IdleEngine>>,
}

impl EngineCache {
    /// The idle engine if it is `key`; otherwise a new one (the idle one, being of
    /// another model, is unloaded first so two models never sit in memory at once).
    pub fn take_or_load(&self, key: &EngineKey) -> Result<Box<dyn SttEngine>, AppError> {
        if let Some(engine) = self.take(key) {
            return Ok(engine);
        }
        self.clear();
        create_engine_for_model(key.engine, &key.path, key.use_gpu)
    }

    /// The idle engine only if it is exactly `key` and really holds that model.
    pub fn take(&self, key: &EngineKey) -> Option<Box<dyn SttEngine>> {
        let mut g = self.idle.lock().ok()?;
        match g.as_ref() {
            Some((k, e, _)) if k == key && is_usable(e.as_ref()) => g.take().map(|(_, e, _)| e),
            _ => None,
        }
    }

    /// Keeps an engine for the next user (replacing, and so unloading, any other). An
    /// engine that holds no model (a record-only null engine, or one already unloaded) is
    /// not kept: handing it out later would report success with no text.
    pub fn put(&self, key: EngineKey, engine: Box<dyn SttEngine>) {
        if !is_usable(engine.as_ref()) {
            return;
        }
        if let Ok(mut g) = self.idle.lock() {
            if let Some((_, mut old, _)) = g.take() {
                old.unload_model();
            }
            *g = Some((key, engine, Instant::now()));
        }
    }

    /// Frees the memory: no idle model left.
    pub fn clear(&self) {
        if let Ok(mut g) = self.idle.lock() {
            if let Some((_, mut e, _)) = g.take() {
                e.unload_model();
            }
        }
    }

    /// The idle engine's key and the process holding it, if it is a GPU server.
    pub fn idle_details(&self) -> Option<(EngineKey, Option<u32>, Duration)> {
        let g = self.idle.lock().ok()?;
        g.as_ref().map(|(k, e, since)| (k.clone(), e.process_id(), IDLE_RELEASE.saturating_sub(since.elapsed())))
    }

    pub fn idle_key(&self) -> Option<EngineKey> {
        self.idle.lock().ok().and_then(|g| g.as_ref().map(|(k, _, _)| k.clone()))
    }

    /// The idle model and how long until it is released on its own.
    pub fn idle_info(&self) -> Option<(EngineKey, Duration)> {
        let g = self.idle.lock().ok()?;
        g.as_ref().map(|(k, _, since)| (k.clone(), IDLE_RELEASE.saturating_sub(since.elapsed())))
    }

    /// Unloads the idle model if it was not used for `after`. Returns whether it did.
    pub fn release_if_idle(&self, after: Duration) -> bool {
        let Ok(mut g) = self.idle.lock() else { return false };
        if g.as_ref().is_some_and(|(_, _, since)| since.elapsed() >= after) {
            if let Some((_, mut e, _)) = g.take() {
                e.unload_model();
            }
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stt::{TranscribeOptions, TranscriptSegment};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    struct Fake(Arc<AtomicUsize>);
    impl SttEngine for Fake {
        fn engine_id(&self) -> &'static str {
            "fake"
        }
        fn is_loaded(&self) -> bool {
            true
        }
        fn loaded_model_path(&self) -> Option<&Path> {
            None
        }
        fn load_model(&mut self, _: &Path, _: bool) -> Result<(), AppError> {
            Ok(())
        }
        fn unload_model(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
        fn transcribe_segment(&mut self, _: &[f32], _: u64, _: &TranscribeOptions) -> Result<Vec<TranscriptSegment>, AppError> {
            Ok(Vec::new())
        }
    }

    /// The bug that could erase a session's text: a record-only recording's null engine
    /// (which reports itself loaded) must never be kept or handed out under a real model's key.
    #[test]
    fn a_null_engine_is_never_kept_or_handed_out_as_a_real_model() {
        struct NullLike;
        impl SttEngine for NullLike {
            fn engine_id(&self) -> &'static str {
                "solo-audio"
            }
            fn is_loaded(&self) -> bool {
                true
            }
            fn loaded_model_path(&self) -> Option<&Path> {
                None
            }
            fn load_model(&mut self, _: &Path, _: bool) -> Result<(), AppError> {
                Ok(())
            }
            fn unload_model(&mut self) {}
            fn transcribe_segment(&mut self, _: &[f32], _: u64, _: &TranscribeOptions) -> Result<Vec<TranscriptSegment>, AppError> {
                Ok(Vec::new())
            }
        }
        let cache = EngineCache::default();
        let key = EngineKey::new(ModelEngine::WhisperCpp, Path::new("m.bin"), true);
        cache.put(key.clone(), Box::new(NullLike));
        assert!(cache.idle_key().is_none(), "a null engine is not kept");
        assert!(cache.take(&key).is_none(), "so no task can take it and report done with no text");
    }

    /// A stopped recording hands its model to the cache (the queue then reuses it); the
    /// handover keeps the same engine, it does not unload it.
    #[test]
    fn a_stopped_recording_leaves_its_model_for_the_queue() {
        let unloads = Arc::new(AtomicUsize::new(0));
        let cache = EngineCache::default();
        let key = EngineKey::new(ModelEngine::WhisperCpp, Path::new("m.bin"), true);
        // The recording's inference thread returns the engine when it ends; the drain puts it back.
        let engine: Box<dyn SttEngine> = Box::new(Fake(Arc::clone(&unloads)));
        cache.put(key.clone(), engine);
        assert_eq!(unloads.load(Ordering::SeqCst), 0, "handing it over does not unload");
        assert!(cache.take(&key).is_some(), "the next task with the same model takes it");
    }

    #[test]
    fn the_same_model_is_reused_and_another_one_replaces_it() {
        let unloads = Arc::new(AtomicUsize::new(0));
        let cache = EngineCache::default();
        let a = EngineKey::new(ModelEngine::WhisperCpp, Path::new("a.bin"), true);
        let b = EngineKey::new(ModelEngine::WhisperCpp, Path::new("b.bin"), true);
        cache.put(a.clone(), Box::new(Fake(Arc::clone(&unloads))));
        assert!(cache.take(&b).is_none(), "another model is not handed out");
        assert_eq!(cache.idle_key(), Some(a.clone()), "and the idle one stays");
        assert!(cache.take(&a).is_some(), "the same model is reused");
        assert_eq!(cache.idle_key(), None);
        assert_eq!(unloads.load(Ordering::SeqCst), 0, "reusing does not unload");
        cache.put(a.clone(), Box::new(Fake(Arc::clone(&unloads))));
        cache.put(b.clone(), Box::new(Fake(Arc::clone(&unloads))));
        assert_eq!(unloads.load(Ordering::SeqCst), 1, "two models never stay at once");
        cache.clear();
        assert_eq!(unloads.load(Ordering::SeqCst), 2);
        assert_eq!(cache.idle_key(), None);
        cache.put(a.clone(), Box::new(Fake(Arc::clone(&unloads))));
        assert!(!cache.release_if_idle(Duration::from_secs(60)), "not idle long enough");
        assert!(cache.release_if_idle(Duration::ZERO));
        assert_eq!(unloads.load(Ordering::SeqCst), 3);
    }
}

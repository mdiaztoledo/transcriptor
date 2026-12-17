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
    /// What each model took in memory when it was loaded (measured once, kept fixed).
    footprints: Mutex<std::collections::HashMap<String, crate::memory::ProcessMemory>>,
}

fn footprint_key(key: &EngineKey) -> String {
    format!("{}|{}", key.path.display(), key.use_gpu)
}

/// Memory a freshly loaded engine takes. A GPU server is its own process, so its own
/// RAM and video memory are its size. An in-process engine is measured as the growth of
/// this process across the load. A reading too small to be a model means it could not be
/// measured: `None`, so nothing misleading is shown.
fn measure_load(load: impl FnOnce() -> Result<Box<dyn SttEngine>, AppError>) -> Result<(Box<dyn SttEngine>, Option<crate::memory::ProcessMemory>), AppError> {
    let me = std::process::id();
    let before_ram = crate::memory::ram_of(me);
    let before_vram = crate::memory::vram_by_pid().get(&me).copied().unwrap_or(0);
    let engine = load()?;
    let mem = match engine.process_id() {
        Some(pid) => crate::memory::of(pid, &crate::memory::vram_by_pid()),
        None => crate::memory::ProcessMemory {
            ram_bytes: crate::memory::ram_of(me).saturating_sub(before_ram),
            vram_bytes: crate::memory::vram_by_pid().get(&me).copied().unwrap_or(0).saturating_sub(before_vram),
        },
    };
    const MIN_MODEL: u64 = 16 * 1_048_576;
    let known = mem.ram_bytes + mem.vram_bytes >= MIN_MODEL;
    Ok((engine, known.then_some(mem)))
}

impl EngineCache {
    /// The idle engine if it is `key`; otherwise a new one (the idle one, being of
    /// another model, is unloaded first so two models never sit in memory at once).
    pub fn take_or_load(&self, key: &EngineKey) -> Result<Box<dyn SttEngine>, AppError> {
        if let Some(engine) = self.take(key) {
            return Ok(engine);
        }
        self.clear();
        let (engine, mem) = measure_load(|| create_engine_for_model(key.engine, &key.path, key.use_gpu))?;
        if let Ok(mut f) = self.footprints.lock() {
            match mem {
                Some(m) => {
                    f.insert(footprint_key(key), m);
                }
                None => {
                    f.remove(&footprint_key(key));
                }
            }
        }
        Ok(engine)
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

    /// Loads a model for a recording (outside the cache), measuring what it takes once.
    pub fn load_measured(&self, key: &EngineKey) -> Result<Box<dyn SttEngine>, AppError> {
        let (engine, mem) = measure_load(|| create_engine_for_model(key.engine, &key.path, key.use_gpu))?;
        if let (Some(m), Ok(mut f)) = (mem, self.footprints.lock()) {
            f.insert(footprint_key(key), m);
        }
        Ok(engine)
    }

    /// Memory measured when this model was loaded, if it could be measured.
    pub fn footprint(&self, key: &EngineKey) -> Option<crate::memory::ProcessMemory> {
        self.footprints.lock().ok().and_then(|f| f.get(&footprint_key(key)).copied())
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

    /// The size of a real model is measured once, when it is loaded, and kept: a GPU
    /// server is its own process; the CPU engine is the growth of this process.
    #[test]
    #[ignore = "needs a Whisper model and, for the GPU case, its runtime"]
    fn a_loaded_model_has_its_memory_measured_once() {
        let base = std::path::PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_default()).join("com.transcriptor.app").join("models");
        crate::stt::whisper_server::set_models_dir(&base);
        let hw = crate::stt::hardware::detect_hardware();
        crate::stt::whisper_server::set_gpu_preference(crate::stt::whisper_server::preferred_backends(&hw));
        let small = base.join("ggml-small.bin");
        if !small.is_file() {
            return;
        }
        for gpu in [true, false] {
            let cache = EngineCache::default();
            let key = EngineKey::new(ModelEngine::WhisperCpp, &small, gpu);
            let engine = cache.take_or_load(&key).expect("load");
            let fp = cache.footprint(&key);
            println!("{}: {:?}", if gpu { "gráfica" } else { "procesador" }, fp.map(|m| (m.ram_bytes / 1_048_576, m.vram_bytes / 1_048_576)));
            assert!(fp.is_some(), "a loaded model has a size");
            drop(engine);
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

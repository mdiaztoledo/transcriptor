use std::path::{Path, PathBuf};
use std::time::Instant;

use hound::{SampleFormat, WavReader};
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperState};

use crate::audio::resampler::{downmix_interleaved_to_mono, AudioResampler};
use crate::audio::vad::{SileroVad, SpeechSegment, VadConfig};
use crate::audio::TARGET_SAMPLE_RATE;
use crate::error::AppError;
use crate::stt::{
    clean_and_filter_segment, OfflineTranscriptionResult, SttEngine, TranscribeOptions,
    TranscriptSegment,
};

/// Local Whisper inference engine backed by `whisper-rs` (`whisper.cpp`).
/// Tests only: leaves the model's own output alone (no token cap, no filter), to see
/// what it does by itself.
#[cfg(test)]
pub(crate) static RAW_OUTPUT_FOR_TESTS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub struct WhisperEngine {
    ctx: Option<WhisperContext>,
    /// Inference state kept between calls: creating one allocates the whole compute
    /// graph (and GPU buffers), which used to be paid again for every utterance.
    state: Option<WhisperState>,
    loaded_path: Option<PathBuf>,
    loaded_use_gpu: bool,
}

impl Default for WhisperEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl WhisperEngine {
    pub fn new() -> Self {
        Self {
            ctx: None,
            state: None,
            loaded_path: None,
            loaded_use_gpu: false,
        }
    }

    /// Ensures `model_path` is loaded in memory, unloading any previous model if different.
    pub fn ensure_loaded(&mut self, model_path: &Path, use_gpu: bool) -> Result<(), AppError> {
        let same_model = self
            .loaded_path
            .as_deref()
            .map(|p| p == model_path)
            .unwrap_or(false);
        if self.ctx.is_some() && same_model && self.loaded_use_gpu == use_gpu {
            return Ok(());
        }
        self.load_model(model_path, use_gpu)
    }
}

impl SttEngine for WhisperEngine {
    fn engine_id(&self) -> &'static str {
        "whisper.cpp"
    }

    fn is_loaded(&self) -> bool {
        self.ctx.is_some()
    }

    fn loaded_model_path(&self) -> Option<&Path> {
        self.loaded_path.as_deref()
    }

    fn load_model(&mut self, model_path: &Path, use_gpu: bool) -> Result<(), AppError> {
        if !model_path.is_file() {
            return Err(AppError::Model(format!(
                "No se encontró el archivo de modelo Whisper en {}.",
                model_path.display()
            )));
        }

        self.unload_model();

        let path_str = model_path.to_str().ok_or_else(|| {
            AppError::Model("La ruta del modelo contiene caracteres no válidos en UTF-8.".to_string())
        })?;

        let mut ctx_params = WhisperContextParameters::default();
        ctx_params.use_gpu(use_gpu);
        // Flash attention is faster and lighter on memory on both GPU and CPU.
        ctx_params.flash_attn(true);

        let ctx = WhisperContext::new_with_params(path_str, ctx_params).map_err(|err| {
            AppError::Stt(format!(
                "No se pudo cargar el modelo Whisper ({}): {err}",
                model_path.display()
            ))
        })?;

        let state = ctx.create_state().map_err(|err| {
            AppError::Stt(format!("No se pudo crear el estado de inferencia Whisper ({err})."))
        })?;
        tracing::info!(gpu = use_gpu, model = %model_path.display(), "Modelo Whisper cargado");
        self.state = Some(state);
        self.ctx = Some(ctx);
        self.loaded_path = Some(model_path.to_path_buf());
        self.loaded_use_gpu = use_gpu;
        Ok(())
    }

    fn unload_model(&mut self) {
        // The state must go before the context it belongs to.
        self.state = None;
        self.ctx = None;
        self.loaded_path = None;
    }

    fn transcribe_segment(
        &mut self,
        samples_16k: &[f32],
        offset_ms: u64,
        options: &TranscribeOptions,
    ) -> Result<Vec<TranscriptSegment>, AppError> {
        if samples_16k.is_empty() {
            return Ok(Vec::new());
        }

        let state = self.state.as_mut().ok_or_else(|| {
            AppError::Stt("No hay ningún modelo Whisper cargado en memoria.".to_string())
        })?;

        let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        // Every utterance is independent: carrying text over from the previous one only
        // invites repetition loops and hallucinated continuations.
        params.set_no_context(true);
        params.set_suppress_blank(true);
        if options.preview {
            // Live previews are replaced by the final text, so trade accuracy for speed:
            // one segment, no temperature fallback, and an encoder context trimmed to
            // the audio actually present (whisper pads every window to 30 s).
            params.set_single_segment(true);
            params.set_temperature_inc(0.0);
            // With so little audio and no temperature fallback Whisper can fall into a
            // loop and repeat a short phrase dozens of times. Speech is never denser than
            // ~8 tokens a second, so that is also the most a preview may produce.
            let secs = samples_16k.len() as f32 / 16_000.0;
            #[cfg(test)]
            let capped = !RAW_OUTPUT_FOR_TESTS.load(std::sync::atomic::Ordering::Relaxed);
            #[cfg(not(test))]
            let capped = true;
            if capped {
                params.set_max_tokens(((secs * 8.0).ceil() as i32 + 8).clamp(12, 200));
            }
            let frames = i32::try_from(samples_16k.len() / 320).unwrap_or(1_500) + 64;
            params.set_audio_ctx(((frames + 63) / 64 * 64).clamp(256, 1_500));
        }

        let lang = options.language.trim();
        if lang.is_empty() || lang.eq_ignore_ascii_case("auto") {
            params.set_language(None);
        } else {
            params.set_language(Some(lang));
        }
        params.set_translate(options.translate);

        if let Some(prompt) = options
            .initial_prompt
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty())
        {
            params.set_initial_prompt(prompt);
        }

        // On the GPU the CPU only orchestrates; more threads just add contention.
        // On the CPU one thread per physical core is fastest (measured on a 12-core
        // Ryzen: 12 threads beat 8 by ~20 %, 16/24 threads gain nothing).
        let default_threads = if options.use_gpu { 4 } else { cpu_threads() };
        let threads = options.threads.unwrap_or(default_threads).clamp(1, 32) as i32;
        params.set_n_threads(threads);

        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);

        state.full(params, samples_16k).map_err(|err| {
            AppError::Stt(format!("Fallo durante la transcripción con Whisper ({err})."))
        })?;

        let mut segments = Vec::new();
        for seg in state.as_iter() {
            let start_rel_ms = (seg.start_timestamp().max(0) as u64).saturating_mul(10);
            let end_rel_ms = (seg.end_timestamp().max(0) as u64).saturating_mul(10);

            let raw_text = seg
                .to_str_lossy()
                .map_err(|err| AppError::Stt(format!("Error leyendo segmento Whisper ({err}).")))?;

            #[cfg(test)]
            let cleaned = if RAW_OUTPUT_FOR_TESTS.load(std::sync::atomic::Ordering::Relaxed) {
                Some(raw_text.trim().to_string()).filter(|t| !t.is_empty())
            } else {
                clean_and_filter_segment(&raw_text)
            };
            #[cfg(not(test))]
            let cleaned = clean_and_filter_segment(&raw_text);
            if let Some(cleaned) = cleaned {
                let start_ms = offset_ms.saturating_add(start_rel_ms);
                let end_ms = offset_ms.saturating_add(end_rel_ms).max(start_ms + 1);
                segments.push(TranscriptSegment {
                    start_ms,
                    end_ms,
                    text: cleaned,
                });
            }
        }

        Ok(segments)
    }
}

/// Physical cores (SMT siblings share the vector units whisper.cpp saturates).
pub fn cpu_threads() -> u32 {
    static CORES: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *CORES.get_or_init(|| {
        let logical = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
        let physical = sysinfo::System::new().physical_core_count().unwrap_or(logical / 2);
        u32::try_from(physical.clamp(2, 32)).unwrap_or(4)
    })
}

/// Decodes any WAV file (16/24/32-bit int or 32-bit float, mono or multi-channel) into 16 kHz mono `f32`.
pub fn load_wav_as_16k_mono(wav_path: &Path) -> Result<Vec<f32>, AppError> {
    if !wav_path.is_file() {
        return Err(AppError::Audio(format!(
            "No se encontró el archivo WAV en {}.",
            wav_path.display()
        )));
    }

    let mut reader = WavReader::open(wav_path).map_err(|err| {
        AppError::Audio(format!(
            "No se pudo abrir el archivo WAV '{}': {err}",
            wav_path.display()
        ))
    })?;

    let spec = reader.spec();
    let channels = usize::from(spec.channels).max(1);

    let interleaved: Vec<f32> = match (spec.sample_format, spec.bits_per_sample) {
        (SampleFormat::Float, 32) => reader
            .samples::<f32>()
            .collect::<Result<Vec<f32>, _>>()
            .map_err(|err| AppError::Audio(format!("Error leyendo muestras float WAV ({err}).")))?,
        (SampleFormat::Int, 16) => reader
            .samples::<i16>()
            .map(|r| r.map(|s| f32::from(s) / 32_768.0))
            .collect::<Result<Vec<f32>, _>>()
            .map_err(|err| AppError::Audio(format!("Error leyendo muestras 16-bit WAV ({err}).")))?,
        (SampleFormat::Int, 24) => reader
            .samples::<i32>()
            .map(|r| r.map(|s| (s as f32) / 8_388_608.0))
            .collect::<Result<Vec<f32>, _>>()
            .map_err(|err| AppError::Audio(format!("Error leyendo muestras 24-bit WAV ({err}).")))?,
        (SampleFormat::Int, 32) => reader
            .samples::<i32>()
            .map(|r| r.map(|s| ((s as f64) / 2_147_483_648.0) as f32))
            .collect::<Result<Vec<f32>, _>>()
            .map_err(|err| AppError::Audio(format!("Error leyendo muestras 32-bit WAV ({err}).")))?,
        (fmt, bits) => {
            return Err(AppError::Audio(format!(
                "Formato WAV no soportado ({fmt:?}, {bits} bits)."
            )));
        }
    };

    let mono = downmix_interleaved_to_mono(&interleaved, channels);
    if spec.sample_rate == TARGET_SAMPLE_RATE {
        return Ok(mono);
    }

    let mut resampler = AudioResampler::new(spec.sample_rate)?;
    let mut out = resampler.process_mono(&mono)?;
    out.extend(resampler.flush()?);
    Ok(out)
}

/// Runs offline WAV transcription combining optional Silero VAD segmentation with `WhisperEngine`.
pub fn transcribe_wav_file(
    engine: &mut WhisperEngine,
    model_id: &str,
    model_path: &Path,
    vad_model_path: Option<&Path>,
    wav_path: &Path,
    options: &TranscribeOptions,
    vad_config: &VadConfig,
) -> Result<OfflineTranscriptionResult, AppError> {
    let started = Instant::now();
    let samples_16k = load_wav_as_16k_mono(wav_path)?;
    let duration_ms = ((samples_16k.len() as u64) * 1_000) / u64::from(TARGET_SAMPLE_RATE);

    if samples_16k.is_empty() {
        return Ok(OfflineTranscriptionResult {
            model_id: model_id.to_string(),
            language: options.language.clone(),
            duration_ms: 0,
            processing_ms: started.elapsed().as_millis() as u64,
            vad_segments_count: 0,
            segments: Vec::new(),
            full_text: String::new(),
        });
    }

    let speech_chunks: Vec<SpeechSegment> = if let Some(vad_path) = vad_model_path {
        let mut vad = SileroVad::load(vad_path)?;
        vad.segment_audio(&samples_16k, vad_config)?
    } else {
        vec![SpeechSegment {
            start_ms: 0,
            end_ms: duration_ms,
            samples: samples_16k,
        }]
    };

    let vad_segments_count = speech_chunks.len();
    engine.ensure_loaded(model_path, options.use_gpu)?;

    let mut all_segments = Vec::new();
    for chunk in speech_chunks {
        let chunk_segments = engine.transcribe_segment(&chunk.samples, chunk.start_ms, options)?;
        all_segments.extend(chunk_segments);
    }

    all_segments.sort_by_key(|s| s.start_ms);

    let full_text = all_segments
        .iter()
        .map(|s| s.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");

    Ok(OfflineTranscriptionResult {
        model_id: model_id.to_string(),
        language: options.language.clone(),
        duration_ms,
        processing_ms: started.elapsed().as_millis() as u64,
        vad_segments_count,
        segments: all_segments,
        full_text,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::catalog::{find_catalog_entry, SILERO_VAD_MODEL_ID};
    use crate::models::downloader::download_entry_to_dir;

    #[test]
    fn transcribes_spanish_wav_with_silero_vad_and_whisper() {
        let fixture_wav = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join("spanish_test.wav");
        assert!(
            fixture_wav.is_file(),
            "missing Spanish WAV fixture at {}",
            fixture_wav.display()
        );

        let models_dir = std::env::var_os("LOCALAPPDATA")
            .map(|p| PathBuf::from(p).join("com.transcriptor.app").join("models"))
            .unwrap_or_else(|| std::env::temp_dir().join("transcriptor_test_models"));
        let registry_path = models_dir
            .parent()
            .unwrap_or(&models_dir)
            .join("models_registry.json");

        let vad_entry = find_catalog_entry(SILERO_VAD_MODEL_ID).expect("silero-vad-v5 in catalog");
        let tiny_entry = find_catalog_entry("whisper-tiny").expect("whisper-tiny in catalog");

        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let vad_path = rt
            .block_on(download_entry_to_dir(
                &vad_entry,
                &models_dir,
                &registry_path,
                None,
                None,
            ))
            .expect("silero_vad.onnx available");
        let whisper_path = rt
            .block_on(download_entry_to_dir(
                &tiny_entry,
                &models_dir,
                &registry_path,
                None,
                None,
            ))
            .expect("ggml-tiny.bin available");

        let mut engine = WhisperEngine::new();
        let options = TranscribeOptions {
            language: "es".to_string(),
            initial_prompt: Some("Transcripción en español sin servidores externos.".to_string()),
            translate: false,
            threads: None,
            use_gpu: false,
            preview: false,
        };

        let result = transcribe_wav_file(
            &mut engine,
            "whisper-tiny",
            &whisper_path,
            Some(&vad_path),
            &fixture_wav,
            &options,
            &VadConfig::default(),
        )
        .expect("offline Spanish WAV transcription succeeds");

        assert!(
            result.vad_segments_count >= 1,
            "expected Silero VAD to detect at least 1 speech segment"
        );
        assert!(
            !result.segments.is_empty(),
            "expected non-empty transcribed segments"
        );

        let mut prev_start = 0_u64;
        for seg in &result.segments {
            assert!(seg.start_ms < seg.end_ms, "segment timestamps invalid: {seg:?}");
            assert!(
                seg.start_ms >= prev_start,
                "segments not monotonically ordered"
            );
            assert!(
                seg.end_ms <= result.duration_ms + 1_000,
                "segment end ({}) exceeds wav duration ({})",
                seg.end_ms,
                result.duration_ms
            );
            assert!(!seg.text.trim().is_empty());
            prev_start = seg.start_ms;
        }

        let lower = result.full_text.to_lowercase();
        let has_expected_spanish_word = ["hola", "prueba", "español", "espanol", "motor", "local"]
            .iter()
            .any(|kw| lower.contains(kw));
        assert!(
            has_expected_spanish_word,
            "unexpected transcription text for Spanish fixture: '{}'",
            result.full_text
        );
    }
}

#[cfg(test)]
mod bench {
    use super::*;

    /// CPU timing of a model already downloaded by the app. Run manually:
    /// `WHISPER_BENCH_MODEL=<path to ggml-*.bin> cargo test --release --lib whisper_cpu_bench -- --ignored --nocapture`
    #[test]
    #[ignore = "needs WHISPER_BENCH_MODEL"]
    fn whisper_cpu_bench() {
        let Ok(model) = std::env::var("WHISPER_BENCH_MODEL") else { return };
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join("spanish_test.wav");
        let samples = load_wav_as_16k_mono(&fixture).expect("fixture");
        let mut engine = WhisperEngine::new();
        engine.load_model(Path::new(&model), false).expect("model");
        let options = TranscribeOptions { use_gpu: false, ..TranscribeOptions::default() };
        let _ = engine.transcribe_segment(&samples, 0, &options).expect("warmup");
        let threads: Vec<u32> = std::env::var("WHISPER_BENCH_THREADS")
            .ok()
            .map(|v| v.split(',').filter_map(|t| t.parse().ok()).collect())
            .unwrap_or_else(|| vec![0]);
        for (t, preview) in threads.iter().flat_map(|t| [(*t, false), (*t, true)]) {
            let opts = TranscribeOptions { preview, threads: (t > 0).then_some(t), ..options.clone() };
            print!("hilos {t:>2} ");
            let t = Instant::now();
            let segs = engine.transcribe_segment(&samples, 0, &opts).expect("run");
            println!(
                "{} {:.2}s audio en {} ms -> {:?}",
                if preview { "preview" } else { "final  " },
                samples.len() as f32 / 16_000.0,
                t.elapsed().as_millis(),
                segs.iter().map(|s| s.text.as_str()).collect::<Vec<_>>().join(" ")
            );
        }
    }

    /// Preview-sized audio (0.3 to 1.5 s, what a live draft sees) on a real model: counts
    /// the loops the model produces by itself, and checks none reaches the screen with
    /// the fix. Run manually:
    /// `WHISPER_LOOP_MODEL=<ggml-*.bin> cargo test --release --lib short_audio_loops -- --ignored --nocapture`
    #[test]
    #[ignore = "needs WHISPER_LOOP_MODEL"]
    fn short_audio_loops() {
        use std::sync::atomic::Ordering;
        let Ok(model) = std::env::var("WHISPER_LOOP_MODEL") else { return };
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join("spanish_test.wav");
        let speech = load_wav_as_16k_mono(&fixture).expect("fixture");
        let mut engine = WhisperEngine::new();
        engine.load_model(Path::new(&model), false).expect("model");
        let options = TranscribeOptions { use_gpu: false, preview: true, language: "es".into(), ..TranscribeOptions::default() };

        // Slices of speech, speech with silence around it, and noise: what a draft can see.
        let mut inputs: Vec<(String, Vec<f32>)> = Vec::new();
        let mut seed = 12_345_u32;
        let mut noise = |n: usize, amp: f32| -> Vec<f32> {
            (0..n)
                .map(|_| {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    ((seed >> 8) as f32 / 8_388_608.0 - 1.0) * amp
                })
                .collect()
        };
        for ms in [300_usize, 450, 600, 800, 1_000, 1_200, 1_500] {
            let n = ms * 16;
            let mut at = 0;
            while at + n <= speech.len() {
                inputs.push((format!("voz {ms} ms @{at}"), speech[at..at + n].to_vec()));
                at += n + 8_000;
            }
            inputs.push((format!("ruido {ms} ms"), noise(n, 0.02)));
            let mut padded = vec![0.0; n / 2];
            padded.extend_from_slice(&speech[8_000..8_000 + n / 2]);
            padded.extend(vec![0.0; n / 2]);
            inputs.push((format!("voz con silencio {ms} ms"), padded));
        }

        let mut run = |raw: bool| -> Vec<(String, u64, String)> {
            RAW_OUTPUT_FOR_TESTS.store(raw, Ordering::Relaxed);
            inputs
                .iter()
                .map(|(name, a)| {
                    let ms = a.len() as u64 / 16;
                    let text = engine
                        .transcribe_segment(a, 0, &options)
                        .expect("run")
                        .iter()
                        .map(|s| s.text.clone())
                        .collect::<Vec<_>>()
                        .join(" ");
                    (name.clone(), ms, text)
                })
                .collect()
        };
        let is_loop = |text: &str, ms: u64| {
            let w: Vec<&str> = text.split_whitespace().collect();
            crate::stt::collapse_repeated_phrase_for_tests(&w).is_some() || !crate::stt::fits_in_audio(text, ms)
        };

        let raw = run(true);
        let fixed = run(false);
        RAW_OUTPUT_FOR_TESTS.store(false, Ordering::Relaxed);
        // What reaches the screen: the same gate the pipeline applies to a draft.
        let raw_loops: Vec<_> = raw.iter().filter(|(_, ms, t)| is_loop(t, *ms)).collect();
        let fixed_shown: Vec<_> = fixed.iter().filter(|(_, ms, t)| crate::stt::fits_in_audio(t, *ms)).collect();
        let fixed_loops: Vec<_> = fixed_shown.iter().filter(|(_, ms, t)| is_loop(t, *ms)).cloned().collect();
        let dropped = fixed.len() - fixed_shown.len();
        println!(
            "{} entradas cortas. Bucles del modelo sin arreglo: {}. Con arreglo, en pantalla: {} (descartados por el filtro: {dropped}).",
            inputs.len(),
            raw_loops.len(),
            fixed_loops.len()
        );
        for (name, _, t) in raw_loops.iter().take(5) {
            println!("  sin arreglo · {name}: {}", t.chars().take(110).collect::<String>());
        }
        for (name, _, t) in fixed_loops.iter().take(5) {
            println!("  CON arreglo · {name}: {}", t.chars().take(110).collect::<String>());
        }
        assert!(fixed_loops.is_empty(), "a loop reached the output with the fix");
    }
}

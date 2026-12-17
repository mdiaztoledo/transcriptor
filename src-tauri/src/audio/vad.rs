use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use ort::environment::Environment;
use ort::session::Session;
use ort::value::TensorRef;
use serde::{Deserialize, Serialize};

use crate::audio::TARGET_SAMPLE_RATE;
use crate::error::AppError;

const SILERO_FRAME_SAMPLES: usize = 512; // 32 ms at 16 kHz
const SILERO_CONTEXT_SAMPLES: usize = 64;
const SILERO_INPUT_SAMPLES: usize = SILERO_CONTEXT_SAMPLES + SILERO_FRAME_SAMPLES;
const SILERO_STATE_LEN: usize = 2 * 128;

static ORT_ENV: OnceLock<Result<Environment, String>> = OnceLock::new();

fn resolve_ort_dylib_path() -> PathBuf {
    if let Some(env_path) = std::env::var_os("ORT_DYLIB_PATH") {
        let p = PathBuf::from(env_path);
        if p.is_file() {
            return p;
        }
    }

    if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") {
        let app_runtime = PathBuf::from(local_app_data)
            .join("com.transcriptor.app")
            .join("runtime")
            .join("onnxruntime.dll");
        if app_runtime.is_file() {
            return app_runtime;
        }
    }

    let manifest_runtime = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("runtime")
        .join("onnxruntime.dll");
    if manifest_runtime.is_file() {
        return manifest_runtime;
    }

    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(exe_dir) = exe_path.parent() {
            let sibling = exe_dir.join("onnxruntime.dll");
            if sibling.is_file() {
                return sibling;
            }
        }
    }

    PathBuf::from("onnxruntime.dll")
}

pub(crate) fn ort_environment() -> Result<&'static Environment, AppError> {
    let entry = ORT_ENV.get_or_init(|| {
        let dylib_path = resolve_ort_dylib_path();
        ort::init_from(&dylib_path)
            .map_err(|err| {
                format!(
                    "No se pudo cargar onnxruntime.dll desde {}: {err}",
                    dylib_path.display()
                )
            })?
            .with_name("transcriptor")
            .build()
            .map_err(|err| format!("No se pudo inicializar ONNX Runtime ({err})."))
    });
    match entry {
        Ok(env) => Ok(env),
        Err(msg) => Err(AppError::Stt(msg.clone())),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct VadConfig {
    pub threshold: f32,
    pub min_silence_ms: u32,
    pub min_speech_ms: u32,
    pub max_segment_ms: u32,
    pub speech_pad_ms: u32,
}

impl Default for VadConfig {
    fn default() -> Self {
        Self {
            threshold: 0.5,
            min_silence_ms: 500,
            min_speech_ms: 250,
            max_segment_ms: 20_000,
            speech_pad_ms: 200,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SpeechSegment {
    pub start_ms: u64,
    pub end_ms: u64,
    pub samples: Vec<f32>,
}

/// Silero VAD v5 runner powered by ONNX Runtime (`ort`).
pub struct SileroVad {
    session: Session,
    state: Vec<f32>,
    context: [f32; SILERO_CONTEXT_SAMPLES],
    input_scratch: Vec<f32>,
}

impl SileroVad {
    pub fn load(model_path: &Path) -> Result<Self, AppError> {
        if !model_path.is_file() {
            return Err(AppError::Model(format!(
                "No se encontró el modelo Silero VAD en {}.",
                model_path.display()
            )));
        }

        let env = ort_environment()?;
        let mut builder = Session::builder(env).map_err(|err| {
            AppError::Stt(format!("No se pudo inicializar el constructor de sesión ONNX ({err})."))
        })?;
        builder = builder.with_intra_threads(1).map_err(|err| {
            AppError::Stt(format!("No se pudieron configurar los hilos ONNX ({err})."))
        })?;
        let session = builder.commit_from_file(model_path).map_err(|err| {
            AppError::Stt(format!(
                "No se pudo cargar Silero VAD desde {}: {err}",
                model_path.display()
            ))
        })?;

        Ok(Self {
            session,
            state: vec![0.0_f32; SILERO_STATE_LEN],
            context: [0.0_f32; SILERO_CONTEXT_SAMPLES],
            input_scratch: vec![0.0_f32; SILERO_INPUT_SAMPLES],
        })
    }

    pub fn reset(&mut self) {
        self.state.fill(0.0);
        self.context.fill(0.0);
    }

    /// Evaluates speech probability `[0.0, 1.0]` for a 512-sample (32 ms) 16 kHz mono frame.
    pub fn process_frame(&mut self, frame_512: &[f32]) -> Result<f32, AppError> {
        if frame_512.len() != SILERO_FRAME_SAMPLES {
            return Err(AppError::Stt(format!(
                "Silero VAD requiere exactamente {SILERO_FRAME_SAMPLES} muestras por ventana (recibidas {}).",
                frame_512.len()
            )));
        }

        self.input_scratch[..SILERO_CONTEXT_SAMPLES].copy_from_slice(&self.context);
        self.input_scratch[SILERO_CONTEXT_SAMPLES..].copy_from_slice(frame_512);
        self.context
            .copy_from_slice(&frame_512[SILERO_FRAME_SAMPLES - SILERO_CONTEXT_SAMPLES..]);

        let sr = [i64::from(TARGET_SAMPLE_RATE)];

        let input_tensor =
            TensorRef::from_array_view(([1_usize, SILERO_INPUT_SAMPLES], self.input_scratch.as_slice()))
                .map_err(|err| AppError::Stt(format!("Error preparando tensor input VAD ({err}).")))?;
        let state_tensor =
            TensorRef::from_array_view(([2_usize, 1_usize, 128_usize], self.state.as_slice()))
                .map_err(|err| AppError::Stt(format!("Error preparando tensor state VAD ({err}).")))?;
        let sr_tensor = TensorRef::from_array_view(([1_usize], sr.as_slice()))
            .map_err(|err| AppError::Stt(format!("Error preparando tensor sr VAD ({err}).")))?;

        let outputs = self
            .session
            .run(ort::inputs![
                "input" => input_tensor,
                "state" => state_tensor,
                "sr" => sr_tensor,
            ])
            .map_err(|err| AppError::Stt(format!("Fallo ejecutando inferencia Silero VAD ({err}).")))?;

        let output_val = outputs
            .get("output")
            .ok_or_else(|| AppError::Stt("Silero VAD no devolvió el tensor 'output'.".to_string()))?;
        let (_, prob_slice) = output_val
            .try_extract_tensor::<f32>()
            .map_err(|err| AppError::Stt(format!("Error extrayendo probabilidad VAD ({err}).")))?;
        let prob = prob_slice.first().copied().unwrap_or(0.0);

        let state_val = outputs
            .get("stateN")
            .ok_or_else(|| AppError::Stt("Silero VAD no devolvió el tensor 'stateN'.".to_string()))?;
        let (_, next_state) = state_val
            .try_extract_tensor::<f32>()
            .map_err(|err| AppError::Stt(format!("Error extrayendo estado VAD ({err}).")))?;
        if next_state.len() == self.state.len() {
            self.state.copy_from_slice(next_state);
        }

        Ok(prob.clamp(0.0, 1.0))
    }

    /// Segments a 16 kHz mono buffer into speech chunks using Silero VAD probabilities.
    pub fn segment_audio(
        &mut self,
        samples_16k: &[f32],
        config: &VadConfig,
    ) -> Result<Vec<SpeechSegment>, AppError> {
        self.segment_audio_with_progress(samples_16k, config, &mut |_| Ok(()))
    }

    /// Like `segment_audio`, reporting the share of the audio analysed (0 to 1) about
    /// twice a second's worth of frames; the callback may stop it with an error (cancel).
    pub fn segment_audio_with_progress(
        &mut self,
        samples_16k: &[f32],
        config: &VadConfig,
        progress: &mut dyn FnMut(f32) -> Result<(), AppError>,
    ) -> Result<Vec<SpeechSegment>, AppError> {
        self.reset();
        if samples_16k.is_empty() {
            return Ok(Vec::new());
        }

        let total = samples_16k.len().div_ceil(SILERO_FRAME_SAMPLES).max(1);
        // About every 30 s of audio: frequent enough for a smooth bar, cheap enough to ignore.
        let report_every = (30 * TARGET_SAMPLE_RATE as usize / SILERO_FRAME_SAMPLES).max(1);
        let mut probs = Vec::with_capacity(samples_16k.len() / SILERO_FRAME_SAMPLES + 1);
        for (i, chunk) in samples_16k.chunks(SILERO_FRAME_SAMPLES).enumerate() {
            if i % report_every == 0 {
                progress(i as f32 / total as f32)?;
            }
            if chunk.len() == SILERO_FRAME_SAMPLES {
                probs.push(self.process_frame(chunk)?);
            } else {
                let mut padded = [0.0_f32; SILERO_FRAME_SAMPLES];
                padded[..chunk.len()].copy_from_slice(chunk);
                probs.push(self.process_frame(&padded)?);
            }
        }

        Ok(group_speech_frames(samples_16k, &probs, config))
    }
}

/// Pure grouping pass converting per-frame VAD probabilities into padded speech segments.
pub fn group_speech_frames(
    samples_16k: &[f32],
    frame_probs: &[f32],
    config: &VadConfig,
) -> Vec<SpeechSegment> {
    if samples_16k.is_empty() || frame_probs.is_empty() {
        return Vec::new();
    }

    let frame_ms = 32_u32;
    let min_silence_frames = config.min_silence_ms.div_ceil(frame_ms).max(1) as usize;
    let min_speech_frames = config.min_speech_ms.div_ceil(frame_ms).max(1) as usize;
    let max_segment_frames = config.max_segment_ms.div_ceil(frame_ms).max(min_speech_frames as u32) as usize;
    let pad_samples = ((u64::from(config.speech_pad_ms) * u64::from(TARGET_SAMPLE_RATE)) / 1_000) as usize;

    let mut raw_ranges: Vec<(usize, usize)> = Vec::new();
    let mut in_speech = false;
    let mut speech_start_frame = 0usize;
    let mut last_speech_frame = 0usize;
    let mut silence_run = 0usize;

    for (idx, &prob) in frame_probs.iter().enumerate() {
        let is_speech = prob >= config.threshold;
        if !in_speech {
            if is_speech {
                in_speech = true;
                speech_start_frame = idx;
                last_speech_frame = idx;
                silence_run = 0;
            }
        } else if is_speech {
            last_speech_frame = idx;
            silence_run = 0;
            if idx.saturating_sub(speech_start_frame) + 1 >= max_segment_frames {
                raw_ranges.push((speech_start_frame, idx + 1));
                in_speech = false;
            }
        } else {
            silence_run += 1;
            if silence_run >= min_silence_frames {
                if last_speech_frame.saturating_sub(speech_start_frame) + 1 >= min_speech_frames {
                    raw_ranges.push((speech_start_frame, last_speech_frame + 1));
                }
                in_speech = false;
                silence_run = 0;
            }
        }
    }

    if in_speech && last_speech_frame.saturating_sub(speech_start_frame) + 1 >= min_speech_frames {
        raw_ranges.push((speech_start_frame, last_speech_frame + 1));
    }

    let mut segments = Vec::with_capacity(raw_ranges.len());
    for (start_f, end_f) in raw_ranges {
        let raw_start_sample = start_f * SILERO_FRAME_SAMPLES;
        let raw_end_sample = (end_f * SILERO_FRAME_SAMPLES).min(samples_16k.len());
        let start_sample = raw_start_sample.saturating_sub(pad_samples);
        let end_sample = raw_end_sample.saturating_add(pad_samples).min(samples_16k.len());

        if end_sample <= start_sample {
            continue;
        }

        let start_ms = ((start_sample as u64) * 1_000) / u64::from(TARGET_SAMPLE_RATE);
        let end_ms = ((end_sample as u64) * 1_000) / u64::from(TARGET_SAMPLE_RATE);
        segments.push(SpeechSegment {
            start_ms,
            end_ms,
            samples: samples_16k[start_sample..end_sample].to_vec(),
        });
    }

    segments
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_two_speech_bursts_separated_by_silence() {
        let mut probs = vec![0.05_f32; 100];
        // Burst 1: frames 10..30 (640 ms)
        for p in &mut probs[10..30] {
            *p = 0.92;
        }
        // Silence: frames 30..60 (960 ms > 500 ms min_silence)
        // Burst 2: frames 60..85 (800 ms)
        for p in &mut probs[60..85] {
            *p = 0.88;
        }

        let samples = vec![0.1_f32; 100 * SILERO_FRAME_SAMPLES];
        let segs = group_speech_frames(&samples, &probs, &VadConfig::default());

        assert_eq!(segs.len(), 2);
        assert!(segs[0].start_ms < segs[0].end_ms);
        assert!(segs[1].start_ms < segs[1].end_ms);
        assert!(segs[0].end_ms <= segs[1].start_ms + 400);
    }
}

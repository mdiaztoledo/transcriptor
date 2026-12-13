pub mod hardware;
pub mod pipeline;
pub mod sherpa_engine;
pub mod whisper_server;
pub mod whisper_engine;

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::AppError;
use crate::models::ModelEngine;
use crate::stt::sherpa_engine::SherpaEngine;
use crate::stt::whisper_engine::WhisperEngine;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscribeOptions {
    pub language: String,
    pub initial_prompt: Option<String>,
    pub translate: bool,
    pub threads: Option<u32>,
    pub use_gpu: bool,
    /// A live preview that will be replaced by the final text: use the fastest settings.
    #[serde(default)]
    pub preview: bool,
}

impl Default for TranscribeOptions {
    fn default() -> Self {
        Self {
            language: "es".to_string(),
            initial_prompt: None,
            translate: false,
            threads: None,
            use_gpu: true,
            preview: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptSegment {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OfflineTranscriptionResult {
    pub model_id: String,
    pub language: String,
    pub duration_ms: u64,
    pub processing_ms: u64,
    pub vad_segments_count: usize,
    pub segments: Vec<TranscriptSegment>,
    pub full_text: String,
}

/// Pluggable local speech-to-text engine interface.
pub trait SttEngine: Send {
    fn engine_id(&self) -> &'static str;
    fn is_loaded(&self) -> bool;
    fn loaded_model_path(&self) -> Option<&Path>;
    fn load_model(&mut self, model_path: &Path, use_gpu: bool) -> Result<(), AppError>;
    fn unload_model(&mut self);
    fn transcribe_segment(
        &mut self,
        samples_16k: &[f32],
        offset_ms: u64,
        options: &TranscribeOptions,
    ) -> Result<Vec<TranscriptSegment>, AppError>;
}

/// Instantiates and loads the appropriate `SttEngine` backend for a model entry.
pub fn create_engine_for_model(
    engine: ModelEngine,
    model_path: &Path,
    use_gpu: bool,
) -> Result<Box<dyn SttEngine>, AppError> {
    let mut boxed: Box<dyn SttEngine> = match engine {
        ModelEngine::WhisperCpp => {
            // GPU server first (several times faster than the CPU); any failure to
            // start it falls back to the in-process CPU engine.
            if use_gpu {
                let preferred = whisper_server::gpu_preference();
                if let Some((backend, exe)) = whisper_server::gpu_runtime(&preferred) {
                    let mut server = whisper_server::WhisperServerEngine::new(exe, backend);
                    match server.load_model(model_path, true) {
                        Ok(()) => return Ok(Box::new(server)),
                        Err(err) => tracing::warn!(error = %err, ?backend, "Motor de gráfica no disponible; se usa la CPU"),
                    }
                }
            }
            Box::new(WhisperEngine::new())
        }
        ModelEngine::SherpaOnnx => Box::new(SherpaEngine::new()),
        ModelEngine::SileroVad
        | ModelEngine::OnnxEmbedding
        | ModelEngine::LlamaCpp
        | ModelEngine::LlamaRuntime
        | ModelEngine::WhisperRuntime => {
            return Err(AppError::Model(
                "Este modelo auxiliar ONNX no puede usarse como motor de transcripción STT."
                    .to_string(),
            ));
        }
    };
    boxed.load_model(model_path, use_gpu)?;
    Ok(boxed)
}

/// Filters common Whisper silence hallucinations and repetitive phrase loops.
pub fn clean_and_filter_segment(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    let normalized = trimmed.to_lowercase();
    const ARTIFACTS: &[&str] = &[
        "[blank_audio]",
        "(blank_audio)",
        "[silence]",
        "[silencio]",
        "(silencio)",
        "[music]",
        "[música]",
        "(música)",
        "[applause]",
        "[aplausos]",
        "[inaudible]",
        "subtítulos realizados por la comunidad de amara.org",
        "subtitulado por la comunidad de amara.org",
        "gracias por ver el video",
        "gracias por ver este video",
    ];

    if ARTIFACTS.iter().any(|art| normalized == *art) {
        return None;
    }

    // Strip bracketed/parenthesized non-speech tags if that's the entire content.
    if (trimmed.starts_with('[') && trimmed.ends_with(']'))
        || (trimmed.starts_with('(') && trimmed.ends_with(')'))
    {
        return None;
    }

    // Detect single-word repetition loops (e.g. "gracias gracias gracias gracias").
    let words: Vec<&str> = trimmed
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| c.is_ascii_punctuation()))
        .filter(|w| !w.is_empty())
        .collect();

    if words.len() >= 6 {
        let mut counts = std::collections::HashMap::new();
        for w in &words {
            *counts.entry(w.to_lowercase()).or_insert(0usize) += 1;
        }
        if let Some(&max_count) = counts.values().max() {
            if max_count * 100 / words.len() >= 70 {
                return None;
            }
        }
    }

    Some(trimmed.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_silence_tags_and_hallucination_loops() {
        assert_eq!(clean_and_filter_segment("  [BLANK_AUDIO] "), None);
        assert_eq!(clean_and_filter_segment("(música)"), None);
        assert_eq!(
            clean_and_filter_segment("gracias gracias gracias gracias gracias gracias gracias"),
            None
        );
        assert_eq!(
            clean_and_filter_segment("  Hola, esta es una prueba en español. "),
            Some("Hola, esta es una prueba en español.".to_string())
        );
    }
}

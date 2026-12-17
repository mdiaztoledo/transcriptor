pub mod engine_cache;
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
    /// Process that holds the model, when it runs outside this one (GPU servers).
    fn process_id(&self) -> Option<u32> {
        None
    }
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

    // Words as written (with their punctuation) and without it, for comparing.
    let written: Vec<&str> = trimmed.split_whitespace().collect();
    // Detect single-word repetition loops (e.g. "gracias gracias gracias gracias").
    let words: Vec<&str> = written
        .iter()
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

    // A short phrase repeated again and again («Vale, gracias. Vale, gracias. …»): the
    // same loop with two or three words, which no single word gives away.
    if let Some(collapsed) = collapse_repeated_phrase(&written) {
        return if collapsed.is_empty() { None } else { Some(collapsed) };
    }

    Some(trimmed.to_string())
}

/// A text with more words than the audio could hold is a hallucination (a loop the
/// repetition rule did not catch). Spanish is spoken at about 3 to 4 words a second;
/// 7 a second plus a few leaves a wide margin for fast talkers.
pub fn fits_in_audio(text: &str, audio_ms: u64) -> bool {
    let words = text.split_whitespace().count() as u64;
    words <= (audio_ms * 7) / 1_000 + 4
}

/// Tests only: the loop detector, to look for loops in raw model output.
#[cfg(test)]
pub(crate) fn collapse_repeated_phrase_for_tests(words: &[&str]) -> Option<String> {
    collapse_repeated_phrase(words)
}

/// Words are compared without case or punctuation.
fn norm_word(w: &str) -> String {
    w.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Finds a run of at least `MIN_REPEATS` identical blocks of 1 to 6 words at the end of
/// (or all through) the text and keeps the block once. Real speech repeats a phrase two
/// or three times at most («no, no, no»); a loop repeats it a dozen times.
///
/// Returns `None` when there is no loop. Returns `Some("")` when the text is only a
/// loop of a filler that is better dropped.
fn collapse_repeated_phrase(words: &[&str]) -> Option<String> {
    // `words` keep their punctuation, so what is kept reads as it was written.
    const MIN_REPEATS: usize = 4;
    let norm: Vec<String> = words.iter().map(|w| norm_word(w)).collect();
    let n = norm.len();
    for block in 1..=6 {
        if n < block * MIN_REPEATS {
            break;
        }
        // Longest run of a repeating block anywhere in the text.
        let mut i = 0;
        while i + block * MIN_REPEATS <= n {
            let mut reps = 1;
            while i + block * (reps + 1) <= n && norm[i..i + block] == norm[i + block * reps..i + block * (reps + 1)] {
                reps += 1;
            }
            if reps >= MIN_REPEATS && norm[i..i + block].iter().any(|w| !w.is_empty()) {
                // The loop becomes one occurrence of the block; the text around it stays.
                let mut kept: Vec<&str> = Vec::new();
                kept.extend_from_slice(&words[..i]);
                kept.extend_from_slice(&words[i..i + block]);
                kept.extend_from_slice(&words[i + block * reps..]);
                // If almost nothing else was said, it was all hallucination.
                return Some(if i == 0 && i + block * reps == n { String::new() } else { kept.join(" ") });
            }
            i += 1;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_phrase_loops_are_removed() {
        // The bug: a two-word phrase repeated twenty times used to reach the screen.
        assert_eq!(clean_and_filter_segment(&"Vale, gracias. ".repeat(20)), None);
        assert_eq!(clean_and_filter_segment(&"Sí. ".repeat(12)), None);
        assert_eq!(clean_and_filter_segment(&"no es así ".repeat(8)), None);
        // A loop at the end of real speech keeps what was really said, once.
        let t = clean_and_filter_segment(&format!("Entonces lo dejamos para el lunes. {}", "Muchas gracias. ".repeat(10)));
        assert_eq!(t.as_deref(), Some("Entonces lo dejamos para el lunes. Muchas gracias."));
    }

    #[test]
    fn text_denser_than_speech_is_rejected() {
        assert!(fits_in_audio("Vale, gracias.", 700));
        assert!(fits_in_audio(&"palabra ".repeat(28), 4_000), "fast speech fits");
        assert!(!fits_in_audio(&"vale ".repeat(20), 800), "twenty words in under a second");
        assert!(!fits_in_audio(&"vale gracias ".repeat(10), 1_000));
    }

    #[test]
    fn real_repetition_is_kept() {
        // People do repeat themselves a little.
        for ok in ["No, no, no, eso no.", "Vale, vale, vale.", "Sí, sí, sí, claro que sí.", "Uno, dos, tres, cuatro, cinco, seis."] {
            assert_eq!(clean_and_filter_segment(ok).as_deref(), Some(ok), "{ok}");
        }
    }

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

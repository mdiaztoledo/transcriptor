use std::path::{Path, PathBuf};

use sherpa_onnx::{
    FastClusteringConfig, OfflineModelConfig, OfflineRecognizer, OfflineRecognizerConfig,
    OfflineSenseVoiceModelConfig, OfflineSpeakerDiarization, OfflineSpeakerDiarizationConfig,
    OfflineSpeakerSegmentationModelConfig, OfflineSpeakerSegmentationPyannoteModelConfig,
    OfflineTransducerModelConfig, SpeakerEmbeddingExtractorConfig,
};

use crate::audio::TARGET_SAMPLE_RATE;
use crate::error::AppError;
use crate::stt::{clean_and_filter_segment, SttEngine, TranscribeOptions, TranscriptSegment};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SherpaModelLayout {
    Transducer {
        encoder: PathBuf,
        decoder: PathBuf,
        joiner: PathBuf,
        tokens: PathBuf,
        model_type: Option<String>,
    },
    SenseVoice {
        model: PathBuf,
        tokens: PathBuf,
    },
}

/// Inspects a Sherpa-ONNX model directory and resolves transducer (Parakeet TDT) or SenseVoice files.
pub fn detect_sherpa_layout(model_dir: &Path) -> Result<SherpaModelLayout, AppError> {
    if !model_dir.is_dir() {
        return Err(AppError::Model(format!(
            "Los modelos Sherpa-ONNX deben apuntar a una carpeta extraída ({}).",
            model_dir.display()
        )));
    }

    let mut files = Vec::new();
    collect_files(model_dir, &mut files)?;

    let tokens = files
        .iter()
        .find(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.eq_ignore_ascii_case("tokens.txt"))
                .unwrap_or(false)
        })
        .cloned()
        .ok_or_else(|| {
            AppError::Model(format!(
                "No se encontró 'tokens.txt' dentro de {}.",
                model_dir.display()
            ))
        })?;

    let pick_onnx = |prefix: &str| -> Option<PathBuf> {
        let mut matches: Vec<&PathBuf> = files
            .iter()
            .filter(|p| {
                let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
                    return false;
                };
                let lower = name.to_ascii_lowercase();
                lower.starts_with(prefix) && lower.ends_with(".onnx")
            })
            .collect();
        // Prefer int8 quantized file if multiple variants exist.
        matches.sort_by_key(|p| {
            let name = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            if name.contains("int8") {
                0
            } else {
                1
            }
        });
        matches.first().map(|p| (*p).clone())
    };

    if let (Some(encoder), Some(decoder), Some(joiner)) =
        (pick_onnx("encoder"), pick_onnx("decoder"), pick_onnx("joiner"))
    {
        let dir_lower = model_dir.to_string_lossy().to_ascii_lowercase();
        let model_type = if dir_lower.contains("parakeet") || dir_lower.contains("nemo") {
            Some("nemo_transducer".to_string())
        } else {
            None
        };

        return Ok(SherpaModelLayout::Transducer {
            encoder,
            decoder,
            joiner,
            tokens,
            model_type,
        });
    }

    if let Some(model) = pick_onnx("model") {
        return Ok(SherpaModelLayout::SenseVoice { model, tokens });
    }

    Err(AppError::Model(format!(
        "No se reconocieron archivos ONNX válidos (Parakeet TDT o SenseVoice) en {}.",
        model_dir.display()
    )))
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), AppError> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_file() {
            out.push(path);
        } else if path.is_dir() {
            collect_files(&path, out)?;
        }
    }
    Ok(())
}

/// Second pluggable STT backend powered by `sherpa-onnx` (Parakeet TDT 0.6B v3, SenseVoice).
pub struct SherpaEngine {
    recognizer: Option<OfflineRecognizer>,
    loaded_path: Option<PathBuf>,
}

impl Default for SherpaEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl SherpaEngine {
    pub fn new() -> Self {
        Self {
            recognizer: None,
            loaded_path: None,
        }
    }
}

impl SttEngine for SherpaEngine {
    fn engine_id(&self) -> &'static str {
        "sherpa-onnx"
    }

    fn is_loaded(&self) -> bool {
        self.recognizer.is_some()
    }

    fn loaded_model_path(&self) -> Option<&Path> {
        self.loaded_path.as_deref()
    }

    fn load_model(&mut self, model_path: &Path, _use_gpu: bool) -> Result<(), AppError> {
        self.unload_model();
        let layout = detect_sherpa_layout(model_path)?;

        let threads = std::thread::available_parallelism()
            .map(|n| n.get().min(8) as i32)
            .unwrap_or(4);

        let mut model_config = OfflineModelConfig {
            num_threads: threads,
            debug: false,
            provider: Some("cpu".to_string()),
            ..OfflineModelConfig::default()
        };

        match layout {
            SherpaModelLayout::Transducer {
                encoder,
                decoder,
                joiner,
                tokens,
                model_type,
            } => {
                model_config.transducer = OfflineTransducerModelConfig {
                    encoder: Some(encoder.to_string_lossy().into_owned()),
                    decoder: Some(decoder.to_string_lossy().into_owned()),
                    joiner: Some(joiner.to_string_lossy().into_owned()),
                };
                model_config.tokens = Some(tokens.to_string_lossy().into_owned());
                model_config.model_type = model_type;
            }
            SherpaModelLayout::SenseVoice { model, tokens } => {
                model_config.sense_voice = OfflineSenseVoiceModelConfig {
                    model: Some(model.to_string_lossy().into_owned()),
                    language: Some("auto".to_string()),
                    use_itn: true,
                };
                model_config.tokens = Some(tokens.to_string_lossy().into_owned());
            }
        }

        let config = OfflineRecognizerConfig {
            model_config,
            decoding_method: Some("greedy_search".to_string()),
            ..OfflineRecognizerConfig::default()
        };

        let recognizer = OfflineRecognizer::create(&config).ok_or_else(|| {
            AppError::Stt(format!(
                "No se pudo inicializar el motor Sherpa-ONNX desde {}.",
                model_path.display()
            ))
        })?;

        self.recognizer = Some(recognizer);
        self.loaded_path = Some(model_path.to_path_buf());
        Ok(())
    }

    fn unload_model(&mut self) {
        self.recognizer = None;
        self.loaded_path = None;
    }

    fn transcribe_segment(
        &mut self,
        samples_16k: &[f32],
        offset_ms: u64,
        _options: &TranscribeOptions,
    ) -> Result<Vec<TranscriptSegment>, AppError> {
        if samples_16k.is_empty() {
            return Ok(Vec::new());
        }

        let recognizer = self.recognizer.as_ref().ok_or_else(|| {
            AppError::Stt("No hay ningún modelo Sherpa-ONNX cargado en memoria.".to_string())
        })?;

        let stream = recognizer.create_stream();
        stream.accept_waveform(TARGET_SAMPLE_RATE as i32, samples_16k);
        recognizer.decode(&stream);

        let duration_ms = ((samples_16k.len() as u64) * 1_000) / u64::from(TARGET_SAMPLE_RATE);
        let Some(res) = stream.get_result() else {
            return Ok(Vec::new());
        };

        let Some(cleaned) = clean_and_filter_segment(&res.text) else {
            return Ok(Vec::new());
        };

        Ok(vec![TranscriptSegment {
            start_ms: offset_ms,
            end_ms: offset_ms.saturating_add(duration_ms).max(offset_ms + 1),
            text: cleaned,
        }])
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiarizedSpan {
    pub start_ms: u64,
    pub end_ms: u64,
    pub speaker_id: i32,
}

/// Optional offline speaker diarizer over `sherpa-onnx` (`Pyannote` + `3D-Speaker`).
pub struct SherpaDiarizer {
    inner: OfflineSpeakerDiarization,
}

impl SherpaDiarizer {
    pub fn load(
        segmentation_path: &Path,
        embedding_onnx: &Path,
        clustering_threshold: f32,
    ) -> Result<Self, AppError> {
        let seg_onnx = resolve_segmentation_onnx(segmentation_path)?;
        if !embedding_onnx.is_file() {
            return Err(AppError::Model(format!(
                "No se encontró el modelo de embeddings de hablante en {}.",
                embedding_onnx.display()
            )));
        }

        let config = OfflineSpeakerDiarizationConfig {
            segmentation: OfflineSpeakerSegmentationModelConfig {
                pyannote: OfflineSpeakerSegmentationPyannoteModelConfig {
                    model: Some(seg_onnx.to_string_lossy().into_owned()),
                    window_shift_ratio: 0.1,
                },
                num_threads: 2,
                debug: false,
                provider: Some("cpu".to_string()),
            },
            embedding: SpeakerEmbeddingExtractorConfig {
                model: Some(embedding_onnx.to_string_lossy().into_owned()),
                num_threads: 2,
                debug: false,
                provider: Some("cpu".to_string()),
            },
            clustering: FastClusteringConfig {
                num_clusters: -1,
                threshold: clustering_threshold,
                compute_confidence: false,
            },
            min_duration_on: 0.25,
            min_duration_off: 0.4,
        };

        let inner = OfflineSpeakerDiarization::create(&config).ok_or_else(|| {
            AppError::Stt("No se pudo inicializar el diarizador de hablantes Sherpa-ONNX.".to_string())
        })?;

        Ok(Self { inner })
    }

    pub fn diarize(&self, samples_16k: &[f32]) -> Vec<DiarizedSpan> {
        if samples_16k.len() < 8_000 {
            return Vec::new();
        }
        let Some(result) = self.inner.process(samples_16k) else {
            return Vec::new();
        };
        result
            .sort_by_start_time()
            .into_iter()
            .map(|seg| DiarizedSpan {
                start_ms: (seg.start.max(0.0) * 1_000.0).round() as u64,
                end_ms: (seg.end.max(0.0) * 1_000.0).round() as u64,
                speaker_id: seg.speaker,
            })
            .collect()
    }
}

fn resolve_segmentation_onnx(path: &Path) -> Result<PathBuf, AppError> {
    if path.is_file() {
        return Ok(path.to_path_buf());
    }
    if path.is_dir() {
        let mut files = Vec::new();
        collect_files(path, &mut files)?;
        if let Some(found) = files.iter().find(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.eq_ignore_ascii_case("model.int8.onnx"))
                .unwrap_or(false)
        }) {
            return Ok(found.clone());
        }
        if let Some(found) = files.iter().find(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("onnx"))
                .unwrap_or(false)
        }) {
            return Ok(found.clone());
        }
    }
    Err(AppError::Model(format!(
        "No se encontró el archivo ONNX de segmentación Pyannote en {}.",
        path.display()
    )))
}

/// Resolves the best matching `"Hablante N"` label for `[start_ms, end_ms]` by maximum temporal overlap.
pub fn resolve_speaker_label(
    spans: &[DiarizedSpan],
    start_ms: u64,
    end_ms: u64,
    fallback: &str,
) -> String {
    let mut best_speaker: Option<i32> = None;
    let mut best_overlap = 0_u64;

    for span in spans {
        let overlap_start = start_ms.max(span.start_ms);
        let overlap_end = end_ms.min(span.end_ms);
        if overlap_end > overlap_start {
            let overlap = overlap_end - overlap_start;
            if overlap > best_overlap {
                best_overlap = overlap;
                best_speaker = Some(span.speaker_id);
            }
        }
    }

    match best_speaker {
        Some(id) if id >= 0 => format!("Hablante {}", id + 1),
        _ => fallback.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_parakeet_tdt_and_sensevoice_directory_layouts() {
        let dir = std::env::temp_dir().join(format!(
            "transcriptor_sherpa_layout_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        let parakeet_dir = dir.join("sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8");
        std::fs::create_dir_all(&parakeet_dir).expect("parakeet dir");
        std::fs::write(parakeet_dir.join("encoder.int8.onnx"), b"").expect("encoder");
        std::fs::write(parakeet_dir.join("decoder.int8.onnx"), b"").expect("decoder");
        std::fs::write(parakeet_dir.join("joiner.int8.onnx"), b"").expect("joiner");
        std::fs::write(parakeet_dir.join("tokens.txt"), b"").expect("tokens");

        let layout = detect_sherpa_layout(&parakeet_dir).expect("parakeet detected");
        match layout {
            SherpaModelLayout::Transducer { model_type, .. } => {
                assert_eq!(model_type.as_deref(), Some("nemo_transducer"));
            }
            _ => panic!("expected Transducer layout"),
        }

        let sv_dir = dir.join("sensevoice-int8");
        std::fs::create_dir_all(&sv_dir).expect("sv dir");
        std::fs::write(sv_dir.join("model.int8.onnx"), b"").expect("model");
        std::fs::write(sv_dir.join("tokens.txt"), b"").expect("tokens");

        let sv_layout = detect_sherpa_layout(&sv_dir).expect("sensevoice detected");
        assert!(matches!(sv_layout, SherpaModelLayout::SenseVoice { .. }));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolves_speaker_label_by_maximum_overlap() {
        let spans = vec![
            DiarizedSpan {
                start_ms: 0,
                end_ms: 1_200,
                speaker_id: 0,
            },
            DiarizedSpan {
                start_ms: 1_200,
                end_ms: 3_500,
                speaker_id: 1,
            },
        ];

        assert_eq!(
            resolve_speaker_label(&spans, 1_100, 2_800, "Interlocutores"),
            "Hablante 2"
        );
        assert_eq!(
            resolve_speaker_label(&spans, 4_000, 5_000, "Interlocutores"),
            "Interlocutores"
        );
    }
}

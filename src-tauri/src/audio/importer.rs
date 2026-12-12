use std::fs::File;
use std::path::Path;
use std::time::Instant;

use serde::Serialize;
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::codecs::CodecParameters;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::probe::{Hint, Probe};
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;

use crate::audio::resampler::{downmix_interleaved_to_mono, AudioResampler};
use crate::audio::vad::{SileroVad, SpeechSegment, VadConfig};
use crate::audio::TARGET_SAMPLE_RATE;
use crate::error::AppError;
use crate::models::ModelEngine;
use crate::stt::sherpa_engine::{resolve_speaker_label, DiarizedSpan, SherpaDiarizer};
use crate::stt::{create_engine_for_model, TranscribeOptions};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedTranscriptSegment {
    pub start_ms: u64,
    pub end_ms: u64,
    pub speaker_label: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedTranscriptionResult {
    pub file_path: String,
    pub model_id: String,
    pub engine_id: String,
    pub language: String,
    pub duration_ms: u64,
    pub processing_ms: u64,
    pub vad_segments_count: usize,
    pub diarization_used: bool,
    pub segments: Vec<ImportedTranscriptSegment>,
    pub full_text: String,
    pub session_id: Option<String>,
    pub audio_path: Option<String>,
}

/// Persists mono 16 kHz `f32` audio samples as a 16-bit PCM WAV file for synchronized playback.
pub fn write_mono_16k_wav(path: &Path, samples_16k: &[f32]) -> Result<(), AppError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }

    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: TARGET_SAMPLE_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };

    let mut writer = hound::WavWriter::create(path, spec).map_err(|err| {
        AppError::Audio(format!(
            "No se pudo crear el archivo WAV en '{}': {err}",
            path.display()
        ))
    })?;

    for &sample in samples_16k {
        let clamped = sample.clamp(-1.0, 1.0);
        let scaled = (clamped * f32::from(i16::MAX)).round() as i16;
        writer.write_sample(scaled).map_err(|err| {
            AppError::Audio(format!("Error escribiendo muestras WAV ({err})."))
        })?;
    }

    writer.finalize().map_err(|err| {
        AppError::Audio(format!("Error finalizando archivo WAV ({err})."))
    })?;
    Ok(())
}

/// Decodes any supported audio/video file (`.mp3`, `.wav`, `.m4a`, `.flac`, `.ogg`, `.mp4`, `.mkv`, etc.)
/// into 16 kHz mono `f32` samples using `symphonia` and `rubato`.
pub fn decode_media_to_16k_mono(path: &Path) -> Result<(Vec<f32>, u64), AppError> {
    if !path.is_file() {
        return Err(AppError::Audio(format!(
            "No se encontró el archivo multimedia en {}.",
            path.display()
        )));
    }

    let file = File::open(path)?;
    let mss = MediaSourceStream::new(Box::new(file), MediaSourceStreamOptions::default());

    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let probe: &Probe = symphonia::default::get_probe();
    let mut format = probe
        .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
        .map_err(|err| {
            AppError::Audio(format!(
                "No se pudo reconocer el formato de '{}': {err}",
                path.display()
            ))
        })?;

    let (track_id, audio_params) = format
        .tracks()
        .iter()
        .find_map(|t| match &t.codec_params {
            Some(CodecParameters::Audio(params)) => Some((t.id, params.clone())),
            _ => None,
        })
        .ok_or_else(|| {
            AppError::Audio(format!(
                "El archivo '{}' no contiene ninguna pista de audio compatible.",
                path.display()
            ))
        })?;

    // Symphonia reads Opus inside WebM/MKV (browser recordings) but cannot decode it:
    // hand the packets to libopus instead.
    if audio_params.codec == symphonia::core::codecs::audio::well_known::CODEC_ID_OPUS {
        return decode_opus_packets(&mut *format, track_id, &audio_params);
    }

    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&audio_params, &AudioDecoderOptions::default())
        .map_err(|err| {
            AppError::Audio(format!(
                "No se pudo inicializar el decodificador de audio ({err})."
            ))
        })?;

    let mut out_16k = Vec::new();
    let mut resampler: Option<AudioResampler> = None;

    loop {
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            Err(SymphoniaError::IoError(err))
                if err.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(SymphoniaError::ResetRequired) => {
                decoder.reset();
                continue;
            }
            Err(err) => {
                return Err(AppError::Audio(format!(
                    "Error leyendo paquetes de '{}': {err}",
                    path.display()
                )));
            }
        };

        if packet.track_id != track_id {
            continue;
        }

        let decoded = match decoder.decode(&packet) {
            Ok(buf) => buf,
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(SymphoniaError::IoError(_)) => break,
            Err(err) => {
                return Err(AppError::Audio(format!(
                    "Error decodificando audio ({err})."
                )));
            }
        };

        let frames = decoded.frames();
        if frames == 0 {
            continue;
        }

        let spec = decoded.spec();
        let sample_rate = spec.rate();
        let channels = spec.channels().count().max(1);

        let mut interleaved = vec![0.0_f32; frames * channels];
        decoded.copy_to_slice_interleaved(&mut interleaved);
        let mono = downmix_interleaved_to_mono(&interleaved, channels);

        let needs_new = resampler
            .as_ref()
            .map(|r| r.input_rate() != sample_rate)
            .unwrap_or(true);
        if needs_new {
            if let Some(prev) = resampler.as_mut() {
                out_16k.extend(prev.flush()?);
            }
            resampler = Some(AudioResampler::new(sample_rate)?);
        }

        if let Some(active) = resampler.as_mut() {
            out_16k.extend(active.process_mono(&mono)?);
        }
    }

    if let Some(active) = resampler.as_mut() {
        out_16k.extend(active.flush()?);
    }

    let duration_ms = ((out_16k.len() as u64) * 1_000) / u64::from(TARGET_SAMPLE_RATE);
    Ok((out_16k, duration_ms))
}

/// Decodes the Opus packets of a container Symphonia can demux (WebM, MKV) with libopus.
fn decode_opus_packets(
    format: &mut dyn symphonia::core::formats::FormatReader,
    track_id: u32,
    params: &symphonia::core::codecs::audio::AudioCodecParameters,
) -> Result<(Vec<f32>, u64), AppError> {
    let channels = params.channels.as_ref().map(|c| c.count()).unwrap_or(1).clamp(1, 2);
    let mut decoder = opus::Decoder::new(
        TARGET_SAMPLE_RATE,
        if channels == 2 { opus::Channels::Stereo } else { opus::Channels::Mono },
    )
    .map_err(|err| AppError::Audio(format!("No se pudo iniciar el decodificador Opus ({err}).")))?;
    // OpusHead (when present) carries the encoder delay at bytes 10..12, in 48 kHz samples.
    let pre_skip = params
        .extra_data
        .as_deref()
        .filter(|d| d.starts_with(b"OpusHead") && d.len() >= 12)
        .map(|d| usize::from(u16::from_le_bytes([d[10], d[11]])))
        .unwrap_or(0);
    let mut out: Vec<f32> = Vec::new();
    let mut buf = vec![0_f32; 5_760 * 2];
    loop {
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(SymphoniaError::IoError(err)) if err.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(err) => return Err(AppError::Audio(format!("Error leyendo el audio Opus ({err})."))),
        };
        if packet.track_id != track_id {
            continue;
        }
        if let Ok(n) = decoder.decode_float(&packet.data, &mut buf, false) {
            if channels == 2 {
                out.extend(buf[..n * 2].as_chunks::<2>().0.iter().map(|c| (c[0] + c[1]) * 0.5));
            } else {
                out.extend_from_slice(&buf[..n]);
            }
        }
    }
    let skip = pre_skip * TARGET_SAMPLE_RATE as usize / 48_000;
    if skip < out.len() {
        out.drain(..skip);
    }
    let duration_ms = (out.len() as u64 * 1_000) / u64::from(TARGET_SAMPLE_RATE);
    Ok((out, duration_ms))
}

/// Transcribes one stretch of an already decoded recording (used to fill the gaps left
/// when live transcription was stopped). Timestamps are shifted by `offset_ms`.
pub fn transcribe_samples_range(
    samples_16k: Vec<f32>,
    offset_ms: u64,
    engine: &mut dyn crate::stt::SttEngine,
    vad_model_path: Option<&Path>,
    options: &TranscribeOptions,
    vad_config: &VadConfig,
) -> Result<Vec<ImportedTranscriptSegment>, AppError> {
    if samples_16k.is_empty() {
        return Ok(Vec::new());
    }
    let duration_ms = (samples_16k.len() as u64 * 1_000) / u64::from(TARGET_SAMPLE_RATE);
    let chunks: Vec<SpeechSegment> = if let Some(vad_path) = vad_model_path {
        SileroVad::load(vad_path)?.segment_audio(&samples_16k, vad_config)?
    } else {
        vec![SpeechSegment { start_ms: 0, end_ms: duration_ms, samples: samples_16k }]
    };
    let mut out = Vec::new();
    for chunk in chunks {
        for seg in engine.transcribe_segment(&chunk.samples, chunk.start_ms + offset_ms, options)? {
            out.push(ImportedTranscriptSegment {
                start_ms: seg.start_ms,
                end_ms: seg.end_ms,
                speaker_label: String::new(),
                text: seg.text,
            });
        }
    }
    out.sort_by_key(|s| s.start_ms);
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
pub fn transcribe_media_file(
    media_path: &Path,
    model_id: &str,
    model_engine: ModelEngine,
    model_path: &Path,
    vad_model_path: Option<&Path>,
    diarizer: Option<&SherpaDiarizer>,
    options: &TranscribeOptions,
    vad_config: &VadConfig,
    save_audio: Option<&crate::audio::codec::AudioOutput>,
) -> Result<ImportedTranscriptionResult, AppError> {
    let started = Instant::now();
    let (samples_16k, duration_ms) = crate::audio::codec::decode_audio_file(media_path)?;

    if samples_16k.is_empty() {
        return Ok(ImportedTranscriptionResult {
            file_path: media_path.to_string_lossy().into_owned(),
            model_id: model_id.to_string(),
            engine_id: model_engine.as_hardware_label().to_string(),
            language: options.language.clone(),
            duration_ms: 0,
            processing_ms: started.elapsed().as_millis() as u64,
            vad_segments_count: 0,
            diarization_used: false,
            segments: Vec::new(),
            full_text: String::new(),
            session_id: None,
            audio_path: None,
        });
    }

    let saved_audio_path = match save_audio {
        Some(out) => {
            let mut sink =
                crate::audio::codec::AudioSink::create(&out.live_path(), out.live_format(), out.bitrate_kbps)?;
            for block in samples_16k.chunks(TARGET_SAMPLE_RATE as usize) {
                sink.write(block)?;
            }
            sink.finish()?;
            out.finalize()?;
            Some(out.path.to_string_lossy().into_owned())
        }
        None => None,
    };

    let diarized_spans: Vec<DiarizedSpan> = if let Some(d) = diarizer {
        d.diarize(&samples_16k)
    } else {
        Vec::new()
    };
    let diarization_used = diarizer.is_some() && !diarized_spans.is_empty();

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
    let mut engine = create_engine_for_model(model_engine, model_path, options.use_gpu)?;
    let engine_id = engine.engine_id().to_string();

    let mut segments = Vec::new();
    for chunk in speech_chunks {
        let raw_segs = engine.transcribe_segment(&chunk.samples, chunk.start_ms, options)?;
        for seg in raw_segs {
            // Without diarization there is nobody to tell apart: no label at all.
            let speaker_label = if diarization_used {
                resolve_speaker_label(&diarized_spans, seg.start_ms, seg.end_ms, "")
            } else {
                String::new()
            };
            segments.push(ImportedTranscriptSegment {
                start_ms: seg.start_ms,
                end_ms: seg.end_ms,
                speaker_label,
                text: seg.text,
            });
        }
    }

    segments.sort_by_key(|s| s.start_ms);
    let full_text = segments
        .iter()
        .map(|s| s.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");

    Ok(ImportedTranscriptionResult {
        file_path: media_path.to_string_lossy().into_owned(),
        model_id: model_id.to_string(),
        engine_id,
        language: options.language.clone(),
        duration_ms,
        processing_ms: started.elapsed().as_millis() as u64,
        vad_segments_count,
        diarization_used,
        segments,
        full_text,
        session_id: None,
        audio_path: saved_audio_path,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_spanish_fixture_via_symphonia_to_16khz_mono() {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join("spanish_test.wav");
        assert!(fixture.is_file());

        let (samples, duration_ms) =
            decode_media_to_16k_mono(&fixture).expect("symphonia decodes wav");

        assert!(
            samples.len() > 140_000,
            "expected ~153k samples, got {}",
            samples.len()
        );
        assert!((8_500..=11_000).contains(&duration_ms));
        assert!(samples.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
    }
}

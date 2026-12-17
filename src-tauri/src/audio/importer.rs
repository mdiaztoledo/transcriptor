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

/// Length of a media file read from its headers only (no decoding), when the container
/// states it. Returns `None` for streams without a declared length.
pub fn probe_duration_ms(path: &Path) -> Option<u64> {
    let file = File::open(path).ok()?;
    let mss = MediaSourceStream::new(Box::new(file), MediaSourceStreamOptions::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let format = symphonia::default::get_probe()
        .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
        .ok()?;
    format.tracks().iter().find_map(|t| {
        let Some(CodecParameters::Audio(params)) = &t.codec_params else { return None };
        let rate = u64::from(params.sample_rate?);
        let frames = t.num_frames?;
        (rate > 0 && frames > 0).then(|| frames * 1_000 / rate)
    })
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
#[allow(clippy::too_many_arguments)]
pub fn transcribe_samples_range(
    samples_16k: Vec<f32>,
    offset_ms: u64,
    engine: &mut dyn crate::stt::SttEngine,
    vad_model_path: Option<&Path>,
    options: &TranscribeOptions,
    vad_config: &VadConfig,
    cancel: Option<&crate::jobs::CancelFlag>,
    // Called with the milliseconds of this range done so far.
    mut on_progress: Option<&mut dyn FnMut(u64)>,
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
        if let Some(c) = cancel {
            c.check()?;
        }
        let chunk_end = chunk.end_ms;
        for seg in engine.transcribe_segment(&chunk.samples, chunk.start_ms + offset_ms, options)? {
            out.push(ImportedTranscriptSegment {
                start_ms: seg.start_ms,
                end_ms: seg.end_ms,
                speaker_label: String::new(),
                text: seg.text,
            });
        }
        if let Some(f) = on_progress.as_deref_mut() {
            f(chunk_end.min(duration_ms));
        }
    }
    out.sort_by_key(|s| s.start_ms);
    Ok(out)
}

/// Transcribes the speech fragments with `engine`, reporting progress and calling
/// `between` (pause/cancel hook) before each fragment.
#[allow(clippy::too_many_arguments)]
fn transcribe_chunks(
    engine: &mut Box<dyn crate::stt::SttEngine>,
    speech_chunks: Vec<SpeechSegment>,
    speech_total_ms: u64,
    diarization_used: bool,
    diarized_spans: &[DiarizedSpan],
    options: &TranscribeOptions,
    mut progress: Option<&mut crate::jobs::JobTracker>,
    mut between: Option<&mut BetweenFragments<'_>>,
) -> Result<Vec<ImportedTranscriptSegment>, AppError> {
    if let Some(p) = progress.as_deref_mut() {
        p.cancel.check()?;
        p.transcription_starts();
        p.transcribing(0, speech_total_ms);
    }
    let mut segments = Vec::new();
    let mut done_ms = 0_u64;
    for chunk in speech_chunks {
        if let Some(p) = progress.as_deref() {
            p.cancel.check()?;
        }
        if let Some(b) = between.as_mut() {
            b(engine)?;
        }
        let chunk_ms = chunk.end_ms.saturating_sub(chunk.start_ms);
        let raw_segs = engine.transcribe_segment(&chunk.samples, chunk.start_ms, options)?;
        for seg in raw_segs {
            // Without diarization there is nobody to tell apart: no label at all.
            let speaker_label = if diarization_used {
                resolve_speaker_label(diarized_spans, seg.start_ms, seg.end_ms, "")
            } else {
                String::new()
            };
            segments.push(ImportedTranscriptSegment { start_ms: seg.start_ms, end_ms: seg.end_ms, speaker_label, text: seg.text });
        }
        done_ms = done_ms.saturating_add(chunk_ms);
        if let Some(p) = progress.as_deref() {
            p.transcribing(done_ms, speech_total_ms);
        }
    }
    Ok(segments)
}

/// How the original audio of an import is kept.
#[derive(Debug, Clone)]
pub enum KeepAudio {
    /// Do not keep the audio.
    No,
    /// Copy the file as it is (any format), byte for byte, into this folder.
    Original(std::path::PathBuf),
    /// Convert it to the format and bitrate chosen in Settings.
    Optimised(crate::audio::codec::AudioOutput),
}

/// Where the transcription engine comes from, and what to do between fragments.
/// The job queue gives its shared engine (so a recording can reuse it) and a hook that
/// waits while the queue is paused.
/// The hook called before each fragment: may wait, and may stop the job with an error.
pub type BetweenFragments<'a> = dyn FnMut(&mut Box<dyn crate::stt::SttEngine>) -> Result<(), AppError> + 'a;

pub struct EngineSource<'a> {
    /// Gives the engine; called once, after the audio is decoded and analysed.
    pub take: &'a mut dyn FnMut() -> Result<Box<dyn crate::stt::SttEngine>, AppError>,
    /// Called between fragments with the engine: may wait (pause) or hand the engine
    /// over and get it back. Returns an error to stop (cancel).
    pub between: &'a mut BetweenFragments<'a>,
    /// Receives the engine back when the job ends (done, failed or cancelled).
    pub give_back: &'a mut dyn FnMut(Box<dyn crate::stt::SttEngine>),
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
    keep: &KeepAudio,
    progress: Option<&mut crate::jobs::JobTracker>,
) -> Result<ImportedTranscriptionResult, AppError> {
    transcribe_media_file_with(media_path, model_id, model_engine, model_path, vad_model_path, diarizer, options, vad_config, keep, progress, None)
}

/// Like `transcribe_media_file`, with the engine (and the pauses) handled by `source`.
#[allow(clippy::too_many_arguments)]
pub fn transcribe_media_file_with(
    media_path: &Path,
    model_id: &str,
    model_engine: ModelEngine,
    model_path: &Path,
    vad_model_path: Option<&Path>,
    diarizer: Option<&SherpaDiarizer>,
    options: &TranscribeOptions,
    vad_config: &VadConfig,
    keep: &KeepAudio,
    mut progress: Option<&mut crate::jobs::JobTracker>,
    mut source: Option<EngineSource<'_>>,
) -> Result<ImportedTranscriptionResult, AppError> {
    let started = Instant::now();
    if let Some(p) = progress.as_deref() {
        p.cancel.check()?;
        p.reading_audio();
    }
    let (samples_16k, duration_ms) = crate::audio::codec::decode_audio_file(media_path)?;
    if let Some(p) = progress.as_deref_mut() {
        p.cancel.check()?;
        p.audio_known(duration_ms);
    }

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

    if let Some(p) = progress.as_deref() {
        p.analysing();
    }
    let diarized_spans: Vec<DiarizedSpan> = if let Some(d) = diarizer {
        d.diarize(&samples_16k)
    } else {
        Vec::new()
    };
    let diarization_used = diarizer.is_some() && !diarized_spans.is_empty();
    if let Some(p) = progress.as_deref() {
        p.cancel.check()?;
    }

    let speech_chunks: Vec<SpeechSegment> = if let Some(vad_path) = vad_model_path {
        let mut vad = SileroVad::load(vad_path)?;
        // Long audios take minutes to scan: the bar follows the scan, and a cancel or a
        // closing app is honoured during it too.
        let tracker = progress.as_deref();
        vad.segment_audio_with_progress(&samples_16k, vad_config, &mut |share| {
            if let Some(p) = tracker {
                p.cancel.check()?;
                p.analysing_at(share);
            }
            Ok(())
        })?
    } else {
        vec![SpeechSegment { start_ms: 0, end_ms: duration_ms, samples: samples_16k.clone() }]
    };
    // Silence is skipped, so only speech counts for the forecast and the progress bar.
    let speech_total_ms: u64 = speech_chunks.iter().map(|c| c.end_ms.saturating_sub(c.start_ms)).sum();

    let vad_segments_count = speech_chunks.len();
    let (mut engine, mut between, give_back) = match source.take() {
        Some(src) => ((src.take)()?, Some(src.between), Some(src.give_back)),
        None => (create_engine_for_model(model_engine, model_path, options.use_gpu)?, None, None),
    };
    let engine_id = engine.engine_id().to_string();
    let outcome = transcribe_chunks(
        &mut engine,
        speech_chunks,
        speech_total_ms,
        diarization_used,
        &diarized_spans,
        options,
        progress.as_deref_mut(),
        between.as_mut().map(|b| &mut **b as &mut (dyn FnMut(&mut Box<dyn crate::stt::SttEngine>) -> Result<(), AppError> + '_)),
    );
    if let Some(give) = give_back {
        give(engine);
    }
    let mut segments = outcome?;
    // Written only now that the transcription worked: a cancelled or failed job must not
    // leave an orphan audio file behind.
    if let Some(p) = progress.as_deref() {
        p.cancel.check()?;
        p.saving();
    }
    let saved_audio_path = match keep {
        KeepAudio::No => None,
        KeepAudio::Original(dir) => {
            std::fs::create_dir_all(dir)?;
            let ext = media_path
                .extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_else(|| "audio".to_string());
            let dest = dir.join(format!("{}.{ext}", uuid::Uuid::new_v4()));
            std::fs::copy(media_path, &dest)?;
            Some(dest.to_string_lossy().into_owned())
        }
        KeepAudio::Optimised(out) => {
            let mut sink =
                crate::audio::codec::AudioSink::create(&out.live_path(), out.live_format(), out.bitrate_kbps)?;
            for block in samples_16k.chunks(TARGET_SAMPLE_RATE as usize) {
                sink.write(block)?;
            }
            sink.finish()?;
            out.finalize()?;
            Some(out.path.to_string_lossy().into_owned())
        }
    };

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
    fn duration_is_read_from_the_header_without_decoding() {
        let dir = std::env::temp_dir().join(format!("tr-probe-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let wav = dir.join("tone.wav");
        let spec = hound::WavSpec { channels: 1, sample_rate: 16_000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut w = hound::WavWriter::create(&wav, spec).unwrap();
        for i in 0..32_000 {
            w.write_sample(((i % 100) as i16) * 50).unwrap();
        }
        w.finalize().unwrap();
        let ms = probe_duration_ms(&wav).expect("a WAV states its length");
        assert!((1_990..=2_010).contains(&ms), "got {ms}");
        assert_eq!(probe_duration_ms(&dir.join("missing.wav")), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn real_models() -> Option<(std::path::PathBuf, std::path::PathBuf)> {
        let base = std::path::PathBuf::from(std::env::var("LOCALAPPDATA").ok()?).join("com.transcriptor.app").join("models");
        let (vad, tiny) = (base.join("silero_vad.onnx"), base.join("ggml-tiny.bin"));
        (vad.is_file() && tiny.is_file()).then_some((vad, tiny))
    }

    fn run_import(keep: &KeepAudio, tracker: &mut crate::jobs::JobTracker) -> Result<ImportedTranscriptionResult, AppError> {
        let (vad, tiny) = real_models().expect("whisper-tiny and silero downloaded by the app");
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join("spanish_test.wav");
        transcribe_media_file(
            &fixture,
            "whisper-tiny",
            ModelEngine::WhisperCpp,
            &tiny,
            Some(&vad),
            None,
            &TranscribeOptions { language: "es".into(), use_gpu: false, ..TranscribeOptions::default() },
            &VadConfig::default(),
            keep,
            Some(tracker),
        )
    }

    /// The bar of a long retranscription moves steadily: every progress report goes up
    /// and none of the gaps between them is a big jump (the bug: it stood still while the
    /// whole audio was scanned for speech, then jumped to the end).
    #[test]
    #[ignore = "needs whisper-tiny and silero VAD downloaded by the app"]
    fn a_long_retranscription_moves_steadily() {
        use crate::jobs::{CancelFlag, JobKind, JobTracker};
        let base = Path::new(&std::env::var("LOCALAPPDATA").unwrap_or_default()).join("com.transcriptor.app").join("models");
        let (tiny, vad) = (base.join("ggml-tiny.bin"), base.join("silero_vad.onnx"));
        if !tiny.is_file() || !vad.is_file() {
            return;
        }
        // ~3 minutes of speech with pauses, from the fixture repeated.
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join("spanish_test.wav");
        let one = crate::stt::whisper_engine::load_wav_as_16k_mono(&fixture).expect("fixture");
        let mut long = Vec::new();
        while long.len() < 16_000 * 180 {
            long.extend_from_slice(&one);
            long.extend(std::iter::repeat_n(0.0_f32, 16_000));
        }
        let dir = std::env::temp_dir().join(format!("tr-progress-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let wav = dir.join("long.wav");
        write_mono_16k_wav(&wav, &long).expect("wav");
        let mut t = JobTracker::new(None, "p".into(), JobKind::Retranscribe, "x".into(), None, CancelFlag::default());
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<f32>::new()));
        let seen2 = std::sync::Arc::clone(&seen);
        let mut take = || crate::stt::create_engine_for_model(ModelEngine::WhisperCpp, &tiny, false);
        let mut between = |_e: &mut Box<dyn crate::stt::SttEngine>| -> Result<(), AppError> { Ok(()) };
        let mut give_back = |_e: Box<dyn crate::stt::SttEngine>| {};
        let src = EngineSource { take: &mut take, between: &mut between, give_back: &mut give_back };
        t.set_observer(Box::new(move |f| {
            if let Ok(mut v) = seen2.lock() {
                v.push(f);
            }
        }));
        let r = transcribe_media_file_with(&wav, "whisper-tiny", ModelEngine::WhisperCpp, &tiny, Some(&vad), None,
            &TranscribeOptions { use_gpu: false, ..TranscribeOptions::default() }, &VadConfig::default(), &KeepAudio::No, Some(&mut t), Some(src)).expect("run");
        let v = seen.lock().map(|g| g.clone()).unwrap_or_default();
        let biggest = v.windows(2).map(|w| w[1] - w[0]).fold(0.0_f32, f32::max);
        println!("{} fragmentos · {} avisos de progreso · salto mayor {:.0} %", r.vad_segments_count, v.len(), biggest * 100.0);
        assert!(v.windows(2).all(|w| w[1] + 1e-6 >= w[0]), "the bar never goes back");
        assert!(v.len() >= 10, "it moves often, not twice");
        assert!(biggest <= 0.25, "no big jump at the end: {biggest}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Closing the app stops a running task at its next fragment, even when the queue is
    /// not paused (the old wait-only check let it run on to the end).
    #[test]
    #[ignore = "needs whisper-tiny and silero VAD downloaded by the app"]
    fn closing_the_app_stops_a_running_import_between_fragments() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        let base = Path::new(&std::env::var("LOCALAPPDATA").unwrap_or_default()).join("com.transcriptor.app").join("models");
        let tiny = base.join("ggml-tiny.bin");
        let vad = base.join("silero_vad.onnx");
        if !tiny.is_file() || !vad.is_file() {
            return;
        }
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join("spanish_test.wav");
        let ctl = crate::activity::QueueControl::default(); // NOT paused
        let closing = AtomicBool::new(false);
        let fragments = AtomicUsize::new(0);
        let mut take = || crate::stt::create_engine_for_model(ModelEngine::WhisperCpp, &tiny, false);
        let mut between = |_engine: &mut Box<dyn crate::stt::SttEngine>| -> Result<(), AppError> {
            let n = fragments.fetch_add(1, Ordering::SeqCst);
            if n == 1 {
                closing.store(true, Ordering::SeqCst);
            }
            if closing.load(Ordering::SeqCst) {
                return Err(AppError::Stt("Cancelado.".into()));
            }
            let _ = &ctl;
            Ok(())
        };
        let mut give_back = |_e: Box<dyn crate::stt::SttEngine>| {};
        let src = EngineSource { take: &mut take, between: &mut between, give_back: &mut give_back };
        let r = transcribe_media_file_with(
            &fixture,
            "whisper-tiny",
            ModelEngine::WhisperCpp,
            &tiny,
            Some(&vad),
            None,
            &TranscribeOptions { use_gpu: false, ..TranscribeOptions::default() },
            &VadConfig::default(),
            &KeepAudio::No,
            None,
            Some(src),
        );
        assert!(r.is_err(), "a closing app stops the import");
        println!("cierre: parada tras {} fragmentos", fragments.load(Ordering::SeqCst));
    }

    /// The queue's pause on a real model: the engine leaves memory while paused, comes
    /// back on resume, and the import still ends with the same text.
    /// `WHISPER_LOOP_MODEL` is ignored here; uses the app's tiny model and silero.
    #[test]
    #[ignore = "needs whisper-tiny and silero VAD downloaded by the app"]
    fn a_paused_import_frees_the_model_and_finishes_after_resume() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        let base = Path::new(&std::env::var("LOCALAPPDATA").unwrap_or_default()).join("com.transcriptor.app").join("models");
        let tiny = base.join("ggml-tiny.bin");
        let vad = base.join("silero_vad.onnx");
        if !tiny.is_file() || !vad.is_file() {
            return;
        }
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join("spanish_test.wav");
        let ctl = std::sync::Arc::new(crate::activity::QueueControl::default());
        let stop = AtomicBool::new(false);
        let loads = AtomicUsize::new(0);
        let pauses = AtomicUsize::new(0);
        let opts = TranscribeOptions { use_gpu: false, ..TranscribeOptions::default() };
        let mut take = || {
            loads.fetch_add(1, Ordering::SeqCst);
            crate::stt::create_engine_for_model(ModelEngine::WhisperCpp, &tiny, false)
        };
        let mut between = |engine: &mut Box<dyn crate::stt::SttEngine>| -> Result<(), AppError> {
            // Pause once, before the second fragment: the engine is released and reloaded.
            if pauses.fetch_add(1, Ordering::SeqCst) == 1 {
                ctl.set_paused(true);
                engine.unload_model();
                assert!(!engine.is_loaded(), "a paused queue has no model in memory");
                let resume = std::sync::Arc::clone(&ctl);
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(300));
                    resume.set_paused(false);
                });
                if !ctl.wait_while_waiting(&stop, &crate::jobs::CancelFlag::default()) {
                    return Err(AppError::Stt("Cancelado.".into()));
                }
                *engine = crate::stt::create_engine_for_model(ModelEngine::WhisperCpp, &tiny, false)?;
            }
            Ok(())
        };
        let mut give_back = |_e: Box<dyn crate::stt::SttEngine>| {};
        let src = EngineSource { take: &mut take, between: &mut between, give_back: &mut give_back };
        let r = transcribe_media_file_with(
            &fixture,
            "whisper-tiny",
            ModelEngine::WhisperCpp,
            &tiny,
            Some(&vad),
            None,
            &opts,
            &VadConfig::default(),
            &KeepAudio::No,
            None,
            Some(src),
        )
        .expect("the paused import finishes");
        assert!(loads.load(Ordering::SeqCst) >= 1);
        assert!(r.full_text.to_lowercase().contains("prueba"), "text after the pause: {}", r.full_text);
        println!("pausa real: {} fragmentos tras reanudar", r.segments.len());
    }

    #[test]
    #[ignore = "needs whisper-tiny and silero VAD downloaded by the app"]
    fn import_reports_ordered_phases_and_keeps_the_chosen_audio() {
        use crate::jobs::{CancelFlag, JobKind, JobTracker};
        let dir = std::env::temp_dir().join(format!("transcriptor_imp_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        for (name, keep) in [
            ("none", KeepAudio::No),
            ("original", KeepAudio::Original(dir.clone())),
            ("optimised", KeepAudio::Optimised(crate::audio::codec::AudioOutput::new(&dir, "opt", crate::audio::codec::AudioFormat::Opus, 24))),
        ] {
            let mut t = JobTracker::new(None, "j".into(), JobKind::Import, "spanish_test.wav".into(), Some(3.0), CancelFlag::default());
            let r = run_import(&keep, &mut t).expect("import");
            assert!(r.full_text.to_lowercase().contains("prueba"), "{name}: {}", r.full_text);
            let last = t.snapshot().expect("snapshot");
            assert!(last.fraction >= 0.97, "{name}: progress reached {}", last.fraction);
            match (name, &r.audio_path) {
                ("none", p) => assert!(p.is_none(), "no audio must be kept"),
                ("original", Some(p)) => {
                    assert!(p.ends_with(".wav"), "the original keeps its own format: {p}");
                    assert_eq!(std::fs::metadata(p).expect("meta").len(), std::fs::metadata(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/spanish_test.wav")).expect("m").len(), "byte for byte");
                }
                ("optimised", Some(p)) => {
                    assert!(p.ends_with("opt.opus"), "{p}");
                    let big = std::fs::metadata(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/spanish_test.wav")).expect("m").len();
                    assert!(std::fs::metadata(p).expect("meta").len() * 5 < big, "optimised must be much smaller");
                }
                (n, p) => panic!("{n}: unexpected {p:?}"),
            }
            println!("{name}: ok ({} fragmentos, progreso final {:.2})", r.segments.len(), last.fraction);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    #[ignore = "needs whisper-tiny and silero VAD downloaded by the app"]
    fn a_cancelled_import_leaves_no_audio_behind() {
        use crate::jobs::{CancelFlag, JobKind, JobTracker};
        let dir = std::env::temp_dir().join(format!("transcriptor_cancel_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let cancel = CancelFlag::default();
        cancel.cancel(); // cancelled before it starts: the first checkpoint must stop it
        let mut t = JobTracker::new(None, "j".into(), JobKind::Import, "x".into(), None, cancel);
        let keep = KeepAudio::Optimised(crate::audio::codec::AudioOutput::new(&dir, "never", crate::audio::codec::AudioFormat::Opus, 24));
        assert!(run_import(&keep, &mut t).is_err(), "a cancelled job must fail");
        assert_eq!(std::fs::read_dir(&dir).expect("read").count(), 0, "no file may be left in the audio folder");
        let _ = std::fs::remove_dir_all(dir);
    }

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

//! Audio formats for saved sessions.
//!
//! Sessions are recorded as 16 kHz mono (what the transcription models use), so a
//! compressed format loses nothing that matters for speech:
//!
//! | Format | Default setting | 90 min        |
//! | ------ | --------------- | ------------- |
//! | WAV    | 16 kHz mono PCM | ~165 MB       |
//! | FLAC   | lossless        | ~55-80 MB     |
//! | MP3    | 48 kbps         | ~32 MB        |
//! | Opus   | 24 kbps (VoIP)  | ~16 MB        |
//!
//! `AudioSink` writes any of them incrementally (the live recording never sits in
//! memory) and `decode_audio_file` reads them all back to 16 kHz mono `f32`.

use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use mp3lame_encoder::{Bitrate as Mp3Bitrate, Builder as Mp3Builder, FlushNoGap, MonoPcm, Quality as Mp3Quality};
use ogg::writing::{PacketWriteEndInfo, PacketWriter};
use opus::{Application, Bitrate as OpusBitrate, Channels, Decoder as OpusDecoder, Encoder as OpusEncoder};
use serde::{Deserialize, Serialize};

use crate::audio::TARGET_SAMPLE_RATE;
use crate::error::AppError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AudioFormat {
    Opus,
    Flac,
    Mp3,
    Wav,
}

impl AudioFormat {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "flac" => Self::Flac,
            "mp3" => Self::Mp3,
            "wav" => Self::Wav,
            _ => Self::Opus,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Opus => "opus",
            Self::Flac => "flac",
            Self::Mp3 => "mp3",
            Self::Wav => "wav",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Opus => "opus",
            Self::Flac => "flac",
            Self::Mp3 => "mp3",
            Self::Wav => "wav",
        }
    }

    pub fn from_path(path: &Path) -> Option<Self> {
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "opus" | "ogg" => Some(Self::Opus),
            "flac" => Some(Self::Flac),
            "mp3" => Some(Self::Mp3),
            "wav" => Some(Self::Wav),
            _ => None,
        }
    }

    /// Bitrate used when the user did not pick one (Opus/MP3 only).
    pub fn default_bitrate_kbps(self) -> u32 {
        match self {
            Self::Opus => 24,
            Self::Mp3 => 48,
            Self::Flac | Self::Wav => 0,
        }
    }
}

const OPUS_RATE: u32 = TARGET_SAMPLE_RATE; // Opus natively supports 16 kHz.
const OPUS_FRAME: usize = (OPUS_RATE as usize) / 50; // 20 ms
const OPUS_PRE_SKIP_SAMPLES: u16 = 312; // typical libopus look-ahead at 16 kHz (6.5 ms @ 48 kHz scaled)

fn audio_err(context: &str, err: impl std::fmt::Display) -> AppError {
    AppError::Audio(format!("{context}: {err}"))
}

fn f32_to_i16(v: f32) -> i16 {
    (v.clamp(-1.0, 1.0) * f32::from(i16::MAX)).round() as i16
}

enum Backend {
    Wav(hound::WavWriter<BufWriter<File>>),
    Opus {
        enc: Box<OpusEncoder>,
        ogg: PacketWriter<'static, BufWriter<File>>,
        serial: u32,
        pending: Vec<f32>,
        granule: u64,
        packet_buf: Vec<u8>,
    },
    /// FLAC and MP3 buffer their input in 16-bit PCM and encode when finished
    /// (FLAC needs the whole signal for its header; MP3 streams in blocks).
    Mp3 {
        enc: Box<mp3lame_encoder::Encoder>,
        out: BufWriter<File>,
        pending: Vec<i16>,
    },
    Flac {
        path: PathBuf,
        samples: Vec<i32>,
    },
}

/// Incremental audio writer for one session.
pub struct AudioSink {
    backend: Option<Backend>,
    format: AudioFormat,
    samples_written: u64,
}

impl AudioSink {
    pub fn create(path: &Path, format: AudioFormat, bitrate_kbps: u32) -> Result<Self, AppError> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let backend = match format {
            AudioFormat::Wav => {
                let spec = hound::WavSpec {
                    channels: 1,
                    sample_rate: TARGET_SAMPLE_RATE,
                    bits_per_sample: 16,
                    sample_format: hound::SampleFormat::Int,
                };
                Backend::Wav(
                    hound::WavWriter::create(path, spec).map_err(|e| audio_err("No se pudo crear el WAV", e))?,
                )
            }
            AudioFormat::Opus => {
                let mut enc = OpusEncoder::new(OPUS_RATE, Channels::Mono, Application::Voip)
                    .map_err(|e| audio_err("No se pudo iniciar el codificador Opus", e))?;
                let kbps = if bitrate_kbps == 0 { 24 } else { bitrate_kbps.clamp(8, 128) };
                enc.set_bitrate(OpusBitrate::Bits(i32::try_from(kbps * 1000).unwrap_or(24_000)))
                    .map_err(|e| audio_err("Bitrate Opus no válido", e))?;
                let _ = enc.set_vbr(true);
                let file = File::create(path)?;
                let mut ogg = PacketWriter::new(BufWriter::new(file));
                let serial = rand_serial();
                // OpusHead + OpusTags (RFC 7845).
                let mut head = Vec::with_capacity(19);
                head.extend_from_slice(b"OpusHead");
                head.push(1); // version
                head.push(1); // channels
                head.extend_from_slice(&OPUS_PRE_SKIP_SAMPLES.to_le_bytes());
                head.extend_from_slice(&OPUS_RATE.to_le_bytes()); // original input rate
                head.extend_from_slice(&0_i16.to_le_bytes()); // gain
                head.push(0); // channel mapping family
                ogg.write_packet(head, serial, PacketWriteEndInfo::EndPage, 0)
                    .map_err(|e| audio_err("No se pudo escribir la cabecera Opus", e))?;
                let vendor = b"Transcriptor";
                let mut tags = Vec::new();
                tags.extend_from_slice(b"OpusTags");
                tags.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
                tags.extend_from_slice(vendor);
                tags.extend_from_slice(&0_u32.to_le_bytes());
                ogg.write_packet(tags, serial, PacketWriteEndInfo::EndPage, 0)
                    .map_err(|e| audio_err("No se pudo escribir las etiquetas Opus", e))?;
                Backend::Opus {
                    enc: Box::new(enc),
                    ogg,
                    serial,
                    pending: Vec::with_capacity(OPUS_FRAME * 2),
                    granule: 0,
                    packet_buf: vec![0_u8; 4_000],
                }
            }
            AudioFormat::Mp3 => {
                let mut b = Mp3Builder::new().ok_or_else(|| AppError::Audio("No se pudo iniciar LAME.".to_string()))?;
                b.set_num_channels(1).map_err(|e| audio_err("MP3", format!("{e:?}")))?;
                b.set_sample_rate(TARGET_SAMPLE_RATE).map_err(|e| audio_err("MP3", format!("{e:?}")))?;
                let kbps = if bitrate_kbps == 0 { 48 } else { bitrate_kbps };
                b.set_brate(mp3_bitrate(kbps)).map_err(|e| audio_err("MP3", format!("{e:?}")))?;
                b.set_quality(Mp3Quality::Good).map_err(|e| audio_err("MP3", format!("{e:?}")))?;
                let enc = b.build().map_err(|e| audio_err("No se pudo crear el codificador MP3", format!("{e:?}")))?;
                Backend::Mp3 {
                    enc: Box::new(enc),
                    out: BufWriter::new(File::create(path)?),
                    pending: Vec::with_capacity(8_192),
                }
            }
            AudioFormat::Flac => Backend::Flac {
                path: path.to_path_buf(),
                samples: Vec::new(),
            },
        };
        Ok(Self {
            backend: Some(backend),
            format,
            samples_written: 0,
        })
    }

    pub fn format(&self) -> AudioFormat {
        self.format
    }

    pub fn duration_ms(&self) -> u64 {
        self.samples_written * 1_000 / u64::from(TARGET_SAMPLE_RATE)
    }

    /// Appends 16 kHz mono samples in `[-1, 1]`.
    pub fn write(&mut self, samples: &[f32]) -> Result<(), AppError> {
        self.samples_written += samples.len() as u64;
        let Some(backend) = self.backend.as_mut() else {
            return Ok(());
        };
        match backend {
            Backend::Wav(w) => {
                for &s in samples {
                    w.write_sample(f32_to_i16(s)).map_err(|e| audio_err("Error escribiendo el WAV", e))?;
                }
            }
            Backend::Opus {
                enc,
                ogg,
                serial,
                pending,
                granule,
                packet_buf,
            } => {
                pending.extend_from_slice(samples);
                let mut offset = 0;
                while pending.len() - offset >= OPUS_FRAME {
                    let frame = &pending[offset..offset + OPUS_FRAME];
                    let n = enc
                        .encode_float(frame, packet_buf)
                        .map_err(|e| audio_err("Error codificando Opus", e))?;
                    offset += OPUS_FRAME;
                    // Granule positions are always expressed at 48 kHz in Ogg Opus.
                    *granule += (OPUS_FRAME as u64) * 48_000 / u64::from(OPUS_RATE);
                    // Close an Ogg page every second. Packets only reach the file once
                    // their page is complete, so long pages would lose up to ~5 s on a
                    // crash; one page per second costs ~0.3 kbps.
                    let frames_per_page = u64::from(OPUS_RATE) / OPUS_FRAME as u64;
                    let packet_no = *granule / ((OPUS_FRAME as u64) * 48_000 / u64::from(OPUS_RATE));
                    let end = if packet_no.is_multiple_of(frames_per_page) {
                        PacketWriteEndInfo::EndPage
                    } else {
                        PacketWriteEndInfo::NormalPacket
                    };
                    ogg.write_packet(packet_buf[..n].to_vec(), *serial, end, *granule)
                        .map_err(|e| audio_err("Error escribiendo Opus", e))?;
                }
                pending.drain(..offset);
            }
            Backend::Mp3 { enc, out, pending } => {
                pending.extend(samples.iter().map(|&s| f32_to_i16(s)));
                if pending.len() >= 8_192 {
                    // LAME writes into the Vec's spare capacity: it must be reserved first.
                    let mut buf = Vec::with_capacity(mp3lame_encoder::max_required_buffer_size(pending.len()));
                    enc.encode_to_vec(MonoPcm(pending.as_slice()), &mut buf)
                        .map_err(|e| audio_err("Error codificando MP3", format!("{e:?}")))?;
                    out.write_all(&buf)?;
                    pending.clear();
                }
            }
            Backend::Flac { samples: acc, .. } => {
                acc.extend(samples.iter().map(|&s| i32::from(f32_to_i16(s))));
            }
        }
        Ok(())
    }

    /// Pushes buffered data to disk so a crash leaves a playable file (Opus/MP3/WAV).
    pub fn checkpoint(&mut self) {
        match self.backend.as_mut() {
            Some(Backend::Wav(w)) => {
                let _ = w.flush();
            }
            Some(Backend::Opus { ogg, .. }) => {
                let _ = ogg.inner_mut().flush();
            }
            Some(Backend::Mp3 { out, .. }) => {
                let _ = out.flush();
            }
            _ => {}
        }
    }

    /// Writes the trailing data and closes the file. Safe to call twice.
    pub fn finish(&mut self) -> Result<(), AppError> {
        let Some(backend) = self.backend.take() else {
            return Ok(());
        };
        match backend {
            Backend::Wav(w) => w.finalize().map_err(|e| audio_err("No se pudo cerrar el WAV", e))?,
            Backend::Opus {
                mut enc,
                mut ogg,
                serial,
                mut pending,
                mut granule,
                mut packet_buf,
            } => {
                let real_tail = pending.len() as u64;
                pending.resize(OPUS_FRAME, 0.0); // pad the last frame with silence
                let n = enc
                    .encode_float(&pending, &mut packet_buf)
                    .map_err(|e| audio_err("Error codificando Opus", e))?;
                granule += real_tail * 48_000 / u64::from(OPUS_RATE);
                ogg.write_packet(packet_buf[..n].to_vec(), serial, PacketWriteEndInfo::EndStream, granule)
                    .map_err(|e| audio_err("Error cerrando Opus", e))?;
                ogg.inner_mut().flush()?;
            }
            Backend::Mp3 { mut enc, mut out, pending } => {
                let mut buf = Vec::with_capacity(mp3lame_encoder::max_required_buffer_size(pending.len()) + 7_200);
                if !pending.is_empty() {
                    enc.encode_to_vec(MonoPcm(pending.as_slice()), &mut buf)
                        .map_err(|e| audio_err("Error codificando MP3", format!("{e:?}")))?;
                }
                enc.flush_to_vec::<FlushNoGap>(&mut buf)
                    .map_err(|e| audio_err("Error cerrando MP3", format!("{e:?}")))?;
                out.write_all(&buf)?;
                out.flush()?;
            }
            Backend::Flac { path, samples } => {
                encode_flac_file(&path, &samples)?;
            }
        }
        Ok(())
    }
}

impl Drop for AudioSink {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

fn rand_serial() -> u32 {
    let u = uuid::Uuid::new_v4();
    let b = u.as_bytes();
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

fn mp3_bitrate(kbps: u32) -> Mp3Bitrate {
    match kbps {
        0..=8 => Mp3Bitrate::Kbps8,
        9..=16 => Mp3Bitrate::Kbps16,
        17..=24 => Mp3Bitrate::Kbps24,
        25..=32 => Mp3Bitrate::Kbps32,
        33..=40 => Mp3Bitrate::Kbps40,
        41..=48 => Mp3Bitrate::Kbps48,
        49..=64 => Mp3Bitrate::Kbps64,
        65..=80 => Mp3Bitrate::Kbps80,
        81..=96 => Mp3Bitrate::Kbps96,
        97..=128 => Mp3Bitrate::Kbps128,
        _ => Mp3Bitrate::Kbps192,
    }
}

fn encode_flac_file(path: &Path, samples: &[i32]) -> Result<(), AppError> {
    use flacenc::bitsink::ByteSink;
    use flacenc::component::BitRepr;
    use flacenc::error::Verify;

    let config = flacenc::config::Encoder::default()
        .into_verified()
        .map_err(|(_, e)| audio_err("Configuración FLAC no válida", format!("{e:?}")))?;
    let source = flacenc::source::MemSource::from_samples(samples, 1, 16, TARGET_SAMPLE_RATE as usize);
    let stream = flacenc::encode_with_fixed_block_size(&config, source, config.block_size)
        .map_err(|e| audio_err("Error codificando FLAC", format!("{e:?}")))?;
    let mut sink = ByteSink::new();
    stream
        .write(&mut sink)
        .map_err(|e| audio_err("Error escribiendo FLAC", format!("{e:?}")))?;
    std::fs::write(path, sink.as_slice())?;
    Ok(())
}

/// How a live recording is saved: the format the user chose, plus the format the
/// recording is written in while it runs. FLAC needs the whole signal for its header,
/// so it is recorded as WAV and converted when the session ends.
#[derive(Debug, Clone)]
pub struct AudioOutput {
    pub path: PathBuf,
    pub format: AudioFormat,
    pub bitrate_kbps: u32,
}

impl AudioOutput {
    pub fn new(dir: &Path, stem: &str, format: AudioFormat, bitrate_kbps: u32) -> Self {
        Self {
            path: dir.join(format!("{stem}.{}", format.extension())),
            format,
            bitrate_kbps,
        }
    }

    /// File written while recording (differs from `path` only for FLAC).
    pub fn live_path(&self) -> PathBuf {
        if self.format == AudioFormat::Flac {
            self.path.with_extension("wav")
        } else {
            self.path.clone()
        }
    }

    pub fn live_format(&self) -> AudioFormat {
        if self.format == AudioFormat::Flac {
            AudioFormat::Wav
        } else {
            self.format
        }
    }

    /// Converts the staging WAV to the final format. A no-op for every other format.
    pub fn finalize(&self) -> Result<(), AppError> {
        if self.format != AudioFormat::Flac {
            return Ok(());
        }
        let wav = self.live_path();
        if !wav.is_file() {
            return Ok(());
        }
        let (samples, _) = decode_audio_file(&wav)?;
        // Write beside the final name and rename when complete: a failure (disk full)
        // must never leave a truncated `.flac` that stop() would link instead of the
        // intact WAV.
        // The temp name keeps the `.flac` extension: formats are recognised by it.
        let tmp = self.path.with_file_name(format!(
            "{}.partial.flac",
            self.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
        ));
        let result = (|| -> Result<(), AppError> {
            let mut sink = AudioSink::create(&tmp, AudioFormat::Flac, 0)?;
            for chunk in samples.chunks(16_000) {
                sink.write(chunk)?;
            }
            sink.finish()?;
            // Only a FLAC that reads back with the same length replaces the WAV.
            let ok = audio_duration_ms(&tmp).map(|ms| ms + 200 >= samples.len() as u64 * 1_000 / u64::from(TARGET_SAMPLE_RATE)).unwrap_or(false);
            if !ok {
                return Err(AppError::Audio("El FLAC generado no se pudo comprobar.".to_string()));
            }
            std::fs::rename(&tmp, &self.path)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&tmp);
            return result;
        }
        let _ = std::fs::remove_file(wav);
        Ok(())
    }
}

/// Decodes any supported file to 16 kHz mono `f32`. Opus is decoded natively;
/// everything else (WAV, FLAC, MP3, M4A/AAC, OGG Vorbis, MKV, MP4…) goes through
/// Symphonia.
pub fn decode_audio_file(path: &Path) -> Result<(Vec<f32>, u64), AppError> {
    if path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("flac")) {
        // Symphonia's FLAC reader rejects some valid streams; claxon is a dedicated decoder.
        let samples = decode_flac_file(path)?;
        let ms = samples.len() as u64 * 1_000 / u64::from(TARGET_SAMPLE_RATE);
        return Ok((samples, ms));
    }
    if is_ogg_opus(path) {
        let samples = decode_opus_file(path)?;
        let ms = samples.len() as u64 * 1_000 / u64::from(TARGET_SAMPLE_RATE);
        return Ok((samples, ms));
    }
    crate::audio::importer::decode_media_to_16k_mono(path)
}

fn decode_flac_file(path: &Path) -> Result<Vec<f32>, AppError> {
    let mut reader = claxon::FlacReader::open(path).map_err(|e| audio_err("Archivo FLAC dañado", e))?;
    let info = reader.streaminfo();
    let channels = usize::try_from(info.channels).unwrap_or(1).max(1);
    let scale = (1_u64 << (info.bits_per_sample.saturating_sub(1))) as f32;
    let mut mono: Vec<f32> = Vec::new();
    let mut frame: Vec<f32> = Vec::with_capacity(channels);
    for s in reader.samples() {
        let v = s.map_err(|e| audio_err("Error leyendo FLAC", e))?;
        frame.push(v as f32 / scale);
        if frame.len() == channels {
            mono.push(frame.iter().sum::<f32>() / channels as f32);
            frame.clear();
        }
    }
    if info.sample_rate == TARGET_SAMPLE_RATE {
        return Ok(mono);
    }
    let mut rs = crate::audio::resampler::AudioResampler::new(info.sample_rate)?;
    let mut out = rs.process_mono(&mono)?;
    out.extend(rs.flush()?);
    Ok(out)
}

fn is_ogg_opus(path: &Path) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    if !matches!(ext.as_deref(), Some("opus" | "ogg" | "oga")) {
        return false;
    }
    let mut head = [0_u8; 64];
    File::open(path)
        .and_then(|mut f| f.read(&mut head))
        .map(|n| head[..n].windows(8).any(|w| w == b"OpusHead"))
        .unwrap_or(false)
}

fn decode_opus_file(path: &Path) -> Result<Vec<f32>, AppError> {
    let file = File::open(path)?;
    let mut reader = ogg::PacketReader::new(std::io::BufReader::new(file));
    let mut decoder: Option<OpusDecoder> = None;
    let mut channels = 1_usize;
    let mut pre_skip = 0_usize; // in 48 kHz units
    let mut out: Vec<f32> = Vec::new();
    let mut buf = vec![0_f32; 5_760 * 2]; // 120 ms @ 48 kHz stereo is the Opus maximum
    let mut n_packets = 0_u64;

    loop {
        // A recording cut short (crash, power loss) ends in a half-written page:
        // keep everything decoded up to that point instead of failing the whole file.
        let pkt = match reader.read_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(err) => {
                if n_packets == 0 {
                    return Err(audio_err("Archivo Opus dañado", err));
                }
                tracing::warn!(error = %err, packets = n_packets, "Opus truncado: se conserva lo leído");
                break;
            }
        };
        let data = &pkt.data;
        if data.starts_with(b"OpusHead") && data.len() >= 19 {
            channels = usize::from(data[9]).clamp(1, 2);
            pre_skip = usize::from(u16::from_le_bytes([data[10], data[11]]));
            let ch = if channels == 2 { Channels::Stereo } else { Channels::Mono };
            // Decode at 16 kHz directly: libopus resamples internally.
            decoder = Some(OpusDecoder::new(TARGET_SAMPLE_RATE, ch).map_err(|e| audio_err("Decodificador Opus", e))?);
            continue;
        }
        if data.starts_with(b"OpusTags") {
            continue;
        }
        let Some(dec) = decoder.as_mut() else { continue };
        n_packets += 1;
        match dec.decode_float(data, &mut buf, false) {
            Ok(n) => {
                if channels == 2 {
                    out.extend(buf[..n * 2].as_chunks::<2>().0.iter().map(|c| (c[0] + c[1]) * 0.5));
                } else {
                    out.extend_from_slice(&buf[..n]);
                }
            }
            Err(_) => continue, // a damaged packet: skip instead of failing the whole file
        }
    }
    if n_packets == 0 {
        return Err(AppError::Audio("El archivo Opus no contiene audio.".to_string()));
    }
    let skip = (pre_skip as u64 * u64::from(TARGET_SAMPLE_RATE) / 48_000) as usize;
    if skip < out.len() {
        out.drain(..skip);
    }
    Ok(out)
}

/// Duration of a saved recording. WAV and FLAC are read from their headers; Opus and
/// MP3 are decoded (a few seconds for a long meeting), which also works on files left
/// without a final header after a crash.
pub fn audio_duration_ms(path: &Path) -> Option<u64> {
    match AudioFormat::from_path(path)? {
        AudioFormat::Wav => {
            let reader = hound::WavReader::open(path).ok()?;
            let spec = reader.spec();
            let frames = u64::from(reader.duration());
            (spec.sample_rate > 0).then(|| frames * 1_000 / u64::from(spec.sample_rate))
        }
        AudioFormat::Flac => {
            let reader = claxon::FlacReader::open(path).ok()?;
            let info = reader.streaminfo();
            let total = info.samples?;
            (info.sample_rate > 0).then(|| total * 1_000 / u64::from(info.sample_rate))
        }
        _ => decode_audio_file(path).ok().map(|(_, ms)| ms),
    }
}

/// Re-encodes an existing audio file into `format`, returning the new path. The
/// original is left untouched (the caller decides when to delete it).
pub fn transcode_file(
    src: &Path,
    dest_dir: &Path,
    format: AudioFormat,
    bitrate_kbps: u32,
) -> Result<(PathBuf, u64), AppError> {
    let (samples, _) = decode_audio_file(src)?;
    let stem = src.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "audio".to_string());
    std::fs::create_dir_all(dest_dir)?;
    let ext = format.extension();
    if AudioFormat::from_path(src) == Some(format) {
        return Err(AppError::Audio("El audio ya tiene ese formato.".to_string()));
    }
    // Never overwrite another file (it may be the audio of a different session).
    let mut dest = dest_dir.join(format!("{stem}.{ext}"));
    let mut n = 1;
    while dest.exists() {
        dest = dest_dir.join(format!("{stem}-{n}.{ext}"));
        n += 1;
    }
    let mut sink = AudioSink::create(&dest, format, bitrate_kbps)?;
    for chunk in samples.chunks(16_000) {
        sink.write(chunk)?;
    }
    let ms = sink.duration_ms();
    sink.finish()?;
    Ok((dest, ms))
}

/// Seekable reader helper kept for tests.
#[cfg(test)]
fn file_len(path: &Path) -> u64 {
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 3 s of a 440 Hz tone with a quiet 220 Hz overtone: real, compressible content.
    fn tone(seconds: usize) -> Vec<f32> {
        (0..16_000 * seconds)
            .map(|i| {
                let t = i as f32 / 16_000.0;
                0.4 * (2.0 * std::f32::consts::PI * 440.0 * t).sin() + 0.1 * (2.0 * std::f32::consts::PI * 220.0 * t).sin()
            })
            .collect()
    }

    fn rms_error(a: &[f32], b: &[f32]) -> f32 {
        let n = a.len().min(b.len());
        let s: f32 = (0..n).map(|i| (a[i] - b[i]).powi(2)).sum();
        (s / n as f32).sqrt()
    }

    fn round_trip(format: AudioFormat, kbps: u32) -> (u64, f32, usize) {
        let dir = std::env::temp_dir().join(format!("transcriptor_codec_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join(format!("t.{}", format.extension()));
        let src = tone(3);
        let mut sink = AudioSink::create(&path, format, kbps).expect("create sink");
        for chunk in src.chunks(1_600) {
            sink.write(chunk).expect("write");
        }
        sink.finish().expect("finish");
        if let Ok(keep) = std::env::var("KEEP_AUDIO_DIR") {
            std::fs::copy(&path, std::path::Path::new(&keep).join(path.file_name().expect("name"))).expect("keep");
        }
        let (decoded, _) = decode_audio_file(&path).expect("decode");
        let size = file_len(&path);
        // Lossy codecs add a start delay; compare at the best alignment (up to 40 ms).
        let skip = 2_000;
        let window = 8_000.min(decoded.len().saturating_sub(skip + 700));
        let err = (0..640)
            .step_by(4)
            .map(|d| rms_error(&src[skip..skip + window], &decoded[(skip + d).min(decoded.len())..]))
            .fold(f32::MAX, f32::min);
        let _ = std::fs::remove_dir_all(dir);
        (size, err, decoded.len())
    }

    #[test]
    fn wav_and_flac_are_lossless_for_16bit_speech() {
        let (wav, wav_err, wav_n) = round_trip(AudioFormat::Wav, 0);
        let (flac, flac_err, flac_n) = round_trip(AudioFormat::Flac, 0);
        assert!(wav_err < 1e-3, "wav err {wav_err}");
        assert!(flac_err < 1e-3, "flac err {flac_err}");
        assert!((wav_n as i64 - 48_000).abs() < 100 && (flac_n as i64 - 48_000).abs() < 100);
        assert!(flac < wav, "FLAC ({flac}) must be smaller than WAV ({wav})");
    }

    #[test]
    fn opus_is_tiny_and_decodes_back_with_the_right_length() {
        let (size, err, n) = round_trip(AudioFormat::Opus, 24);
        assert!(size < 16_000, "3 s at 24 kbps should be ~9 KB, got {size}");
        assert!((n as i64 - 48_000).abs() < 1_700, "length {n}");
        assert!(err < 0.05, "opus rms error {err}");
    }

    #[test]
    fn mp3_round_trips() {
        let (size, err, n) = round_trip(AudioFormat::Mp3, 48);
        assert!(size < 30_000, "mp3 size {size}");
        assert!(n > 40_000, "length {n}");
        assert!(err < 0.05, "mp3 rms error {err}");
    }

    #[test]
    fn transcoding_wav_to_opus_shrinks_by_more_than_90_percent() {
        let dir = std::env::temp_dir().join(format!("transcriptor_transcode_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let wav = dir.join("a.wav");
        let mut sink = AudioSink::create(&wav, AudioFormat::Wav, 0).expect("wav");
        for chunk in tone(10).chunks(1_600) {
            sink.write(chunk).expect("write");
        }
        sink.finish().expect("finish");
        let (opus, ms) = transcode_file(&wav, &dir, AudioFormat::Opus, 24).expect("transcode");
        assert!((ms as i64 - 10_000).abs() < 50);
        assert!(file_len(&opus) * 10 < file_len(&wav), "{} vs {}", file_len(&opus), file_len(&wav));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn flac_file_header_and_size_are_sane() {
        let dir = std::env::temp_dir().join(format!("transcriptor_flac_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("t.flac");
        let src = tone(3);
        let mut sink = AudioSink::create(&path, AudioFormat::Flac, 0).expect("create");
        for c in src.chunks(1_600) {
            sink.write(c).expect("write");
        }
        sink.finish().expect("finish");
        let bytes = std::fs::read(&path).expect("read");
        assert_eq!(&bytes[..4], b"fLaC");
        if let Ok(keep) = std::env::var("KEEP_FLAC") {
            std::fs::copy(&path, keep).expect("keep");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Manual check against files made by other programs: set `IMPORT_PROBE_DIR` to a
    /// folder of audio files and run with `--ignored`.
    #[test]
    #[ignore = "needs IMPORT_PROBE_DIR"]
    fn decodes_files_from_other_programs() {
        let Ok(dir) = std::env::var("IMPORT_PROBE_DIR") else { return };
        let mut failures = Vec::new();
        for entry in std::fs::read_dir(dir).expect("dir") {
            let path = entry.expect("entry").path();
            match decode_audio_file(&path) {
                Ok((samples, ms)) => println!("OK   {} -> {} samples, {} ms", path.display(), samples.len(), ms),
                Err(err) => {
                    println!("FAIL {}: {err}", path.display());
                    failures.push(path);
                }
            }
        }
        assert!(failures.is_empty(), "failed: {failures:?}");
    }

    /// A crash leaves the last Ogg page half written: everything before it must decode.
    #[test]
    fn truncated_opus_still_decodes_what_was_written() {
        let dir = std::env::temp_dir().join(format!("transcriptor_trunc_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("cut.opus");
        let mut sink = AudioSink::create(&path, AudioFormat::Opus, 24).expect("sink");
        sink.write(&tone(10)).expect("write");
        sink.finish().expect("finish");
        let full = std::fs::read(&path).expect("read");
        std::fs::write(&path, &full[..full.len() * 2 / 3]).expect("truncate");
        let (samples, _) = decode_audio_file(&path).expect("a truncated file must still decode");
        assert!(samples.len() > 16_000 * 5, "expected most of the audio, got {} samples", samples.len());
        assert!(audio_duration_ms(&path).unwrap_or(0) > 5_000);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn failed_flac_conversion_keeps_the_wav_and_leaves_no_partial_flac() {
        let dir = std::env::temp_dir().join(format!("transcriptor_flacfail_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let out = AudioOutput::new(&dir, "sess", AudioFormat::Flac, 0);
        let mut sink = AudioSink::create(&out.live_path(), out.live_format(), 0).expect("sink");
        sink.write(&tone(2)).expect("write");
        sink.finish().expect("finish");
        // Make the final name unusable: a directory sits where the .flac must go.
        std::fs::create_dir_all(&out.path).expect("blocker");
        assert!(out.finalize().is_err(), "the conversion must fail");
        assert!(out.live_path().is_file(), "the intact WAV must remain");
        assert!(!dir.join("sess.partial.flac").exists(), "no temp file may be left behind");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn transcoding_never_overwrites_an_existing_file() {
        let dir = std::env::temp_dir().join(format!("transcriptor_noover_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let src = dir.join("reunion.wav");
        let mut sink = AudioSink::create(&src, AudioFormat::Wav, 0).expect("sink");
        sink.write(&tone(1)).expect("write");
        sink.finish().expect("finish");
        let other = dir.join("reunion.opus");
        std::fs::write(&other, b"audio de otra sesion").expect("other");
        let (dest, _) = transcode_file(&src, &dir, AudioFormat::Opus, 24).expect("transcode");
        assert_ne!(dest, other);
        assert_eq!(std::fs::read(&other).expect("read"), b"audio de otra sesion");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn format_detection_from_extension() {
        assert_eq!(AudioFormat::from_path(Path::new("x.OPUS")), Some(AudioFormat::Opus));
        assert_eq!(AudioFormat::from_path(Path::new("x.flac")), Some(AudioFormat::Flac));
        assert_eq!(AudioFormat::from_path(Path::new("x.m4a")), None);
        assert_eq!(AudioFormat::parse("loquesea"), AudioFormat::Opus);
    }
}

//! Whisper on NVIDIA GPUs through the official whisper.cpp CUDA build.
//!
//! The app itself is compiled without CUDA (building it needs the whole CUDA toolkit),
//! so for NVIDIA cards it runs `whisper-server.exe` from the official CUDA release as a
//! child process bound to 127.0.0.1, loads the model once and sends each utterance
//! over a local HTTP request. The release bundles the CUDA runtime DLLs. If anything
//! fails the caller falls back to the in-process CPU engine.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use tracing::{info, warn};

use crate::audio::TARGET_SAMPLE_RATE;
use crate::error::AppError;
use crate::stt::{clean_and_filter_segment, SttEngine, TranscribeOptions, TranscriptSegment};

pub const WHISPER_RUNTIME_DIR: &str = "whisper.cpp";
pub const WHISPER_SERVER_EXE: &str = "whisper-server.exe";

static MODELS_DIR: OnceLock<PathBuf> = OnceLock::new();
static GPU_ALLOWED: AtomicBool = AtomicBool::new(true);

/// Where the runtime lives (set once the models folder is known).
pub fn set_models_dir(dir: &Path) {
    let _ = MODELS_DIR.set(dir.to_path_buf());
}

/// Mirrors the "Aceleración" setting: `false` forces the CPU.
pub fn set_gpu_allowed(allowed: bool) {
    GPU_ALLOWED.store(allowed, Ordering::Release);
}

/// The official zip unpacks into a `Release` folder; accept both layouts.
pub fn gpu_allowed() -> bool {
    GPU_ALLOWED.load(Ordering::Acquire)
}

pub fn server_exe(models_dir: &Path) -> PathBuf {
    let root = models_dir.join(WHISPER_RUNTIME_DIR);
    let nested = root.join("Release").join(WHISPER_SERVER_EXE);
    if nested.is_file() {
        nested
    } else {
        root.join(WHISPER_SERVER_EXE)
    }
}

/// Path of the CUDA server if it is installed and the user did not force the CPU.
pub fn gpu_runtime() -> Option<PathBuf> {
    if !GPU_ALLOWED.load(Ordering::Acquire) {
        return None;
    }
    let exe = server_exe(MODELS_DIR.get()?);
    exe.is_file().then_some(exe)
}

pub fn runtime_installed() -> bool {
    MODELS_DIR.get().map(|d| server_exe(d).is_file()).unwrap_or(false)
}

pub struct WhisperServerEngine {
    exe: PathBuf,
    child: Option<Child>,
    port: u16,
    loaded_path: Option<PathBuf>,
}

impl WhisperServerEngine {
    pub fn new(exe: PathBuf) -> Self {
        Self { exe, child: None, port: 0, loaded_path: None }
    }
}

impl Drop for WhisperServerEngine {
    fn drop(&mut self) {
        self.unload_model();
    }
}

/// 16 kHz mono 16-bit WAV in memory.
fn wav_bytes(samples: &[f32]) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + samples.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1_u16.to_le_bytes()); // mono
    out.extend_from_slice(&TARGET_SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&(TARGET_SAMPLE_RATE * 2).to_le_bytes());
    out.extend_from_slice(&2_u16.to_le_bytes());
    out.extend_from_slice(&16_u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32_767.0) as i16).to_le_bytes());
    }
    out
}

fn multipart_body(boundary: &str, fields: &[(&str, String)], wav: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(wav.len() + 1024);
    for (name, value) in fields {
        body.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").as_bytes(),
        );
    }
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"audio.wav\"\r\nContent-Type: audio/wav\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(wav);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}

/// Minimal blocking HTTP/1.1 exchange with the local server (`Connection: close`).
fn http_request(port: u16, method: &str, path: &str, content_type: Option<&str>, body: &[u8]) -> Result<(u16, Vec<u8>), AppError> {
    let net = |err: std::io::Error| AppError::Stt(format!("Fallo de comunicación con el motor CUDA ({err})."));
    let mut stream = TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_secs(2)).map_err(net)?;
    stream.set_read_timeout(Some(Duration::from_secs(120))).map_err(net)?;
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nContent-Length: {}\r\n", body.len());
    if let Some(ct) = content_type {
        head.push_str(&format!("Content-Type: {ct}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).map_err(net)?;
    stream.write_all(body).map_err(net)?;
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).map_err(net)?;
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| AppError::Stt("Respuesta incompleta del motor CUDA.".to_string()))?;
    let header = String::from_utf8_lossy(&raw[..split]);
    let status = header
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|c| c.parse::<u16>().ok())
        .unwrap_or(0);
    let mut payload = raw[split + 4..].to_vec();
    if header.to_ascii_lowercase().contains("transfer-encoding: chunked") {
        payload = dechunk(&payload);
    }
    Ok((status, payload))
}

fn dechunk(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut pos = 0;
    while let Some(rel) = data[pos..].windows(2).position(|w| w == b"\r\n") {
        let size = std::str::from_utf8(&data[pos..pos + rel])
            .ok()
            .and_then(|s| usize::from_str_radix(s.trim().split(';').next().unwrap_or("0"), 16).ok())
            .unwrap_or(0);
        pos += rel + 2;
        if size == 0 || pos + size > data.len() {
            break;
        }
        out.extend_from_slice(&data[pos..pos + size]);
        pos += size + 2;
    }
    out
}

fn parse_segments(body: &[u8], offset_ms: u64) -> Result<Vec<TranscriptSegment>, AppError> {
    let json: serde_json::Value = serde_json::from_slice(body)
        .map_err(|err| AppError::Stt(format!("Respuesta no válida del motor CUDA ({err}).")))?;
    if let Some(msg) = json.get("error").and_then(|e| e.as_str()) {
        return Err(AppError::Stt(format!("El motor CUDA devolvió un error: {msg}")));
    }
    let mut out = Vec::new();
    for seg in json.get("segments").and_then(|s| s.as_array()).into_iter().flatten() {
        let text = seg.get("text").and_then(|t| t.as_str()).unwrap_or("");
        let Some(cleaned) = clean_and_filter_segment(text) else { continue };
        let start = (seg.get("start").and_then(|v| v.as_f64()).unwrap_or(0.0).max(0.0) * 1_000.0) as u64;
        let end = (seg.get("end").and_then(|v| v.as_f64()).unwrap_or(0.0).max(0.0) * 1_000.0) as u64;
        let start_ms = offset_ms.saturating_add(start);
        out.push(TranscriptSegment { start_ms, end_ms: offset_ms.saturating_add(end).max(start_ms + 1), text: cleaned });
    }
    Ok(out)
}

impl SttEngine for WhisperServerEngine {
    fn engine_id(&self) -> &'static str {
        "whisper.cpp (CUDA)"
    }

    fn is_loaded(&self) -> bool {
        self.child.is_some()
    }

    fn loaded_model_path(&self) -> Option<&Path> {
        self.loaded_path.as_deref()
    }

    fn load_model(&mut self, model_path: &Path, _use_gpu: bool) -> Result<(), AppError> {
        if !model_path.is_file() {
            return Err(AppError::Model(format!("No se encontró el modelo Whisper en {}.", model_path.display())));
        }
        self.unload_model();
        let port = crate::ai::local_llm::free_local_port()?;
        let mut cmd = Command::new(&self.exe);
        cmd.current_dir(self.exe.parent().unwrap_or_else(|| Path::new(".")))
            .arg("-m")
            .arg(model_path)
            .args(["--host", "127.0.0.1", "--port", &port.to_string()])
            .args(["-t", "4"])
            .arg("-fa")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let mut child = cmd
            .spawn()
            .map_err(|err| AppError::Stt(format!("No se pudo iniciar el motor CUDA de Whisper ({err}).")))?;

        let started = Instant::now();
        loop {
            if let Ok(Some(code)) = child.try_wait() {
                return Err(AppError::Stt(format!("El motor CUDA se cerró al cargar el modelo ({code}).")));
            }
            if matches!(http_request(port, "GET", "/health", None, &[]), Ok((200, _))) {
                break;
            }
            if started.elapsed() > Duration::from_secs(90) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(AppError::Stt("El motor CUDA tardó demasiado en cargar el modelo.".to_string()));
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        info!(port, model = %model_path.display(), took_ms = started.elapsed().as_millis() as u64, "Whisper CUDA listo");
        self.child = Some(child);
        self.port = port;
        self.loaded_path = Some(model_path.to_path_buf());
        Ok(())
    }

    fn unload_model(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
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
        if let Some(child) = self.child.as_mut() {
            if matches!(child.try_wait(), Ok(Some(_))) {
                warn!("El motor CUDA de Whisper se detuvo inesperadamente");
                return Err(AppError::Stt("El motor CUDA de Whisper se detuvo.".to_string()));
            }
        } else {
            return Err(AppError::Stt("No hay ningún modelo Whisper cargado en memoria.".to_string()));
        }

        let lang = options.language.trim();
        let mut fields: Vec<(&str, String)> = vec![
            ("response_format", "verbose_json".to_string()),
            ("no_language_probabilities", "true".to_string()),
            ("token_timestamps", "false".to_string()),
            ("language", if lang.is_empty() { "auto".to_string() } else { lang.to_string() }),
            ("translate", options.translate.to_string()),
            ("best_of", "1".to_string()),
            ("suppress_nst", "true".to_string()),
        ];
        if let Some(prompt) = options.initial_prompt.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
            fields.push(("prompt", prompt.to_string()));
        }
        if options.preview {
            fields.push(("temperature_inc", "0".to_string()));
            let frames = (samples_16k.len() / 320) as i64 + 64;
            fields.push(("audio_ctx", ((frames + 63) / 64 * 64).clamp(256, 1_500).to_string()));
        }
        let boundary = format!("----transcriptor{}", uuid::Uuid::new_v4().simple());
        let body = multipart_body(&boundary, &fields, &wav_bytes(samples_16k));
        let (status, payload) = http_request(
            self.port,
            "POST",
            "/inference",
            Some(&format!("multipart/form-data; boundary={boundary}")),
            &body,
        )?;
        if status != 200 {
            return Err(AppError::Stt(format!(
                "El motor CUDA respondió con el estado {status}: {}",
                String::from_utf8_lossy(&payload).chars().take(200).collect::<String>()
            )));
        }
        parse_segments(&payload, offset_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_header_is_well_formed() {
        let w = wav_bytes(&[0.0, 0.5, -0.5]);
        assert_eq!(&w[..4], b"RIFF");
        assert_eq!(w.len(), 44 + 6);
        assert_eq!(u32::from_le_bytes([w[24], w[25], w[26], w[27]]), 16_000);
    }

    #[test]
    fn parses_verbose_json_segments_with_offset() {
        let body = br#"{"text":" Hola","segments":[{"id":0,"text":" Hola mundo","start":0.5,"end":1.75}]}"#;
        let segs = parse_segments(body, 10_000).expect("parse");
        assert_eq!(segs.len(), 1);
        assert_eq!(segs[0].start_ms, 10_500);
        assert_eq!(segs[0].end_ms, 11_750);
        assert_eq!(segs[0].text, "Hola mundo");
    }

    #[test]
    fn dechunks_http_bodies() {
        assert_eq!(dechunk(b"5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n"), b"hello world");
    }
}

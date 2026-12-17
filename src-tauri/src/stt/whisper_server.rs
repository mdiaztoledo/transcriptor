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

pub const WHISPER_SERVER_EXE: &str = "whisper-server.exe";

/// Whisper server builds. CUDA: NVIDIA only, fastest there. Vulkan: any GPU with a
/// Vulkan driver (NVIDIA, AMD, Intel). The CPU build needs no GPU at all and is the
/// default in-process engine, so it has no download.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhisperBackend {
    Cuda,
    Vulkan,
}

impl WhisperBackend {
    pub fn all() -> [Self; 2] {
        [Self::Cuda, Self::Vulkan]
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Cuda => "whisper-cuda-runtime",
            Self::Vulkan => "whisper-vulkan-runtime",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::all().into_iter().find(|b| b.id() == id)
    }

    /// Each build in its own folder; CUDA keeps the folder used by earlier versions.
    pub fn dir_name(self) -> &'static str {
        match self {
            Self::Cuda => "whisper.cpp",
            Self::Vulkan => "whisper.cpp-vulkan",
        }
    }
}

static MODELS_DIR: OnceLock<PathBuf> = OnceLock::new();
static GPU_ALLOWED: AtomicBool = AtomicBool::new(true);

/// Where the runtimes live (set once the models folder is known).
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

/// The official CUDA zip unpacks into a `Release` folder; the Vulkan zip is flat.
pub fn server_exe(models_dir: &Path, backend: WhisperBackend) -> PathBuf {
    let root = models_dir.join(backend.dir_name());
    let nested = root.join("Release").join(WHISPER_SERVER_EXE);
    if nested.is_file() {
        nested
    } else {
        root.join(WHISPER_SERVER_EXE)
    }
}

/// Best installed GPU server for this machine, or `None` (use the CPU). `preferred`
/// comes from the hardware report: CUDA only with an NVIDIA card, Vulkan with any GPU.
pub fn gpu_runtime(preferred: &[WhisperBackend]) -> Option<(WhisperBackend, PathBuf)> {
    if !GPU_ALLOWED.load(Ordering::Acquire) {
        return None;
    }
    let dir = MODELS_DIR.get()?;
    preferred
        .iter()
        .copied()
        .find_map(|b| {
            let exe = server_exe(dir, b);
            exe.is_file().then_some((b, exe))
        })
}

/// Backends the hardware report allows, best first; set once at startup and after
/// every settings change (the hardware does not change while the app runs).
static PREFERENCE: std::sync::RwLock<Vec<WhisperBackend>> = std::sync::RwLock::new(Vec::new());

pub fn set_gpu_preference(list: Vec<WhisperBackend>) {
    if let Ok(mut guard) = PREFERENCE.write() {
        *guard = list;
    }
}

pub fn gpu_preference() -> Vec<WhisperBackend> {
    PREFERENCE.read().map(|g| g.clone()).unwrap_or_default()
}

/// Backends the machine can use, best first (empty when the GPU must not be used).
pub fn preferred_backends(hw: &crate::stt::hardware::HardwareReport) -> Vec<WhisperBackend> {
    let mut out = Vec::new();
    if hw.gpus.iter().any(|g| g.supports_cuda) {
        out.push(WhisperBackend::Cuda);
    }
    if hw.gpus.iter().any(|g| g.supports_vulkan && (g.is_dedicated || g.shared_memory_mb >= 4_096)) {
        out.push(WhisperBackend::Vulkan);
    }
    out
}

pub struct WhisperServerEngine {
    exe: PathBuf,
    backend: WhisperBackend,
    child: Option<Child>,
    port: u16,
    loaded_path: Option<PathBuf>,
}

impl WhisperServerEngine {
    pub fn new(exe: PathBuf, backend: WhisperBackend) -> Self {
        Self { exe, backend, child: None, port: 0, loaded_path: None }
    }
}

impl WhisperServerEngine {
    /// Process id of the running server (to measure its memory).
    pub fn pid(&self) -> Option<u32> {
        self.child.as_ref().map(|c| c.id())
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

/// Decodes an HTTP chunked body. Malformed or truncated input yields what was read so
/// far; it never panics (this runs on the transcription thread).
fn dechunk(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut pos = 0_usize;
    while let Some(rest) = data.get(pos..) {
        let Some(rel) = rest.windows(2).position(|w| w == b"\r\n") else { break };
        let size = std::str::from_utf8(&rest[..rel])
            .ok()
            .and_then(|s| usize::from_str_radix(s.trim().split(';').next().unwrap_or("0"), 16).ok())
            .unwrap_or(0);
        let Some(start) = pos.checked_add(rel + 2) else { break };
        let Some(end) = start.checked_add(size) else { break };
        if size == 0 {
            break;
        }
        let Some(chunk) = data.get(start..end) else { break };
        out.extend_from_slice(chunk);
        pos = end.saturating_add(2);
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
        match self.backend {
            WhisperBackend::Cuda => "whisper.cpp (CUDA)",
            WhisperBackend::Vulkan => "whisper.cpp (Vulkan)",
        }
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
            // The GPU does the work; a few CPU threads only feed it.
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

        crate::jobobject::bind_to_app_lifetime(&child);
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

    fn process_id(&self) -> Option<u32> {
        self.pid()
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

    #[test]
    fn dechunk_never_panics_on_bad_input() {
        assert_eq!(dechunk(b"5\r\nhello"), b"hello"); // truncated right after the data
        assert_eq!(dechunk(b"5\r\nhel"), b""); // shorter than announced
        assert_eq!(dechunk(b"ffffffffffffffff\r\nx"), b""); // absurd size
        assert_eq!(dechunk(b"zz\r\nabc"), b""); // not hex
        assert_eq!(dechunk(b""), b"");
    }
}

#[cfg(test)]
mod live_server {
    use super::*;

    /// Runs the real engine path against an installed GPU build:
    /// `WHISPER_GPU_MODELS=<models dir> WHISPER_GPU_MODEL=<ggml bin> cargo test --lib live_server -- --ignored --nocapture`
    #[test]
    #[ignore = "needs WHISPER_GPU_MODELS and WHISPER_GPU_MODEL"]
    fn gpu_server_transcribes_fixture() {
        let (Ok(dir), Ok(model)) = (std::env::var("WHISPER_GPU_MODELS"), std::env::var("WHISPER_GPU_MODEL")) else {
            return;
        };
        let dir = PathBuf::from(dir);
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join("spanish_test.wav");
        let samples = crate::stt::whisper_engine::load_wav_as_16k_mono(&fixture).expect("fixture");
        let options = TranscribeOptions { language: "es".into(), use_gpu: true, ..TranscribeOptions::default() };
        for backend in WhisperBackend::all() {
            let exe = server_exe(&dir, backend);
            if !exe.is_file() {
                println!("{backend:?}: no instalado");
                continue;
            }
            let mut engine = WhisperServerEngine::new(exe, backend);
            let t = Instant::now();
            engine.load_model(Path::new(&model), true).expect("server starts");
            let load = t.elapsed();
            let t = Instant::now();
            let segs = engine.transcribe_segment(&samples, 0, &options).expect("transcribes");
            println!(
                "{backend:?}: arranque {:.1}s · {} ms por fragmento · \"{}\"",
                load.as_secs_f32(),
                t.elapsed().as_millis(),
                segs.iter().map(|s| s.text.as_str()).collect::<Vec<_>>().join(" ")
            );
            assert!(!segs.is_empty(), "{backend:?} returned nothing");
            engine.unload_model();
        }
    }
}

//! Built-in local LLM for the AI assistant.
//!
//! Runs the official llama.cpp server (`llama-server.exe`) as a child process bound to
//! 127.0.0.1 with a GGUF model downloaded from the models catalog. It speaks the
//! OpenAI-compatible API, so the rest of the AI code treats it like any other
//! profile (provider "custom"). The process is started on demand, never exposed
//! beyond localhost, and stopped when the app exits.

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;
use tracing::{info, warn};

use crate::error::AppError;
use crate::models::catalog::LlamaBackend;
use crate::stt::hardware::HardwareReport;

/// Folder (inside the models dir) where the llama.cpp runtime is extracted.
pub const LLAMA_SERVER_EXE: &str = "llama-server.exe";
/// Fixed profile id used for the built-in local assistant.
pub const LOCAL_PROFILE_ID: &str = "profile-local-llm";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalLlmStatus {
    pub running: bool,
    pub model_id: Option<String>,
    pub base_url: Option<String>,
    pub runtime_installed: bool,
    /// "cuda" | "vulkan" | "cpu": the build that is (or would be) used.
    pub backend: Option<String>,
}

struct RunningServer {
    child: Child,
    model_id: String,
    model_path: PathBuf,
    port: u16,
    ctx: u32,
    backend: LlamaBackend,
}

pub struct LocalLlmServer {
    inner: Mutex<Option<RunningServer>>,
}

impl Default for LocalLlmServer {
    fn default() -> Self {
        Self::new()
    }
}

pub fn runtime_dir_for(models_dir: &Path, backend: LlamaBackend) -> PathBuf {
    models_dir.join(backend.dir_name())
}

pub fn server_exe_for(models_dir: &Path, backend: LlamaBackend) -> PathBuf {
    runtime_dir_for(models_dir, backend).join(LLAMA_SERVER_EXE)
}

/// What the machine can use, in order of preference. CUDA needs an NVIDIA card with a
/// CUDA-capable driver; Vulkan any GPU with a Vulkan driver; CPU always works.
pub fn preferred_backends(hw: &HardwareReport, gpu_allowed: bool) -> Vec<LlamaBackend> {
    let mut out = Vec::new();
    if gpu_allowed {
        if hw.gpus.iter().any(|g| g.supports_cuda) {
            out.push(LlamaBackend::Cuda);
        }
        if hw.gpus.iter().any(|g| g.supports_vulkan && (g.is_dedicated || g.shared_memory_mb >= 4_096)) {
            out.push(LlamaBackend::Vulkan);
        }
    }
    out.push(LlamaBackend::Cpu);
    out
}

/// First preferred build that is installed. If the CPU was asked for but only a GPU
/// build is installed, that build runs with every layer on the CPU.
pub fn pick_installed(models_dir: &Path, preferred: &[LlamaBackend]) -> Option<(LlamaBackend, bool)> {
    let installed = |b: LlamaBackend| server_exe_for(models_dir, b).is_file();
    if let Some(b) = preferred.iter().copied().find(|b| installed(*b)) {
        return Some((b, b != LlamaBackend::Cpu));
    }
    LlamaBackend::all().into_iter().find(|b| installed(*b)).map(|b| (b, false))
}

pub fn any_runtime_installed(models_dir: &Path) -> bool {
    LlamaBackend::all().into_iter().any(|b| server_exe_for(models_dir, b).is_file())
}

fn backend_name(b: LlamaBackend) -> &'static str {
    match b {
        LlamaBackend::Cuda => "cuda",
        LlamaBackend::Vulkan => "vulkan",
        LlamaBackend::Cpu => "cpu",
    }
}

/// Threads for prompt processing and generation. Generation is memory-bound, so one
/// thread per physical core is best on the CPU; with every layer on the GPU the CPU
/// only feeds it and a few threads suffice.
fn llm_threads(gpu_layers: bool) -> u32 {
    if gpu_layers {
        4
    } else {
        crate::stt::whisper_engine::cpu_threads()
    }
}

pub(crate) fn free_local_port() -> Result<u16, AppError> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .map_err(|err| AppError::Ai(format!("No hay ningún puerto local libre ({err}).")))?;
    let port = listener
        .local_addr()
        .map_err(|err| AppError::Ai(format!("No se pudo reservar un puerto local ({err}).")))?
        .port();
    Ok(port)
}

impl LocalLlmServer {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(None),
        }
    }

    /// Process id of the running local server (to measure its memory).
    pub fn pid(&self) -> Option<u32> {
        self.inner.try_lock().ok().and_then(|g| g.as_ref().map(|s| s.child.id()))
    }

    pub fn status(&self, models_dir: &Path) -> LocalLlmStatus {
        // Never wait: `ensure_running` holds this lock while a model loads (up to
        // minutes), and the UI polls this from the main thread.
        let mut guard = match self.inner.try_lock() {
            Ok(g) => g,
            Err(_) => {
                return LocalLlmStatus {
                    running: false,
                    model_id: None,
                    base_url: None,
                    runtime_installed: any_runtime_installed(models_dir),
                    backend: None,
                }
            }
        };
        // Forget a server that exited on its own (crash, killed from Task Manager).
        if let Some(srv) = guard.as_mut() {
            if matches!(srv.child.try_wait(), Ok(Some(_))) {
                *guard = None;
            }
        }
        LocalLlmStatus {
            running: guard.is_some(),
            model_id: guard.as_ref().map(|s| s.model_id.clone()),
            base_url: guard.as_ref().map(|s| format!("http://127.0.0.1:{}/v1", s.port)),
            runtime_installed: any_runtime_installed(models_dir),
            backend: guard.as_ref().map(|s| backend_name(s.backend).to_string()),
        }
    }

    /// Ensures the server runs `model_path` with at least `ctx` tokens of context and
    /// returns its OpenAI-compatible base URL. Restarts it if the model changed.
    pub fn ensure_running(
        &self,
        models_dir: &Path,
        model_id: &str,
        model_path: &Path,
        ctx: u32,
        preferred: &[LlamaBackend],
    ) -> Result<String, AppError> {
        let Some((backend, use_gpu)) = pick_installed(models_dir, preferred) else {
            return Err(AppError::Ai(
                "Falta el motor de IA local. Descárgalo en Modelos → Asistente IA (llama.cpp).".to_string(),
            ));
        };
        let exe = server_exe_for(models_dir, backend);
        if !model_path.is_file() {
            return Err(AppError::Ai(format!(
                "No se encuentra el modelo de IA local en {}.",
                model_path.display()
            )));
        }

        let mut guard = self
            .inner
            .lock()
            .map_err(|_| AppError::Ai("Estado del servidor de IA local no disponible.".to_string()))?;

        if let Some(srv) = guard.as_mut() {
            let alive = matches!(srv.child.try_wait(), Ok(None));
            if alive && srv.model_path == model_path && srv.ctx >= ctx && srv.backend == backend {
                return Ok(format!("http://127.0.0.1:{}/v1", srv.port));
            }
            let _ = srv.child.kill();
            let _ = srv.child.wait();
            *guard = None;
        }

        let port = free_local_port()?;
        let threads = llm_threads(use_gpu);
        let mut cmd = Command::new(&exe);
        cmd.current_dir(runtime_dir_for(models_dir, backend))
            .arg("--model")
            .arg(model_path)
            .args(["--host", "127.0.0.1", "--port", &port.to_string()])
            .args(["--ctx-size", &ctx.to_string()])
            .args(["--threads", &threads.to_string()])
            .args(["--n-gpu-layers", if use_gpu { "999" } else { "0" }])
            // Flash attention cuts memory and speeds up long prompts on every backend;
            // "auto" lets llama.cpp turn it off where a backend does not support it.
            .args(["--flash-attn", "auto"])
            .arg("--jinja")
            // Summaries and translations don't benefit from long hidden "thinking";
            // skipping it makes reasoning models (Qwen 3.5+, Gemma 4) answer much sooner.
            .args(["--reasoning-budget", "0"])
            .arg("--no-webui")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = cmd
            .spawn()
            .map_err(|err| AppError::Ai(format!("No se pudo iniciar el motor de IA local ({err}).")))?;

        crate::jobobject::bind_to_app_lifetime(&child);
        // Loading a multi-GB model takes a while; wait until /health answers.
        let deadline = Instant::now() + Duration::from_secs(180);
        loop {
            if let Ok(Some(code)) = child.try_wait() {
                return Err(AppError::Ai(format!(
                    "El motor de IA local se cerró al cargar el modelo ({code}). Puede que no haya memoria suficiente; prueba un modelo más pequeño."
                )));
            }
            if health_ok(port) {
                break;
            }
            if Instant::now() > deadline {
                let _ = child.kill();
                return Err(AppError::Ai(
                    "El motor de IA local tardó demasiado en cargar el modelo.".to_string(),
                ));
            }
            std::thread::sleep(Duration::from_millis(400));
        }

        info!(model_id, port, ctx, backend = backend_name(backend), gpu = use_gpu, "Servidor de IA local listo");
        *guard = Some(RunningServer {
            child,
            model_id: model_id.to_string(),
            model_path: model_path.to_path_buf(),
            port,
            ctx,
            backend,
        });
        Ok(format!("http://127.0.0.1:{port}/v1"))
    }

    pub fn stop(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            if let Some(mut srv) = guard.take() {
                if let Err(err) = srv.child.kill() {
                    warn!(error = %err, "No se pudo detener el servidor de IA local");
                }
                let _ = srv.child.wait();
            }
        }
    }
}

impl Drop for LocalLlmServer {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Minimal blocking HTTP probe of llama-server's `/health` (200 once the model is loaded).
fn health_ok(port: u16) -> bool {
    use std::io::{Read, Write};
    let Ok(mut stream) = std::net::TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
        Duration::from_millis(300),
    ) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(800)));
    if stream
        .write_all(b"GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
        .is_err()
    {
        return false;
    }
    let mut buf = [0_u8; 64];
    match stream.read(&mut buf) {
        Ok(n) if n > 12 => buf[..n].starts_with(b"HTTP/1.1 200") || buf[..n].starts_with(b"HTTP/1.0 200"),
        _ => false,
    }
}

/// Extracts the llama.cpp release zip into `dest`, rejecting unsafe paths.
pub fn extract_zip_safe(archive: &Path, dest: &Path) -> Result<(), AppError> {
    let file = std::fs::File::open(archive)?;
    let mut zip = zip::ZipArchive::new(file)
        .map_err(|err| AppError::Model(format!("El archivo del motor de IA está dañado ({err}).")))?;
    std::fs::create_dir_all(dest)?;
    for i in 0..zip.len() {
        let mut entry = zip
            .by_index(i)
            .map_err(|err| AppError::Model(format!("Entrada dañada en el archivo del motor ({err}).")))?;
        let Some(rel) = entry.enclosed_name() else {
            return Err(AppError::Model("Ruta insegura en el archivo del motor de IA.".to_string()));
        };
        let target = dest.join(rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&target)?;
            continue;
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut out = std::fs::File::create(&target)?;
        std::io::copy(&mut entry, &mut out)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_reports_missing_runtime() {
        let dir = std::env::temp_dir().join(format!("transcriptor_llm_{}", uuid::Uuid::new_v4()));
        let srv = LocalLlmServer::new();
        let st = srv.status(&dir);
        assert!(!st.running && !st.runtime_installed);
        let err = srv
            .ensure_running(&dir, "x", &dir.join("m.gguf"), 4096, &[LlamaBackend::Cpu])
            .expect_err("no runtime");
        assert!(err.to_string().contains("motor de IA local"));
    }

    #[test]
    fn zip_extraction_rejects_nothing_safe_and_writes_files() {
        let dir = std::env::temp_dir().join(format!("transcriptor_zip_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let zip_path = dir.join("r.zip");
        {
            let f = std::fs::File::create(&zip_path).expect("create");
            let mut w = zip::ZipWriter::new(f);
            w.start_file("llama-server.exe", zip::write::SimpleFileOptions::default())
                .expect("start");
            std::io::Write::write_all(&mut w, b"MZ").expect("write");
            w.finish().expect("finish");
        }
        extract_zip_safe(&zip_path, &dir.join("out")).expect("extract");
        assert!(dir.join("out").join("llama-server.exe").is_file());
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod live_server {
    use super::*;

    /// Starts each installed llama.cpp build through the app's own code path and
    /// times a short completion. Run manually:
    /// `LLM_BENCH_MODELS=<dir with llama.cpp*, llama.cpp-cuda, llama.cpp-cpu> LLM_BENCH_MODEL=<gguf> cargo test --release --lib live_server -- --ignored --nocapture --test-threads=1`
    #[test]
    #[ignore = "needs LLM_BENCH_MODELS and LLM_BENCH_MODEL"]
    fn each_backend_starts_and_answers() {
        let (Ok(dir), Ok(model)) = (std::env::var("LLM_BENCH_MODELS"), std::env::var("LLM_BENCH_MODEL")) else {
            return;
        };
        let dir = PathBuf::from(dir);
        for backend in LlamaBackend::all() {
            if !server_exe_for(&dir, backend).is_file() {
                println!("{:?}: no instalado", backend);
                continue;
            }
            let srv = LocalLlmServer::new();
            let started = Instant::now();
            let url = srv
                .ensure_running(&dir, "bench", Path::new(&model), 4096, &[backend])
                .expect("server starts");
            let load = started.elapsed();
            let port: u16 = url.trim_end_matches("/v1").rsplit(':').next().and_then(|p| p.parse().ok()).expect("port");
            let body = r#"{"messages":[{"role":"user","content":"Resume en una frase: la reunión trató el presupuesto de 2027 y se acordó revisarlo en enero."}],"max_tokens":64,"temperature":0}"#;
            let t = Instant::now();
            let reply = post_json(port, "/v1/chat/completions", body);
            let json: serde_json::Value = serde_json::from_str(&reply).expect("json reply");
            let text = json["choices"][0]["message"]["content"].as_str().unwrap_or("").trim().to_string();
            let tps = json["timings"]["predicted_per_second"].as_f64().unwrap_or(0.0);
            println!(
                "{:?}: arranque {:.1}s · respuesta {} ms · {:.0} tok/s · \"{}\"",
                backend,
                load.as_secs_f32(),
                t.elapsed().as_millis(),
                tps,
                text.chars().take(90).collect::<String>()
            );
            assert!(!text.is_empty(), "{backend:?} returned no text");
            srv.stop();
        }
    }

    fn post_json(port: u16, path: &str, body: &str) -> String {
        use std::io::{Read, Write};
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).expect("connect");
        let req = format!(
            "POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        s.write_all(req.as_bytes()).expect("write");
        let mut out = String::new();
        s.read_to_string(&mut out).expect("read");
        let body = out.split_once("\r\n\r\n").map(|(_, b)| b.to_string()).unwrap_or_default();
        // Tolerate a chunked body: keep from the first '{' to the last '}'.
        match (body.find('{'), body.rfind('}')) {
            (Some(a), Some(b)) => body[a..=b].to_string(),
            _ => body,
        }
    }
}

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

/// Folder (inside the models dir) where the llama.cpp runtime is extracted.
pub const LLAMA_RUNTIME_DIR: &str = "llama.cpp";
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
}

struct RunningServer {
    child: Child,
    model_id: String,
    model_path: PathBuf,
    port: u16,
    ctx: u32,
}

pub struct LocalLlmServer {
    inner: Mutex<Option<RunningServer>>,
}

impl Default for LocalLlmServer {
    fn default() -> Self {
        Self::new()
    }
}

pub fn runtime_dir(models_dir: &Path) -> PathBuf {
    models_dir.join(LLAMA_RUNTIME_DIR)
}

pub fn server_exe(models_dir: &Path) -> PathBuf {
    runtime_dir(models_dir).join(LLAMA_SERVER_EXE)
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

    pub fn status(&self, models_dir: &Path) -> LocalLlmStatus {
        let mut guard = match self.inner.lock() {
            Ok(g) => g,
            Err(_) => {
                return LocalLlmStatus {
                    running: false,
                    model_id: None,
                    base_url: None,
                    runtime_installed: server_exe(models_dir).is_file(),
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
            runtime_installed: server_exe(models_dir).is_file(),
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
        use_gpu: bool,
    ) -> Result<String, AppError> {
        let exe = server_exe(models_dir);
        if !exe.is_file() {
            return Err(AppError::Ai(
                "Falta el motor de IA local. Descárgalo en Modelos → Asistente IA (llama.cpp).".to_string(),
            ));
        }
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
            if alive && srv.model_path == model_path && srv.ctx >= ctx {
                return Ok(format!("http://127.0.0.1:{}/v1", srv.port));
            }
            let _ = srv.child.kill();
            let _ = srv.child.wait();
            *guard = None;
        }

        let port = free_local_port()?;
        let threads = std::thread::available_parallelism()
            .map(|n| n.get().saturating_sub(1).max(1))
            .unwrap_or(4);
        let mut cmd = Command::new(&exe);
        cmd.current_dir(runtime_dir(models_dir))
            .arg("--model")
            .arg(model_path)
            .args(["--host", "127.0.0.1", "--port", &port.to_string()])
            .args(["--ctx-size", &ctx.to_string()])
            .args(["--threads", &threads.to_string()])
            .args(["--n-gpu-layers", if use_gpu { "999" } else { "0" }])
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

        info!(model_id, port, ctx, "Servidor de IA local listo");
        *guard = Some(RunningServer {
            child,
            model_id: model_id.to_string(),
            model_path: model_path.to_path_buf(),
            port,
            ctx,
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
            .ensure_running(&dir, "x", &dir.join("m.gguf"), 4096, false)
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

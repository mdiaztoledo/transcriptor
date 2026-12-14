use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use reqwest::header::RANGE;
use reqwest::StatusCode;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter};
use tracing::info;

use crate::error::AppError;
use crate::models::catalog::{ModelRegistry, EMBEDDING_E5_SMALL_MODEL_ID};
use crate::models::{DownloadProgressEvent, DownloadState, ModelCatalogEntry};

const CONTROL_RUN: u8 = 0;
const CONTROL_PAUSE: u8 = 1;
const CONTROL_CANCEL: u8 = 2;

const PROGRESS_EMIT_INTERVAL: Duration = Duration::from_millis(100);

pub struct ModelDownloader {
    controls: Mutex<HashMap<String, Arc<AtomicU8>>>,
    states: Mutex<HashMap<String, DownloadState>>,
    /// One lock per model id: two downloads of the same model would write the same
    /// `.part` file at once and corrupt it (the wizard, a library question and the
    /// startup prefetch can all ask for the same model).
    in_flight: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl Default for ModelDownloader {
    fn default() -> Self {
        Self::new()
    }
}

impl ModelDownloader {
    pub fn new() -> Self {
        Self {
            controls: Mutex::new(HashMap::new()),
            states: Mutex::new(HashMap::new()),
            in_flight: Mutex::new(HashMap::new()),
        }
    }

    pub fn snapshot_states(&self) -> HashMap<String, DownloadState> {
        self.states
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn pause(&self, model_id: &str) -> Result<(), AppError> {
        if let Ok(guard) = self.controls.lock() {
            if let Some(flag) = guard.get(model_id) {
                flag.store(CONTROL_PAUSE, Ordering::Release);
            }
        }
        self.set_state(model_id, DownloadState::Paused);
        Ok(())
    }

    pub fn cancel(&self, model_id: &str, models_dir: &Path, registry_path: &Path) -> Result<(), AppError> {
        let mut active = false;
        if let Ok(guard) = self.controls.lock() {
            if let Some(flag) = guard.get(model_id) {
                flag.store(CONTROL_CANCEL, Ordering::Release);
                active = true;
            }
        }
        if !active {
            if let Some(entry) = crate::models::catalog::find_any_entry(model_id, registry_path) {
                for suffix in [".part", ".tar.bz2.part", ".zip.part"] {
                    let part_path = models_dir.join(format!("{}{}", entry.filename, suffix));
                    if part_path.is_file() {
                        let _ = std::fs::remove_file(&part_path);
                    }
                }
            }
        }
        self.set_state(model_id, DownloadState::Idle);
        Ok(())
    }

    fn set_state(&self, model_id: &str, state: DownloadState) {
        if let Ok(mut guard) = self.states.lock() {
            guard.insert(model_id.to_string(), state);
        }
    }

    pub async fn download_model(
        &self,
        model_id: &str,
        models_dir: &Path,
        registry_path: &Path,
        app: Option<AppHandle>,
    ) -> Result<PathBuf, AppError> {
        let entry = crate::models::catalog::find_any_entry(model_id, registry_path).ok_or_else(|| {
            AppError::Model(format!(
                "El modelo '{model_id}' no existe en el catálogo descargable."
            ))
        })?;

        // A second request for a model already downloading waits for the first one,
        // then finds it installed (download_entry_to_dir returns at once in that case).
        let gate = {
            let mut map = self
                .in_flight
                .lock()
                .map_err(|_| AppError::Model("No se pudo acceder al controlador de descargas.".to_string()))?;
            Arc::clone(map.entry(model_id.to_string()).or_default())
        };
        let _only_one = gate.lock().await;

        let control = {
            let mut guard = self.controls.lock().map_err(|_| {
                AppError::Model("No se pudo acceder al controlador de descargas.".to_string())
            })?;
            let flag = Arc::new(AtomicU8::new(CONTROL_RUN));
            guard.insert(model_id.to_string(), Arc::clone(&flag));
            flag
        };

        self.set_state(model_id, DownloadState::Downloading);
        let result = download_entry_to_dir(
            &entry,
            models_dir,
            registry_path,
            Some(&control),
            app.as_ref(),
        )
        .await;

        if let Ok(mut guard) = self.controls.lock() {
            guard.remove(model_id);
        }

        match &result {
            Ok(_) => self.set_state(model_id, DownloadState::Completed),
            Err(_) => {
                let state = match control.load(Ordering::Acquire) {
                    CONTROL_PAUSE => DownloadState::Paused,
                    CONTROL_CANCEL => DownloadState::Idle,
                    _ => DownloadState::Error,
                };
                self.set_state(model_id, state);
            }
        }

        result
    }
}

/// Downloads a catalog model into `models_dir` with HTTP Range resume, progress events, and SHA256 verification.
pub async fn download_entry_to_dir(
    entry: &ModelCatalogEntry,
    models_dir: &Path,
    registry_path: &Path,
    control: Option<&Arc<AtomicU8>>,
    app: Option<&AppHandle>,
) -> Result<PathBuf, AppError> {
    std::fs::create_dir_all(models_dir)?;

    let is_zip = entry.url.ends_with(".zip");
    let is_archive = entry.url.ends_with(".tar.bz2") || is_zip;
    let final_path = models_dir.join(&entry.filename);
    let ready_marker = crate::models::catalog::installed_marker(entry, models_dir);
    if ready_marker.exists() {
        if is_archive {
            return Ok(final_path);
        }
        if let Some(expected_sha) = entry.sha256.as_deref() {
            let actual_sha = compute_file_sha256(&final_path)?;
            if !actual_sha.eq_ignore_ascii_case(expected_sha) {
                std::fs::remove_file(&final_path)?;
            } else {
                ensure_auxiliary_files(entry, &final_path).await?;
                return Ok(final_path);
            }
        } else {
            ensure_auxiliary_files(entry, &final_path).await?;
            return Ok(final_path);
        }
    }

    let part_path = if is_zip {
        models_dir.join(format!("{}.zip.part", entry.filename))
    } else if is_archive {
        models_dir.join(format!("{}.tar.bz2.part", entry.filename))
    } else {
        models_dir.join(format!("{}.part", entry.filename))
    };
    if let Some(parent) = part_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut existing_bytes = std::fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);

    // A big download must never fill the disk the recordings are saved on: keep 2 GB free
    // for them (zip engines also need room to unpack, hence the extra margin).
    let needed = entry.size_bytes.saturating_sub(existing_bytes);
    let unpack_extra = if is_archive { entry.size_bytes } else { 0 };
    if let Some(free) = free_disk_bytes(models_dir) {
        const RESERVE: u64 = 2 * 1024 * 1024 * 1024;
        if free < needed.saturating_add(unpack_extra).saturating_add(RESERVE) {
            return Err(AppError::Model(format!(
                "No hay espacio suficiente en el disco para descargar «{}»: necesita unos {:.1} GB y quedan {:.1} GB libres (se dejan 2 GB de reserva para tus grabaciones). Libera espacio o cambia la carpeta de modelos en Ajustes → Almacenamiento.",
                entry.name,
                (needed + unpack_extra) as f64 / 1e9,
                free as f64 / 1e9
            )));
        }
    }

    let client = reqwest::Client::builder()
        .user_agent("Transcriptor")
        .connect_timeout(Duration::from_secs(20))
        // No data for 60 s means a dead connection: fail (the download can be resumed)
        // instead of hanging forever with pause/cancel unanswered.
        .read_timeout(Duration::from_secs(60))
        .build()
        .map_err(|err| {
            AppError::Network(format!("No se pudo inicializar el cliente HTTP ({err})."))
        })?;

    let mut request = client.get(&entry.url);
    if existing_bytes > 0 {
        request = request.header(RANGE, format!("bytes={existing_bytes}-"));
    }

    let response = request.send().await.map_err(|err| {
        AppError::Network(format!(
            "No se pudo conectar para descargar '{}': {err}",
            entry.name
        ))
    })?;

    let status = response.status();
    if status == StatusCode::RANGE_NOT_SATISFIABLE {
        let _ = std::fs::remove_file(&part_path);
        return Err(AppError::Network(format!(
            "El archivo parcial de '{}' era inválido; vuelve a iniciar la descarga.",
            entry.name
        )));
    }

    if !status.is_success() {
        return Err(AppError::Network(format!(
            "El servidor respondió con estado HTTP {} al descargar '{}'.",
            status.as_u16(),
            entry.name
        )));
    }

    let resume_accepted = existing_bytes > 0 && status == StatusCode::PARTIAL_CONTENT;
    if !resume_accepted {
        existing_bytes = 0;
    }

    let total_bytes = if resume_accepted {
        response
            .content_length()
            .map(|rem| existing_bytes.saturating_add(rem))
            .unwrap_or(entry.size_bytes)
    } else {
        response.content_length().unwrap_or(entry.size_bytes)
    };

    let mut file = if resume_accepted {
        let mut f = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&part_path)?;
        f.seek(SeekFrom::End(0))?;
        f
    } else {
        OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&part_path)?
    };

    let mut downloaded = existing_bytes;
    let started_at = Instant::now();
    let mut session_bytes = 0_u64;
    let mut last_emit = Instant::now();

    emit_progress(
        app,
        DownloadProgressEvent {
            model_id: entry.id.clone(),
            status: DownloadState::Downloading,
            downloaded_bytes: downloaded,
            total_bytes,
            speed_bytes_per_sec: 0.0,
            percent: calc_percent(downloaded, total_bytes),
            message: None,
        },
    );

    let mut stream = response.bytes_stream();
    while let Some(chunk_res) = stream.next().await {
        if let Some(ctrl) = control {
            match ctrl.load(Ordering::Acquire) {
                CONTROL_PAUSE => {
                    let _ = file.flush();
                    emit_progress(
                        app,
                        DownloadProgressEvent {
                            model_id: entry.id.clone(),
                            status: DownloadState::Paused,
                            downloaded_bytes: downloaded,
                            total_bytes,
                            speed_bytes_per_sec: 0.0,
                            percent: calc_percent(downloaded, total_bytes),
                            message: Some("Descarga en pausa.".to_string()),
                        },
                    );
                    return Err(AppError::Model("Descarga pausada por el usuario.".to_string()));
                }
                CONTROL_CANCEL => {
                    drop(file);
                    let _ = std::fs::remove_file(&part_path);
                    emit_progress(
                        app,
                        DownloadProgressEvent {
                            model_id: entry.id.clone(),
                            status: DownloadState::Idle,
                            downloaded_bytes: 0,
                            total_bytes,
                            speed_bytes_per_sec: 0.0,
                            percent: 0.0,
                            message: Some("Descarga cancelada.".to_string()),
                        },
                    );
                    return Err(AppError::Model(
                        "Descarga cancelada por el usuario.".to_string(),
                    ));
                }
                _ => {}
            }
        }

        let chunk = chunk_res.map_err(|err| {
            AppError::Network(format!(
                "Se interrumpió la descarga de '{}': {err}",
                entry.name
            ))
        })?;

        file.write_all(&chunk)?;
        let len = chunk.len() as u64;
        downloaded = downloaded.saturating_add(len);
        session_bytes = session_bytes.saturating_add(len);

        if last_emit.elapsed() >= PROGRESS_EMIT_INTERVAL {
            let secs = started_at.elapsed().as_secs_f64().max(0.001);
            emit_progress(
                app,
                DownloadProgressEvent {
                    model_id: entry.id.clone(),
                    status: DownloadState::Downloading,
                    downloaded_bytes: downloaded,
                    total_bytes,
                    speed_bytes_per_sec: (session_bytes as f64) / secs,
                    percent: calc_percent(downloaded, total_bytes),
                    message: None,
                },
            );
            last_emit = Instant::now();
        }
    }

    file.flush()?;
    drop(file);

    emit_progress(
        app,
        DownloadProgressEvent {
            model_id: entry.id.clone(),
            status: DownloadState::Verifying,
            downloaded_bytes: downloaded,
            total_bytes,
            speed_bytes_per_sec: 0.0,
            percent: 100.0,
            message: Some("Verificando integridad SHA256...".to_string()),
        },
    );

    let sha256_hex = tokio::task::spawn_blocking({
        let path_clone = part_path.clone();
        move || compute_file_sha256(&path_clone)
    })
    .await
    .map_err(|err| AppError::Model(format!("Fallo verificando SHA256 ({err}).")))??;

    if let Some(expected) = entry.sha256.as_deref() {
        if !sha256_hex.eq_ignore_ascii_case(expected) {
            let _ = std::fs::remove_file(&part_path);
            emit_progress(
                app,
                DownloadProgressEvent {
                    model_id: entry.id.clone(),
                    status: DownloadState::Error,
                    downloaded_bytes: downloaded,
                    total_bytes,
                    speed_bytes_per_sec: 0.0,
                    percent: 0.0,
                    message: Some("La suma SHA256 no coincide.".to_string()),
                },
            );
            return Err(AppError::Model(format!(
                "Error de integridad SHA256 para '{}': esperado {expected}, obtenido {sha256_hex}.",
                entry.name
            )));
        }
    }

    if is_archive {
        emit_progress(
            app,
            DownloadProgressEvent {
                model_id: entry.id.clone(),
                status: DownloadState::Verifying,
                downloaded_bytes: downloaded,
                total_bytes,
                speed_bytes_per_sec: 0.0,
                percent: 100.0,
                message: Some("Descomprimiendo…".to_string()),
            },
        );

        let part_clone = part_path.clone();
        let models_clone = models_dir.to_path_buf();
        let zip_dest = final_path.clone();
        tokio::task::spawn_blocking(move || {
            if is_zip {
                // Extract next to the final folder, then swap it in atomically so an
                // interrupted extraction never looks "installed".
                let staging = zip_dest.with_extension("extracting");
                let _ = std::fs::remove_dir_all(&staging);
                crate::ai::local_llm::extract_zip_safe(&part_clone, &staging)?;
                if zip_dest.exists() {
                    // Move the old engine aside whole and swap the new one in; if the
                    // swap fails, the old engine is put back. (The caller has already
                    // stopped any server running from it.) Deleting file by file could
                    // leave half an engine behind when something is locked.
                    let old = zip_dest.with_extension("old");
                    let _ = std::fs::remove_dir_all(&old);
                    if let Err(err) = std::fs::rename(&zip_dest, &old) {
                        let _ = std::fs::remove_dir_all(&staging);
                        return Err(AppError::Model(format!(
                            "No se pudo reemplazar el motor ({err}). Cierra Transcriptor y vuelve a intentarlo."
                        )));
                    }
                    if let Err(err) = std::fs::rename(&staging, &zip_dest) {
                        let _ = std::fs::rename(&old, &zip_dest);
                        return Err(err.into());
                    }
                    // A server that somehow still runs keeps `old` partly locked: leaving
                    // the leftovers is harmless, the next replace cleans them.
                    let _ = std::fs::remove_dir_all(&old);
                } else {
                    std::fs::rename(&staging, &zip_dest)?;
                }
                Ok(())
            } else {
                extract_tar_bz2_safe(&part_clone, &models_clone)
            }
        })
        .await
        .map_err(|err| AppError::Model(format!("Fallo descomprimiendo modelo ({err}).")))??;

        let _ = std::fs::remove_file(&part_path);
        if entry.id == crate::models::catalog::LlamaBackend::Cuda.id() {
            install_cuda_runtime_dlls(&final_path, app, &entry.id).await?;
        }
        if !ready_marker.exists() {
            return Err(AppError::Model(format!(
                "El archivo descomprimido no generó la carpeta esperada '{}'.",
                final_path.display()
            )));
        }
    } else {
        if let Some(parent) = final_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if final_path.exists() {
            let _ = std::fs::remove_file(&final_path);
        }
        std::fs::rename(&part_path, &final_path)?;
        ensure_auxiliary_files(entry, &final_path).await?;
    }

    let mut registry = ModelRegistry::load(registry_path)?;
    registry
        .verified_hashes
        .insert(entry.id.clone(), sha256_hex.clone());
    registry.save(registry_path)?;

    info!(model_id = %entry.id, sha256 = %sha256_hex, path = %final_path.display(), "Modelo descargado y verificado");

    emit_progress(
        app,
        DownloadProgressEvent {
            model_id: entry.id.clone(),
            status: DownloadState::Completed,
            downloaded_bytes: downloaded,
            total_bytes: downloaded.max(total_bytes),
            speed_bytes_per_sec: 0.0,
            percent: 100.0,
            message: Some("Descarga completada y verificada.".to_string()),
        },
    );

    Ok(final_path)
}

/// Free bytes on the volume that holds `path`; `None` when Windows cannot say.
#[cfg(windows)]
fn free_disk_bytes(path: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    // The folder may not exist yet: ask about the closest existing parent.
    let mut dir = path;
    while !dir.exists() {
        dir = dir.parent()?;
    }
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut free = 0_u64;
    // SAFETY: `wide` is a valid NUL-terminated path and `free` a valid out pointer.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(wide.as_ptr()), Some(&mut free), None, None).ok()? };
    Some(free)
}

#[cfg(not(windows))]
fn free_disk_bytes(_path: &Path) -> Option<u64> {
    None
}

/// The CUDA build of llama-server ships without the CUDA runtime; the release
/// publishes those DLLs (cudart, cublas) in a separate zip that goes next to the exe.
async fn install_cuda_runtime_dlls(runtime_dir: &Path, app: Option<&AppHandle>, model_id: &str) -> Result<(), AppError> {
    use crate::models::catalog::{cuda_runtime_url, CUDA_RUNTIME_SHA256, CUDA_RUNTIME_SIZE};
    if runtime_dir.join("cudart64_12.dll").is_file() {
        return Ok(());
    }
    emit_progress(
        app,
        DownloadProgressEvent {
            model_id: model_id.to_string(),
            status: DownloadState::Downloading,
            downloaded_bytes: 0,
            total_bytes: CUDA_RUNTIME_SIZE,
            speed_bytes_per_sec: 0.0,
            percent: 0.0,
            message: Some("Descargando las librerías CUDA…".to_string()),
        },
    );
    let client = reqwest::Client::builder()
        .user_agent("Transcriptor")
        .connect_timeout(Duration::from_secs(20))
        .read_timeout(Duration::from_secs(60))
        .build()
        .map_err(|err| AppError::Network(format!("No se pudo inicializar el cliente HTTP ({err}).")))?;
    let resp = client
        .get(cuda_runtime_url())
        .send()
        .await
        .map_err(|err| AppError::Network(format!("No se pudieron descargar las librerías CUDA: {err}")))?;
    if !resp.status().is_success() {
        return Err(AppError::Network(format!(
            "Error HTTP {} al descargar las librerías CUDA.",
            resp.status().as_u16()
        )));
    }
    let zip_path = runtime_dir.with_extension("cudart.zip.part");
    let mut file = std::fs::File::create(&zip_path)?;
    let mut stream = resp.bytes_stream();
    let mut downloaded = 0_u64;
    let mut last_emit = Instant::now();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|err| AppError::Network(format!("Se interrumpió la descarga de las librerías CUDA: {err}")))?;
        file.write_all(&chunk)?;
        downloaded += chunk.len() as u64;
        if last_emit.elapsed() >= PROGRESS_EMIT_INTERVAL {
            last_emit = Instant::now();
            emit_progress(
                app,
                DownloadProgressEvent {
                    model_id: model_id.to_string(),
                    status: DownloadState::Downloading,
                    downloaded_bytes: downloaded,
                    total_bytes: CUDA_RUNTIME_SIZE,
                    speed_bytes_per_sec: 0.0,
                    percent: calc_percent(downloaded, CUDA_RUNTIME_SIZE),
                    message: Some("Descargando las librerías CUDA…".to_string()),
                },
            );
        }
    }
    file.flush()?;
    drop(file);
    let zip_clone = zip_path.clone();
    let sha = tokio::task::spawn_blocking(move || compute_file_sha256(&zip_clone))
        .await
        .map_err(|err| AppError::Model(format!("Fallo verificando SHA256 ({err}).")))??;
    if !sha.eq_ignore_ascii_case(CUDA_RUNTIME_SHA256) {
        let _ = std::fs::remove_file(&zip_path);
        return Err(AppError::Model("Las librerías CUDA descargadas no superan la verificación SHA-256.".to_string()));
    }
    let dest = runtime_dir.to_path_buf();
    let zip_clone = zip_path.clone();
    tokio::task::spawn_blocking(move || crate::ai::local_llm::extract_zip_safe(&zip_clone, &dest))
        .await
        .map_err(|err| AppError::Model(format!("Fallo descomprimiendo las librerías CUDA ({err}).")))??;
    let _ = std::fs::remove_file(&zip_path);
    Ok(())
}

async fn ensure_auxiliary_files(
    entry: &ModelCatalogEntry,
    final_path: &Path,
) -> Result<(), AppError> {
    if entry.id != EMBEDDING_E5_SMALL_MODEL_ID {
        return Ok(());
    }

    let Some(parent_dir) = final_path.parent() else {
        return Ok(());
    };
    let tokenizer_path = parent_dir.join("tokenizer.json");
    if tokenizer_path.is_file() {
        return Ok(());
    }

    let client = reqwest::Client::builder()
        .user_agent("Transcriptor")
        .connect_timeout(Duration::from_secs(20))
        // No data for 60 s means a dead connection: fail (the download can be resumed)
        // instead of hanging forever with pause/cancel unanswered.
        .read_timeout(Duration::from_secs(60))
        .build()
        .map_err(|err| {
            AppError::Network(format!("No se pudo inicializar descarga de tokenizer ({err})."))
        })?;

    let resp = client
        .get("https://huggingface.co/Xenova/multilingual-e5-small/resolve/main/tokenizer.json")
        .send()
        .await
        .map_err(|err| {
            AppError::Network(format!(
                "No se pudo descargar tokenizer.json para multilingual-e5-small: {err}"
            ))
        })?;

    if !resp.status().is_success() {
        return Err(AppError::Network(format!(
            "Error HTTP {} al descargar tokenizer.json para multilingual-e5-small.",
            resp.status().as_u16()
        )));
    }

    let bytes = resp.bytes().await.map_err(|err| {
        AppError::Network(format!("Error leyendo tokenizer.json ({err})."))
    })?;
    std::fs::create_dir_all(parent_dir)?;
    std::fs::write(&tokenizer_path, &bytes)?;
    Ok(())
}

pub fn extract_tar_bz2_safe(archive_path: &Path, dest_dir: &Path) -> Result<(), AppError> {
    let file = std::fs::File::open(archive_path)?;
    let decoder = bzip2::read::BzDecoder::new(file);
    let mut archive = tar::Archive::new(decoder);

    let entries = archive.entries().map_err(|err| {
        AppError::Model(format!("No se pudo leer el archivo tar.bz2 ({err})."))
    })?;

    for entry_res in entries {
        let mut entry = entry_res.map_err(|err| {
            AppError::Model(format!("Entrada corrupta en archivo tar.bz2 ({err})."))
        })?;
        let rel_path = entry
            .path()
            .map_err(|err| AppError::Model(format!("Ruta inválida en tar.bz2 ({err}).")))?
            .into_owned();

        let has_unsafe_component = rel_path.is_absolute()
            || rel_path
                .components()
                .any(|c| matches!(c, Component::ParentDir | Component::Prefix(_) | Component::RootDir));
        if has_unsafe_component {
            return Err(AppError::Model(format!(
                "Ruta insegura detectada en archivo tar.bz2: {}",
                rel_path.display()
            )));
        }

        let target = dest_dir.join(&rel_path);
        if entry.header().entry_type().is_dir() {
            std::fs::create_dir_all(&target)?;
        } else if entry.header().entry_type().is_file() {
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            entry.unpack(&target).map_err(|err| {
                AppError::Model(format!(
                    "Error extrayendo '{}': {err}",
                    rel_path.display()
                ))
            })?;
        }
    }

    Ok(())
}

pub fn compute_file_sha256(path: &Path) -> Result<String, AppError> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];

    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }

    let digest = hasher.finalize();
    Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
}

fn calc_percent(downloaded: u64, total: u64) -> f32 {
    if total == 0 {
        return 0.0;
    }
    (((downloaded as f64) / (total as f64)) * 100.0).clamp(0.0, 100.0) as f32
}

fn emit_progress(app: Option<&AppHandle>, event: DownloadProgressEvent) {
    if let Some(handle) = app {
        let _ = handle.emit("model:download-progress", event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Real download of the small library-search model into an empty folder, through
    /// the same code the app uses. Run manually: `cargo test --lib real_e5 -- --ignored`.
    #[test]
    #[ignore = "downloads ~118 MB from Hugging Face"]
    fn real_e5_download_and_embedding_works() {
        let dir = std::env::temp_dir().join(format!("transcriptor_e5_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let registry = dir.join("models_registry.json");
        let entry = crate::models::catalog::find_catalog_entry(EMBEDDING_E5_SMALL_MODEL_ID).expect("entry");
        let rt = tokio::runtime::Runtime::new().expect("rt");
        let path = rt
            .block_on(download_entry_to_dir(&entry, &dir, &registry, None, None))
            .expect("download");
        assert!(path.is_file(), "model file must exist");
        assert!(dir.join("multilingual-e5-small").join("tokenizer.json").is_file(), "tokenizer must come with it");
        let provider = crate::ai::embeddings::LocalOnnxEmbeddingProvider::load(&path).expect("loads");
        use crate::ai::embeddings::EmbeddingProvider;
        let a = rt.block_on(provider.embed_query("presupuesto del año que viene")).expect("embed a");
        let b = rt.block_on(provider.embed_query("cuánto dinero tenemos para 2027")).expect("embed b");
        let c = rt.block_on(provider.embed_query("la receta de la tortilla de patatas")).expect("embed c");
        let cos = |x: &[f32], y: &[f32]| x.iter().zip(y).map(|(p, q)| p * q).sum::<f32>();
        println!("dim {} · similar {:.3} · distinto {:.3}", a.len(), cos(&a, &b), cos(&a, &c));
        assert_eq!(a.len(), 384);
        assert!(cos(&a, &b) > cos(&a, &c), "related sentences must be closer than unrelated ones");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The scenario the wizard creates: the same model requested twice at once (startup
    /// prefetch + wizard + a library question). Must download once, intact.
    #[test]
    #[ignore = "downloads ~118 MB from Hugging Face"]
    fn two_simultaneous_downloads_of_one_model_do_not_corrupt_it() {
        let dir = std::env::temp_dir().join(format!("transcriptor_dup_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let registry = dir.join("models_registry.json");
        let rt = tokio::runtime::Runtime::new().expect("rt");
        let dl = std::sync::Arc::new(ModelDownloader::new());
        let (d1, d2) = (dl.clone(), dl.clone());
        let (r1, r2) = (dir.clone(), registry.clone());
        let (r3, r4) = (dir.clone(), registry.clone());
        let started = std::time::Instant::now();
        let (a, b) = rt.block_on(async move {
            let t1 = tokio::spawn(async move { d1.download_model(EMBEDDING_E5_SMALL_MODEL_ID, &r1, &r2, None).await });
            let t2 = tokio::spawn(async move { d2.download_model(EMBEDDING_E5_SMALL_MODEL_ID, &r3, &r4, None).await });
            (t1.await.expect("join"), t2.await.expect("join"))
        });
        let (a, b) = (a.expect("first download"), b.expect("second download must not fail"));
        assert_eq!(a, b);
        assert!(!dir.join("multilingual-e5-small").join("model_quantized.onnx.part").exists(), "no leftover partial file");
        let provider = crate::ai::embeddings::LocalOnnxEmbeddingProvider::load(&a).expect("the file must be intact and load");
        use crate::ai::embeddings::EmbeddingProvider;
        let v = rt.block_on(provider.embed_query("prueba")).expect("embeds");
        assert_eq!(v.len(), 384);
        println!("dos peticiones simultáneas -> un archivo íntegro en {:.1} s", started.elapsed().as_secs_f32());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(windows)]
    #[test]
    fn free_disk_space_matches_windows() {
        let dir = std::env::temp_dir();
        let ours = free_disk_bytes(&dir.join("no").join("existe").join("todavia")).expect("free space");
        // Independent answer from PowerShell for the same volume.
        let drive = dir.to_string_lossy().chars().next().expect("drive").to_string();
        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", &format!("(Get-PSDrive {drive}).Free")])
            .output()
            .expect("powershell");
        let theirs: u64 = String::from_utf8_lossy(&out.stdout).trim().parse().expect("number");
        let diff = ours.abs_diff(theirs);
        assert!(diff < 2 * 1024 * 1024 * 1024, "ours {ours} vs powershell {theirs}");
        assert!(ours > 0);
    }

    #[test]
    fn sha256_verification_matches_known_digest() {
        let dir = std::env::temp_dir().join(format!(
            "transcriptor_sha_test_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        std::fs::create_dir_all(&dir).expect("temp dir created");
        let file = dir.join("sample.bin");
        std::fs::write(&file, b"abc").expect("sample written");

        let digest = compute_file_sha256(&file).expect("sha256 computed");
        assert_eq!(
            digest,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extracts_tar_bz2_safely_into_destination_directory() {
        let dir = std::env::temp_dir().join(format!(
            "transcriptor_tar_test_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        std::fs::create_dir_all(&dir).expect("temp dir created");

        let archive_path = dir.join("model.tar.bz2");
        {
            let tar_file = std::fs::File::create(&archive_path).expect("create tar.bz2");
            let encoder = bzip2::write::BzEncoder::new(tar_file, bzip2::Compression::fast());
            let mut builder = tar::Builder::new(encoder);

            let payload = b"tokens-mock";
            let mut header = tar::Header::new_gnu();
            header.set_size(payload.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            builder
                .append_data(&mut header, "demo-model/tokens.txt", &payload[..])
                .expect("append entry");
            builder.finish().expect("finish tar");
        }

        let extract_dir = dir.join("out");
        std::fs::create_dir_all(&extract_dir).expect("extract dir created");
        extract_tar_bz2_safe(&archive_path, &extract_dir).expect("safe extract succeeds");

        let extracted_file = extract_dir.join("demo-model").join("tokens.txt");
        assert!(extracted_file.is_file());
        assert_eq!(
            std::fs::read_to_string(extracted_file).expect("read extracted"),
            "tokens-mock"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}

//! Looking for a newer Transcriptor on GitHub and installing it.
//!
//! The latest published release of the project repository is read, its version compared
//! with the running one, and — if it is newer — its installer is downloaded, checked
//! against the SHA-256 GitHub publishes for it, and run. Nothing about the user or the
//! machine is sent: it is one anonymous GET of a public page.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use crate::error::AppError;

const LATEST_RELEASE_API: &str = "https://api.github.com/repos/mdiaztoledo/transcriptor/releases/latest";
/// Installers are only taken from this place, whatever the release says.
const DOWNLOAD_PREFIX: &str = "https://github.com/mdiaztoledo/transcriptor/releases/download/";

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallerAsset {
    pub name: String,
    pub url: String,
    pub size_bytes: u64,
    /// Lower-case hex SHA-256 published by GitHub (absent on very old releases).
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub current: String,
    pub latest: String,
    pub is_newer: bool,
    /// The release notes, as written.
    pub notes: String,
    pub page_url: String,
    pub published_at: Option<String>,
    /// The installer to run; `None` when the release has none we can use.
    pub installer: Option<InstallerAsset>,
}

#[derive(Deserialize)]
struct RawAsset {
    name: String,
    #[serde(default)]
    size: u64,
    browser_download_url: String,
    #[serde(default)]
    digest: Option<String>,
}

#[derive(Deserialize)]
struct RawRelease {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<RawAsset>,
}

/// `v0.10.2` / `0.10.2` → `[0, 10, 2]`. A suffix such as `-beta` is ignored.
pub fn parse_version(text: &str) -> Option<Vec<u64>> {
    let core = text.trim().trim_start_matches(['v', 'V']);
    let core = core.split(['-', '+']).next()?;
    let parts: Vec<u64> = core.split('.').map(|p| p.parse::<u64>().ok()).collect::<Option<_>>()?;
    if parts.is_empty() {
        None
    } else {
        Some(parts)
    }
}

/// True when `candidate` is a higher version than `current` (missing parts count as 0).
pub fn is_newer(candidate: &str, current: &str) -> bool {
    let (Some(mut a), Some(mut b)) = (parse_version(candidate), parse_version(current)) else {
        return false;
    };
    let n = a.len().max(b.len());
    a.resize(n, 0);
    b.resize(n, 0);
    a > b
}

fn pick_installer(assets: &[RawAsset]) -> Option<InstallerAsset> {
    let asset = assets
        .iter()
        .find(|a| a.name.to_ascii_lowercase().ends_with("-setup.exe") && a.browser_download_url.starts_with(DOWNLOAD_PREFIX))?;
    let sha256 = asset
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .map(|h| h.to_ascii_lowercase())
        .filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()));
    Some(InstallerAsset { name: asset.name.clone(), url: asset.browser_download_url.clone(), size_bytes: asset.size, sha256 })
}

/// Reads GitHub's answer for "latest release" and compares it with `current`.
pub fn release_info(current: &str, body: &str) -> Result<UpdateInfo, AppError> {
    let raw: RawRelease = serde_json::from_str(body)
        .map_err(|_| AppError::Network("GitHub devolvió una respuesta que no se entiende. Inténtalo más tarde.".to_string()))?;
    if raw.draft || raw.prerelease {
        return Err(AppError::Network("La última versión publicada no es una versión estable.".to_string()));
    }
    if parse_version(&raw.tag_name).is_none() {
        return Err(AppError::Network(format!("La versión publicada («{}») no tiene un formato conocido.", raw.tag_name)));
    }
    let latest = raw.tag_name.trim().trim_start_matches(['v', 'V']).to_string();
    Ok(UpdateInfo {
        current: current.to_string(),
        is_newer: is_newer(&latest, current),
        latest,
        notes: raw.body.unwrap_or_default().trim().to_string(),
        page_url: raw.html_url,
        published_at: raw.published_at,
        installer: pick_installer(&raw.assets),
    })
}

fn http_error(err: reqwest::Error) -> AppError {
    if err.is_timeout() || err.is_connect() {
        AppError::Network("No se pudo conectar con GitHub. Comprueba tu conexión a Internet.".to_string())
    } else {
        AppError::Network(format!("No se pudo consultar GitHub ({err})."))
    }
}

/// Asks GitHub for the latest release.
pub async fn check(current: &str) -> Result<UpdateInfo, AppError> {
    let client = reqwest::Client::builder()
        .user_agent("Transcriptor-update-check")
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|err| AppError::Network(format!("No se pudo preparar la conexión ({err}).")))?;
    let response = client
        .get(LATEST_RELEASE_API)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(http_error)?;
    let status = response.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        return Err(AppError::Network("Todavía no hay ninguna versión publicada.".to_string()));
    }
    if status == reqwest::StatusCode::FORBIDDEN || status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err(AppError::Network("GitHub ha limitado las consultas desde esta conexión. Inténtalo dentro de un rato.".to_string()));
    }
    if !status.is_success() {
        return Err(AppError::Network(format!("GitHub respondió con el estado {}.", status.as_u16())));
    }
    let body = response.text().await.map_err(http_error)?;
    release_info(current, &body)
}

// --- Download ---------------------------------------------------------------------

static DOWNLOADING: AtomicBool = AtomicBool::new(false);
/// The installer that was downloaded and verified (the only one `install` will run).
static READY: Mutex<Option<PathBuf>> = Mutex::new(None);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgress {
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
}

struct DownloadGuard;
impl DownloadGuard {
    fn take() -> Result<Self, AppError> {
        if DOWNLOADING.swap(true, Ordering::AcqRel) {
            return Err(AppError::Network("Ya se está descargando la actualización.".to_string()));
        }
        Ok(Self)
    }
}
impl Drop for DownloadGuard {
    fn drop(&mut self) {
        DOWNLOADING.store(false, Ordering::Release);
    }
}

/// Downloads the installer into `dir`, checks size and SHA-256, and remembers it as ready.
pub async fn download(
    progress: impl Fn(UpdateProgress),
    dir: &Path,
    asset: &InstallerAsset,
) -> Result<PathBuf, AppError> {
    use std::io::Write;

    if !asset.url.starts_with(DOWNLOAD_PREFIX) {
        return Err(AppError::Security("La dirección del instalador no es la del proyecto; no se descarga.".to_string()));
    }
    let _guard = DownloadGuard::take()?;
    if let Ok(mut r) = READY.lock() {
        *r = None;
    }
    std::fs::create_dir_all(dir)?;
    // Installers of earlier updates are no longer needed.
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let _ = std::fs::remove_file(e.path());
        }
    }
    let final_path = dir.join(&asset.name);
    let part_path = dir.join(format!("{}.part", asset.name));

    let client = reqwest::Client::builder()
        .user_agent("Transcriptor-update")
        .connect_timeout(Duration::from_secs(20))
        .read_timeout(Duration::from_secs(60))
        .build()
        .map_err(|err| AppError::Network(format!("No se pudo preparar la conexión ({err}).")))?;
    let mut response = client.get(&asset.url).send().await.map_err(http_error)?;
    if !response.status().is_success() {
        return Err(AppError::Network(format!("GitHub respondió con el estado {} al descargar la actualización.", response.status().as_u16())));
    }
    let total = response.content_length().unwrap_or(asset.size_bytes);

    let result: Result<(u64, String), AppError> = async {
        let mut file = std::fs::File::create(&part_path)?;
        let mut hasher = Sha256::new();
        let mut downloaded = 0u64;
        let mut last_emit = Instant::now() - Duration::from_secs(1);
        while let Some(chunk) = response.chunk().await.map_err(|err| {
            AppError::Network(format!("Se cortó la descarga ({err}). Vuelve a intentarlo."))
        })? {
            file.write_all(&chunk)?;
            hasher.update(&chunk);
            downloaded += chunk.len() as u64;
            if last_emit.elapsed() >= Duration::from_millis(120) {
                last_emit = Instant::now();
                progress(UpdateProgress { downloaded_bytes: downloaded, total_bytes: total });
            }
        }
        file.flush()?;
        let digest = hasher.finalize();
        Ok((downloaded, digest.iter().map(|b| format!("{b:02x}")).collect()))
    }
    .await;

    let (downloaded, hash) = match result {
        Ok(v) => v,
        Err(err) => {
            let _ = std::fs::remove_file(&part_path);
            return Err(err);
        }
    };
    progress(UpdateProgress { downloaded_bytes: downloaded, total_bytes: total });

    if asset.size_bytes > 0 && downloaded != asset.size_bytes {
        let _ = std::fs::remove_file(&part_path);
        return Err(AppError::Network("La descarga quedó incompleta. Vuelve a intentarlo.".to_string()));
    }
    if let Some(expected) = &asset.sha256 {
        if !hash.eq_ignore_ascii_case(expected) {
            let _ = std::fs::remove_file(&part_path);
            return Err(AppError::Security(
                "El archivo descargado no coincide con el publicado (la comprobación SHA-256 ha fallado). No se instala.".to_string(),
            ));
        }
    }
    std::fs::rename(&part_path, &final_path)?;
    if let Ok(mut r) = READY.lock() {
        *r = Some(final_path.clone());
    }
    Ok(final_path)
}

/// The installer downloaded and verified in this run, if any.
pub fn ready_installer() -> Option<PathBuf> {
    READY.lock().ok().and_then(|r| r.clone()).filter(|p| p.is_file())
}

/// Starts the installer detached from the app (passive window, relaunches Transcriptor).
pub fn launch_installer(path: &Path) -> Result<(), AppError> {
    let mut cmd = std::process::Command::new(path);
    cmd.args(["/P", "/R", "/UPDATE"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    cmd.spawn()
        .map(|_| ())
        .map_err(|err| AppError::Io(format!("No se pudo abrir el instalador ({err}).")))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RELEASE: &str = r#"{
        "tag_name": "v0.10.3", "html_url": "https://github.com/mdiaztoledo/transcriptor/releases/tag/v0.10.3",
        "published_at": "2026-12-19T10:00:00Z", "draft": false, "prerelease": false,
        "body": "\n- **Algo** nuevo\n",
        "assets": [
          {"name": "Transcriptor_0.10.3_x64_es-ES.msi", "size": 31, "browser_download_url": "https://github.com/mdiaztoledo/transcriptor/releases/download/v0.10.3/Transcriptor_0.10.3_x64_es-ES.msi", "digest": "sha256:aa"},
          {"name": "Transcriptor_0.10.3_x64-setup.exe", "size": 23252062, "browser_download_url": "https://github.com/mdiaztoledo/transcriptor/releases/download/v0.10.3/Transcriptor_0.10.3_x64-setup.exe",
           "digest": "sha256:7BD201899D4D203E7054430BB52D56897BDD3184401478957B4D4E27EF583F4D"}
        ]}"#;

    #[test]
    fn versions_compare_by_number_not_by_text() {
        assert!(is_newer("0.10.3", "0.10.2"));
        assert!(is_newer("0.10.0", "0.9.9"), "10 is more than 9");
        assert!(is_newer("v1.0", "0.99.99"));
        assert!(!is_newer("0.10.2", "0.10.2"));
        assert!(!is_newer("0.9.4", "0.10.0"));
        assert!(!is_newer("0.10", "0.10.0"), "a missing part is a zero");
        assert!(!is_newer("sin versión", "0.10.0"));
        assert_eq!(parse_version("v0.10.3-beta.1"), Some(vec![0, 10, 3]));
    }

    #[test]
    fn a_newer_release_gives_the_setup_installer_and_its_hash() {
        let info = release_info("0.10.2", RELEASE).expect("release");
        assert!(info.is_newer);
        assert_eq!(info.latest, "0.10.3");
        let installer = info.installer.expect("installer");
        assert_eq!(installer.name, "Transcriptor_0.10.3_x64-setup.exe");
        assert_eq!(installer.size_bytes, 23_252_062);
        assert_eq!(installer.sha256.as_deref(), Some("7bd201899d4d203e7054430bb52d56897bdd3184401478957b4d4e27ef583f4d"));
        assert!(info.notes.starts_with("- **Algo**"));
        // The same version, or an older one, is not an update.
        assert!(!release_info("0.10.3", RELEASE).expect("release").is_newer);
        assert!(!release_info("0.11.0", RELEASE).expect("release").is_newer);
    }

    #[test]
    fn installers_from_elsewhere_and_unstable_releases_are_refused() {
        let elsewhere = RELEASE.replace("github.com/mdiaztoledo/transcriptor/releases/download", "example.com/descargas");
        assert!(release_info("0.10.2", &elsewhere).expect("release").installer.is_none());
        let draft = RELEASE.replace("\"draft\": false", "\"draft\": true");
        assert!(release_info("0.10.2", &draft).is_err());
        let pre = RELEASE.replace("\"prerelease\": false", "\"prerelease\": true");
        assert!(release_info("0.10.2", &pre).is_err());
        assert!(release_info("0.10.2", "no es json").is_err());
        let bad_digest = RELEASE.replace("7BD201899D4D203E7054430BB52D56897BDD3184401478957B4D4E27EF583F4D", "xyz");
        assert!(release_info("0.10.2", &bad_digest).expect("release").installer.expect("installer").sha256.is_none());
    }

    /// Talks to GitHub for real (and downloads the installer to check its SHA-256).
    /// Run manually: `cargo test --lib the_real_release -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore = "needs Internet"]
    async fn the_real_release_is_found_and_its_installer_verifies() {
        let info = check("0.0.1").await.expect("check");
        println!("última versión publicada: {} · instalador: {:?}", info.latest, info.installer.as_ref().map(|i| &i.name));
        assert!(info.is_newer);
        let asset = info.installer.expect("installer");
        assert!(asset.sha256.is_some(), "GitHub publishes the hash");
        // A corrupted hash must be caught: use the real file with a wrong digest.
        let mut wrong = asset.clone();
        wrong.sha256 = Some("0".repeat(64));
        let dir = std::env::temp_dir().join("transcriptor-update-test");
        let _ = std::fs::remove_dir_all(&dir);
        let err = download(|_| {}, &dir, &wrong).await.expect_err("wrong hash");
        assert!(err.to_string().contains("SHA-256"), "{err}");
        assert!(!dir.join(&asset.name).exists() && !dir.join(format!("{}.part", asset.name)).exists());
        let path = download(|_| {}, &dir, &asset).await.expect("download");
        assert!(path.is_file() && ready_installer().is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

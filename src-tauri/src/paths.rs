//! Where the app keeps its data. The defaults live under `%LOCALAPPDATA%`, but the
//! user can move the data folder (database + audio) and the models folder.
//!
//! The data folder cannot be stored in the database (the database lives inside
//! it), so the choice is kept in a small bootstrap file next to the default data
//! folder: `%LOCALAPPDATA%\com.transcriptor.app\locations.json`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::AppError;

const LOCATIONS_FILE: &str = "locations.json";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StoredLocations {
    pub data_dir: Option<String>,
    pub models_dir: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ResolvedPaths {
    /// Fixed: `%LOCALAPPDATA%\com.transcriptor.app` (runtime DLLs, WebView data, bootstrap file).
    pub default_data_dir: PathBuf,
    pub data_dir: PathBuf,
    pub models_dir: PathBuf,
    pub audio_dir: PathBuf,
    pub registry_path: PathBuf,
    pub db_path: PathBuf,
}

pub fn load_locations(default_data_dir: &Path) -> StoredLocations {
    std::fs::read_to_string(default_data_dir.join(LOCATIONS_FILE))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub fn save_locations(default_data_dir: &Path, loc: &StoredLocations) -> Result<(), AppError> {
    std::fs::create_dir_all(default_data_dir)?;
    let json = serde_json::to_string_pretty(loc)
        .map_err(|err| AppError::Internal(format!("No se pudo guardar la ubicación de datos ({err}).")))?;
    let tmp = default_data_dir.join(format!("{LOCATIONS_FILE}.tmp"));
    std::fs::write(&tmp, json)?;
    std::fs::rename(&tmp, default_data_dir.join(LOCATIONS_FILE))?;
    Ok(())
}

fn non_empty(p: &Option<String>) -> Option<PathBuf> {
    p.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(PathBuf::from)
}

pub fn resolve(default_data_dir: &Path) -> ResolvedPaths {
    let loc = load_locations(default_data_dir);
    let data_dir = non_empty(&loc.data_dir)
        .filter(|p| std::fs::create_dir_all(p).is_ok())
        .unwrap_or_else(|| default_data_dir.to_path_buf());
    let models_dir = non_empty(&loc.models_dir)
        .filter(|p| std::fs::create_dir_all(p).is_ok())
        .unwrap_or_else(|| data_dir.join("models"));
    ResolvedPaths {
        default_data_dir: default_data_dir.to_path_buf(),
        audio_dir: data_dir.join("audio"),
        registry_path: data_dir.join("models_registry.json"),
        db_path: data_dir.join("transcriptor.db"),
        data_dir,
        models_dir,
    }
}

/// Checks that a folder can be created and written to.
pub fn ensure_writable(dir: &Path) -> Result<(), AppError> {
    std::fs::create_dir_all(dir).map_err(|err| {
        AppError::Io(format!("No se puede usar la carpeta «{}» ({err}).", dir.display()))
    })?;
    let probe = dir.join(".transcriptor-write-test");
    std::fs::write(&probe, b"ok").map_err(|err| {
        AppError::Io(format!("No hay permiso de escritura en «{}» ({err}).", dir.display()))
    })?;
    let _ = std::fs::remove_file(probe);
    Ok(())
}

/// Copies a directory tree (used when moving the data or models folder).
pub fn copy_dir_all(from: &Path, to: &Path) -> Result<u64, AppError> {
    let mut bytes = 0;
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let src = entry.path();
        let dst = to.join(entry.file_name());
        if src.is_dir() {
            bytes += copy_dir_all(&src, &dst)?;
        } else if src.is_file() {
            bytes += std::fs::copy(&src, &dst)?;
        }
    }
    Ok(bytes)
}

/// True when `child` is `parent` or lies inside it (prevents copying a folder into itself).
pub fn is_within(child: &Path, parent: &Path) -> bool {
    let c = std::fs::canonicalize(child).unwrap_or_else(|_| child.to_path_buf());
    let p = std::fs::canonicalize(parent).unwrap_or_else(|_| parent.to_path_buf());
    c.starts_with(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_defaults_and_custom_locations() {
        let root = std::env::temp_dir().join(format!("transcriptor_paths_{}", uuid::Uuid::new_v4()));
        let r = resolve(&root);
        assert_eq!(r.data_dir, root);
        assert_eq!(r.models_dir, root.join("models"));

        let custom_data = root.join("otra");
        let custom_models = root.join("modelos");
        save_locations(
            &root,
            &StoredLocations {
                data_dir: Some(custom_data.to_string_lossy().into_owned()),
                models_dir: Some(custom_models.to_string_lossy().into_owned()),
            },
        )
        .expect("save");
        let r = resolve(&root);
        assert_eq!(r.data_dir, custom_data);
        assert_eq!(r.db_path, custom_data.join("transcriptor.db"));
        assert_eq!(r.models_dir, custom_models);
        assert!(is_within(&custom_data, &root));
        let _ = std::fs::remove_dir_all(root);
    }
}

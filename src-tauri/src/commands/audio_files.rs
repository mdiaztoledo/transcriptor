//! Information about saved recordings, per-session format conversion, multi-file
//! import helpers and maintenance of the audio folder (large/unoptimised files,
//! orphan files, old or big recordings).
//!
//! Nothing here touches a recording in progress: the live session is always skipped.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Serialize;
use tauri::State;

use crate::audio::codec::{audio_duration_ms, transcode_file, AudioFormat};
use crate::commands::system::AppState;
use crate::db::sessions::CreateSessionInput;
use crate::error::AppError;

/// Recording formats this app writes, ordered from most to least compact.
const SUPPORTED_TARGETS: [AudioFormat; 4] = [AudioFormat::Opus, AudioFormat::Mp3, AudioFormat::Flac, AudioFormat::Wav];

/// Files bigger than this per minute of audio count as "not optimised"
/// (Opus 24 kbps ≈ 0.18 MB/min, MP3 48 kbps ≈ 0.36 MB/min, 16 kHz WAV ≈ 1.9 MB/min).
const UNOPTIMISED_BYTES_PER_MIN: u64 = 700_000;

fn lock_db(db: &Arc<std::sync::Mutex<crate::db::Database>>) -> Result<std::sync::MutexGuard<'_, crate::db::Database>, AppError> {
    db.lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))
}

fn is_lossless(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref(),
        Some("wav" | "flac" | "aiff" | "aif")
    )
}

fn is_audio_extension(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref(),
        Some("wav" | "opus" | "ogg" | "mp3" | "flac" | "m4a" | "aac" | "webm" | "aiff" | "aif")
    )
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioFileInfo {
    pub path: String,
    pub file_name: String,
    /// "opus" | "mp3" | "flac" | "wav" | other extension.
    pub format: String,
    pub format_label: String,
    pub lossless: bool,
    pub size_bytes: u64,
    pub duration_ms: u64,
    pub sample_rate: u32,
    pub channels: u16,
    /// Nominal bitrate for lossy formats, average for the rest (size / duration).
    pub bitrate_kbps: u32,
    pub modified_at: Option<String>,
}

fn format_label(ext: &str) -> String {
    match ext {
        "opus" | "ogg" => "Opus (comprimido, con pérdidas)".to_string(),
        "mp3" => "MP3 (comprimido, con pérdidas)".to_string(),
        "flac" => "FLAC (comprimido sin pérdidas)".to_string(),
        "wav" => "WAV (sin comprimir)".to_string(),
        other => other.to_ascii_uppercase(),
    }
}

/// Reads the basic properties of a recording without decoding it when possible.
pub fn probe_audio_file(path: &Path) -> Result<AudioFileInfo, AppError> {
    let meta = std::fs::metadata(path)
        .map_err(|_| AppError::Audio(format!("No se encuentra el archivo de audio {}.", path.display())))?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let size = meta.len();

    let (sample_rate, channels, duration_ms) = match ext.as_str() {
        "wav" => match hound::WavReader::open(path) {
            Ok(r) => {
                let spec = r.spec();
                let frames = u64::from(r.duration());
                let ms = if spec.sample_rate > 0 { frames * 1_000 / u64::from(spec.sample_rate) } else { 0 };
                (spec.sample_rate, spec.channels, ms)
            }
            Err(_) => (0, 0, 0),
        },
        "flac" => match claxon::FlacReader::open(path) {
            Ok(r) => {
                let info = r.streaminfo();
                let ms = info.samples.filter(|_| info.sample_rate > 0).map(|n| n * 1_000 / u64::from(info.sample_rate)).unwrap_or(0);
                (info.sample_rate, u16::try_from(info.channels).unwrap_or(1), ms)
            }
            Err(_) => (0, 0, 0),
        },
        // Opus/MP3 written by this app are always 16 kHz mono; their length needs a decode.
        "opus" | "ogg" | "mp3" => (16_000, 1, audio_duration_ms(path).unwrap_or(0)),
        _ => (0, 0, crate::audio::codec::decode_audio_file(path).map(|(_, ms)| ms).unwrap_or(0)),
    };

    let bitrate_kbps = size
        .saturating_mul(8)
        .checked_div(duration_ms)
        .map(|b| u32::try_from(b).unwrap_or(u32::MAX))
        .unwrap_or(0);
    let modified_at = meta
        .modified()
        .ok()
        .map(|t| chrono::DateTime::<chrono::Utc>::from(t).to_rfc3339());

    Ok(AudioFileInfo {
        path: path.to_string_lossy().into_owned(),
        file_name: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        format_label: format_label(&ext),
        lossless: is_lossless(path),
        format: ext,
        size_bytes: size,
        duration_ms,
        sample_rate,
        channels,
        bitrate_kbps,
        modified_at,
    })
}

#[tauri::command]
pub async fn get_session_audio_info(state: State<'_, AppState>, session_id: String) -> Result<Option<AudioFileInfo>, AppError> {
    let db_arc = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || {
        let Some(path) = lock_db(&db_arc)?.audio_path_of(&session_id)? else {
            return Ok(None);
        };
        let p = PathBuf::from(&path);
        if !p.is_file() {
            return Ok(None);
        }
        probe_audio_file(&p).map(Some)
    })
    .await
    .map_err(|err| AppError::Audio(format!("No se pudo leer el audio ({err}).")))?
}

/// Advice shown before converting: whether the change makes sense and why.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversionAdvice {
    /// "ok" (sensible), "warn" (allowed but pointless for quality), "same" (already that format).
    pub level: String,
    pub message: String,
    pub estimated_bytes: u64,
}

fn estimated_size(format: AudioFormat, kbps: u32, duration_ms: u64) -> u64 {
    match format {
        AudioFormat::Wav => duration_ms * 32, // 16 kHz × 16 bit mono = 32 000 B/s
        AudioFormat::Flac => duration_ms * 18, // speech compresses to roughly 55 %
        AudioFormat::Opus | AudioFormat::Mp3 => duration_ms * u64::from(kbps) / 8,
    }
}

/// Explains what converting `from` into `to` achieves.
pub fn conversion_advice(from: &AudioFileInfo, to: AudioFormat, kbps: u32) -> ConversionAdvice {
    let estimated = estimated_size(to, kbps, from.duration_ms);
    let source_lossy = !from.lossless;
    let ext = from.format.as_str();
    let same = AudioFormat::from_path(Path::new(&from.file_name)) == Some(to);
    let human = |b: u64| format!("{:.1} MB", b as f64 / 1_000_000.0);

    let (level, message) = if same {
        ("same", "El audio ya está en ese formato.".to_string())
    } else if source_lossy && matches!(to, AudioFormat::Wav | AudioFormat::Flac) {
        (
            "warn",
            format!(
                "Pasar de {} a {} no mejora la calidad: lo que se perdió al comprimir no se recupera, y el archivo crecerá hasta unos {}. Tiene sentido solo si otro programa no admite {}. Si es para compartirlo, MP3 suele ser la mejor opción: lo reproduce casi todo y ocupa poco.",
                ext.to_ascii_uppercase(),
                to.as_str().to_ascii_uppercase(),
                human(estimated),
                ext.to_ascii_uppercase()
            ),
        )
    } else if source_lossy && to == AudioFormat::Mp3 && ext != "mp3" {
        (
            "ok",
            format!(
                "MP3 se reproduce en casi cualquier aparato. Al recomprimir se pierde un poco de calidad (en voz apenas se nota). Tamaño estimado: {}.",
                human(estimated)
            ),
        )
    } else if source_lossy && to == AudioFormat::Opus {
        (
            "ok",
            format!("Opus es el formato más ligero para voz. Al recomprimir se pierde un poco de calidad. Tamaño estimado: {}.", human(estimated)),
        )
    } else if !source_lossy && to == AudioFormat::Wav {
        (
            "warn",
            format!(
                "WAV no comprime: el archivo ocupará unos {} sin ganar calidad. Úsalo solo si otro programa lo exige. Recomendado: Opus para guardar o MP3 para compartir.",
                human(estimated)
            ),
        )
    } else {
        (
            "ok",
            format!(
                "Tamaño estimado: {} (ahora {}).{}",
                human(estimated),
                human(from.size_bytes),
                if to == AudioFormat::Flac { " FLAC conserva la calidad exacta." } else { "" }
            ),
        )
    };
    ConversionAdvice { level: level.to_string(), message, estimated_bytes: estimated }
}

#[tauri::command]
pub async fn get_conversion_advice(
    state: State<'_, AppState>,
    session_id: String,
    format: String,
    bitrate_kbps: Option<u32>,
) -> Result<ConversionAdvice, AppError> {
    let info = get_session_audio_info(state, session_id)
        .await?
        .ok_or_else(|| AppError::Audio("Esta sesión no tiene audio guardado.".to_string()))?;
    let target = AudioFormat::parse(&format);
    let kbps = bitrate_kbps.unwrap_or(target.default_bitrate_kbps()).clamp(8, 320);
    Ok(conversion_advice(&info, target, kbps))
}

/// Converts the audio of one session. The new file replaces the old one in the
/// session only after it decodes back correctly; the old file then goes to the
/// Windows Recycle Bin, so a mistaken conversion can still be undone by hand.
#[tauri::command]
pub async fn convert_session_audio(
    state: State<'_, AppState>,
    session_id: String,
    format: String,
    bitrate_kbps: Option<u32>,
) -> Result<AudioFileInfo, AppError> {
    if state.live_pipeline.is_busy(&session_id) {
        return Err(AppError::Audio("Esta sesión se está grabando o terminando de transcribir. Espera a que acabe.".to_string()));
    }
    let target = AudioFormat::parse(&format);
    if !SUPPORTED_TARGETS.contains(&target) {
        return Err(AppError::Audio("Formato no admitido.".to_string()));
    }
    let kbps = bitrate_kbps.unwrap_or(target.default_bitrate_kbps()).clamp(8, 320);
    let db_arc = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || {
        let src = lock_db(&db_arc)?
            .audio_path_of(&session_id)?
            .map(PathBuf::from)
            .filter(|p| p.is_file())
            .ok_or_else(|| AppError::Audio("Esta sesión no tiene audio guardado.".to_string()))?;
        if AudioFormat::from_path(&src) == Some(target) {
            return Err(AppError::Audio("El audio ya está en ese formato.".to_string()));
        }
        let dir = src.parent().map(Path::to_path_buf).unwrap_or_default();
        let (dest, _) = transcode_file(&src, &dir, target, kbps)?;
        if audio_duration_ms(&dest).unwrap_or(0) == 0 {
            let _ = std::fs::remove_file(&dest);
            return Err(AppError::Audio("El archivo convertido no se pudo comprobar; se conserva el original.".to_string()));
        }
        if let Err(err) = lock_db(&db_arc)?.set_audio_path(&session_id, &dest.to_string_lossy()) {
            let _ = std::fs::remove_file(&dest);
            return Err(err);
        }
        if trash::delete(&src).is_err() {
            let _ = std::fs::remove_file(&src);
        }
        probe_audio_file(&dest)
    })
    .await
    .map_err(|err| AppError::Audio(format!("No se pudo convertir el audio ({err}).")))?
}

/// Copies the session audio elsewhere, optionally converted (e.g. MP3 to take it to a
/// device that does not play Opus). The session keeps its own file untouched.
#[tauri::command]
pub async fn export_session_audio(
    state: State<'_, AppState>,
    session_id: String,
    dest_path: String,
    format: Option<String>,
    bitrate_kbps: Option<u32>,
) -> Result<String, AppError> {
    let db_arc = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || {
        let src = lock_db(&db_arc)?
            .audio_path_of(&session_id)?
            .map(PathBuf::from)
            .filter(|p| p.is_file())
            .ok_or_else(|| AppError::Audio("Esta sesión no tiene audio guardado.".to_string()))?;
        let dest = PathBuf::from(dest_path.trim());
        let target = format.as_deref().map(AudioFormat::parse);
        match target {
            Some(t) if AudioFormat::from_path(&src) != Some(t) => {
                let kbps = bitrate_kbps.unwrap_or(t.default_bitrate_kbps()).clamp(8, 320);
                let tmp_dir = std::env::temp_dir().join(format!("transcriptor_export_{}", uuid::Uuid::new_v4()));
                let (tmp, _) = transcode_file(&src, &tmp_dir, t, kbps)?;
                let final_dest = dest.with_extension(t.extension());
                std::fs::copy(&tmp, &final_dest)?;
                let _ = std::fs::remove_dir_all(&tmp_dir);
                Ok(final_dest.to_string_lossy().into_owned())
            }
            _ => {
                std::fs::copy(&src, &dest)?;
                Ok(dest.to_string_lossy().into_owned())
            }
        }
    })
    .await
    .map_err(|err| AppError::Audio(format!("No se pudo exportar el audio ({err}).")))?
}

// ---------------------------------------------------------------- Maintenance

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioFolderEntry {
    pub path: String,
    pub file_name: String,
    pub format: String,
    pub size_bytes: u64,
    pub modified_at: Option<String>,
    pub session_id: Option<String>,
    pub session_title: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioFolderReport {
    pub audio_dir: String,
    pub total_files: usize,
    pub total_bytes: u64,
    /// Linked files much bigger than an Opus/MP3 recording of the same length.
    pub unoptimised: Vec<AudioFolderEntry>,
    pub unoptimised_bytes: u64,
    /// Audio files in the folder no session points to.
    pub orphans: Vec<AudioFolderEntry>,
    pub orphan_bytes: u64,
    /// Sessions whose audio file is gone.
    pub missing_files: usize,
    /// Every audio file with its session (for the size/age filters).
    pub all: Vec<AudioFolderEntry>,
}

fn normalise(p: &Path) -> String {
    std::fs::canonicalize(p)
        .unwrap_or_else(|_| p.to_path_buf())
        .to_string_lossy()
        .to_ascii_lowercase()
}

#[tauri::command]
pub async fn scan_audio_folder(state: State<'_, AppState>) -> Result<AudioFolderReport, AppError> {
    let db_arc = Arc::clone(&state.db);
    let audio_dir = state.audio_dir.clone();
    let live_audio = state.live_pipeline.busy_session_ids();
    tokio::task::spawn_blocking(move || {
        let linked = lock_db(&db_arc)?.all_session_audio()?;
        let by_path: std::collections::HashMap<String, (String, String, u64, bool)> = linked
            .iter()
            .map(|(id, title, path, dur, deleted)| (normalise(Path::new(path)), (id.clone(), title.clone(), *dur, *deleted)))
            .collect();
        let missing_files = linked
            .iter()
            .filter(|(_, _, p, _, deleted)| !deleted && !Path::new(p).is_file())
            .count();

        let mut report = AudioFolderReport {
            audio_dir: audio_dir.to_string_lossy().into_owned(),
            total_files: 0,
            total_bytes: 0,
            unoptimised: Vec::new(),
            unoptimised_bytes: 0,
            orphans: Vec::new(),
            orphan_bytes: 0,
            missing_files,
            all: Vec::new(),
        };
        let Ok(entries) = std::fs::read_dir(&audio_dir) else {
            return Ok(report);
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() || !is_audio_extension(&path) {
                continue;
            }
            // An unfinished FLAC conversion: the WAV beside it is the real recording and
            // the partial file is cleaned up by the next conversion.
            if path.file_name().map(|n| n.to_string_lossy().contains(".partial.")).unwrap_or(false) {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            let size = meta.len();
            let key = normalise(&path);
            let session = by_path.get(&key);
            // A recording in progress has no audio_path yet: never list it as orphan.
            if let Some(stem) = path.file_stem().map(|s| s.to_string_lossy().into_owned()) {
                if live_audio.contains(&stem) {
                    continue;
                }
            }
            let item = AudioFolderEntry {
                path: path.to_string_lossy().into_owned(),
                file_name: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                format: path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default(),
                size_bytes: size,
                modified_at: meta.modified().ok().map(|t| chrono::DateTime::<chrono::Utc>::from(t).to_rfc3339()),
                session_id: session.map(|s| s.0.clone()),
                session_title: session.map(|s| s.1.clone()),
            };
            report.total_files += 1;
            report.total_bytes += size;
            // A file written in the last two minutes may belong to an import still in
            // progress (its session is created once the transcription finishes).
            let recent = meta
                .modified()
                .ok()
                .and_then(|t| t.elapsed().ok())
                .map(|age| age.as_secs() < 120)
                .unwrap_or(false);
            match session {
                None if recent => {}
                None => {
                    report.orphan_bytes += size;
                    report.orphans.push(item.clone());
                }
                Some((_, _, dur, _)) => {
                    let minutes = (*dur / 60_000).max(1);
                    let lossy_small = matches!(item.format.as_str(), "opus" | "ogg" | "mp3");
                    if !lossy_small && size / minutes > UNOPTIMISED_BYTES_PER_MIN {
                        report.unoptimised_bytes += size;
                        report.unoptimised.push(item.clone());
                    }
                }
            }
            report.all.push(item);
        }
        report.all.sort_by_key(|f| std::cmp::Reverse(f.size_bytes));
        Ok(report)
    })
    .await
    .map_err(|err| AppError::Audio(format!("No se pudo revisar la carpeta de audio ({err}).")))?
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileBatchResult {
    pub done: usize,
    pub failed: usize,
    pub bytes: u64,
}

/// Only files inside the audio folder may be touched by maintenance commands.
fn guard_paths(audio_dir: &Path, paths: &[String]) -> Result<Vec<PathBuf>, AppError> {
    paths
        .iter()
        .map(PathBuf::from)
        .map(|p| {
            if p.is_file() && crate::paths::is_within(&p, audio_dir) {
                Ok(p)
            } else {
                Err(AppError::Audio(format!("{} no está en la carpeta de audio.", p.display())))
            }
        })
        .collect()
}

/// Sends files that no session uses to the Windows Recycle Bin.
#[tauri::command]
pub async fn delete_orphan_audio(state: State<'_, AppState>, paths: Vec<String>) -> Result<FileBatchResult, AppError> {
    let db_arc = Arc::clone(&state.db);
    let audio_dir = state.audio_dir.clone();
    tokio::task::spawn_blocking(move || {
        let files = guard_paths(&audio_dir, &paths)?;
        let linked: std::collections::HashSet<String> = lock_db(&db_arc)?
            .all_session_audio()?
            .into_iter()
            .map(|(_, _, p, _, _)| normalise(Path::new(&p)))
            .collect();
        let mut out = FileBatchResult { done: 0, failed: 0, bytes: 0 };
        for f in files {
            if linked.contains(&normalise(&f)) {
                out.failed += 1; // belongs to a session after all: never delete it here
                continue;
            }
            let size = std::fs::metadata(&f).map(|m| m.len()).unwrap_or(0);
            if trash::delete(&f).is_ok() {
                out.done += 1;
                out.bytes += size;
            } else {
                out.failed += 1;
            }
        }
        Ok(out)
    })
    .await
    .map_err(|err| AppError::Audio(format!("No se pudieron borrar los archivos ({err}).")))?
}

/// Creates a session ("Archivo", untranscribed) for each orphan file so it shows up
/// in the Library and can be transcribed later. The file stays where it is.
#[tauri::command]
pub async fn adopt_orphan_audio(
    state: State<'_, AppState>,
    paths: Vec<String>,
    folder_id: Option<String>,
) -> Result<FileBatchResult, AppError> {
    let db_arc = Arc::clone(&state.db);
    let audio_dir = state.audio_dir.clone();
    tokio::task::spawn_blocking(move || {
        let files = guard_paths(&audio_dir, &paths)?;
        let mut out = FileBatchResult { done: 0, failed: 0, bytes: 0 };
        for f in files {
            let Some(duration) = audio_duration_ms(&f).or_else(|| crate::audio::codec::decode_audio_file(&f).ok().map(|(_, ms)| ms)) else {
                out.failed += 1;
                continue;
            };
            let modified = std::fs::metadata(&f)
                .and_then(|m| m.modified())
                .ok()
                .map(chrono::DateTime::<chrono::Local>::from);
            let title = match modified {
                Some(t) => format!("Grabación recuperada {}", t.format("%d/%m/%Y %H:%M")),
                None => "Grabación recuperada".to_string(),
            };
            let db = lock_db(&db_arc)?;
            let session = db.create_session(&CreateSessionInput {
                title,
                capture_mode: "imported".to_string(),
                source_app: f.file_name().map(|n| n.to_string_lossy().into_owned()),
                stt_model: String::new(),
                stt_engine: "solo-audio".to_string(),
                language: "es".to_string(),
                audio_path: Some(f.to_string_lossy().into_owned()),
                folder_id: folder_id.clone(),
            })?;
            db.finish_session(&session.id, duration, Some(f.to_string_lossy().into_owned()))?;
            out.done += 1;
            out.bytes += std::fs::metadata(&f).map(|m| m.len()).unwrap_or(0);
        }
        Ok(out)
    })
    .await
    .map_err(|err| AppError::Audio(format!("No se pudieron crear las sesiones ({err}).")))?
}

/// Removes the audio of the given sessions (text, notes and documents stay). The
/// files go to the Windows Recycle Bin.
#[tauri::command]
pub async fn remove_sessions_audio_to_trash(
    state: State<'_, AppState>,
    session_ids: Vec<String>,
) -> Result<FileBatchResult, AppError> {
    let busy = state.live_pipeline.busy_session_ids();
    let ids: Vec<String> = session_ids.into_iter().filter(|id| !busy.contains(id)).collect();
    let db_arc = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || {
        let paths = lock_db(&db_arc)?.clear_sessions_audio(&ids)?;
        let mut out = FileBatchResult { done: 0, failed: 0, bytes: 0 };
        for p in paths {
            let path = PathBuf::from(&p);
            let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            if !path.exists() || trash::delete(&path).is_ok() {
                out.done += 1;
                out.bytes += size;
            } else {
                out.failed += 1;
            }
        }
        Ok(out)
    })
    .await
    .map_err(|err| AppError::Audio(format!("No se pudo borrar el audio ({err}).")))?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(name: &str, lossless: bool, size: u64, ms: u64) -> AudioFileInfo {
        AudioFileInfo {
            path: name.to_string(),
            file_name: name.to_string(),
            format: Path::new(name).extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default(),
            format_label: String::new(),
            lossless,
            size_bytes: size,
            duration_ms: ms,
            sample_rate: 16_000,
            channels: 1,
            bitrate_kbps: 24,
            modified_at: None,
        }
    }

    #[test]
    fn opus_to_wav_is_flagged_as_pointless() {
        let a = conversion_advice(&info("a.opus", false, 1_000_000, 300_000), AudioFormat::Wav, 0);
        assert_eq!(a.level, "warn");
        assert!(a.message.contains("no mejora la calidad"));
        assert!(a.estimated_bytes > 9_000_000);
    }

    #[test]
    fn opus_to_mp3_is_allowed_for_compatibility() {
        let a = conversion_advice(&info("a.opus", false, 1_000_000, 300_000), AudioFormat::Mp3, 48);
        assert_eq!(a.level, "ok");
        assert!(a.message.contains("MP3"));
    }

    #[test]
    fn wav_to_opus_is_recommended_and_same_format_detected() {
        let wav = info("a.wav", true, 9_600_000, 300_000);
        assert_eq!(conversion_advice(&wav, AudioFormat::Opus, 24).level, "ok");
        assert_eq!(conversion_advice(&wav, AudioFormat::Wav, 0).level, "same");
        assert_eq!(conversion_advice(&wav, AudioFormat::Flac, 0).level, "ok");
    }

    #[test]
    fn probes_wav_properties() {
        let dir = std::env::temp_dir().join(format!("transcriptor_probe_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("x.wav");
        let mut sink = crate::audio::codec::AudioSink::create(&path, AudioFormat::Wav, 0).expect("sink");
        sink.write(&vec![0.1; 32_000]).expect("write");
        sink.finish().expect("finish");
        let i = probe_audio_file(&path).expect("probe");
        assert_eq!((i.sample_rate, i.channels, i.duration_ms), (16_000, 1, 2_000));
        assert!(i.lossless);
        assert_eq!(i.bitrate_kbps, 256);
        let _ = std::fs::remove_dir_all(dir);
    }
}

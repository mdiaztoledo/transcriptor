use std::path::PathBuf;
use std::sync::Arc;

use tauri::State;

use crate::commands::system::AppState;
use crate::db::search::{SearchFilters, SearchHit};
use crate::db::sessions::{
    CreateSessionInput, FolderRecord, NoteRecord, SegmentRecord, SessionDetail, SessionFilter,
    SessionSummaryRecord, TagRecord, UpdateSessionInput,
};
use crate::error::AppError;
use crate::export::{
    export_ai_document, export_session_with, write_export_to_disk, ExportFormat, ExportOptions,
    ExportOutput,
};

// --- Folders ---

#[tauri::command]
pub fn list_folders(state: State<'_, AppState>) -> Result<Vec<FolderRecord>, AppError> {
    let db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
    db.list_folders()
}

#[tauri::command]
pub fn create_folder(
    state: State<'_, AppState>,
    name: String,
    parent_id: Option<String>,
    color: Option<String>,
    vocabulary_prompt: Option<String>,
) -> Result<FolderRecord, AppError> {
    let db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
    db.create_folder(&name, parent_id, color, vocabulary_prompt)
}

#[tauri::command]
pub fn update_folder(
    state: State<'_, AppState>,
    folder_id: String,
    name: String,
    parent_id: Option<String>,
    color: Option<String>,
    vocabulary_prompt: Option<String>,
) -> Result<FolderRecord, AppError> {
    let db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
    db.update_folder(&folder_id, &name, parent_id, color, vocabulary_prompt)
}

#[tauri::command]
pub fn delete_folder(state: State<'_, AppState>, folder_id: String) -> Result<(), AppError> {
    let db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
    db.delete_folder(&folder_id)
}

// --- Tags ---

#[tauri::command]
pub fn list_tags(state: State<'_, AppState>) -> Result<Vec<TagRecord>, AppError> {
    let db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
    db.list_tags()
}

#[tauri::command]
pub fn create_tag(
    state: State<'_, AppState>,
    name: String,
    color: Option<String>,
) -> Result<TagRecord, AppError> {
    let db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
    db.create_or_get_tag(&name, color)
}

#[tauri::command]
pub fn delete_tag(state: State<'_, AppState>, tag_id: String) -> Result<(), AppError> {
    let db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
    db.delete_tag(&tag_id)
}

#[tauri::command]
pub fn set_session_tags(
    state: State<'_, AppState>,
    session_id: String,
    tag_ids: Vec<String>,
) -> Result<Vec<TagRecord>, AppError> {
    let mut db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
    db.set_session_tags(&session_id, &tag_ids)
}

// --- Sessions ---

#[tauri::command]
pub async fn list_sessions(
    state: State<'_, AppState>,
    filter: Option<SessionFilter>,
) -> Result<Vec<SessionSummaryRecord>, AppError> {
    let db_arc = Arc::clone(&state.db);
    let effective_filter = filter.unwrap_or_default();
    tokio::task::spawn_blocking(move || {
        let db = db_arc.lock().map_err(|_| {
            AppError::Database("No se pudo acceder a la base de datos.".to_string())
        })?;
        db.list_sessions(&effective_filter)
    })
    .await
    .map_err(|err| AppError::Database(format!("No se pudo listar la biblioteca ({err}).")))?
}

#[tauri::command]
pub async fn get_session_detail(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<SessionDetail, AppError> {
    let db_arc = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || {
        let db = db_arc.lock().map_err(|_| {
            AppError::Database("No se pudo acceder a la base de datos.".to_string())
        })?;
        db.get_session_detail(&session_id)
    })
    .await
    .map_err(|err| AppError::Database(format!("No se pudo cargar la sesión ({err}).")))?
}

#[tauri::command]
pub fn create_session(
    state: State<'_, AppState>,
    input: CreateSessionInput,
) -> Result<SessionSummaryRecord, AppError> {
    let db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
    db.create_session(&input)
}

#[tauri::command]
pub fn update_session(
    state: State<'_, AppState>,
    session_id: String,
    patch: UpdateSessionInput,
) -> Result<SessionSummaryRecord, AppError> {
    let db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
    db.update_session(&session_id, &patch)
}

#[tauri::command]
pub async fn delete_session(state: State<'_, AppState>, session_id: String) -> Result<(), AppError> {
    // Deleting the session being recorded would break the live pipeline's inserts.
    ensure_not_live(&state, std::slice::from_ref(&session_id))?;
    let audio_dir = state.audio_dir.clone();
    let db_arc = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || {
        let mut db = db_arc.lock().map_err(|_| {
            AppError::Database("No se pudo acceder a la base de datos.".to_string())
        })?;
        if let Some(audio_path) = db.delete_session(&session_id)? {
            // Only files inside the audio folder are ever deleted, and to the Recycle Bin.
            let path = PathBuf::from(audio_path);
            if path.is_file() && crate::paths::is_within(&path, &audio_dir) {
                let _ = remove_audio_files(vec![path.to_string_lossy().into_owned()]);
            }
        }
        Ok::<(), AppError>(())
    })
    .await
    .map_err(|err| AppError::Database(format!("No se pudo eliminar la sesión ({err}).")))?
}

// --- Segments ---

#[tauri::command]
pub fn update_segment(
    state: State<'_, AppState>,
    segment_id: i64,
    text: String,
    speaker_label: Option<String>,
) -> Result<SegmentRecord, AppError> {
    let db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
    db.update_segment(segment_id, &text, speaker_label)
}

#[tauri::command]
pub fn delete_segment(state: State<'_, AppState>, segment_id: i64) -> Result<(), AppError> {
    let mut db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
    db.delete_segment(segment_id)
}

/// Deletes several lines at once: a hand-picked set, a stretch, or everything from or up to a
/// line. `gap_ids` are the untranscribed stretches inside the cut.
#[tauri::command]
pub fn delete_segments(
    state: State<'_, AppState>,
    session_id: String,
    segment_ids: Vec<i64>,
    gap_ids: Option<Vec<i64>>,
) -> Result<usize, AppError> {
    let mut db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
    db.delete_segments(&session_id, &segment_ids, &gap_ids.unwrap_or_default())
}

#[tauri::command]
pub fn rename_speaker(
    state: State<'_, AppState>,
    session_id: String,
    old_speaker: String,
    new_speaker: String,
) -> Result<usize, AppError> {
    let db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
    db.rename_speaker_in_session(&session_id, &old_speaker, &new_speaker)
}

#[tauri::command]
pub async fn merge_segments(
    state: State<'_, AppState>,
    session_id: String,
    segment_ids: Vec<i64>,
) -> Result<SegmentRecord, AppError> {
    let db_arc = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || {
        let mut db = db_arc.lock().map_err(|_| {
            AppError::Database("No se pudo acceder a la base de datos.".to_string())
        })?;
        db.merge_segments(&session_id, &segment_ids)
    })
    .await
    .map_err(|err| AppError::Database(format!("No se pudieron fusionar los segmentos ({err}).")))?
}

#[tauri::command]
pub async fn split_segment(
    state: State<'_, AppState>,
    segment_id: i64,
    split_char_index: usize,
) -> Result<Vec<SegmentRecord>, AppError> {
    let db_arc = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || {
        let mut db = db_arc.lock().map_err(|_| {
            AppError::Database("No se pudo acceder a la base de datos.".to_string())
        })?;
        db.split_segment(segment_id, split_char_index)
    })
    .await
    .map_err(|err| AppError::Database(format!("No se pudo dividir el segmento ({err}).")))?
}

// --- Notes ---

#[tauri::command]
pub fn create_note(
    state: State<'_, AppState>,
    session_id: String,
    timestamp_ms: u64,
    content: String,
) -> Result<NoteRecord, AppError> {
    let db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
    db.create_note(&session_id, timestamp_ms, &content)
}

#[tauri::command]
pub fn update_note(
    state: State<'_, AppState>,
    note_id: String,
    content: String,
) -> Result<NoteRecord, AppError> {
    let db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
    db.update_note(&note_id, &content)
}

#[tauri::command]
pub fn delete_note(state: State<'_, AppState>, note_id: String) -> Result<(), AppError> {
    let db = state
        .db
        .lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
    db.delete_note(&note_id)
}

// --- Search & Export ---

#[tauri::command]
pub async fn search_transcripts(
    state: State<'_, AppState>,
    query: String,
    filters: Option<SearchFilters>,
) -> Result<Vec<SearchHit>, AppError> {
    let db_arc = Arc::clone(&state.db);
    let effective_filters = filters.unwrap_or_default();
    tokio::task::spawn_blocking(move || {
        let db = db_arc.lock().map_err(|_| {
            AppError::Database("No se pudo acceder a la base de datos.".to_string())
        })?;
        db.search_segments_fts(&query, &effective_filters)
    })
    .await
    .map_err(|err| AppError::Database(format!("Error ejecutando la búsqueda FTS5 ({err}).")))?
}

#[tauri::command]
pub async fn export_session_content(
    state: State<'_, AppState>,
    session_id: String,
    format: ExportFormat,
    options: Option<ExportOptions>,
) -> Result<ExportOutput, AppError> {
    let db_arc = Arc::clone(&state.db);
    let opts = options.unwrap_or_default();
    tokio::task::spawn_blocking(move || {
        let db = db_arc.lock().map_err(|_| {
            AppError::Database("No se pudo acceder a la base de datos.".to_string())
        })?;
        let detail = db.get_session_detail(&session_id)?;
        export_session_with(&detail, format, &opts)
    })
    .await
    .map_err(|err| AppError::Internal(format!("No se pudo generar la exportación ({err}).")))?
}

#[tauri::command]
pub async fn export_session_to_file(
    state: State<'_, AppState>,
    session_id: String,
    format: ExportFormat,
    output_path: Option<String>,
    options: Option<ExportOptions>,
) -> Result<String, AppError> {
    let db_arc = Arc::clone(&state.db);
    let exports_dir = state.app_data_dir.join("exports");
    let opts = options.unwrap_or_default();
    tokio::task::spawn_blocking(move || {
        let db = db_arc.lock().map_err(|_| {
            AppError::Database("No se pudo acceder a la base de datos.".to_string())
        })?;
        let detail = db.get_session_detail(&session_id)?;
        let output = export_session_with(&detail, format, &opts)?;
        let custom = output_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        let written = write_export_to_disk(&output, &exports_dir, custom.as_deref())?;
        Ok::<String, AppError>(written.to_string_lossy().into_owned())
    })
    .await
    .map_err(|err| AppError::Io(format!("No se pudo guardar el archivo exportado ({err}).")))?
}

// --- AI documents export ---

#[tauri::command]
pub async fn export_ai_output(
    state: State<'_, AppState>,
    output_id: String,
    format: ExportFormat,
    include_timestamps: bool,
    output_path: Option<String>,
) -> Result<ExportOutput, AppError> {
    let db_arc = Arc::clone(&state.db);
    let exports_dir = state.app_data_dir.join("exports");
    tokio::task::spawn_blocking(move || {
        let (title, content) = {
            let db = db_arc.lock().map_err(|_| {
                AppError::Database("No se pudo acceder a la base de datos.".to_string())
            })?;
            db.get_session_ai_output_content(&output_id)?
        };
        let output = export_ai_document(&title, &content, format, include_timestamps)?;
        if let Some(path) = output_path.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
            write_export_to_disk(&output, &exports_dir, Some(std::path::Path::new(path)))?;
        }
        Ok(output)
    })
    .await
    .map_err(|err| AppError::Internal(format!("No se pudo exportar el documento ({err}).")))?
}

// --- Lifecycle, batch operations and maintenance ---

fn lock_db(db: &Arc<std::sync::Mutex<crate::db::Database>>) -> Result<std::sync::MutexGuard<'_, crate::db::Database>, AppError> {
    db.lock()
        .map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))
}

/// Moves audio files to the Windows Recycle Bin (recoverable), falling back to a
/// plain delete only when the Bin is unavailable. Missing files count as done.
fn remove_audio_files(paths: Vec<String>) -> usize {
    paths
        .into_iter()
        .filter(|p| {
            let path = std::path::Path::new(p);
            !path.exists() || trash::delete(path).is_ok() || std::fs::remove_file(path).is_ok()
        })
        .count()
}

/// Audio file of a live session that was never linked (the app closed before the
/// recording finished). Live recordings are written as `{session_id}.{ext}`; FLAC is
/// staged as WAV, so both are looked for.
pub fn find_unlinked_audio(audio_dir: &std::path::Path, session_id: &str) -> Option<String> {
    // WAV first: it is the staging file of a FLAC recording, and while it exists it is
    // the complete recording (a `.flac` beside it may be an unfinished conversion).
    ["wav", "opus", "mp3", "flac"]
        .iter()
        .map(|ext| audio_dir.join(format!("{session_id}.{ext}")))
        .find(|p| p.is_file() && std::fs::metadata(p).map(|m| m.len() > 44).unwrap_or(false))
        .map(|p| p.to_string_lossy().into_owned())
}

/// Duration of a saved recording in any supported format.
pub fn wav_duration_ms(path: &str) -> Option<u64> {
    crate::audio::codec::audio_duration_ms(std::path::Path::new(path))
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompressResult {
    pub converted: usize,
    pub skipped: usize,
    pub failed: usize,
    pub bytes_before: u64,
    pub bytes_after: u64,
}

/// Re-encodes saved recordings into `format` (default: the format chosen in Settings).
/// The original file is deleted only once the new one decoded back successfully.
#[tauri::command]
pub async fn compress_sessions_audio(
    state: State<'_, AppState>,
    session_ids: Option<Vec<String>>,
    format: Option<String>,
    bitrate_kbps: Option<u32>,
) -> Result<CompressResult, AppError> {
    use crate::audio::codec::{audio_duration_ms, transcode_file, AudioFormat};
    if let Some(ids) = session_ids.as_deref() {
        ensure_not_live(&state, ids)?;
    }
    let live = state.live_pipeline.busy_session_ids();
    let (setting_format, setting_kbps) = crate::commands::stt::audio_format_setting(&state);
    let target = format.as_deref().map(AudioFormat::parse).unwrap_or(setting_format);
    let kbps = bitrate_kbps.unwrap_or(setting_kbps).clamp(8, 320);
    let db_arc = Arc::clone(&state.db);
    let audio_dir = state.audio_dir.clone();
    tokio::task::spawn_blocking(move || {
        let candidates = lock_db(&db_arc)?.sessions_with_audio(session_ids.as_deref())?;
        let mut out = CompressResult { converted: 0, skipped: 0, failed: 0, bytes_before: 0, bytes_after: 0 };
        for (id, path) in candidates {
            let src = std::path::PathBuf::from(&path);
            if live.contains(&id) || !src.is_file() || AudioFormat::from_path(&src) == Some(target) {
                out.skipped += 1;
                continue;
            }
            let before = std::fs::metadata(&src).map(|m| m.len()).unwrap_or(0);
            let dest_dir = src.parent().map(std::path::Path::to_path_buf).unwrap_or_else(|| audio_dir.clone());
            match transcode_file(&src, &dest_dir, target, kbps) {
                Ok((dest, _)) if audio_duration_ms(&dest).is_some() => {
                    let after = std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0);
                    if lock_db(&db_arc)?.set_audio_path(&id, &dest.to_string_lossy()).is_err() {
                        let _ = std::fs::remove_file(&dest);
                        out.failed += 1;
                        continue;
                    }
                    // Recycle Bin rather than a hard delete: recoverable if needed.
                    if trash::delete(&src).is_err() {
                        let _ = std::fs::remove_file(&src);
                    }
                    out.converted += 1;
                    out.bytes_before += before;
                    out.bytes_after += after;
                }
                _ => out.failed += 1,
            }
        }
        Ok(out)
    })
    .await
    .map_err(|err| AppError::Audio(format!("No se pudo comprimir el audio ({err}).")))?
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchResult {
    pub affected: usize,
    pub files_removed: usize,
}

#[tauri::command]
pub async fn trash_sessions(state: State<'_, AppState>, session_ids: Vec<String>) -> Result<BatchResult, AppError> {
    ensure_not_live(&state, &session_ids)?;
    let db_arc = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || {
        let affected = lock_db(&db_arc)?.trash_sessions(&session_ids)?;
        Ok(BatchResult { affected, files_removed: 0 })
    })
    .await
    .map_err(|err| AppError::Database(format!("No se pudieron mover a la papelera ({err}).")))?
}

#[tauri::command]
pub async fn restore_sessions(state: State<'_, AppState>, session_ids: Vec<String>) -> Result<BatchResult, AppError> {
    let db_arc = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || {
        let affected = lock_db(&db_arc)?.restore_sessions(&session_ids)?;
        Ok(BatchResult { affected, files_removed: 0 })
    })
    .await
    .map_err(|err| AppError::Database(format!("No se pudieron restaurar ({err}).")))?
}

#[tauri::command]
pub async fn archive_sessions(
    state: State<'_, AppState>,
    session_ids: Vec<String>,
    archived: bool,
) -> Result<BatchResult, AppError> {
    let db_arc = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || {
        let affected = lock_db(&db_arc)?.set_sessions_archived(&session_ids, archived)?;
        Ok(BatchResult { affected, files_removed: 0 })
    })
    .await
    .map_err(|err| AppError::Database(format!("No se pudo archivar ({err}).")))?
}

#[tauri::command]
pub async fn delete_sessions_permanently(
    state: State<'_, AppState>,
    session_ids: Vec<String>,
) -> Result<BatchResult, AppError> {
    ensure_not_live(&state, &session_ids)?;
    let db_arc = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || {
        let audio = lock_db(&db_arc)?.delete_sessions_permanently(&session_ids)?;
        Ok(BatchResult { affected: session_ids.len(), files_removed: remove_audio_files(audio) })
    })
    .await
    .map_err(|err| AppError::Database(format!("No se pudieron eliminar ({err}).")))?
}

#[tauri::command]
pub async fn empty_trash(state: State<'_, AppState>) -> Result<BatchResult, AppError> {
    let db_arc = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || {
        let mut db = lock_db(&db_arc)?;
        let ids = db.trashed_ids()?;
        let audio = db.delete_sessions_permanently(&ids)?;
        Ok(BatchResult { affected: ids.len(), files_removed: remove_audio_files(audio) })
    })
    .await
    .map_err(|err| AppError::Database(format!("No se pudo vaciar la papelera ({err}).")))?
}

#[tauri::command]
pub async fn delete_sessions_audio(
    state: State<'_, AppState>,
    session_ids: Vec<String>,
) -> Result<BatchResult, AppError> {
    ensure_not_live(&state, &session_ids)?;
    let db_arc = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || {
        let audio = lock_db(&db_arc)?.clear_sessions_audio(&session_ids)?;
        let affected = audio.len();
        Ok(BatchResult { affected, files_removed: remove_audio_files(audio) })
    })
    .await
    .map_err(|err| AppError::Database(format!("No se pudo borrar el audio ({err}).")))?
}

#[tauri::command]
pub async fn move_sessions_to_folder(
    state: State<'_, AppState>,
    session_ids: Vec<String>,
    folder_id: Option<String>,
) -> Result<BatchResult, AppError> {
    let db_arc = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || {
        let affected = lock_db(&db_arc)?.move_sessions_to_folder(&session_ids, folder_id.as_deref())?;
        Ok(BatchResult { affected, files_removed: 0 })
    })
    .await
    .map_err(|err| AppError::Database(format!("No se pudieron mover ({err}).")))?
}

#[tauri::command]
pub async fn tag_sessions(
    state: State<'_, AppState>,
    session_ids: Vec<String>,
    tag_id: String,
) -> Result<BatchResult, AppError> {
    let db_arc = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || {
        let affected = lock_db(&db_arc)?.add_tag_to_sessions(&session_ids, &tag_id)?;
        Ok(BatchResult { affected, files_removed: 0 })
    })
    .await
    .map_err(|err| AppError::Database(format!("No se pudo etiquetar ({err}).")))?
}

/// Adds and/or removes several tags on several sessions at once.
#[tauri::command]
pub async fn set_tags_on_sessions(
    state: State<'_, AppState>,
    session_ids: Vec<String>,
    add_tag_ids: Vec<String>,
    remove_tag_ids: Vec<String>,
) -> Result<BatchResult, AppError> {
    let db_arc = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || {
        let affected = lock_db(&db_arc)?.set_tags_on_sessions(&session_ids, &add_tag_ids, &remove_tag_ids)?;
        Ok(BatchResult { affected, files_removed: 0 })
    })
    .await
    .map_err(|err| AppError::Database(format!("No se pudo etiquetar ({err}).")))?
}

/// Marks a session that was left "in progress" as finished.
#[tauri::command]
pub async fn finalize_stuck_session(state: State<'_, AppState>, session_id: String) -> Result<(), AppError> {
    if state.live_pipeline.is_busy(&session_id) {
        return Err(AppError::Stt(
            "Esta sesión se está grabando o terminando de transcribir. Espera a que acabe.".to_string(),
        ));
    }
    let db_arc = Arc::clone(&state.db);
    let audio_dir = state.audio_dir.clone();
    tokio::task::spawn_blocking(move || {
        let db = lock_db(&db_arc)?;
        // A crashed recording may have left its audio without being linked.
        let audio = db.audio_path_of(&session_id)?.or_else(|| find_unlinked_audio(&audio_dir, &session_id));
        let duration = audio.as_deref().and_then(wav_duration_ms);
        db.finalize_session_now(&session_id, duration, audio.as_deref())
    })
    .await
    .map_err(|err| AppError::Database(format!("No se pudo finalizar la sesión ({err}).")))?
}

#[tauri::command]
pub async fn get_maintenance_report(
    state: State<'_, AppState>,
) -> Result<crate::db::sessions::MaintenanceReport, AppError> {
    let db_arc = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || lock_db(&db_arc)?.maintenance_report())
        .await
        .map_err(|err| AppError::Database(format!("No se pudo analizar la biblioteca ({err}).")))?
}

/// Closes every stuck session and moves empty ones to the trash.
#[tauri::command]
pub async fn run_library_maintenance(state: State<'_, AppState>) -> Result<BatchResult, AppError> {
    let live_ids = state.live_pipeline.busy_session_ids();
    let db_arc = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || {
        let mut db = lock_db(&db_arc)?;
        let mut affected = 0;
        for (id, audio) in db.unfinished_sessions(&live_ids)? {
            let duration = audio.as_deref().and_then(wav_duration_ms);
            db.finalize_session_now(&id, duration, None)?;
            affected += 1;
        }
        let empty = db.empty_session_ids()?;
        affected += db.trash_sessions(&empty)?;
        Ok(BatchResult { affected, files_removed: 0 })
    })
    .await
    .map_err(|err| AppError::Database(format!("No se pudo hacer el mantenimiento ({err}).")))?
}

fn ensure_not_live(state: &AppState, ids: &[String]) -> Result<(), AppError> {
    if ids.iter().any(|id| state.live_pipeline.is_busy(id)) {
        return Err(AppError::Stt(
            "Una de las sesiones se está grabando o terminando de transcribir. Espera a que acabe.".to_string(),
        ));
    }
    Ok(())
}

/// Opens Explorer with the session's audio file selected (or the audio folder).
#[tauri::command]
pub async fn reveal_session_audio(state: State<'_, AppState>, session_id: Option<String>) -> Result<(), AppError> {
    let audio_dir = state.audio_dir.clone();
    let path = match session_id {
        Some(id) => lock_db(&state.db)?.audio_path_of(&id)?,
        None => None,
    };
    let mut cmd = std::process::Command::new("explorer.exe");
    match path.filter(|p| std::path::Path::new(p).is_file()) {
        Some(file) => {
            // Explorer parses its own command line: the path must be quoted as a whole,
            // which `arg` does not do for "/select,<path with spaces>".
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.raw_arg(format!("/select,\"{file}\""));
            }
            #[cfg(not(windows))]
            cmd.arg(format!("/select,{file}"));
        }
        None => {
            std::fs::create_dir_all(&audio_dir)?;
            cmd.arg(&audio_dir);
        }
    }
    cmd.spawn()
        .map_err(|err| AppError::Io(format!("No se pudo abrir el Explorador ({err}).")))?;
    Ok(())
}

#[tauri::command]
pub async fn search_documents(
    state: State<'_, AppState>,
    query: String,
    filters: Option<SearchFilters>,
) -> Result<Vec<crate::db::search::DocumentSearchHit>, AppError> {
    let db_arc = Arc::clone(&state.db);
    let f = filters.unwrap_or_default();
    tokio::task::spawn_blocking(move || lock_db(&db_arc)?.search_documents_fts(&query, &f))
        .await
        .map_err(|err| AppError::Database(format!("Error buscando en los documentos ({err}).")))?
}

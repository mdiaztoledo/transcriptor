use std::path::Path;

use chrono::{DateTime, Duration, Utc};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::db::Database;
use crate::error::AppError;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettingsRecord {
    pub minimize_to_tray: bool,
    pub show_gdpr_notice: bool,
    pub audio_retention_policy: String,
    pub audio_retention_days: u32,
    pub custom_models_dir: Option<String>,
    pub hotkey_toggle_recording: String,
    pub hotkey_toggle_pause: String,
    pub hotkey_toggle_mute: String,
    pub hotkey_quick_bookmark: String,
    pub hotkey_toggle_overlay: String,
    pub launch_at_login: bool,
    pub start_minimized: bool,
    pub trash_retention_days: u32,
    pub audio_format: String,
    pub audio_bitrate_kbps: u32,
    pub acceleration: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveAppSettingsInput {
    pub minimize_to_tray: bool,
    pub show_gdpr_notice: bool,
    pub audio_retention_policy: String,
    pub audio_retention_days: u32,
    pub custom_models_dir: Option<String>,
    pub hotkey_toggle_recording: String,
    pub hotkey_toggle_pause: String,
    pub hotkey_toggle_mute: String,
    pub hotkey_quick_bookmark: String,
    #[serde(default = "default_overlay_hotkey")]
    pub hotkey_toggle_overlay: String,
    #[serde(default)]
    pub launch_at_login: bool,
    #[serde(default)]
    pub start_minimized: bool,
    #[serde(default = "default_trash_days")]
    pub trash_retention_days: u32,
    #[serde(default = "default_audio_format")]
    pub audio_format: String,
    #[serde(default = "default_audio_bitrate")]
    pub audio_bitrate_kbps: u32,
    #[serde(default = "default_acceleration")]
    pub acceleration: String,
}

fn default_audio_format() -> String {
    "opus".to_string()
}

fn default_audio_bitrate() -> u32 {
    24
}

fn default_acceleration() -> String {
    "auto".to_string()
}

fn default_overlay_hotkey() -> String {
    "Ctrl+Shift+O".to_string()
}

fn default_trash_days() -> u32 {
    30
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioRetentionReport {
    pub files_removed: usize,
    pub bytes_freed: u64,
    pub sessions_updated: usize,
    pub total_audio_files: usize,
    pub total_audio_bytes: u64,
}

fn normalize_retention_policy(raw: &str) -> Result<&'static str, AppError> {
    match raw.trim() {
        "keep_forever" | "keepForever" => Ok("keep_forever"),
        "delete_after_days" | "deleteAfterDays" => Ok("delete_after_days"),
        other => Err(AppError::Database(format!(
            "Política de retención no soportada: «{other}»."
        ))),
    }
}

impl Database {
    pub fn get_app_settings(&self) -> Result<AppSettingsRecord, AppError> {
        self.conn()
            .query_row(
                "
                SELECT minimize_to_tray, show_gdpr_notice, audio_retention_policy,
                       audio_retention_days, custom_models_dir, hotkey_toggle_recording,
                       hotkey_toggle_pause, hotkey_toggle_mute, hotkey_quick_bookmark, updated_at,
                       hotkey_toggle_overlay, launch_at_login, start_minimized, trash_retention_days,
                       audio_format, audio_bitrate_kbps, acceleration
                FROM app_settings
                WHERE id = 1
                ",
                [],
                |row| {
                    let min_tray: i64 = row.get(0)?;
                    let gdpr: i64 = row.get(1)?;
                    let days: i64 = row.get(3)?;
                    Ok(AppSettingsRecord {
                        minimize_to_tray: min_tray != 0,
                        show_gdpr_notice: gdpr != 0,
                        audio_retention_policy: row.get(2)?,
                        audio_retention_days: u32::try_from(days.max(1)).unwrap_or(30),
                        custom_models_dir: row.get(4)?,
                        hotkey_toggle_recording: row.get(5)?,
                        hotkey_toggle_pause: row.get(6)?,
                        hotkey_toggle_mute: row.get(7)?,
                        hotkey_quick_bookmark: row.get(8)?,
                        updated_at: row.get(9)?,
                        hotkey_toggle_overlay: row.get(10)?,
                        launch_at_login: row.get::<_, i64>(11)? != 0,
                        start_minimized: row.get::<_, i64>(12)? != 0,
                        trash_retention_days: u32::try_from(row.get::<_, i64>(13)?.max(1)).unwrap_or(30),
                        audio_format: row.get(14)?,
                        audio_bitrate_kbps: u32::try_from(row.get::<_, i64>(15)?.max(8)).unwrap_or(24),
                        acceleration: row.get(16)?,
                    })
                },
            )
            .optional()?
            .ok_or_else(|| {
                AppError::Database("No se encontró la configuración de aplicación.".to_string())
            })
    }

    pub fn save_app_settings(
        &self,
        input: &SaveAppSettingsInput,
    ) -> Result<AppSettingsRecord, AppError> {
        let policy = normalize_retention_policy(&input.audio_retention_policy)?;
        let days = input.audio_retention_days.clamp(1, 3650);
        let custom_dir = input
            .custom_models_dir
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let now = Utc::now().to_rfc3339();

        self.conn().execute(
            "
            UPDATE app_settings
            SET minimize_to_tray = ?1, show_gdpr_notice = ?2, audio_retention_policy = ?3,
                audio_retention_days = ?4, custom_models_dir = ?5,
                hotkey_toggle_recording = ?6, hotkey_toggle_pause = ?7,
                hotkey_toggle_mute = ?8, hotkey_quick_bookmark = ?9, updated_at = ?10,
                hotkey_toggle_overlay = ?11, launch_at_login = ?12, start_minimized = ?13,
                trash_retention_days = ?14, audio_format = ?15, audio_bitrate_kbps = ?16,
                acceleration = ?17
            WHERE id = 1
            ",
            params![
                i32::from(input.minimize_to_tray),
                i32::from(input.show_gdpr_notice),
                policy,
                i64::from(days),
                custom_dir,
                input.hotkey_toggle_recording.trim(),
                input.hotkey_toggle_pause.trim(),
                input.hotkey_toggle_mute.trim(),
                input.hotkey_quick_bookmark.trim(),
                now,
                input.hotkey_toggle_overlay.trim(),
                i32::from(input.launch_at_login),
                i32::from(input.start_minimized),
                i64::from(input.trash_retention_days.clamp(1, 3650)),
                crate::audio::codec::AudioFormat::parse(&input.audio_format).as_str(),
                i64::from(input.audio_bitrate_kbps.clamp(8, 320)),
                if input.acceleration == "cpu" { "cpu" } else { "auto" },
            ],
        )?;

        self.get_app_settings()
    }

    /// Counts audio files currently linked in SQLite and existing on disk.
    pub fn compute_audio_storage_stats(&self, audio_dir: &Path) -> Result<(usize, u64), AppError> {
        let mut stmt = self
            .conn()
            .prepare("SELECT audio_path FROM sessions WHERE audio_path IS NOT NULL")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;

        let mut count = 0_usize;
        let mut bytes = 0_u64;
        for row in rows {
            let raw = row?;
            let path = Path::new(&raw);
            let candidate = if path.is_absolute() {
                path.to_path_buf()
            } else {
                audio_dir.join(path)
            };
            if let Ok(meta) = std::fs::metadata(&candidate) {
                if meta.is_file() {
                    count = count.saturating_add(1);
                    bytes = bytes.saturating_add(meta.len());
                }
            }
        }
        Ok((count, bytes))
    }

    /// Deletes expired audio WAV files according to `app_settings`, keeping all transcripts intact.
    pub fn apply_audio_retention(&self, audio_dir: &Path) -> Result<AudioRetentionReport, AppError> {
        let settings = self.get_app_settings()?;
        if settings.audio_retention_policy != "delete_after_days" {
            let (total_audio_files, total_audio_bytes) =
                self.compute_audio_storage_stats(audio_dir)?;
            return Ok(AudioRetentionReport {
                files_removed: 0,
                bytes_freed: 0,
                sessions_updated: 0,
                total_audio_files,
                total_audio_bytes,
            });
        }

        let cutoff = Utc::now() - Duration::days(i64::from(settings.audio_retention_days));
        let mut stmt = self.conn().prepare(
            "SELECT id, started_at, audio_path FROM sessions WHERE audio_path IS NOT NULL",
        )?;
        let candidates: Vec<(String, String, String)> = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);

        let now = Utc::now().to_rfc3339();
        let mut files_removed = 0_usize;
        let mut bytes_freed = 0_u64;
        let mut sessions_updated = 0_usize;

        for (session_id, started_at, raw_path) in candidates {
            let Ok(parsed_dt) = DateTime::parse_from_rfc3339(&started_at) else {
                continue;
            };
            if parsed_dt.with_timezone(&Utc) >= cutoff {
                continue;
            }

            let path = Path::new(&raw_path);
            let candidate = if path.is_absolute() {
                path.to_path_buf()
            } else {
                audio_dir.join(path)
            };

            // Only files inside the audio folder are ever removed, to the Recycle Bin.
            if candidate.is_file() && crate::paths::is_within(&candidate, audio_dir) {
                if let Ok(meta) = std::fs::metadata(&candidate) {
                    bytes_freed = bytes_freed.saturating_add(meta.len());
                }
                if trash::delete(&candidate).is_ok() || std::fs::remove_file(&candidate).is_ok() {
                    files_removed = files_removed.saturating_add(1);
                }
            }

            let changed = self.conn().execute(
                "UPDATE sessions SET audio_path = NULL, updated_at = ?1 WHERE id = ?2",
                params![now, session_id],
            )?;
            sessions_updated = sessions_updated.saturating_add(changed);
        }

        let (total_audio_files, total_audio_bytes) = self.compute_audio_storage_stats(audio_dir)?;
        Ok(AudioRetentionReport {
            files_removed,
            bytes_freed,
            sessions_updated,
            total_audio_files,
            total_audio_bytes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::sessions::{CreateSessionInput, NewSegmentInput};

    #[test]
    fn audio_retention_deletes_only_expired_wavs_and_preserves_transcripts() {
        let dir = std::env::temp_dir().join(format!(
            "transcriptor_retention_test_{}_{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        std::fs::create_dir_all(&dir).expect("temp dir created");

        let old_wav = dir.join("old.wav");
        let fresh_wav = dir.join("fresh.wav");
        std::fs::write(&old_wav, vec![1_u8; 2048]).expect("write old wav");
        std::fs::write(&fresh_wav, vec![2_u8; 1024]).expect("write fresh wav");

        let db = Database::open_in_memory().expect("open db");
        let old_session = db
            .create_session(&CreateSessionInput {
                title: "Sesión antigua".to_string(),
                capture_mode: "dual".to_string(),
                source_app: None,
                stt_model: "whisper-tiny".to_string(),
                stt_engine: "whisper.cpp".to_string(),
                language: "es".to_string(),
                audio_path: Some(old_wav.to_string_lossy().into_owned()),
                folder_id: None,
            })
            .expect("old session");
        db.insert_segment(
            &old_session.id,
            &NewSegmentInput {
                speaker_label: "Yo".to_string(),
                channel: "mic".to_string(),
                start_ms: 0,
                end_ms: 2_000,
                text: "Este texto debe conservarse tras purgar el WAV.".to_string(),
                confidence: None,
            },
        )
        .expect("old segment");

        let old_date = (Utc::now() - Duration::days(45)).to_rfc3339();
        db.conn()
            .execute(
                "UPDATE sessions SET started_at = ?1 WHERE id = ?2",
                params![old_date, old_session.id],
            )
            .expect("backdate session");

        let fresh_session = db
            .create_session(&CreateSessionInput {
                title: "Sesión reciente".to_string(),
                capture_mode: "dual".to_string(),
                source_app: None,
                stt_model: "whisper-tiny".to_string(),
                stt_engine: "whisper.cpp".to_string(),
                language: "es".to_string(),
                audio_path: Some(fresh_wav.to_string_lossy().into_owned()),
                folder_id: None,
            })
            .expect("fresh session");

        db.save_app_settings(&SaveAppSettingsInput {
            minimize_to_tray: true,
            show_gdpr_notice: true,
            audio_retention_policy: "delete_after_days".to_string(),
            audio_retention_days: 30,
            custom_models_dir: None,
            hotkey_toggle_recording: "Ctrl+Shift+R".to_string(),
            hotkey_toggle_pause: "Ctrl+Shift+P".to_string(),
            hotkey_toggle_mute: "Ctrl+Shift+M".to_string(),
            hotkey_quick_bookmark: "Ctrl+Shift+B".to_string(),
            hotkey_toggle_overlay: "Ctrl+Shift+O".to_string(),
            launch_at_login: false,
            start_minimized: false,
            trash_retention_days: 30,
            audio_format: "opus".to_string(),
            audio_bitrate_kbps: 24,
            acceleration: "auto".to_string(),
        })
        .expect("save retention policy");

        let report = db.apply_audio_retention(&dir).expect("apply retention");
        assert_eq!(report.files_removed, 1);
        assert_eq!(report.bytes_freed, 2048);
        assert_eq!(report.sessions_updated, 1);
        assert_eq!(report.total_audio_files, 1);
        assert_eq!(report.total_audio_bytes, 1024);

        assert!(!old_wav.exists());
        assert!(fresh_wav.exists());

        let old_detail = db.get_session_detail(&old_session.id).expect("old detail");
        assert_eq!(old_detail.session.audio_path, None);
        assert_eq!(old_detail.segments.len(), 1);

        let fresh_detail = db
            .get_session_detail(&fresh_session.id)
            .expect("fresh detail");
        assert!(fresh_detail.session.audio_path.is_some());

        let _ = std::fs::remove_dir_all(&dir);
    }
}

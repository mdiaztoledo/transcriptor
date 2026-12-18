use chrono::Utc;
use rusqlite::{params, Connection};

use crate::ai::prompts::builtin_prompt_templates;
use crate::error::AppError;

pub const LATEST_SCHEMA_VERSION: i64 = 11;

const MIGRATION_0_NAME: &str = "initial_bootstrap";
const MIGRATION_1_NAME: &str = "phase4_core_schema_fts5_vec";
const MIGRATION_2_NAME: &str = "phase5_ai_profiles_templates_and_chat";
const MIGRATION_3_NAME: &str = "phase6_rag_embeddings_and_global_chat";
const MIGRATION_4_NAME: &str = "phase7_app_settings_and_audio_retention";
const MIGRATION_5_NAME: &str = "v0_3_trash_archive_clean_labels_startup";
const MIGRATION_6_NAME: &str = "v0_4_documents_fts_quick_summary";
const MIGRATION_7_NAME: &str = "v0_5_audio_formats_acceleration_gaps";
const MIGRATION_8_NAME: &str = "v0_7_library_conversations_local_rag_default";
const MIGRATION_9_NAME: &str = "v0_9_supporting_transcripts";
const MIGRATION_10_NAME: &str = "v0_10_activity_queue";
const MIGRATION_11_NAME: &str = "v0_10_2_manual_edit_marks";

/// Applies all pending database migrations idempotently inside transactions.
pub fn run_migrations(conn: &mut Connection) -> Result<(), AppError> {
    apply_migration_0(conn)?;
    apply_migration_1(conn)?;
    apply_migration_2(conn)?;
    apply_migration_3(conn)?;
    apply_migration_4(conn)?;
    apply_migration_5(conn)?;
    apply_migration_6(conn)?;
    apply_migration_7(conn)?;
    apply_migration_8(conn)?;
    apply_migration_9(conn)?;
    apply_migration_10(conn)?;
    apply_migration_11(conn)?;
    Ok(())
}

fn is_migration_applied(conn: &Connection, version: i64) -> Result<bool, AppError> {
    let exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version = ?1)",
        params![version],
        |row| row.get(0),
    )?;
    Ok(exists)
}

fn record_migration(tx: &rusqlite::Transaction<'_>, version: i64, name: &str) -> Result<(), AppError> {
    let now = Utc::now().to_rfc3339();
    tx.execute(
        "INSERT INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, ?3)",
        params![version, name, now],
    )?;
    Ok(())
}

fn apply_migration_0(conn: &mut Connection) -> Result<(), AppError> {
    let tx = conn.transaction()?;
    tx.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS schema_migrations (
            version INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            applied_at TEXT NOT NULL
        );
        ",
    )?;

    let exists: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version = ?1)",
        params![0_i64],
        |row| row.get(0),
    )?;

    if !exists {
        record_migration(&tx, 0, MIGRATION_0_NAME)?;
    }

    tx.commit()?;
    Ok(())
}

fn apply_migration_1(conn: &mut Connection) -> Result<(), AppError> {
    if is_migration_applied(conn, 1)? {
        return Ok(());
    }

    let tx = conn.transaction()?;
    tx.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS folders (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            parent_id TEXT REFERENCES folders(id) ON DELETE SET NULL,
            color TEXT,
            vocabulary_prompt TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS sessions (
            id TEXT PRIMARY KEY,
            title TEXT NOT NULL,
            started_at TEXT NOT NULL,
            ended_at TEXT,
            duration_ms INTEGER NOT NULL DEFAULT 0,
            capture_mode TEXT NOT NULL DEFAULT 'dual',
            source_app TEXT,
            stt_model TEXT NOT NULL DEFAULT '',
            stt_engine TEXT NOT NULL DEFAULT '',
            language TEXT NOT NULL DEFAULT 'es',
            audio_path TEXT,
            folder_id TEXT REFERENCES folders(id) ON DELETE SET NULL,
            summary TEXT,
            is_favorite INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS segments (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
            speaker_label TEXT NOT NULL,
            channel TEXT NOT NULL,
            start_ms INTEGER NOT NULL,
            end_ms INTEGER NOT NULL,
            text TEXT NOT NULL,
            confidence REAL,
            is_edited INTEGER NOT NULL DEFAULT 0
        );

        CREATE TABLE IF NOT EXISTS notes (
            id TEXT PRIMARY KEY,
            session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
            timestamp_ms INTEGER NOT NULL,
            content TEXT NOT NULL,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS tags (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL UNIQUE COLLATE NOCASE,
            color TEXT NOT NULL DEFAULT '#6366f1',
            created_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS session_tags (
            session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
            tag_id TEXT NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
            PRIMARY KEY (session_id, tag_id)
        );

        CREATE VIRTUAL TABLE IF NOT EXISTS segments_fts USING fts5(
            text,
            speaker_label,
            content='segments',
            content_rowid='id',
            tokenize='unicode61 remove_diacritics 2'
        );

        CREATE TRIGGER IF NOT EXISTS segments_ai AFTER INSERT ON segments BEGIN
            INSERT INTO segments_fts(rowid, text, speaker_label)
            VALUES (new.id, new.text, new.speaker_label);
        END;

        CREATE TRIGGER IF NOT EXISTS segments_ad AFTER DELETE ON segments BEGIN
            INSERT INTO segments_fts(segments_fts, rowid, text, speaker_label)
            VALUES ('delete', old.id, old.text, old.speaker_label);
        END;

        CREATE TRIGGER IF NOT EXISTS segments_au AFTER UPDATE ON segments BEGIN
            INSERT INTO segments_fts(segments_fts, rowid, text, speaker_label)
            VALUES ('delete', old.id, old.text, old.speaker_label);
            INSERT INTO segments_fts(rowid, text, speaker_label)
            VALUES (new.id, new.text, new.speaker_label);
        END;

        CREATE TABLE IF NOT EXISTS chunks (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
            chunk_index INTEGER NOT NULL,
            start_ms INTEGER NOT NULL,
            end_ms INTEGER NOT NULL,
            text TEXT NOT NULL,
            embedding_model TEXT NOT NULL DEFAULT '',
            embedding_dim INTEGER NOT NULL DEFAULT 384,
            created_at TEXT NOT NULL
        );

        CREATE VIRTUAL TABLE IF NOT EXISTS chunk_embeddings USING vec0(
            chunk_id INTEGER PRIMARY KEY,
            embedding float[384] distance_metric=cosine
        );

        CREATE INDEX IF NOT EXISTS idx_sessions_folder ON sessions(folder_id);
        CREATE INDEX IF NOT EXISTS idx_sessions_started_at ON sessions(started_at DESC);
        CREATE INDEX IF NOT EXISTS idx_segments_session_start ON segments(session_id, start_ms);
        CREATE INDEX IF NOT EXISTS idx_notes_session_ts ON notes(session_id, timestamp_ms);
        CREATE INDEX IF NOT EXISTS idx_chunks_session ON chunks(session_id);
        ",
    )?;

    record_migration(&tx, 1, MIGRATION_1_NAME)?;
    tx.commit()?;
    Ok(())
}

fn apply_migration_2(conn: &mut Connection) -> Result<(), AppError> {
    if is_migration_applied(conn, 2)? {
        return Ok(());
    }

    let now = Utc::now().to_rfc3339();
    let tx = conn.transaction()?;
    tx.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS ai_profiles (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            provider_kind TEXT NOT NULL,
            base_url TEXT NOT NULL,
            model TEXT NOT NULL DEFAULT '',
            temperature REAL NOT NULL DEFAULT 0.3,
            max_tokens INTEGER NOT NULL DEFAULT 2048,
            context_window INTEGER NOT NULL DEFAULT 32768,
            timeout_secs INTEGER NOT NULL DEFAULT 120,
            is_default INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS prompt_templates (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            description TEXT NOT NULL DEFAULT '',
            system_prompt TEXT NOT NULL,
            user_prompt TEXT NOT NULL,
            preferred_profile_id TEXT REFERENCES ai_profiles(id) ON DELETE SET NULL,
            is_builtin INTEGER NOT NULL DEFAULT 0,
            sort_order INTEGER NOT NULL DEFAULT 100,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS session_ai_outputs (
            id TEXT PRIMARY KEY,
            session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
            template_id TEXT REFERENCES prompt_templates(id) ON DELETE SET NULL,
            title TEXT NOT NULL,
            profile_id TEXT,
            model_used TEXT NOT NULL DEFAULT '',
            content TEXT NOT NULL,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS session_chat_messages (
            id TEXT PRIMARY KEY,
            session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
            role TEXT NOT NULL,
            content TEXT NOT NULL,
            profile_id TEXT,
            model_used TEXT,
            created_at TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_ai_outputs_session
            ON session_ai_outputs(session_id, created_at DESC);
        CREATE INDEX IF NOT EXISTS idx_ai_chat_session
            ON session_chat_messages(session_id, created_at ASC);
        ",
    )?;

    tx.execute(
        "
        INSERT OR IGNORE INTO ai_profiles (
            id, name, provider_kind, base_url, model, temperature, max_tokens,
            context_window, timeout_secs, is_default, created_at, updated_at
        )
        VALUES (?1, ?2, ?3, ?4, ?5, 0.3, 2048, 32768, 120, 1, ?6, ?7)
        ",
        params![
            "profile-ollama-local",
            "Ollama local",
            "ollama",
            "http://localhost:11434",
            "llama3.1:8b",
            now,
            now,
        ],
    )?;

    for tpl in builtin_prompt_templates() {
        tx.execute(
            "
            INSERT OR IGNORE INTO prompt_templates (
                id, name, description, system_prompt, user_prompt,
                preferred_profile_id, is_builtin, sort_order, created_at, updated_at
            )
            VALUES (?1, ?2, ?3, ?4, ?5, NULL, 1, ?6, ?7, ?8)
            ",
            params![
                tpl.id,
                tpl.name,
                tpl.description,
                tpl.system_prompt,
                tpl.user_prompt,
                tpl.sort_order,
                now,
                now,
            ],
        )?;
    }

    record_migration(&tx, 2, MIGRATION_2_NAME)?;
    tx.commit()?;
    Ok(())
}

fn apply_migration_3(conn: &mut Connection) -> Result<(), AppError> {
    if is_migration_applied(conn, 3)? {
        return Ok(());
    }

    let now = Utc::now().to_rfc3339();
    let tx = conn.transaction()?;
    tx.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS embedding_settings (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            provider_kind TEXT NOT NULL DEFAULT 'ollama',
            base_url TEXT NOT NULL DEFAULT 'http://localhost:11434',
            model TEXT NOT NULL DEFAULT 'nomic-embed-text',
            profile_id TEXT REFERENCES ai_profiles(id) ON DELETE SET NULL,
            embedding_dim INTEGER NOT NULL DEFAULT 384,
            chunk_max_chars INTEGER NOT NULL DEFAULT 900,
            chunk_overlap_chars INTEGER NOT NULL DEFAULT 150,
            updated_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS global_chat_messages (
            id TEXT PRIMARY KEY,
            role TEXT NOT NULL,
            content TEXT NOT NULL,
            citations_json TEXT NOT NULL DEFAULT '[]',
            profile_id TEXT,
            model_used TEXT,
            created_at TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_global_chat_created_at
            ON global_chat_messages(created_at ASC);
        ",
    )?;

    tx.execute(
        "
        INSERT OR IGNORE INTO embedding_settings (
            id, provider_kind, base_url, model, profile_id, embedding_dim,
            chunk_max_chars, chunk_overlap_chars, updated_at
        )
        VALUES (1, 'ollama', 'http://localhost:11434', 'nomic-embed-text', NULL, 384, 900, 150, ?1)
        ",
        params![now],
    )?;

    record_migration(&tx, 3, MIGRATION_3_NAME)?;
    tx.commit()?;
    Ok(())
}

fn apply_migration_4(conn: &mut Connection) -> Result<(), AppError> {
    if is_migration_applied(conn, 4)? {
        return Ok(());
    }

    let now = Utc::now().to_rfc3339();
    let tx = conn.transaction()?;
    tx.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS app_settings (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            minimize_to_tray INTEGER NOT NULL DEFAULT 1,
            show_gdpr_notice INTEGER NOT NULL DEFAULT 1,
            audio_retention_policy TEXT NOT NULL DEFAULT 'keep_forever',
            audio_retention_days INTEGER NOT NULL DEFAULT 30,
            custom_models_dir TEXT,
            hotkey_toggle_recording TEXT NOT NULL DEFAULT 'Ctrl+Shift+R',
            hotkey_toggle_pause TEXT NOT NULL DEFAULT 'Ctrl+Shift+P',
            hotkey_toggle_mute TEXT NOT NULL DEFAULT 'Ctrl+Shift+M',
            hotkey_quick_bookmark TEXT NOT NULL DEFAULT 'Ctrl+Shift+B',
            updated_at TEXT NOT NULL
        );
        ",
    )?;

    tx.execute(
        "
        INSERT OR IGNORE INTO app_settings (
            id, minimize_to_tray, show_gdpr_notice, audio_retention_policy, audio_retention_days,
            custom_models_dir, hotkey_toggle_recording, hotkey_toggle_pause,
            hotkey_toggle_mute, hotkey_quick_bookmark, updated_at
        )
        VALUES (
            1, 1, 1, 'keep_forever', 30, NULL,
            'Ctrl+Shift+R', 'Ctrl+Shift+P', 'Ctrl+Shift+M', 'Ctrl+Shift+B', ?1
        )
        ",
        params![now],
    )?;

    record_migration(&tx, 4, MIGRATION_4_NAME)?;
    tx.commit()?;
    Ok(())
}

/// v0.3: soft-delete (trash) and archive, cleaner speaker labels, startup and
/// overlay-shortcut settings, and the informal summary template.
fn apply_migration_5(conn: &mut Connection) -> Result<(), AppError> {
    if is_migration_applied(conn, 5)? {
        return Ok(());
    }

    let now = Utc::now().to_rfc3339();
    let tx = conn.transaction()?;
    tx.execute_batch(
        "
        ALTER TABLE sessions ADD COLUMN archived_at TEXT;
        ALTER TABLE sessions ADD COLUMN deleted_at TEXT;
        CREATE INDEX IF NOT EXISTS idx_sessions_deleted ON sessions(deleted_at);

        ALTER TABLE app_settings ADD COLUMN hotkey_toggle_overlay TEXT NOT NULL DEFAULT 'Ctrl+Shift+O';
        ALTER TABLE app_settings ADD COLUMN launch_at_login INTEGER NOT NULL DEFAULT 0;
        ALTER TABLE app_settings ADD COLUMN start_minimized INTEGER NOT NULL DEFAULT 0;
        ALTER TABLE app_settings ADD COLUMN trash_retention_days INTEGER NOT NULL DEFAULT 30;

        -- Generic channel labels carried no information and cluttered every line.
        UPDATE segments SET speaker_label = ''
            WHERE speaker_label IN ('Interlocutores', 'Archivo');
        UPDATE segments SET speaker_label = ''
            WHERE speaker_label = 'Yo'
              AND session_id IN (SELECT id FROM sessions WHERE capture_mode = 'micOnly');
        ",
    )?;

    for tpl in builtin_prompt_templates() {
        tx.execute(
            "
            INSERT OR IGNORE INTO prompt_templates (
                id, name, description, system_prompt, user_prompt,
                preferred_profile_id, is_builtin, sort_order, created_at, updated_at
            )
            VALUES (?1, ?2, ?3, ?4, ?5, NULL, 1, ?6, ?7, ?8)
            ",
            params![
                tpl.id,
                tpl.name,
                tpl.description,
                tpl.system_prompt,
                tpl.user_prompt,
                tpl.sort_order,
                now,
                now,
            ],
        )?;
    }

    record_migration(&tx, 5, MIGRATION_5_NAME)?;
    tx.commit()?;
    Ok(())
}

/// v0.4: full-text search over generated documents, and the reworded quick summary
/// (built-in templates are refreshed so the new wording and order apply).
fn apply_migration_6(conn: &mut Connection) -> Result<(), AppError> {
    if is_migration_applied(conn, 6)? {
        return Ok(());
    }
    let now = Utc::now().to_rfc3339();
    let tx = conn.transaction()?;
    tx.execute_batch(
        "
        CREATE VIRTUAL TABLE IF NOT EXISTS ai_outputs_fts USING fts5(
            title,
            content,
            content='session_ai_outputs',
            content_rowid='rowid',
            tokenize='unicode61 remove_diacritics 2'
        );
        CREATE TRIGGER IF NOT EXISTS ai_outputs_ai AFTER INSERT ON session_ai_outputs BEGIN
            INSERT INTO ai_outputs_fts(rowid, title, content) VALUES (new.rowid, new.title, new.content);
        END;
        CREATE TRIGGER IF NOT EXISTS ai_outputs_ad AFTER DELETE ON session_ai_outputs BEGIN
            INSERT INTO ai_outputs_fts(ai_outputs_fts, rowid, title, content)
            VALUES ('delete', old.rowid, old.title, old.content);
        END;
        CREATE TRIGGER IF NOT EXISTS ai_outputs_au AFTER UPDATE ON session_ai_outputs BEGIN
            INSERT INTO ai_outputs_fts(ai_outputs_fts, rowid, title, content)
            VALUES ('delete', old.rowid, old.title, old.content);
            INSERT INTO ai_outputs_fts(rowid, title, content) VALUES (new.rowid, new.title, new.content);
        END;
        INSERT INTO ai_outputs_fts(ai_outputs_fts) VALUES ('rebuild');
        ",
    )?;
    for tpl in builtin_prompt_templates() {
        tx.execute(
            "
            INSERT INTO prompt_templates (
                id, name, description, system_prompt, user_prompt,
                preferred_profile_id, is_builtin, sort_order, created_at, updated_at
            )
            VALUES (?1, ?2, ?3, ?4, ?5, NULL, 1, ?6, ?7, ?8)
            ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                description = excluded.description,
                system_prompt = excluded.system_prompt,
                user_prompt = excluded.user_prompt,
                sort_order = excluded.sort_order,
                updated_at = excluded.updated_at
            WHERE prompt_templates.is_builtin = 1
            ",
            params![tpl.id, tpl.name, tpl.description, tpl.system_prompt, tpl.user_prompt, tpl.sort_order, now, now],
        )?;
    }
    record_migration(&tx, 6, MIGRATION_6_NAME)?;
    tx.commit()?;
    Ok(())
}

/// v0.7: several library conversations, each with its own set of documents, and
/// local embeddings as the default for library search.
fn apply_migration_8(conn: &mut Connection) -> Result<(), AppError> {
    if is_migration_applied(conn, 8)? {
        return Ok(());
    }
    let now = Utc::now().to_rfc3339();
    let tx = conn.transaction()?;
    tx.execute_batch(
        "
        -- A conversation with the library, scoped to a folder, a tag or dates.
        CREATE TABLE IF NOT EXISTS library_conversations (
            id TEXT PRIMARY KEY,
            title TEXT NOT NULL,
            filters_json TEXT NOT NULL DEFAULT '{}',
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        ALTER TABLE global_chat_messages ADD COLUMN conversation_id TEXT
            REFERENCES library_conversations(id) ON DELETE CASCADE;
        CREATE INDEX IF NOT EXISTS idx_global_chat_conversation
            ON global_chat_messages(conversation_id, created_at);
        ",
    )?;
    // The existing single chat becomes the first conversation, so nothing is lost.
    let has_messages: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM global_chat_messages)", [], |r| r.get(0))?;
    if has_messages {
        let id = uuid::Uuid::new_v4().to_string();
        tx.execute(
            "INSERT INTO library_conversations (id, title, filters_json, created_at, updated_at) VALUES (?1, 'Consultas anteriores', '{}', ?2, ?2)",
            params![id, now],
        )?;
        tx.execute("UPDATE global_chat_messages SET conversation_id = ?1 WHERE conversation_id IS NULL", params![id])?;
    }
    // Library search used to default to Ollama, which most people do not have running.
    // Untouched defaults switch to the small built-in local model (downloaded on first
    // use). A setting the user changed is left alone, and so is a library that was
    // already indexed with the old model: its vectors have another dimension, and
    // switching would make every library question fail until a full reindex.
    tx.execute(
        "UPDATE embedding_settings
            SET provider_kind = 'localOnnx', base_url = '', model = 'multilingual-e5-small', updated_at = ?1
          WHERE id = 1 AND provider_kind = 'ollama' AND base_url = 'http://localhost:11434' AND model = 'nomic-embed-text'
            AND NOT EXISTS (SELECT 1 FROM chunks)",
        params![now],
    )?;
    record_migration(&tx, 8, MIGRATION_8_NAME)?;
    tx.commit()?;
    Ok(())
}

/// v0.10.2: marks for transcripts changed by hand. `edited_at` is set the first time the
/// main transcript is edited; `removed_lines` counts the lines the user deleted.
fn apply_migration_11(conn: &mut Connection) -> Result<(), AppError> {
    if is_migration_applied(conn, 11)? {
        return Ok(());
    }
    let tx = conn.transaction()?;
    tx.execute_batch(
        "
        ALTER TABLE sessions ADD COLUMN edited_at TEXT;
        ALTER TABLE sessions ADD COLUMN removed_lines INTEGER NOT NULL DEFAULT 0;
        -- Sessions whose text was already edited by hand before this version.
        UPDATE sessions SET edited_at = updated_at
         WHERE EXISTS (SELECT 1 FROM segments g WHERE g.session_id = sessions.id AND g.is_edited = 1);
        ",
    )?;
    record_migration(&tx, 11, MIGRATION_11_NAME)?;
    tx.commit()?;
    Ok(())
}

/// v0.10: the activity queue and its history. A queued task is only its parameters
/// (JSON), so it survives closing the app and can be resumed on the next start.
fn apply_migration_10(conn: &mut Connection) -> Result<(), AppError> {
    if is_migration_applied(conn, 10)? {
        return Ok(());
    }
    let tx = conn.transaction()?;
    tx.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS activity_tasks (
            id TEXT PRIMARY KEY,
            -- import | retranscribe | gaps
            kind TEXT NOT NULL,
            label TEXT NOT NULL,
            session_id TEXT,
            params_json TEXT NOT NULL,
            -- queued | running | done | failed | cancelled
            status TEXT NOT NULL,
            position INTEGER NOT NULL DEFAULT 0,
            message TEXT NOT NULL DEFAULT '',
            result_session_id TEXT,
            created_at TEXT NOT NULL,
            started_at TEXT,
            finished_at TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_activity_status ON activity_tasks(status, position);
        ",
    )?;
    record_migration(&tx, 10, MIGRATION_10_NAME)?;
    tx.commit()?;
    Ok(())
}

/// v0.9: transcripts that support the main one (from Teams, another model…). They are
/// searchable and the AI can use them; the main transcript stays in `segments`.
fn apply_migration_9(conn: &mut Connection) -> Result<(), AppError> {
    if is_migration_applied(conn, 9)? {
        return Ok(());
    }
    let tx = conn.transaction()?;
    tx.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS session_transcripts (
            id TEXT PRIMARY KEY,
            session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
            title TEXT NOT NULL,
            -- teams | zoom | vtt | srt | docx | md | txt | pasted | previous (an earlier main transcript)
            source TEXT NOT NULL,
            file_name TEXT,
            lines_json TEXT NOT NULL,
            -- Plain text, for search.
            content TEXT NOT NULL,
            word_count INTEGER NOT NULL DEFAULT 0,
            has_times INTEGER NOT NULL DEFAULT 0,
            speakers TEXT NOT NULL DEFAULT '',
            -- Given to the AI along with the main transcript.
            use_in_ai INTEGER NOT NULL DEFAULT 1,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_session_transcripts_session ON session_transcripts(session_id, created_at);

        CREATE VIRTUAL TABLE IF NOT EXISTS session_transcripts_fts USING fts5(
            title,
            content,
            content='session_transcripts',
            content_rowid='rowid',
            tokenize='unicode61 remove_diacritics 2'
        );
        CREATE TRIGGER IF NOT EXISTS session_transcripts_ai AFTER INSERT ON session_transcripts BEGIN
            INSERT INTO session_transcripts_fts(rowid, title, content) VALUES (new.rowid, new.title, new.content);
        END;
        CREATE TRIGGER IF NOT EXISTS session_transcripts_ad AFTER DELETE ON session_transcripts BEGIN
            INSERT INTO session_transcripts_fts(session_transcripts_fts, rowid, title, content)
            VALUES ('delete', old.rowid, old.title, old.content);
        END;
        CREATE TRIGGER IF NOT EXISTS session_transcripts_au AFTER UPDATE ON session_transcripts BEGIN
            INSERT INTO session_transcripts_fts(session_transcripts_fts, rowid, title, content)
            VALUES ('delete', old.rowid, old.title, old.content);
            INSERT INTO session_transcripts_fts(rowid, title, content) VALUES (new.rowid, new.title, new.content);
        END;
        ",
    )?;
    record_migration(&tx, 9, MIGRATION_9_NAME)?;
    tx.commit()?;
    Ok(())
}

/// v0.5: configurable audio format, acceleration preference and the gaps left when
/// the live transcription is stopped while the recording continues.
fn apply_migration_7(conn: &mut Connection) -> Result<(), AppError> {
    if is_migration_applied(conn, 7)? {
        return Ok(());
    }
    let tx = conn.transaction()?;
    tx.execute_batch(
        "
        ALTER TABLE app_settings ADD COLUMN audio_format TEXT NOT NULL DEFAULT 'opus';
        ALTER TABLE app_settings ADD COLUMN audio_bitrate_kbps INTEGER NOT NULL DEFAULT 24;
        ALTER TABLE app_settings ADD COLUMN acceleration TEXT NOT NULL DEFAULT 'auto';

        -- Time ranges of a session whose audio has no transcript (live transcription was
        -- stopped, or the model could not keep up). They can be transcribed later.
        CREATE TABLE IF NOT EXISTS transcription_gaps (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
            start_ms INTEGER NOT NULL,
            end_ms INTEGER NOT NULL,
            created_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_gaps_session ON transcription_gaps(session_id, start_ms);
        ",
    )?;
    record_migration(&tx, 7, MIGRATION_7_NAME)?;
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    /// Upgrades a COPY of a real database (set `MIGRATE_DB_COPY` to its path) and checks
    /// nothing is lost. Run manually: `cargo test --lib upgrade_real_db -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs MIGRATE_DB_COPY"]
    fn upgrade_real_db_copy() {
        let Ok(path) = std::env::var("MIGRATE_DB_COPY") else { return };
        let count = |c: &rusqlite::Connection, sql: &str| -> i64 { c.query_row(sql, [], |r| r.get(0)).unwrap_or(-1) };
        let before = rusqlite::Connection::open(&path).expect("open");
        let sessions = count(&before, "SELECT COUNT(*) FROM sessions");
        let segments = count(&before, "SELECT COUNT(*) FROM segments");
        let chat = count(&before, "SELECT COUNT(*) FROM global_chat_messages");
        let docs = count(&before, "SELECT COUNT(*) FROM session_ai_outputs");
        drop(before);
        let db = crate::db::Database::open(std::path::Path::new(&path)).expect("migrate");
        drop(db);
        let after = rusqlite::Connection::open(&path).expect("reopen");
        assert_eq!(count(&after, "SELECT MAX(version) FROM schema_migrations"), super::LATEST_SCHEMA_VERSION);
        assert_eq!(count(&after, "SELECT COUNT(*) FROM sessions"), sessions);
        assert_eq!(count(&after, "SELECT COUNT(*) FROM segments"), segments);
        assert_eq!(count(&after, "SELECT COUNT(*) FROM session_ai_outputs"), docs);
        assert_eq!(count(&after, "SELECT COUNT(*) FROM global_chat_messages"), chat);
        assert_eq!(count(&after, "SELECT COUNT(*) FROM global_chat_messages WHERE conversation_id IS NULL"), 0, "old chat must be attached to a conversation");
        let kind: String = after.query_row("SELECT provider_kind FROM embedding_settings WHERE id = 1", [], |r| r.get(0)).expect("kind");
        let chunks = count(&after, "SELECT COUNT(*) FROM chunks");
        assert!(chunks == 0 || kind == "ollama", "an indexed library must keep its embedding engine");
        let integrity: String = after.query_row("PRAGMA integrity_check", [], |r| r.get(0)).expect("integrity");
        println!("sesiones {sessions}, segmentos {segments}, documentos {docs}, chat {chat}; embeddings = {kind}; integridad = {integrity}");
        assert_eq!(integrity, "ok");
    }
}

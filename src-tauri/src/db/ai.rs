use chrono::Utc;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::ai::prompts::builtin_prompt_templates;
use crate::db::Database;
use crate::error::AppError;
use crate::security::keyring as secret_store;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiProfileRecord {
    pub id: String,
    pub name: String,
    pub provider_kind: String,
    pub base_url: String,
    pub model: String,
    pub temperature: f32,
    pub max_tokens: u32,
    pub context_window: u32,
    pub timeout_secs: u64,
    pub is_default: bool,
    pub has_api_key: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveAiProfileInput {
    pub id: Option<String>,
    pub name: String,
    pub provider_kind: String,
    pub base_url: String,
    pub model: String,
    pub temperature: f32,
    pub max_tokens: u32,
    pub context_window: u32,
    pub timeout_secs: u64,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptTemplateRecord {
    pub id: String,
    pub name: String,
    pub description: String,
    pub system_prompt: String,
    pub user_prompt: String,
    pub preferred_profile_id: Option<String>,
    pub is_builtin: bool,
    pub sort_order: i64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavePromptTemplateInput {
    pub id: Option<String>,
    pub name: String,
    pub description: String,
    pub system_prompt: String,
    pub user_prompt: String,
    pub preferred_profile_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionAiOutputRecord {
    pub id: String,
    pub session_id: String,
    pub template_id: Option<String>,
    pub title: String,
    pub profile_id: Option<String>,
    pub model_used: String,
    pub content: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionChatMessageRecord {
    pub id: String,
    pub session_id: String,
    pub role: String,
    pub content: String,
    pub profile_id: Option<String>,
    pub model_used: Option<String>,
    pub created_at: String,
}

fn map_ai_profile_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<AiProfileRecord> {
    let id: String = row.get(0)?;
    let max_tokens: i64 = row.get(6)?;
    let context_window: i64 = row.get(7)?;
    let timeout_secs: i64 = row.get(8)?;
    let is_default: i64 = row.get(9)?;
    let has_api_key = secret_store::has_api_key(&id);

    Ok(AiProfileRecord {
        id,
        name: row.get(1)?,
        provider_kind: row.get(2)?,
        base_url: row.get(3)?,
        model: row.get(4)?,
        temperature: row.get(5)?,
        max_tokens: u32::try_from(max_tokens.max(1)).unwrap_or(2048),
        context_window: u32::try_from(context_window.max(512)).unwrap_or(32768),
        timeout_secs: u64::try_from(timeout_secs.max(5)).unwrap_or(120),
        is_default: is_default != 0,
        has_api_key,
        created_at: row.get(10)?,
        updated_at: row.get(11)?,
    })
}

fn map_template_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<PromptTemplateRecord> {
    let is_builtin: i64 = row.get(6)?;
    Ok(PromptTemplateRecord {
        id: row.get(0)?,
        name: row.get(1)?,
        description: row.get(2)?,
        system_prompt: row.get(3)?,
        user_prompt: row.get(4)?,
        preferred_profile_id: row.get(5)?,
        is_builtin: is_builtin != 0,
        sort_order: row.get(7)?,
        created_at: row.get(8)?,
        updated_at: row.get(9)?,
    })
}

impl Database {
    /// Title and Markdown of a generated document (for export).
    pub fn get_session_ai_output_content(&self, output_id: &str) -> Result<(String, String), AppError> {
        self.conn()
            .query_row(
                "SELECT title, content FROM session_ai_outputs WHERE id = ?1",
                rusqlite::params![output_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|_| AppError::Database("No se encontró el documento generado.".to_string()))
    }

    // --- AI Profiles ---

    pub fn list_ai_profiles(&self) -> Result<Vec<AiProfileRecord>, AppError> {
        let mut stmt = self.conn().prepare(
            "
            SELECT id, name, provider_kind, base_url, model, temperature, max_tokens,
                   context_window, timeout_secs, is_default, created_at, updated_at
            FROM ai_profiles
            ORDER BY is_default DESC, name COLLATE NOCASE ASC
            ",
        )?;

        let rows = stmt.query_map([], map_ai_profile_row)?;
        let mut items = Vec::new();
        for row in rows {
            items.push(row?);
        }
        Ok(items)
    }

    pub fn get_ai_profile(&self, profile_id: &str) -> Result<AiProfileRecord, AppError> {
        self.conn()
            .query_row(
                "
                SELECT id, name, provider_kind, base_url, model, temperature, max_tokens,
                       context_window, timeout_secs, is_default, created_at, updated_at
                FROM ai_profiles
                WHERE id = ?1
                ",
                params![profile_id],
                map_ai_profile_row,
            )
            .optional()?
            .ok_or_else(|| {
                AppError::Database(format!("No se encontró el perfil de IA {profile_id}."))
            })
    }

    pub fn get_default_ai_profile(&self) -> Result<Option<AiProfileRecord>, AppError> {
        self.conn()
            .query_row(
                "
                SELECT id, name, provider_kind, base_url, model, temperature, max_tokens,
                       context_window, timeout_secs, is_default, created_at, updated_at
                FROM ai_profiles
                ORDER BY is_default DESC, created_at ASC
                LIMIT 1
                ",
                [],
                map_ai_profile_row,
            )
            .optional()
            .map_err(AppError::from)
    }

    pub fn save_ai_profile(&mut self, input: &SaveAiProfileInput) -> Result<AiProfileRecord, AppError> {
        let name = input.name.trim();
        if name.is_empty() {
            return Err(AppError::Database(
                "El nombre del perfil de IA no puede estar vacío.".to_string(),
            ));
        }

        let base_url = input.base_url.trim().trim_end_matches('/');
        if base_url.is_empty() {
            return Err(AppError::Database(
                "La URL base del proveedor de IA no puede estar vacía.".to_string(),
            ));
        }

        let now = Utc::now().to_rfc3339();
        let existing_count: i64 =
            self.conn()
                .query_row("SELECT COUNT(*) FROM ai_profiles", [], |row| row.get(0))?;

        let id = input
            .id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| Uuid::new_v4().to_string());

        let exists: bool = self.conn().query_row(
            "SELECT EXISTS(SELECT 1 FROM ai_profiles WHERE id = ?1)",
            params![id],
            |row| row.get(0),
        )?;

        let make_default = input.is_default || existing_count == 0;
        let tx = self.conn_mut().transaction()?;
        if make_default {
            tx.execute("UPDATE ai_profiles SET is_default = 0", [])?;
        }

        if exists {
            tx.execute(
                "
                UPDATE ai_profiles
                SET name = ?1, provider_kind = ?2, base_url = ?3, model = ?4,
                    temperature = ?5, max_tokens = ?6, context_window = ?7,
                    timeout_secs = ?8, is_default = ?9, updated_at = ?10
                WHERE id = ?11
                ",
                params![
                    name,
                    input.provider_kind.trim(),
                    base_url,
                    input.model.trim(),
                    input.temperature.clamp(0.0, 2.0),
                    i64::from(input.max_tokens.max(64)),
                    i64::from(input.context_window.max(512)),
                    i64::try_from(input.timeout_secs.clamp(5, 600)).unwrap_or(120),
                    i32::from(make_default),
                    now,
                    id,
                ],
            )?;
        } else {
            tx.execute(
                "
                INSERT INTO ai_profiles (
                    id, name, provider_kind, base_url, model, temperature, max_tokens,
                    context_window, timeout_secs, is_default, created_at, updated_at
                )
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                ",
                params![
                    id,
                    name,
                    input.provider_kind.trim(),
                    base_url,
                    input.model.trim(),
                    input.temperature.clamp(0.0, 2.0),
                    i64::from(input.max_tokens.max(64)),
                    i64::from(input.context_window.max(512)),
                    i64::try_from(input.timeout_secs.clamp(5, 600)).unwrap_or(120),
                    i32::from(make_default),
                    now,
                    now,
                ],
            )?;
        }

        tx.commit()?;
        self.get_ai_profile(&id)
    }

    pub fn delete_ai_profile(&mut self, profile_id: &str) -> Result<(), AppError> {
        let was_default: Option<i64> = self
            .conn()
            .query_row(
                "SELECT is_default FROM ai_profiles WHERE id = ?1",
                params![profile_id],
                |row| row.get(0),
            )
            .optional()?;

        if was_default.is_none() {
            return Err(AppError::Database(
                "No se encontró el perfil de IA solicitado.".to_string(),
            ));
        }

        self.conn()
            .execute("DELETE FROM ai_profiles WHERE id = ?1", params![profile_id])?;

        if was_default == Some(1) {
            self.conn().execute(
                "
                UPDATE ai_profiles
                SET is_default = 1
                WHERE id = (SELECT id FROM ai_profiles ORDER BY created_at ASC LIMIT 1)
                ",
                [],
            )?;
        }

        let _ = secret_store::delete_api_key(profile_id);
        Ok(())
    }

    // --- Prompt Templates ---

    pub fn list_prompt_templates(&self) -> Result<Vec<PromptTemplateRecord>, AppError> {
        let mut stmt = self.conn().prepare(
            "
            SELECT id, name, description, system_prompt, user_prompt,
                   preferred_profile_id, is_builtin, sort_order, created_at, updated_at
            FROM prompt_templates
            ORDER BY sort_order ASC, name COLLATE NOCASE ASC
            ",
        )?;

        let rows = stmt.query_map([], map_template_row)?;
        let mut items = Vec::new();
        for row in rows {
            items.push(row?);
        }
        Ok(items)
    }

    pub fn get_prompt_template(&self, template_id: &str) -> Result<PromptTemplateRecord, AppError> {
        self.conn()
            .query_row(
                "
                SELECT id, name, description, system_prompt, user_prompt,
                       preferred_profile_id, is_builtin, sort_order, created_at, updated_at
                FROM prompt_templates
                WHERE id = ?1
                ",
                params![template_id],
                map_template_row,
            )
            .optional()?
            .ok_or_else(|| {
                AppError::Database(format!("No se encontró la plantilla {template_id}."))
            })
    }

    pub fn save_prompt_template(
        &self,
        input: &SavePromptTemplateInput,
    ) -> Result<PromptTemplateRecord, AppError> {
        let name = input.name.trim();
        if name.is_empty() {
            return Err(AppError::Database(
                "El nombre de la plantilla no puede estar vacío.".to_string(),
            ));
        }
        if input.user_prompt.trim().is_empty() {
            return Err(AppError::Database(
                "La instrucción principal (prompt de usuario) no puede estar vacía.".to_string(),
            ));
        }

        let now = Utc::now().to_rfc3339();
        let id = input
            .id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| Uuid::new_v4().to_string());

        let exists: bool = self.conn().query_row(
            "SELECT EXISTS(SELECT 1 FROM prompt_templates WHERE id = ?1)",
            params![id],
            |row| row.get(0),
        )?;

        if exists {
            self.conn().execute(
                "
                UPDATE prompt_templates
                SET name = ?1, description = ?2, system_prompt = ?3, user_prompt = ?4,
                    preferred_profile_id = ?5, updated_at = ?6
                WHERE id = ?7
                ",
                params![
                    name,
                    input.description.trim(),
                    input.system_prompt.trim(),
                    input.user_prompt.trim(),
                    input.preferred_profile_id,
                    now,
                    id,
                ],
            )?;
        } else {
            self.conn().execute(
                "
                INSERT INTO prompt_templates (
                    id, name, description, system_prompt, user_prompt,
                    preferred_profile_id, is_builtin, sort_order, created_at, updated_at
                )
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, 100, ?7, ?8)
                ",
                params![
                    id,
                    name,
                    input.description.trim(),
                    input.system_prompt.trim(),
                    input.user_prompt.trim(),
                    input.preferred_profile_id,
                    now,
                    now,
                ],
            )?;
        }

        self.get_prompt_template(&id)
    }

    pub fn delete_prompt_template(&self, template_id: &str) -> Result<(), AppError> {
        let is_builtin: Option<i64> = self
            .conn()
            .query_row(
                "SELECT is_builtin FROM prompt_templates WHERE id = ?1",
                params![template_id],
                |row| row.get(0),
            )
            .optional()?;

        match is_builtin {
            None => Err(AppError::Database(
                "No se encontró la plantilla solicitada.".to_string(),
            )),
            Some(1) => Err(AppError::Database(
                "Las plantillas integradas se pueden editar o restaurar, pero no eliminar."
                    .to_string(),
            )),
            Some(_) => {
                self.conn().execute(
                    "DELETE FROM prompt_templates WHERE id = ?1",
                    params![template_id],
                )?;
                Ok(())
            }
        }
    }

    pub fn reset_builtin_prompt_templates(&mut self) -> Result<Vec<PromptTemplateRecord>, AppError> {
        let now = Utc::now().to_rfc3339();
        let tx = self.conn_mut().transaction()?;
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
                    is_builtin = 1,
                    sort_order = excluded.sort_order,
                    updated_at = excluded.updated_at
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
        tx.commit()?;
        self.list_prompt_templates()
    }

    // --- Session AI Outputs ---

    pub fn list_session_ai_outputs(
        &self,
        session_id: &str,
    ) -> Result<Vec<SessionAiOutputRecord>, AppError> {
        let mut stmt = self.conn().prepare(
            "
            SELECT id, session_id, template_id, title, profile_id, model_used, content, created_at, updated_at
            FROM session_ai_outputs
            WHERE session_id = ?1
            ORDER BY created_at DESC
            ",
        )?;

        let rows = stmt.query_map(params![session_id], |row| {
            Ok(SessionAiOutputRecord {
                id: row.get(0)?,
                session_id: row.get(1)?,
                template_id: row.get(2)?,
                title: row.get(3)?,
                profile_id: row.get(4)?,
                model_used: row.get(5)?,
                content: row.get(6)?,
                created_at: row.get(7)?,
                updated_at: row.get(8)?,
            })
        })?;

        let mut items = Vec::new();
        for row in rows {
            items.push(row?);
        }
        Ok(items)
    }

    pub fn save_session_ai_output(
        &self,
        session_id: &str,
        template_id: Option<String>,
        title: &str,
        profile_id: Option<String>,
        model_used: &str,
        content: &str,
    ) -> Result<SessionAiOutputRecord, AppError> {
        let id = Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();
        self.conn().execute(
            "
            INSERT INTO session_ai_outputs (
                id, session_id, template_id, title, profile_id, model_used, content, created_at, updated_at
            )
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
            ",
            params![
                id,
                session_id,
                template_id,
                title.trim(),
                profile_id,
                model_used,
                content,
                now,
                now,
            ],
        )?;

        Ok(SessionAiOutputRecord {
            id,
            session_id: session_id.to_string(),
            template_id,
            title: title.trim().to_string(),
            profile_id,
            model_used: model_used.to_string(),
            content: content.to_string(),
            created_at: now.clone(),
            updated_at: now,
        })
    }

    pub fn delete_session_ai_output(&self, output_id: &str) -> Result<(), AppError> {
        let deleted = self.conn().execute(
            "DELETE FROM session_ai_outputs WHERE id = ?1",
            params![output_id],
        )?;
        if deleted == 0 {
            return Err(AppError::Database(
                "No se encontró el documento generado solicitado.".to_string(),
            ));
        }
        Ok(())
    }

    // --- Session Chat History ---

    pub fn list_session_chat_messages(
        &self,
        session_id: &str,
    ) -> Result<Vec<SessionChatMessageRecord>, AppError> {
        let mut stmt = self.conn().prepare(
            "
            SELECT id, session_id, role, content, profile_id, model_used, created_at
            FROM session_chat_messages
            WHERE session_id = ?1
            ORDER BY created_at ASC, rowid ASC
            ",
        )?;

        let rows = stmt.query_map(params![session_id], |row| {
            Ok(SessionChatMessageRecord {
                id: row.get(0)?,
                session_id: row.get(1)?,
                role: row.get(2)?,
                content: row.get(3)?,
                profile_id: row.get(4)?,
                model_used: row.get(5)?,
                created_at: row.get(6)?,
            })
        })?;

        let mut items = Vec::new();
        for row in rows {
            items.push(row?);
        }
        Ok(items)
    }

    pub fn insert_session_chat_message(
        &self,
        session_id: &str,
        role: &str,
        content: &str,
        profile_id: Option<String>,
        model_used: Option<String>,
    ) -> Result<SessionChatMessageRecord, AppError> {
        let id = Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();
        self.conn().execute(
            "
            INSERT INTO session_chat_messages (
                id, session_id, role, content, profile_id, model_used, created_at
            )
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
            ",
            params![id, session_id, role, content, profile_id, model_used, now],
        )?;

        Ok(SessionChatMessageRecord {
            id,
            session_id: session_id.to_string(),
            role: role.to_string(),
            content: content.to_string(),
            profile_id,
            model_used,
            created_at: now,
        })
    }

    pub fn clear_session_chat_messages(&self, session_id: &str) -> Result<(), AppError> {
        self.conn().execute(
            "DELETE FROM session_chat_messages WHERE session_id = ?1",
            params![session_id],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::sessions::CreateSessionInput;

    #[test]
    fn migration_v2_seeds_default_profile_templates_and_keeps_keys_out_of_sqlite() {
        let mut db = Database::open_in_memory().expect("open memory db");

        let mut stmt = db
            .conn()
            .prepare("PRAGMA table_info(ai_profiles)")
            .expect("table_info");
        let cols: Vec<String> = stmt
            .query_map([], |row| row.get::<_, String>(1))
            .expect("cols")
            .collect::<Result<Vec<_>, _>>()
            .expect("collect cols");
        assert!(!cols.iter().any(|c| c.contains("api_key")));
        drop(stmt);

        let profiles = db.list_ai_profiles().expect("list profiles");
        assert_eq!(profiles.len(), 1);
        assert_eq!(profiles[0].provider_kind, "ollama");
        assert!(profiles[0].is_default);

        let templates = db.list_prompt_templates().expect("list templates");
        assert_eq!(templates.len(), 6);
        assert!(templates.iter().any(|t| t.id == "tpl-acta"));
        assert!(templates.iter().any(|t| t.id == "tpl-informal"));

        // Creating a new default profile clears default flag from previous profile.
        let openai = db
            .save_ai_profile(&SaveAiProfileInput {
                id: None,
                name: "OpenAI Test".to_string(),
                provider_kind: "openai".to_string(),
                base_url: "https://api.openai.com/v1".to_string(),
                model: "gpt-4o-mini".to_string(),
                temperature: 0.2,
                max_tokens: 1024,
                context_window: 128_000,
                timeout_secs: 90,
                is_default: true,
            })
            .expect("save new default");
        assert!(openai.is_default);
        let after = db.list_ai_profiles().expect("list after");
        assert_eq!(after.iter().filter(|p| p.is_default).count(), 1);

        // Builtin cannot be deleted, only edited and reset; custom can be created and deleted.
        assert!(db.delete_prompt_template("tpl-acta").is_err());
        let custom = db
            .save_prompt_template(&SavePromptTemplateInput {
                id: None,
                name: "Resumen personalizado".to_string(),
                description: "Prueba".to_string(),
                system_prompt: "Sistema".to_string(),
                user_prompt: "Analiza {{transcript}}".to_string(),
                preferred_profile_id: Some(openai.id.clone()),
            })
            .expect("create custom template");
        db.save_prompt_template(&SavePromptTemplateInput {
            id: Some("tpl-acta".to_string()),
            name: "Acta modificada".to_string(),
            description: "Editada".to_string(),
            system_prompt: "Sys".to_string(),
            user_prompt: "Usr {{transcript}}".to_string(),
            preferred_profile_id: None,
        })
        .expect("edit builtin template");
        let restored = db
            .reset_builtin_prompt_templates()
            .expect("reset builtins");
        assert_eq!(restored.len(), 7);
        assert_eq!(
            db.get_prompt_template("tpl-acta").expect("acta").name,
            "Acta de reunión ejecutiva"
        );
        db.delete_prompt_template(&custom.id)
            .expect("delete custom template");

        // Session outputs & chat messages cascade cleanly.
        let session = db
            .create_session(&CreateSessionInput {
                title: "Sesión IA".to_string(),
                capture_mode: "dual".to_string(),
                source_app: None,
                stt_model: "whisper-tiny".to_string(),
                stt_engine: "whisper.cpp".to_string(),
                language: "es".to_string(),
                audio_path: None,
                folder_id: None,
            })
            .expect("create session");
        let out = db
            .save_session_ai_output(
                &session.id,
                Some("tpl-acta".to_string()),
                "Acta de reunión ejecutiva",
                Some(openai.id.clone()),
                "gpt-4o-mini",
                "# Acta\nContenido",
            )
            .expect("save output");
        assert_eq!(db.list_session_ai_outputs(&session.id).expect("outputs").len(), 1);
        db.delete_session_ai_output(&out.id).expect("delete output");

        db.insert_session_chat_message(&session.id, "user", "¿Qué decidimos?", Some(openai.id), Some("gpt-4o-mini".to_string()))
            .expect("insert user msg");
        db.insert_session_chat_message(&session.id, "assistant", "Aprobamos la arquitectura [00:00:05].", None, None)
            .expect("insert assistant msg");
        assert_eq!(db.list_session_chat_messages(&session.id).expect("chat").len(), 2);
        db.clear_session_chat_messages(&session.id).expect("clear chat");
        assert!(db.list_session_chat_messages(&session.id).expect("chat empty").is_empty());
    }
}

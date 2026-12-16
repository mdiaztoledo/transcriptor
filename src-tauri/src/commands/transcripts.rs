//! Sessions without audio, transcripts from other tools, and the reviewed merge of a
//! supporting transcript into the main one.

use std::path::PathBuf;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};

use crate::ai::{provider_for_kind, ChatMessage, ChatRequest, ChatRole, ProviderKind};
use crate::commands::ai::resolve_runtime_profile;
use crate::commands::system::AppState;
use crate::db::sessions::{CreateSessionInput, SessionSummaryRecord};
use crate::db::transcripts::{NewTranscript, SessionTranscriptDetail, SessionTranscriptRecord};
use crate::db::Database;
use crate::error::AppError;
use crate::transcripts::compare::{self, Comparison, Decision};
use crate::transcripts::parse::{self, ParsedTranscript};

fn lock(state: &AppState) -> Result<std::sync::MutexGuard<'_, Database>, AppError> {
    state.db.lock().map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))
}

/// Read and understood, before anything is stored: shown to the user to confirm.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptPreview {
    pub file_name: Option<String>,
    pub source: String,
    pub parsed: ParsedTranscript,
    /// The first lines, for a glance.
    pub sample: Vec<parse::ParsedLine>,
    pub duration_ms: Option<u64>,
    pub warnings: Vec<String>,
}

fn source_for(format: &str, text: &str) -> String {
    let lower = text.to_lowercase();
    if format == "vtt" && (text.contains("<v ") && lower.contains("webvtt")) {
        // Teams and Zoom both write voice tags; Teams cue ids look like "uuid/12-0".
        if regex::Regex::new(r"(?m)^[0-9a-f-]{8,}/\d+-\d+$").is_ok_and(|r| r.is_match(text)) {
            return "teams".to_string();
        }
    }
    format.to_string()
}

fn preview_of(parsed: ParsedTranscript, file_name: Option<String>, source: String) -> TranscriptPreview {
    let mut warnings = Vec::new();
    if parsed.lines.is_empty() {
        warnings.push("No se ha encontrado texto en el archivo.".to_string());
    }
    if !parsed.has_times && !parsed.lines.is_empty() {
        warnings.push(
            "No trae tiempos: se ordena tal cual y los tiempos se estiman. Sirve para buscar, para la IA y para comparar; no para saltar al audio."
                .to_string(),
        );
    }
    if parsed.speakers.is_empty() && !parsed.lines.is_empty() {
        warnings.push("No se han reconocido nombres de hablantes.".to_string());
    }
    let duration_ms = parsed.lines.iter().filter_map(|l| l.end_ms.or(l.start_ms)).max();
    TranscriptPreview { file_name, source, sample: parsed.lines.iter().take(6).cloned().collect(), parsed, duration_ms, warnings }
}

/// Reads a transcript file (VTT, SRT, TXT, MD, DOCX) without storing it.
#[tauri::command]
pub async fn preview_transcript_file(path: String) -> Result<TranscriptPreview, AppError> {
    tokio::task::spawn_blocking(move || {
        let p = PathBuf::from(path.trim());
        let parsed = parse::parse_file(&p)?;
        let raw = std::fs::read(&p).map(|b| parse::decode_text(&b)).unwrap_or_default();
        let source = source_for(&parsed.format, &raw);
        Ok(preview_of(parsed, p.file_name().map(|n| n.to_string_lossy().into_owned()), source))
    })
    .await
    .map_err(|e| AppError::Internal(format!("No se pudo leer la transcripción ({e}).")))?
}

/// Reads pasted text (from Teams, an email…) without storing it.
#[tauri::command]
pub fn preview_transcript_text(text: String) -> TranscriptPreview {
    let parsed = parse::parse_text(&text, "pasted");
    let source = if text.contains("-->") { "vtt".to_string() } else { "pasted".to_string() };
    preview_of(parsed, None, source)
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptInput {
    /// A file, or…
    #[serde(default)]
    pub path: Option<String>,
    /// …pasted text.
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
}

fn read_input(input: &TranscriptInput) -> Result<(ParsedTranscript, Option<String>, String), AppError> {
    if let Some(path) = input.path.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        let p = PathBuf::from(path);
        let parsed = parse::parse_file(&p)?;
        let raw = std::fs::read(&p).map(|b| parse::decode_text(&b)).unwrap_or_default();
        let source = source_for(&parsed.format, &raw);
        return Ok((parsed, p.file_name().map(|n| n.to_string_lossy().into_owned()), source));
    }
    let text = input.text.as_deref().unwrap_or("");
    if text.trim().is_empty() {
        return Err(AppError::Audio("Pega el texto de la transcripción o elige un archivo.".to_string()));
    }
    let parsed = parse::parse_text(text, "pasted");
    Ok((parsed, None, "pasted".to_string()))
}

fn default_title(source: &str, file_name: Option<&str>) -> String {
    match source {
        "teams" => "Transcripción de Teams".to_string(),
        "pasted" => "Texto pegado".to_string(),
        _ => file_name.map(|f| format!("Transcripción · {f}")).unwrap_or_else(|| "Transcripción importada".to_string()),
    }
}

/// Adds a transcript to a session. When the session has no text yet it becomes the
/// main one; otherwise it is kept as a supporting transcript (`as_main` forces it to
/// be the main one, keeping the old text as a supporting version).
#[tauri::command]
pub async fn add_session_transcript(
    state: State<'_, AppState>,
    session_id: String,
    input: TranscriptInput,
    as_main: Option<bool>,
) -> Result<Option<SessionTranscriptRecord>, AppError> {
    if state.live_pipeline.is_busy(&session_id) {
        return Err(AppError::Stt("Esta sesión se está grabando. Espera a que termine.".to_string()));
    }
    let db_arc = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || {
        let (parsed, file_name, source) = read_input(&input)?;
        if parsed.lines.is_empty() {
            return Err(AppError::Audio("No se ha encontrado texto que importar.".to_string()));
        }
        let title = input
            .title
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| default_title(&source, file_name.as_deref()));
        let mut db = db_arc.lock().map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
        let has_text = !db.list_segments(&session_id)?.is_empty();
        let rec = db.insert_session_transcript(&NewTranscript {
            session_id: &session_id,
            title: &title,
            source: &source,
            file_name: file_name.as_deref(),
            lines: &parsed.lines,
            has_times: parsed.has_times,
        })?;
        if !has_text || as_main.unwrap_or(false) {
            db.promote_session_transcript(&rec.id)?;
            return Ok(None);
        }
        Ok(Some(rec))
    })
    .await
    .map_err(|e| AppError::Internal(format!("No se pudo importar la transcripción ({e}).")))?
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManualSessionInput {
    pub title: String,
    /// When the meeting was (RFC 3339); now if missing.
    #[serde(default)]
    pub started_at: Option<String>,
    #[serde(default)]
    pub duration_ms: Option<u64>,
    #[serde(default)]
    pub folder_id: Option<String>,
    #[serde(default)]
    pub tag_ids: Vec<String>,
    #[serde(default)]
    pub language: Option<String>,
    /// Transcript to start with (optional: the session may stay empty for now).
    #[serde(default)]
    pub transcript: Option<TranscriptInput>,
}

/// Creates a session by hand: a meeting that was not recorded here. It can start
/// empty, with a transcript (Teams…), and get an audio later.
#[tauri::command]
pub async fn create_manual_session(state: State<'_, AppState>, input: ManualSessionInput) -> Result<SessionSummaryRecord, AppError> {
    let db_arc = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || {
        let parsed = match &input.transcript {
            Some(t) if t.path.as_deref().is_some_and(|p| !p.trim().is_empty()) || t.text.as_deref().is_some_and(|x| !x.trim().is_empty()) => {
                Some(read_input(t)?)
            }
            _ => None,
        };
        let started = match input.started_at.as_deref() {
            Some(s) => Some(
                DateTime::parse_from_rfc3339(s)
                    .map_err(|_| AppError::Internal("La fecha de la reunión no es válida.".to_string()))?
                    .with_timezone(&Utc)
                    .to_rfc3339(),
            ),
            None => None,
        };
        let mut db = db_arc.lock().map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
        let session = db.create_session(&CreateSessionInput {
            title: input.title.clone(),
            capture_mode: "manual".to_string(),
            source_app: None,
            stt_model: String::new(),
            stt_engine: String::new(),
            language: input.language.clone().unwrap_or_else(|| "es".to_string()),
            audio_path: None,
            folder_id: input.folder_id.clone().filter(|f| !f.is_empty()),
        })?;
        if let Some(at) = started {
            db.conn().execute("UPDATE sessions SET started_at = ?1 WHERE id = ?2", params![at, session.id])?;
        }
        if let Some((parsed, file_name, source)) = parsed {
            if !parsed.lines.is_empty() {
                let title = input
                    .transcript
                    .as_ref()
                    .and_then(|t| t.title.as_deref())
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .map(ToString::to_string)
                    .unwrap_or_else(|| default_title(&source, file_name.as_deref()));
                let rec = db.insert_session_transcript(&NewTranscript {
                    session_id: &session.id,
                    title: &title,
                    source: &source,
                    file_name: file_name.as_deref(),
                    lines: &parsed.lines,
                    has_times: parsed.has_times,
                })?;
                db.promote_session_transcript(&rec.id)?;
            }
        }
        let duration = input.duration_ms.unwrap_or(0);
        db.finalize_session_now(&session.id, Some(duration), None)?;
        if !input.tag_ids.is_empty() {
            db.set_tags_on_sessions(std::slice::from_ref(&session.id), &input.tag_ids, &[])?;
        }
        db.get_session_summary(&session.id)
    })
    .await
    .map_err(|e| AppError::Internal(format!("No se pudo crear la sesión ({e}).")))?
}

#[tauri::command]
pub fn list_session_transcripts(state: State<'_, AppState>, session_id: String) -> Result<Vec<SessionTranscriptRecord>, AppError> {
    lock(&state)?.list_session_transcripts(&session_id)
}

#[tauri::command]
pub fn get_session_transcript(state: State<'_, AppState>, transcript_id: String) -> Result<SessionTranscriptDetail, AppError> {
    lock(&state)?.get_session_transcript(&transcript_id)
}

#[tauri::command]
pub fn update_session_transcript(
    state: State<'_, AppState>,
    transcript_id: String,
    title: Option<String>,
    use_in_ai: Option<bool>,
) -> Result<(), AppError> {
    lock(&state)?.update_session_transcript(&transcript_id, title.as_deref(), use_in_ai)
}

#[tauri::command]
pub fn delete_session_transcript(state: State<'_, AppState>, transcript_id: String) -> Result<(), AppError> {
    lock(&state)?.delete_session_transcript(&transcript_id)
}

/// Swaps: the supporting transcript becomes the main one; the main one is kept.
#[tauri::command]
pub fn promote_session_transcript(state: State<'_, AppState>, transcript_id: String) -> Result<usize, AppError> {
    let session_id = lock(&state)?.get_session_transcript(&transcript_id)?.record.session_id;
    if state.live_pipeline.is_busy(&session_id) {
        return Err(AppError::Stt("Esta sesión se está grabando. Espera a que termine.".to_string()));
    }
    lock(&state)?.promote_session_transcript(&transcript_id)
}

/// Word-by-word comparison of the main transcript and a supporting one.
#[tauri::command]
pub async fn compare_session_transcript(state: State<'_, AppState>, transcript_id: String) -> Result<Comparison, AppError> {
    let db_arc = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || {
        let (segments, support) = {
            let db = db_arc.lock().map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
            let support = db.get_session_transcript(&transcript_id)?;
            (db.list_segments(&support.record.session_id)?, support)
        };
        if segments.is_empty() {
            return Err(AppError::Audio("La sesión no tiene transcripción principal con la que comparar.".to_string()));
        }
        compare::compare(&transcript_id, &segments, &support.lines, &support.record.updated_at)
    })
    .await
    .map_err(|e| AppError::Internal(format!("No se pudo comparar ({e}).")))?
}

/// The AI's opinion on one difference.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AiVerdict {
    pub id: usize,
    /// "primary" | "support" | "custom"
    pub choice: String,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiReview {
    pub verdicts: Vec<AiVerdict>,
    /// A few lines on what changes and why, for the user.
    pub summary: String,
    pub model: String,
    pub reviewed: usize,
}

const REVIEW_BATCH: usize = 25;

const REVIEW_SYSTEM: &str = "Eres un corrector experto de transcripciones de reuniones en español. \
Recibes diferencias entre dos transcripciones de la misma reunión: A (la principal, de un modelo de voz) \
y B (de apoyo, normalmente de Microsoft Teams). Para cada diferencia decide qué versión es correcta \
mirando el contexto: nombres propios, términos técnicos, siglas, concordancia y sentido. \
Si ninguna es correcta del todo, propón el texto exacto (\"custom\"). No reescribas ni mejores el estilo: \
solo corrige lo que una de las dos transcribió mal. Ante la duda, quédate con A. \
Responde solo con JSON, sin texto alrededor.";

fn review_prompt(items: &[&compare::Difference], vocabulary: Option<&str>) -> String {
    let mut s = String::new();
    if let Some(v) = vocabulary.filter(|v| !v.trim().is_empty()) {
        s.push_str(&format!("Vocabulario de la reunión (se escribe así): {v}\n\n"));
    }
    s.push_str("Diferencias:\n");
    for d in items {
        s.push_str(&format!(
            "\n#{id}\nContexto: «…{before} [·] {after}…»\nA: «{a}»\nB: «{b}»\n",
            id = d.id,
            before = d.context_before,
            after = d.context_after,
            a = if d.primary_text.is_empty() { "(nada)" } else { &d.primary_text },
            b = if d.support_text.is_empty() { "(nada)" } else { &d.support_text },
        ));
    }
    s.push_str(
        "\nDevuelve: {\"items\":[{\"id\":<número>,\"choice\":\"primary\"|\"support\"|\"custom\",\"text\":\"solo si custom\",\"reason\":\"motivo breve\"}]}\n",
    );
    s
}

/// Pulls the JSON out of a model answer (code fences and chatter around it are common).
pub fn parse_review_answer(answer: &str, allowed: &[usize]) -> Vec<AiVerdict> {
    #[derive(Deserialize)]
    struct Wrapper {
        items: Vec<AiVerdict>,
    }
    let start = answer.find('{');
    let end = answer.rfind('}');
    let Some((s, e)) = start.zip(end).filter(|(s, e)| s < e) else { return Vec::new() };
    let json = &answer[s..=e];
    let items = serde_json::from_str::<Wrapper>(json).map(|w| w.items).unwrap_or_default();
    items
        .into_iter()
        .filter(|v| allowed.contains(&v.id))
        .filter(|v| matches!(v.choice.as_str(), "primary" | "support") || (v.choice == "custom" && v.text.as_deref().is_some_and(|t| !t.trim().is_empty())))
        .collect()
}

/// Asks the AI which version is right for each relevant difference. Nothing is
/// changed: the answer is a suggestion the user reviews before applying.
#[tauri::command]
pub async fn review_transcript_differences(
    app: AppHandle,
    state: State<'_, AppState>,
    job_id: String,
    transcript_id: String,
    profile_id: Option<String>,
    include_minor: Option<bool>,
) -> Result<AiReview, AppError> {
    let (segments, support, profile, vocabulary, title) = {
        let db = lock(&state)?;
        let support = db.get_session_transcript(&transcript_id)?;
        let summary = db.get_session_summary(&support.record.session_id)?;
        let vocab = match summary.folder_id.as_deref() {
            Some(f) => db.get_folder_vocabulary(f)?,
            None => None,
        };
        let profile = match profile_id.as_deref().filter(|p| !p.trim().is_empty()) {
            Some(p) => db.get_ai_profile(p)?,
            None => db
                .get_default_ai_profile()?
                .ok_or_else(|| AppError::Ai("Configura un modelo de IA (Asistente IA → Modelos) para revisar con IA.".to_string()))?,
        };
        (db.list_segments(&support.record.session_id)?, support, profile, vocab, summary.title)
    };
    if profile.model.trim().is_empty() {
        return Err(AppError::Ai("El perfil de IA no tiene un modelo configurado.".to_string()));
    }
    let comparison = compare::compare(&transcript_id, &segments, &support.lines, &support.record.updated_at)?;
    let include_minor = include_minor.unwrap_or(false);
    let todo: Vec<&compare::Difference> =
        comparison.differences.iter().filter(|d| (include_minor || !d.minor) && !d.block).collect();
    let cancel = state.jobs.register(&job_id);
    // The provider is stopped mid-answer when the user cancels (not after the batch).
    let stop_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let watcher = {
        let (c, f) = (cancel.clone(), Arc::clone(&stop_flag));
        tokio::spawn(async move {
            while !c.is_cancelled() && !f.load(std::sync::atomic::Ordering::Acquire) {
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            }
            f.store(true, std::sync::atomic::Ordering::Release);
        })
    };
    let jobs = Arc::clone(&state.jobs);
    let tracker = crate::jobs::JobTracker::new(
        Some(app),
        job_id.clone(),
        crate::jobs::JobKind::Review,
        title,
        None,
        cancel.clone(),
    );
    let run = async {
        let (profile, api_key) = resolve_runtime_profile(&state, profile).await?;
        let kind = ProviderKind::parse(&profile.provider_kind)?;
        let batches: Vec<&[&compare::Difference]> = todo.chunks(REVIEW_BATCH).collect();
        let total = batches.len();
        let mut verdicts = Vec::new();
        tracker.step(0, total, &format!("Revisando {} diferencias con {}…", todo.len(), profile.model));
        for (i, batch) in batches.iter().enumerate() {
            cancel.check()?;
            let allowed: Vec<usize> = batch.iter().map(|d| d.id).collect();
            let req = ChatRequest {
                base_url: profile.base_url.clone(),
                api_key: api_key.clone(),
                model: profile.model.clone(),
                messages: vec![
                    ChatMessage { role: ChatRole::System, content: REVIEW_SYSTEM.to_string() },
                    ChatMessage { role: ChatRole::User, content: review_prompt(batch, vocabulary.as_deref()) },
                ],
                temperature: profile.temperature.min(0.3),
                max_tokens: profile.max_tokens.max(2048),
                timeout_secs: profile.timeout_secs.max(120),
            };
            let provider = provider_for_kind(kind);
            let answer = provider.stream_chat(req, Arc::clone(&stop_flag), Box::new(|_| {})).await;
            cancel.check()?;
            let answer = answer?;
            let mut got = parse_review_answer(&answer, &allowed);
            // A batch the model answered badly stays undecided: the user decides it.
            verdicts.append(&mut got);
            tracker.step(i + 1, total, &format!("Revisado el bloque {} de {total}…", i + 1));
        }
        let to_support = verdicts.iter().filter(|v| v.choice == "support").count();
        let custom = verdicts.iter().filter(|v| v.choice == "custom").count();
        let keep = verdicts.iter().filter(|v| v.choice == "primary").count();
        let summary = format!(
            "La IA ha revisado {} diferencias: propone tomar {to_support} de la transcripción de apoyo, corregir {custom} a mano y mantener {keep} como están.{}",
            verdicts.len(),
            if verdicts.len() < todo.len() {
                format!(" {} quedan sin opinión: decídelas tú.", todo.len() - verdicts.len())
            } else {
                String::new()
            }
        );
        Ok::<AiReview, AppError>(AiReview { reviewed: todo.len(), verdicts, summary, model: profile.model.clone() })
    };
    let outcome = run.await;
    stop_flag.store(true, std::sync::atomic::Ordering::Release);
    let _ = watcher.await;
    match &outcome {
        Ok(r) => tracker.finished(None, &r.summary),
        Err(e) => tracker.failed(&e.to_string()),
    }
    jobs.remove(&job_id);
    outcome
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MergeResult {
    pub texts_changed: usize,
    pub speakers_changed: usize,
}

/// Applies the decisions the user reviewed. Refuses if either transcript changed
/// since the comparison (the decisions would not fit any more). The transcript as it
/// was is kept as a supporting version, so a merge can always be undone.
#[tauri::command]
pub async fn apply_transcript_merge(
    state: State<'_, AppState>,
    transcript_id: String,
    fingerprint: String,
    decisions: Vec<Decision>,
    use_speakers: bool,
) -> Result<MergeResult, AppError> {
    let db_arc = Arc::clone(&state.db);
    let session_id = lock(&state)?.get_session_transcript(&transcript_id)?.record.session_id;
    if state.live_pipeline.is_busy(&session_id) {
        return Err(AppError::Stt("Esta sesión se está grabando. Espera a que termine.".to_string()));
    }
    tokio::task::spawn_blocking(move || {
        let mut db = db_arc.lock().map_err(|_| AppError::Database("No se pudo acceder a la base de datos.".to_string()))?;
        let support = db.get_session_transcript(&transcript_id)?;
        let segments = db.list_segments(&session_id)?;
        // Refused when the texts or the differences are not the ones the user reviewed.
        let plan = compare::plan_merge(&segments, &support.lines, &support.record.updated_at, &fingerprint, &decisions, use_speakers)?;
        if plan.texts.is_empty() && plan.speakers.is_empty() {
            return Ok(MergeResult { texts_changed: 0, speakers_changed: 0 });
        }
        let backup = format!("Antes de fusionar con «{}»", support.record.title);
        let (t, s) = db.apply_transcript_merge(&session_id, &plan, &backup)?;
        Ok(MergeResult { texts_changed: t, speakers_changed: s })
    })
    .await
    .map_err(|e| AppError::Internal(format!("No se pudo aplicar la fusión ({e}).")))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_answers_are_read_defensively() {
        let answer = "Claro, aquí tienes:\n```json\n{\"items\":[{\"id\":3,\"choice\":\"support\",\"reason\":\"nombre propio\"},{\"id\":9,\"choice\":\"support\"},{\"id\":4,\"choice\":\"custom\",\"text\":\"\"},{\"id\":5,\"choice\":\"custom\",\"text\":\"Kubernetes\"},{\"id\":6,\"choice\":\"otra\"}]}\n```";
        let v = parse_review_answer(answer, &[3, 4, 5, 6]);
        // id 9 was not asked, an empty custom text and an unknown choice are dropped.
        assert_eq!(v.iter().map(|x| x.id).collect::<Vec<_>>(), vec![3, 5]);
        assert!(parse_review_answer("no sé", &[1]).is_empty());
    }

    #[test]
    fn teams_vtt_is_recognised() {
        let vtt = "WEBVTT\n\n6f1c9a2e-1111-2222-3333-444455556666/12-0\n00:00:01.000 --> 00:00:02.000\n<v Ana>Hola</v>\n";
        assert_eq!(source_for("vtt", vtt), "teams");
        assert_eq!(source_for("vtt", "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nHola\n"), "vtt");
    }
}

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::db::sessions::SessionDetail;
use crate::error::AppError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportFormat {
    Markdown,
    Txt,
    Json,
    Srt,
    Vtt,
}

impl ExportFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Markdown => "md",
            Self::Txt => "txt",
            Self::Json => "json",
            Self::Srt => "srt",
            Self::Vtt => "vtt",
        }
    }

    pub fn mime_type(self) -> &'static str {
        match self {
            Self::Markdown => "text/markdown;charset=utf-8",
            Self::Txt => "text/plain;charset=utf-8",
            Self::Json => "application/json;charset=utf-8",
            Self::Srt => "application/x-subrip;charset=utf-8",
            Self::Vtt => "text/vtt;charset=utf-8",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportOutput {
    pub format: ExportFormat,
    pub suggested_filename: String,
    pub mime_type: String,
    pub content: String,
}

pub fn format_hms(ms: u64) -> String {
    let total_secs = ms / 1_000;
    let hours = total_secs / 3_600;
    let minutes = (total_secs % 3_600) / 60;
    let seconds = total_secs % 60;
    format!("{hours:02}:{minutes:02}:{seconds:02}")
}

fn format_subtitle_ts(ms: u64, decimal_sep: char) -> String {
    let total_secs = ms / 1_000;
    let millis = ms % 1_000;
    let hours = total_secs / 3_600;
    let minutes = (total_secs % 3_600) / 60;
    let seconds = total_secs % 60;
    format!("{hours:02}:{minutes:02}:{seconds:02}{decimal_sep}{millis:03}")
}

fn sanitize_filename(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| match c {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if c.is_control() => ' ',
            _ => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "transcripcion".to_string()
    } else {
        trimmed.chars().take(80).collect()
    }
}

/// What to include in an export. The defaults produce a clean, readable transcript.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ExportOptions {
    /// Title, date, duration, model, tags…
    pub include_header: bool,
    /// `[HH:MM:SS]` before each line (subtitle formats always keep timing).
    pub include_timestamps: bool,
    /// Speaker names, only when the transcript actually has them.
    pub include_speakers: bool,
    /// The user's notes and bookmarks.
    pub include_notes: bool,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            include_header: true,
            include_timestamps: true,
            include_speakers: true,
            include_notes: true,
        }
    }
}

/// Consecutive segments of the same speaker, merged into a paragraph.
struct Paragraph<'a> {
    start_ms: u64,
    speaker: &'a str,
    text: String,
}

/// Groups segments into readable paragraphs. Without timestamps, consecutive
/// lines of the same speaker are joined; with timestamps each segment keeps its
/// own line so the time references stay precise.
fn paragraphs<'a>(detail: &'a SessionDetail, opts: &ExportOptions) -> Vec<Paragraph<'a>> {
    let mut out: Vec<Paragraph<'a>> = Vec::new();
    for seg in &detail.segments {
        let text = seg.text.trim();
        if text.is_empty() {
            continue;
        }
        let speaker = if opts.include_speakers { seg.speaker_label.trim() } else { "" };
        if !opts.include_timestamps {
            if let Some(last) = out.last_mut() {
                if last.speaker == speaker {
                    last.text.push(' ');
                    last.text.push_str(text);
                    continue;
                }
            }
        }
        out.push(Paragraph {
            start_ms: seg.start_ms,
            speaker,
            text: text.to_string(),
        });
    }
    out
}

pub fn export_session(detail: &SessionDetail, format: ExportFormat) -> Result<ExportOutput, AppError> {
    export_session_with(detail, format, &ExportOptions::default())
}

pub fn export_session_with(
    detail: &SessionDetail,
    format: ExportFormat,
    opts: &ExportOptions,
) -> Result<ExportOutput, AppError> {
    let base_name = sanitize_filename(&detail.session.title);
    let suggested_filename = format!("{base_name}.{}", format.extension());

    let content = match format {
        ExportFormat::Markdown => render_markdown(detail, opts),
        ExportFormat::Txt => render_txt(detail, opts),
        ExportFormat::Json => render_json(detail, opts)?,
        ExportFormat::Srt => render_srt(detail, opts),
        ExportFormat::Vtt => render_vtt(detail, opts),
    };

    Ok(ExportOutput {
        format,
        suggested_filename,
        mime_type: format.mime_type().to_string(),
        content,
    })
}

/// Exports an AI-generated document (minutes, summary…). Timestamps such as
/// `[00:12:34]` or `[Sesión | 00:12:34]` are removed unless requested.
pub fn export_ai_document(
    title: &str,
    content: &str,
    format: ExportFormat,
    include_timestamps: bool,
) -> Result<ExportOutput, AppError> {
    let body = if include_timestamps {
        content.to_string()
    } else {
        strip_timestamps(content)
    };
    let text = match format {
        ExportFormat::Markdown => body,
        ExportFormat::Txt => markdown_to_plain(&body),
        ExportFormat::Json => serde_json::to_string_pretty(&serde_json::json!({
            "title": title,
            "content": body,
        }))
        .map_err(|err| AppError::Internal(format!("No se pudo serializar el documento ({err}).")))?,
        ExportFormat::Srt | ExportFormat::Vtt => {
            return Err(AppError::Internal(
                "Los documentos generados se exportan en Markdown, texto o JSON.".to_string(),
            ))
        }
    };
    Ok(ExportOutput {
        format,
        suggested_filename: format!("{}.{}", sanitize_filename(title), format.extension()),
        mime_type: format.mime_type().to_string(),
        content: text,
    })
}

/// Removes `[HH:MM:SS]`, `[MM:SS]` and `[Title | HH:MM:SS]` references and tidies the spacing they leave.
pub fn strip_timestamps(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '[' {
            if let Some(close) = chars[i..].iter().position(|&c| c == ']') {
                let inner: String = chars[i + 1..i + close].iter().collect();
                if is_time_reference(&inner) {
                    // Drop a single preceding space so "texto [00:01:02]." -> "texto."
                    if out.ends_with(' ') && chars.get(i + close + 1).is_none_or(|c| !c.is_alphanumeric()) {
                        out.pop();
                    }
                    i += close + 1;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    // Empty brackets/parentheses and doubled separators left behind, e.g. "( , )".
    let cleaned = out
        .replace("()", "")
        .replace("( )", "")
        .replace(" ,", ",")
        .replace(" .", ".");
    cleaned
        .lines()
        .map(|l| {
            let t = l.trim_end();
            // Table cells that only held a time reference.
            t.replace("|  |", "| |")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn is_time_reference(inner: &str) -> bool {
    let time = inner.rsplit('|').next().unwrap_or(inner).trim();
    let time = time.split(&['-', '–', '→'][..]).next().unwrap_or(time).trim();
    let parts: Vec<&str> = time.split(':').collect();
    (parts.len() == 2 || parts.len() == 3)
        && parts.iter().all(|p| !p.is_empty() && p.len() <= 2 && p.chars().all(|c| c.is_ascii_digit()))
}

/// Very small Markdown -> plain text conversion for TXT exports of AI documents.
fn markdown_to_plain(md: &str) -> String {
    md.lines()
        .map(|line| {
            let t = line.trim_start();
            let t = t.trim_start_matches('#').trim_start();
            let t = t.strip_prefix("- [ ] ").map(|r| format!("[ ] {r}")).unwrap_or_else(|| t.to_string());
            t.replace("**", "").replace("__", "").replace('`', "")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn write_export_to_disk(
    output: &ExportOutput,
    default_exports_dir: &Path,
    custom_path: Option<&Path>,
) -> Result<PathBuf, AppError> {
    let target = match custom_path {
        Some(path) => {
            if let Some(parent) = path.parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent)?;
                }
            }
            path.to_path_buf()
        }
        None => {
            fs::create_dir_all(default_exports_dir)?;
            default_exports_dir.join(&output.suggested_filename)
        }
    };

    fs::write(&target, output.content.as_bytes())?;
    Ok(target)
}

fn format_local_datetime(iso: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(iso)
        .map(|d| d.with_timezone(&chrono::Local).format("%d/%m/%Y %H:%M").to_string())
        .unwrap_or_else(|_| iso.to_string())
}

fn render_markdown(detail: &SessionDetail, opts: &ExportOptions) -> String {
    let s = &detail.session;
    let mut out = String::new();

    if opts.include_header {
        let _ = writeln!(out, "# {}\n", s.title);
        let _ = writeln!(out, "- **Fecha:** {}", format_local_datetime(&s.started_at));
        let _ = writeln!(out, "- **Duración:** {}", format_hms(s.duration_ms));
        if !s.stt_model.is_empty() {
            let _ = writeln!(out, "- **Modelo:** {}", s.stt_model);
        }
        let _ = writeln!(out, "- **Idioma:** {}", s.language);
        if !s.tags.is_empty() {
            let tag_names: Vec<&str> = s.tags.iter().map(|t| t.name.as_str()).collect();
            let _ = writeln!(out, "- **Etiquetas:** {}", tag_names.join(", "));
        }
        out.push('\n');
    }

    if opts.include_notes && !detail.notes.is_empty() {
        let _ = writeln!(out, "## Notas\n");
        for note in &detail.notes {
            if opts.include_timestamps {
                let _ = writeln!(out, "- **[{}]** {}", format_hms(note.timestamp_ms), note.content.trim());
            } else {
                let _ = writeln!(out, "- {}", note.content.trim());
            }
        }
        out.push('\n');
    }

    if opts.include_header || (opts.include_notes && !detail.notes.is_empty()) {
        let _ = writeln!(out, "## Transcripción\n");
    }
    let paras = paragraphs(detail, opts);
    if paras.is_empty() {
        let _ = writeln!(out, "_Sin texto._");
    }
    for p in paras {
        let mut line = String::new();
        if opts.include_timestamps {
            let _ = write!(line, "[{}] ", format_hms(p.start_ms));
        }
        if !p.speaker.is_empty() {
            let _ = write!(line, "**{}:** ", p.speaker);
        }
        line.push_str(&p.text);
        let _ = writeln!(out, "{line}\n");
    }
    out.trim_end().to_string() + "\n"
}

fn render_txt(detail: &SessionDetail, opts: &ExportOptions) -> String {
    let s = &detail.session;
    let mut out = String::new();

    if opts.include_header {
        let _ = writeln!(out, "{}", s.title);
        let _ = writeln!(
            out,
            "{} | {} | {}",
            format_local_datetime(&s.started_at),
            format_hms(s.duration_ms),
            s.language
        );
        let _ = writeln!(out, "{}\n", "=".repeat(60));
    }

    if opts.include_notes && !detail.notes.is_empty() {
        let _ = writeln!(out, "NOTAS");
        for note in &detail.notes {
            if opts.include_timestamps {
                let _ = writeln!(out, "[{}] {}", format_hms(note.timestamp_ms), note.content.trim());
            } else {
                let _ = writeln!(out, "- {}", note.content.trim());
            }
        }
        let _ = writeln!(out, "\nTRANSCRIPCIÓN");
    }

    let paras = paragraphs(detail, opts);
    let separator = if opts.include_timestamps { "\n" } else { "\n\n" };
    let lines: Vec<String> = paras
        .into_iter()
        .map(|p| {
            let mut line = String::new();
            if opts.include_timestamps {
                let _ = write!(line, "[{}] ", format_hms(p.start_ms));
            }
            if !p.speaker.is_empty() {
                let _ = write!(line, "{}: ", p.speaker);
            }
            line.push_str(&p.text);
            line
        })
        .collect();
    out.push_str(&lines.join(separator));
    out.push('\n');
    out
}

fn render_json(detail: &SessionDetail, opts: &ExportOptions) -> Result<String, AppError> {
    let s = &detail.session;
    let segments: Vec<serde_json::Value> = detail
        .segments
        .iter()
        .map(|seg| {
            let mut v = serde_json::json!({ "text": seg.text.trim() });
            if opts.include_timestamps {
                v["startMs"] = serde_json::json!(seg.start_ms);
                v["endMs"] = serde_json::json!(seg.end_ms);
            }
            if opts.include_speakers && !seg.speaker_label.trim().is_empty() {
                v["speaker"] = serde_json::json!(seg.speaker_label);
            }
            v
        })
        .collect();
    let mut doc = serde_json::json!({ "segments": segments });
    if opts.include_header {
        doc["session"] = serde_json::json!({
            "title": s.title,
            "startedAt": s.started_at,
            "durationMs": s.duration_ms,
            "language": s.language,
            "model": s.stt_model,
            "tags": s.tags.iter().map(|t| t.name.clone()).collect::<Vec<_>>(),
        });
    }
    if opts.include_notes {
        doc["notes"] = serde_json::json!(detail
            .notes
            .iter()
            .map(|n| {
                if opts.include_timestamps {
                    serde_json::json!({ "timestampMs": n.timestamp_ms, "content": n.content })
                } else {
                    serde_json::json!({ "content": n.content })
                }
            })
            .collect::<Vec<_>>());
    }
    serde_json::to_string_pretty(&doc)
        .map_err(|err| AppError::Internal(format!("No se pudo serializar la sesión a JSON ({err}).")))
}

fn subtitle_line(seg: &crate::db::sessions::SegmentRecord, opts: &ExportOptions) -> (String, Option<String>) {
    let speaker = seg.speaker_label.trim();
    let speaker = (opts.include_speakers && !speaker.is_empty()).then(|| speaker.to_string());
    // A blank line ends a cue in SRT/VTT: keep the text on consecutive lines.
    let text = seg
        .text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    (text, speaker)
}

fn render_srt(detail: &SessionDetail, opts: &ExportOptions) -> String {
    let mut out = String::new();
    // Cues are numbered by what is written: empty segments make no cue.
    let mut idx = 0;
    for seg in &detail.segments {
        let end_ms = if seg.end_ms > seg.start_ms { seg.end_ms } else { seg.start_ms.saturating_add(500) };
        let (text, speaker) = subtitle_line(seg, opts);
        if text.is_empty() {
            continue;
        }
        idx += 1;
        let _ = writeln!(out, "{idx}");
        let _ = writeln!(
            out,
            "{} --> {}",
            format_subtitle_ts(seg.start_ms, ','),
            format_subtitle_ts(end_ms, ',')
        );
        match speaker {
            Some(sp) => {
                let _ = writeln!(out, "[{sp}] {text}\n");
            }
            None => {
                let _ = writeln!(out, "{text}\n");
            }
        }
    }
    out
}

fn render_vtt(detail: &SessionDetail, opts: &ExportOptions) -> String {
    let mut out = String::from("WEBVTT\n\n");
    for seg in &detail.segments {
        let end_ms = if seg.end_ms > seg.start_ms { seg.end_ms } else { seg.start_ms.saturating_add(500) };
        let (text, speaker) = subtitle_line(seg, opts);
        if text.is_empty() {
            continue;
        }
        let _ = writeln!(
            out,
            "{} --> {}",
            format_subtitle_ts(seg.start_ms, '.'),
            format_subtitle_ts(end_ms, '.')
        );
        match speaker {
            Some(sp) => {
                let _ = writeln!(out, "<v {sp}>{text}\n");
            }
            None => {
                let _ = writeln!(out, "{text}\n");
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::sessions::{NoteRecord, SegmentRecord, SessionSummaryRecord, TagRecord};

    fn sample_detail() -> SessionDetail {
        SessionDetail {
            session: SessionSummaryRecord {
                id: "sess-1".to_string(),
                title: "Comité Técnico: Fase 4 / Exportación".to_string(),
                started_at: "2026-12-11T10:00:00Z".to_string(),
                ended_at: Some("2026-12-11T10:15:00Z".to_string()),
                duration_ms: 900_000,
                capture_mode: "dual".to_string(),
                source_app: Some("Teams".to_string()),
                stt_model: "whisper-small".to_string(),
                stt_engine: "whisper.cpp".to_string(),
                language: "es".to_string(),
                audio_path: None,
                folder_id: None,
                summary: Some("Resumen de prueba".to_string()),
                is_favorite: true,
                created_at: "2026-12-11T10:00:00Z".to_string(),
                updated_at: "2026-12-11T10:15:00Z".to_string(),
                segment_count: 2,
                note_count: 1,
                tags: vec![TagRecord {
                    id: "t1".to_string(),
                    name: "Producto".to_string(),
                    color: "#6366f1".to_string(),
                    created_at: "2026-12-11T10:00:00Z".to_string(),
                    session_count: 1,
                }],
                archived_at: None,
                deleted_at: None,
                gap_count: 0,
                edited_at: None,
                removed_lines: 0,
            },
            segments: vec![
                SegmentRecord {
                    id: 1,
                    session_id: "sess-1".to_string(),
                    speaker_label: "Yo".to_string(),
                    channel: "mic".to_string(),
                    start_ms: 1_250,
                    end_ms: 4_500,
                    text: "Empezamos la revisión técnica.".to_string(),
                    confidence: Some(0.97),
                    is_edited: false,
                },
                SegmentRecord {
                    id: 2,
                    session_id: "sess-1".to_string(),
                    speaker_label: "Carlos".to_string(),
                    channel: "loopback".to_string(),
                    start_ms: 65_000,
                    end_ms: 65_000,
                    text: "De acuerdo, todo listo.".to_string(),
                    confidence: None,
                    is_edited: true,
                },
            ],
            notes: vec![NoteRecord {
                id: "n1".to_string(),
                session_id: "sess-1".to_string(),
                timestamp_ms: 62_000,
                content: "Revisar benchmarks FTS5".to_string(),
                created_at: "2026-12-11T10:01:02Z".to_string(),
                updated_at: "2026-12-11T10:01:02Z".to_string(),
            }],
            gaps: Vec::new(),
        }
    }

    #[test]
    fn exports_valid_output_in_all_five_formats() {
        let detail = sample_detail();

        let md = export_session(&detail, ExportFormat::Markdown).expect("md export");
        assert!(md.suggested_filename.ends_with(".md"));
        assert!(!md.suggested_filename.contains(':'));
        assert!(md.content.contains("# Comité Técnico: Fase 4 / Exportación"));
        assert!(md.content.contains("**[00:01:02]** Revisar benchmarks FTS5"));
        assert!(md.content.contains("[00:00:01] **Yo:** Empezamos la revisión técnica."));

        let txt = export_session(&detail, ExportFormat::Txt).expect("txt export");
        assert!(txt.suggested_filename.ends_with(".txt"));
        assert!(txt.content.contains("TRANSCRIPCIÓN"));
        assert!(txt.content.contains("[00:01:05] Carlos: De acuerdo, todo listo."));

        let json = export_session(&detail, ExportFormat::Json).expect("json export");
        assert!(json.suggested_filename.ends_with(".json"));
        let parsed: serde_json::Value = serde_json::from_str(&json.content).expect("valid json");
        assert_eq!(parsed["segments"].as_array().map(Vec::len), Some(2));
        assert_eq!(parsed["notes"].as_array().map(Vec::len), Some(1));

        let srt = export_session(&detail, ExportFormat::Srt).expect("srt export");
        assert!(srt.suggested_filename.ends_with(".srt"));
        assert!(srt.content.contains("00:00:01,250 --> 00:00:04,500"));
        assert!(srt.content.contains("00:01:05,000 --> 00:01:05,500"));
        assert!(srt.content.contains("[Carlos] De acuerdo, todo listo."));

        let vtt = export_session(&detail, ExportFormat::Vtt).expect("vtt export");
        assert!(vtt.suggested_filename.ends_with(".vtt"));
        assert!(vtt.content.starts_with("WEBVTT\n\n"));
        assert!(vtt.content.contains("00:00:01.250 --> 00:00:04.500"));
        assert!(vtt.content.contains("<v Carlos>De acuerdo, todo listo."));
    }

    #[test]
    fn clean_export_has_only_the_text() {
        let detail = sample_detail();
        let opts = ExportOptions {
            include_header: false,
            include_timestamps: false,
            include_speakers: false,
            include_notes: false,
        };
        let txt = export_session_with(&detail, ExportFormat::Txt, &opts).expect("txt");
        assert_eq!(txt.content, "Empezamos la revisión técnica. De acuerdo, todo listo.\n");
        let md = export_session_with(&detail, ExportFormat::Markdown, &opts).expect("md");
        assert!(!md.content.contains('#'));
        assert!(!md.content.contains("00:"));
        let srt = export_session_with(&detail, ExportFormat::Srt, &opts).expect("srt");
        assert!(srt.content.contains("\nDe acuerdo, todo listo.\n"));
        assert!(!srt.content.contains("[Carlos]"));
    }

    #[test]
    fn subtitles_skip_empty_segments_and_keep_cues_whole() {
        let mut detail = sample_detail();
        detail.segments[0].text = "   ".to_string(); // emptied by an edit
        detail.segments[1].text = "Primera línea.\n\nSegunda línea.".to_string();
        let opts = ExportOptions::default();
        let srt = render_srt(&detail, &opts);
        assert!(srt.starts_with("1\n"), "numbering must start at the first written cue: {srt}");
        assert!(!srt.contains("\n2\n"), "only one cue: {srt}");
        assert!(srt.contains("Primera línea.\nSegunda línea."), "no blank line inside a cue: {srt}");
        let vtt = render_vtt(&detail, &opts);
        assert_eq!(vtt.matches(" --> ").count(), 1, "{vtt}");
    }

    #[test]
    fn blank_speaker_labels_are_never_printed() {
        let mut detail = sample_detail();
        for seg in &mut detail.segments {
            seg.speaker_label = String::new();
        }
        let md = export_session_with(&detail, ExportFormat::Markdown, &ExportOptions::default()).expect("md");
        assert!(md.contains_no_empty_speaker());
    }

    trait NoEmptySpeaker {
        fn contains_no_empty_speaker(&self) -> bool;
    }
    impl NoEmptySpeaker for ExportOutput {
        fn contains_no_empty_speaker(&self) -> bool {
            !self.content.contains("****") && !self.content.contains("**:**")
        }
    }

    #[test]
    fn ai_documents_drop_timestamps_by_default() {
        let doc = "## Acta\n\n- Laura valida los índices [00:00:44].\n- Tema abierto ([Comité | 01:02:03]).\n| Validar | Laura | [00:12] |";
        let out = export_ai_document("Acta", doc, ExportFormat::Markdown, false).expect("md");
        assert!(!out.content.contains("00:00:44"));
        assert!(!out.content.contains("01:02:03"));
        assert!(out.content.contains("- Laura valida los índices."));
        assert!(out.content.contains("- Tema abierto."));
        let kept = export_ai_document("Acta", doc, ExportFormat::Markdown, true).expect("md");
        assert!(kept.content.contains("[00:00:44]"));
        let txt = export_ai_document("Acta", doc, ExportFormat::Txt, false).expect("txt");
        assert!(txt.content.starts_with("Acta"));
    }
}

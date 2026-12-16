//! Reads transcripts made by other tools (Teams, Zoom, Word, subtitles, plain text)
//! into one common shape: speaker, optional times and text.

use std::io::Read;
use std::path::Path;

use once_cell_regex::re;
use serde::{Deserialize, Serialize};

use crate::error::AppError;

/// One line of an imported transcript.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedLine {
    pub speaker: String,
    pub start_ms: Option<u64>,
    pub end_ms: Option<u64>,
    pub text: String,
}

/// A whole imported transcript, ready to store.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedTranscript {
    pub format: String,
    pub lines: Vec<ParsedLine>,
    /// The source gave times for (almost) every line.
    pub has_times: bool,
    pub speakers: Vec<String>,
    pub words: usize,
}

/// Formats this reader understands, by file extension.
pub const SUPPORTED_EXTENSIONS: &[&str] = &["vtt", "srt", "txt", "md", "markdown", "docx"];

mod once_cell_regex {
    /// Compiles a regex once (patterns are constants, checked by the tests).
    macro_rules! re {
        ($pat:expr) => {{
            static RE: std::sync::OnceLock<Option<regex::Regex>> = std::sync::OnceLock::new();
            RE.get_or_init(|| regex::Regex::new($pat).ok()).as_ref()
        }};
    }
    pub(crate) use re;
}

pub fn parse_file(path: &Path) -> Result<ParsedTranscript, AppError> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let meta = std::fs::metadata(path).map_err(|e| AppError::Io(format!("No se pudo abrir el archivo ({e}).")))?;
    if meta.len() > 50 * 1024 * 1024 {
        return Err(AppError::Audio("El archivo es demasiado grande para ser una transcripción (más de 50 MB).".to_string()));
    }
    match ext.as_str() {
        "docx" => {
            let text = read_docx_text(path)?;
            Ok(parse_text(&text, "docx"))
        }
        "vtt" | "srt" | "txt" | "md" | "markdown" => {
            let bytes = std::fs::read(path).map_err(|e| AppError::Io(format!("No se pudo leer el archivo ({e}).")))?;
            let text = decode_text(&bytes);
            Ok(parse_text(&text, if ext == "markdown" { "md" } else { &ext }))
        }
        "pdf" => Err(AppError::Audio(
            "Los PDF no se pueden importar directamente. Abre el PDF, copia el texto y usa «Pegar texto».".to_string(),
        )),
        _ => Err(AppError::Audio(format!(
            "Formato no reconocido. Se admiten: {}, o pegar el texto.",
            SUPPORTED_EXTENSIONS.join(", ")
        ))),
    }
}

/// UTF-8, UTF-16 (with BOM) or, failing those, Windows-1252 (old Notepad files).
pub fn decode_text(bytes: &[u8]) -> String {
    if let Some((enc, bom_len)) = encoding_rs::Encoding::for_bom(bytes) {
        let (text, _) = enc.decode_without_bom_handling(&bytes[bom_len..]);
        return text.into_owned();
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => encoding_rs::WINDOWS_1252.decode(bytes).0.into_owned(),
    }
}

/// The text of a Word document, one paragraph per line.
fn read_docx_text(path: &Path) -> Result<String, AppError> {
    let file = std::fs::File::open(path).map_err(|e| AppError::Io(format!("No se pudo abrir el documento ({e}).")))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|_| AppError::Audio("El documento de Word está dañado o no es un .docx.".to_string()))?;
    let mut xml = String::new();
    {
        let mut entry = zip
            .by_name("word/document.xml")
            .map_err(|_| AppError::Audio("El .docx no tiene el contenido esperado.".to_string()))?;
        // A transcript is text: a document.xml above 200 MB is not one.
        if entry.size() > 200 * 1024 * 1024 {
            return Err(AppError::Audio("El documento es demasiado grande.".to_string()));
        }
        entry
            .read_to_string(&mut xml)
            .map_err(|e| AppError::Audio(format!("No se pudo leer el documento ({e}).")))?;
    }
    Ok(docx_xml_to_text(&xml))
}

/// Text of WordprocessingML: `<w:t>` runs, paragraph ends, line breaks and tabs.
/// A small scanner is enough (no DTDs, no namespaces to resolve) and has no
/// dependency to keep in step.
fn docx_xml_to_text(xml: &str) -> String {
    let mut out = String::new();
    let mut rest = xml;
    let mut in_text = false;
    while let Some(lt) = rest.find('<') {
        if in_text {
            out.push_str(&decode_xml_entities(&rest[..lt]));
        }
        let Some(gt) = rest[lt..].find('>') else { break };
        let tag = &rest[lt + 1..lt + gt];
        rest = &rest[lt + gt + 1..];
        let closing = tag.starts_with('/');
        let self_closing = tag.ends_with('/');
        let name = tag
            .trim_start_matches('/')
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .unwrap_or("");
        let local = name.rsplit(':').next().unwrap_or(name);
        match (local, closing, self_closing) {
            ("t", false, false) => in_text = true,
            ("t", true, _) => in_text = false,
            ("p", true, _) => out.push('\n'),
            ("br" | "cr", _, true) => out.push('\n'),
            ("tab", _, true) => out.push('\t'),
            _ => {}
        }
    }
    out
}

fn decode_xml_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let Some(semi) = after.find(';').filter(|n| *n <= 10) else {
            out.push('&');
            rest = after;
            continue;
        };
        let ent = &after[..semi];
        let decoded = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => ent
                .strip_prefix("#x")
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .or_else(|| ent.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32),
        };
        match decoded {
            Some(c) => out.push(c),
            None => {
                out.push('&');
                out.push_str(ent);
                out.push(';');
            }
        }
        rest = &after[semi + 1..];
    }
    out.push_str(rest);
    out
}

/// Parses text in any supported layout. `format` is only a label; the layout is
/// detected from the content (a .txt can hold a VTT, a Word file a Teams export).
pub fn parse_text(raw: &str, format: &str) -> ParsedTranscript {
    let text = raw.replace("\r\n", "\n").replace('\r', "\n");
    let lines = if looks_like_cues(&text) { parse_cues(&text) } else { parse_plain(&strip_markdown(&text)) };
    let lines = merge_consecutive(lines);
    finish(format, lines)
}

fn finish(format: &str, lines: Vec<ParsedLine>) -> ParsedTranscript {
    let timed = lines.iter().filter(|l| l.start_ms.is_some()).count();
    let has_times = !lines.is_empty() && timed * 10 >= lines.len() * 9;
    let mut speakers: Vec<String> = Vec::new();
    for l in &lines {
        if !l.speaker.is_empty() && !speakers.contains(&l.speaker) {
            speakers.push(l.speaker.clone());
        }
    }
    let words = lines.iter().map(|l| l.text.split_whitespace().count()).sum();
    ParsedTranscript { format: format.to_string(), lines, has_times, speakers, words }
}

/// VTT/SRT and Teams Word exports have "start --> end" timing lines.
fn looks_like_cues(text: &str) -> bool {
    text.lines().filter(|l| l.contains("-->")).take(2).count() >= 1 && text.lines().any(|l| parse_timing(l).is_some())
}

/// "00:01:02.500 --> 00:01:05.000" (VTT), "00:01:02,500 --> …" (SRT), "0:0:2.5 --> …" (Teams Word).
fn parse_timing(line: &str) -> Option<(u64, u64)> {
    let (a, b) = line.split_once("-->")?;
    let start = parse_clock(a.trim())?;
    let end_token = b.split_whitespace().next()?;
    let end = parse_clock(end_token)?;
    Some((start, end.max(start)))
}

/// "h:mm:ss.mmm", "mm:ss.mmm", "h:m:s", with "." or "," before the fraction.
pub fn parse_clock(s: &str) -> Option<u64> {
    let s = s.trim().trim_start_matches('[').trim_end_matches(']').replace(',', ".");
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return None;
    }
    let secs: f64 = parts.last()?.parse().ok()?;
    if !(0.0..60.0 + 1e-6).contains(&secs) && parts.len() > 1 {
        return None;
    }
    let mins: u64 = parts[parts.len() - 2].parse().ok()?;
    let hours: u64 = if parts.len() == 3 { parts[0].parse().ok()? } else { 0 };
    if parts.len() == 3 && mins >= 60 {
        return None;
    }
    Some(hours * 3_600_000 + mins * 60_000 + (secs * 1000.0).round() as u64)
}

fn parse_cues(text: &str) -> Vec<ParsedLine> {
    let mut out = Vec::new();
    let mut block: Vec<&str> = Vec::new();
    let flush = |block: &mut Vec<&str>, out: &mut Vec<ParsedLine>| {
        if let Some(pos) = block.iter().position(|l| parse_timing(l).is_some()) {
            let Some((start, end)) = parse_timing(block[pos]) else { return };
            let body: Vec<&str> = block[pos + 1..].iter().map(|l| l.trim()).filter(|l| !l.is_empty()).collect();
            // Teams Word puts the speaker on its own line after the timing.
            let (mut speaker, body) = if body.len() >= 2 && is_name_line(body[0]) {
                (body[0].to_string(), body[1..].join(" "))
            } else {
                (String::new(), body.join(" "))
            };
            let (voice, clean) = extract_voice(&body);
            if !voice.is_empty() {
                speaker = voice;
            }
            let (speaker, clean) = if speaker.is_empty() { split_speaker_prefix(&clean) } else { (speaker, clean) };
            let clean = clean.trim().to_string();
            if !clean.is_empty() {
                out.push(ParsedLine { speaker, start_ms: Some(start), end_ms: Some(end), text: clean });
            }
        }
        block.clear();
    };
    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() {
            flush(&mut block, &mut out);
            continue;
        }
        if block.is_empty() && (t.starts_with("WEBVTT") || t.starts_with("NOTE") || t.starts_with("STYLE") || t.starts_with("REGION")) {
            // Header and comment blocks carry no speech.
            block.push("");
            continue;
        }
        if t.contains("-->") && block.iter().any(|l| parse_timing(l).is_some()) {
            // A new cue without a blank line before it.
            flush(&mut block, &mut out);
        }
        block.push(line);
    }
    flush(&mut block, &mut out);
    out
}

/// `<v Ana López>text</v>` (VTT voice tags, used by Teams and Zoom); other tags removed.
fn extract_voice(body: &str) -> (String, String) {
    let mut speaker = String::new();
    if let Some(caps) = re!(r"<v(?:\.[^ >]+)?\s+([^>]+)>").and_then(|r| r.captures(body)) {
        speaker = caps.get(1).map(|m| m.as_str().trim().to_string()).unwrap_or_default();
    }
    let clean = re!(r"<[^>]+>").map(|r| r.replace_all(body, "").into_owned()).unwrap_or_else(|| body.to_string());
    (speaker, decode_entities(&clean))
}

fn decode_entities(s: &str) -> String {
    s.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&nbsp;", " ").replace("&quot;", "\"")
}

/// "Ana López: hola" → ("Ana López", "hola"), only when the prefix looks like a name.
fn split_speaker_prefix(text: &str) -> (String, String) {
    if let Some((name, rest)) = text.split_once(':') {
        let name = name.trim();
        let generic = re!(r"^(?i)(hablante|speaker|interlocutor|participante)\s*\d+$").is_some_and(|r| r.is_match(name));
        if is_name_line(name) && !rest.trim().is_empty() && (generic || !name.chars().any(|c| c.is_ascii_digit())) {
            return (name.to_string(), rest.trim().to_string());
        }
    }
    (String::new(), text.to_string())
}

/// A short line made of a few capitalised words: a speaker name.
fn is_name_line(s: &str) -> bool {
    let s = s.trim();
    if s.is_empty() || s.chars().count() > 48 || s.ends_with(['.', '?', '!', ',', ';']) {
        return false;
    }
    let words: Vec<&str> = s.split_whitespace().collect();
    if words.is_empty() || words.len() > 5 {
        return false;
    }
    let caps = words.iter().filter(|w| w.chars().next().is_some_and(|c| c.is_uppercase())).count();
    caps * 2 >= words.len() && words.first().is_some_and(|w| w.chars().next().is_some_and(|c| c.is_uppercase() || c == '@'))
        || re!(r"^(?i)(hablante|speaker|interlocutor|participante)\s*\d+$").is_some_and(|r| r.is_match(s))
}

fn strip_markdown(text: &str) -> String {
    text.lines()
        .map(|l| {
            let t = l.trim_start();
            let t = t.trim_start_matches('#').trim_start_matches('>').trim_start();
            let t = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")).unwrap_or(t);
            t.replace("**", "").replace("__", "")
        })
        .filter(|l| l.trim() != "---")
        .collect::<Vec<_>>()
        .join("\n")
}

/// Plain text layouts:
/// - "[00:01:02] Ana: text" or "00:01:02 Ana: text" (this app's export, many tools)
/// - "Ana López   0:03" then the text on the next lines (Teams copy and paste)
/// - "Ana López 00:01:02" / "Ana López (00:01:02)" header lines
/// - "Ana: text"
/// - paragraphs with no speaker
fn parse_plain(text: &str) -> Vec<ParsedLine> {
    let mut out: Vec<ParsedLine> = Vec::new();
    let mut header: Option<(String, Option<u64>)> = None;
    let mut body: Vec<String> = Vec::new();
    let flush = |header: &Option<(String, Option<u64>)>, body: &mut Vec<String>, out: &mut Vec<ParsedLine>| {
        let joined = body.join(" ").trim().to_string();
        body.clear();
        if joined.is_empty() {
            return;
        }
        let (speaker, start) = header.clone().unwrap_or_default();
        out.push(ParsedLine { speaker, start_ms: start, end_ms: None, text: joined });
    };
    let lead = re!(r"^\[?\(?(\d{1,2}:\d{2}(?::\d{2})?(?:[.,]\d+)?)\)?\]?\s*[-–]?\s*(.*)$");
    let trailing_time = re!(r"^(.{1,60}?)\s*[\[(]?(\d{1,2}:\d{2}(?::\d{2})?)[\])]?\s*$");
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            flush(&header, &mut body, &mut out);
            continue;
        }
        // "[00:01:02] Ana: text"
        if let Some(c) = lead.and_then(|r| r.captures(line)) {
            let t = c.get(1).and_then(|m| parse_clock(m.as_str()));
            let rest = c.get(2).map(|m| m.as_str().trim()).unwrap_or("");
            if t.is_some() {
                flush(&header, &mut body, &mut out);
                if rest.is_empty() {
                    header = Some((String::new(), t));
                } else {
                    let (speaker, txt) = split_speaker_prefix(rest);
                    if txt.trim().is_empty() || (speaker.is_empty() && is_name_line(rest)) {
                        header = Some((rest.to_string(), t));
                    } else {
                        header = Some((speaker, t));
                        body.push(txt);
                        flush(&header, &mut body, &mut out);
                        header = None;
                    }
                }
                continue;
            }
        }
        // "Ana López   0:03" (Teams) or "Ana López (00:01:02)"
        if let Some(c) = trailing_time.and_then(|r| r.captures(line)) {
            let name = c.get(1).map(|m| m.as_str().trim()).unwrap_or("");
            let t = c.get(2).and_then(|m| parse_clock(m.as_str()));
            if t.is_some() && is_name_line(name) {
                flush(&header, &mut body, &mut out);
                header = Some((name.to_string(), t));
                continue;
            }
        }
        // "Ana: text"
        let (speaker, txt) = split_speaker_prefix(line);
        if !speaker.is_empty() {
            flush(&header, &mut body, &mut out);
            header = Some((speaker, None));
            body.push(txt);
            flush(&header, &mut body, &mut out);
            header = None;
            continue;
        }
        // A name alone on its line, followed by what the person said.
        if body.is_empty() && is_name_line(line) && header.as_ref().is_none_or(|(s, _)| s.is_empty()) && line.split_whitespace().count() <= 4 {
            let t = header.as_ref().and_then(|(_, t)| *t);
            header = Some((line.to_string(), t));
            continue;
        }
        body.push(line.to_string());
    }
    flush(&header, &mut body, &mut out);
    out
}

/// Joins consecutive lines of the same speaker (VTT files cut every few words),
/// keeping each turn readable but not endless.
fn merge_consecutive(lines: Vec<ParsedLine>) -> Vec<ParsedLine> {
    let mut out: Vec<ParsedLine> = Vec::with_capacity(lines.len());
    for line in lines {
        if let Some(last) = out.last_mut() {
            let close = match (last.end_ms, line.start_ms) {
                (Some(e), Some(s)) => s.saturating_sub(e) <= 1_500,
                _ => last.start_ms.is_none() && line.start_ms.is_none() && false,
            };
            if close && last.speaker == line.speaker && last.text.chars().count() + line.text.chars().count() < 320 {
                last.text.push(' ');
                last.text.push_str(&line.text);
                last.end_ms = line.end_ms.or(last.end_ms);
                continue;
            }
        }
        out.push(line);
    }
    out
}

/// Times for lines that have none, from the amount of speech (about 2.5 words per
/// second), so the transcript can still be read in order. Real times are kept.
pub fn fill_missing_times(lines: &mut [ParsedLine]) {
    let mut clock = 0_u64;
    for l in lines.iter_mut() {
        let words = l.text.split_whitespace().count() as u64;
        let dur = (words * 400).max(1_000);
        match l.start_ms {
            Some(s) => clock = s.max(clock),
            None => l.start_ms = Some(clock),
        }
        if l.end_ms.is_none() {
            l.end_ms = Some(clock + dur);
        }
        clock = l.end_ms.unwrap_or(clock + dur).max(clock);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn teams_vtt_with_voice_tags() {
        let vtt = "WEBVTT\n\nab12/1-0\n00:00:01.000 --> 00:00:03.500\n<v Ana López>Buenos días a todos.</v>\n\nab12/2-0\n00:00:03.600 --> 00:00:05.000\n<v Ana López>Empezamos.</v>\n\nab12/3-0\n00:00:06.000 --> 00:00:09.000\n<v Luis Pérez>Perfecto, gracias.</v>\n";
        let t = parse_text(vtt, "vtt");
        assert!(t.has_times);
        assert_eq!(t.lines.len(), 2, "same speaker close together is one turn: {:?}", t.lines);
        assert_eq!(t.lines[0].speaker, "Ana López");
        assert_eq!(t.lines[0].text, "Buenos días a todos. Empezamos.");
        assert_eq!(t.lines[0].start_ms, Some(1_000));
        assert_eq!(t.lines[1].speaker, "Luis Pérez");
        assert_eq!(t.speakers, vec!["Ana López", "Luis Pérez"]);
    }

    #[test]
    fn srt_with_name_prefix() {
        let srt = "1\n00:00:01,000 --> 00:00:02,000\nMarta: Hola.\n\n2\n00:01:00,000 --> 00:01:02,000\nOtra frase sin nombre.\n";
        let t = parse_text(srt, "srt");
        assert_eq!(t.lines.len(), 2);
        assert_eq!(t.lines[0].speaker, "Marta");
        assert_eq!(t.lines[0].text, "Hola.");
        assert_eq!(t.lines[1].start_ms, Some(60_000));
        assert_eq!(t.lines[1].speaker, "");
    }

    #[test]
    fn teams_copy_paste_layout() {
        let txt = "Ana López   0:03\nBuenos días, ¿me oís bien?\n\nLuis Pérez   1:15\nSí, perfectamente.\nYa podemos empezar.\n";
        let t = parse_text(txt, "txt");
        assert_eq!(t.lines.len(), 2, "{:?}", t.lines);
        assert_eq!(t.lines[0].speaker, "Ana López");
        assert_eq!(t.lines[0].start_ms, Some(3_000));
        assert_eq!(t.lines[1].start_ms, Some(75_000));
        assert_eq!(t.lines[1].text, "Sí, perfectamente. Ya podemos empezar.");
    }

    #[test]
    fn own_export_layout_and_markdown() {
        let md = "# Reunión\n\n**[00:00:05] Hablante 1:** Primera idea.\n\n[00:01:10] Hablante 2: Segunda idea.\n";
        let t = parse_text(md, "md");
        // The heading is not speech: only the two spoken lines remain.
        assert_eq!(t.lines.len(), 2, "{:?}", t.lines);
        let spoken: Vec<_> = t.lines.iter().filter(|l| l.start_ms.is_some()).collect();
        assert_eq!(spoken[0].speaker, "Hablante 1");
        assert_eq!(spoken[0].start_ms, Some(5_000));
        assert_eq!(spoken[1].text, "Segunda idea.");
    }

    #[test]
    fn teams_word_export_layout() {
        let docx_text = "0:0:0.0 --> 0:0:4.250\nAna López\nHola a todos, gracias por venir.\n\n0:0:5.0 --> 0:0:7.0\nLuis Pérez\nGracias a ti.\n";
        let t = parse_text(docx_text, "docx");
        assert_eq!(t.lines.len(), 2, "{:?}", t.lines);
        assert_eq!(t.lines[0].speaker, "Ana López");
        assert_eq!(t.lines[1].start_ms, Some(5_000));
    }

    #[test]
    fn docx_xml_is_read_as_paragraphs() {
        let xml = r#"<w:document xmlns:w="x"><w:body><w:p><w:r><w:t>Ana López   0:03</w:t></w:r></w:p><w:p><w:r><w:t xml:space="preserve">Hola &amp; </w:t></w:r><w:r><w:t>adiós.</w:t></w:r></w:p></w:body></w:document>"#;
        let text = docx_xml_to_text(xml);
        assert_eq!(text, "Ana López   0:03\nHola & adiós.\n");
        let t = parse_text(&text, "docx");
        assert_eq!(t.lines[0].speaker, "Ana López");
        assert_eq!(t.lines[0].text, "Hola & adiós.");
    }

    #[test]
    fn plain_paragraphs_get_estimated_times() {
        let mut t = parse_text("Un párrafo sin nadie.\n\nOtro párrafo con más palabras que el primero.", "txt");
        assert!(!t.has_times);
        assert_eq!(t.lines.len(), 2);
        fill_missing_times(&mut t.lines);
        assert_eq!(t.lines[0].start_ms, Some(0));
        assert!(t.lines[1].start_ms.unwrap_or(0) >= 1_000);
    }

    #[test]
    fn text_encodings_are_detected() {
        assert_eq!(decode_text("ñandú".as_bytes()), "ñandú");
        let latin1 = [0xF1_u8, b'a']; // "ña" in Windows-1252
        assert_eq!(decode_text(&latin1), "ña");
        let mut utf16 = vec![0xFF_u8, 0xFE];
        for u in "sí".encode_utf16() {
            utf16.extend_from_slice(&u.to_le_bytes());
        }
        assert_eq!(decode_text(&utf16), "sí");
    }

    #[test]
    fn clocks() {
        assert_eq!(parse_clock("00:01:02.500"), Some(62_500));
        assert_eq!(parse_clock("1:02"), Some(62_000));
        assert_eq!(parse_clock("0:0:4.25"), Some(4_250));
        assert_eq!(parse_clock("hola"), None);
    }
}

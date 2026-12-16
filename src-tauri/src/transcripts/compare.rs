//! Compares the main transcript of a session with a supporting one (Teams, another
//! model…), word by word, and applies the differences the user chose.
//!
//! The comparison ignores case and punctuation, groups nearby changes so the user
//! reviews a few dozen real differences instead of hundreds of single words, and
//! marks what is only noise (fillers, a letter). It also finds, for each fragment of
//! the main transcript, who speaks in the other one: that is how names from a Teams
//! transcript end up on a recording that only had "Hablante 1".

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use similar::{Algorithm, DiffOp};

use crate::db::sessions::SegmentRecord;
use crate::error::AppError;
use crate::transcripts::parse::ParsedLine;

/// Changes closer than this many equal words are shown as one difference.
const JOIN_GAP: usize = 2;
/// Longer than this, a change is a stretch present in only one version.
const BLOCK_WORDS: usize = 40;
/// Above this many words per side the comparison is refused instead of slowing
/// down: about five hours of speech. A fixed limit (not a time limit) keeps the
/// result identical every time it is computed, which the merge relies on.
pub const MAX_COMPARE_WORDS: usize = 45_000;

#[derive(Debug, Clone)]
struct Token {
    text: String,
    norm: String,
    /// Segment index (main) or line index (support).
    owner: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Difference {
    pub id: usize,
    /// "replace" | "insert" (only in the support) | "delete" (only in the main one)
    pub kind: String,
    pub primary_text: String,
    pub support_text: String,
    pub context_before: String,
    pub context_after: String,
    pub start_ms: Option<u64>,
    pub primary_speaker: String,
    pub support_speaker: String,
    /// Fillers or a one-letter change: safe to leave as it is.
    pub minor: bool,
    /// A long stretch that only one version has (the other started later, say).
    pub block: bool,
    primary_range: (usize, usize),
    support_range: (usize, usize),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SpeakerSuggestion {
    pub from: String,
    pub to: String,
    pub share: f32,
    pub fragments: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Comparison {
    pub transcript_id: String,
    /// Identifies the exact texts compared: applying checks it did not change since.
    pub fingerprint: String,
    /// Share of words both versions agree on (0 to 1).
    pub similarity: f32,
    pub primary_words: usize,
    pub support_words: usize,
    pub differences: Vec<Difference>,
    pub relevant: usize,
    /// Who speaks in the support transcript, for the speakers of the main one.
    pub speakers: Vec<SpeakerSuggestion>,
    /// Fragments of the main transcript that can take a speaker name from the support.
    pub fragments_with_speaker: usize,
    pub support_has_speakers: bool,
}

/// What the user decided for one difference.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Decision {
    pub id: usize,
    /// "primary" | "support" | "custom"
    pub choice: String,
    #[serde(default)]
    pub text: Option<String>,
}

/// The result of applying decisions: new text per segment and speakers.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MergePlan {
    /// segment id → new text ("" removes the segment).
    pub texts: Vec<(i64, String)>,
    /// segment id → new speaker.
    pub speakers: Vec<(i64, String)>,
}

const FILLERS: &[&str] = &["eh", "em", "ehm", "mm", "mmm", "hmm", "ah", "uh", "um", "este", "pues", "bueno", "vale", "ok", "okay", "o", "y", "sí", "si", "no", "a", "e"];

fn normalise(word: &str) -> String {
    word.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn tokenize<'a, I: Iterator<Item = (usize, &'a str)>>(parts: I) -> Vec<Token> {
    let mut out: Vec<Token> = Vec::new();
    for (owner, text) in parts {
        for w in text.split_whitespace() {
            let norm = normalise(w);
            if norm.is_empty() {
                // Pure punctuation sticks to the previous word of the same owner.
                if let Some(last) = out.last_mut().filter(|t| t.owner == owner) {
                    last.text.push(' ');
                    last.text.push_str(w);
                    continue;
                }
            }
            out.push(Token { text: w.to_string(), norm, owner });
        }
    }
    out
}

fn join(tokens: &[Token]) -> String {
    tokens.iter().map(|t| t.text.as_str()).collect::<Vec<_>>().join(" ")
}

/// Identifies the texts compared *and* the differences found in them, so decisions
/// (which point at differences by number) are only applied to the same differences.
fn fingerprint_of(primary: &[SegmentRecord], support_updated_at: &str, grouped: &[(Range, Range)]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    for s in primary {
        h.update(s.id.to_le_bytes());
        h.update(s.speaker_label.as_bytes());
        h.update([0]);
        h.update(s.text.as_bytes());
        h.update([1]);
    }
    h.update(support_updated_at.as_bytes());
    for (p, s) in grouped {
        for n in [p.0, p.1, s.0, s.1] {
            h.update((n as u64).to_le_bytes());
        }
    }
    let digest = h.finalize();
    digest.iter().take(12).map(|b| format!("{b:02x}")).collect()
}

struct Aligned {
    primary: Vec<Token>,
    support: Vec<Token>,
    ops: Vec<DiffOp>,
}

fn align(primary: &[SegmentRecord], support: &[ParsedLine]) -> Result<Aligned, AppError> {
    let p = tokenize(primary.iter().enumerate().map(|(i, s)| (i, s.text.as_str())));
    let s = tokenize(support.iter().enumerate().map(|(i, l)| (i, l.text.as_str())));
    if p.len() > MAX_COMPARE_WORDS || s.len() > MAX_COMPARE_WORDS {
        return Err(AppError::Internal(format!(
            "Las transcripciones son demasiado largas para compararlas ({} y {} palabras; el máximo es {MAX_COMPARE_WORDS}).",
            p.len(),
            s.len()
        )));
    }
    let pn: Vec<&str> = p.iter().map(|t| t.norm.as_str()).collect();
    let sn: Vec<&str> = s.iter().map(|t| t.norm.as_str()).collect();
    // No deadline: the same input must always give the same differences.
    let ops = similar::capture_diff_slices(Algorithm::Patience, &pn, &sn);
    Ok(Aligned { primary: p, support: s, ops })
}

pub fn compare(
    transcript_id: &str,
    primary: &[SegmentRecord],
    support: &[ParsedLine],
    support_updated_at: &str,
) -> Result<Comparison, AppError> {
    let a = align(primary, support)?;
    let raw = raw_hunks(&a.ops);
    let grouped = group_hunks(raw);
    let fingerprint = fingerprint_of(primary, support_updated_at, &grouped);
    let mut differences = Vec::new();
    for (id, (pr, sr)) in grouped.into_iter().enumerate() {
        let pt = &a.primary[pr.0..pr.1];
        let st = &a.support[sr.0..sr.1];
        let kind = if pt.is_empty() { "insert" } else if st.is_empty() { "delete" } else { "replace" };
        let before_from = pr.0.saturating_sub(8);
        let after_to = (pr.1 + 8).min(a.primary.len());
        let owner_seg = pt.first().map(|t| t.owner).or_else(|| a.primary.get(pr.0.saturating_sub(1)).map(|t| t.owner));
        let seg = owner_seg.and_then(|i| primary.get(i));
        let line = st.first().map(|t| t.owner).and_then(|i| support.get(i));
        let words = pt.len().max(st.len());
        differences.push(Difference {
            id,
            kind: kind.to_string(),
            primary_text: join(pt),
            support_text: join(st),
            context_before: join(&a.primary[before_from..pr.0]),
            context_after: join(&a.primary[pr.1..after_to]),
            start_ms: seg.map(|s| s.start_ms),
            primary_speaker: seg.map(|s| s.speaker_label.clone()).unwrap_or_default(),
            support_speaker: line.map(|l| l.speaker.clone()).unwrap_or_default(),
            minor: is_minor(pt, st),
            block: words > BLOCK_WORDS,
            primary_range: pr,
            support_range: sr,
        });
    }
    let equal: usize = a
        .ops
        .iter()
        .map(|op| if let DiffOp::Equal { len, .. } = op { *len } else { 0 })
        .sum();
    let denom = a.primary.len().max(a.support.len()).max(1);
    let (speakers, by_segment) = speaker_votes(&a, primary, support);
    let relevant = differences.iter().filter(|d| !d.minor).count();
    Ok(Comparison {
        transcript_id: transcript_id.to_string(),
        fingerprint,
        similarity: equal as f32 / denom as f32,
        primary_words: a.primary.len(),
        support_words: a.support.len(),
        differences,
        relevant,
        speakers,
        fragments_with_speaker: by_segment.len(),
        support_has_speakers: support.iter().any(|l| !l.speaker.is_empty()),
    })
}

type Range = (usize, usize);

fn raw_hunks(ops: &[DiffOp]) -> Vec<(Range, Range, usize)> {
    // (primary range, support range, equal words after it)
    let mut out: Vec<(Range, Range, usize)> = Vec::new();
    for op in ops {
        match *op {
            DiffOp::Equal { len, .. } => {
                if let Some(last) = out.last_mut() {
                    last.2 += len;
                }
            }
            DiffOp::Delete { old_index, old_len, new_index } => out.push(((old_index, old_index + old_len), (new_index, new_index), 0)),
            DiffOp::Insert { old_index, new_index, new_len } => out.push(((old_index, old_index), (new_index, new_index + new_len), 0)),
            DiffOp::Replace { old_index, old_len, new_index, new_len } => {
                out.push(((old_index, old_index + old_len), (new_index, new_index + new_len), 0))
            }
        }
    }
    out
}

fn group_hunks(raw: Vec<(Range, Range, usize)>) -> Vec<(Range, Range)> {
    let mut out: Vec<(Range, Range, usize)> = Vec::new();
    for h in raw {
        if let Some(last) = out.last_mut() {
            let contiguous = last.0 .1 <= h.0 .0 && last.1 .1 <= h.1 .0;
            if contiguous && last.2 <= JOIN_GAP {
                last.0 .1 = h.0 .1;
                last.1 .1 = h.1 .1;
                last.2 = h.2;
                continue;
            }
        }
        out.push(h);
    }
    out.into_iter().map(|(p, s, _)| (p, s)).collect()
}

fn is_minor(p: &[Token], s: &[Token]) -> bool {
    let only_fillers = |t: &[Token]| t.iter().all(|x| FILLERS.contains(&x.norm.as_str()));
    if only_fillers(p) && only_fillers(s) {
        return true;
    }
    // Only an accent apart ("esta" / "está"): worth a look, rarely worth the time.
    p.len() == 1 && s.len() == 1 && strip_accents(&p[0].norm) == strip_accents(&s[0].norm)
}

fn strip_accents(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            other => other,
        })
        .collect()
}

/// Who speaks in the support for each main fragment, by the words both agree on.
fn speaker_votes(a: &Aligned, primary: &[SegmentRecord], support: &[ParsedLine]) -> (Vec<SpeakerSuggestion>, HashMap<usize, String>) {
    let mut per_segment: HashMap<usize, HashMap<String, usize>> = HashMap::new();
    for op in &a.ops {
        if let DiffOp::Equal { old_index, new_index, len } = *op {
            for k in 0..len {
                let seg = a.primary[old_index + k].owner;
                let sp = &support[a.support[new_index + k].owner].speaker;
                if !sp.is_empty() {
                    *per_segment.entry(seg).or_default().entry(sp.clone()).or_default() += 1;
                }
            }
        }
    }
    let mut by_segment: HashMap<usize, String> = HashMap::new();
    for (seg, votes) in &per_segment {
        let total: usize = votes.values().sum();
        if let Some((name, n)) = votes.iter().max_by_key(|(_, n)| **n) {
            if *n >= 3 && *n * 10 >= total * 6 {
                by_segment.insert(*seg, name.clone());
            }
        }
    }
    // Summary per main speaker label, for the user to read.
    let mut per_label: HashMap<String, HashMap<String, usize>> = HashMap::new();
    for (seg, name) in &by_segment {
        let label = primary[*seg].speaker_label.clone();
        *per_label.entry(label).or_default().entry(name.clone()).or_default() += 1;
    }
    let mut speakers: Vec<SpeakerSuggestion> = Vec::new();
    for (from, names) in per_label {
        let total: usize = names.values().sum();
        let mut names: Vec<(String, usize)> = names.into_iter().collect();
        names.sort_by(|x, y| y.1.cmp(&x.1).then(x.0.cmp(&y.0)));
        for (to, n) in names {
            speakers.push(SpeakerSuggestion { from: from.clone(), to, share: n as f32 / total as f32, fragments: n });
        }
    }
    speakers.sort_by(|x, y| x.from.cmp(&y.from).then(y.fragments.cmp(&x.fragments)));
    (speakers, by_segment)
}

/// Builds the new texts from the decisions. Differences without a decision keep the
/// main version. `use_speakers` puts the support's speaker on each fragment it can.
pub fn plan_merge(
    primary: &[SegmentRecord],
    support: &[ParsedLine],
    support_updated_at: &str,
    expected_fingerprint: &str,
    decisions: &[Decision],
    use_speakers: bool,
) -> Result<MergePlan, AppError> {
    let a = align(primary, support)?;
    let grouped = group_hunks(raw_hunks(&a.ops));
    if fingerprint_of(primary, support_updated_at, &grouped) != expected_fingerprint {
        return Err(AppError::Internal(
            "La transcripción ha cambiado desde la comparación. Vuelve a comparar antes de aplicar.".to_string(),
        ));
    }
    let chosen: HashMap<usize, &Decision> = decisions.iter().map(|d| (d.id, d)).collect();

    // Words per segment, rebuilt with the replacements.
    let mut words: Vec<Vec<String>> = vec![Vec::new(); primary.len()];
    let mut touched = vec![false; primary.len()];
    let mut cursor = 0_usize;
    let push_range = |words: &mut Vec<Vec<String>>, from: usize, to: usize| {
        for t in &a.primary[from..to] {
            words[t.owner].push(t.text.clone());
        }
    };
    for (id, (pr, sr)) in grouped.iter().enumerate() {
        push_range(&mut words, cursor, pr.0);
        cursor = pr.1;
        let decision = chosen.get(&id);
        let replacement: Option<Vec<String>> = match decision.map(|d| d.choice.as_str()) {
            Some("support") => Some(a.support[sr.0..sr.1].iter().map(|t| t.text.clone()).collect()),
            Some("custom") => Some(
                decision
                    .and_then(|d| d.text.as_deref())
                    .unwrap_or("")
                    .split_whitespace()
                    .map(ToString::to_string)
                    .collect(),
            ),
            Some("primary") | None => None,
            Some(other) => return Err(AppError::Internal(format!("Decisión desconocida: {other}"))),
        };
        match replacement {
            None => push_range(&mut words, pr.0, pr.1),
            Some(new_words) => {
                // Goes to the segment of the first replaced word, or the previous one for
                // an insertion (the next one at the very start).
                let owner = a.primary[pr.0..pr.1]
                    .first()
                    .or_else(|| pr.0.checked_sub(1).and_then(|i| a.primary.get(i)))
                    .or_else(|| a.primary.get(pr.1))
                    .map(|t| t.owner);
                let Some(owner) = owner else { continue };
                for t in &a.primary[pr.0..pr.1] {
                    touched[t.owner] = true;
                }
                touched[owner] = true;
                // A change that covers several fragments is shared out among them in
                // proportion to their words, so each keeps its place, time and speaker.
                let mut spans: Vec<(usize, usize)> = Vec::new();
                for t in &a.primary[pr.0..pr.1] {
                    match spans.last_mut() {
                        Some((o, n)) if *o == t.owner => *n += 1,
                        _ => spans.push((t.owner, 1)),
                    }
                }
                if spans.len() > 1 {
                    let total: usize = spans.iter().map(|(_, n)| n).sum();
                    let count = new_words.len();
                    let mut cum = 0_usize;
                    let mut from = 0_usize;
                    for (i, (o, n)) in spans.iter().enumerate() {
                        cum += n;
                        let to = if i + 1 == spans.len() { count } else { (count * cum + total / 2) / total };
                        let to = to.clamp(from, count);
                        words[*o].extend(new_words[from..to].iter().cloned());
                        from = to;
                    }
                    continue;
                }
                let mut new_words = new_words;
                // Words added after the end of a sentence: the full stop moves to the end
                // of the addition ("previsiones." + "de gasto" → "previsiones de gasto.").
                if pr.0 == pr.1 {
                    if let Some(prev) = words[owner].last_mut() {
                        if let Some(p) = prev.chars().last().filter(|c| matches!(c, '.' | '?' | '!')) {
                            let support_prev = sr.0.checked_sub(1).and_then(|i| a.support.get(i));
                            if support_prev.is_none_or(|t| !t.text.ends_with(p)) {
                                prev.pop();
                                if let Some(last) = new_words.last_mut() {
                                    if !last.ends_with(['.', '?', '!']) {
                                        last.push(p);
                                    }
                                }
                            }
                        }
                    }
                }
                words[owner].extend(new_words);
            }
        }
    }
    push_range(&mut words, cursor, a.primary.len());

    let mut plan = MergePlan::default();
    for (i, seg) in primary.iter().enumerate() {
        if touched[i] {
            let text = words[i].join(" ");
            if text != seg.text {
                plan.texts.push((seg.id, text));
            }
        }
    }
    if use_speakers {
        let (_, by_segment) = speaker_votes(&a, primary, support);
        let mut list: Vec<(i64, String)> = by_segment
            .into_iter()
            .filter(|(i, name)| primary[*i].speaker_label != *name)
            .map(|(i, name)| (primary[i].id, name))
            .collect();
        list.sort();
        plan.speakers = list;
    }
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(id: i64, speaker: &str, start: u64, text: &str) -> SegmentRecord {
        SegmentRecord {
            id,
            session_id: "s".into(),
            speaker_label: speaker.into(),
            channel: "mixed".into(),
            start_ms: start,
            end_ms: start + 1000,
            text: text.into(),
            confidence: None,
            is_edited: false,
        }
    }
    fn line(speaker: &str, text: &str) -> ParsedLine {
        ParsedLine { speaker: speaker.into(), start_ms: None, end_ms: None, text: text.into() }
    }

    fn sample() -> (Vec<SegmentRecord>, Vec<ParsedLine>) {
        (
            vec![
                seg(1, "Hablante 1", 0, "Buenos días, vamos a revisar el presupuesto de cubernetes para el año que viene."),
                seg(2, "Hablante 2", 5000, "Vale, yo traigo los números del trimestre pasado, eh, y las previsiones."),
            ],
            vec![
                line("Ana López", "Buenos días. Vamos a revisar el presupuesto de Kubernetes para el año que viene."),
                line("Luis Pérez", "Vale, yo traigo los números del trimestre pasado y las previsiones de gasto."),
            ],
        )
    }

    #[test]
    fn differences_ignore_punctuation_and_case() {
        let (p, s) = sample();
        let c = compare("t", &p, &s, "x").expect("compare");
        // "cubernetes"→"Kubernetes", "eh" (filler), "de gasto" added.
        assert_eq!(c.differences.len(), 3, "{:#?}", c.differences);
        let k = &c.differences[0];
        assert_eq!((k.primary_text.as_str(), k.support_text.as_str()), ("cubernetes", "Kubernetes"));
        assert!(!k.minor, "a name change is not minor");
        assert!(c.differences[1].minor, "a lone filler is minor");
        assert_eq!(c.differences[2].kind, "insert");
        assert!(c.similarity > 0.85);
        assert!(c.support_has_speakers);
    }

    #[test]
    fn speakers_come_from_the_support() {
        let (p, s) = sample();
        let c = compare("t", &p, &s, "x").expect("compare");
        assert_eq!(c.fragments_with_speaker, 2);
        assert!(c.speakers.iter().any(|x| x.from == "Hablante 1" && x.to == "Ana López"));
        let plan = plan_merge(&p, &s, "x", &c.fingerprint, &[], true).expect("plan");
        assert!(plan.texts.is_empty(), "no decision changes no text");
        assert_eq!(plan.speakers, vec![(1, "Ana López".to_string()), (2, "Luis Pérez".to_string())]);
    }

    #[test]
    fn decisions_rewrite_only_the_chosen_words() {
        let (p, s) = sample();
        let c = compare("t", &p, &s, "x").expect("compare");
        let decisions = vec![
            Decision { id: c.differences[0].id, choice: "support".into(), text: None },
            Decision { id: c.differences[1].id, choice: "primary".into(), text: None },
            Decision { id: c.differences[2].id, choice: "custom".into(), text: Some("de gasto anual.".into()) },
        ];
        let plan = plan_merge(&p, &s, "x", &c.fingerprint, &decisions, false).expect("plan");
        assert_eq!(
            plan.texts,
            vec![
                (1, "Buenos días, vamos a revisar el presupuesto de Kubernetes para el año que viene.".to_string()),
                (2, "Vale, yo traigo los números del trimestre pasado, eh, y las previsiones de gasto anual.".to_string()),
            ]
        );
    }

    #[test]
    fn identical_transcripts_have_no_differences() {
        let (p, _) = sample();
        let s: Vec<ParsedLine> = p.iter().map(|x| line("", &x.text)).collect();
        let c = compare("t", &p, &s, "x").expect("compare");
        assert!(c.differences.is_empty());
        assert!((c.similarity - 1.0).abs() < 1e-6);
        assert!(!c.support_has_speakers);
    }

    #[test]
    fn fingerprint_changes_with_the_text_and_stale_decisions_are_refused() {
        let (mut p, s) = sample();
        let a = compare("t", &p, &s, "x").expect("compare").fingerprint;
        assert_eq!(a, compare("t", &p, &s, "x").expect("again").fingerprint, "same input, same result");
        assert_ne!(a, compare("t", &p, &s, "y").expect("other").fingerprint);
        p[0].text.push_str(" Añadido.");
        assert_ne!(a, compare("t", &p, &s, "x").expect("edited").fingerprint);
        let d = [Decision { id: 0, choice: "support".into(), text: None }];
        assert!(plan_merge(&p, &s, "x", &a, &d, false).is_err(), "decisions from an older comparison");
    }

    #[test]
    fn a_change_over_several_fragments_keeps_every_fragment() {
        let p = vec![
            seg(1, "Hablante 1", 0, "uno dos tres cuatro"),
            seg(2, "Hablante 2", 3000, "cinco seis siete ocho"),
            seg(3, "Hablante 1", 6000, "nueve diez once doce"),
        ];
        // The middle of the meeting is completely different in the other transcript.
        let s = vec![line("", "uno dos alfa beta gama delta épsilon zeta once doce")];
        let c = compare("t", &p, &s, "x").expect("compare");
        assert_eq!(c.differences.len(), 1, "{:#?}", c.differences);
        let d = [Decision { id: 0, choice: "support".into(), text: None }];
        let plan = plan_merge(&p, &s, "x", &c.fingerprint, &d, false).expect("plan");
        let texts: HashMap<i64, String> = plan.texts.into_iter().collect();
        assert!(texts.values().all(|t| !t.trim().is_empty()), "no fragment is emptied: {texts:?}");
        let joined = format!(
            "{} {} {}",
            texts.get(&1).map_or("uno dos tres cuatro", String::as_str),
            texts.get(&2).map_or("cinco seis siete ocho", String::as_str),
            texts.get(&3).map_or("nueve diez once doce", String::as_str)
        );
        assert_eq!(joined, "uno dos alfa beta gama delta épsilon zeta once doce", "no word lost or doubled");
        assert!(texts.get(&2).is_some_and(|t| !t.contains("uno")), "words stay near their place");
    }

    #[test]
    fn huge_inputs_are_refused_not_slow() {
        let long = "palabra ".repeat(MAX_COMPARE_WORDS + 1);
        let p = vec![seg(1, "", 0, &long)];
        assert!(compare("t", &p, &[line("", "hola")], "x").is_err());
    }
}

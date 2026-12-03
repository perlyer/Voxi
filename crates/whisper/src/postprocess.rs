use voxi_domain::{ConversationId, TrackRole, TranscriptTurn, TranscriptV1};

const HALLUCINATION_PREFIXES: &[&str] = &[
    "продолжение следует",
    "субтитры сделал",
    "субтитры создавал",
    "субтитры делал",
    "редактор субтитров",
    "спасибо за просмотр",
    "подписывайтесь",
    "thank you for watching",
    "thank you so much for watching",
    "thanks for watching",
    "please subscribe",
    "subtitles by",
    "дякую за перегляд",
    "субтитри",
];

/// Strips non-speech bracketed tags such as `[музыка]`, `(applause)`, `*sigh*`, or musical notes.
pub fn strip_non_speech_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        let closing = match ch {
            '[' => Some(']'),
            '(' => Some(')'),
            '{' => Some('}'),
            '（' => Some('）'),
            '【' => Some('】'),
            '*' => Some('*'),
            '♪' | '♫' | '🎶' | '🎵' => {
                out.push(' ');
                continue;
            }
            _ => None,
        };
        if let Some(end) = closing {
            let mut found_closing = false;
            let mut inner = String::new();
            for next in chars.by_ref() {
                if next == end {
                    found_closing = true;
                    break;
                }
                inner.push(next);
            }
            if !found_closing {
                out.push(ch);
                out.push_str(&inner);
            } else {
                out.push(' ');
            }
        } else {
            out.push(ch);
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn is_hallucination(text: &str) -> bool {
    let cleaned = strip_non_speech_tags(text);
    let trimmed = cleaned
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase();
    if trimmed.is_empty() {
        return true;
    }
    HALLUCINATION_PREFIXES
        .iter()
        .any(|prefix| trimmed.starts_with(prefix))
}

fn normalize_word(word: &str) -> String {
    word.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn levenshtein(a: &[char], b: &[char]) -> usize {
    let m = b.len();
    if a.is_empty() {
        return m;
    }
    if m == 0 {
        return a.len();
    }
    let mut dist: Vec<usize> = (0..=m).collect();
    for &ca in a {
        let mut prev = dist[0];
        dist[0] += 1;
        for (j, &cb) in b.iter().enumerate() {
            let tmp = dist[j + 1];
            dist[j + 1] = (dist[j + 1] + 1)
                .min(dist[j] + 1)
                .min(prev + usize::from(ca != cb));
            prev = tmp;
        }
    }
    dist[m]
}

/// Post-processes recognized words against a custom vocabulary using exact or bounded Levenshtein matching.
pub fn apply_vocabulary(text: &str, vocab: &[String]) -> String {
    struct Entry<'a> {
        canonical: &'a str,
        key: Vec<char>,
    }

    let entries: Vec<Entry<'_>> = vocab
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .filter_map(|canonical| {
            let key: Vec<char> = normalize_word(canonical).chars().collect();
            (key.len() >= 3).then_some(Entry { canonical, key })
        })
        .collect();

    if entries.is_empty() {
        return text.to_owned();
    }

    let mut out = String::with_capacity(text.len());
    let mut current_word = String::new();

    let flush_word = |word: &mut String, out: &mut String| {
        if word.is_empty() {
            return;
        }
        let norm: Vec<char> = normalize_word(word).chars().collect();
        if norm.len() >= 3 {
            let mut replaced = None;
            for entry in &entries {
                if norm == entry.key {
                    replaced = Some(entry.canonical);
                    break;
                }
                if entry.key.len() >= 6
                    && norm.len().abs_diff(entry.key.len()) <= 2
                    && levenshtein(&norm, &entry.key) <= entry.key.len() / 5
                {
                    replaced = Some(entry.canonical);
                    break;
                }
            }
            if let Some(canon) = replaced {
                out.push_str(canon);
                word.clear();
                return;
            }
        }
        out.push_str(word);
        word.clear();
    };

    for ch in text.chars() {
        if ch.is_alphanumeric() {
            current_word.push(ch);
        } else {
            flush_word(&mut current_word, &mut out);
            out.push(ch);
        }
    }
    flush_word(&mut current_word, &mut out);
    out
}

pub fn clean_segment_text(raw: &str, vocab: &[String]) -> Option<String> {
    let stripped = strip_non_speech_tags(raw);
    if is_hallucination(&stripped) {
        return None;
    }
    let adjusted = apply_vocabulary(&stripped, vocab);
    let final_text = adjusted.trim().to_owned();
    (!final_text.is_empty()).then_some(final_text)
}

/// Chronologically orders turns and merges consecutive same-track turns within 1.5s.
pub fn assemble_dialogue(mut turns: Vec<TranscriptTurn>) -> Vec<TranscriptTurn> {
    turns.sort_by_key(|turn| (turn.start_ms, turn.end_ms));
    let mut merged: Vec<TranscriptTurn> = Vec::with_capacity(turns.len());
    for turn in turns {
        if turn.text.trim().is_empty() {
            continue;
        }
        if let Some(prev) = merged.last_mut() {
            if prev.track == turn.track
                && prev.speaker == turn.speaker
                && turn.start_ms.saturating_sub(prev.end_ms) <= 1_500
            {
                prev.end_ms = prev.end_ms.max(turn.end_ms);
                if !prev.text.ends_with(' ') {
                    prev.text.push(' ');
                }
                prev.text.push_str(turn.text.trim());
                continue;
            }
        }
        merged.push(turn);
    }
    merged
}

pub fn default_speaker_label(track: TrackRole) -> &'static str {
    match track {
        TrackRole::Microphone => "You",
        TrackRole::System => "Other",
    }
}

pub fn format_timestamp_mm_ss(ms: u64) -> String {
    let total_secs = ms / 1_000;
    let mins = total_secs / 60;
    let secs = total_secs % 60;
    format!("{mins:02}:{secs:02}")
}

pub fn render_markdown(title: &str, turns: &[TranscriptTurn]) -> String {
    let mut out = format!("# {title}\n\n");
    for turn in turns {
        out.push_str(&format!(
            "**[{}] {}:** {}\n\n",
            format_timestamp_mm_ss(turn.start_ms),
            turn.speaker,
            turn.text
        ));
    }
    out
}

pub fn render_json(
    conversation_id: ConversationId,
    turns: &[TranscriptTurn],
) -> Result<String, serde_json::Error> {
    let doc = TranscriptV1::new(conversation_id, turns.to_vec());
    serde_json::to_string_pretty(&doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_tags_and_hallucinations() {
        assert_eq!(
            strip_non_speech_tags("[музыка] Привет (смех) мир ♪♪"),
            "Привет мир"
        );
        assert!(is_hallucination("[BLANK_AUDIO]"));
        assert!(is_hallucination("Субтитры сделал DimaTorzok"));
        assert!(is_hallucination("Thank you for watching!"));
        assert!(!is_hallucination("Привет, как дела?"));
    }

    #[test]
    fn vocabulary_corrects_casing_and_close_misspellings() {
        let vocab = vec![
            "Kubernetes".to_owned(),
            "PostgreSQL".to_owned(),
            "Tauri".to_owned(),
        ];
        assert_eq!(
            apply_vocabulary("Мы деплоим в kubernetis и postgreSql на tauri.", &vocab),
            "Мы деплоим в Kubernetes и PostgreSQL на Tauri."
        );
    }

    #[test]
    fn merges_adjacent_same_speaker_turns_and_keeps_chronology() {
        let turns = vec![
            TranscriptTurn {
                start_ms: 2_000,
                end_ms: 3_000,
                speaker: "Other".to_owned(),
                track: TrackRole::System,
                text: "Yes".to_owned(),
            },
            TranscriptTurn {
                start_ms: 0,
                end_ms: 900,
                speaker: "You".to_owned(),
                track: TrackRole::Microphone,
                text: "Hello,".to_owned(),
            },
            TranscriptTurn {
                start_ms: 1_100,
                end_ms: 1_800,
                speaker: "You".to_owned(),
                track: TrackRole::Microphone,
                text: "can you hear me?".to_owned(),
            },
        ];
        let assembled = assemble_dialogue(turns);
        assert_eq!(assembled.len(), 2);
        assert_eq!(assembled[0].text, "Hello, can you hear me?");
        assert_eq!(assembled[1].speaker, "Other");
    }
}

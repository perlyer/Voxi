use std::{collections::HashSet, time::Duration};

use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use voxi_domain::{
    AnalysisActionItem, AnalysisEntity, AnalysisKeyPoint, AnalysisV1, ConversationId,
    TranscriptTurn,
};
use voxi_whisper::format_timestamp_mm_ss;

use crate::graph::AskCallContext;

const SINGLE_PASS_MAX_CHARS: usize = 12_000;
const CHUNK_MAX_CHARS: usize = 10_000;
const CONNECTION_TIMEOUT: Duration = Duration::from_secs(8);
const INFERENCE_TIMEOUT: Duration = Duration::from_secs(180);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiProvider {
    #[default]
    Disabled,
    Local,
    Cloud,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnalysisPreset {
    #[default]
    Auto,
    Daily,
    OneOnOne,
    Client,
    Interview,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiSettings {
    pub provider: AiProvider,
    pub base_url: String,
    pub model: String,
    pub api_key: String,
    pub auto_analyze: bool,
    #[serde(default)]
    pub analysis_preset: AnalysisPreset,
    #[serde(default)]
    pub managed_gguf_path: Option<String>,
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            provider: AiProvider::Disabled,
            base_url: "http://127.0.0.1:11434/v1".to_owned(),
            model: "qwen3:8b".to_owned(),
            api_key: String::new(),
            auto_analyze: false,
            analysis_preset: AnalysisPreset::Auto,
            managed_gguf_path: None,
        }
    }
}

pub fn preset_guidance(preset: AnalysisPreset, is_ru: bool) -> &'static str {
    match (preset, is_ru) {
        (AnalysisPreset::Auto, _) => "",
        (AnalysisPreset::Daily, true) => {
            "Фокус на формате дейли-синка: что сделано вчера, планы на сегодня, блокеры и кто за что отвечает."
        }
        (AnalysisPreset::Daily, false) => {
            "Focus on standup format: completed progress, today's plan, blockers, and explicit task owners."
        }
        (AnalysisPreset::OneOnOne, true) => {
            "Фокус на формате 1-on-1: обратная связь, настроение/риски выгорания, приоритеты роста и договорённости."
        }
        (AnalysisPreset::OneOnOne, false) => {
            "Focus on 1-on-1 format: feedback, morale/risks, growth goals, and follow-up commitments."
        }
        (AnalysisPreset::Client, true) => {
            "Фокус на клиентском звонке: требования клиента, согласованный скоуп, сроки, бюджет/условия и следующие шаги."
        }
        (AnalysisPreset::Client, false) => {
            "Focus on client call: client requirements, agreed scope, deadlines, pricing/constraints, and next steps."
        }
        (AnalysisPreset::Interview, true) => {
            "Фокус на техническом/наймовом интервью: сильные стороны кандидата, пробелы, ключевые ответы и итог."
        }
        (AnalysisPreset::Interview, false) => {
            "Focus on interview assessment: candidate strengths, gaps, key technical answers, and hiring signal."
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct AiConnectionCheck {
    pub ok: bool,
    pub message: String,
    pub models: Vec<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RelatedCallContext {
    pub conversation_id: String,
    pub title: String,
    pub summary: String,
    pub entities: Vec<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct AiMemoryContext {
    pub known_entities: Vec<(String, String)>,
    pub related_calls: Vec<RelatedCallContext>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SuggestedConversationLink {
    pub target_id: String,
    pub reason: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AnalysisOutput {
    pub analysis: AnalysisV1,
    pub related_links: Vec<SuggestedConversationLink>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct AskHistoryTurn {
    pub role: String,
    pub content: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct AskCitation {
    pub conversation_id: String,
    pub title: String,
    pub timestamp_ms: u64,
    pub quote: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct AskAnswer {
    pub answer: String,
    pub citations: Vec<AskCitation>,
    pub model: String,
}

#[derive(Deserialize)]
struct ModelsListResponse {
    data: Option<Vec<ModelEntry>>,
}

#[derive(Deserialize)]
struct ModelEntry {
    id: Option<String>,
}

pub fn normalize_base_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err("AI Base URL is empty".to_owned());
    }
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        return Err("AI Base URL must start with http:// or https://".to_owned());
    }
    Ok(trimmed.to_owned())
}

fn build_client(timeout: Duration) -> Result<Client, String> {
    Client::builder()
        .timeout(timeout)
        .build()
        .map_err(|e| format!("Failed to initialize HTTP client: {e}"))
}

pub fn is_anthropic_url(base_url: &str) -> bool {
    base_url.to_ascii_lowercase().contains("anthropic.com")
}

fn normalize_listed_model_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let stripped = trimmed.strip_prefix("models/").unwrap_or(trimmed).trim();
    (!stripped.is_empty()).then(|| stripped.to_owned())
}

pub fn test_connection(settings: &AiSettings) -> AiConnectionCheck {
    let base_url = match normalize_base_url(&settings.base_url) {
        Ok(url) => url,
        Err(err) => {
            return AiConnectionCheck {
                ok: false,
                message: err,
                models: Vec::new(),
            }
        }
    };

    if settings.provider == AiProvider::Cloud && settings.api_key.trim().is_empty() {
        return AiConnectionCheck {
            ok: false,
            message: "API key is required for Cloud provider".to_owned(),
            models: Vec::new(),
        };
    }

    let client = match build_client(CONNECTION_TIMEOUT) {
        Ok(c) => c,
        Err(err) => {
            return AiConnectionCheck {
                ok: false,
                message: err,
                models: Vec::new(),
            }
        }
    };

    let url = format!("{base_url}/models");
    let mut req = client.get(&url).header("connection", "close");
    let key = settings.api_key.trim();
    if is_anthropic_url(&base_url) {
        req = req.header("anthropic-version", "2023-06-01");
        if !key.is_empty() {
            req = req.header("x-api-key", key);
        }
    } else if !key.is_empty() {
        req = req.bearer_auth(key);
    }

    let resp = match req.send() {
        Ok(r) => r,
        Err(err) => {
            return AiConnectionCheck {
                ok: false,
                message: format!("Connection failed: {err}"),
                models: Vec::new(),
            }
        }
    };

    let status = resp.status();
    let body = resp.text().unwrap_or_default();
    if !status.is_success() {
        let preview: String = body.chars().take(180).collect();
        return AiConnectionCheck {
            ok: false,
            message: if preview.trim().is_empty() {
                format!("Server returned HTTP {status}")
            } else {
                format!("HTTP {status}: {}", preview.trim())
            },
            models: Vec::new(),
        };
    }

    let mut models: Vec<String> = serde_json::from_str::<ModelsListResponse>(&body)
        .ok()
        .and_then(|parsed| parsed.data)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|m| m.id)
        .filter_map(|id| normalize_listed_model_id(&id))
        .collect();
    models.sort();
    models.dedup();
    models.truncate(200);

    let msg = if models.is_empty() {
        "Connected (no models listed)".to_owned()
    } else {
        format!("Connected ({} models available)", models.len())
    };
    AiConnectionCheck {
        ok: true,
        message: msg,
        models,
    }
}

pub fn format_transcript_lines(turns: &[TranscriptTurn]) -> Vec<String> {
    turns
        .iter()
        .filter_map(|turn| {
            let text = turn.text.split_whitespace().collect::<Vec<_>>().join(" ");
            if text.is_empty() {
                return None;
            }
            let ts = format_timestamp_mm_ss(turn.start_ms);
            Some(format!("[{ts}] {}: {text}", turn.speaker.trim()))
        })
        .collect()
}

pub fn chunk_transcript_lines(lines: &[String], max_chars: usize) -> Vec<String> {
    if lines.is_empty() {
        return Vec::new();
    }
    let limit = max_chars.max(200);
    let mut chunks = Vec::new();
    let mut current = String::new();

    for line in lines {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.chars().count() > limit {
            if !current.is_empty() {
                chunks.push(std::mem::take(&mut current));
            }
            let chars: Vec<char> = trimmed.chars().collect();
            for part in chars.chunks(limit) {
                chunks.push(part.iter().collect());
            }
            continue;
        }

        let extra = if current.is_empty() { 0 } else { 1 };
        if current.chars().count() + extra + trimmed.chars().count() > limit {
            chunks.push(std::mem::take(&mut current));
        }
        if !current.is_empty() {
            current.push('\n');
        }
        current.push_str(trimmed);
    }

    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}

pub fn format_memory_context_block(memory: &AiMemoryContext) -> String {
    if memory.known_entities.is_empty() && memory.related_calls.is_empty() {
        return String::new();
    }
    let mut sections = Vec::new();
    if !memory.known_entities.is_empty() {
        let listed = memory
            .known_entities
            .iter()
            .take(24)
            .map(|(kind, name)| format!("{kind}:{name}"))
            .collect::<Vec<_>>()
            .join(", ");
        sections.push(format!(
            "Known canonical entities (reuse exact spelling ONLY if actually discussed in THIS call): {listed}"
        ));
    }
    if !memory.related_calls.is_empty() {
        let mut prior = vec!["Related previous calls (cite matching conversation_id in related_conversations ONLY if truly related):".to_owned()];
        for call in memory.related_calls.iter().take(3) {
            let ents = if call.entities.is_empty() {
                String::new()
            } else {
                format!(" [{}]", call.entities.join(", "))
            };
            prior.push(format!(
                "- id={} | title=\"{}\"{ents} | summary={}",
                call.conversation_id,
                cap_text(&call.title, 80),
                cap_text(&call.summary, 220),
            ));
        }
        sections.push(prior.join("\n"));
    }
    let joined = sections.join("\n");
    joined.chars().take(1_200).collect()
}

pub fn analyze_transcript(
    conversation_id: ConversationId,
    generated_at_ms: i64,
    turns: &[TranscriptTurn],
    settings: &AiSettings,
    ui_language: &str,
    existing_title: Option<&str>,
    memory: &AiMemoryContext,
) -> Result<AnalysisOutput, String> {
    if settings.provider == AiProvider::Disabled {
        return Err("AI analysis is disabled in Settings".to_owned());
    }
    let base_url = normalize_base_url(&settings.base_url)?;
    let model = settings.model.trim();
    if model.is_empty() {
        return Err("AI model name is required".to_owned());
    }
    if settings.provider == AiProvider::Cloud && settings.api_key.trim().is_empty() {
        return Err("API key is required for Cloud AI provider".to_owned());
    }

    let lines = format_transcript_lines(turns);
    if lines.is_empty() {
        return Err("Transcript has no speech turns to analyze".to_owned());
    }

    let client = build_client(INFERENCE_TIMEOUT)?;
    let full_text = lines.join("\n");
    let memory_block = format_memory_context_block(memory);
    let fallback_lang = if ui_language == "en" {
        "English"
    } else {
        "Russian"
    };
    let preset_hint = preset_guidance(settings.analysis_preset, ui_language != "en");
    let preset_section = if preset_hint.is_empty() {
        String::new()
    } else {
        format!("\nFocus: {preset_hint}")
    };

    let system_prompt = format!(
        "You analyze call transcripts. Reply in the transcript's language (if unclear, use {fallback_lang}). \
Return ONLY valid JSON matching this schema:\n\
{{\"title\":\"short call title (3-7 words)\",\"summary\":\"2-4 concise sentences\",\
\"key_points\":[{{\"timestamp\":\"MM:SS\",\"label\":\"short topic\",\"detail\":\"1 sentence\"}}],\
\"action_items\":[{{\"owner\":\"You or Other or null\",\"task\":\"clear next step\"}}],\
\"entities\":[{{\"kind\":\"project|person|company|topic\",\"name\":\"entity name\"}}],\
\"related_conversations\":[{{\"conversation_id\":\"id from prior context\",\"reason\":\"brief connection\"}}]}}\n\
Rules for entities: include ONLY projects/products, named people, companies, and topics that are ACTUALLY discussed in this call or named in Existing call title (do NOT copy unrelated names from Known canonical entities). \
NEVER include generic speaker labels (You, Other, Я, Собеседник, Собеседник 1, Speaker) or words like звонок/встреча/call.\n\
Rules for related_conversations: include an id from Related previous calls ONLY if that call is about the SAME project, feature, or direct follow-up; otherwise return [].{preset_section}"
    );

    let title_hint = existing_title
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(|t| {
            format!(
                "Existing call title (extract main project/person if named here): \"{}\"",
                cap_text(t, 120)
            )
        })
        .unwrap_or_default();

    let context_suffix = match (title_hint.is_empty(), memory_block.is_empty()) {
        (true, true) => String::new(),
        (false, true) => format!("\n\n{title_hint}"),
        (true, false) => format!("\n\n{memory_block}"),
        (false, false) => format!("\n\n{title_hint}\n{memory_block}"),
    };

    let raw_json = if full_text.chars().count() <= SINGLE_PASS_MAX_CHARS {
        let user_prompt = format!("Analyze this call transcript:\n\n{full_text}{context_suffix}");
        chat_completion(
            &client,
            &base_url,
            settings.api_key.trim(),
            model,
            &system_prompt,
            &user_prompt,
            true,
        )?
    } else {
        let chunks = chunk_transcript_lines(&lines, CHUNK_MAX_CHARS);
        let total = chunks.len();
        let mut notes = Vec::with_capacity(total);
        let map_system = format!(
            "Summarize this transcript excerpt concisely in the transcript's language (fallback {fallback_lang}) using at most 6 brief bullet points. \
Preserve key [MM:SS] timestamps, decisions, tasks with owners, and exact names of projects/people/companies."
        );
        for (idx, chunk) in chunks.into_iter().enumerate() {
            let prompt = format!("Part {}/{total}:\n\n{chunk}", idx + 1);
            let note = chat_completion(
                &client,
                &base_url,
                settings.api_key.trim(),
                model,
                &map_system,
                &prompt,
                false,
            )?;
            let capped_note: String = note.trim().chars().take(900).collect();
            notes.push(format!("### Part {}/{total}\n{capped_note}", idx + 1));
        }
        let combined_notes: String = notes.join("\n\n").chars().take(16_000).collect();
        let reduce_prompt = format!(
            "Merge these call notes into one final JSON analysis:\n\n{combined_notes}{context_suffix}"
        );
        chat_completion(
            &client,
            &base_url,
            settings.api_key.trim(),
            model,
            &system_prompt,
            &reduce_prompt,
            true,
        )?
    };

    parse_analysis_payload(&raw_json, conversation_id, generated_at_ms, model)
}

fn chat_completion(
    client: &Client,
    base_url: &str,
    api_key: &str,
    model: &str,
    system_prompt: &str,
    user_prompt: &str,
    json_mode: bool,
) -> Result<String, String> {
    if is_anthropic_url(base_url) {
        let url = format!("{base_url}/messages");
        let body = json!({
            "model": model,
            "max_tokens": if json_mode { 1600 } else { 500 },
            "temperature": 0.2,
            "system": system_prompt,
            "messages": [
                { "role": "user", "content": user_prompt },
            ]
        });
        let mut req = client
            .post(&url)
            .header("connection", "close")
            .header("anthropic-version", "2023-06-01")
            .json(&body);
        if !api_key.is_empty() {
            req = req.header("x-api-key", api_key);
        }
        let resp = req.send().map_err(|e| format!("AI request failed: {e}"))?;
        let status = resp.status();
        let body_text = resp
            .text()
            .map_err(|e| format!("Failed to read AI response: {e}"))?;
        if !status.is_success() {
            let preview: String = body_text.chars().take(240).collect();
            return Err(format!(
                "AI server error (HTTP {status}): {}",
                preview.trim()
            ));
        }
        let parsed: Value = serde_json::from_str(&body_text)
            .map_err(|e| format!("Invalid AI JSON response: {e}"))?;
        let content = parsed
            .get("content")
            .ok_or_else(|| "Anthropic response missing content".to_owned())?;
        return extract_message_text(content)
            .ok_or_else(|| "Anthropic response returned empty text".to_owned());
    }

    let url = format!("{base_url}/chat/completions");

    let send_once = |with_optional_params: bool| -> Result<(reqwest::StatusCode, String), String> {
        let mut body = json!({
            "model": model,
            "temperature": 0.2,
            "max_tokens": if json_mode { 1600 } else { 500 },
            "messages": [
                { "role": "system", "content": system_prompt },
                { "role": "user", "content": user_prompt },
            ]
        });
        if with_optional_params {
            body["frequency_penalty"] = json!(0.25);
            if json_mode {
                body["response_format"] = json!({ "type": "json_object" });
            }
        }

        let mut req = client.post(&url).header("connection", "close").json(&body);
        if !api_key.is_empty() {
            req = req.bearer_auth(api_key);
        }

        let resp = req.send().map_err(|e| format!("AI request failed: {e}"))?;
        let status = resp.status();
        let text = resp
            .text()
            .map_err(|e| format!("Failed to read AI response: {e}"))?;
        Ok((status, text))
    };

    let (mut status, mut body_text) = send_once(true)?;
    // Some OpenAI-compatible proxies (e.g. Gemini or lightweight local servers) reject response_format or frequency_penalty with 400/422; retry plain.
    if status.as_u16() == 400 || status.as_u16() == 422 {
        (status, body_text) = send_once(false)?;
    }

    if !status.is_success() {
        let preview: String = body_text.chars().take(240).collect();
        return Err(format!(
            "AI server error (HTTP {status}): {}",
            preview.trim()
        ));
    }

    let parsed: Value =
        serde_json::from_str(&body_text).map_err(|e| format!("Invalid AI JSON response: {e}"))?;
    let content = parsed
        .pointer("/choices/0/message/content")
        .ok_or_else(|| "AI response missing choices[0].message.content".to_owned())?;

    extract_message_text(content).ok_or_else(|| "AI response returned empty text".to_owned())
}

fn extract_message_text(value: &Value) -> Option<String> {
    if let Some(s) = value.as_str() {
        let trimmed = s.trim();
        return (!trimmed.is_empty()).then(|| trimmed.to_owned());
    }
    if let Some(arr) = value.as_array() {
        let joined = arr
            .iter()
            .filter_map(|item| item.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n");
        let trimmed = joined.trim();
        return (!trimmed.is_empty()).then(|| trimmed.to_owned());
    }
    None
}

pub fn parse_timestamp_ms(raw: &str) -> Option<u64> {
    let cleaned = raw
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim();
    if cleaned.is_empty() {
        return None;
    }
    let parts: Vec<&str> = cleaned.split(':').collect();
    match parts.as_slice() {
        [mm, ss] => {
            let m = mm.trim().parse::<u64>().ok()?;
            let s = ss.trim().parse::<u64>().ok()?;
            Some((m * 60 + s) * 1_000)
        }
        [hh, mm, ss] => {
            let h = hh.trim().parse::<u64>().ok()?;
            let m = mm.trim().parse::<u64>().ok()?;
            let s = ss.trim().parse::<u64>().ok()?;
            Some((h * 3_600 + m * 60 + s) * 1_000)
        }
        _ => None,
    }
}

fn strip_think_and_fences(raw: &str) -> String {
    let mut text = raw.to_owned();
    while let Some(start) = text.find("<think>") {
        if let Some(rel_end) = text[start..].find("</think>") {
            let end = start + rel_end + "</think>".len();
            text.replace_range(start..end, " ");
        } else {
            text.truncate(start);
            break;
        }
    }
    let trimmed = text.trim();
    if trimmed.starts_with("```") {
        let mut lines = trimmed.lines();
        lines.next();
        let collected: Vec<&str> = lines.collect();
        let without_closing = collected
            .into_iter()
            .take_while(|line| !line.trim_start().starts_with("```"))
            .collect::<Vec<_>>()
            .join("\n");
        return without_closing.trim().to_owned();
    }
    trimmed.to_owned()
}

fn extract_outer_json_object(text: &str) -> Option<&str> {
    let start = text.find('{')?;
    let mut depth = 0_usize;
    let mut in_string = false;
    let mut escaped = false;

    for (idx, ch) in text[start..].char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '{' => depth += 1,
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    let end = start + idx + ch.len_utf8();
                    return Some(&text[start..end]);
                }
            }
            _ => {}
        }
    }
    None
}

fn cap_text(raw: &str, max_chars: usize) -> String {
    raw.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max_chars)
        .collect()
}

pub fn is_placeholder_entity_name(raw: &str) -> bool {
    let lower = raw
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    if lower.is_empty() {
        return true;
    }
    if matches!(
        lower.as_str(),
        "you"
            | "other"
            | "я"
            | "вы"
            | "speaker"
            | "собеседник"
            | "участник"
            | "user"
            | "assistant"
            | "unknown"
            | "неизвестный"
            | "interviewer"
            | "интервьюер"
            | "встреча"
            | "звонок"
            | "созвон"
            | "call"
            | "meeting"
            | "проект"
            | "project"
    ) {
        return true;
    }
    for prefix in ["собеседник ", "speaker ", "participant ", "участник "] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            if rest.trim().chars().all(|c| c.is_ascii_digit()) {
                return true;
            }
        }
    }
    false
}

pub fn parse_analysis_payload(
    raw: &str,
    conversation_id: ConversationId,
    generated_at_ms: i64,
    model: &str,
) -> Result<AnalysisOutput, String> {
    let cleaned = strip_think_and_fences(raw);
    let json_slice = extract_outer_json_object(&cleaned)
        .ok_or_else(|| "AI response did not contain a JSON object".to_owned())?;
    let value: Value = serde_json::from_str(json_slice)
        .map_err(|e| format!("Could not parse AI analysis JSON: {e}"))?;

    let title = value
        .get("title")
        .and_then(Value::as_str)
        .map(|s| cap_text(s, 140))
        .unwrap_or_default();
    let summary = value
        .get("summary")
        .and_then(Value::as_str)
        .map(|s| cap_text(s, 1_500))
        .unwrap_or_default();

    if title.is_empty() && summary.is_empty() {
        return Err("AI returned empty title and summary".to_owned());
    }

    let key_points = value
        .get("key_points")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let timestamp_ms = item
                .get("timestamp_ms")
                .and_then(Value::as_u64)
                .or_else(|| {
                    item.get("timestamp")
                        .and_then(Value::as_str)
                        .and_then(parse_timestamp_ms)
                })
                .unwrap_or(0);
            let label = item
                .get("label")
                .and_then(Value::as_str)
                .map(|s| cap_text(s, 120))
                .unwrap_or_default();
            let detail = item
                .get("detail")
                .and_then(Value::as_str)
                .map(|s| cap_text(s, 400))
                .unwrap_or_default();
            if label.is_empty() && detail.is_empty() {
                return None;
            }
            Some(AnalysisKeyPoint {
                timestamp_ms,
                label: if label.is_empty() {
                    detail.chars().take(48).collect()
                } else {
                    label
                },
                detail,
            })
        })
        .take(16)
        .collect::<Vec<_>>();

    let action_items = value
        .get("action_items")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| {
            if let Some(task) = item.as_str() {
                let task = cap_text(task, 400);
                return (!task.is_empty()).then_some(AnalysisActionItem { owner: None, task });
            }
            let task = item
                .get("task")
                .and_then(Value::as_str)
                .map(|s| cap_text(s, 400))?;
            if task.is_empty() {
                return None;
            }
            let owner = item
                .get("owner")
                .and_then(Value::as_str)
                .map(|s| cap_text(s, 64))
                .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("null"));
            Some(AnalysisActionItem { owner, task })
        })
        .take(24)
        .collect::<Vec<_>>();

    let mut seen_entities = HashSet::new();
    let entities = value
        .get("entities")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let (raw_kind, raw_name) = if let Some(name) = item.as_str() {
                ("topic", name)
            } else {
                let name = item.get("name").and_then(Value::as_str)?;
                let kind = item.get("kind").and_then(Value::as_str).unwrap_or("topic");
                (kind, name)
            };
            let name = cap_text(raw_name, 80);
            if is_placeholder_entity_name(&name) {
                return None;
            }
            let normalized_kind = match raw_kind.trim().to_ascii_lowercase().as_str() {
                "project" | "person" | "company" | "topic" => raw_kind.trim().to_ascii_lowercase(),
                _ => "topic".to_owned(),
            };
            let dedup_key = (normalized_kind.clone(), name.to_lowercase());
            if !seen_entities.insert(dedup_key) {
                return None;
            }
            Some(AnalysisEntity {
                kind: normalized_kind,
                name,
            })
        })
        .take(24)
        .collect::<Vec<_>>();

    let mut seen_links = HashSet::new();
    let related_links = value
        .get("related_conversations")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let target_id = item
                .get("conversation_id")
                .or_else(|| item.get("id"))
                .and_then(Value::as_str)
                .map(|s| cap_text(s, 80))?;
            if target_id.is_empty() || !seen_links.insert(target_id.clone()) {
                return None;
            }
            let reason = item
                .get("reason")
                .and_then(Value::as_str)
                .map(|s| cap_text(s, 180))
                .unwrap_or_default();
            Some(SuggestedConversationLink {
                target_id,
                reason: if reason.is_empty() {
                    "Related topic".to_owned()
                } else {
                    reason
                },
            })
        })
        .take(6)
        .collect::<Vec<_>>();

    Ok(AnalysisOutput {
        analysis: AnalysisV1::new(
            conversation_id,
            generated_at_ms,
            model.to_owned(),
            title,
            summary,
            key_points,
            action_items,
            entities,
        ),
        related_links,
    })
}

pub fn render_analysis_markdown(analysis: &AnalysisV1) -> String {
    let mut lines = Vec::new();
    let heading = if analysis.title.trim().is_empty() {
        "Разбор разговора"
    } else {
        analysis.title.trim()
    };
    lines.push(format!("# {heading}"));
    lines.push(String::new());

    if !analysis.summary.trim().is_empty() {
        lines.push(analysis.summary.trim().to_owned());
        lines.push(String::new());
    }

    if !analysis.key_points.is_empty() {
        lines.push("## Опорные точки".to_owned());
        for kp in &analysis.key_points {
            let ts = format_timestamp_mm_ss(kp.timestamp_ms);
            if kp.detail.trim().is_empty() {
                lines.push(format!("- `[{ts}]` **{}**", kp.label));
            } else {
                lines.push(format!("- `[{ts}]` **{}** — {}", kp.label, kp.detail));
            }
        }
        lines.push(String::new());
    }

    if !analysis.action_items.is_empty() {
        lines.push("## Договорённости".to_owned());
        for item in &analysis.action_items {
            match &item.owner {
                Some(owner) if !owner.trim().is_empty() => {
                    lines.push(format!("- [ ] **{owner}:** {}", item.task));
                }
                _ => {
                    lines.push(format!("- [ ] {}", item.task));
                }
            }
        }
        lines.push(String::new());
    }

    if !analysis.entities.is_empty() {
        lines.push("## Темы и сущности".to_owned());
        let tags = analysis
            .entities
            .iter()
            .map(|e| format!("`{}:{}`", e.kind, e.name))
            .collect::<Vec<_>>()
            .join(" ");
        lines.push(tags);
        lines.push(String::new());
    }

    lines.join("\n")
}

pub fn answer_question(
    settings: &AiSettings,
    question: &str,
    history: &[AskHistoryTurn],
    contexts: &[AskCallContext],
    ui_language: &str,
) -> Result<AskAnswer, String> {
    if settings.provider == AiProvider::Disabled {
        return Err("AI provider is disabled. Configure local or cloud AI in Settings.".to_owned());
    }
    let clean_question = question.trim();
    if clean_question.is_empty() {
        return Err("Question is empty.".to_owned());
    }
    if contexts.is_empty() {
        return Err("No recordings available to search yet.".to_owned());
    }

    let base_url = normalize_base_url(&settings.base_url)?;
    let model = settings.model.trim();
    if model.is_empty() {
        return Err("AI model is empty. Select a model in Settings.".to_owned());
    }
    let api_key = settings.api_key.trim();
    if settings.provider == AiProvider::Cloud && api_key.is_empty() {
        return Err("API key is required for cloud AI provider.".to_owned());
    }

    let lang_instruction = if ui_language.eq_ignore_ascii_case("en") {
        "Respond strictly in English."
    } else {
        "Отвечай строго на русском языке."
    };

    let system_prompt = format!(
        "You are Voxi, a private local meeting memory assistant. Answer the user's question ONLY from the provided call records and transcripts. {lang_instruction} Return valid JSON only (no markdown fences) with schema: {{\"answer\": string, \"citations\": [{{\"conversation_id\": string, \"timestamp\": \"MM:SS\", \"quote\": string}}]}}. Only cite exact conversation_id values and [MM:SS] timestamps present in the context. If the answer isn't in the transcripts, say so honestly."
    );

    let mut prompt = String::new();
    prompt.push_str("=== CALL CONTEXT ===\n");
    for ctx in contexts {
        prompt.push_str(&format!(
            "\nCALL id=\"{}\" title=\"{}\"\n",
            ctx.conversation_id, ctx.title
        ));
        if !ctx.summary.trim().is_empty() {
            prompt.push_str(&format!("Summary: {}\n", ctx.summary.trim()));
        }
        if !ctx.entities.is_empty() {
            prompt.push_str(&format!("Entities: {}\n", ctx.entities.join(", ")));
        }
        if !ctx.action_items.is_empty() {
            prompt.push_str("Action items:\n");
            for item in ctx.action_items.iter().take(6) {
                prompt.push_str(&format!("- {item}\n"));
            }
        }
        if !ctx.excerpts.is_empty() {
            prompt.push_str("Transcript excerpts:\n");
            for line in &ctx.excerpts {
                prompt.push_str(line);
                prompt.push('\n');
            }
        }
    }

    if !history.is_empty() {
        prompt.push_str("\n=== RECENT CHAT ===\n");
        let start = history.len().saturating_sub(4);
        for turn in &history[start..] {
            let role = if turn.role == "assistant" {
                "Assistant"
            } else {
                "User"
            };
            prompt.push_str(&format!("{role}: {}\n", cap_text(&turn.content, 500)));
        }
    }

    prompt.push_str("\n=== QUESTION ===\n");
    prompt.push_str(clean_question);

    let client = build_client(INFERENCE_TIMEOUT)?;
    let raw = chat_completion(
        &client,
        &base_url,
        api_key,
        model,
        &system_prompt,
        &prompt,
        true,
    )?;

    Ok(parse_ask_answer(&raw, contexts, model))
}

pub fn parse_ask_answer(raw: &str, contexts: &[AskCallContext], model: &str) -> AskAnswer {
    let cleaned = strip_think_and_fences(raw);
    let parsed_value = extract_outer_json_object(&cleaned)
        .and_then(|json_slice| serde_json::from_str::<Value>(json_slice).ok());

    let Some(value) = parsed_value else {
        let fallback = if cleaned.is_empty() {
            raw.trim().to_owned()
        } else {
            cleaned
        };
        return AskAnswer {
            answer: fallback,
            citations: Vec::new(),
            model: model.to_owned(),
        };
    };

    let answer = value
        .get("answer")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| cleaned.clone());

    let titles_by_id: std::collections::HashMap<&str, &str> = contexts
        .iter()
        .map(|c| (c.conversation_id.as_str(), c.title.as_str()))
        .collect();
    let default_ctx = contexts.first();

    let mut seen_citations = HashSet::new();
    let citations = value
        .get("citations")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let raw_id = item
                .get("conversation_id")
                .or_else(|| item.get("id"))
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            let (conv_id, title) = if let Some(title) = titles_by_id.get(raw_id) {
                (raw_id.to_owned(), (*title).to_owned())
            } else if raw_id.is_empty() && contexts.len() == 1 {
                let single = default_ctx?;
                (single.conversation_id.clone(), single.title.clone())
            } else {
                return None;
            };

            let timestamp_ms = item
                .get("timestamp")
                .and_then(|v| {
                    v.as_str()
                        .and_then(parse_timestamp_ms)
                        .or_else(|| v.as_u64().map(|s| s.saturating_mul(1_000)))
                })
                .or_else(|| item.get("timestamp_ms").and_then(Value::as_u64))
                .unwrap_or(0);

            let quote = item
                .get("quote")
                .and_then(Value::as_str)
                .map(|s| cap_text(s, 220))
                .unwrap_or_default();

            let dedup = (conv_id.clone(), timestamp_ms / 1_000);
            if !seen_citations.insert(dedup) {
                return None;
            }
            Some(AskCitation {
                conversation_id: conv_id,
                title,
                timestamp_ms,
                quote,
            })
        })
        .take(8)
        .collect();

    AskAnswer {
        answer,
        citations,
        model: model.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunks_transcript_without_splitting_lines() {
        let lines = (0..10)
            .map(|i| format!("[00:{i:02}] You: Message number {i} with enough words to fill space"))
            .collect::<Vec<_>>();
        let chunks = chunk_transcript_lines(&lines, 220);
        assert!(chunks.len() >= 3);
        for chunk in &chunks {
            assert!(chunk.chars().count() <= 220);
        }
        let rejoined = chunks.join("\n");
        assert_eq!(rejoined, lines.join("\n"));
    }

    #[test]
    fn parses_timestamps_cleanly() {
        assert_eq!(parse_timestamp_ms("00:05"), Some(5_000));
        assert_eq!(parse_timestamp_ms("[12:34]"), Some((12 * 60 + 34) * 1_000));
        assert_eq!(
            parse_timestamp_ms("1:02:03"),
            Some((3_600 + 120 + 3) * 1_000)
        );
        assert_eq!(parse_timestamp_ms("invalid"), None);
    }

    #[test]
    fn parses_analysis_json_with_fences_think_and_string_fallbacks() {
        let raw = r#"<think>thinking silently</think>
```json
{
  "title": "  Архитектура   Этапа 2 ",
  "summary": "Обсудили локальный ИИ-разбор и единый JSON.",
  "key_points": [
    { "timestamp": "01:15", "label": "Формат ответа", "detail": "Один JSON-запрос." }
  ],
  "action_items": [
    "Проверить Ollama",
    { "owner": "You", "task": "Добавить chunking" }
  ],
  "entities": [
    { "kind": "project", "name": "Voxi" },
    { "kind": "PROJECT", "name": "voxi" },
    { "kind": "person", "name": "Я" },
    { "kind": "person", "name": "Собеседник 1" },
    { "kind": "person", "name": "You" },
    { "kind": "unknown_kind", "name": "Map-Reduce" },
    "Ollama"
  ],
  "related_conversations": [
    { "conversation_id": "0194b1a0-1000-7000-8000-000000000002", "reason": "Обсуждали ту же схему памяти" }
  ]
}
```"#;

        let conv_id = ConversationId::new();
        let output = parse_analysis_payload(raw, conv_id, 1_700_000_000_000, "qwen2.5:3b").unwrap();
        let parsed = &output.analysis;
        assert_eq!(parsed.schema_version, 1);
        assert_eq!(parsed.title, "Архитектура Этапа 2");
        assert_eq!(parsed.key_points.len(), 1);
        assert_eq!(parsed.key_points[0].timestamp_ms, 75_000);
        assert_eq!(parsed.action_items.len(), 2);
        assert_eq!(parsed.action_items[0].owner, None);
        assert_eq!(parsed.action_items[1].owner.as_deref(), Some("You"));
        assert_eq!(parsed.entities.len(), 3);
        assert_eq!(parsed.entities[0].kind, "project");
        assert_eq!(parsed.entities[1].kind, "topic");
        assert_eq!(parsed.entities[2].name, "Ollama");
        assert_eq!(output.related_links.len(), 1);
        assert_eq!(
            output.related_links[0].reason,
            "Обсуждали ту же схему памяти"
        );

        let md = render_analysis_markdown(parsed);
        assert!(md.contains("# Архитектура Этапа 2"));
        assert!(md.contains("`[01:15]`"));
        assert!(md.contains("- [ ] **You:** Добавить chunking"));

        let mem_block = format_memory_context_block(&AiMemoryContext {
            known_entities: vec![("project".to_owned(), "Voxi".to_owned())],
            related_calls: vec![RelatedCallContext {
                conversation_id: "c-prev".to_owned(),
                title: "Stage 1 Review".to_owned(),
                summary: "Shipped onboarding".to_owned(),
                entities: vec!["Voxi".to_owned()],
            }],
        });
        assert!(mem_block.contains("project:Voxi"));
        assert!(mem_block.contains("c-prev"));
    }

    #[test]
    fn detects_anthropic_urls_and_normalizes_listed_models() {
        assert!(is_anthropic_url("https://api.anthropic.com/v1"));
        assert!(!is_anthropic_url("https://openrouter.ai/api/v1"));
        assert_eq!(
            normalize_listed_model_id("models/gemini-2.5-flash"),
            Some("gemini-2.5-flash".to_owned())
        );
        assert_eq!(normalize_listed_model_id("   "), None);

        let content = json!([{"type": "text", "text": "{\"title\":\"Test\"}"}]);
        assert_eq!(
            extract_message_text(&content).as_deref(),
            Some("{\"title\":\"Test\"}")
        );
    }

    #[test]
    fn parses_ask_answer_and_rejects_unknown_conversation_ids() {
        let contexts = vec![AskCallContext {
            conversation_id: "c1".to_owned(),
            title: "Design Sync".to_owned(),
            created_at_ms: 1_000,
            summary: "Discussed WAV cache".to_owned(),
            entities: vec!["Voxi".to_owned()],
            action_items: vec![],
            excerpts: vec!["[02:15] You: Let's cache WAV in audio-cache".to_owned()],
        }];
        let raw = r#"<think>checking</think>```json
        {
          "answer": "Decided to cache decoded WAV files.",
          "citations": [
            {"conversation_id": "c1", "timestamp": "02:15", "quote": "Let's cache WAV in audio-cache"},
            {"conversation_id": "hallucinated-id", "timestamp": "09:00", "quote": "fake"}
          ]
        }```"#;
        let parsed = parse_ask_answer(raw, &contexts, "qwen3:8b");
        assert_eq!(parsed.answer, "Decided to cache decoded WAV files.");
        assert_eq!(parsed.citations.len(), 1);
        assert_eq!(parsed.citations[0].conversation_id, "c1");
        assert_eq!(parsed.citations[0].timestamp_ms, 135_000);
    }

    #[test]
    fn preset_guidance_produces_distinct_instructions_for_each_preset() {
        assert!(preset_guidance(AnalysisPreset::Auto, true).is_empty());
        let presets = [
            AnalysisPreset::Daily,
            AnalysisPreset::OneOnOne,
            AnalysisPreset::Client,
            AnalysisPreset::Interview,
        ];
        let mut seen = HashSet::new();
        for p in presets {
            let ru = preset_guidance(p, true);
            let en = preset_guidance(p, false);
            assert!(!ru.is_empty());
            assert!(!en.is_empty());
            assert!(seen.insert(ru));
            assert!(seen.insert(en));
        }
    }
}

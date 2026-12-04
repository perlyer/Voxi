use std::{
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use reqwest::blocking::multipart::{Form, Part};
use serde::Deserialize;

use crate::assets::BackendMode;

const IDLE_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(180);
const STARTUP_TIMEOUT: Duration = Duration::from_secs(35);

#[derive(Clone, Debug, PartialEq)]
pub struct RawWhisperSegment {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    pub no_speech_prob: f64,
}

#[derive(Debug)]
pub enum ServerError {
    Spawn(String),
    StartupTimeout,
    Http(String),
    Parse(String),
}

impl std::fmt::Display for ServerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Spawn(msg) => write!(f, "failed to launch whisper-server: {msg}"),
            Self::StartupTimeout => f.write_str("whisper-server did not become ready in time"),
            Self::Http(msg) => write!(f, "whisper-server request failed: {msg}"),
            Self::Parse(msg) => write!(f, "failed to parse whisper-server response: {msg}"),
        }
    }
}

impl std::error::Error for ServerError {}

#[derive(Deserialize)]
struct VerboseSegment {
    start: Option<f64>,
    end: Option<f64>,
    text: Option<String>,
    no_speech_prob: Option<f64>,
}

#[derive(Deserialize)]
struct VerboseResponse {
    text: Option<String>,
    segments: Option<Vec<VerboseSegment>>,
}

#[derive(Clone, Eq, PartialEq)]
struct ServerKey {
    server_path: PathBuf,
    model_path: PathBuf,
    backend: BackendMode,
}

pub struct WhisperServer {
    key: ServerKey,
    port: u16,
    child: Child,
    client: reqwest::blocking::Client,
    last_used: Instant,
}

impl WhisperServer {
    pub fn spawn(
        server_path: PathBuf,
        model_path: PathBuf,
        backend: BackendMode,
    ) -> Result<Self, ServerError> {
        let port = pick_free_port().map_err(|e| ServerError::Spawn(e.to_string()))?;
        let threads = recommended_threads(backend);

        let mut cmd = Command::new(&server_path);
        cmd.arg("--host")
            .arg("127.0.0.1")
            .arg("--port")
            .arg(port.to_string())
            .arg("-m")
            .arg(&model_path)
            .arg("-l")
            .arg("auto")
            .arg("-t")
            .arg(threads.to_string())
            .arg("-fa")
            .arg("-sns")
            .arg("-nth")
            .arg("0.60")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        if backend == BackendMode::Cpu {
            cmd.arg("-ng");
        }

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = cmd.spawn().map_err(|e| ServerError::Spawn(e.to_string()))?;

        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(120))
            .build()
            .map_err(|e| ServerError::Spawn(e.to_string()))?;

        let probe_url = format!("http://127.0.0.1:{port}/");
        let deadline = Instant::now() + STARTUP_TIMEOUT;
        loop {
            if let Ok(Some(status)) = child.try_wait() {
                return Err(ServerError::Spawn(format!(
                    "whisper-server exited during startup ({status})"
                )));
            }
            if client
                .get(&probe_url)
                .header("connection", "close")
                .send()
                .is_ok()
            {
                break;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                return Err(ServerError::StartupTimeout);
            }
            std::thread::sleep(Duration::from_millis(120));
        }

        Ok(Self {
            key: ServerKey {
                server_path,
                model_path,
                backend,
            },
            port,
            child,
            client,
            last_used: Instant::now(),
        })
    }

    pub fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub fn transcribe_wav(
        &mut self,
        wav_bytes: Vec<u8>,
        language: &str,
    ) -> Result<Vec<RawWhisperSegment>, ServerError> {
        self.last_used = Instant::now();
        let url = format!("http://127.0.0.1:{}/inference", self.port);
        let file_part = Part::bytes(wav_bytes)
            .file_name("chunk.wav")
            .mime_str("audio/wav")
            .map_err(|e| ServerError::Http(e.to_string()))?;

        let lang = normalize_whisper_language(language);
        let form = Form::new()
            .part("file", file_part)
            .text("response_format", "verbose_json")
            .text("language", lang.to_owned())
            .text("translate", "false")
            .text("temperature", "0.0")
            .text("temperature_inc", "0.2");

        let response = self
            .client
            .post(&url)
            // whisper-server closes idle HTTP connections after 5s; avoid pooled dead sockets.
            .header("connection", "close")
            .multipart(form)
            .send()
            .map_err(|e| ServerError::Http(e.to_string()))?;

        if !response.status().is_success() {
            return Err(ServerError::Http(format!("HTTP {}", response.status())));
        }

        let body = response
            .text()
            .map_err(|e| ServerError::Parse(e.to_string()))?;
        parse_verbose_json(&body)
    }
}

impl Drop for WhisperServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn parse_verbose_json(body: &str) -> Result<Vec<RawWhisperSegment>, ServerError> {
    let parsed: VerboseResponse =
        serde_json::from_str(body).map_err(|e| ServerError::Parse(e.to_string()))?;

    if let Some(segments) = parsed.segments {
        let mapped = segments
            .into_iter()
            .filter_map(|seg| {
                let text = seg.text?.trim().to_owned();
                if text.is_empty() {
                    return None;
                }
                let start_ms = (seg.start.unwrap_or(0.0).max(0.0) * 1_000.0).round() as u64;
                let end_ms = (seg.end.unwrap_or(0.0).max(0.0) * 1_000.0).round() as u64;
                Some(RawWhisperSegment {
                    start_ms,
                    end_ms: end_ms.max(start_ms),
                    text,
                    no_speech_prob: seg.no_speech_prob.unwrap_or(0.0),
                })
            })
            .collect::<Vec<_>>();
        return Ok(mapped);
    }

    if let Some(text) = parsed.text {
        let trimmed = text.trim().to_owned();
        if !trimmed.is_empty() {
            return Ok(vec![RawWhisperSegment {
                start_ms: 0,
                end_ms: 0,
                text: trimmed,
                no_speech_prob: 0.0,
            }]);
        }
    }

    Ok(Vec::new())
}

#[derive(Clone, Default)]
pub struct WhisperServerManager {
    inner: Arc<Mutex<Option<WhisperServer>>>,
}

impl WhisperServerManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn transcribe_wav(
        &self,
        server_path: &Path,
        model_path: &Path,
        backend: BackendMode,
        wav_bytes: Vec<u8>,
        language: &str,
    ) -> Result<Vec<RawWhisperSegment>, ServerError> {
        let desired_key = ServerKey {
            server_path: server_path.to_path_buf(),
            model_path: model_path.to_path_buf(),
            backend,
        };
        let mut guard = self.inner.lock().unwrap();
        let needs_spawn = match guard.as_mut() {
            Some(server) => server.key != desired_key || !server.is_alive(),
            None => true,
        };
        if needs_spawn {
            *guard = None;
            let server =
                WhisperServer::spawn(server_path.to_path_buf(), model_path.to_path_buf(), backend)?;
            *guard = Some(server);
        }
        guard
            .as_mut()
            .expect("server initialized")
            .transcribe_wav(wav_bytes, language)
    }

    pub fn stop_if_idle(&self) {
        let mut guard = self.inner.lock().unwrap();
        if let Some(server) = guard.as_ref() {
            if server.last_used.elapsed() >= IDLE_SHUTDOWN_TIMEOUT {
                *guard = None;
            }
        }
    }

    pub fn stop(&self) {
        *self.inner.lock().unwrap() = None;
    }
}

fn normalize_whisper_language(language: &str) -> &str {
    let trimmed = language.trim();
    if trimmed.is_empty() {
        "auto"
    } else {
        trimmed
    }
}

fn pick_free_port() -> std::io::Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    Ok(listener.local_addr()?.port())
}

fn recommended_threads(backend: BackendMode) -> usize {
    let cpus = std::thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(4);
    match backend {
        // When Metal/CUDA handles inference, reserve host cores for live audio and macOS UI.
        BackendMode::Cpu => cpus.saturating_sub(2).clamp(2, 6),
        BackendMode::Auto | BackendMode::Cuda | BackendMode::Metal => (cpus / 2).clamp(2, 4),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_whisper_language_with_auto_default() {
        assert_eq!(normalize_whisper_language(""), "auto");
        assert_eq!(normalize_whisper_language("   "), "auto");
        assert_eq!(normalize_whisper_language("auto"), "auto");
        assert_eq!(normalize_whisper_language("ru"), "ru");
        assert_eq!(normalize_whisper_language(" en "), "en");
    }

    #[test]
    fn keeps_recommended_threads_bounded() {
        assert!((2..=4).contains(&recommended_threads(BackendMode::Auto)));
        assert!((2..=4).contains(&recommended_threads(BackendMode::Metal)));
        assert!((2..=6).contains(&recommended_threads(BackendMode::Cpu)));
    }

    #[test]
    fn parses_verbose_json_segments_and_fallback_text() {
        let json = r#"{"text":"hello world","segments":[{"start":0.12,"end":1.45,"text":" hello ","no_speech_prob":0.04}]}"#;
        let segs = parse_verbose_json(json).unwrap();
        assert_eq!(segs.len(), 1);
        assert_eq!(segs[0].start_ms, 120);
        assert_eq!(segs[0].end_ms, 1450);
        assert_eq!(segs[0].text, "hello");

        let fallback = parse_verbose_json(r#"{"text":"fallback only"}"#).unwrap();
        assert_eq!(fallback.len(), 1);
        assert_eq!(fallback[0].text, "fallback only");
    }
}

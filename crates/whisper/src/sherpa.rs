use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::Deserialize;

use crate::server::ServerError;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SherpaModelKind {
    GigaAmCtc {
        model_path: PathBuf,
        tokens_path: PathBuf,
    },
    GigaAmRnnt {
        encoder_path: PathBuf,
        decoder_path: PathBuf,
        joiner_path: PathBuf,
        tokens_path: PathBuf,
    },
}

#[derive(Deserialize)]
struct SherpaOutputLine {
    text: Option<String>,
}

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn create() -> Result<Self, ServerError> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!("voxi-sherpa-{}-{nanos}-{seq}", std::process::id()));
        fs::create_dir_all(&dir).map_err(|e| ServerError::Spawn(e.to_string()))?;
        Ok(Self { path: dir })
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Ensures dynamic libraries bundled next to `sherpa-onnx-offline` (`bin/`, `../lib/`) resolve.
pub fn configure_sherpa_library_env(cmd: &mut Command, binary_path: &Path) {
    let Some(bin_dir) = binary_path.parent() else {
        return;
    };
    let mut dirs = vec![bin_dir.to_path_buf()];
    if let Some(parent) = bin_dir.parent() {
        let lib_dir = parent.join("lib");
        if lib_dir.is_dir() {
            dirs.push(lib_dir);
        }
    }

    let env_key = if cfg!(target_os = "macos") {
        "DYLD_LIBRARY_PATH"
    } else if cfg!(windows) {
        "PATH"
    } else {
        "LD_LIBRARY_PATH"
    };

    let mut all_paths = dirs;
    if let Some(existing) = env::var_os(env_key) {
        all_paths.extend(env::split_paths(&existing));
    }
    if let Ok(joined) = env::join_paths(all_paths) {
        cmd.env(env_key, joined);
    }
}

/// Parses one JSON object per WAV output line (`{"text":"..."}`) emitted on stdout by `sherpa-onnx-offline`.
pub fn parse_sherpa_stdout(stdout: &str) -> Result<Vec<String>, ServerError> {
    let mut results = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let parsed: SherpaOutputLine = serde_json::from_str(trimmed)
            .map_err(|e| ServerError::Parse(format!("invalid sherpa-onnx output: {e}")))?;
        results.push(parsed.text.unwrap_or_default().trim().to_owned());
    }
    Ok(results)
}

/// Runs a batch of 16 kHz mono WAV segments through `sherpa-onnx-offline`.
pub fn transcribe_wav_batch(
    binary_path: &Path,
    model: &SherpaModelKind,
    wav_chunks: &[Vec<u8>],
    threads: usize,
) -> Result<Vec<String>, ServerError> {
    if wav_chunks.is_empty() {
        return Ok(Vec::new());
    }

    let tmp = TempDirGuard::create()?;
    let mut wav_paths = Vec::with_capacity(wav_chunks.len());
    for (idx, bytes) in wav_chunks.iter().enumerate() {
        let path = tmp.path.join(format!("seg_{idx:04}.wav"));
        fs::write(&path, bytes).map_err(|e| ServerError::Spawn(e.to_string()))?;
        wav_paths.push(path);
    }

    let mut cmd = Command::new(binary_path);
    configure_sherpa_library_env(&mut cmd, binary_path);
    cmd.arg("--decoding-method=greedy_search")
        .arg(format!("--num-threads={}", threads.clamp(1, 8)));

    match model {
        SherpaModelKind::GigaAmCtc {
            model_path,
            tokens_path,
        } => {
            cmd.arg(format!("--nemo-ctc-model={}", model_path.display()))
                .arg(format!("--tokens={}", tokens_path.display()));
        }
        SherpaModelKind::GigaAmRnnt {
            encoder_path,
            decoder_path,
            joiner_path,
            tokens_path,
        } => {
            cmd.arg(format!("--encoder={}", encoder_path.display()))
                .arg(format!("--decoder={}", decoder_path.display()))
                .arg(format!("--joiner={}", joiner_path.display()))
                .arg(format!("--tokens={}", tokens_path.display()))
                .arg("--model-type=nemo_transducer");
        }
    }

    for wav_path in &wav_paths {
        cmd.arg(wav_path);
    }

    cmd.stdin(Stdio::null());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let output = cmd
        .output()
        .map_err(|e| ServerError::Spawn(format!("failed to launch sherpa-onnx-offline: {e}")))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let tail: String = stderr
            .lines()
            .rev()
            .take(5)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join(" | ");
        return Err(ServerError::Spawn(format!(
            "sherpa-onnx-offline exited with {}: {}",
            output.status,
            tail.trim()
        )));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed = parse_sherpa_stdout(&stdout)?;
    if parsed.len() != wav_chunks.len() {
        return Err(ServerError::Parse(format!(
            "sherpa-onnx-offline returned {} lines for {} audio chunks",
            parsed.len(),
            wav_chunks.len()
        )));
    }

    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sherpa_json_lines_and_ignores_blanks() {
        let out = "\n{\"text\": \" Привет, как дела с деплоем? \"}\n\n{\"text\": \"\"}\n{\"text\": \"Всё готово.\"}\n";
        let parsed = parse_sherpa_stdout(out).unwrap();
        assert_eq!(
            parsed,
            vec![
                "Привет, как дела с деплоем?".to_owned(),
                "".to_owned(),
                "Всё готово.".to_owned(),
            ]
        );
    }

    #[test]
    fn rejects_invalid_sherpa_stdout_json() {
        let err = parse_sherpa_stdout("not-json").unwrap_err();
        assert!(matches!(err, ServerError::Parse(_)));
    }
}

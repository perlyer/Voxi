use std::{
    env, fs,
    io::{self, Write},
    net::TcpListener,
    path::{Component, Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

const WHISPER_CPP_RELEASE: &str = "b5454";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelId {
    Base,
    Small,
    LargeV3Turbo,
}

impl ModelId {
    pub const ALL: [Self; 3] = [Self::Base, Self::Small, Self::LargeV3Turbo];

    pub fn spec(self) -> ModelSpec {
        match self {
            Self::Base => ModelSpec {
                id: Self::Base,
                file_name: "ggml-base.bin",
                size_mb: 148,
                sha256: "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe",
                display_name: "Base",
                description: "Fastest on any CPU (~148 MB)",
            },
            Self::Small => ModelSpec {
                id: Self::Small,
                file_name: "ggml-small.bin",
                size_mb: 488,
                sha256: "1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b",
                display_name: "Small",
                description: "Balanced speed and accuracy (~488 MB)",
            },
            Self::LargeV3Turbo => ModelSpec {
                id: Self::LargeV3Turbo,
                file_name: "ggml-large-v3-turbo-q5_0.bin",
                size_mb: 574,
                sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
                display_name: "Large v3 Turbo",
                description: "Best accuracy for Metal / CUDA (~574 MB)",
            },
        }
    }

    pub fn download_url(self) -> String {
        format!(
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/{}",
            self.spec().file_name
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct ModelSpec {
    pub id: ModelId,
    pub file_name: &'static str,
    pub size_mb: u64,
    pub sha256: &'static str,
    pub display_name: &'static str,
    pub description: &'static str,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackendMode {
    #[default]
    Auto,
    Cpu,
    Cuda,
    Metal,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowsEngineKind {
    Cpu,
    Cuda,
}

impl WindowsEngineKind {
    pub fn asset_info(self) -> (&'static str, &'static str, u64) {
        match self {
            Self::Cpu => (
                "whisper-bin-x64.zip",
                "6ba69e3482d7826214f90a6a9c84ca07782aec1e1d0c6a7c30c994fd5d816ccb",
                9,
            ),
            Self::Cuda => (
                "whisper-bin-win-cuda-12.4.0-x64.zip",
                "afef0b881c500958921c3f5523b50e59ee2ec9b6f5cbd25b324c51ed308a957a",
                685,
            ),
        }
    }

    pub fn download_url(self) -> String {
        let (file, _, _) = self.asset_info();
        format!("https://github.com/ggml-org/whisper.cpp/releases/download/{WHISPER_CPP_RELEASE}/{file}")
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct DownloadProgress {
    pub item: String,
    pub received_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PreflightIssue {
    pub id: String,
    pub fatal: bool,
    pub message: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PreflightReport {
    pub platform: String,
    pub server_path: Option<String>,
    pub can_auto_download_engine: bool,
    pub issues: Vec<PreflightIssue>,
}

#[derive(Debug)]
pub enum AssetError {
    Io(io::Error),
    Network(String),
    ChecksumMismatch { expected: String, actual: String },
    Cancelled,
    Archive(String),
}

impl std::fmt::Display for AssetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(err) => write!(f, "I/O error: {err}"),
            Self::Network(msg) => write!(f, "network error: {msg}"),
            Self::ChecksumMismatch { expected, actual } => {
                write!(f, "SHA-256 mismatch: expected {expected}, got {actual}")
            }
            Self::Cancelled => f.write_str("download cancelled"),
            Self::Archive(msg) => write!(f, "archive extraction error: {msg}"),
        }
    }
}

impl std::error::Error for AssetError {}

impl From<io::Error> for AssetError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

#[derive(Clone, Debug)]
pub struct WhisperAssets {
    root: PathBuf,
}

impl WhisperAssets {
    pub fn new(root: impl AsRef<Path>) -> Self {
        Self {
            root: root.as_ref().to_path_buf(),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn models_dir(&self) -> PathBuf {
        self.root.join("models")
    }

    pub fn model_path(&self, model: ModelId) -> PathBuf {
        self.models_dir().join(model.spec().file_name)
    }

    pub fn has_model(&self, model: ModelId) -> bool {
        let path = self.model_path(model);
        fs::metadata(&path).is_ok_and(|meta| meta.is_file() && meta.len() > 0)
    }

    pub fn installed_models(&self) -> Vec<ModelId> {
        ModelId::ALL
            .into_iter()
            .filter(|&m| self.has_model(m))
            .collect()
    }

    pub fn find_server_binary(
        &self,
        backend: BackendMode,
        custom_path: Option<&str>,
    ) -> Option<PathBuf> {
        if let Some(custom) = custom_path.map(str::trim).filter(|s| !s.is_empty()) {
            let candidate = PathBuf::from(custom);
            if is_executable(&candidate) {
                return Some(candidate);
            }
        }

        let binary_name = server_binary_name();

        if cfg!(windows) {
            let order = match backend {
                BackendMode::Cuda => vec!["cuda", "cpu"],
                BackendMode::Cpu => vec!["cpu"],
                _ => vec!["cuda", "cpu"],
            };
            for sub in order {
                if let Some(found) =
                    find_file_recursive(&self.root.join("engine").join(sub), binary_name)
                {
                    if is_executable(&found) {
                        return Some(found);
                    }
                }
            }
        } else {
            let local_dirs = [
                self.root.join("engine").join("metal"),
                self.root.join("engine").join("bin"),
                self.root.join("engine"),
            ];
            for dir in local_dirs {
                let candidate = dir.join(binary_name);
                if is_executable(&candidate) {
                    return Some(candidate);
                }
            }
        }

        if let Some(path_var) = env::var_os("PATH") {
            for dir in env::split_paths(&path_var) {
                if !dir.is_absolute() {
                    continue;
                }
                let candidate = dir.join(binary_name);
                if is_executable(&candidate) {
                    return Some(candidate);
                }
            }
        }

        for dir in standard_platform_bin_dirs() {
            let candidate = dir.join(binary_name);
            if is_executable(&candidate) {
                return Some(candidate);
            }
        }

        None
    }

    pub fn run_preflight(
        &self,
        backend: BackendMode,
        custom_path: Option<&str>,
    ) -> PreflightReport {
        let mut issues = Vec::new();

        if TcpListener::bind("127.0.0.1:0").is_err() {
            issues.push(PreflightIssue {
                id: "loopback_port".to_owned(),
                fatal: true,
                message: "Cannot bind local loopback port on 127.0.0.1. Check firewall or security software."
                    .to_owned(),
            });
        }

        #[cfg(windows)]
        {
            let sys32 = env::var_os("SystemRoot")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
                .join("System32");
            let missing_vc = ["vcruntime140.dll", "msvcp140.dll", "vcomp140.dll"]
                .into_iter()
                .filter(|dll| !sys32.join(dll).exists())
                .collect::<Vec<_>>();
            if !missing_vc.is_empty() {
                issues.push(PreflightIssue {
                    id: "vcredist".to_owned(),
                    fatal: false,
                    message: format!(
                        "Microsoft Visual C++ Redistributable 2015-2022 (x64) appears missing ({}).",
                        missing_vc.join(", ")
                    ),
                });
            }
        }

        let server_path = self.find_server_binary(backend, custom_path);
        match &server_path {
            None => {
                issues.push(PreflightIssue {
                    id: "missing_server".to_owned(),
                    fatal: true,
                    message: missing_server_hint().to_owned(),
                });
            }
            Some(path) => {
                if let Err(reason) = probe_server_help(path) {
                    issues.push(PreflightIssue {
                        id: "server_probe_failed".to_owned(),
                        fatal: true,
                        message: format!("whisper-server failed startup probe: {reason}"),
                    });
                }
            }
        }

        PreflightReport {
            platform: env::consts::OS.to_owned(),
            server_path: server_path.map(|p| p.display().to_string()),
            can_auto_download_engine: cfg!(windows),
            issues,
        }
    }

    pub async fn download_model<F>(
        &self,
        model: ModelId,
        cancel: Arc<AtomicBool>,
        mut on_progress: F,
    ) -> Result<PathBuf, AssetError>
    where
        F: FnMut(DownloadProgress),
    {
        fs::create_dir_all(self.models_dir())?;
        let spec = model.spec();
        let target = self.model_path(model);
        let url = model.download_url();
        download_verified_file(
            &url,
            &target,
            spec.sha256,
            spec.display_name,
            cancel,
            &mut on_progress,
        )
        .await?;
        Ok(target)
    }

    pub async fn download_windows_engine<F>(
        &self,
        kind: WindowsEngineKind,
        cancel: Arc<AtomicBool>,
        mut on_progress: F,
    ) -> Result<PathBuf, AssetError>
    where
        F: FnMut(DownloadProgress),
    {
        let (file_name, expected_sha, _) = kind.asset_info();
        let sub = match kind {
            WindowsEngineKind::Cpu => "cpu",
            WindowsEngineKind::Cuda => "cuda",
        };
        let engine_root = self.root.join("engine").join(sub);
        fs::create_dir_all(&engine_root)?;
        let archive_path = self.root.join("engine").join(file_name);
        let url = kind.download_url();
        download_verified_file(
            &url,
            &archive_path,
            expected_sha,
            file_name,
            cancel,
            &mut on_progress,
        )
        .await?;
        extract_zip_safely(&archive_path, &engine_root)?;
        let _ = fs::remove_file(&archive_path);
        find_file_recursive(&engine_root, server_binary_name()).ok_or_else(|| {
            AssetError::Archive("whisper-server binary not found in archive".to_owned())
        })
    }
}

async fn download_verified_file<F>(
    url: &str,
    target: &Path,
    expected_sha256: &str,
    item_label: &str,
    cancel: Arc<AtomicBool>,
    on_progress: &mut F,
) -> Result<(), AssetError>
where
    F: FnMut(DownloadProgress),
{
    let part = target.with_extension("part");
    let _ = fs::remove_file(&part);

    let client = reqwest::Client::builder()
        .user_agent("Voxi/0.1")
        .build()
        .map_err(|e| AssetError::Network(e.to_string()))?;

    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|e| AssetError::Network(e.to_string()))?;

    if !response.status().is_success() {
        return Err(AssetError::Network(format!("HTTP {}", response.status())));
    }

    let total_bytes = response.content_length().unwrap_or(0);
    let mut file = tokio::fs::File::create(&part).await?;
    let mut hasher = Sha256::new();
    let mut received_bytes = 0_u64;

    loop {
        if cancel.load(Ordering::Acquire) {
            drop(file);
            let _ = fs::remove_file(&part);
            return Err(AssetError::Cancelled);
        }
        match response
            .chunk()
            .await
            .map_err(|e| AssetError::Network(e.to_string()))?
        {
            Some(chunk) => {
                file.write_all(&chunk).await?;
                hasher.update(&chunk);
                received_bytes += chunk.len() as u64;
                on_progress(DownloadProgress {
                    item: item_label.to_owned(),
                    received_bytes,
                    total_bytes,
                });
            }
            None => break,
        }
    }

    file.flush().await?;
    drop(file);

    let actual_sha = format!("{:x}", hasher.finalize());
    if actual_sha != expected_sha256 {
        let _ = fs::remove_file(&part);
        return Err(AssetError::ChecksumMismatch {
            expected: expected_sha256.to_owned(),
            actual: actual_sha,
        });
    }

    if target.exists() {
        let _ = fs::remove_file(target);
    }
    fs::rename(&part, target)?;
    Ok(())
}

pub fn extract_zip_safely(archive_path: &Path, dest_dir: &Path) -> Result<(), AssetError> {
    let file = fs::File::open(archive_path)?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| AssetError::Archive(e.to_string()))?;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| AssetError::Archive(e.to_string()))?;
        let rel = entry
            .enclosed_name()
            .ok_or_else(|| AssetError::Archive("unsafe path in zip archive".to_owned()))?;
        if rel.components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        }) {
            return Err(AssetError::Archive("path traversal rejected".to_owned()));
        }
        let out_path = dest_dir.join(rel);
        if entry.is_dir() {
            fs::create_dir_all(&out_path)?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut out = fs::File::create(&out_path)?;
            io::copy(&mut entry, &mut out)?;
            out.flush()?;
        }
    }
    Ok(())
}

fn server_binary_name() -> &'static str {
    if cfg!(windows) {
        "whisper-server.exe"
    } else {
        "whisper-server"
    }
}

fn standard_platform_bin_dirs() -> Vec<PathBuf> {
    if cfg!(target_os = "macos") {
        vec![
            PathBuf::from("/opt/homebrew/bin"),
            PathBuf::from("/usr/local/bin"),
        ]
    } else if cfg!(target_os = "linux") {
        let mut dirs = vec![PathBuf::from("/usr/local/bin"), PathBuf::from("/usr/bin")];
        if let Some(home) = env::var_os("HOME") {
            dirs.push(PathBuf::from(home).join(".local/bin"));
        }
        dirs
    } else {
        Vec::new()
    }
}

fn missing_server_hint() -> &'static str {
    if cfg!(target_os = "macos") {
        "whisper-server not found. Install via Homebrew: `brew install whisper-cpp`, or specify its path in Settings."
    } else if cfg!(windows) {
        "whisper-server.exe not found. Click 'Download Whisper Engine' in Settings."
    } else {
        "whisper-server not found. Install whisper.cpp and ensure `whisper-server` is in PATH (or set its path in Settings)."
    }
}

fn probe_server_help(path: &Path) -> Result<(), String> {
    let output = Command::new(path)
        .arg("--help")
        .output()
        .map_err(|e| e.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let code = output
            .status
            .code()
            .map_or_else(|| "signal".to_owned(), |c| c.to_string());
        Err(format!("exit {code} {}", stderr.trim()))
    }
}

fn is_executable(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && (meta.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        meta.is_file()
    }
}

fn find_file_recursive(dir: &Path, target_name: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_file_recursive(&path, target_name) {
                return Some(found);
            }
        } else if path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case(target_name))
        {
            return Some(path);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_catalog_has_valid_64_char_sha256_hashes() {
        for model in ModelId::ALL {
            let spec = model.spec();
            assert_eq!(spec.sha256.len(), 64);
            assert!(spec.sha256.chars().all(|c| c.is_ascii_hexdigit()));
            assert!(model.download_url().starts_with("https://huggingface.co/"));
        }
    }

    #[test]
    fn finds_installed_models_only_when_non_empty() {
        let tmp = tempfile::tempdir().unwrap();
        let assets = WhisperAssets::new(tmp.path());
        assert!(assets.installed_models().is_empty());

        fs::create_dir_all(assets.models_dir()).unwrap();
        fs::write(assets.model_path(ModelId::Base), b"ggml").unwrap();
        fs::write(assets.model_path(ModelId::Small), b"").unwrap();

        assert_eq!(assets.installed_models(), vec![ModelId::Base]);
    }

    #[test]
    fn zip_slip_entries_are_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        let zip_path = tmp.path().join("evil.zip");
        {
            let file = fs::File::create(&zip_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let opts = zip::write::SimpleFileOptions::default();
            writer.start_file("../escape.txt", opts).unwrap();
            writer.write_all(b"nope").unwrap();
            writer.finish().unwrap();
        }
        let dest = tmp.path().join("out");
        fs::create_dir_all(&dest).unwrap();
        assert!(extract_zip_safely(&zip_path, &dest).is_err());
    }
}

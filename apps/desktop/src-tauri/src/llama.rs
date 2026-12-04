use std::{
    collections::HashSet,
    fs::{self, File},
    io::{Read, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    thread,
    time::{Duration, Instant},
};

use serde::Serialize;
use voxi_whisper::BackendMode;

const HEALTH_POLL_INTERVAL: Duration = Duration::from_millis(250);
const STARTUP_TIMEOUT: Duration = Duration::from_secs(45);
const DOWNLOAD_CHUNK_BYTES: usize = 64 * 1024;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct LlamaCatalogModel {
    pub id: &'static str,
    pub name: &'static str,
    pub filename: &'static str,
    pub url: &'static str,
    pub size_mb: u64,
    pub summary: &'static str,
}

pub const LLAMA_CATALOG: &[LlamaCatalogModel] = &[
    LlamaCatalogModel {
        id: "qwen3_4b",
        name: "Qwen3 4B (Q4_K_M)",
        filename: "Qwen3-4B-Q4_K_M.gguf",
        url: "https://huggingface.co/Qwen/Qwen3-4B-GGUF/resolve/main/Qwen3-4B-Q4_K_M.gguf",
        size_mb: 2381,
        summary: "Быстрая и компактная модель (RU / EN)",
    },
    LlamaCatalogModel {
        id: "qwen3_8b",
        name: "Qwen3 8B (Q4_K_M)",
        filename: "Qwen3-8B-Q4_K_M.gguf",
        url: "https://huggingface.co/Qwen/Qwen3-8B-GGUF/resolve/main/Qwen3-8B-Q4_K_M.gguf",
        size_mb: 4794,
        summary: "Высокое качество анализа длинных созвонов",
    },
    LlamaCatalogModel {
        id: "gemma3_4b",
        name: "Gemma 3 4B IT (Q4_K_M)",
        filename: "google_gemma-3-4b-it-Q4_K_M.gguf",
        url: "https://huggingface.co/bartowski/google_gemma-3-4b-it-GGUF/resolve/main/google_gemma-3-4b-it-Q4_K_M.gguf",
        size_mb: 2374,
        summary: "Компактная мультиязычная модель от Google",
    },
];

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct InstalledGgufModel {
    pub name: String,
    pub path: String,
    pub size_bytes: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct LlamaStatusView {
    pub server_found: bool,
    pub server_path: Option<String>,
    pub running: bool,
    pub active_model_path: Option<String>,
    pub active_model_name: Option<String>,
    pub base_url: Option<String>,
    pub installed_models: Vec<InstalledGgufModel>,
    pub catalog: Vec<LlamaCatalogModel>,
    pub last_error: Option<String>,
}

struct RunningLlama {
    model_path: PathBuf,
    base_url: String,
    child: Child,
}

#[derive(Default)]
struct LlamaManagerState {
    running: Option<RunningLlama>,
    last_error: Option<String>,
}

#[derive(Default)]
pub struct LlamaServerManager {
    state: Mutex<LlamaManagerState>,
}

impl LlamaServerManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn start(
        &self,
        server_path: &Path,
        model_path: &Path,
        backend: BackendMode,
    ) -> Result<String, String> {
        if !server_path.is_file() {
            return Err(format!(
                "llama-server binary not found at {}",
                server_path.display()
            ));
        }
        if !model_path.is_file() {
            return Err(format!("GGUF model not found at {}", model_path.display()));
        }

        {
            let mut guard = self.state.lock().unwrap();
            guard.last_error = None;
            if let Some(active) = guard.running.as_mut() {
                let alive = matches!(active.child.try_wait(), Ok(None));
                if alive && active.model_path == model_path {
                    return Ok(active.base_url.clone());
                }
                let _ = active.child.kill();
                let _ = active.child.wait();
                guard.running = None;
            }
        }

        let port = pick_free_port().map_err(|e| format!("Failed to pick llama port: {e}"))?;
        let mut cmd = Command::new(server_path);
        cmd.arg("--host")
            .arg("127.0.0.1")
            .arg("--port")
            .arg(port.to_string())
            .arg("-m")
            .arg(model_path)
            .arg("-c")
            .arg("8192")
            .arg("--jinja")
            .arg("-ngl")
            .arg(if backend == BackendMode::Cpu {
                "0"
            } else {
                "99"
            })
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(err) => {
                let msg = format!("Failed to start llama-server: {err}");
                self.state.lock().unwrap().last_error = Some(msg.clone());
                return Err(msg);
            }
        };

        let health_url = format!("http://127.0.0.1:{port}/health");
        let base_url = format!("http://127.0.0.1:{port}/v1");
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(2))
            .build()
            .map_err(|e| e.to_string())?;

        let deadline = Instant::now() + STARTUP_TIMEOUT;
        while Instant::now() < deadline {
            if let Ok(Some(exit)) = child.try_wait() {
                let msg = format!("llama-server exited during startup ({exit})");
                self.state.lock().unwrap().last_error = Some(msg.clone());
                return Err(msg);
            }
            if let Ok(resp) = client.get(&health_url).send() {
                if resp.status().is_success() {
                    let mut guard = self.state.lock().unwrap();
                    guard.running = Some(RunningLlama {
                        model_path: model_path.to_path_buf(),
                        base_url: base_url.clone(),
                        child,
                    });
                    guard.last_error = None;
                    return Ok(base_url);
                }
            }
            thread::sleep(HEALTH_POLL_INTERVAL);
        }

        let _ = child.kill();
        let _ = child.wait();
        let msg = "Timed out waiting for llama-server /health".to_owned();
        self.state.lock().unwrap().last_error = Some(msg.clone());
        Err(msg)
    }

    pub fn stop(&self) {
        let mut guard = self.state.lock().unwrap();
        if let Some(mut active) = guard.running.take() {
            let _ = active.child.kill();
            let _ = active.child.wait();
        }
        guard.last_error = None;
    }

    pub fn shutdown(&self) {
        self.stop();
    }

    pub fn running_base_url(&self) -> Option<String> {
        let mut guard = self.state.lock().unwrap();
        let active = guard.running.as_mut()?;
        match active.child.try_wait() {
            Ok(None) => Some(active.base_url.clone()),
            _ => {
                guard.running = None;
                None
            }
        }
    }

    pub fn status(
        &self,
        data_root: &Path,
        extra_gguf: Option<&str>,
        server_path: Option<&Path>,
    ) -> LlamaStatusView {
        let mut guard = self.state.lock().unwrap();
        if let Some(active) = guard.running.as_mut() {
            match active.child.try_wait() {
                Ok(None) => {}
                Ok(Some(code)) => {
                    guard.last_error = Some(format!("llama-server stopped unexpectedly ({code})"));
                    guard.running = None;
                }
                Err(err) => {
                    guard.last_error = Some(format!("llama-server status check failed: {err}"));
                    guard.running = None;
                }
            }
        }

        let (running, active_model_path, active_model_name, base_url) = match &guard.running {
            Some(active) => {
                let name = active
                    .model_path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .map(str::to_owned);
                (
                    true,
                    Some(active.model_path.to_string_lossy().into_owned()),
                    name,
                    Some(active.base_url.clone()),
                )
            }
            None => (false, None, None, None),
        };

        LlamaStatusView {
            server_found: server_path.is_some(),
            server_path: server_path.map(|p| p.to_string_lossy().into_owned()),
            running,
            active_model_path,
            active_model_name,
            base_url,
            installed_models: list_installed_gguf_models(data_root, extra_gguf),
            catalog: LLAMA_CATALOG.to_vec(),
            last_error: guard.last_error.clone(),
        }
    }
}

pub fn llama_models_dir(data_root: &Path) -> PathBuf {
    data_root.join("llama").join("models")
}

pub fn find_llama_server_binary(data_root: &Path, custom_path: Option<&str>) -> Option<PathBuf> {
    let bin = if cfg!(windows) {
        "llama-server.exe"
    } else {
        "llama-server"
    };

    if let Some(custom) = custom_path.map(str::trim).filter(|s| !s.is_empty()) {
        let path = PathBuf::from(custom);
        if path.is_file() {
            return Some(path);
        }
    }

    let local_bin = data_root.join("llama").join(bin);
    if local_bin.is_file() {
        return Some(local_bin);
    }

    for candidate in [
        "/opt/homebrew/bin/llama-server",
        "/usr/local/bin/llama-server",
    ] {
        let path = PathBuf::from(candidate);
        if path.is_file() {
            return Some(path);
        }
    }

    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(bin);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    None
}

pub fn list_installed_gguf_models(
    data_root: &Path,
    extra_path: Option<&str>,
) -> Vec<InstalledGgufModel> {
    let mut seen = HashSet::new();
    let mut items = Vec::new();

    let dir = llama_models_dir(data_root);
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if is_valid_gguf(&path) {
                let canon = path.to_string_lossy().into_owned();
                if seen.insert(canon.clone()) {
                    let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
                    let name = path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("model")
                        .to_owned();
                    items.push(InstalledGgufModel {
                        name,
                        path: canon,
                        size_bytes,
                    });
                }
            }
        }
    }

    if let Some(raw) = extra_path.map(str::trim).filter(|s| !s.is_empty()) {
        let extra = PathBuf::from(raw);
        if is_valid_gguf(&extra) {
            let canon = extra.to_string_lossy().into_owned();
            if seen.insert(canon.clone()) {
                let size_bytes = fs::metadata(&extra).map(|m| m.len()).unwrap_or(0);
                let name = extra
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("custom-gguf")
                    .to_owned();
                items.push(InstalledGgufModel {
                    name,
                    path: canon,
                    size_bytes,
                });
            }
        }
    }

    items.sort_by_key(|a| a.name.to_lowercase());
    items
}

pub fn download_gguf_model<F>(
    data_root: &Path,
    model_id: &str,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> Result<PathBuf, String>
where
    F: FnMut(u64, u64),
{
    let entry = LLAMA_CATALOG
        .iter()
        .find(|m| m.id == model_id)
        .ok_or_else(|| format!("Unknown GGUF model id: {model_id}"))?;

    let dir = llama_models_dir(data_root);
    fs::create_dir_all(&dir).map_err(|e| format!("Failed to create GGUF directory: {e}"))?;
    let final_path = dir.join(entry.filename);
    if final_path.is_file() && fs::metadata(&final_path).map(|m| m.len()).unwrap_or(0) > 0 {
        let len = fs::metadata(&final_path).map(|m| m.len()).unwrap_or(0);
        on_progress(len, len);
        return Ok(final_path);
    }

    let client = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| format!("Failed to initialize HTTP client: {e}"))?;

    let mut resp = client
        .get(entry.url)
        .send()
        .map_err(|e| format!("Failed to download {}: {e}", entry.name))?;
    if !resp.status().is_success() {
        return Err(format!(
            "Failed to download {}: HTTP {}",
            entry.name,
            resp.status()
        ));
    }

    let total_bytes = resp
        .content_length()
        .unwrap_or_else(|| entry.size_mb * 1024 * 1024);
    let tmp_path = dir.join(format!("{}.tmp", entry.filename));
    let mut file = File::create(&tmp_path).map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; DOWNLOAD_CHUNK_BYTES];
    let mut received: u64 = 0;

    loop {
        if cancel.load(Ordering::Acquire) {
            drop(file);
            let _ = fs::remove_file(&tmp_path);
            return Err("Download canceled".to_owned());
        }
        let n = resp.read(&mut buf).map_err(|e| {
            let _ = fs::remove_file(&tmp_path);
            format!("Download interrupted: {e}")
        })?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| {
            let _ = fs::remove_file(&tmp_path);
            e.to_string()
        })?;
        received = received.saturating_add(n as u64);
        on_progress(received, total_bytes.max(received));
    }

    file.flush().map_err(|e| e.to_string())?;
    drop(file);
    fs::rename(&tmp_path, &final_path).map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        e.to_string()
    })?;
    Ok(final_path)
}

fn is_valid_gguf(path: &Path) -> bool {
    path.is_file()
        && path
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("gguf"))
        && fs::metadata(path).map(|m| m.len() > 0).unwrap_or(false)
}

fn pick_free_port() -> std::io::Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    Ok(listener.local_addr()?.port())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_and_installed_gguf_scanning_work_cleanly() {
        assert_eq!(LLAMA_CATALOG.len(), 3);
        for item in LLAMA_CATALOG {
            assert!(item.url.starts_with("https://"));
            assert!(item.filename.ends_with(".gguf"));
        }

        let tmp = tempfile::tempdir().unwrap();
        let models_dir = llama_models_dir(tmp.path());
        fs::create_dir_all(&models_dir).unwrap();
        fs::write(models_dir.join("Qwen3-4B-Q4_K_M.gguf"), b"gguf-bytes").unwrap();
        fs::write(models_dir.join("notes.txt"), b"ignored").unwrap();

        let extra = tmp.path().join("custom.gguf");
        fs::write(&extra, b"custom-gguf").unwrap();

        let listed = list_installed_gguf_models(tmp.path(), Some(extra.to_str().unwrap()));
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].name, "custom");
        assert_eq!(listed[1].name, "Qwen3-4B-Q4_K_M");

        let mgr = LlamaServerManager::new();
        mgr.stop();
        assert!(mgr.running_base_url().is_none());
        let st = mgr.status(tmp.path(), None, None);
        assert!(!st.running);
        assert_eq!(st.installed_models.len(), 1);
    }
}

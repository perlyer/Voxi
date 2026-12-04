use std::{
    env, fs,
    io::{self, BufReader, Write},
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

use crate::sherpa::configure_sherpa_library_env;

const WHISPER_CPP_RELEASE: &str = "b5454";
const SHERPA_ONNX_RELEASE: &str = "v2.0.3";

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AsrEngine {
    #[default]
    Whisper,
    GigaAm,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelId {
    Base,
    Small,
    LargeV3Turbo,
    PodlodkaTurboRu,
    LargeV3,
    GigaAmV3E2eRnnt,
    GigaAmV3E2eCtc,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct ModelFileSpec {
    pub file_name: &'static str,
    pub url: &'static str,
    pub size_bytes: u64,
    pub sha256: &'static str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct ModelSpec {
    pub id: ModelId,
    pub engine: AsrEngine,
    pub file_name: &'static str,
    pub size_mb: u64,
    pub sha256: &'static str,
    pub display_name: &'static str,
    pub description: &'static str,
}

const BASE_FILES: [ModelFileSpec; 1] = [ModelFileSpec {
    file_name: "ggml-base.bin",
    url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.bin",
    size_bytes: 147_951_465,
    sha256: "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe",
}];

const SMALL_FILES: [ModelFileSpec; 1] = [ModelFileSpec {
    file_name: "ggml-small.bin",
    url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small.bin",
    size_bytes: 487_601_967,
    sha256: "1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b",
}];

const LARGE_V3_TURBO_FILES: [ModelFileSpec; 1] = [ModelFileSpec {
    file_name: "ggml-large-v3-turbo-q5_0.bin",
    url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin",
    size_bytes: 574_041_195,
    sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
}];

const PODLODKA_TURBO_RU_FILES: [ModelFileSpec; 1] = [ModelFileSpec {
    file_name: "ggml-podlodka-turbo-q8_0.bin",
    url: "https://huggingface.co/evilfreelancer/whisper-podlodka-turbo-GGUF/resolve/main/ggml-podlodka-turbo-q8_0.bin",
    size_bytes: 874_188_075,
    sha256: "4f790d4b6f402815e902d95146f67b083330ea6d4b6baf7d9873c2ea1f48d930",
}];

const LARGE_V3_FILES: [ModelFileSpec; 1] = [ModelFileSpec {
    file_name: "ggml-large-v3-q5_0.bin",
    url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-q5_0.bin",
    size_bytes: 1_081_140_203,
    sha256: "d75795ecff3f83b5faa89d1900604ad8c780abd5739fae406de19f23ecd98ad1",
}];

const GIGA_AM_RNNT_FILES: [ModelFileSpec; 4] = [
    ModelFileSpec {
        file_name: "encoder.int8.onnx",
        url: "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-transducer-punct-giga-am-v3-russian-2025-12-16/resolve/main/encoder.int8.onnx",
        size_bytes: 224_570_820,
        sha256: "369f35a71bf288d3b8e0391fabd8dba5f2314088d440bca474056b7b4b6e66bf",
    },
    ModelFileSpec {
        file_name: "decoder.onnx",
        url: "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-transducer-punct-giga-am-v3-russian-2025-12-16/resolve/main/decoder.onnx",
        size_bytes: 4_600_132,
        sha256: "38fc7475443ea2a26f63211ca350f73ac50fff824ab7a3876ee2bd610c53bbc4",
    },
    ModelFileSpec {
        file_name: "joiner.onnx",
        url: "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-transducer-punct-giga-am-v3-russian-2025-12-16/resolve/main/joiner.onnx",
        size_bytes: 2_712_896,
        sha256: "602ff7017a93311aad34df1437c8d7f49911353c13d6eae7a6ee7b041339465c",
    },
    ModelFileSpec {
        file_name: "tokens.txt",
        url: "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-transducer-punct-giga-am-v3-russian-2025-12-16/resolve/main/tokens.txt",
        size_bytes: 13_354,
        sha256: "39abae20e692998290c574e606f11a9edef2902a1995463fcff63d1490cf22b7",
    },
];

const GIGA_AM_CTC_FILES: [ModelFileSpec; 2] = [
    ModelFileSpec {
        file_name: "model.int8.onnx",
        url: "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-ctc-punct-giga-am-v3-russian-2025-12-16/resolve/main/model.int8.onnx",
        size_bytes: 224_893_661,
        sha256: "d5fea8df94263c285e54b21e5774b707c707192d3bdbeffd7b1eb07fb6743b35",
    },
    ModelFileSpec {
        file_name: "tokens.txt",
        url: "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-ctc-punct-giga-am-v3-russian-2025-12-16/resolve/main/tokens.txt",
        size_bytes: 2_007,
        sha256: "142de7570b3de5b3035ce111a89c228e80e6085273731d944093ddf24fa539cd",
    },
];

impl ModelId {
    pub const ALL: [Self; 7] = [
        Self::Base,
        Self::Small,
        Self::LargeV3Turbo,
        Self::PodlodkaTurboRu,
        Self::LargeV3,
        Self::GigaAmV3E2eRnnt,
        Self::GigaAmV3E2eCtc,
    ];

    pub fn id_str(self) -> &'static str {
        match self {
            Self::Base => "base",
            Self::Small => "small",
            Self::LargeV3Turbo => "large_v3_turbo",
            Self::PodlodkaTurboRu => "podlodka_turbo_ru",
            Self::LargeV3 => "large_v3",
            Self::GigaAmV3E2eRnnt => "giga_am_v3_e2e_rnnt",
            Self::GigaAmV3E2eCtc => "giga_am_v3_e2e_ctc",
        }
    }

    pub fn from_id_str(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.id_str() == raw)
    }

    pub fn engine(self) -> AsrEngine {
        self.spec().engine
    }

    pub fn files(self) -> &'static [ModelFileSpec] {
        match self {
            Self::Base => &BASE_FILES,
            Self::Small => &SMALL_FILES,
            Self::LargeV3Turbo => &LARGE_V3_TURBO_FILES,
            Self::PodlodkaTurboRu => &PODLODKA_TURBO_RU_FILES,
            Self::LargeV3 => &LARGE_V3_FILES,
            Self::GigaAmV3E2eRnnt => &GIGA_AM_RNNT_FILES,
            Self::GigaAmV3E2eCtc => &GIGA_AM_CTC_FILES,
        }
    }

    pub fn spec(self) -> ModelSpec {
        match self {
            Self::Base => ModelSpec {
                id: Self::Base,
                engine: AsrEngine::Whisper,
                file_name: "ggml-base.bin",
                size_mb: 148,
                sha256: BASE_FILES[0].sha256,
                display_name: "Base",
                description: "Fastest on any CPU (~148 MB)",
            },
            Self::Small => ModelSpec {
                id: Self::Small,
                engine: AsrEngine::Whisper,
                file_name: "ggml-small.bin",
                size_mb: 488,
                sha256: SMALL_FILES[0].sha256,
                display_name: "Small",
                description: "Balanced speed and accuracy (~488 MB)",
            },
            Self::LargeV3Turbo => ModelSpec {
                id: Self::LargeV3Turbo,
                engine: AsrEngine::Whisper,
                file_name: "ggml-large-v3-turbo-q5_0.bin",
                size_mb: 574,
                sha256: LARGE_V3_TURBO_FILES[0].sha256,
                display_name: "Large v3 Turbo",
                description: "Best multilingual balance for Metal / CUDA (~574 MB)",
            },
            Self::PodlodkaTurboRu => ModelSpec {
                id: Self::PodlodkaTurboRu,
                engine: AsrEngine::Whisper,
                file_name: "ggml-podlodka-turbo-q8_0.bin",
                size_mb: 834,
                sha256: PODLODKA_TURBO_RU_FILES[0].sha256,
                display_name: "Podlodka Turbo RU",
                description: "Russian fine-tune of Whisper Large v3 Turbo (~834 MB)",
            },
            Self::LargeV3 => ModelSpec {
                id: Self::LargeV3,
                engine: AsrEngine::Whisper,
                file_name: "ggml-large-v3-q5_0.bin",
                size_mb: 1031,
                sha256: LARGE_V3_FILES[0].sha256,
                display_name: "Large v3",
                description: "Full Whisper Large v3 for maximum quality (~1031 MB)",
            },
            Self::GigaAmV3E2eRnnt => ModelSpec {
                id: Self::GigaAmV3E2eRnnt,
                engine: AsrEngine::GigaAm,
                file_name: "giga-am-v3-e2e-rnnt",
                size_mb: 222,
                sha256: GIGA_AM_RNNT_FILES[0].sha256,
                display_name: "GigaAM v3 RNN-T",
                description: "Sber GigaAM v3 E2E RNN-T with punctuation (~222 MB)",
            },
            Self::GigaAmV3E2eCtc => ModelSpec {
                id: Self::GigaAmV3E2eCtc,
                engine: AsrEngine::GigaAm,
                file_name: "giga-am-v3-e2e-ctc",
                size_mb: 215,
                sha256: GIGA_AM_CTC_FILES[0].sha256,
                display_name: "GigaAM v3 CTC",
                description: "Sber GigaAM v3 E2E CTC fast Russian CPU model (~215 MB)",
            },
        }
    }

    pub fn download_url(self) -> String {
        self.files()[0].url.to_owned()
    }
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
        format!(
            "https://github.com/ggml-org/whisper.cpp/releases/download/{WHISPER_CPP_RELEASE}/{file}"
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SherpaEngineAsset {
    pub file_name: &'static str,
    pub sha256: &'static str,
    pub size_mb: u64,
}

impl SherpaEngineAsset {
    pub fn download_url(self) -> String {
        format!(
            "https://github.com/k2-fsa/sherpa-onnx/releases/download/{SHERPA_ONNX_RELEASE}/{}",
            self.file_name
        )
    }
}

pub fn sherpa_engine_asset() -> Option<SherpaEngineAsset> {
    match (env::consts::OS, env::consts::ARCH) {
        ("macos", "aarch64") => Some(SherpaEngineAsset {
            file_name: "sherpa-onnx-v2.0.3-osx-arm64-shared-no-tts.tar.bz2",
            sha256: "611aee84500fbc8a1295c05c15afeefa74380602ddc1a212e8a703cfe76981fd",
            size_mb: 20,
        }),
        ("macos", _) => Some(SherpaEngineAsset {
            file_name: "sherpa-onnx-v2.0.3-osx-universal2-shared-no-tts.tar.bz2",
            sha256: "9fa9f41b28b961a32ff538ae640dd54f7e92c3c2942d1a41728f36153e747ce5",
            size_mb: 43,
        }),
        ("windows", _) => Some(SherpaEngineAsset {
            file_name: "sherpa-onnx-v2.0.3-win-x64-shared-MT-Release-no-tts.tar.bz2",
            sha256: "e1536db1fcd1dde829f3cf26dfdbf60909aee6984983f6cd16b03b1352ac43fc",
            size_mb: 30,
        }),
        ("linux", _) => Some(SherpaEngineAsset {
            file_name: "sherpa-onnx-v2.0.3-linux-x64-shared-no-tts.tar.bz2",
            sha256: "c16987540bc90cd10bab271023b2dcfb0864892b5af74cb1c9a9c7f1c4efe3af",
            size_mb: 27,
        }),
        _ => None,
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
    pub whisper_path: Option<String>,
    pub sherpa_path: Option<String>,
    pub can_auto_download_sherpa: bool,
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

    pub fn managed_whisper_engine_dir(&self) -> PathBuf {
        self.root.join("engine")
    }

    pub fn managed_sherpa_engine_dir(&self) -> PathBuf {
        self.root.join("sherpa")
    }

    pub fn model_path(&self, model: ModelId) -> PathBuf {
        self.models_dir().join(model.spec().file_name)
    }

    pub fn has_model(&self, model: ModelId) -> bool {
        let base = self.model_path(model);
        match model.engine() {
            AsrEngine::Whisper => {
                fs::metadata(&base).is_ok_and(|meta| meta.is_file() && meta.len() > 0)
            }
            AsrEngine::GigaAm => model.files().iter().all(|file| {
                fs::metadata(base.join(file.file_name))
                    .is_ok_and(|meta| meta.is_file() && meta.len() > 0)
            }),
        }
    }

    pub fn model_size_bytes(&self, model: ModelId) -> u64 {
        let path = self.model_path(model);
        if !path.exists() {
            return 0;
        }
        path_size_bytes(&path)
    }

    pub fn remove_model(&self, model: ModelId) -> io::Result<()> {
        let path = self.model_path(model);
        match model.engine() {
            AsrEngine::Whisper => {
                if path.exists() {
                    fs::remove_file(&path)?;
                }
                let part = path.with_extension("part");
                if part.exists() {
                    let _ = fs::remove_file(&part);
                }
            }
            AsrEngine::GigaAm => {
                if path.exists() {
                    fs::remove_dir_all(&path)?;
                }
            }
        }
        Ok(())
    }

    pub fn remove_managed_whisper_engine(&self) -> io::Result<()> {
        let dir = self.managed_whisper_engine_dir();
        if dir.exists() {
            fs::remove_dir_all(dir)?;
        }
        Ok(())
    }

    pub fn remove_managed_sherpa_engine(&self) -> io::Result<()> {
        let dir = self.managed_sherpa_engine_dir();
        if dir.exists() {
            fs::remove_dir_all(dir)?;
        }
        Ok(())
    }

    pub fn part_files_size_bytes(&self) -> u64 {
        collect_part_files(&self.root)
            .into_iter()
            .filter_map(|p| fs::metadata(p).ok().map(|m| m.len()))
            .sum()
    }

    pub fn remove_part_files(&self) -> io::Result<()> {
        for path in collect_part_files(&self.root) {
            if path.exists() {
                fs::remove_file(path)?;
            }
        }
        Ok(())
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

        find_in_path_or_standard_dirs(binary_name)
    }

    pub fn find_sherpa_binary(&self, custom_path: Option<&str>) -> Option<PathBuf> {
        if let Some(custom) = custom_path.map(str::trim).filter(|s| !s.is_empty()) {
            let candidate = PathBuf::from(custom);
            if is_executable(&candidate) {
                return Some(candidate);
            }
        }

        let binary_name = sherpa_binary_name();
        if let Some(found) = find_file_recursive(&self.managed_sherpa_engine_dir(), binary_name) {
            if is_executable(&found) {
                return Some(found);
            }
        }

        find_in_path_or_standard_dirs(binary_name)
    }

    pub fn run_preflight(
        &self,
        engine: AsrEngine,
        backend: BackendMode,
        custom_whisper_path: Option<&str>,
        custom_sherpa_path: Option<&str>,
    ) -> PreflightReport {
        let mut issues = Vec::new();

        if engine == AsrEngine::Whisper && TcpListener::bind("127.0.0.1:0").is_err() {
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

        let whisper_path = self.find_server_binary(backend, custom_whisper_path);
        let sherpa_path = self.find_sherpa_binary(custom_sherpa_path);
        let can_auto_download_sherpa = sherpa_engine_asset().is_some();

        let active_path = match engine {
            AsrEngine::Whisper => {
                match &whisper_path {
                    None => issues.push(PreflightIssue {
                        id: "missing_server".to_owned(),
                        fatal: true,
                        message: missing_server_hint().to_owned(),
                    }),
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
                whisper_path.clone()
            }
            AsrEngine::GigaAm => {
                match &sherpa_path {
                    None => issues.push(PreflightIssue {
                        id: "missing_sherpa".to_owned(),
                        fatal: true,
                        message: missing_sherpa_hint().to_owned(),
                    }),
                    Some(path) => {
                        if let Err(reason) = probe_sherpa_help(path) {
                            issues.push(PreflightIssue {
                                id: "sherpa_probe_failed".to_owned(),
                                fatal: true,
                                message: format!(
                                    "sherpa-onnx-offline failed startup probe: {reason}"
                                ),
                            });
                        }
                    }
                }
                sherpa_path.clone()
            }
        };

        PreflightReport {
            platform: env::consts::OS.to_owned(),
            server_path: active_path.map(|p| p.display().to_string()),
            can_auto_download_engine: match engine {
                AsrEngine::Whisper => cfg!(windows),
                AsrEngine::GigaAm => can_auto_download_sherpa,
            },
            whisper_path: whisper_path.map(|p| p.display().to_string()),
            sherpa_path: sherpa_path.map(|p| p.display().to_string()),
            can_auto_download_sherpa,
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
        let files = model.files();
        let total_expected: u64 = files.iter().map(|f| f.size_bytes).sum();

        match model.engine() {
            AsrEngine::Whisper => {
                let file = &files[0];
                download_verified_file(
                    file.url,
                    &target,
                    file.sha256,
                    spec.display_name,
                    cancel,
                    &mut on_progress,
                )
                .await?;
            }
            AsrEngine::GigaAm => {
                let staging = self
                    .models_dir()
                    .join(format!("{}.downloading", spec.file_name));
                if staging.exists() {
                    let _ = fs::remove_dir_all(&staging);
                }
                fs::create_dir_all(&staging)?;

                let mut completed_bytes = 0_u64;
                for file in files {
                    let file_target = staging.join(file.file_name);
                    let item_name = spec.display_name.to_owned();
                    let base_offset = completed_bytes;
                    let res = download_verified_file(
                        file.url,
                        &file_target,
                        file.sha256,
                        &item_name,
                        Arc::clone(&cancel),
                        &mut |prog| {
                            let file_total = if prog.total_bytes > 0 {
                                prog.total_bytes
                            } else {
                                file.size_bytes
                            };
                            on_progress(DownloadProgress {
                                item: item_name.clone(),
                                received_bytes: base_offset + prog.received_bytes,
                                total_bytes: total_expected.max(base_offset + file_total),
                            });
                        },
                    )
                    .await;
                    if let Err(err) = res {
                        let _ = fs::remove_dir_all(&staging);
                        return Err(err);
                    }
                    completed_bytes += fs::metadata(&file_target)
                        .map(|m| m.len())
                        .unwrap_or(file.size_bytes);
                }

                if target.exists() {
                    fs::remove_dir_all(&target)?;
                }
                fs::rename(&staging, &target)?;
            }
        }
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

    pub async fn download_sherpa_engine<F>(
        &self,
        cancel: Arc<AtomicBool>,
        mut on_progress: F,
    ) -> Result<PathBuf, AssetError>
    where
        F: FnMut(DownloadProgress),
    {
        let asset = sherpa_engine_asset().ok_or_else(|| {
            AssetError::Archive(
                "sherpa-onnx prebuilt archive is unavailable for this OS".to_owned(),
            )
        })?;
        let sherpa_root = self.managed_sherpa_engine_dir();
        if sherpa_root.exists() {
            fs::remove_dir_all(&sherpa_root)?;
        }
        fs::create_dir_all(&sherpa_root)?;
        let archive_path = sherpa_root.join(asset.file_name);
        let url = asset.download_url();
        download_verified_file(
            &url,
            &archive_path,
            asset.sha256,
            "sherpa-onnx (GigaAM)",
            cancel,
            &mut on_progress,
        )
        .await?;
        extract_tar_bz2_safely(&archive_path, &sherpa_root)?;
        let _ = fs::remove_file(&archive_path);
        find_file_recursive(&sherpa_root, sherpa_binary_name()).ok_or_else(|| {
            AssetError::Archive("sherpa-onnx-offline binary not found in archive".to_owned())
        })
    }
}

pub fn path_size_bytes(path: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.is_file() {
        return meta.len();
    }
    if meta.is_dir() {
        let Ok(entries) = fs::read_dir(path) else {
            return 0;
        };
        return entries
            .flatten()
            .map(|entry| path_size_bytes(&entry.path()))
            .sum();
    }
    0
}

fn collect_part_files(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return found;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(collect_part_files(&path));
        } else if path.extension().and_then(|e| e.to_str()) == Some("part") {
            found.push(path);
        }
    }
    found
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
        validate_rel_path(&rel)?;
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

pub fn extract_tar_bz2_safely(archive_path: &Path, dest_dir: &Path) -> Result<(), AssetError> {
    let file = fs::File::open(archive_path)?;
    let decoder = bzip2_rs::DecoderReader::new(BufReader::new(file));
    let mut archive = tar::Archive::new(decoder);
    let entries = archive
        .entries()
        .map_err(|e| AssetError::Archive(e.to_string()))?;

    for item in entries {
        let mut entry = item.map_err(|e| AssetError::Archive(e.to_string()))?;
        let rel = entry
            .path()
            .map_err(|e| AssetError::Archive(e.to_string()))?
            .into_owned();
        validate_rel_path(&rel)?;
        let out_path = dest_dir.join(&rel);
        let kind = entry.header().entry_type();

        if kind.is_dir() {
            fs::create_dir_all(&out_path)?;
            continue;
        }

        if kind.is_symlink() {
            let link_target = entry
                .link_name()
                .map_err(|e| AssetError::Archive(e.to_string()))?
                .ok_or_else(|| AssetError::Archive("missing symlink target".to_owned()))?
                .into_owned();
            validate_rel_symlink(&out_path, dest_dir, &link_target)?;
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)?;
            }
            #[cfg(unix)]
            {
                if out_path.exists() || fs::symlink_metadata(&out_path).is_ok() {
                    let _ = fs::remove_file(&out_path);
                }
                std::os::unix::fs::symlink(&link_target, &out_path)?;
            }
            continue;
        }

        if kind.is_file() {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut out = fs::File::create(&out_path)?;
            io::copy(&mut entry, &mut out)?;
            out.flush()?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = entry.header().mode().unwrap_or(0o644);
                let is_bin = rel
                    .components()
                    .any(|c| c.as_os_str() == std::ffi::OsStr::new("bin"));
                if is_bin || (mode & 0o111 != 0) {
                    fs::set_permissions(&out_path, fs::Permissions::from_mode(0o755))?;
                }
            }
        }
    }

    Ok(())
}

fn validate_rel_path(rel: &Path) -> Result<(), AssetError> {
    if rel.components().any(|c| {
        matches!(
            c,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    }) {
        return Err(AssetError::Archive("path traversal rejected".to_owned()));
    }
    Ok(())
}

fn validate_rel_symlink(out_path: &Path, dest_dir: &Path, target: &Path) -> Result<(), AssetError> {
    if target.is_absolute() {
        return Err(AssetError::Archive(
            "absolute symlink target rejected".to_owned(),
        ));
    }
    let parent = out_path.parent().unwrap_or(dest_dir);
    let mut normalized = PathBuf::new();
    for component in parent.join(target).components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !normalized.pop() {
                    return Err(AssetError::Archive(
                        "symlink escapes destination".to_owned(),
                    ));
                }
            }
            other => normalized.push(other),
        }
    }
    if !normalized.starts_with(dest_dir) {
        return Err(AssetError::Archive(
            "symlink escapes destination".to_owned(),
        ));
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

fn sherpa_binary_name() -> &'static str {
    if cfg!(windows) {
        "sherpa-onnx-offline.exe"
    } else {
        "sherpa-onnx-offline"
    }
}

fn find_in_path_or_standard_dirs(binary_name: &str) -> Option<PathBuf> {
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

fn missing_sherpa_hint() -> &'static str {
    "sherpa-onnx-offline not found. Click 'Download sherpa-onnx' in Settings or specify its path."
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

fn probe_sherpa_help(path: &Path) -> Result<(), String> {
    let mut cmd = Command::new(path);
    configure_sherpa_library_env(&mut cmd, path);
    cmd.arg("--help");
    let output = cmd.output().map_err(|e| e.to_string())?;
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    if output.status.success() || combined.contains("Usage:") {
        Ok(())
    } else {
        let code = output
            .status
            .code()
            .map_or_else(|| "signal".to_owned(), |c| c.to_string());
        Err(format!("exit {code} {}", combined.trim()))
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
            for file in model.files() {
                assert_eq!(file.sha256.len(), 64);
                assert!(file.sha256.chars().all(|c| c.is_ascii_hexdigit()));
                assert!(file.url.starts_with("https://huggingface.co/"));
                assert!(file.size_bytes > 0);
            }
        }
    }

    #[test]
    fn finds_and_removes_single_and_multifile_models() {
        let tmp = tempfile::tempdir().unwrap();
        let assets = WhisperAssets::new(tmp.path());
        assert!(assets.installed_models().is_empty());

        fs::create_dir_all(assets.models_dir()).unwrap();
        fs::write(assets.model_path(ModelId::Base), b"ggml").unwrap();
        fs::write(assets.model_path(ModelId::Small), b"").unwrap();

        let ctc_dir = assets.model_path(ModelId::GigaAmV3E2eCtc);
        fs::create_dir_all(&ctc_dir).unwrap();
        fs::write(ctc_dir.join("model.int8.onnx"), b"onnx").unwrap();
        assert!(!assets.has_model(ModelId::GigaAmV3E2eCtc));
        fs::write(ctc_dir.join("tokens.txt"), b"tok").unwrap();

        assert_eq!(
            assets.installed_models(),
            vec![ModelId::Base, ModelId::GigaAmV3E2eCtc]
        );
        assert_eq!(assets.model_size_bytes(ModelId::Base), 4);
        assert_eq!(assets.model_size_bytes(ModelId::GigaAmV3E2eCtc), 7);

        assets.remove_model(ModelId::GigaAmV3E2eCtc).unwrap();
        assert!(!assets.has_model(ModelId::GigaAmV3E2eCtc));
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

    #[test]
    fn rejects_symlink_and_path_traversal_validation() {
        let dest = Path::new("/tmp/voxi-test-root");
        assert!(validate_rel_path(Path::new("../outside")).is_err());
        assert!(validate_rel_symlink(
            &dest.join("bin/lib.dylib"),
            dest,
            Path::new("../../outside.dylib")
        )
        .is_err());
        assert!(validate_rel_symlink(
            &dest.join("lib/liba.dylib"),
            dest,
            Path::new("liba.1.dylib")
        )
        .is_ok());
    }
}

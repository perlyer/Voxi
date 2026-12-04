use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering},
        Arc, Mutex,
    },
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use voxi_capture_api::PcmFrame;
use voxi_domain::{AnalysisV1, ConversationId, TrackRole, TranscriptTurn, TranscriptV1};
use voxi_recorder::{materialize_dual_track, RecordRequest, RecorderService};
use voxi_whisper::{
    assemble_dialogue, path_size_bytes, render_json, render_markdown, transcribe_dual_track_flac,
    AsrEngine, BackendMode, DownloadProgress, LiveTranscriber, ModelId, PreflightIssue,
    PreflightReport, SherpaModelKind, TranscribeEngine, TranscribeOptions, WhisperAssets,
    WhisperServerManager, WindowsEngineKind,
};

use crate::{
    ai::{self, AiProvider, AiSettings, AnalysisPreset, AskAnswer, AskHistoryTurn},
    audio_stream::AudioStreamServer,
    capture::PlatformCaptureAdapter,
    graph::{self, KnowledgeGraphView, ObsidianExportResult, RelatedRecordingSummary},
    llama::{self, LlamaServerManager, LlamaStatusView},
    platform,
};

pub const STATE_EVENT: &str = "voxi://state";
const ACTIVITY_WINDOW_MS: u64 = 500;
const SETTINGS_FILE: &str = "settings.json";
const DB_FILE: &str = "voxi.db";
const RECORDINGS_DIR: &str = "recordings";
const SPOOL_DIR: &str = "spool";
const WHISPER_DIR: &str = "whisper";

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TranscriptionMode {
    #[default]
    Live,
    PostCall,
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub asr_engine: AsrEngine,
    pub model_id: ModelId,
    pub backend: BackendMode,
    pub language: String,
    pub transcription_mode: TranscriptionMode,
    pub custom_vocabulary: Vec<String>,
    pub custom_binary_path: Option<String>,
    pub custom_sherpa_path: Option<String>,
    pub ui_language: String,
    #[serde(default = "default_true")]
    pub global_shortcut_enabled: bool,
    #[serde(default)]
    pub ai: AiSettings,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            asr_engine: AsrEngine::Whisper,
            model_id: ModelId::Base,
            backend: BackendMode::Auto,
            language: "auto".to_owned(),
            transcription_mode: TranscriptionMode::Live,
            custom_vocabulary: Vec::new(),
            custom_binary_path: None,
            custom_sherpa_path: None,
            ui_language: "ru".to_owned(),
            global_shortcut_enabled: true,
            ai: AiSettings::default(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct BatchProgressView {
    pub total: usize,
    pub completed: usize,
    pub failed: usize,
    pub current_title: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DesktopStage {
    Ready,
    Recording,
    Processing,
    ResultReady,
    Error,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct EngineStatusView {
    pub platform: String,
    pub server_found: bool,
    pub server_path: Option<String>,
    pub can_auto_download_engine: bool,
    pub whisper_found: bool,
    pub whisper_path: Option<String>,
    pub sherpa_found: bool,
    pub sherpa_path: Option<String>,
    pub can_auto_download_sherpa: bool,
    pub installed_models: Vec<ModelId>,
    pub active_model_installed: bool,
    pub download_progress: Option<DownloadProgress>,
    pub preflight_issues: Vec<PreflightIssue>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct StorageItem {
    pub id: String,
    pub kind: String,
    pub label: String,
    pub bytes: u64,
    pub active: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RecordingStatusView {
    pub conversation_id: String,
    pub elapsed_ms: u64,
    pub microphone_active: bool,
    pub system_active: bool,
    pub microphone_level: u8,
    pub system_level: u8,
    pub live_turns: Vec<TranscriptTurn>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ProcessingStatusView {
    pub conversation_id: String,
    pub stage_label: String,
    pub completed_segments: u32,
    pub total_segments: u32,
    pub percent: u8,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RecordingSummary {
    pub conversation_id: String,
    pub title: String,
    pub created_at_ms: i64,
    pub duration_ms: u64,
    pub status: String,
    pub storage_bytes: u64,
    pub has_transcript: bool,
    pub has_analysis: bool,
    pub error_message: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub struct AudioTracksAvailability {
    pub microphone: bool,
    pub system: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct DesktopViewState {
    pub revision: u64,
    pub stage: DesktopStage,
    pub engine: EngineStatusView,
    pub settings: AppSettings,
    pub recording: Option<RecordingStatusView>,
    pub processing: Option<ProcessingStatusView>,
    pub recordings: Vec<RecordingSummary>,
    pub selected_conversation_id: Option<String>,
    pub recording_title: Option<String>,
    pub turns: Vec<TranscriptTurn>,
    pub analysis: Option<AnalysisV1>,
    pub audio_base_url: Option<String>,
    pub audio_tracks: AudioTracksAvailability,
    pub related_recordings: Vec<RelatedRecordingSummary>,
    pub analyzing_conversation_id: Option<String>,
    pub batch_progress: Option<BatchProgressView>,
    pub llama: LlamaStatusView,
    pub error_message: Option<String>,
}

pub trait StateEmitter: Send + Sync + 'static {
    fn emit_state(&self, view: &DesktopViewState);
}

pub struct TauriEmitter(pub AppHandle);

impl StateEmitter for TauriEmitter {
    fn emit_state(&self, view: &DesktopViewState) {
        let _ = self.0.emit(STATE_EVENT, view);
    }
}

#[derive(Default)]
pub struct NullEmitter;

impl StateEmitter for NullEmitter {
    fn emit_state(&self, _view: &DesktopViewState) {}
}

#[derive(Default)]
struct ActivityMetrics {
    mic_level: AtomicU8,
    sys_level: AtomicU8,
    mic_peak: AtomicU8,
    sys_peak: AtomicU8,
    mic_last_ms: AtomicU64,
    sys_last_ms: AtomicU64,
}

struct ActiveRecordingContext {
    conversation_id: ConversationId,
    started_at: Instant,
    created_at_ms: i64,
    live_turns: Arc<Mutex<Vec<TranscriptTurn>>>,
    live_transcriber: Arc<Mutex<Option<LiveTranscriber>>>,
    stop_ticker: Arc<AtomicBool>,
}

pub struct AppBackend {
    data_root: PathBuf,
    assets: WhisperAssets,
    server_manager: WhisperServerManager,
    llama_manager: LlamaServerManager,
    audio_server: Option<AudioStreamServer>,
    emitter: Arc<dyn StateEmitter>,
    db: Mutex<Connection>,
    settings: Mutex<AppSettings>,
    cached_preflight: Mutex<PreflightReport>,
    recorder: tokio::sync::Mutex<RecorderService<PlatformCaptureAdapter>>,
    active_recording: Mutex<Option<ActiveRecordingContext>>,
    activity: Arc<ActivityMetrics>,
    start_instant: Instant,
    download_cancel: Arc<AtomicBool>,
    download_progress: Mutex<Option<DownloadProgress>>,
    batch_cancel: Arc<AtomicBool>,
    batch_progress: Mutex<Option<BatchProgressView>>,
    processing: Mutex<Option<ProcessingStatusView>>,
    analyzing_id: Mutex<Option<String>>,
    selected_id: Mutex<Option<String>>,
    last_error: Mutex<Option<String>>,
    revision: AtomicU64,
}

impl AppBackend {
    pub fn open(data_root: PathBuf, emitter: Arc<dyn StateEmitter>) -> Result<Arc<Self>, String> {
        fs::create_dir_all(&data_root).map_err(|e| e.to_string())?;
        fs::create_dir_all(data_root.join(RECORDINGS_DIR)).map_err(|e| e.to_string())?;
        fs::create_dir_all(data_root.join(SPOOL_DIR)).map_err(|e| e.to_string())?;

        let assets = WhisperAssets::new(data_root.join(WHISPER_DIR));
        let conn = Connection::open(data_root.join(DB_FILE)).map_err(|e| e.to_string())?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS recordings (
                id TEXT PRIMARY KEY,
                title TEXT,
                created_at_ms INTEGER NOT NULL,
                duration_ms INTEGER NOT NULL,
                status TEXT NOT NULL,
                storage_bytes INTEGER NOT NULL,
                error_message TEXT
            );
            CREATE TABLE IF NOT EXISTS analyses (
                conversation_id TEXT PRIMARY KEY,
                generated_at_ms INTEGER NOT NULL,
                model TEXT NOT NULL,
                title TEXT NOT NULL,
                summary TEXT NOT NULL,
                payload_json TEXT NOT NULL
            );",
        )
        .map_err(|e| e.to_string())?;
        graph::init_graph_schema(&conn)?;
        graph::backfill_from_storage(&conn, &data_root.join(RECORDINGS_DIR))?;

        let settings = load_settings(&data_root.join(SETTINGS_FILE));
        let cached_preflight = assets.run_preflight(
            settings.asr_engine,
            settings.backend,
            settings.custom_binary_path.as_deref(),
            settings.custom_sherpa_path.as_deref(),
        );
        let mut recorder =
            RecorderService::new(PlatformCaptureAdapter::default(), data_root.join(SPOOL_DIR));
        let activity = Arc::new(ActivityMetrics::default());
        let start_instant = Instant::now();
        let audio_server = AudioStreamServer::start(data_root.clone()).ok();

        let backend = Arc::new(Self {
            data_root,
            assets,
            server_manager: WhisperServerManager::new(),
            llama_manager: LlamaServerManager::new(),
            audio_server,
            emitter,
            db: Mutex::new(conn),
            settings: Mutex::new(settings),
            cached_preflight: Mutex::new(cached_preflight),
            recorder: tokio::sync::Mutex::new(recorder),
            active_recording: Mutex::new(None),
            activity,
            start_instant,
            download_cancel: Arc::new(AtomicBool::new(false)),
            download_progress: Mutex::new(None),
            batch_cancel: Arc::new(AtomicBool::new(false)),
            batch_progress: Mutex::new(None),
            processing: Mutex::new(None),
            analyzing_id: Mutex::new(None),
            selected_id: Mutex::new(None),
            last_error: Mutex::new(None),
            revision: AtomicU64::new(1),
        });

        // Recover any interrupted spool silently into recordings if needed.
        {
            let rt_rec = &backend.recorder;
            let _ = rt_rec;
        }

        // Select newest recording if one exists.
        if let Some(first) = backend.list_recordings().into_iter().next() {
            backend.prewarm_audio(&first.conversation_id);
            *backend.selected_id.lock().unwrap() = Some(first.conversation_id);
        }

        // Install live tap on recorder (we re-attach before recording starts as well).
        recorder = RecorderService::new(
            PlatformCaptureAdapter::default(),
            backend.data_root.join(SPOOL_DIR),
        );
        let _ = recorder;

        Ok(backend)
    }

    pub fn data_root(&self) -> &Path {
        &self.data_root
    }

    pub fn snapshot(&self) -> DesktopViewState {
        let settings = self.settings.lock().unwrap().clone();
        let preflight = self.cached_preflight.lock().unwrap().clone();
        let installed_models = self.assets.installed_models();
        let active_model_installed = settings.model_id.engine() == settings.asr_engine
            && installed_models.contains(&settings.model_id);
        let download_progress = self.download_progress.lock().unwrap().clone();

        let engine = EngineStatusView {
            platform: preflight.platform,
            server_found: preflight.server_path.is_some(),
            server_path: preflight.server_path,
            can_auto_download_engine: preflight.can_auto_download_engine,
            whisper_found: preflight.whisper_path.is_some(),
            whisper_path: preflight.whisper_path,
            sherpa_found: preflight.sherpa_path.is_some(),
            sherpa_path: preflight.sherpa_path,
            can_auto_download_sherpa: preflight.can_auto_download_sherpa,
            installed_models,
            active_model_installed,
            download_progress,
            preflight_issues: preflight.issues,
        };

        let recordings = self.list_recordings();
        let processing = self.processing.lock().unwrap().clone();
        let error_message = self.last_error.lock().unwrap().clone();

        let recording = {
            let active = self.active_recording.lock().unwrap();
            active.as_ref().map(|ctx| {
                let now_ms = self.start_instant.elapsed().as_millis() as u64;
                let mic_last = self.activity.mic_last_ms.load(Ordering::Acquire);
                let sys_last = self.activity.sys_last_ms.load(Ordering::Acquire);
                RecordingStatusView {
                    conversation_id: ctx.conversation_id.to_string(),
                    elapsed_ms: ctx.started_at.elapsed().as_millis() as u64,
                    microphone_active: mic_last > 0
                        && now_ms.saturating_sub(mic_last) <= ACTIVITY_WINDOW_MS,
                    system_active: sys_last > 0
                        && now_ms.saturating_sub(sys_last) <= ACTIVITY_WINDOW_MS,
                    microphone_level: self.activity.mic_level.load(Ordering::Acquire),
                    system_level: self.activity.sys_level.load(Ordering::Acquire),
                    live_turns: ctx.live_turns.lock().unwrap().clone(),
                }
            })
        };

        let selected_id = self.selected_id.lock().unwrap().clone();
        let selected_record = selected_id
            .as_ref()
            .and_then(|id| recordings.iter().find(|r| &r.conversation_id == id));

        let analyzing_conversation_id = self.analyzing_id.lock().unwrap().clone();
        let batch_progress = self.batch_progress.lock().unwrap().clone();
        let llama_bin = llama::find_llama_server_binary(&self.data_root, None);
        let llama = self.llama_manager.status(
            &self.data_root,
            settings.ai.managed_gguf_path.as_deref(),
            llama_bin.as_deref(),
        );

        let (turns, recording_title, analysis, audio_tracks, related_recordings) =
            if recording.is_some() || processing.is_some() {
                (
                    Vec::new(),
                    selected_record.map(|rec| rec.title.clone()),
                    None,
                    AudioTracksAvailability::default(),
                    Vec::new(),
                )
            } else {
                match selected_record {
                    Some(rec) => {
                        let rec_dir = self.recording_dir(&rec.conversation_id);
                        let tracks = AudioTracksAvailability {
                            microphone: fs::metadata(rec_dir.join("microphone.flac"))
                                .is_ok_and(|m| m.is_file() && m.len() > 0),
                            system: fs::metadata(rec_dir.join("system.flac"))
                                .is_ok_and(|m| m.is_file() && m.len() > 0),
                        };
                        let related = {
                            let conn = self.db.lock().unwrap();
                            graph::list_related_conversations(&conn, &rec.conversation_id)
                        };
                        (
                            self.load_turns(&rec.conversation_id),
                            Some(rec.title.clone()),
                            self.load_analysis(&rec.conversation_id),
                            tracks,
                            related,
                        )
                    }
                    None => (
                        Vec::new(),
                        None,
                        None,
                        AudioTracksAvailability::default(),
                        Vec::new(),
                    ),
                }
            };

        let stage = if recording.is_some() {
            DesktopStage::Recording
        } else if processing.is_some() {
            DesktopStage::Processing
        } else if error_message.is_some() && selected_record.is_none() {
            DesktopStage::Error
        } else if selected_record.is_some() {
            DesktopStage::ResultReady
        } else {
            DesktopStage::Ready
        };

        DesktopViewState {
            revision: self.revision.fetch_add(1, Ordering::AcqRel),
            stage,
            engine,
            settings,
            recording,
            processing,
            recordings,
            selected_conversation_id: selected_id,
            recording_title,
            turns,
            analysis,
            audio_base_url: self
                .audio_server
                .as_ref()
                .map(|server| server.base_url().to_owned()),
            audio_tracks,
            related_recordings,
            analyzing_conversation_id,
            batch_progress,
            llama,
            error_message,
        }
    }

    pub fn emit_current(&self) -> DesktopViewState {
        let view = self.snapshot();
        self.emitter.emit_state(&view);
        view
    }

    pub fn refresh_preflight(&self) -> DesktopViewState {
        let settings = self.settings.lock().unwrap().clone();
        let preflight = self.assets.run_preflight(
            settings.asr_engine,
            settings.backend,
            settings.custom_binary_path.as_deref(),
            settings.custom_sherpa_path.as_deref(),
        );
        *self.cached_preflight.lock().unwrap() = preflight;
        self.emit_current()
    }

    fn sample_recording_levels(&self) {
        let update_track = |peak: &AtomicU8, level: &AtomicU8| {
            let held = peak.swap(0, Ordering::AcqRel);
            let next = if held > 0 {
                held
            } else {
                let decayed = level.load(Ordering::Acquire).saturating_mul(55) / 100;
                if decayed < 3 {
                    0
                } else {
                    decayed
                }
            };
            level.store(next, Ordering::Release);
        };
        update_track(&self.activity.mic_peak, &self.activity.mic_level);
        update_track(&self.activity.sys_peak, &self.activity.sys_level);
    }

    pub async fn start_recording(self: &Arc<Self>) -> Result<DesktopViewState, String> {
        if self.active_recording.lock().unwrap().is_some() {
            return Err("Recording is already in progress".to_owned());
        }
        if self.processing.lock().unwrap().is_some() {
            return Err("Wait for current transcription to finish".to_owned());
        }
        *self.last_error.lock().unwrap() = None;

        let conversation_id = ConversationId::new();
        let created_at_ms = now_unix_ms();
        let settings = self.settings.lock().unwrap().clone();

        self.activity.mic_level.store(0, Ordering::Release);
        self.activity.sys_level.store(0, Ordering::Release);
        self.activity.mic_peak.store(0, Ordering::Release);
        self.activity.sys_peak.store(0, Ordering::Release);
        self.activity.mic_last_ms.store(0, Ordering::Release);
        self.activity.sys_last_ms.store(0, Ordering::Release);

        let live_turns = Arc::new(Mutex::new(Vec::new()));
        let live_transcriber = if settings.transcription_mode == TranscriptionMode::Live {
            if let Some(opts) = self.build_transcribe_options(&settings) {
                let turns_sink = Arc::clone(&live_turns);
                let transcriber =
                    LiveTranscriber::start(self.server_manager.clone(), opts, move |turn| {
                        let mut guard = turns_sink.lock().unwrap();
                        guard.push(turn);
                        let merged = assemble_dialogue(guard.clone());
                        *guard = merged;
                    });
                Some(transcriber)
            } else {
                None
            }
        } else {
            None
        };

        let live_transcriber_slot = Arc::new(Mutex::new(live_transcriber));
        let stop_ticker = Arc::new(AtomicBool::new(false));

        let activity = Arc::clone(&self.activity);
        let start_instant = self.start_instant;
        let tap_transcriber = Arc::clone(&live_transcriber_slot);

        {
            let mut recorder = self.recorder.lock().await;
            recorder.set_live_tap(Some(Arc::new(move |frame: &PcmFrame| {
                let now_ms = start_instant.elapsed().as_millis() as u64;
                let level = rms_percent(&frame.samples);
                match frame.role {
                    TrackRole::Microphone => {
                        activity.mic_peak.fetch_max(level, Ordering::AcqRel);
                        activity.mic_last_ms.store(now_ms, Ordering::Release);
                    }
                    TrackRole::System => {
                        activity.sys_peak.fetch_max(level, Ordering::AcqRel);
                        activity.sys_last_ms.store(now_ms, Ordering::Release);
                    }
                }
                if let Ok(guard) = tap_transcriber.lock() {
                    if let Some(live) = guard.as_ref() {
                        live.try_push_audio(frame.role, &frame.samples);
                    }
                }
            })));

            if let Err(err) = recorder.record(RecordRequest::new(conversation_id)).await {
                if let Some(live) = live_transcriber_slot.lock().unwrap().take() {
                    let _ = live.finish();
                }
                return Err(err.to_string());
            }
        }

        *self.active_recording.lock().unwrap() = Some(ActiveRecordingContext {
            conversation_id,
            started_at: Instant::now(),
            created_at_ms,
            live_turns,
            live_transcriber: live_transcriber_slot,
            stop_ticker: Arc::clone(&stop_ticker),
        });

        let this = Arc::clone(self);
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_millis(90));
            while !stop_ticker.load(Ordering::Acquire) {
                interval.tick().await;
                if stop_ticker.load(Ordering::Acquire) {
                    break;
                }
                this.sample_recording_levels();
                this.emit_current();
            }
        });

        Ok(self.emit_current())
    }

    pub async fn stop_recording(self: &Arc<Self>) -> Result<DesktopViewState, String> {
        let ctx = self
            .active_recording
            .lock()
            .unwrap()
            .take()
            .ok_or_else(|| "No active recording".to_owned())?;
        ctx.stop_ticker.store(true, Ordering::Release);

        let sealed = {
            let mut recorder = self.recorder.lock().await;
            recorder.set_live_tap(None);
            recorder.stop().await.map_err(|e| e.to_string())?
        };

        let id_str = sealed.conversation_id.to_string();
        let recordings_root = self.data_root.join(RECORDINGS_DIR);
        let mat_root = recordings_root.clone();
        let materialized =
            tokio::task::spawn_blocking(move || materialize_dual_track(&sealed, &mat_root))
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| format!("Failed to finalize audio tracks: {e}"))?;

        let _ = fs::remove_dir_all(self.data_root.join(SPOOL_DIR).join(&id_str));
        let storage_bytes = materialized.microphone.bytes + materialized.system.bytes;
        let default_title = format!("Запись {}", format_local_time(ctx.created_at_ms));

        self.upsert_recording_row(
            &id_str,
            &default_title,
            ctx.created_at_ms,
            materialized.duration_ms,
            "processing",
            storage_bytes,
            None,
        )?;
        *self.selected_id.lock().unwrap() = Some(id_str.clone());

        let live_opt = ctx.live_transcriber.lock().unwrap().take();
        if let Some(live) = live_opt {
            *self.processing.lock().unwrap() = Some(ProcessingStatusView {
                conversation_id: id_str.clone(),
                stage_label: "Завершение транскрипции…".to_owned(),
                completed_segments: 0,
                total_segments: 1,
                percent: 85,
            });
            self.emit_current();

            let finished = tokio::task::spawn_blocking(move || live.finish())
                .await
                .map_err(|e| e.to_string())?;
            *self.processing.lock().unwrap() = None;

            match finished {
                Ok(turns) => {
                    self.save_transcript_files(&id_str, &default_title, &turns)?;
                    self.update_recording_status(&id_str, "ready", None)?;
                    let settings = self.settings.lock().unwrap().clone();
                    if !turns.is_empty()
                        && settings.ai.auto_analyze
                        && settings.ai.provider != AiProvider::Disabled
                    {
                        let _ = self.spawn_analysis(id_str.clone(), false, None);
                    }
                }
                Err(err) => {
                    self.update_recording_status(&id_str, "error", Some(&err.to_string()))?;
                    *self.last_error.lock().unwrap() = Some(err.to_string());
                }
            }
            return Ok(self.emit_current());
        }

        let settings = self.settings.lock().unwrap().clone();
        if self.build_transcribe_options(&settings).is_some() {
            self.spawn_post_call_transcription(id_str);
        } else {
            self.update_recording_status(&id_str, "recorded", None)?;
        }

        Ok(self.emit_current())
    }

    pub fn re_transcribe(
        self: &Arc<Self>,
        conversation_id: String,
    ) -> Result<DesktopViewState, String> {
        if self.active_recording.lock().unwrap().is_some() {
            return Err("Stop recording before transcribing".to_owned());
        }
        if self.processing.lock().unwrap().is_some() {
            return Err("Transcription is already running".to_owned());
        }
        let settings = self.settings.lock().unwrap().clone();
        if self.build_transcribe_options(&settings).is_none() {
            return Err(
                "Whisper engine or selected model is not ready. Open Settings to configure."
                    .to_owned(),
            );
        }
        *self.selected_id.lock().unwrap() = Some(conversation_id.clone());
        self.update_recording_status(&conversation_id, "processing", None)?;
        self.spawn_post_call_transcription(conversation_id);
        Ok(self.emit_current())
    }

    pub fn analyze_recording(
        self: &Arc<Self>,
        conversation_id: String,
        preset: Option<AnalysisPreset>,
    ) -> Result<DesktopViewState, String> {
        if self.active_recording.lock().unwrap().is_some() {
            return Err("Stop recording before running AI analysis".to_owned());
        }
        if self.processing.lock().unwrap().is_some() {
            return Err("Wait for transcription to finish first".to_owned());
        }
        *self.last_error.lock().unwrap() = None;
        *self.selected_id.lock().unwrap() = Some(conversation_id.clone());
        self.spawn_analysis(conversation_id, true, preset)?;
        Ok(self.emit_current())
    }

    fn ensure_managed_llama_running(&self, ai_cfg: &mut AiSettings, backend: BackendMode) {
        if ai_cfg.provider != AiProvider::Local {
            return;
        }
        if let Some(live_url) = self.llama_manager.running_base_url() {
            if ai_cfg.managed_gguf_path.is_some() {
                ai_cfg.base_url = live_url;
                return;
            }
        }
        let Some(raw_gguf) = ai_cfg
            .managed_gguf_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return;
        };
        let Some(bin) = llama::find_llama_server_binary(&self.data_root, None) else {
            return;
        };
        if let Ok(url) = self.llama_manager.start(&bin, Path::new(raw_gguf), backend) {
            ai_cfg.base_url = url;
        }
    }

    fn apply_completed_analysis(
        &self,
        conversation_id: &str,
        turns: &[TranscriptTurn],
        output: ai::AnalysisOutput,
    ) -> Result<(), String> {
        let analysis = output.analysis;
        self.save_analysis_files(conversation_id, &analysis)?;
        self.upsert_analysis_row(&analysis)?;
        let existing_title = self.get_recording_title(conversation_id);
        let effective_title =
            if !analysis.title.trim().is_empty() && is_default_title(existing_title.as_deref()) {
                let new_title = analysis.title.trim().to_owned();
                let _ = self.db.lock().unwrap().execute(
                    "UPDATE recordings SET title = ?1 WHERE id = ?2",
                    params![new_title, conversation_id],
                );
                new_title
            } else {
                existing_title.unwrap_or_else(|| "Запись".to_owned())
            };
        let conn = self.db.lock().unwrap();
        let _ = graph::index_conversation_analysis(
            &conn,
            conversation_id,
            &effective_title,
            &analysis,
            turns,
            &output.related_links,
        );
        Ok(())
    }

    fn spawn_analysis(
        self: &Arc<Self>,
        conversation_id: String,
        report_error_as_last_error: bool,
        preset: Option<AnalysisPreset>,
    ) -> Result<(), String> {
        let mut settings = self.settings.lock().unwrap().clone();
        if settings.ai.provider == AiProvider::Disabled {
            return Err("AI analysis is disabled in Settings".to_owned());
        }
        let conv_id = ConversationId::parse(&conversation_id).map_err(|e| e.to_string())?;
        let turns = self.load_turns(&conversation_id);
        if turns.is_empty() {
            return Err("No transcript turns available to analyze".to_owned());
        }

        {
            let mut slot = self.analyzing_id.lock().unwrap();
            if slot.is_some() {
                return Err("AI analysis is already running".to_owned());
            }
            *slot = Some(conversation_id.clone());
        }

        let this = Arc::clone(self);
        tokio::task::spawn_blocking(move || {
            if let Some(p) = preset {
                settings.ai.analysis_preset = p;
            }
            this.ensure_managed_llama_running(&mut settings.ai, settings.backend);
            let existing_title = this.get_recording_title(&conversation_id);
            let hint_title = existing_title
                .as_deref()
                .map(str::trim)
                .filter(|t| !t.is_empty() && !is_default_title(Some(t)))
                .map(str::to_owned);
            let memory = {
                let conn = this.db.lock().unwrap();
                graph::build_memory_context(&conn, &conversation_id, hint_title.as_deref(), &turns)
            };
            let result = ai::analyze_transcript(
                conv_id,
                now_unix_ms(),
                &turns,
                &settings.ai,
                &settings.ui_language,
                hint_title.as_deref(),
                &memory,
            );

            match result {
                Ok(output) => {
                    if let Err(err) =
                        this.apply_completed_analysis(&conversation_id, &turns, output)
                    {
                        if report_error_as_last_error {
                            *this.last_error.lock().unwrap() = Some(err);
                        }
                    }
                }
                Err(err) => {
                    if report_error_as_last_error {
                        *this.last_error.lock().unwrap() = Some(err);
                    }
                }
            }

            *this.analyzing_id.lock().unwrap() = None;
            this.emit_current();
        });

        Ok(())
    }

    pub fn batch_analyze_unanalyzed(
        self: &Arc<Self>,
        preset: Option<AnalysisPreset>,
    ) -> Result<DesktopViewState, String> {
        if self.active_recording.lock().unwrap().is_some() {
            return Err("Stop recording before running batch analysis".to_owned());
        }
        if self.processing.lock().unwrap().is_some() {
            return Err("Wait for transcription to finish first".to_owned());
        }
        if self.batch_progress.lock().unwrap().is_some() {
            return Err("Batch analysis is already running".to_owned());
        }
        let mut settings = self.settings.lock().unwrap().clone();
        if settings.ai.provider == AiProvider::Disabled {
            return Err("AI analysis is disabled in Settings".to_owned());
        }

        let targets: Vec<(String, String)> = self
            .list_recordings()
            .into_iter()
            .filter(|r| r.has_transcript && !r.has_analysis)
            .map(|r| (r.conversation_id, r.title))
            .collect();
        if targets.is_empty() {
            return Ok(self.emit_current());
        }

        self.batch_cancel.store(false, Ordering::Release);
        *self.last_error.lock().unwrap() = None;
        *self.batch_progress.lock().unwrap() = Some(BatchProgressView {
            total: targets.len(),
            completed: 0,
            failed: 0,
            current_title: targets[0].1.clone(),
        });
        let initial = self.emit_current();

        let this = Arc::clone(self);
        tokio::task::spawn_blocking(move || {
            if let Some(p) = preset {
                settings.ai.analysis_preset = p;
            }
            this.ensure_managed_llama_running(&mut settings.ai, settings.backend);
            let total = targets.len();
            let mut completed = 0usize;
            let mut failed = 0usize;

            for (conv_str, title) in targets {
                if this.batch_cancel.load(Ordering::Acquire) {
                    break;
                }
                *this.batch_progress.lock().unwrap() = Some(BatchProgressView {
                    total,
                    completed,
                    failed,
                    current_title: title.clone(),
                });
                this.emit_current();

                let Ok(conv_id) = ConversationId::parse(&conv_str) else {
                    failed += 1;
                    completed += 1;
                    continue;
                };
                let turns = this.load_turns(&conv_str);
                if turns.is_empty() {
                    failed += 1;
                    completed += 1;
                    continue;
                }

                let hint_title =
                    Some(title.trim()).filter(|t| !t.is_empty() && !is_default_title(Some(t)));
                let memory = {
                    let conn = this.db.lock().unwrap();
                    graph::build_memory_context(&conn, &conv_str, hint_title, &turns)
                };
                match ai::analyze_transcript(
                    conv_id,
                    now_unix_ms(),
                    &turns,
                    &settings.ai,
                    &settings.ui_language,
                    hint_title,
                    &memory,
                ) {
                    Ok(output) => {
                        if this
                            .apply_completed_analysis(&conv_str, &turns, output)
                            .is_err()
                        {
                            failed += 1;
                        }
                    }
                    Err(_) => {
                        failed += 1;
                    }
                }
                completed += 1;
            }

            *this.batch_progress.lock().unwrap() = None;
            this.emit_current();
        });

        Ok(initial)
    }

    pub fn cancel_batch(&self) -> DesktopViewState {
        self.batch_cancel.store(true, Ordering::Release);
        self.emit_current()
    }

    fn spawn_post_call_transcription(self: &Arc<Self>, conversation_id: String) {
        let settings = self.settings.lock().unwrap().clone();
        let Some(options) = self.build_transcribe_options(&settings) else {
            return;
        };

        *self.processing.lock().unwrap() = Some(ProcessingStatusView {
            conversation_id: conversation_id.clone(),
            stage_label: "Подготовка аудио…".to_owned(),
            completed_segments: 0,
            total_segments: 1,
            percent: 5,
        });

        let this = Arc::clone(self);
        tokio::task::spawn_blocking(move || {
            let rec_dir = this.recording_dir(&conversation_id);
            let mic_flac = rec_dir.join("microphone.flac");
            let sys_flac = rec_dir.join("system.flac");
            let id_for_progress = conversation_id.clone();
            let this_for_progress = Arc::clone(&this);

            let result = transcribe_dual_track_flac(
                &this.server_manager,
                &mic_flac,
                &sys_flac,
                &options,
                move |progress| {
                    let pct = if progress.total_segments == 0 {
                        100
                    } else {
                        ((progress.completed_segments as f32 / progress.total_segments as f32)
                            * 90.0)
                            .round() as u8
                            + 5
                    };
                    *this_for_progress.processing.lock().unwrap() = Some(ProcessingStatusView {
                        conversation_id: id_for_progress.clone(),
                        stage_label: progress.stage_label,
                        completed_segments: progress.completed_segments,
                        total_segments: progress.total_segments,
                        percent: pct.min(99),
                    });
                    this_for_progress.emit_current();
                },
            );

            *this.processing.lock().unwrap() = None;
            match result {
                Ok(turns) => {
                    let title = this
                        .get_recording_title(&conversation_id)
                        .unwrap_or_else(|| "Запись".to_owned());
                    if let Err(err) = this.save_transcript_files(&conversation_id, &title, &turns) {
                        let _ = this.update_recording_status(&conversation_id, "error", Some(&err));
                        *this.last_error.lock().unwrap() = Some(err);
                    } else {
                        let _ = this.update_recording_status(&conversation_id, "ready", None);
                        let current_settings = this.settings.lock().unwrap().clone();
                        if !turns.is_empty()
                            && current_settings.ai.auto_analyze
                            && current_settings.ai.provider != AiProvider::Disabled
                        {
                            let _ = this.spawn_analysis(conversation_id.clone(), false, None);
                        }
                    }
                }
                Err(err) => {
                    let msg = err.to_string();
                    let _ = this.update_recording_status(&conversation_id, "error", Some(&msg));
                    *this.last_error.lock().unwrap() = Some(msg);
                }
            }
            this.emit_current();
        });
    }

    fn prewarm_audio(&self, conversation_id: &str) {
        if let (Some(server), Ok(conv_id)) =
            (&self.audio_server, ConversationId::parse(conversation_id))
        {
            server.prewarm(conv_id);
        }
    }

    pub fn select_recording(&self, conversation_id: String) -> Result<DesktopViewState, String> {
        self.prewarm_audio(&conversation_id);
        *self.selected_id.lock().unwrap() = Some(conversation_id);
        Ok(self.emit_current())
    }

    pub fn rename_recording(
        &self,
        conversation_id: String,
        title: Option<String>,
    ) -> Result<DesktopViewState, String> {
        let cleaned = title
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(200).collect::<String>());
        let final_title = cleaned.unwrap_or_else(|| "Без названия".to_owned());
        {
            let conn = self.db.lock().unwrap();
            conn.execute(
                "UPDATE recordings SET title = ?1 WHERE id = ?2",
                params![final_title, conversation_id],
            )
            .map_err(|e| e.to_string())?;
            let _ = graph::update_conversation_title(&conn, &conversation_id, &final_title);
        }
        Ok(self.emit_current())
    }

    pub fn delete_recording(&self, conversation_id: String) -> Result<DesktopViewState, String> {
        if self
            .active_recording
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|ctx| ctx.conversation_id.to_string() == conversation_id)
        {
            return Err("Cannot delete an active recording".to_owned());
        }
        {
            let conn = self.db.lock().unwrap();
            graph::remove_conversation(&conn, &conversation_id)?;
            conn.execute(
                "DELETE FROM analyses WHERE conversation_id = ?1",
                params![conversation_id],
            )
            .map_err(|e| e.to_string())?;
            conn.execute(
                "DELETE FROM recordings WHERE id = ?1",
                params![conversation_id],
            )
            .map_err(|e| e.to_string())?;
        }
        let _ = fs::remove_dir_all(self.recording_dir(&conversation_id));
        let _ = fs::remove_dir_all(self.data_root.join(SPOOL_DIR).join(&conversation_id));

        let mut sel = self.selected_id.lock().unwrap();
        if sel.as_deref() == Some(conversation_id.as_str()) {
            *sel = self
                .list_recordings()
                .into_iter()
                .next()
                .map(|r| r.conversation_id);
        }
        drop(sel);
        Ok(self.emit_current())
    }

    pub fn rename_speaker(
        &self,
        conversation_id: String,
        old_speaker: String,
        new_speaker: String,
    ) -> Result<DesktopViewState, String> {
        let next_name = new_speaker.trim();
        if next_name.is_empty() {
            return Err("Speaker name cannot be empty".to_owned());
        }
        let target = old_speaker.trim();
        let mut turns = self.load_turns(&conversation_id);
        if turns.is_empty() {
            return Err("No transcript turns found".to_owned());
        }
        let mut changed = false;
        for turn in &mut turns {
            if turn.speaker.trim() == target {
                turn.speaker = next_name.to_owned();
                changed = true;
            }
        }
        if !changed {
            return Ok(self.emit_current());
        }
        let title = self
            .get_recording_title(&conversation_id)
            .unwrap_or_else(|| "Запись".to_owned());
        self.save_transcript_files(&conversation_id, &title, &turns)?;
        Ok(self.emit_current())
    }

    pub fn start_llama_server(&self, model_path: String) -> Result<DesktopViewState, String> {
        let trimmed = model_path.trim().to_owned();
        if trimmed.is_empty() {
            return Err("Choose a .gguf model file first".to_owned());
        }
        let server_path =
            llama::find_llama_server_binary(&self.data_root, None).ok_or_else(|| {
                "llama-server binary not found (install via Homebrew: brew install llama.cpp)"
                    .to_owned()
            })?;
        let backend_mode = self.settings.lock().unwrap().backend;
        let base_url = self
            .llama_manager
            .start(&server_path, Path::new(&trimmed), backend_mode)?;
        let model_name = Path::new(&trimmed)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("local-gguf")
            .to_owned();

        let mut next_settings = self.settings.lock().unwrap().clone();
        next_settings.ai.provider = AiProvider::Local;
        next_settings.ai.base_url = base_url;
        next_settings.ai.model = model_name;
        next_settings.ai.managed_gguf_path = Some(trimmed);
        self.update_settings(next_settings)
    }

    pub fn stop_llama_server(&self) -> DesktopViewState {
        self.llama_manager.stop();
        self.emit_current()
    }

    pub fn download_llama_model(self: &Arc<Self>, model_id: String) -> Result<(), String> {
        if self.download_progress.lock().unwrap().is_some() {
            return Err("A download is already in progress".to_owned());
        }
        let spec = llama::LLAMA_CATALOG
            .iter()
            .find(|m| m.id == model_id)
            .ok_or_else(|| format!("Unknown GGUF model id: {model_id}"))?;

        self.download_cancel.store(false, Ordering::Release);
        *self.download_progress.lock().unwrap() = Some(DownloadProgress {
            item: spec.name.to_owned(),
            received_bytes: 0,
            total_bytes: spec.size_mb * 1024 * 1024,
        });
        self.emit_current();

        let data_root = self.data_root.clone();
        let cancel = Arc::clone(&self.download_cancel);
        let this = Arc::clone(self);
        let res = llama::download_gguf_model(&data_root, &model_id, &cancel, |rx, total| {
            *this.download_progress.lock().unwrap() = Some(DownloadProgress {
                item: spec.name.to_owned(),
                received_bytes: rx,
                total_bytes: total,
            });
            this.emit_current();
        });
        *self.download_progress.lock().unwrap() = None;
        match res {
            Ok(path) => {
                let mut s = self.settings.lock().unwrap().clone();
                s.ai.managed_gguf_path = Some(path.to_string_lossy().into_owned());
                let _ = self.update_settings(s);
                Ok(())
            }
            Err(err) => {
                self.emit_current();
                Err(err)
            }
        }
    }

    pub fn is_recording(&self) -> bool {
        self.active_recording.lock().unwrap().is_some()
    }

    pub fn update_settings(&self, new_settings: AppSettings) -> Result<DesktopViewState, String> {
        let path = self.data_root.join(SETTINGS_FILE);
        let serialized = serde_json::to_string_pretty(&new_settings).map_err(|e| e.to_string())?;
        let tmp = path.with_extension("json.part");
        fs::write(&tmp, serialized).map_err(|e| e.to_string())?;
        fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
        let preflight = self.assets.run_preflight(
            new_settings.asr_engine,
            new_settings.backend,
            new_settings.custom_binary_path.as_deref(),
            new_settings.custom_sherpa_path.as_deref(),
        );
        *self.settings.lock().unwrap() = new_settings;
        *self.cached_preflight.lock().unwrap() = preflight;
        Ok(self.emit_current())
    }

    pub async fn download_model(
        self: &Arc<Self>,
        model_id: ModelId,
    ) -> Result<DesktopViewState, String> {
        if self.download_progress.lock().unwrap().is_some() {
            return Err("A download is already in progress".to_owned());
        }
        self.download_cancel.store(false, Ordering::Release);
        *self.download_progress.lock().unwrap() = Some(DownloadProgress {
            item: model_id.spec().display_name.to_owned(),
            received_bytes: 0,
            total_bytes: model_id.spec().size_mb * 1024 * 1024,
        });
        self.emit_current();

        let this = Arc::clone(self);
        let res = self
            .assets
            .download_model(model_id, Arc::clone(&self.download_cancel), move |prog| {
                *this.download_progress.lock().unwrap() = Some(prog);
                this.emit_current();
            })
            .await;

        *self.download_progress.lock().unwrap() = None;
        if let Err(err) = res {
            self.emit_current();
            return Err(err.to_string());
        }

        // Automatically switch active engine & model to the newly downloaded one.
        let mut s = self.settings.lock().unwrap().clone();
        s.asr_engine = model_id.engine();
        s.model_id = model_id;
        self.update_settings(s)
    }

    pub async fn download_engine(
        self: &Arc<Self>,
        kind: WindowsEngineKind,
    ) -> Result<DesktopViewState, String> {
        if self.download_progress.lock().unwrap().is_some() {
            return Err("A download is already in progress".to_owned());
        }
        self.download_cancel.store(false, Ordering::Release);
        let (label, _, size_mb) = kind.asset_info();
        *self.download_progress.lock().unwrap() = Some(DownloadProgress {
            item: label.to_owned(),
            received_bytes: 0,
            total_bytes: size_mb * 1024 * 1024,
        });
        self.emit_current();

        let this = Arc::clone(self);
        let res = self
            .assets
            .download_windows_engine(kind, Arc::clone(&self.download_cancel), move |prog| {
                *this.download_progress.lock().unwrap() = Some(prog);
                this.emit_current();
            })
            .await;

        *self.download_progress.lock().unwrap() = None;
        res.map_err(|e| {
            self.emit_current();
            e.to_string()
        })?;
        Ok(self.refresh_preflight())
    }

    pub async fn download_sherpa_engine(self: &Arc<Self>) -> Result<DesktopViewState, String> {
        if self.download_progress.lock().unwrap().is_some() {
            return Err("A download is already in progress".to_owned());
        }
        let asset = voxi_whisper::assets::sherpa_engine_asset()
            .ok_or_else(|| "sherpa-onnx prebuilt archive is unavailable for this OS".to_owned())?;
        self.download_cancel.store(false, Ordering::Release);
        *self.download_progress.lock().unwrap() = Some(DownloadProgress {
            item: "sherpa-onnx (GigaAM)".to_owned(),
            received_bytes: 0,
            total_bytes: asset.size_mb * 1024 * 1024,
        });
        self.emit_current();

        let this = Arc::clone(self);
        let res = self
            .assets
            .download_sherpa_engine(Arc::clone(&self.download_cancel), move |prog| {
                *this.download_progress.lock().unwrap() = Some(prog);
                this.emit_current();
            })
            .await;

        *self.download_progress.lock().unwrap() = None;
        res.map_err(|e| {
            self.emit_current();
            e.to_string()
        })?;
        Ok(self.refresh_preflight())
    }

    pub fn cancel_download(&self) {
        self.download_cancel.store(true, Ordering::Release);
    }

    pub fn list_storage_items(&self) -> Vec<StorageItem> {
        let settings = self.settings.lock().unwrap().clone();
        let mut items = Vec::new();

        for model in self.assets.installed_models() {
            let bytes = self.assets.model_size_bytes(model);
            if bytes > 0 {
                items.push(StorageItem {
                    id: format!("model:{}", model.id_str()),
                    kind: "model".to_owned(),
                    label: model.spec().display_name.to_owned(),
                    bytes,
                    active: settings.model_id == model,
                });
            }
        }

        let whisper_bytes = path_size_bytes(&self.assets.managed_whisper_engine_dir());
        if whisper_bytes > 0 {
            items.push(StorageItem {
                id: "engine:whisper".to_owned(),
                kind: "engine".to_owned(),
                label: "whisper.cpp".to_owned(),
                bytes: whisper_bytes,
                active: settings.asr_engine == AsrEngine::Whisper,
            });
        }

        let sherpa_bytes = path_size_bytes(&self.assets.managed_sherpa_engine_dir());
        if sherpa_bytes > 0 {
            items.push(StorageItem {
                id: "engine:sherpa".to_owned(),
                kind: "engine".to_owned(),
                label: "sherpa-onnx (GigaAM)".to_owned(),
                bytes: sherpa_bytes,
                active: settings.asr_engine == AsrEngine::GigaAm,
            });
        }

        let spool_bytes = if self.active_recording.lock().unwrap().is_none() {
            path_size_bytes(&self.data_root.join(SPOOL_DIR))
        } else {
            0
        };
        let cache_bytes = spool_bytes + self.assets.part_files_size_bytes();
        if cache_bytes > 0 {
            items.push(StorageItem {
                id: "cache:spool".to_owned(),
                kind: "cache".to_owned(),
                label: "Temp cache & spool".to_owned(),
                bytes: cache_bytes,
                active: false,
            });
        }

        items
    }

    pub fn delete_storage_items(&self, item_ids: Vec<String>) -> Result<DesktopViewState, String> {
        if self.active_recording.lock().unwrap().is_some() {
            return Err("Stop active recording before cleaning storage".to_owned());
        }
        if self.processing.lock().unwrap().is_some() {
            return Err("Wait for transcription to finish before cleaning storage".to_owned());
        }
        if self.download_progress.lock().unwrap().is_some() {
            return Err("Cancel active downloads before cleaning storage".to_owned());
        }

        enum CleanupTarget {
            Model(ModelId),
            WhisperEngine,
            SherpaEngine,
            TempCache,
        }

        let mut targets = Vec::with_capacity(item_ids.len());
        for raw_id in &item_ids {
            let trimmed = raw_id.trim();
            if let Some(model_str) = trimmed.strip_prefix("model:") {
                let model = ModelId::from_id_str(model_str)
                    .ok_or_else(|| format!("Unknown model id: {trimmed}"))?;
                targets.push(CleanupTarget::Model(model));
            } else if trimmed == "engine:whisper" {
                targets.push(CleanupTarget::WhisperEngine);
            } else if trimmed == "engine:sherpa" {
                targets.push(CleanupTarget::SherpaEngine);
            } else if trimmed == "cache:spool" {
                targets.push(CleanupTarget::TempCache);
            } else {
                return Err(format!("Unknown storage item id: {trimmed}"));
            }
        }

        self.server_manager.stop();

        let mut current_settings = self.settings.lock().unwrap().clone();
        let mut active_model_removed = false;

        for target in targets {
            match target {
                CleanupTarget::Model(model) => {
                    self.assets
                        .remove_model(model)
                        .map_err(|e| format!("Failed to delete model {}: {e}", model.id_str()))?;
                    if current_settings.model_id == model {
                        active_model_removed = true;
                    }
                }
                CleanupTarget::WhisperEngine => {
                    self.assets
                        .remove_managed_whisper_engine()
                        .map_err(|e| format!("Failed to remove whisper.cpp engine: {e}"))?;
                }
                CleanupTarget::SherpaEngine => {
                    self.assets
                        .remove_managed_sherpa_engine()
                        .map_err(|e| format!("Failed to remove sherpa-onnx engine: {e}"))?;
                }
                CleanupTarget::TempCache => {
                    let spool_dir = self.data_root.join(SPOOL_DIR);
                    if spool_dir.exists() {
                        fs::remove_dir_all(&spool_dir)
                            .map_err(|e| format!("Failed to clean spool dir: {e}"))?;
                    }
                    fs::create_dir_all(&spool_dir).map_err(|e| e.to_string())?;
                    self.assets
                        .remove_part_files()
                        .map_err(|e| format!("Failed to clean partial files: {e}"))?;
                }
            }
        }

        if active_model_removed {
            if let Some(fallback) = self
                .assets
                .installed_models()
                .into_iter()
                .find(|m| m.engine() == current_settings.asr_engine)
            {
                current_settings.model_id = fallback;
            }
            return self.update_settings(current_settings);
        }

        Ok(self.refresh_preflight())
    }

    pub fn selected_transcript_markdown(&self) -> Result<String, String> {
        let id = self
            .selected_id
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| "No recording selected".to_owned())?;
        let md_path = self.recording_dir(&id).join("transcript.md");
        if md_path.exists() {
            return fs::read_to_string(md_path).map_err(|e| e.to_string());
        }
        let turns = self.load_turns(&id);
        let title = self
            .get_recording_title(&id)
            .unwrap_or_else(|| "Voxi".to_owned());
        Ok(render_markdown(&title, &turns))
    }

    pub fn selected_analysis_markdown(&self) -> Result<String, String> {
        let id = self
            .selected_id
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| "No recording selected".to_owned())?;
        let md_path = self.recording_dir(&id).join("analysis.md");
        if md_path.exists() {
            return fs::read_to_string(md_path).map_err(|e| e.to_string());
        }
        let analysis = self
            .load_analysis(&id)
            .ok_or_else(|| "No AI analysis exists for this recording yet".to_owned())?;
        Ok(ai::render_analysis_markdown(&analysis))
    }

    pub fn selected_result_path(&self, kind: &str) -> Result<PathBuf, String> {
        let id = self
            .selected_id
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| "No recording selected".to_owned())?;
        let dir = self.recording_dir(&id);
        let target = match kind {
            "markdown" => dir.join("transcript.md"),
            "json" => dir.join("transcript.json"),
            "analysis_md" => dir.join("analysis.md"),
            "analysis_json" => dir.join("analysis.json"),
            "microphone" => dir.join("microphone.flac"),
            "system" => dir.join("system.flac"),
            _ => dir,
        };
        if !target.exists() {
            return Err("Requested artifact does not exist yet".to_owned());
        }
        Ok(target)
    }

    pub fn selected_result_folder(&self) -> Result<PathBuf, String> {
        let id = self
            .selected_id
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| "No recording selected".to_owned())?;
        let dir = self.recording_dir(&id);
        if !dir.exists() {
            return Err("Recording folder does not exist".to_owned());
        }
        Ok(dir)
    }

    pub fn knowledge_graph(
        &self,
        query: Option<String>,
        entity_kind: Option<String>,
    ) -> KnowledgeGraphView {
        let conn = self.db.lock().unwrap();
        graph::build_knowledge_graph(&conn, query.as_deref(), entity_kind.as_deref())
    }

    pub fn ask_voxi(
        &self,
        question: String,
        scope_conversation_id: Option<String>,
        history: Vec<AskHistoryTurn>,
    ) -> Result<AskAnswer, String> {
        let mut settings = self.settings.lock().unwrap().clone();
        self.ensure_managed_llama_running(&mut settings.ai, settings.backend);
        let contexts = {
            let conn = self.db.lock().unwrap();
            graph::gather_ask_context(
                &conn,
                &self.data_root.join(RECORDINGS_DIR),
                &question,
                scope_conversation_id.as_deref(),
            )
        };
        ai::answer_question(
            &settings.ai,
            &question,
            &history,
            &contexts,
            &settings.ui_language,
        )
    }

    pub fn export_obsidian(
        &self,
        target_dir: Option<String>,
        conversation_id: Option<String>,
    ) -> Result<ObsidianExportResult, String> {
        let dir = match target_dir
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(custom) => PathBuf::from(custom),
            None => self.data_root.join("obsidian-export"),
        };
        let conn = self.db.lock().unwrap();
        graph::export_obsidian_vault(
            &conn,
            &self.data_root.join(RECORDINGS_DIR),
            &dir,
            conversation_id.as_deref(),
        )
    }

    pub fn open_directory(&self, path: String) -> Result<(), String> {
        let dir = PathBuf::from(path.trim());
        if !dir.is_dir() {
            return Err("Folder does not exist".to_owned());
        }
        platform::reveal_folder(&dir)
    }

    pub fn diagnostics_report(&self) -> String {
        let settings = self.settings.lock().unwrap().clone();
        let preflight = self.assets.run_preflight(
            settings.asr_engine,
            settings.backend,
            settings.custom_binary_path.as_deref(),
            settings.custom_sherpa_path.as_deref(),
        );
        let installed = self.assets.installed_models();
        let rec_count = self.list_recordings().len();
        let raw = serde_json::json!({
            "app_version": env!("CARGO_PKG_VERSION"),
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "asr_engine": settings.asr_engine,
            "backend": settings.backend,
            "model": settings.model_id,
            "language": settings.language,
            "transcription_mode": settings.transcription_mode,
            "ai_provider": settings.ai.provider,
            "ai_model": settings.ai.model,
            "ai_configured": settings.ai.provider != AiProvider::Disabled,
            "ai_auto_analyze": settings.ai.auto_analyze,
            "installed_models": installed,
            "server_found": preflight.server_path.is_some(),
            "whisper_found": preflight.whisper_path.is_some(),
            "sherpa_found": preflight.sherpa_path.is_some(),
            "server_path": preflight.server_path.map(|p| platform::redact_home_paths(&p)),
            "preflight_issues": preflight.issues,
            "recordings_count": rec_count,
        });
        serde_json::to_string_pretty(&raw).unwrap_or_default()
    }

    pub fn shutdown(&self) {
        self.download_cancel.store(true, Ordering::Release);
        self.batch_cancel.store(true, Ordering::Release);
        if let Some(ctx) = self.active_recording.lock().unwrap().take() {
            ctx.stop_ticker.store(true, Ordering::Release);
            if let Some(live) = ctx.live_transcriber.lock().unwrap().take() {
                let _ = live.finish();
            }
        }
        self.server_manager.stop();
        self.llama_manager.shutdown();
        if let Some(server) = &self.audio_server {
            server.shutdown();
        }
    }

    fn build_transcribe_options(&self, settings: &AppSettings) -> Option<TranscribeOptions> {
        let chosen_model = if settings.model_id.engine() == settings.asr_engine
            && self.assets.has_model(settings.model_id)
        {
            settings.model_id
        } else {
            self.assets
                .installed_models()
                .into_iter()
                .find(|m| m.engine() == settings.asr_engine)?
        };

        let engine = match settings.asr_engine {
            AsrEngine::Whisper => {
                let server_path = self
                    .assets
                    .find_server_binary(settings.backend, settings.custom_binary_path.as_deref())?;
                TranscribeEngine::Whisper {
                    server_path,
                    model_path: self.assets.model_path(chosen_model),
                    backend: settings.backend,
                    language: settings.language.clone(),
                }
            }
            AsrEngine::GigaAm => {
                let binary_path = self
                    .assets
                    .find_sherpa_binary(settings.custom_sherpa_path.as_deref())?;
                let dir = self.assets.model_path(chosen_model);
                let model = match chosen_model {
                    ModelId::GigaAmV3E2eCtc => SherpaModelKind::GigaAmCtc {
                        model_path: dir.join("model.int8.onnx"),
                        tokens_path: dir.join("tokens.txt"),
                    },
                    ModelId::GigaAmV3E2eRnnt => SherpaModelKind::GigaAmRnnt {
                        encoder_path: dir.join("encoder.int8.onnx"),
                        decoder_path: dir.join("decoder.onnx"),
                        joiner_path: dir.join("joiner.onnx"),
                        tokens_path: dir.join("tokens.txt"),
                    },
                    _ => return None,
                };
                let threads = std::thread::available_parallelism()
                    .map(usize::from)
                    .unwrap_or(4)
                    .clamp(2, 6);
                TranscribeEngine::Sherpa {
                    binary_path,
                    model,
                    threads,
                }
            }
        };

        Some(TranscribeOptions {
            engine,
            vocabulary: settings.custom_vocabulary.clone(),
        })
    }

    fn recording_dir(&self, id: &str) -> PathBuf {
        self.data_root.join(RECORDINGS_DIR).join(id)
    }

    fn save_transcript_files(
        &self,
        id: &str,
        title: &str,
        turns: &[TranscriptTurn],
    ) -> Result<(), String> {
        let conv_id = ConversationId::parse(id).map_err(|e| e.to_string())?;
        let dir = self.recording_dir(id);
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

        let json_str = render_json(conv_id, turns).map_err(|e| e.to_string())?;
        let md_str = render_markdown(title, turns);

        let json_tmp = dir.join("transcript.json.part");
        fs::write(&json_tmp, json_str).map_err(|e| e.to_string())?;
        fs::rename(&json_tmp, dir.join("transcript.json")).map_err(|e| e.to_string())?;

        let md_tmp = dir.join("transcript.md.part");
        fs::write(&md_tmp, md_str).map_err(|e| e.to_string())?;
        fs::rename(&md_tmp, dir.join("transcript.md")).map_err(|e| e.to_string())?;
        {
            let conn = self.db.lock().unwrap();
            let _ = graph::index_conversation_transcript(&conn, id, title, turns);
        }
        Ok(())
    }

    fn load_turns(&self, id: &str) -> Vec<TranscriptTurn> {
        let path = self.recording_dir(id).join("transcript.json");
        let Ok(bytes) = fs::read(path) else {
            return Vec::new();
        };
        serde_json::from_slice::<TranscriptV1>(&bytes)
            .map(|doc| doc.turns)
            .unwrap_or_default()
    }

    fn save_analysis_files(&self, id: &str, analysis: &AnalysisV1) -> Result<(), String> {
        let dir = self.recording_dir(id);
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

        let json_str = serde_json::to_string_pretty(analysis).map_err(|e| e.to_string())?;
        let md_str = ai::render_analysis_markdown(analysis);

        let json_tmp = dir.join("analysis.json.part");
        fs::write(&json_tmp, json_str).map_err(|e| e.to_string())?;
        fs::rename(&json_tmp, dir.join("analysis.json")).map_err(|e| e.to_string())?;

        let md_tmp = dir.join("analysis.md.part");
        fs::write(&md_tmp, md_str).map_err(|e| e.to_string())?;
        fs::rename(&md_tmp, dir.join("analysis.md")).map_err(|e| e.to_string())?;
        Ok(())
    }

    fn upsert_analysis_row(&self, analysis: &AnalysisV1) -> Result<(), String> {
        let payload_json = serde_json::to_string(analysis).map_err(|e| e.to_string())?;
        self.db
            .lock()
            .unwrap()
            .execute(
                "INSERT OR REPLACE INTO analyses (conversation_id, generated_at_ms, model, title, summary, payload_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    analysis.conversation_id.to_string(),
                    analysis.generated_at_ms,
                    analysis.model,
                    analysis.title,
                    analysis.summary,
                    payload_json
                ],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    fn load_analysis(&self, id: &str) -> Option<AnalysisV1> {
        let from_db = self
            .db
            .lock()
            .unwrap()
            .query_row(
                "SELECT payload_json FROM analyses WHERE conversation_id = ?1",
                params![id],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<AnalysisV1>(&raw).ok());
        if from_db.is_some() {
            return from_db;
        }
        let path = self.recording_dir(id).join("analysis.json");
        fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<AnalysisV1>(&bytes).ok())
    }

    fn get_recording_title(&self, id: &str) -> Option<String> {
        self.db
            .lock()
            .unwrap()
            .query_row(
                "SELECT title FROM recordings WHERE id = ?1",
                params![id],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()
            .ok()
            .flatten()
            .flatten()
    }

    #[allow(clippy::too_many_arguments)]
    fn upsert_recording_row(
        &self,
        id: &str,
        title: &str,
        created_at_ms: i64,
        duration_ms: u64,
        status: &str,
        storage_bytes: u64,
        error_message: Option<&str>,
    ) -> Result<(), String> {
        self.db
            .lock()
            .unwrap()
            .execute(
                "INSERT OR REPLACE INTO recordings (id, title, created_at_ms, duration_ms, status, storage_bytes, error_message)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    id,
                    title,
                    created_at_ms,
                    duration_ms as i64,
                    status,
                    storage_bytes as i64,
                    error_message
                ],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    fn update_recording_status(
        &self,
        id: &str,
        status: &str,
        error_message: Option<&str>,
    ) -> Result<(), String> {
        self.db
            .lock()
            .unwrap()
            .execute(
                "UPDATE recordings SET status = ?1, error_message = ?2 WHERE id = ?3",
                params![status, error_message, id],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    fn list_recordings(&self) -> Vec<RecordingSummary> {
        let conn = self.db.lock().unwrap();
        let Ok(mut stmt) = conn.prepare(
            "SELECT r.id, r.title, r.created_at_ms, r.duration_ms, r.status, r.storage_bytes, r.error_message,
                    EXISTS(SELECT 1 FROM analyses a WHERE a.conversation_id = r.id) AS has_analysis
             FROM recordings r ORDER BY r.created_at_ms DESC LIMIT 200",
        ) else {
            return Vec::new();
        };
        let rows = stmt
            .query_map([], |row| {
                let id: String = row.get(0)?;
                let title: Option<String> = row.get(1)?;
                let created_at_ms: i64 = row.get(2)?;
                let duration_ms: i64 = row.get(3)?;
                let status: String = row.get(4)?;
                let storage_bytes: i64 = row.get(5)?;
                let error_message: Option<String> = row.get(6)?;
                let has_analysis: bool = row.get(7)?;
                let has_transcript = self.recording_dir(&id).join("transcript.json").exists();
                let has_analysis_file =
                    has_analysis || self.recording_dir(&id).join("analysis.json").exists();
                Ok(RecordingSummary {
                    conversation_id: id,
                    title: title.unwrap_or_else(|| "Запись".to_owned()),
                    created_at_ms,
                    duration_ms: duration_ms.max(0) as u64,
                    status,
                    storage_bytes: storage_bytes.max(0) as u64,
                    has_transcript,
                    has_analysis: has_analysis_file,
                    error_message,
                })
            })
            .ok();
        match rows {
            Some(iter) => iter.filter_map(Result::ok).collect(),
            None => Vec::new(),
        }
    }
}

fn load_settings(path: &Path) -> AppSettings {
    fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<AppSettings>(&bytes).ok())
        .unwrap_or_default()
}

fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn is_default_title(title: Option<&str>) -> bool {
    let trimmed = title.unwrap_or("").trim();
    trimmed.is_empty()
        || trimmed == "Запись"
        || trimmed == "Без названия"
        || trimmed.starts_with("Запись ")
        || trimmed.starts_with("Recording ")
}

fn format_local_time(unix_ms: i64) -> String {
    let secs = (unix_ms / 1000).rem_euclid(86_400);
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    format!("{h:02}:{m:02}")
}

fn rms_percent(samples: &[f32]) -> u8 {
    if samples.is_empty() {
        return 0;
    }
    let sum_sq: f64 = samples
        .iter()
        .filter(|s| s.is_finite())
        .map(|&s| f64::from(s) * f64::from(s))
        .sum();
    let rms = (sum_sq / samples.len() as f64).sqrt();
    if rms <= 1e-6 {
        return 0;
    }
    // Map -54 dBFS (room noise floor) .. -12 dBFS (loud speech) perceptually into 0..=100.
    let db = 20.0 * rms.log10();
    let norm = ((db + 54.0) / 42.0).clamp(0.0, 1.0);
    (norm.powf(0.85) * 100.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::rms_percent;

    #[test]
    fn maps_speech_levels_perceptually() {
        assert_eq!(rms_percent(&[]), 0);
        assert_eq!(rms_percent(&[0.0; 64]), 0);
        assert_eq!(rms_percent(&[0.001; 64]), 0);
        let soft = rms_percent(&[0.01; 64]);
        let normal = rms_percent(&[0.025; 64]);
        let loud = rms_percent(&[0.3; 64]);
        assert!((35..=45).contains(&soft), "soft={soft}");
        assert!((52..=65).contains(&normal), "normal={normal}");
        assert_eq!(loud, 100);
    }

    #[test]
    fn renames_speaker_in_transcript_files_and_preserves_other_speakers() {
        use std::sync::Arc;
        use voxi_domain::{ConversationId, TrackRole, TranscriptTurn};

        let tmp = tempfile::tempdir().unwrap();
        let backend =
            super::AppBackend::open(tmp.path().to_path_buf(), Arc::new(super::NullEmitter))
                .unwrap();
        let id = ConversationId::new().to_string();
        let turns = vec![
            TranscriptTurn {
                start_ms: 0,
                end_ms: 2_000,
                speaker: "Я".to_owned(),
                track: TrackRole::Microphone,
                text: "Привет".to_owned(),
            },
            TranscriptTurn {
                start_ms: 2_500,
                end_ms: 5_000,
                speaker: "Собеседник 1".to_owned(),
                track: TrackRole::System,
                text: "Привет, обсудим план".to_owned(),
            },
        ];
        backend.save_transcript_files(&id, "Синк", &turns).unwrap();
        backend
            .rename_speaker(id.clone(), "Собеседник 1".to_owned(), "Алексей".to_owned())
            .unwrap();

        let loaded = backend.load_turns(&id);
        assert_eq!(loaded[0].speaker, "Я");
        assert_eq!(loaded[1].speaker, "Алексей");
        let md = std::fs::read_to_string(backend.recording_dir(&id).join("transcript.md")).unwrap();
        assert!(md.contains("Алексей"));
        assert!(!md.contains("Собеседник 1"));
    }
}

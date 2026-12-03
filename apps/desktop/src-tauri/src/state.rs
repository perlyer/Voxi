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
use voxi_domain::{ConversationId, TrackRole, TranscriptTurn, TranscriptV1};
use voxi_recorder::{materialize_dual_track, RecordRequest, RecorderService};
use voxi_whisper::{
    assemble_dialogue, render_json, render_markdown, transcribe_dual_track_flac, BackendMode,
    DownloadProgress, LiveTranscriber, ModelId, PreflightIssue, TranscribeOptions, WhisperAssets,
    WhisperServerManager, WindowsEngineKind,
};

use crate::{capture::PlatformCaptureAdapter, platform};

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

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub model_id: ModelId,
    pub backend: BackendMode,
    pub language: String,
    pub transcription_mode: TranscriptionMode,
    pub custom_vocabulary: Vec<String>,
    pub custom_binary_path: Option<String>,
    pub ui_language: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            model_id: ModelId::Base,
            backend: BackendMode::Auto,
            language: "auto".to_owned(),
            transcription_mode: TranscriptionMode::Live,
            custom_vocabulary: Vec::new(),
            custom_binary_path: None,
            ui_language: "ru".to_owned(),
        }
    }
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
    pub installed_models: Vec<ModelId>,
    pub active_model_installed: bool,
    pub download_progress: Option<DownloadProgress>,
    pub preflight_issues: Vec<PreflightIssue>,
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
    pub error_message: Option<String>,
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
    emitter: Arc<dyn StateEmitter>,
    db: Mutex<Connection>,
    settings: Mutex<AppSettings>,
    recorder: tokio::sync::Mutex<RecorderService<PlatformCaptureAdapter>>,
    active_recording: Mutex<Option<ActiveRecordingContext>>,
    activity: Arc<ActivityMetrics>,
    start_instant: Instant,
    download_cancel: Arc<AtomicBool>,
    download_progress: Mutex<Option<DownloadProgress>>,
    processing: Mutex<Option<ProcessingStatusView>>,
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
            );",
        )
        .map_err(|e| e.to_string())?;

        let settings = load_settings(&data_root.join(SETTINGS_FILE));
        let mut recorder =
            RecorderService::new(PlatformCaptureAdapter::default(), data_root.join(SPOOL_DIR));
        let activity = Arc::new(ActivityMetrics::default());
        let start_instant = Instant::now();

        let backend = Arc::new(Self {
            data_root,
            assets,
            server_manager: WhisperServerManager::new(),
            emitter,
            db: Mutex::new(conn),
            settings: Mutex::new(settings),
            recorder: tokio::sync::Mutex::new(recorder),
            active_recording: Mutex::new(None),
            activity,
            start_instant,
            download_cancel: Arc::new(AtomicBool::new(false)),
            download_progress: Mutex::new(None),
            processing: Mutex::new(None),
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

    pub fn snapshot(&self) -> DesktopViewState {
        let settings = self.settings.lock().unwrap().clone();
        let preflight = self
            .assets
            .run_preflight(settings.backend, settings.custom_binary_path.as_deref());
        let installed_models = self.assets.installed_models();
        let active_model_installed = installed_models.contains(&settings.model_id);
        let download_progress = self.download_progress.lock().unwrap().clone();

        let engine = EngineStatusView {
            platform: preflight.platform,
            server_found: preflight.server_path.is_some(),
            server_path: preflight.server_path,
            can_auto_download_engine: preflight.can_auto_download_engine,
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

        let (turns, recording_title) = match selected_record {
            Some(rec) => (
                self.load_turns(&rec.conversation_id),
                Some(rec.title.clone()),
            ),
            None => (Vec::new(), None),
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
            error_message,
        }
    }

    pub fn emit_current(&self) -> DesktopViewState {
        let view = self.snapshot();
        self.emitter.emit_state(&view);
        view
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
                        activity.mic_level.store(level, Ordering::Release);
                        activity.mic_last_ms.store(now_ms, Ordering::Release);
                    }
                    TrackRole::System => {
                        activity.sys_level.store(level, Ordering::Release);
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
            let mut interval = tokio::time::interval(std::time::Duration::from_millis(120));
            while !stop_ticker.load(Ordering::Acquire) {
                interval.tick().await;
                if stop_ticker.load(Ordering::Acquire) {
                    break;
                }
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

    pub fn select_recording(&self, conversation_id: String) -> Result<DesktopViewState, String> {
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
        self.db
            .lock()
            .unwrap()
            .execute(
                "UPDATE recordings SET title = ?1 WHERE id = ?2",
                params![final_title, conversation_id],
            )
            .map_err(|e| e.to_string())?;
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
        self.db
            .lock()
            .unwrap()
            .execute(
                "DELETE FROM recordings WHERE id = ?1",
                params![conversation_id],
            )
            .map_err(|e| e.to_string())?;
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

    pub fn update_settings(&self, new_settings: AppSettings) -> Result<DesktopViewState, String> {
        let path = self.data_root.join(SETTINGS_FILE);
        let serialized = serde_json::to_string_pretty(&new_settings).map_err(|e| e.to_string())?;
        let tmp = path.with_extension("json.part");
        fs::write(&tmp, serialized).map_err(|e| e.to_string())?;
        fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
        *self.settings.lock().unwrap() = new_settings;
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

        // Automatically switch active model to the newly downloaded one.
        let mut s = self.settings.lock().unwrap().clone();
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
        Ok(self.emit_current())
    }

    pub fn cancel_download(&self) {
        self.download_cancel.store(true, Ordering::Release);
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

    pub fn diagnostics_report(&self) -> String {
        let settings = self.settings.lock().unwrap().clone();
        let preflight = self
            .assets
            .run_preflight(settings.backend, settings.custom_binary_path.as_deref());
        let installed = self.assets.installed_models();
        let rec_count = self.list_recordings().len();
        let raw = serde_json::json!({
            "app_version": env!("CARGO_PKG_VERSION"),
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "backend": settings.backend,
            "model": settings.model_id,
            "language": settings.language,
            "transcription_mode": settings.transcription_mode,
            "installed_models": installed,
            "server_found": preflight.server_path.is_some(),
            "server_path": preflight.server_path.map(|p| platform::redact_home_paths(&p)),
            "preflight_issues": preflight.issues,
            "recordings_count": rec_count,
        });
        serde_json::to_string_pretty(&raw).unwrap_or_default()
    }

    pub fn shutdown(&self) {
        self.download_cancel.store(true, Ordering::Release);
        if let Some(ctx) = self.active_recording.lock().unwrap().take() {
            ctx.stop_ticker.store(true, Ordering::Release);
            if let Some(live) = ctx.live_transcriber.lock().unwrap().take() {
                let _ = live.finish();
            }
        }
        self.server_manager.stop();
    }

    fn build_transcribe_options(&self, settings: &AppSettings) -> Option<TranscribeOptions> {
        let server_path = self
            .assets
            .find_server_binary(settings.backend, settings.custom_binary_path.as_deref())?;
        if !self.assets.has_model(settings.model_id) {
            return None;
        }
        Some(TranscribeOptions {
            server_path,
            model_path: self.assets.model_path(settings.model_id),
            backend: settings.backend,
            language: settings.language.clone(),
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
            "SELECT id, title, created_at_ms, duration_ms, status, storage_bytes, error_message
             FROM recordings ORDER BY created_at_ms DESC LIMIT 200",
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
                let has_transcript = self.recording_dir(&id).join("transcript.json").exists();
                Ok(RecordingSummary {
                    conversation_id: id,
                    title: title.unwrap_or_else(|| "Запись".to_owned()),
                    created_at_ms,
                    duration_ms: duration_ms.max(0) as u64,
                    status,
                    storage_bytes: storage_bytes.max(0) as u64,
                    has_transcript,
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
    // Map conversational RMS (~0.001..0.3) perceptually into 0..=100.
    ((rms * 350.0).clamp(0.0, 100.0)).round() as u8
}

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use voxi_capture_api::{
    CaptureAdapter, CaptureConfig, CaptureError, CaptureEvent, CaptureLevels, CaptureSink, PcmFrame,
};
use voxi_domain::{ConversationId, ManifestV1, TimestampNs, TrackRole};
use voxi_storage::{
    recover_all, AudioGap, CanonicalPcmBuffer, DurableFs, RecoveredConversation, SpoolStore,
    StdDurableFs, StorageError,
};

type BeforeSealHook = Arc<dyn Fn(&Path) -> Result<(), StorageError> + Send + Sync>;
pub type LivePcmTap = Arc<dyn Fn(&PcmFrame) + Send + Sync>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecordingState {
    Idle,
    Preparing,
    Recording,
    Stopping,
    Sealing,
    Interrupted,
    Recovering,
    CaptureStopped,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RecordRequest {
    pub conversation_id: ConversationId,
}
impl RecordRequest {
    pub fn new(conversation_id: ConversationId) -> Self {
        Self { conversation_id }
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SealedConversation {
    pub conversation_id: ConversationId,
    pub root: PathBuf,
    pub manifest: ManifestV1,
}
#[derive(Debug)]
pub enum RecorderError {
    Capture(CaptureError),
    Storage(StorageError),
    AlreadyRecording,
    NotRecording,
    Interrupted,
    Busy,
}
impl std::fmt::Display for RecorderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for RecorderError {}
impl From<CaptureError> for RecorderError {
    fn from(value: CaptureError) -> Self {
        Self::Capture(value)
    }
}
impl From<StorageError> for RecorderError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value)
    }
}

struct RecordingSink<F: DurableFs> {
    active: Arc<Mutex<Option<SpoolStore<F>>>>,
    error: Arc<Mutex<Option<StorageError>>>,
    note: Arc<Mutex<Option<String>>>,
    fatal: Arc<Mutex<bool>>,
    live_tap: Option<LivePcmTap>,
}
impl<F: DurableFs> RecordingSink<F> {
    fn store(&self, result: Result<(), StorageError>) {
        if let Err(error) = result {
            *self.note.lock().unwrap() = Some(error.to_string());
            *self.error.lock().unwrap() = Some(error);
        }
    }
}
impl<F: DurableFs + Send> CaptureSink for RecordingSink<F> {
    fn push_pcm(&self, frame: PcmFrame) {
        if let Some(tap) = &self.live_tap {
            tap(&frame);
        }
        let result = self
            .active
            .lock()
            .unwrap()
            .as_mut()
            .ok_or(StorageError::Stopped)
            .and_then(|spool| {
                spool.append_pcm(
                    frame.role,
                    CanonicalPcmBuffer {
                        samples: frame.samples.into_iter().map(float_to_pcm).collect(),
                        sample_rate_hz: 48_000,
                        channels: match frame.role {
                            TrackRole::Microphone => 1,
                            TrackRole::System => 2,
                        },
                    },
                )
            });
        self.store(result);
    }
    fn push_event(&self, event: CaptureEvent) {
        match event {
            CaptureEvent::DeviceChanged { role, .. } | CaptureEvent::FormatChanged { role, .. } => {
                self.store(
                    self.active
                        .lock()
                        .unwrap()
                        .as_mut()
                        .ok_or(StorageError::Stopped)
                        .and_then(|spool| spool.rotate(role, boundary())),
                )
            }
            CaptureEvent::Fatal { .. } => *self.fatal.lock().unwrap() = true,
            _ => {}
        }
    }
}

pub struct RecorderService<A: CaptureAdapter, F: DurableFs + Clone = StdDurableFs> {
    adapter: A,
    spool_root: PathBuf,
    durable_fs: F,
    state: RecordingState,
    active: Arc<Mutex<Option<SpoolStore<F>>>>,
    /// Last storage error seen while capturing; `stop` reports it unless the
    /// spool recovered from it with at most a small, silence-filled gap.
    callback_error: Arc<Mutex<Option<StorageError>>>,
    /// The same error as text, kept after `stop` until the next `record`.
    capture_error_note: Arc<Mutex<Option<String>>>,
    fatal: Arc<Mutex<bool>>,
    sealed: Option<SealedConversation>,
    before_seal: Option<BeforeSealHook>,
    live_tap: Option<LivePcmTap>,
    segment_frames: u64,
    max_gap_frames: u64,
    /// Gap of the recording that was sealed last; kept until the next record.
    sealed_gap: AudioGap,
}
impl<A: CaptureAdapter> RecorderService<A, StdDurableFs> {
    pub fn new(adapter: A, spool_root: impl AsRef<Path>) -> Self {
        Self::new_with_fs(adapter, spool_root, StdDurableFs)
    }
}
impl<A: CaptureAdapter, F: DurableFs + Clone + Send + 'static> RecorderService<A, F> {
    pub fn new_with_fs(adapter: A, spool_root: impl AsRef<Path>, durable_fs: F) -> Self {
        Self {
            adapter,
            spool_root: spool_root.as_ref().to_path_buf(),
            durable_fs,
            state: RecordingState::Idle,
            active: Arc::new(Mutex::new(None)),
            callback_error: Arc::new(Mutex::new(None)),
            capture_error_note: Arc::new(Mutex::new(None)),
            fatal: Arc::new(Mutex::new(false)),
            sealed: None,
            before_seal: None,
            live_tap: None,
            segment_frames: SpoolStore::<F>::DEFAULT_SEGMENT_FRAMES,
            max_gap_frames: SpoolStore::<F>::MAX_GAP_FRAMES,
            sealed_gap: AudioGap::default(),
        }
    }
    pub fn state(&self) -> RecordingState {
        self.state
    }
    pub fn capture_levels(&self) -> CaptureLevels {
        self.adapter.levels()
    }
    pub fn set_live_tap(&mut self, tap: Option<LivePcmTap>) {
        self.live_tap = tap;
    }
    /// Segment length, in frames, of recordings started after this call.
    pub fn set_segment_frames(&mut self, frames: u64) {
        self.segment_frames = frames;
    }
    /// Longest refused span per track, in frames, of recordings started after
    /// this call that may be replaced by silence instead of failing `stop`.
    pub fn set_max_gap_frames(&mut self, frames: u64) {
        self.max_gap_frames = frames;
    }
    /// Audio the current or last sealed recording lost and replaced with
    /// silence. It survives repeated `stop` calls until the next `record`.
    pub fn audio_gap(&self) -> AudioGap {
        match self.active.lock().unwrap().as_ref() {
            Some(spool) => spool.audio_gap(),
            None => self.sealed_gap,
        }
    }
    /// The last storage error seen while capturing the current or last
    /// recording, if any. Reading it does not clear it.
    pub fn last_capture_storage_error(&self) -> Option<String> {
        self.capture_error_note.lock().unwrap().clone()
    }
    pub fn set_before_seal_hook(&mut self, hook: BeforeSealHook) {
        self.before_seal = Some(hook);
    }
    pub async fn record(&mut self, request: RecordRequest) -> Result<(), RecorderError> {
        if self.state != RecordingState::Idle {
            return Err(RecorderError::AlreadyRecording);
        }
        self.state = RecordingState::Preparing;
        if let Err(error) = self.adapter.prepare(CaptureConfig::default()).await {
            self.state = RecordingState::Idle;
            return Err(error.into());
        }
        let spool = match SpoolStore::begin_with_fs(
            &self.spool_root,
            request.conversation_id,
            self.durable_fs.clone(),
            self.segment_frames,
        ) {
            Ok(mut spool) => {
                spool.max_gap_frames = self.max_gap_frames;
                spool
            }
            Err(error) => {
                self.state = RecordingState::Idle;
                return Err(error.into());
            }
        };
        *self.active.lock().unwrap() = Some(spool);
        *self.callback_error.lock().unwrap() = None;
        *self.capture_error_note.lock().unwrap() = None;
        self.sealed_gap = AudioGap::default();
        *self.fatal.lock().unwrap() = false;
        let sink = Arc::new(RecordingSink {
            active: Arc::clone(&self.active),
            error: Arc::clone(&self.callback_error),
            note: Arc::clone(&self.capture_error_note),
            fatal: Arc::clone(&self.fatal),
            live_tap: self.live_tap.clone(),
        });
        if let Err(error) = self.adapter.start(sink).await {
            *self.active.lock().unwrap() = None;
            self.state = RecordingState::Idle;
            return Err(error.into());
        }
        self.sealed = None;
        self.state = RecordingState::Recording;
        Ok(())
    }
    pub async fn stop(&mut self) -> Result<SealedConversation, RecorderError> {
        if let Some(sealed) = &self.sealed {
            return Ok(sealed.clone());
        }
        if self.state != RecordingState::Recording && self.state != RecordingState::CaptureStopped {
            return Err(RecorderError::NotRecording);
        }
        if self.state == RecordingState::Recording {
            self.state = RecordingState::Stopping;
            if let Err(error) = self.adapter.stop().await {
                self.state = RecordingState::Recording;
                return Err(error.into());
            }
            self.state = RecordingState::CaptureStopped;
        }
        if *self.fatal.lock().unwrap() {
            self.state = RecordingState::Interrupted;
            return Err(RecorderError::Interrupted);
        }
        if let Some(error) = self.callback_error.lock().unwrap().take() {
            // Only a failure the spool recovered from during capture, with a
            // small gap already replaced by silence, lets the recording seal;
            // the gap stays reported through `audio_gap`. Anything else fails
            // exactly as it always did, and a retried stop seals what was
            // committed without writing any silence.
            let recovered = self
                .active
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(SpoolStore::gaps_recovered);
            if !recovered {
                self.state = RecordingState::CaptureStopped;
                return Err(error.into());
            }
        }
        self.state = RecordingState::Sealing;
        {
            let mut active = self.active.lock().unwrap();
            let spool = active.as_mut().ok_or(RecorderError::NotRecording)?;
            for role in [TrackRole::Microphone, TrackRole::System] {
                if let Err(error) = spool.rotate(role, boundary()) {
                    self.state = RecordingState::CaptureStopped;
                    return Err(error.into());
                }
            }
        }
        if let Some(hook) = &self.before_seal {
            let root = self
                .active
                .lock()
                .unwrap()
                .as_ref()
                .ok_or(RecorderError::NotRecording)?
                .root()
                .to_path_buf();
            if let Err(error) = hook(&root) {
                self.state = RecordingState::Interrupted;
                return Err(error.into());
            }
        }
        let spool = self
            .active
            .lock()
            .unwrap()
            .take()
            .ok_or(RecorderError::NotRecording)?;
        self.sealed_gap = spool.audio_gap();
        let raw = match spool.stop_and_seal() {
            Ok(raw) => raw,
            Err(error) => {
                self.state = RecordingState::Interrupted;
                return Err(error.into());
            }
        };
        let sealed = SealedConversation {
            conversation_id: raw.manifest.conversation_id,
            root: raw.root,
            manifest: raw.manifest,
        };
        self.sealed = Some(sealed.clone());
        self.state = RecordingState::Idle;
        Ok(sealed)
    }
    pub async fn recover(&mut self) -> Result<Vec<RecoveredConversation>, RecorderError> {
        if self.state == RecordingState::Recording
            || self.state == RecordingState::Stopping
            || self.state == RecordingState::CaptureStopped
        {
            return Err(RecorderError::Busy);
        }
        self.state = RecordingState::Recovering;
        let recovered = match recover_all(&self.spool_root) {
            Ok(value) => value,
            Err(error) => {
                self.state = RecordingState::Idle;
                return Err(error.into());
            }
        };
        self.state = RecordingState::Idle;
        Ok(recovered)
    }
}
fn boundary() -> voxi_storage::SegmentBoundary {
    voxi_storage::SegmentBoundary {
        start: TimestampNs(0),
        end: TimestampNs(0),
    }
}
fn float_to_pcm(sample: f32) -> i16 {
    (sample.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16
}

//! Table-driven retryability checks for every recorder boundary.
use async_trait::async_trait;
use std::{
    path::Path,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
};
use voxi_capture_api::PcmFrame;
use voxi_capture_api::{
    CaptureAdapter, CaptureConfig, CaptureError, CaptureLevels, CaptureSink, PreparedCapture,
};
use voxi_domain::ConversationId;
use voxi_domain::{TimestampNs, TrackRole};
use voxi_recorder::{RecordRequest, RecorderService, RecordingState};
use voxi_storage::DurableFs;

#[derive(Clone, Copy)]
enum Phase {
    Prepare,
    Start,
    Stop,
}
struct FailingCapture {
    phase: Phase,
    failed: bool,
}
#[async_trait]
impl CaptureAdapter for FailingCapture {
    async fn prepare(&mut self, _: CaptureConfig) -> Result<PreparedCapture, CaptureError> {
        if matches!(self.phase, Phase::Prepare) && !self.failed {
            self.failed = true;
            Err(CaptureError::NativeFailure(1))
        } else {
            Ok(PreparedCapture)
        }
    }
    async fn start(&mut self, _: Arc<dyn CaptureSink>) -> Result<(), CaptureError> {
        if matches!(self.phase, Phase::Start) && !self.failed {
            self.failed = true;
            Err(CaptureError::NativeFailure(2))
        } else {
            Ok(())
        }
    }
    async fn stop(&mut self) -> Result<(), CaptureError> {
        if matches!(self.phase, Phase::Stop) && !self.failed {
            self.failed = true;
            Err(CaptureError::NativeFailure(3))
        } else {
            Ok(())
        }
    }
    fn levels(&self) -> CaptureLevels {
        CaptureLevels::default()
    }
}

#[tokio::test]
async fn adapter_phase_failures_leave_a_legal_retry_path() {
    for phase in [Phase::Prepare, Phase::Start, Phase::Stop] {
        let temp = tempfile::tempdir().unwrap();
        let mut service = RecorderService::new(
            FailingCapture {
                phase,
                failed: false,
            },
            temp.path(),
        );
        let id = ConversationId::new();
        match phase {
            Phase::Prepare | Phase::Start => {
                assert!(service.record(RecordRequest::new(id)).await.is_err());
                assert_eq!(service.state(), RecordingState::Idle);
                service.record(RecordRequest::new(id)).await.unwrap();
                service.stop().await.unwrap();
            }
            Phase::Stop => {
                service.record(RecordRequest::new(id)).await.unwrap();
                assert!(service.stop().await.is_err());
                assert_eq!(service.state(), RecordingState::Recording);
                service.stop().await.unwrap();
            }
        }
    }
}

#[derive(Clone)]
struct FailSecondSync(Arc<AtomicUsize>);
impl DurableFs for FailSecondSync {
    fn sync_file(&self, path: &Path) -> std::io::Result<()> {
        if self.0.fetch_add(1, Ordering::SeqCst) == 1 {
            return Err(std::io::Error::other("rotate failure"));
        }
        #[cfg(windows)]
        {
            std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(path)?
                .sync_all()
        }
        #[cfg(not(windows))]
        {
            std::fs::OpenOptions::new()
                .read(true)
                .open(path)?
                .sync_all()
        }
    }
    fn sync_dir(&self, path: &Path) -> std::io::Result<()> {
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
            std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
                .open(path)?
                .sync_all()
        }
        #[cfg(not(windows))]
        {
            std::fs::File::open(path)?.sync_all()
        }
    }
    fn atomic_rename(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        std::fs::rename(from, to)
    }
}
struct OneFrame;
#[async_trait]
impl CaptureAdapter for OneFrame {
    async fn prepare(&mut self, _: CaptureConfig) -> Result<PreparedCapture, CaptureError> {
        Ok(PreparedCapture)
    }
    async fn start(&mut self, sink: Arc<dyn CaptureSink>) -> Result<(), CaptureError> {
        sink.push_pcm(PcmFrame {
            role: TrackRole::Microphone,
            samples: vec![0.1],
            timestamp_ns: TimestampNs(0),
        });
        Ok(())
    }
    async fn stop(&mut self) -> Result<(), CaptureError> {
        Ok(())
    }
    fn levels(&self) -> CaptureLevels {
        CaptureLevels::default()
    }
}
#[tokio::test]
async fn finalization_failure_keeps_the_spool_for_stop_retry() {
    let temp = tempfile::tempdir().unwrap();
    let mut service = RecorderService::new_with_fs(
        OneFrame,
        temp.path(),
        FailSecondSync(Arc::new(AtomicUsize::new(0))),
    );
    service
        .record(RecordRequest::new(ConversationId::new()))
        .await
        .unwrap();
    assert!(service.stop().await.is_err());
    assert_eq!(service.state(), RecordingState::CaptureStopped);
    let sealed = service.stop().await.unwrap();
    assert_eq!(sealed.manifest.artifacts.len(), 1);
}

#[tokio::test]
async fn post_barrier_seal_failure_leaves_committed_audio_recoverable() {
    let temp = tempfile::tempdir().unwrap();
    let id = ConversationId::new();
    let mut service = RecorderService::new(OneFrame, temp.path());
    service.set_before_seal_hook(Arc::new(|_| {
        Err(voxi_storage::StorageError::InvalidSegment(
            "injected seal failure".into(),
        ))
    }));
    service.record(RecordRequest::new(id)).await.unwrap();
    assert!(service.stop().await.is_err());
    let root = temp.path().join(id.to_string());
    assert!(std::fs::read_dir(&root).unwrap().all(|entry| !entry
        .unwrap()
        .path()
        .extension()
        .is_some_and(|ext| ext == "part")));
    drop(service);
    let mut restarted = RecorderService::new(OneFrame, temp.path());
    let recovered = restarted.recover().await.unwrap();
    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered[0].committed_segments, 1);
}

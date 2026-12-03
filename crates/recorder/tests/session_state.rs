use std::sync::Arc;

use async_trait::async_trait;
use voxi_capture_api::{
    CaptureAdapter, CaptureConfig, CaptureError, CaptureEvent, CaptureLevels, CaptureSink,
    PcmFrame, PreparedCapture,
};
use voxi_domain::{ConversationId, TimestampNs, TrackRole};
use voxi_recorder::{RecordRequest, RecorderService};
use voxi_storage::recover_all;

struct SyntheticCapture;

#[async_trait]
impl CaptureAdapter for SyntheticCapture {
    async fn prepare(&mut self, _: CaptureConfig) -> Result<PreparedCapture, CaptureError> {
        Ok(PreparedCapture)
    }

    async fn start(&mut self, _: Arc<dyn CaptureSink>) -> Result<(), CaptureError> {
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
async fn stop_is_idempotent() {
    let temporary_directory = tempfile::tempdir().unwrap();
    let conversation_id = ConversationId::new();
    let mut service = RecorderService::new(SyntheticCapture, temporary_directory.path());
    service
        .record(RecordRequest::new(conversation_id))
        .await
        .unwrap();

    let first = service.stop().await.unwrap();
    let second = service.stop().await.unwrap();

    assert_eq!(first.conversation_id, second.conversation_id);
    assert_eq!(service.state(), voxi_recorder::RecordingState::Idle);
}

struct DeviceChangingCapture;

#[async_trait]
impl CaptureAdapter for DeviceChangingCapture {
    async fn prepare(&mut self, _: CaptureConfig) -> Result<PreparedCapture, CaptureError> {
        Ok(PreparedCapture)
    }
    async fn start(&mut self, sink: Arc<dyn CaptureSink>) -> Result<(), CaptureError> {
        sink.push_pcm(PcmFrame {
            role: TrackRole::Microphone,
            samples: vec![0.1],
            timestamp_ns: TimestampNs(1),
        });
        sink.push_pcm(PcmFrame {
            role: TrackRole::System,
            samples: vec![0.1, 0.1],
            timestamp_ns: TimestampNs(1),
        });
        sink.push_event(CaptureEvent::DeviceChanged {
            role: TrackRole::Microphone,
            endpoint_id: 0,
        });
        sink.push_pcm(PcmFrame {
            role: TrackRole::Microphone,
            samples: vec![0.2],
            timestamp_ns: TimestampNs(2),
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
async fn device_change_rotates_only_the_affected_track() {
    let temporary_directory = tempfile::tempdir().unwrap();
    let mut service = RecorderService::new(DeviceChangingCapture, temporary_directory.path());
    service
        .record(RecordRequest::new(ConversationId::new()))
        .await
        .unwrap();

    let sealed = service.stop().await.unwrap();
    let mut artifacts: Vec<_> = sealed
        .manifest
        .artifacts
        .iter()
        .map(|artifact| artifact.relative_path.as_str())
        .collect();
    artifacts.sort_unstable();

    assert_eq!(
        artifacts,
        ["microphone_0.flac", "microphone_1.flac", "system_0.flac"]
    );
}

#[tokio::test]
async fn live_callback_is_durable_before_a_crash() {
    let temporary_directory = tempfile::tempdir().unwrap();
    let conversation_id = ConversationId::new();
    let mut service = RecorderService::new(DeviceChangingCapture, temporary_directory.path());
    service
        .record(RecordRequest::new(conversation_id))
        .await
        .unwrap();
    drop(service);

    let recovered = recover_all(temporary_directory.path()).unwrap();
    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered[0].committed_segments, 1);
}

#[tokio::test]
async fn recover_rejects_an_active_recording_without_destroying_its_tail() {
    let temporary_directory = tempfile::tempdir().unwrap();
    let mut service = RecorderService::new(DeviceChangingCapture, temporary_directory.path());
    service
        .record(RecordRequest::new(ConversationId::new()))
        .await
        .unwrap();
    assert!(service.recover().await.is_err());
    assert_eq!(service.state(), voxi_recorder::RecordingState::Recording);
    assert!(service.stop().await.is_ok());
}

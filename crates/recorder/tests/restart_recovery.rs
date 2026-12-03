use std::sync::Arc;

use async_trait::async_trait;
use voxi_capture_api::{
    CaptureAdapter, CaptureConfig, CaptureError, CaptureLevels, CaptureSink, PreparedCapture,
};
use voxi_domain::ConversationId;
use voxi_recorder::{RecordRequest, RecorderService};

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
async fn restart_recovers_a_sealed_conversation_without_duplicate_queue_entry() {
    let temporary_directory = tempfile::tempdir().unwrap();
    let conversation_id = ConversationId::new();
    let mut first_process = RecorderService::new(SyntheticCapture, temporary_directory.path());
    first_process
        .record(RecordRequest::new(conversation_id))
        .await
        .unwrap();
    first_process.stop().await.unwrap();
    drop(first_process);

    let mut restarted = RecorderService::new(SyntheticCapture, temporary_directory.path());
    let recovered = restarted.recover().await.unwrap();

    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered[0].conversation_id, conversation_id);
}

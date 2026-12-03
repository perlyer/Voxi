use std::sync::Arc;

use async_trait::async_trait;
use voxi_capture_api::{
    CaptureAdapter, CaptureConfig, CaptureError, CaptureLevels, CaptureMetrics, CaptureSink,
    PreparedCapture,
};

#[cfg(target_os = "macos")]
use voxi_capture_macos::MacOsCaptureAdapter;

#[cfg(windows)]
use voxi_capture_windows::WindowsCaptureAdapter;

#[cfg(target_os = "linux")]
use voxi_capture_linux::LinuxCaptureAdapter;

#[derive(Default)]
pub struct PlatformCaptureAdapter {
    #[cfg(target_os = "macos")]
    inner: MacOsCaptureAdapter,
    #[cfg(windows)]
    inner: WindowsCaptureAdapter,
    #[cfg(target_os = "linux")]
    inner: LinuxCaptureAdapter,
}

#[async_trait]
impl CaptureAdapter for PlatformCaptureAdapter {
    async fn prepare(&mut self, config: CaptureConfig) -> Result<PreparedCapture, CaptureError> {
        self.inner.prepare(config).await
    }

    async fn start(&mut self, sink: Arc<dyn CaptureSink>) -> Result<(), CaptureError> {
        self.inner.start(sink).await
    }

    async fn stop(&mut self) -> Result<(), CaptureError> {
        self.inner.stop().await
    }

    fn levels(&self) -> CaptureLevels {
        self.inner.levels()
    }

    fn metrics(&self) -> CaptureMetrics {
        self.inner.metrics()
    }
}

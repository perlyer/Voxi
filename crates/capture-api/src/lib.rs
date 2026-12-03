use std::sync::Arc;

use async_trait::async_trait;
use voxi_domain::{TimestampNs, TrackRole};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CaptureConfig {
    pub system_sample_rate: u32,
    pub excludes_current_process_audio: bool,
}

impl Default for CaptureConfig {
    fn default() -> Self {
        Self {
            system_sample_rate: 48_000,
            excludes_current_process_audio: true,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PreparedCapture;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CaptureLevels {
    pub system_rms: Option<f32>,
    pub microphone_rms: Option<f32>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CaptureMetrics {
    pub dropped_system_frames: u64,
    pub dropped_microphone_frames: u64,
    pub dropped_control_events: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CaptureEvent {
    PermissionDenied,
    DeviceObserved {
        role: TrackRole,
        endpoint_id: u32,
    },
    DeviceChanged {
        role: TrackRole,
        endpoint_id: u32,
    },
    FormatChanged {
        role: TrackRole,
        sample_rate: u32,
        channels: u32,
    },
    Gap {
        role: TrackRole,
        timestamp_ns: TimestampNs,
    },
    Overrun {
        role: TrackRole,
        timestamp_ns: TimestampNs,
    },
    Fatal {
        code: u32,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct PcmFrame {
    pub role: TrackRole,
    pub samples: Vec<f32>,
    pub timestamp_ns: TimestampNs,
}

pub trait CaptureSink: Send + Sync {
    fn push_pcm(&self, frame: PcmFrame);
    fn push_event(&self, _event: CaptureEvent) {}
}

#[derive(Debug)]
pub enum CaptureError {
    UnsupportedPlatform,
    InvalidLifecycle,
    NativeFailure(u32),
}

impl std::fmt::Display for CaptureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnsupportedPlatform => {
                f.write_str("audio capture is not supported on this platform")
            }
            Self::InvalidLifecycle => f.write_str("invalid capture lifecycle transition"),
            Self::NativeFailure(code) => write!(f, "native capture failure: {code}"),
        }
    }
}

impl std::error::Error for CaptureError {}

#[async_trait]
pub trait CaptureAdapter: Send {
    async fn prepare(&mut self, config: CaptureConfig) -> Result<PreparedCapture, CaptureError>;
    async fn start(&mut self, sink: Arc<dyn CaptureSink>) -> Result<(), CaptureError>;
    async fn stop(&mut self) -> Result<(), CaptureError>;
    fn levels(&self) -> CaptureLevels;
    fn metrics(&self) -> CaptureMetrics {
        CaptureMetrics::default()
    }
}

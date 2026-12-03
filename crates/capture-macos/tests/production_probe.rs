#[allow(dead_code)]
#[path = "../src/bin/voxi-production-capture-probe.rs"]
mod probe;

use std::{process::Command, sync::Arc};

use async_trait::async_trait;
use probe::{
    deadline_after, frame, frame_at, microphone_boundaries_resumed, read_report, run_with_adapter,
    write_report_atomically, ProbeSink, ReportEvent,
};
use voxi_capture_api::{
    CaptureAdapter, CaptureConfig, CaptureError, CaptureEvent, CaptureLevels, CaptureMetrics,
    CaptureSink, PreparedCapture,
};
use voxi_domain::{TimestampNs, TrackRole};

fn abs_report_path() -> String {
    std::env::temp_dir()
        .join("voxi-production-capture-probe-test.json")
        .to_string_lossy()
        .into_owned()
}

fn arguments(seconds: u64) -> probe::Arguments {
    probe::parse_arguments([
        "--seconds".to_owned(),
        seconds.to_string(),
        "--output".to_owned(),
        abs_report_path(),
    ])
    .unwrap()
}

struct StartThenStopAdapter;

impl StartThenStopAdapter {
    fn new() -> Self {
        Self
    }
}

#[async_trait]
impl CaptureAdapter for StartThenStopAdapter {
    async fn prepare(&mut self, _config: CaptureConfig) -> Result<PreparedCapture, CaptureError> {
        Ok(PreparedCapture)
    }

    async fn start(&mut self, sink: Arc<dyn CaptureSink>) -> Result<(), CaptureError> {
        sink.push_pcm(frame_at(TrackRole::System, &[0.5], 11));
        sink.push_pcm(frame_at(TrackRole::Microphone, &[0.25], 12));
        Ok(())
    }

    async fn stop(&mut self) -> Result<(), CaptureError> {
        Ok(())
    }

    fn levels(&self) -> CaptureLevels {
        CaptureLevels::default()
    }

    fn metrics(&self) -> CaptureMetrics {
        CaptureMetrics {
            dropped_system_frames: 2,
            dropped_microphone_frames: 3,
            dropped_control_events: 0,
        }
    }
}

struct FailingStartAdapter;

impl FailingStartAdapter {
    fn with_evidence() -> Self {
        Self
    }
}

#[derive(Default)]
struct FailedStartWithLiveMetricsAdapter {
    metrics: CaptureMetrics,
}

#[async_trait]
impl CaptureAdapter for FailedStartWithLiveMetricsAdapter {
    async fn prepare(&mut self, _config: CaptureConfig) -> Result<PreparedCapture, CaptureError> {
        Ok(PreparedCapture)
    }

    async fn start(&mut self, _sink: Arc<dyn CaptureSink>) -> Result<(), CaptureError> {
        self.metrics = CaptureMetrics {
            dropped_system_frames: 7,
            dropped_microphone_frames: 8,
            dropped_control_events: 2,
        };
        Err(CaptureError::NativeFailure(20))
    }

    async fn stop(&mut self) -> Result<(), CaptureError> {
        Err(CaptureError::NativeFailure(20))
    }

    fn levels(&self) -> CaptureLevels {
        CaptureLevels::default()
    }

    fn metrics(&self) -> CaptureMetrics {
        self.metrics
    }
}

struct DeadlineAndFailedStopAdapter;

#[async_trait]
impl CaptureAdapter for DeadlineAndFailedStopAdapter {
    async fn prepare(&mut self, _config: CaptureConfig) -> Result<PreparedCapture, CaptureError> {
        Ok(PreparedCapture)
    }

    async fn start(&mut self, _sink: Arc<dyn CaptureSink>) -> Result<(), CaptureError> {
        Ok(())
    }

    async fn stop(&mut self) -> Result<(), CaptureError> {
        Err(CaptureError::NativeFailure(20))
    }

    fn levels(&self) -> CaptureLevels {
        CaptureLevels::default()
    }

    fn metrics(&self) -> CaptureMetrics {
        CaptureMetrics {
            dropped_system_frames: 3,
            dropped_microphone_frames: 4,
            dropped_control_events: 1,
        }
    }
}

#[async_trait]
impl CaptureAdapter for FailingStartAdapter {
    async fn prepare(&mut self, _config: CaptureConfig) -> Result<PreparedCapture, CaptureError> {
        Ok(PreparedCapture)
    }

    async fn start(&mut self, sink: Arc<dyn CaptureSink>) -> Result<(), CaptureError> {
        sink.push_event(CaptureEvent::Fatal { code: 77 });
        Err(CaptureError::NativeFailure(77))
    }

    async fn stop(&mut self) -> Result<(), CaptureError> {
        Ok(())
    }

    fn levels(&self) -> CaptureLevels {
        CaptureLevels::default()
    }

    fn metrics(&self) -> CaptureMetrics {
        CaptureMetrics {
            dropped_system_frames: 4,
            dropped_microphone_frames: 5,
            dropped_control_events: 3,
        }
    }
}

#[test]
fn report_has_actual_interval_frames_and_combined_losses() {
    let report = run_with_adapter(&arguments(1), StartThenStopAdapter::new());

    assert!(report.started_at_ns.is_some());
    assert_eq!(
        report.elapsed_ns,
        report.ended_at_ns.unwrap() - report.started_at_ns.unwrap()
    );
    assert_eq!(report.system.frames, 1);
    assert_eq!(report.microphone.frames, 1);
    assert_eq!(
        report.dropped_frames,
        report.dropped_system_frames + report.dropped_microphone_frames
    );
}

#[test]
fn failed_start_keeps_real_sink_events_and_metrics() {
    let report = run_with_adapter(&arguments(1), FailingStartAdapter::with_evidence());

    assert_eq!(report.exit_code, 1);
    assert_eq!(report.started_at_ns, None);
    assert_eq!(report.elapsed_ns, 0);
    assert_eq!(report.dropped_system_frames, 4);
    assert_eq!(report.dropped_microphone_frames, 5);
    assert_eq!(report.dropped_control_events, 3);
    assert!(report
        .events
        .iter()
        .any(|entry| matches!(entry.event, ReportEvent::Fatal { code: 77 })));
}

#[test]
fn failed_start_with_unquiescent_stop_reports_live_loss_metrics() {
    let report = run_with_adapter(&arguments(1), FailedStartWithLiveMetricsAdapter::default());

    assert_eq!(report.exit_code, 1);
    assert_eq!(report.dropped_system_frames, 7);
    assert_eq!(report.dropped_microphone_frames, 8);
    assert_eq!(report.dropped_control_events, 2);
    assert_eq!(report.errors, ["native capture failure: 20"]);
}

#[test]
fn deadline_and_failed_stop_preserve_both_errors_and_live_metrics_in_order() {
    let report = run_with_adapter(&arguments(u64::MAX), DeadlineAndFailedStopAdapter);

    assert_eq!(report.exit_code, 1);
    assert_eq!(report.dropped_system_frames, 3);
    assert_eq!(report.dropped_microphone_frames, 4);
    assert_eq!(report.dropped_control_events, 1);
    assert_eq!(
        report.errors,
        [
            "--seconds duration exceeds the supported monotonic-clock range",
            "native capture failure: 20",
        ]
    );
}

#[test]
fn combined_pcm_loss_overflow_saturates_and_fails_the_report() {
    let report = ProbeSink::default().finish(
        CaptureMetrics {
            dropped_system_frames: u64::MAX,
            dropped_microphone_frames: 1,
            dropped_control_events: 0,
        },
        1,
    );

    assert_eq!(report.dropped_frames, u64::MAX);
    assert_eq!(report.exit_code, 1);
    assert!(report
        .errors
        .iter()
        .any(|error| error == "combined dropped-frame count overflowed"));
}

#[test]
fn executable_writes_failed_start_evidence_and_exits_nonzero() {
    let directory = tempfile::tempdir().unwrap();
    let output = directory.path().join("report.json");
    let status = Command::new(env!("CARGO_BIN_EXE_voxi-production-capture-probe"))
        .args(["--seconds", "1", "--output", output.to_str().unwrap()])
        .env("VOXI_CAPTURE_PROBE_INJECT_START_FAILURE", "77")
        .status()
        .unwrap();

    let report = read_report(&output).unwrap();
    assert!(!status.success());
    assert_eq!(report.dropped_system_frames, 4);
    assert_eq!(report.dropped_microphone_frames, 5);
    assert_eq!(report.dropped_control_events, 3);
    assert!(report
        .events
        .iter()
        .any(|entry| matches!(entry.event, ReportEvent::Fatal { code: 77 })));
}

#[test]
fn report_uses_delivered_pcm_and_bridge_metrics() {
    let sink = ProbeSink::default();
    sink.push_pcm(frame(TrackRole::System, &[0.5, -0.5]));
    sink.push_pcm(frame(TrackRole::Microphone, &[0.25, -0.25]));
    sink.push_event(CaptureEvent::DeviceObserved {
        role: TrackRole::Microphone,
        endpoint_id: 91,
    });

    let report = sink.finish(
        CaptureMetrics {
            dropped_system_frames: 2,
            ..Default::default()
        },
        600,
    );

    assert!(report.system.rms_dbfs.unwrap().is_finite());
    assert_eq!(report.dropped_frames, 2);
    assert_eq!(report.raw_device_observations.len(), 1);
}

#[test]
fn failed_run_still_writes_valid_json_atomically() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("report.json");
    let report = run_with_adapter(&arguments(1), FailingStartAdapter::with_evidence());
    write_report_atomically(&path, &report).unwrap();
    assert_eq!(read_report(&path).unwrap().exit_code, 1);
}

#[test]
fn arguments_reject_unknown_and_duplicate_options() {
    let unknown = probe::parse_arguments(["--unknown".to_owned()]).unwrap_err();
    assert_eq!(unknown, "unknown argument --unknown");

    let duplicate = probe::parse_arguments([
        "--seconds".to_owned(),
        "1".to_owned(),
        "--seconds".to_owned(),
        "2".to_owned(),
        "--output".to_owned(),
        abs_report_path(),
    ])
    .unwrap_err();
    assert_eq!(duplicate, "duplicate argument --seconds");
}

#[test]
fn silence_uses_a_finite_documented_floor_and_nonfinite_pcm_fails_the_report() {
    let silence = ProbeSink::default();
    silence.push_pcm(frame(TrackRole::System, &[0.0, 0.0]));
    let silent_report = silence.finish(CaptureMetrics::default(), 1);
    assert_eq!(silent_report.system.rms_dbfs, Some(-120.0));
    assert_eq!(silent_report.microphone.rms_dbfs, None);

    let invalid = ProbeSink::default();
    invalid.push_pcm(frame(TrackRole::Microphone, &[f32::NAN]));
    let invalid_report = invalid.finish(CaptureMetrics::default(), 1);
    assert_eq!(invalid_report.exit_code, 1);
    assert!(!invalid_report.errors.is_empty());
}

#[test]
fn parser_accepts_valid_arguments_and_rejects_all_invalid_forms() {
    assert!(probe::parse_arguments([
        "--seconds".to_owned(),
        "1".to_owned(),
        "--output".to_owned(),
        abs_report_path(),
    ])
    .is_ok());
    for arguments in [
        vec!["--seconds".to_owned(), "1".to_owned()],
        vec![
            "--seconds".to_owned(),
            "0".to_owned(),
            "--output".to_owned(),
            abs_report_path(),
        ],
        vec![
            "--seconds".to_owned(),
            "1".to_owned(),
            "--output".to_owned(),
            "relative.json".to_owned(),
        ],
        vec![
            "--seconds".to_owned(),
            "1".to_owned(),
            "--seconds".to_owned(),
            "2".to_owned(),
            "--output".to_owned(),
            abs_report_path(),
        ],
    ] {
        assert!(probe::parse_arguments(arguments).is_err());
    }
}

#[test]
fn every_microphone_boundary_needs_a_later_gap_and_resumed_timestamped_pcm() {
    let sink = ProbeSink::default();
    sink.push_event(CaptureEvent::DeviceChanged {
        role: TrackRole::Microphone,
        endpoint_id: 1,
    });
    sink.push_event(CaptureEvent::Gap {
        role: TrackRole::Microphone,
        timestamp_ns: TimestampNs(10),
    });
    sink.push_pcm(frame_at(TrackRole::Microphone, &[0.25], 11));
    sink.push_event(CaptureEvent::DeviceChanged {
        role: TrackRole::Microphone,
        endpoint_id: 2,
    });
    sink.push_event(CaptureEvent::Gap {
        role: TrackRole::Microphone,
        timestamp_ns: TimestampNs(20),
    });
    sink.push_pcm(frame_at(TrackRole::Microphone, &[0.25], 21));
    let report = sink.finish(CaptureMetrics::default(), 1);

    assert!(microphone_boundaries_resumed(&report));
    assert_eq!(report.microphone.first_frame_timestamp_ns, Some(11));
    assert_eq!(report.microphone.last_frame_timestamp_ns, Some(21));
    assert_eq!(report.pcm_frames.len(), 2);

    let missing_resume = ProbeSink::default();
    missing_resume.push_event(CaptureEvent::DeviceChanged {
        role: TrackRole::Microphone,
        endpoint_id: 3,
    });
    missing_resume.push_event(CaptureEvent::Gap {
        role: TrackRole::Microphone,
        timestamp_ns: TimestampNs(30),
    });
    assert!(!microphone_boundaries_resumed(
        &missing_resume.finish(CaptureMetrics::default(), 1)
    ));
}

#[test]
fn microphone_resumption_rejects_prior_empty_and_stale_pcm_evidence() {
    let stale = ProbeSink::default();
    stale.push_pcm(frame_at(TrackRole::Microphone, &[0.25], 10));
    stale.push_event(CaptureEvent::DeviceChanged {
        role: TrackRole::Microphone,
        endpoint_id: 1,
    });
    stale.push_event(CaptureEvent::Gap {
        role: TrackRole::Microphone,
        timestamp_ns: TimestampNs(20),
    });
    stale.push_pcm(frame_at(TrackRole::Microphone, &[], 21));
    stale.push_pcm(frame_at(TrackRole::Microphone, &[0.25], 20));
    assert!(!microphone_boundaries_resumed(
        &stale.finish(CaptureMetrics::default(), 1)
    ));

    let resumed = ProbeSink::default();
    resumed.push_pcm(frame_at(TrackRole::Microphone, &[0.25], 10));
    resumed.push_event(CaptureEvent::DeviceChanged {
        role: TrackRole::Microphone,
        endpoint_id: 1,
    });
    resumed.push_event(CaptureEvent::Gap {
        role: TrackRole::Microphone,
        timestamp_ns: TimestampNs(20),
    });
    resumed.push_pcm(frame_at(TrackRole::Microphone, &[0.25], 21));
    assert!(microphone_boundaries_resumed(
        &resumed.finish(CaptureMetrics::default(), 1)
    ));
}

#[test]
fn deadline_rejects_unrepresentable_positive_duration() {
    assert!(deadline_after(u64::MAX).is_err());
}

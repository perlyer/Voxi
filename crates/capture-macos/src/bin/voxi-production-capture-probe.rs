use std::{
    env,
    fs::{self, File},
    future::Future,
    path::{Path, PathBuf},
    pin::Pin,
    sync::{Arc, Mutex, OnceLock},
    task::{Context, Poll, RawWaker, RawWakerVTable, Waker},
    thread,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use voxi_capture_api::{
    CaptureAdapter, CaptureConfig, CaptureEvent, CaptureMetrics, CaptureSink, PcmFrame,
};
use voxi_capture_macos::MacOsCaptureAdapter;
use voxi_domain::{TimestampNs, TrackRole};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct TrackReport {
    pub frames: u64,
    pub samples: u64,
    pub rms_dbfs: Option<f64>,
    pub first_frame_timestamp_ns: Option<u64>,
    pub last_frame_timestamp_ns: Option<u64>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct DeviceObservation {
    pub role: TrackRole,
    pub endpoint_id: u32,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReportEvent {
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
        timestamp_ns: u64,
    },
    Overrun {
        role: TrackRole,
        timestamp_ns: u64,
    },
    Fatal {
        code: u32,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct OrderedEvent {
    pub sequence: u64,
    #[serde(flatten)]
    pub event: ReportEvent,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PcmEvidence {
    pub sequence: u64,
    pub role: TrackRole,
    pub timestamp_ns: u64,
    pub samples: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ProductionCaptureReport {
    pub requested_duration_seconds: u64,
    pub started_at_ns: Option<u64>,
    pub ended_at_ns: Option<u64>,
    pub elapsed_ns: u64,
    pub system: TrackReport,
    pub microphone: TrackReport,
    pub dropped_frames: u64,
    pub dropped_system_frames: u64,
    pub dropped_microphone_frames: u64,
    pub dropped_control_events: u64,
    pub video_callbacks: u64,
    pub events: Vec<OrderedEvent>,
    pub pcm_frames: Vec<PcmEvidence>,
    pub raw_device_observations: Vec<DeviceObservation>,
    pub errors: Vec<String>,
    pub exit_code: i32,
}

#[derive(Default)]
struct ProbeAccumulator {
    system_frames: u64,
    system_samples: u64,
    system_sum_squares: f64,
    system_first_frame_timestamp_ns: Option<u64>,
    system_last_frame_timestamp_ns: Option<u64>,
    microphone_frames: u64,
    microphone_samples: u64,
    microphone_sum_squares: f64,
    microphone_first_frame_timestamp_ns: Option<u64>,
    microphone_last_frame_timestamp_ns: Option<u64>,
    sequence: u64,
    events: Vec<OrderedEvent>,
    pcm_frames: Vec<PcmEvidence>,
    raw_device_observations: Vec<DeviceObservation>,
    errors: Vec<String>,
}

#[derive(Default)]
pub struct ProbeSink(Mutex<ProbeAccumulator>);

impl ProbeSink {
    pub fn finish(
        &self,
        metrics: CaptureMetrics,
        requested_duration_seconds: u64,
    ) -> ProductionCaptureReport {
        self.finish_report(
            metrics,
            requested_duration_seconds,
            None,
            Some(monotonic_now_ns()),
            Vec::new(),
        )
    }

    fn finish_failed(
        &self,
        metrics: CaptureMetrics,
        requested_duration_seconds: u64,
        started_at_ns: Option<u64>,
        ended_at_ns: Option<u64>,
        lifecycle_error: impl ToString,
    ) -> ProductionCaptureReport {
        self.finish_report(
            metrics,
            requested_duration_seconds,
            started_at_ns,
            ended_at_ns,
            vec![lifecycle_error.to_string()],
        )
    }

    fn finish_lifecycle(
        &self,
        metrics: CaptureMetrics,
        requested_duration_seconds: u64,
        started_at_ns: Option<u64>,
        ended_at_ns: u64,
        lifecycle_result: Result<(), String>,
        stop_result: Result<(), voxi_capture_api::CaptureError>,
    ) -> ProductionCaptureReport {
        let mut lifecycle_errors = Vec::with_capacity(2);
        if let Err(error) = lifecycle_result {
            lifecycle_errors.push(error);
        }
        if let Err(error) = stop_result {
            lifecycle_errors.push(error.to_string());
        }
        self.finish_report(
            metrics,
            requested_duration_seconds,
            started_at_ns,
            Some(ended_at_ns),
            lifecycle_errors,
        )
    }

    fn finish_report(
        &self,
        metrics: CaptureMetrics,
        requested_duration_seconds: u64,
        started_at_ns: Option<u64>,
        ended_at_ns: Option<u64>,
        lifecycle_errors: Vec<String>,
    ) -> ProductionCaptureReport {
        let accumulator = self.0.lock().expect("probe accumulator lock");
        let mut errors = accumulator.errors.clone();
        if accumulator
            .events
            .iter()
            .any(|event| matches!(event.event, ReportEvent::Fatal { .. }))
        {
            errors.push("capture emitted a fatal event".to_owned());
        }
        errors.extend(lifecycle_errors);
        let dropped_frames = match metrics
            .dropped_system_frames
            .checked_add(metrics.dropped_microphone_frames)
        {
            Some(value) => value,
            None => {
                errors.push("combined dropped-frame count overflowed".to_owned());
                u64::MAX
            }
        };
        let exit_code = if errors.is_empty() { 0 } else { 1 };
        ProductionCaptureReport {
            requested_duration_seconds,
            started_at_ns,
            ended_at_ns,
            elapsed_ns: started_at_ns
                .zip(ended_at_ns)
                .map_or(0, |(started, ended)| ended.saturating_sub(started)),
            system: track_report(
                accumulator.system_frames,
                accumulator.system_samples,
                accumulator.system_sum_squares,
                accumulator.system_first_frame_timestamp_ns,
                accumulator.system_last_frame_timestamp_ns,
            ),
            microphone: track_report(
                accumulator.microphone_frames,
                accumulator.microphone_samples,
                accumulator.microphone_sum_squares,
                accumulator.microphone_first_frame_timestamp_ns,
                accumulator.microphone_last_frame_timestamp_ns,
            ),
            dropped_frames,
            dropped_system_frames: metrics.dropped_system_frames,
            dropped_microphone_frames: metrics.dropped_microphone_frames,
            dropped_control_events: metrics.dropped_control_events,
            video_callbacks: 0,
            events: accumulator.events.clone(),
            pcm_frames: accumulator.pcm_frames.clone(),
            raw_device_observations: accumulator.raw_device_observations.clone(),
            errors,
            exit_code,
        }
    }
}

impl CaptureSink for ProbeSink {
    fn push_pcm(&self, frame: PcmFrame) {
        let mut accumulator = self.0.lock().expect("probe accumulator lock");
        let sequence = next_sequence(&mut accumulator);
        let mut samples = 0_u64;
        let mut sum_squares = 0.0;
        let mut received_non_finite = false;
        for sample in frame.samples {
            if !sample.is_finite() {
                received_non_finite = true;
                continue;
            }
            samples += 1;
            sum_squares += f64::from(sample) * f64::from(sample);
        }
        if received_non_finite {
            accumulator
                .errors
                .push("received non-finite PCM sample".to_owned());
        }
        match frame.role {
            TrackRole::System => {
                accumulator.system_frames += 1;
                accumulator.system_samples += samples;
                accumulator.system_sum_squares += sum_squares;
                accumulator
                    .system_first_frame_timestamp_ns
                    .get_or_insert(frame.timestamp_ns.0);
                accumulator.system_last_frame_timestamp_ns = Some(frame.timestamp_ns.0);
            }
            TrackRole::Microphone => {
                accumulator.microphone_frames += 1;
                accumulator.microphone_samples += samples;
                accumulator.microphone_sum_squares += sum_squares;
                accumulator
                    .microphone_first_frame_timestamp_ns
                    .get_or_insert(frame.timestamp_ns.0);
                accumulator.microphone_last_frame_timestamp_ns = Some(frame.timestamp_ns.0);
            }
        }
        accumulator.pcm_frames.push(PcmEvidence {
            sequence,
            role: frame.role,
            timestamp_ns: frame.timestamp_ns.0,
            samples,
        });
    }

    fn push_event(&self, event: CaptureEvent) {
        let mut accumulator = self.0.lock().expect("probe accumulator lock");
        let sequence = next_sequence(&mut accumulator);
        let report_event = report_event(event);
        if let ReportEvent::DeviceObserved { role, endpoint_id } = report_event {
            accumulator
                .raw_device_observations
                .push(DeviceObservation { role, endpoint_id });
            accumulator.events.push(OrderedEvent {
                sequence,
                event: ReportEvent::DeviceObserved { role, endpoint_id },
            });
        } else {
            accumulator.events.push(OrderedEvent {
                sequence,
                event: report_event,
            });
        }
    }
}

pub fn frame(role: TrackRole, samples: &[f32]) -> PcmFrame {
    frame_at(role, samples, 0)
}

pub fn frame_at(role: TrackRole, samples: &[f32], timestamp_ns: u64) -> PcmFrame {
    PcmFrame {
        role,
        samples: samples.to_vec(),
        timestamp_ns: TimestampNs(timestamp_ns),
    }
}

pub fn write_report_atomically(
    path: &Path,
    report: &ProductionCaptureReport,
) -> Result<(), String> {
    let file_name = path
        .file_name()
        .ok_or_else(|| "output path has no filename".to_owned())?;
    let parent = path
        .parent()
        .ok_or_else(|| "output path has no parent".to_owned())?;
    let part = parent.join(format!(".{}.part", file_name.to_string_lossy()));
    let json = serde_json::to_vec_pretty(report).map_err(|error| error.to_string())?;
    let mut file = File::create(&part).map_err(|error| error.to_string())?;
    use std::io::Write;
    file.write_all(&json).map_err(|error| error.to_string())?;
    file.write_all(b"\n").map_err(|error| error.to_string())?;
    file.sync_all().map_err(|error| error.to_string())?;
    drop(file);
    fs::rename(&part, path).map_err(|error| error.to_string())?;
    #[cfg(unix)]
    File::open(parent)
        .and_then(|directory| directory.sync_all())
        .map_err(|error| error.to_string())?;
    Ok(())
}

pub fn read_report(path: &Path) -> Result<ProductionCaptureReport, String> {
    let json = fs::read(path).map_err(|error| error.to_string())?;
    serde_json::from_slice(&json).map_err(|error| error.to_string())
}

const RMS_FLOOR_DBFS: f64 = -120.0;

fn track_report(
    frames: u64,
    samples: u64,
    sum_squares: f64,
    first_frame_timestamp_ns: Option<u64>,
    last_frame_timestamp_ns: Option<u64>,
) -> TrackReport {
    let rms_dbfs = (samples != 0)
        .then(|| (20.0 * (sum_squares / samples as f64).sqrt().log10()).max(RMS_FLOOR_DBFS));
    TrackReport {
        frames,
        samples,
        rms_dbfs,
        first_frame_timestamp_ns,
        last_frame_timestamp_ns,
    }
}

fn next_sequence(accumulator: &mut ProbeAccumulator) -> u64 {
    accumulator.sequence += 1;
    accumulator.sequence
}

pub fn microphone_boundaries_resumed(report: &ProductionCaptureReport) -> bool {
    let mut boundaries = report.events.iter().filter(|entry| {
        matches!(
            entry.event,
            ReportEvent::DeviceChanged {
                role: TrackRole::Microphone,
                ..
            }
        )
    });
    boundaries.all(|boundary| {
        let next_boundary = report
            .events
            .iter()
            .filter(|entry| entry.sequence > boundary.sequence)
            .find(|entry| {
                matches!(
                    entry.event,
                    ReportEvent::DeviceChanged {
                        role: TrackRole::Microphone,
                        ..
                    }
                )
            })
            .map_or(u64::MAX, |entry| entry.sequence);
        let gap = report.events.iter().find(|entry| {
            entry.sequence > boundary.sequence
                && entry.sequence < next_boundary
                && matches!(
                    entry.event,
                    ReportEvent::Gap {
                        role: TrackRole::Microphone,
                        ..
                    }
                )
        });
        gap.is_some_and(|gap| {
            let ReportEvent::Gap { timestamp_ns, .. } = gap.event else {
                unreachable!("gap filter only returns gap events");
            };
            report.pcm_frames.iter().any(|frame| {
                frame.role == TrackRole::Microphone
                    && frame.sequence > gap.sequence
                    && frame.sequence < next_boundary
                    && frame.samples > 0
                    && frame.timestamp_ns > timestamp_ns
            })
        })
    })
}

fn report_event(event: CaptureEvent) -> ReportEvent {
    match event {
        CaptureEvent::PermissionDenied => ReportEvent::PermissionDenied,
        CaptureEvent::DeviceObserved { role, endpoint_id } => {
            ReportEvent::DeviceObserved { role, endpoint_id }
        }
        CaptureEvent::DeviceChanged { role, endpoint_id } => {
            ReportEvent::DeviceChanged { role, endpoint_id }
        }
        CaptureEvent::FormatChanged {
            role,
            sample_rate,
            channels,
        } => ReportEvent::FormatChanged {
            role,
            sample_rate,
            channels,
        },
        CaptureEvent::Gap { role, timestamp_ns } => ReportEvent::Gap {
            role,
            timestamp_ns: timestamp_ns.0,
        },
        CaptureEvent::Overrun { role, timestamp_ns } => ReportEvent::Overrun {
            role,
            timestamp_ns: timestamp_ns.0,
        },
        CaptureEvent::Fatal { code } => ReportEvent::Fatal { code },
    }
}

#[derive(Debug)]
pub struct Arguments {
    seconds: u64,
    output: PathBuf,
}

pub fn parse_arguments(arguments: impl IntoIterator<Item = String>) -> Result<Arguments, String> {
    let mut seconds = None;
    let mut output = None;
    let mut arguments = arguments.into_iter();
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--seconds" if seconds.is_none() => {
                let value = arguments
                    .next()
                    .ok_or_else(|| format!("missing value for {argument}"))?;
                let parsed = value
                    .parse::<u64>()
                    .map_err(|_| "--seconds must be a positive integer".to_owned())?;
                if parsed == 0 {
                    return Err("--seconds must be a positive integer".to_owned());
                }
                seconds = Some(parsed);
            }
            "--output" if output.is_none() => {
                let value = arguments
                    .next()
                    .ok_or_else(|| format!("missing value for {argument}"))?;
                let path = PathBuf::from(value);
                if !path.is_absolute() {
                    return Err("--output must be an absolute path".to_owned());
                }
                output = Some(path);
            }
            "--seconds" | "--output" => return Err(format!("duplicate argument {argument}")),
            _ => return Err(format!("unknown argument {argument}")),
        }
    }
    Ok(Arguments {
        seconds: seconds.ok_or_else(|| "missing --seconds".to_owned())?,
        output: output.ok_or_else(|| "missing --output".to_owned())?,
    })
}

fn run(arguments: &Arguments) -> ProductionCaptureReport {
    #[cfg(any(debug_assertions, test))]
    if let Some(code) = injected_start_failure_code() {
        return run_with_adapter(arguments, InjectedStartFailureAdapter { code });
    }
    run_with_adapter(arguments, MacOsCaptureAdapter::default())
}

pub fn run_with_adapter<A: CaptureAdapter>(
    arguments: &Arguments,
    mut adapter: A,
) -> ProductionCaptureReport {
    let sink = Arc::new(ProbeSink::default());
    if let Err(error) = block_on(adapter.prepare(CaptureConfig::default())) {
        return sink.finish_failed(
            adapter.metrics(),
            arguments.seconds,
            None,
            Some(monotonic_now_ns()),
            error,
        );
    }
    if let Err(error) = block_on(adapter.start(sink.clone())) {
        return sink.finish_failed(
            adapter.metrics(),
            arguments.seconds,
            None,
            Some(monotonic_now_ns()),
            error,
        );
    }
    let started_at_ns = monotonic_now_ns();
    let deadline = match deadline_after(arguments.seconds) {
        Ok(deadline) => deadline,
        Err(error) => {
            let stop_result = block_on(adapter.stop());
            return sink.finish_lifecycle(
                adapter.metrics(),
                arguments.seconds,
                Some(started_at_ns),
                monotonic_now_ns(),
                Err(error),
                stop_result,
            );
        }
    };
    while let Some(remaining) = deadline.checked_duration_since(Instant::now()) {
        thread::sleep(remaining.min(Duration::from_millis(250)));
    }
    let stop_result = block_on(adapter.stop());
    sink.finish_lifecycle(
        adapter.metrics(),
        arguments.seconds,
        Some(started_at_ns),
        monotonic_now_ns(),
        Ok(()),
        stop_result,
    )
}

pub fn deadline_after(seconds: u64) -> Result<Instant, String> {
    Instant::now()
        .checked_add(Duration::from_secs(seconds))
        .ok_or_else(|| "--seconds duration exceeds the supported monotonic-clock range".to_owned())
}

fn monotonic_now_ns() -> u64 {
    static PROCESS_START: OnceLock<Instant> = OnceLock::new();
    PROCESS_START
        .get_or_init(Instant::now)
        .elapsed()
        .as_nanos()
        .try_into()
        .unwrap_or(u64::MAX)
}

#[cfg(any(debug_assertions, test))]
fn injected_start_failure_code() -> Option<u32> {
    env::var("VOXI_CAPTURE_PROBE_INJECT_START_FAILURE")
        .ok()?
        .parse()
        .ok()
}

#[cfg(any(debug_assertions, test))]
struct InjectedStartFailureAdapter {
    code: u32,
}

#[cfg(any(debug_assertions, test))]
#[async_trait::async_trait]
impl CaptureAdapter for InjectedStartFailureAdapter {
    async fn prepare(
        &mut self,
        _config: CaptureConfig,
    ) -> Result<voxi_capture_api::PreparedCapture, voxi_capture_api::CaptureError> {
        Ok(voxi_capture_api::PreparedCapture)
    }

    async fn start(
        &mut self,
        sink: Arc<dyn CaptureSink>,
    ) -> Result<(), voxi_capture_api::CaptureError> {
        sink.push_event(CaptureEvent::Fatal { code: self.code });
        Err(voxi_capture_api::CaptureError::NativeFailure(self.code))
    }

    async fn stop(&mut self) -> Result<(), voxi_capture_api::CaptureError> {
        Ok(())
    }

    fn levels(&self) -> voxi_capture_api::CaptureLevels {
        voxi_capture_api::CaptureLevels::default()
    }

    fn metrics(&self) -> CaptureMetrics {
        CaptureMetrics {
            dropped_system_frames: 4,
            dropped_microphone_frames: 5,
            dropped_control_events: 3,
        }
    }
}

fn block_on<F: Future>(future: F) -> F::Output {
    fn noop(_: *const ()) {}
    fn clone(_: *const ()) -> RawWaker {
        RawWaker::new(std::ptr::null(), &VTABLE)
    }
    static VTABLE: RawWakerVTable = RawWakerVTable::new(clone, noop, noop, noop);
    let raw = RawWaker::new(std::ptr::null(), &VTABLE);
    let waker = unsafe { Waker::from_raw(raw) };
    let mut context = Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    match Future::poll(Pin::as_mut(&mut future), &mut context) {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("capture adapter unexpectedly requires an async runtime"),
    }
}

fn main() {
    let arguments = match parse_arguments(env::args().skip(1)) {
        Ok(arguments) => arguments,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    };
    let report = run(&arguments);
    let exit_code = report.exit_code;
    if let Err(error) = write_report_atomically(&arguments.output, &report) {
        eprintln!("could not write report: {error}");
        std::process::exit(1);
    }
    std::process::exit(exit_code);
}

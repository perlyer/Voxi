//! A transient storage failure mid-recording does not fail the recording:
//! the tracks stay time-aligned with silence in the gap, and the gap stays
//! reported however many times `stop` is called.

use std::{
    fs, io,
    io::Write,
    path::Path,
    sync::{Arc, Mutex},
};

use async_trait::async_trait;
use voxi_capture_api::{
    CaptureAdapter, CaptureConfig, CaptureError, CaptureLevels, CaptureSink, PcmFrame,
    PreparedCapture,
};
use voxi_domain::{ConversationId, TimestampNs, TrackRole};
use voxi_recorder::{RecordRequest, RecorderError, RecorderService, RecordingState};
use voxi_storage::{AudioGap, DurableFs, StdDurableFs, StorageError};

const BUFFERS: usize = 100;
const BUFFER: usize = 1_000;

/// Delivers `BUFFERS` interleaved microphone and system buffers on start;
/// optionally one malformed system buffer first.
#[derive(Default)]
struct SteadyCapture {
    malformed_system_buffer: bool,
}
#[async_trait]
impl CaptureAdapter for SteadyCapture {
    async fn prepare(&mut self, _: CaptureConfig) -> Result<PreparedCapture, CaptureError> {
        Ok(PreparedCapture)
    }
    async fn start(&mut self, sink: Arc<dyn CaptureSink>) -> Result<(), CaptureError> {
        if self.malformed_system_buffer {
            // Three samples cannot be whole stereo frames.
            sink.push_pcm(PcmFrame {
                role: TrackRole::System,
                samples: vec![0.2; 3],
                timestamp_ns: TimestampNs(0),
            });
        }
        for _ in 0..BUFFERS {
            sink.push_pcm(PcmFrame {
                role: TrackRole::Microphone,
                samples: vec![0.1; BUFFER],
                timestamp_ns: TimestampNs(0),
            });
            sink.push_pcm(PcmFrame {
                role: TrackRole::System,
                samples: vec![0.2; BUFFER * 2],
                timestamp_ns: TimestampNs(0),
            });
        }
        Ok(())
    }
    async fn stop(&mut self) -> Result<(), CaptureError> {
        Ok(())
    }
    fn levels(&self) -> CaptureLevels {
        CaptureLevels::default()
    }
}

/// The first microphone commit line fails once, or every one until healed.
#[derive(Clone, Default)]
struct MicrophoneCommitFails {
    failed_once: Arc<Mutex<bool>>,
    always: Arc<Mutex<bool>>,
}
impl MicrophoneCommitFails {
    fn always() -> Self {
        let fault = Self::default();
        *fault.always.lock().unwrap() = true;
        fault
    }
    fn heal(&self) {
        *self.always.lock().unwrap() = false;
    }
}
impl DurableFs for MicrophoneCommitFails {
    fn sync_file(&self, path: &Path) -> io::Result<()> {
        StdDurableFs.sync_file(path)
    }
    fn sync_dir(&self, path: &Path) -> io::Result<()> {
        StdDurableFs.sync_dir(path)
    }
    fn atomic_rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        StdDurableFs.atomic_rename(from, to)
    }
    fn append_journal(&self, path: &Path, line: &[u8]) -> io::Result<()> {
        if String::from_utf8_lossy(line).contains("microphone_") {
            let mut failed_once = self.failed_once.lock().unwrap();
            if !*failed_once || *self.always.lock().unwrap() {
                *failed_once = true;
                return Err(io::Error::other("injected journal failure"));
            }
        }
        fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?
            .write_all(line)
    }
}

fn track_frames(dir: &Path, role: &str) -> (usize, Vec<i32>) {
    let mut frames = 0;
    let mut samples = Vec::new();
    let mut index = 0;
    while let Ok(file) = fs::File::open(dir.join(format!("{role}_{index}.flac"))) {
        let mut reader = claxon::FlacReader::new(file).unwrap();
        let info = reader.streaminfo();
        let len = info.samples.unwrap() as usize;
        frames += len;
        samples.extend(
            reader
                .samples()
                .take(len * info.channels as usize)
                .map(Result::unwrap),
        );
        index += 1;
    }
    (frames, samples)
}

#[tokio::test]
async fn a_recovered_transient_failure_keeps_tracks_aligned_and_stays_reported() {
    let temp = tempfile::tempdir().unwrap();
    let id = ConversationId::new();
    let mut service = RecorderService::new_with_fs(
        SteadyCapture::default(),
        temp.path(),
        MicrophoneCommitFails::default(),
    );
    service.set_segment_frames(10_000);
    service.record(RecordRequest::new(id)).await.unwrap();

    let sealed = service
        .stop()
        .await
        .expect("a recovered transient failure must not fail the recording");
    let expected_gap = AudioGap {
        microphone_frames: 48_000,
        system_frames: 0,
    };
    assert_eq!(service.audio_gap(), expected_gap);

    let (microphone_frames, microphone) = track_frames(&sealed.root, "microphone");
    let (system_frames, _) = track_frames(&sealed.root, "system");
    assert_eq!(system_frames, BUFFERS * BUFFER);
    assert_eq!(microphone_frames, system_frames, "tracks drifted apart");
    let gap = 10 * BUFFER..10 * BUFFER + 48_000;
    assert!(microphone[gap.clone()].iter().all(|&s| s == 0));
    assert!(microphone[..gap.start].iter().all(|&s| s != 0));
    assert!(microphone[gap.end..].iter().all(|&s| s != 0));

    // A repeated stop returns the same recording and does not hide the gap.
    let again = service.stop().await.unwrap();
    assert_eq!(again.conversation_id, id);
    assert_eq!(service.audio_gap(), expected_gap);
    assert!(service.last_capture_storage_error().is_some());
}

#[tokio::test]
async fn an_unrecovered_failure_fails_stop_without_writing_silence() {
    let temp = tempfile::tempdir().unwrap();
    let fault = MicrophoneCommitFails::always();
    let mut service =
        RecorderService::new_with_fs(SteadyCapture::default(), temp.path(), fault.clone());
    service.set_segment_frames(10_000);
    service
        .record(RecordRequest::new(ConversationId::new()))
        .await
        .unwrap();

    // The error stored during capture -- the last refused append -- is the
    // one reported, exactly as before gaps were tracked.
    let error = service.stop().await.unwrap_err();
    assert!(
        matches!(
            error,
            RecorderError::Storage(StorageError::InvalidSegment(_))
        ),
        "{error:?}"
    );
    assert_eq!(service.state(), RecordingState::CaptureStopped);

    // As before: a retried stop seals what was committed, with no silence.
    fault.heal();
    let sealed = service.stop().await.unwrap();
    let (microphone_frames, microphone) = track_frames(&sealed.root, "microphone");
    assert_eq!(microphone_frames, 10_000);
    assert!(microphone.iter().all(|&s| s != 0), "silence was written");
}

#[tokio::test]
async fn a_recovered_gap_above_the_cap_fails_stop() {
    let temp = tempfile::tempdir().unwrap();
    let mut service = RecorderService::new_with_fs(
        SteadyCapture::default(),
        temp.path(),
        MicrophoneCommitFails::default(),
    );
    service.set_segment_frames(10_000);
    service.set_max_gap_frames(20_000);
    service
        .record(RecordRequest::new(ConversationId::new()))
        .await
        .unwrap();

    assert!(matches!(
        service.stop().await,
        Err(RecorderError::Storage(_))
    ));
    let sealed = service.stop().await.unwrap();
    let (_, microphone) = track_frames(&sealed.root, "microphone");
    assert!(microphone.iter().all(|&s| s != 0), "silence was written");
}

#[tokio::test]
async fn a_malformed_buffer_fails_stop() {
    let temp = tempfile::tempdir().unwrap();
    let mut service = RecorderService::new(
        SteadyCapture {
            malformed_system_buffer: true,
        },
        temp.path(),
    );
    service.set_segment_frames(10_000);
    service
        .record(RecordRequest::new(ConversationId::new()))
        .await
        .unwrap();

    assert!(matches!(
        service.stop().await,
        Err(RecorderError::Storage(StorageError::InvalidPcmFormat(_)))
    ));
}

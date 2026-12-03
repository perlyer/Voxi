//! A track whose rotation fails mid-recording refuses audio until the
//! rotation is retried. The refused span is filled with silence so both
//! tracks stay time-aligned, the gap is reported, and the retry runs at a
//! bounded rate instead of on every capture callback.

use std::{
    fs, io,
    io::Write,
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex,
    },
};

use voxi_domain::{ConversationId, TrackRole};
use voxi_storage::{AudioGap, CanonicalPcmBuffer, DurableFs, SpoolStore, StdDurableFs};

/// Real filesystem; microphone commit lines fail while armed.
#[derive(Clone, Default)]
struct MicrophoneJournalFault {
    /// Number of further microphone commit lines that fail.
    remaining_failures: Arc<Mutex<usize>>,
    persistent: Arc<AtomicBool>,
    microphone_attempts: Arc<AtomicUsize>,
}
impl MicrophoneJournalFault {
    fn fail_once(&self) {
        *self.remaining_failures.lock().unwrap() = 1;
    }
    fn fail_always(&self) {
        self.persistent.store(true, Ordering::SeqCst);
    }
    fn heal(&self) {
        self.persistent.store(false, Ordering::SeqCst);
        *self.remaining_failures.lock().unwrap() = 0;
    }
    fn attempts(&self) -> usize {
        self.microphone_attempts.load(Ordering::SeqCst)
    }
}
impl DurableFs for MicrophoneJournalFault {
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
            self.microphone_attempts.fetch_add(1, Ordering::SeqCst);
            let mut remaining = self.remaining_failures.lock().unwrap();
            let fails_once = *remaining > 0;
            if fails_once {
                *remaining -= 1;
            }
            if fails_once || self.persistent.load(Ordering::SeqCst) {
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

const SEGMENT: u64 = 10_000;
const BUFFER: usize = 1_000;
const MIC: i16 = 100;
const SYS: i16 = 200;

fn mono() -> CanonicalPcmBuffer {
    CanonicalPcmBuffer::mono_48khz(vec![MIC; BUFFER])
}

fn stereo() -> CanonicalPcmBuffer {
    CanonicalPcmBuffer {
        samples: vec![SYS; BUFFER * 2],
        sample_rate_hz: 48_000,
        channels: 2,
    }
}

/// All committed samples of one track, in segment order.
fn track(dir: &Path, role: &str) -> Vec<i16> {
    let mut index = 0;
    let mut samples = Vec::new();
    while let Ok(file) = fs::File::open(dir.join(format!("{role}_{index}.flac"))) {
        let mut reader = claxon::FlacReader::new(file).unwrap();
        let info = reader.streaminfo();
        let len = info.samples.unwrap() as usize * info.channels as usize;
        samples.extend(reader.samples().take(len).map(|s| s.unwrap() as i16));
        index += 1;
    }
    samples
}

#[test]
fn a_transient_journal_failure_leaves_both_tracks_aligned_with_silence_in_the_gap() {
    let root = tempfile::tempdir().unwrap();
    let fault = MicrophoneJournalFault::default();
    let mut spool =
        SpoolStore::begin_with_fs(root.path(), ConversationId::new(), fault.clone(), SEGMENT)
            .unwrap();
    let dir = spool.root().to_path_buf();
    let buffers = 100;
    let mut refused = 0;
    for index in 0..buffers {
        if index == 9 {
            // The tenth buffer fills microphone segment 0; its commit fails once.
            fault.fail_once();
        }
        if spool.append_pcm(TrackRole::Microphone, mono()).is_err() {
            refused += 1;
        }
        spool.append_pcm(TrackRole::System, stereo()).unwrap();
    }
    assert!(refused > 0, "the failure was never reported to the caller");
    assert!(spool.gaps_recovered());
    let gap = spool.audio_gap();
    assert_eq!(
        gap,
        AudioGap {
            microphone_frames: 48_000,
            system_frames: 0,
        }
    );
    spool.stop_and_seal().unwrap();

    let microphone = track(&dir, "microphone");
    let system = track(&dir, "system");
    let total = buffers * BUFFER;
    assert_eq!(system.len(), total * 2);
    assert_eq!(microphone.len(), total, "tracks drifted out of alignment");
    // Segment 0 is intact, the refused span is silence, and the audio after
    // the successful retry lands where it was captured.
    let gap_start = 10 * BUFFER;
    let gap_end = gap_start + 48_000;
    assert!(microphone[..gap_start].iter().all(|&s| s == MIC));
    assert!(microphone[gap_start..gap_end].iter().all(|&s| s == 0));
    assert!(microphone[gap_end..].iter().all(|&s| s == MIC));
}

#[test]
fn a_persistently_failing_rotation_is_retried_at_a_bounded_rate() {
    let root = tempfile::tempdir().unwrap();
    let fault = MicrophoneJournalFault::default();
    let mut spool =
        SpoolStore::begin_with_fs(root.path(), ConversationId::new(), fault.clone(), SEGMENT)
            .unwrap();
    let dir = spool.root().to_path_buf();
    fault.fail_always();
    let buffers = 200;
    for _ in 0..buffers {
        let _ = spool.append_pcm(TrackRole::Microphone, mono());
        spool.append_pcm(TrackRole::System, stereo()).unwrap();
    }
    // One failed attempt inside the append that filled segment 0, then one
    // retry per 48 000 refused frames -- not one per capture callback.
    let refused_frames = (buffers - 10) * BUFFER;
    let attempts = fault.attempts();
    assert!(
        (2..=1 + refused_frames.div_ceil(48_000)).contains(&attempts),
        "{attempts} rotation attempts for {refused_frames} refused frames"
    );

    fault.heal();
    assert_eq!(
        spool.audio_gap().microphone_frames,
        refused_frames as u64,
        "every refused frame is reported"
    );
    // Never recovered during capture: no silence is ever written for it.
    assert!(!spool.gaps_recovered());
    spool.stop_and_seal().unwrap();
    let microphone = track(&dir, "microphone");
    assert_eq!(microphone.len(), 10 * BUFFER);
    assert!(microphone.iter().all(|&s| s == MIC));
}

#[test]
fn the_retry_interval_is_configurable() {
    let root = tempfile::tempdir().unwrap();
    let fault = MicrophoneJournalFault::default();
    let mut spool =
        SpoolStore::begin_with_fs(root.path(), ConversationId::new(), fault.clone(), SEGMENT)
            .unwrap();
    spool.rotation_retry_frames = 5_000;
    fault.fail_always();
    for _ in 0..40 {
        let _ = spool.append_pcm(TrackRole::Microphone, mono());
    }
    // 30 refused buffers: about one retry per 5 refused buffers.
    let attempts = fault.attempts();
    assert!((6..=8).contains(&attempts), "{attempts} rotation attempts");
}

#[test]
fn a_recovered_gap_above_the_cap_is_not_filled_and_is_not_recovered() {
    let root = tempfile::tempdir().unwrap();
    let fault = MicrophoneJournalFault::default();
    let mut spool =
        SpoolStore::begin_with_fs(root.path(), ConversationId::new(), fault.clone(), SEGMENT)
            .unwrap();
    let dir = spool.root().to_path_buf();
    assert_eq!(spool.max_gap_frames, 240_000, "default cap is 5 s");
    spool.max_gap_frames = 20_000;
    for index in 0..100 {
        if index == 9 {
            fault.fail_once();
        }
        let _ = spool.append_pcm(TrackRole::Microphone, mono());
        spool.append_pcm(TrackRole::System, stereo()).unwrap();
    }
    // The rotation recovered, but 48 000 refused frames exceed the cap: no
    // silence is written and the track stays refused.
    assert!(!spool.gaps_recovered());
    spool.stop_and_seal().unwrap();
    let microphone = track(&dir, "microphone");
    assert!(microphone.iter().all(|&s| s == MIC), "silence was written");
    assert!(microphone.len() < 100 * BUFFER);
}

#[test]
fn a_format_error_is_never_a_recovered_gap() {
    let root = tempfile::tempdir().unwrap();
    let mut spool = SpoolStore::begin(root.path(), ConversationId::new(), SEGMENT).unwrap();
    spool.append_pcm(TrackRole::Microphone, mono()).unwrap();
    assert!(spool.gaps_recovered());
    let odd = CanonicalPcmBuffer {
        samples: vec![SYS; 3],
        sample_rate_hz: 48_000,
        channels: 2,
    };
    assert!(spool.append_pcm(TrackRole::System, odd).is_err());
    spool.append_pcm(TrackRole::System, stereo()).unwrap();
    assert!(!spool.gaps_recovered());
}

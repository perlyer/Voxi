use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use voxi_domain::{ConversationId, TimestampNs, TrackRole};
use voxi_storage::{CanonicalPcmBuffer, DurableFs, SegmentBoundary, SpoolStore, StorageError};

/// Real filesystem durability that records every path passed to `sync_file`.
#[derive(Clone, Default)]
struct CountingFs {
    synced: Arc<Mutex<Vec<PathBuf>>>,
}
impl CountingFs {
    fn part_syncs(&self) -> usize {
        self.synced
            .lock()
            .unwrap()
            .iter()
            .filter(|path| path.extension().is_some_and(|ext| ext == "part"))
            .count()
    }
    /// Syncs of encoded FLAC staged as `<file>.flac.tmp` before its rename.
    fn encoded_syncs(&self) -> usize {
        self.synced
            .lock()
            .unwrap()
            .iter()
            .filter(|path| path.to_string_lossy().ends_with(".flac.tmp"))
            .count()
    }
}
impl DurableFs for CountingFs {
    fn sync_file(&self, path: &Path) -> io::Result<()> {
        self.synced.lock().unwrap().push(path.to_path_buf());
        voxi_storage::StdDurableFs.sync_file(path)
    }
    fn sync_dir(&self, _: &Path) -> io::Result<()> {
        Ok(())
    }
    fn atomic_rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        fs::rename(from, to)
    }
}

fn boundary() -> SegmentBoundary {
    SegmentBoundary {
        start: TimestampNs(0),
        end: TimestampNs(0),
    }
}

fn system(samples: Vec<i16>) -> CanonicalPcmBuffer {
    CanonicalPcmBuffer {
        samples,
        sample_rate_hz: 48_000,
        channels: 2,
    }
}

/// The legacy staging layout: `PCM0`, LE sample rate, channel count, LE i16 samples.
fn legacy_part_bytes(channels: u8, samples: &[i16]) -> Vec<u8> {
    let mut bytes = b"PCM0".to_vec();
    bytes.extend_from_slice(&48_000_u32.to_le_bytes());
    bytes.push(channels);
    for sample in samples {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    bytes
}

fn ramp(len: usize, seed: i32) -> Vec<i16> {
    (0..len)
        .map(|i| ((i as i32 * 37 + seed) % 2_000 - 1_000) as i16)
        .collect()
}

#[test]
fn appends_below_one_second_do_not_sync_and_one_second_syncs_exactly_once() {
    let root = tempfile::tempdir().unwrap();
    let fs = CountingFs::default();
    let mut spool = SpoolStore::begin_with_fs(
        root.path(),
        ConversationId::new(),
        fs.clone(),
        SpoolStore::<CountingFs>::DEFAULT_SEGMENT_FRAMES,
    )
    .unwrap();
    // 100 callbacks of 470 frames = 47_000 frames, below one second of audio.
    for i in 0..100 {
        spool
            .append_pcm(
                TrackRole::Microphone,
                CanonicalPcmBuffer::mono_48khz(ramp(470, i)),
            )
            .unwrap();
    }
    assert_eq!(fs.part_syncs(), 0, "sub-second staging must not fsync");
    spool
        .append_pcm(
            TrackRole::Microphone,
            CanonicalPcmBuffer::mono_48khz(ramp(1_000, 7)),
        )
        .unwrap();
    assert_eq!(fs.part_syncs(), 1, "one second of audio syncs exactly once");
    // The cadence is tracked per track: system audio has its own budget.
    for i in 0..50 {
        spool
            .append_pcm(TrackRole::System, system(ramp(1_880, i)))
            .unwrap();
    }
    assert_eq!(fs.part_syncs(), 1);
    spool
        .append_pcm(TrackRole::System, system(ramp(2_000, 3)))
        .unwrap();
    assert_eq!(fs.part_syncs(), 2);
    // The next sync for the microphone needs another full second since the last one.
    spool
        .append_pcm(
            TrackRole::Microphone,
            CanonicalPcmBuffer::mono_48khz(ramp(47_999, 9)),
        )
        .unwrap();
    assert_eq!(fs.part_syncs(), 2);
    spool
        .append_pcm(
            TrackRole::Microphone,
            CanonicalPcmBuffer::mono_48khz(ramp(1, 9)),
        )
        .unwrap();
    assert_eq!(fs.part_syncs(), 3);
}

#[test]
fn rotate_and_seal_sync_the_part_before_finalising_it() {
    let root = tempfile::tempdir().unwrap();
    let fs = CountingFs::default();
    let mut spool =
        SpoolStore::begin_with_fs(root.path(), ConversationId::new(), fs.clone(), 480_000).unwrap();
    spool
        .append_pcm(
            TrackRole::Microphone,
            CanonicalPcmBuffer::mono_48khz(ramp(480, 1)),
        )
        .unwrap();
    spool
        .append_pcm(TrackRole::System, system(ramp(960, 2)))
        .unwrap();
    assert_eq!(fs.part_syncs(), 0);
    spool.rotate(TrackRole::Microphone, boundary()).unwrap();
    // PCM part before encode, encoded FLAC before rename.
    assert_eq!((fs.part_syncs(), fs.encoded_syncs()), (1, 1));
    let sealed = spool.stop_and_seal().unwrap();
    assert_eq!((fs.part_syncs(), fs.encoded_syncs()), (2, 2));
    assert_eq!(sealed.manifest.artifacts.len(), 2);
}

#[test]
fn staged_part_bytes_match_the_legacy_format() {
    let root = tempfile::tempdir().unwrap();
    let mut spool = SpoolStore::begin(root.path(), ConversationId::new(), 480_000).unwrap();
    let mut mic = Vec::new();
    let mut sys = Vec::new();
    for i in 0..25 {
        let chunk = ramp(480 + i as usize, i);
        mic.extend_from_slice(&chunk);
        spool
            .append_pcm(TrackRole::Microphone, CanonicalPcmBuffer::mono_48khz(chunk))
            .unwrap();
        let chunk = ramp(2 * (300 + i as usize), -i);
        sys.extend_from_slice(&chunk);
        spool.append_pcm(TrackRole::System, system(chunk)).unwrap();
    }
    // A crash at this point leaves exactly what was staged, in the legacy layout.
    let mic_part = spool.root().join("microphone_0.part");
    let sys_part = spool.root().join("system_0.part");
    assert_eq!(fs::read(&mic_part).unwrap(), legacy_part_bytes(1, &mic));
    assert_eq!(fs::read(&sys_part).unwrap(), legacy_part_bytes(2, &sys));
}

#[test]
fn a_part_left_by_a_crash_holds_whole_frames_only() {
    let root = tempfile::tempdir().unwrap();
    let id = ConversationId::new();
    let conversation = root.path().join(id.to_string());
    {
        let mut spool = SpoolStore::begin(root.path(), id, 480_000).unwrap();
        for i in 0..40 {
            spool
                .append_pcm(TrackRole::System, system(ramp(2 * (441 + i as usize), i)))
                .unwrap();
        }
        // Simulated crash: the store is dropped without rotate or seal.
    }
    let bytes = fs::read(conversation.join("system_0.part")).unwrap();
    assert_eq!(&bytes[..4], b"PCM0");
    assert_eq!(bytes[8], 2);
    assert_eq!(
        (bytes.len() - 9) % 4,
        0,
        "part must contain whole stereo frames"
    );
    let frames: usize = (0..40).map(|i| 441 + i).sum();
    assert_eq!(bytes.len() - 9, frames * 4);
}

#[test]
fn rotation_output_is_independent_of_callback_size() {
    let samples = ramp(5_000, 11);
    let encode = |chunk: usize| {
        let root = tempfile::tempdir().unwrap();
        let mut spool = SpoolStore::begin(root.path(), ConversationId::new(), 480_000).unwrap();
        for part in samples.chunks(chunk) {
            spool
                .append_pcm(
                    TrackRole::Microphone,
                    CanonicalPcmBuffer::mono_48khz(part.to_vec()),
                )
                .unwrap();
        }
        spool.rotate(TrackRole::Microphone, boundary()).unwrap();
        let flac = fs::read(spool.root().join("microphone_0.flac")).unwrap();
        let journal = fs::read_to_string(spool.root().join("journal.ndjson")).unwrap();
        assert!(!spool.root().join("microphone_0.part").exists());
        (flac, journal)
    };
    let (whole_flac, whole_journal) = encode(samples.len());
    let (chunked_flac, chunked_journal) = encode(97);
    assert_eq!(whole_flac, chunked_flac);
    assert_eq!(whole_journal, chunked_journal);
    assert_eq!(
        whole_journal,
        format!(
            "{{\"kind\":\"commit\",\"file\":\"microphone_0.flac\",\"bytes\":{}}}\n",
            whole_flac.len()
        )
    );
    let decoded = {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("x.flac");
        fs::write(&path, &chunked_flac).unwrap();
        let mut reader = claxon::FlacReader::open(&path).unwrap();
        assert_eq!(reader.streaminfo().samples, Some(samples.len() as u64));
        reader
            .samples()
            .take(samples.len())
            .map(|s| s.unwrap() as i16)
            .collect::<Vec<_>>()
    };
    assert_eq!(decoded, samples);
}

/// Fails the first `sync_file` of a staged file that holds encoded FLAC.
#[derive(Clone, Default)]
struct FailEncodedPartSyncOnce {
    failed: Arc<Mutex<bool>>,
}
impl DurableFs for FailEncodedPartSyncOnce {
    fn sync_file(&self, path: &Path) -> io::Result<()> {
        let encoded_part =
            path.to_string_lossy().ends_with(".flac.tmp") && fs::read(path)?.starts_with(b"fLaC");
        let mut failed = self.failed.lock().unwrap();
        if encoded_part && !*failed {
            *failed = true;
            return Err(io::Error::other("injected"));
        }
        voxi_storage::StdDurableFs.sync_file(path)
    }
    fn sync_dir(&self, _: &Path) -> io::Result<()> {
        Ok(())
    }
    fn atomic_rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        fs::rename(from, to)
    }
}

#[test]
fn rotate_retry_after_a_failed_encoded_part_sync_publishes_the_segment() {
    let root = tempfile::tempdir().unwrap();
    let fs_impl = FailEncodedPartSyncOnce::default();
    let mut spool =
        SpoolStore::begin_with_fs(root.path(), ConversationId::new(), fs_impl, 480_000).unwrap();
    let samples = ramp(900, 4);
    spool
        .append_pcm(
            TrackRole::Microphone,
            CanonicalPcmBuffer::mono_48khz(samples.clone()),
        )
        .unwrap();
    assert!(spool.rotate(TrackRole::Microphone, boundary()).is_err());
    assert!(!spool.root().join("microphone_0.flac").exists());
    spool.rotate(TrackRole::Microphone, boundary()).unwrap();
    let mut reader = claxon::FlacReader::open(spool.root().join("microphone_0.flac")).unwrap();
    let decoded: Vec<i16> = reader
        .samples()
        .take(samples.len())
        .map(|s| s.unwrap() as i16)
        .collect();
    assert_eq!(decoded, samples);
}

#[test]
fn an_existing_part_is_resumed_only_when_aligned_and_same_format() {
    let root = tempfile::tempdir().unwrap();
    let id = ConversationId::new();
    let dir = root.path().join(id.to_string());
    fs::create_dir_all(&dir).unwrap();
    let mut torn = legacy_part_bytes(1, &[5, 6]);
    torn.push(0);
    fs::write(dir.join("microphone_0.part"), &torn).unwrap();
    fs::write(dir.join("system_0.part"), legacy_part_bytes(1, &[5, 6])).unwrap();
    let mut spool = SpoolStore::begin(root.path(), id, 480_000).unwrap();
    assert!(matches!(
        spool.append_pcm(
            TrackRole::Microphone,
            CanonicalPcmBuffer::mono_48khz(vec![7])
        ),
        Err(StorageError::InvalidSegment(_))
    ));
    assert!(matches!(
        spool.append_pcm(TrackRole::System, system(vec![7, 8])),
        Err(StorageError::InvalidSegment(_))
    ));
    assert_eq!(fs::read(dir.join("microphone_0.part")).unwrap(), torn);

    fs::write(dir.join("microphone_0.part"), legacy_part_bytes(1, &[5, 6])).unwrap();
    spool
        .append_pcm(
            TrackRole::Microphone,
            CanonicalPcmBuffer::mono_48khz(vec![7]),
        )
        .unwrap();
    // The refused frame is replaced by silence, keeping the track's timing.
    assert_eq!(
        fs::read(dir.join("microphone_0.part")).unwrap(),
        legacy_part_bytes(1, &[5, 6, 0, 7])
    );
}

#[test]
fn writer_reopens_on_the_next_index_after_rotation() {
    let root = tempfile::tempdir().unwrap();
    let mut spool = SpoolStore::begin(root.path(), ConversationId::new(), 1_000).unwrap();
    let samples = ramp(2_500, 5);
    for part in samples.chunks(333) {
        spool
            .append_pcm(
                TrackRole::Microphone,
                CanonicalPcmBuffer::mono_48khz(part.to_vec()),
            )
            .unwrap();
    }
    assert!(spool.root().join("microphone_0.flac").exists());
    assert!(spool.root().join("microphone_1.flac").exists());
    assert_eq!(
        fs::read(spool.root().join("microphone_2.part")).unwrap(),
        legacy_part_bytes(1, &samples[2_000..])
    );
}

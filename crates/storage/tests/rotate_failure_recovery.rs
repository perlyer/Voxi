//! Fault injection at every durable step of a segment rotation, followed by a
//! retry: no accepted audio may be lost, no published file may be overwritten,
//! and every published file has exactly one journal commit.

use std::{
    collections::BTreeMap,
    fs, io,
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use voxi_domain::{ConversationId, TimestampNs, TrackRole};
use voxi_storage::{
    recover_all, CanonicalPcmBuffer, DurableFs, RecoveryState, SegmentBoundary, SpoolStore,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Step {
    /// `sync_file` of the PCM staging part.
    SyncPart,
    /// Writing the encoded FLAC stores half of it, then fails.
    WriteFlac,
    /// `sync_file` of the encoded FLAC before it is renamed into place.
    SyncFlac,
    /// The rename fails before it takes effect.
    Rename,
    /// The rename takes effect but still reports an error.
    RenameLate,
    SyncDir,
    /// The journal append fails before writing anything.
    AppendJournal,
    /// The journal append writes half of the commit line, then fails.
    TornAppendJournal,
    SyncJournal,
}

const STEPS: [Step; 9] = [
    Step::SyncPart,
    Step::WriteFlac,
    Step::SyncFlac,
    Step::Rename,
    Step::RenameLate,
    Step::SyncDir,
    Step::AppendJournal,
    Step::TornAppendJournal,
    Step::SyncJournal,
];

/// Real filesystem operations with one armed, one-shot fault.
#[derive(Clone, Default)]
struct FaultFs {
    armed: Arc<Mutex<Option<Step>>>,
    part_syncs: Arc<Mutex<usize>>,
}
impl FaultFs {
    fn arm(&self, step: Step) {
        *self.armed.lock().unwrap() = Some(step);
    }
    fn fires(&self, step: Step) -> bool {
        let mut armed = self.armed.lock().unwrap();
        if *armed == Some(step) {
            *armed = None;
            true
        } else {
            false
        }
    }
    fn part_syncs(&self) -> usize {
        *self.part_syncs.lock().unwrap()
    }
}
fn injected() -> io::Error {
    io::Error::other("injected")
}
impl DurableFs for FaultFs {
    fn sync_file(&self, path: &Path) -> io::Result<()> {
        let step = if path
            .file_name()
            .is_some_and(|name| name == "journal.ndjson")
        {
            Step::SyncJournal
        } else if path.extension().is_some_and(|ext| ext == "part")
            && fs::read(path)?.starts_with(b"PCM0")
        {
            *self.part_syncs.lock().unwrap() += 1;
            Step::SyncPart
        } else {
            Step::SyncFlac
        };
        if self.fires(step) {
            return Err(injected());
        }
        voxi_storage::StdDurableFs.sync_file(path)
    }
    fn write_file(&self, path: &Path, contents: &[u8]) -> io::Result<()> {
        if self.fires(Step::WriteFlac) {
            fs::write(path, &contents[..contents.len() / 2])?;
            return Err(injected());
        }
        fs::write(path, contents)
    }
    fn sync_dir(&self, path: &Path) -> io::Result<()> {
        if self.fires(Step::SyncDir) {
            return Err(injected());
        }
        voxi_storage::StdDurableFs.sync_dir(path)
    }
    fn atomic_rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        if self.fires(Step::Rename) {
            return Err(injected());
        }
        fs::rename(from, to)?;
        if self.fires(Step::RenameLate) {
            return Err(injected());
        }
        Ok(())
    }
    fn append_journal(&self, path: &Path, line: &[u8]) -> io::Result<()> {
        if self.fires(Step::AppendJournal) {
            return Err(injected());
        }
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?;
        if self.fires(Step::TornAppendJournal) {
            file.write_all(&line[..line.len() / 2])?;
            return Err(injected());
        }
        file.write_all(line)
    }
}

fn boundary() -> SegmentBoundary {
    SegmentBoundary {
        start: TimestampNs(0),
        end: TimestampNs(0),
    }
}

fn mono(samples: &[i16]) -> CanonicalPcmBuffer {
    CanonicalPcmBuffer::mono_48khz(samples.to_vec())
}

fn system(samples: &[i16]) -> CanonicalPcmBuffer {
    CanonicalPcmBuffer {
        samples: samples.to_vec(),
        sample_rate_hz: 48_000,
        channels: 2,
    }
}

fn ramp(len: usize, seed: i32) -> Vec<i16> {
    (0..len)
        .map(|i| ((i as i32 * 37 + seed) % 2_000 - 1_000) as i16)
        .collect()
}

/// The staging layout: `PCM0`, LE sample rate, channel count, LE i16 samples.
fn pcm_part_bytes(channels: u8, samples: &[i16]) -> Vec<u8> {
    let mut bytes = b"PCM0".to_vec();
    bytes.extend_from_slice(&48_000_u32.to_le_bytes());
    bytes.push(channels);
    for sample in samples {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    bytes
}

fn decode(path: &Path) -> Vec<i16> {
    let mut reader = claxon::FlacReader::open(path).unwrap();
    // The final fixed-size block is padded; the stream header holds the true length.
    let info = reader.streaminfo();
    let samples = info.samples.unwrap() as usize * info.channels as usize;
    reader
        .samples()
        .take(samples)
        .map(|s| s.unwrap() as i16)
        .collect()
}

/// Complete journal lines as (file, bytes), failing on any malformed line.
fn journal(dir: &Path) -> Vec<(String, u64)> {
    let text = fs::read_to_string(dir.join("journal.ndjson")).unwrap_or_default();
    assert!(
        text.is_empty() || text.ends_with('\n'),
        "torn journal: {text:?}"
    );
    text.lines()
        .map(|line| {
            let value: serde_json::Value = serde_json::from_str(line)
                .unwrap_or_else(|_| panic!("malformed journal line {line:?} in {text:?}"));
            assert_eq!(value["kind"], "commit");
            (
                value["file"].as_str().unwrap().to_string(),
                value["bytes"].as_u64().unwrap(),
            )
        })
        .collect()
}

/// FLAC files of one track, keyed by segment index.
fn track_files(dir: &Path, role: &str) -> BTreeMap<u64, PathBuf> {
    fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter_map(|path| {
            let name = path.file_name()?.to_str()?.to_string();
            let index = name
                .strip_prefix(&format!("{role}_"))?
                .strip_suffix(".flac")?
                .parse()
                .ok()?;
            Some((index, path))
        })
        .collect()
}

/// Every published file has exactly one valid commit with its exact size, and
/// nothing unpublished is committed.
fn assert_journal_matches_published(dir: &Path, context: &str) {
    let commits = journal(dir);
    let mut committed: Vec<_> = commits.iter().map(|(file, _)| file.clone()).collect();
    committed.sort();
    let before = committed.len();
    committed.dedup();
    assert_eq!(
        committed.len(),
        before,
        "{context}: duplicate commits {commits:?}"
    );
    let mut published: Vec<_> = ["microphone", "system"]
        .iter()
        .flat_map(|role| track_files(dir, role).into_values())
        .map(|path| path.file_name().unwrap().to_str().unwrap().to_string())
        .collect();
    published.sort();
    assert_eq!(committed, published, "{context}");
    for (file, bytes) in commits {
        assert_eq!(
            fs::metadata(dir.join(&file)).unwrap().len(),
            bytes,
            "{context}"
        );
    }
}

fn leftovers(dir: &Path) -> Vec<String> {
    fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_str().unwrap().to_string())
        .filter(|name| name.ends_with(".part") || name.ends_with(".tmp"))
        .collect()
}

#[test]
fn a_failed_rotation_step_is_resumed_by_retry_without_losing_or_overwriting_audio() {
    for step in STEPS {
        let context = format!("{step:?}");
        let root = tempfile::tempdir().unwrap();
        let fault = FaultFs::default();
        let mut spool =
            SpoolStore::begin_with_fs(root.path(), ConversationId::new(), fault.clone(), 1_000)
                .unwrap();
        // Retry a pending rotation on the very next append; the retry rate
        // limit has its own tests.
        spool.rotation_retry_frames = 0;
        let dir = spool.root().to_path_buf();
        let mut accepted = Vec::new();

        // A full segment triggers rotation inside the append; the step fails.
        let first = ramp(1_000, 1);
        fault.arm(step);
        assert!(
            spool
                .append_pcm(TrackRole::Microphone, mono(&first))
                .is_err(),
            "{context}"
        );
        assert!(
            fault.armed.lock().unwrap().is_none(),
            "{context}: fault never fired"
        );
        // Until the segment is committed, its durable PCM stays untouched on disk.
        assert_eq!(
            fs::read(dir.join("microphone_0.part")).ok(),
            Some(pcm_part_bytes(1, &first)),
            "{context}: staged PCM was rewritten or removed before the commit"
        );
        accepted.extend_from_slice(&first);

        // Capture keeps delivering audio before anyone retries the rotation. The
        // append finishes the pending rotation first, so its audio goes to the
        // next segment and never into the one being published.
        let during = ramp(300, 2);
        spool
            .append_pcm(TrackRole::Microphone, mono(&during))
            .unwrap_or_else(|error| panic!("{context}: append after one fault: {error:?}"));
        assert_eq!(
            decode(&dir.join("microphone_0.flac")),
            first,
            "{context}: the pending segment was not committed first"
        );
        accepted.extend_from_slice(&during);

        spool
            .rotate(TrackRole::Microphone, boundary())
            .unwrap_or_else(|error| panic!("{context}: retry failed: {error:?}"));
        let after = ramp(200, 3);
        spool
            .append_pcm(TrackRole::Microphone, mono(&after))
            .unwrap();
        accepted.extend_from_slice(&after);
        let sealed = spool.stop_and_seal().unwrap();

        let files = track_files(&dir, "microphone");
        assert_eq!(
            files.keys().copied().collect::<Vec<_>>(),
            (0..files.len() as u64).collect::<Vec<_>>(),
            "{context}: segment indices must be contiguous"
        );
        assert_eq!(
            decode(&files[&0]),
            first,
            "{context}: the first segment was lost or overwritten"
        );
        let recorded: Vec<i16> = files.values().flat_map(|path| decode(path)).collect();
        assert_eq!(recorded, accepted, "{context}: accepted audio was lost");
        assert_journal_matches_published(&dir, &context);
        assert_eq!(sealed.manifest.artifacts.len(), files.len(), "{context}");
        assert!(
            leftovers(&dir).is_empty(),
            "{context}: {:?}",
            leftovers(&dir)
        );

        let recovered = recover_all(root.path()).unwrap();
        assert_eq!(recovered[0].committed_segments, files.len(), "{context}");
        assert_eq!(recovered[0].lost_tail_bytes, 0, "{context}");
    }
}

#[test]
fn a_crash_after_a_failed_rotation_step_recovers_a_consistent_conversation() {
    for step in STEPS {
        let context = format!("{step:?}");
        let root = tempfile::tempdir().unwrap();
        let fault = FaultFs::default();
        let dir = {
            let mut spool =
                SpoolStore::begin_with_fs(root.path(), ConversationId::new(), fault.clone(), 1_000)
                    .unwrap();
            // Retry a pending rotation on the very next append; the retry rate
            // limit has its own tests.
            spool.rotation_retry_frames = 0;
            spool
                .append_pcm(TrackRole::System, system(&ramp(2_000, 5)))
                .unwrap();
            fault.arm(step);
            assert!(spool
                .append_pcm(TrackRole::Microphone, mono(&ramp(1_000, 1)))
                .is_err());
            let _ = spool.append_pcm(TrackRole::Microphone, mono(&ramp(300, 2)));
            spool.root().to_path_buf()
            // Simulated crash: the store is dropped without retry or seal.
        };
        let recovered = recover_all(root.path()).unwrap();
        // The system segment is committed, and so is the microphone one: the
        // follow-up append retried its rotation before staging new audio.
        assert_eq!(recovered[0].committed_segments, 2, "{context}");
        assert_eq!(recovered[0].state, RecoveryState::Sealable, "{context}");
        assert!(
            leftovers(&dir).is_empty(),
            "{context}: {:?}",
            leftovers(&dir)
        );
        assert_eq!(
            decode(&dir.join("system_0.flac")),
            ramp(2_000, 5),
            "{context}"
        );
        assert_eq!(
            decode(&dir.join("microphone_0.flac")),
            ramp(1_000, 1),
            "{context}"
        );
    }
}

#[test]
fn a_torn_journal_append_does_not_corrupt_another_tracks_commit() {
    let root = tempfile::tempdir().unwrap();
    let fault = FaultFs::default();
    let mut spool =
        SpoolStore::begin_with_fs(root.path(), ConversationId::new(), fault.clone(), 1_000)
            .unwrap();
    let dir = spool.root().to_path_buf();
    spool
        .append_pcm(TrackRole::Microphone, mono(&ramp(400, 1)))
        .unwrap();
    spool
        .append_pcm(TrackRole::System, system(&ramp(600, 2)))
        .unwrap();
    fault.arm(Step::TornAppendJournal);
    assert!(spool.rotate(TrackRole::Microphone, boundary()).is_err());
    // Another track commits while the torn microphone line is still on disk.
    spool.rotate(TrackRole::System, boundary()).unwrap();
    assert_eq!(recover_all(root.path()).unwrap()[0].committed_segments, 1);
    spool.rotate(TrackRole::Microphone, boundary()).unwrap();
    assert_journal_matches_published(&dir, "torn append");
    assert_eq!(journal(&dir).len(), 2);
    assert_eq!(recover_all(root.path()).unwrap()[0].committed_segments, 2);
}

#[test]
fn a_failed_periodic_sync_is_retried_and_loses_no_audio() {
    let root = tempfile::tempdir().unwrap();
    let fault = FaultFs::default();
    let mut spool =
        SpoolStore::begin_with_fs(root.path(), ConversationId::new(), fault.clone(), 480_000)
            .unwrap();
    let first = ramp(48_000, 1);
    fault.arm(Step::SyncPart);
    // One second of audio makes the periodic sync due; it fails after the write.
    assert!(spool
        .append_pcm(TrackRole::Microphone, mono(&first))
        .is_err());
    assert_eq!(fault.part_syncs(), 1);
    // The sync stays due, so the next append retries it.
    let second = ramp(10, 2);
    spool
        .append_pcm(TrackRole::Microphone, mono(&second))
        .unwrap();
    assert_eq!(fault.part_syncs(), 2);
    // Once it succeeded, the cadence restarts from zero.
    spool
        .append_pcm(TrackRole::Microphone, mono(&ramp(10, 3)))
        .unwrap();
    assert_eq!(fault.part_syncs(), 2);
    spool.rotate(TrackRole::Microphone, boundary()).unwrap();
    let mut expected = first;
    expected.extend_from_slice(&second);
    expected.extend_from_slice(&ramp(10, 3));
    assert_eq!(decode(&spool.root().join("microphone_0.flac")), expected);
}

#[test]
fn recovery_reclaims_staging_files_without_counting_committed_audio_as_lost() {
    let root = tempfile::tempdir().unwrap();
    let id = ConversationId::new();
    let dir = root.path().join(id.to_string());
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("microphone_0.flac"), b"flac").unwrap();
    fs::write(
        dir.join("journal.ndjson"),
        "{\"kind\":\"commit\",\"file\":\"microphone_0.flac\",\"bytes\":4}\n",
    )
    .unwrap();
    // A crash after the commit but before its PCM source was removed.
    fs::write(dir.join("microphone_0.part"), pcm_part_bytes(1, &[1, 2])).unwrap();
    // A crash while the next segment was being encoded.
    fs::write(dir.join("microphone_1.part"), pcm_part_bytes(1, &[3])).unwrap();
    fs::write(dir.join("microphone_1.flac.tmp"), b"fLaC-torn").unwrap();
    let recovered = recover_all(root.path()).unwrap();
    assert_eq!(recovered[0].committed_segments, 1);
    assert_eq!(recovered[0].lost_tail_bytes, 11);
    assert!(leftovers(&dir).is_empty(), "{:?}", leftovers(&dir));
    assert_eq!(fs::read(dir.join("microphone_0.flac")).unwrap(), b"flac");
}

#[test]
fn audio_after_a_transient_journal_append_failure_mid_recording_is_kept() {
    let root = tempfile::tempdir().unwrap();
    let fault = FaultFs::default();
    let mut spool =
        SpoolStore::begin_with_fs(root.path(), ConversationId::new(), fault.clone(), 1_000)
            .unwrap();
    // Retry a pending rotation on the very next append; the retry rate
    // limit has its own tests.
    spool.rotation_retry_frames = 0;
    let dir = spool.root().to_path_buf();

    // A full segment rotates inside the append; its commit line fails once.
    let first = ramp(1_000, 1);
    fault.arm(Step::AppendJournal);
    assert!(spool
        .append_pcm(TrackRole::Microphone, mono(&first))
        .is_err());

    // Capture keeps going and nobody calls `rotate` explicitly: the next
    // append finishes the pending rotation and its audio is staged.
    let later = ramp(400, 2);
    spool
        .append_pcm(TrackRole::Microphone, mono(&later))
        .unwrap();
    let tail = ramp(250, 3);
    spool
        .append_pcm(TrackRole::Microphone, mono(&tail))
        .unwrap();
    spool.stop_and_seal().unwrap();

    let files = track_files(&dir, "microphone");
    assert_eq!(files.keys().copied().collect::<Vec<_>>(), vec![0, 1]);
    assert_eq!(decode(&files[&0]), first);
    let mut expected = later;
    expected.extend_from_slice(&tail);
    assert_eq!(decode(&files[&1]), expected);
    assert_journal_matches_published(&dir, "transient journal append");
    assert!(leftovers(&dir).is_empty(), "{:?}", leftovers(&dir));
}

#[test]
fn an_append_is_refused_while_the_pending_rotation_still_fails() {
    let root = tempfile::tempdir().unwrap();
    let fault = FaultFs::default();
    let mut spool =
        SpoolStore::begin_with_fs(root.path(), ConversationId::new(), fault.clone(), 1_000)
            .unwrap();
    // Retry a pending rotation on the very next append; the retry rate
    // limit has its own tests.
    spool.rotation_retry_frames = 0;
    let dir = spool.root().to_path_buf();
    let first = ramp(1_000, 1);
    fault.arm(Step::AppendJournal);
    assert!(spool
        .append_pcm(TrackRole::Microphone, mono(&first))
        .is_err());

    // The retried rotation fails again: the append is refused and nothing is
    // staged into the segment that is being published.
    fault.arm(Step::SyncDir);
    assert!(spool
        .append_pcm(TrackRole::Microphone, mono(&ramp(300, 2)))
        .is_err());
    assert!(fault.armed.lock().unwrap().is_none(), "retry never ran");
    assert_eq!(
        fs::read(dir.join("microphone_0.part")).ok(),
        Some(pcm_part_bytes(1, &first))
    );
    assert!(!dir.join("microphone_1.part").exists());

    let after = ramp(200, 3);
    spool
        .append_pcm(TrackRole::Microphone, mono(&after))
        .unwrap();
    assert_eq!(spool.audio_gap().microphone_frames, 300);
    spool.stop_and_seal().unwrap();
    let files = track_files(&dir, "microphone");
    assert_eq!(decode(&files[&0]), first);
    // The refused buffer is replaced by silence so the track keeps its timing.
    let mut expected = vec![0; 300];
    expected.extend_from_slice(&after);
    assert_eq!(decode(&files[&1]), expected);
    assert_journal_matches_published(&dir, "persistent failure");
}

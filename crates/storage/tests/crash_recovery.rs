use std::{
    fs,
    io::{self, Write},
    path::Path,
};

use sha2::{Digest, Sha256};
use voxi_domain::{ConversationId, TrackRole};
use voxi_storage::{
    recover_all, CanonicalPcmBuffer, DiskBudgetState, DurableFs, FreeSpaceProvider, RecoveryState,
    SegmentBoundary, SpoolStore, StorageError, GIB, MIB,
};

struct CrashFixture {
    root: tempfile::TempDir,
    conversation: ConversationId,
}

impl CrashFixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        Self {
            root,
            conversation: ConversationId::new(),
        }
    }

    fn root(&self) -> &std::path::Path {
        self.root.path()
    }

    fn conversation_dir(&self) -> std::path::PathBuf {
        self.root.path().join(self.conversation.to_string())
    }

    fn write_committed_flac(&self, role: TrackRole, index: u64, bytes: u64) {
        let dir = self.conversation_dir();
        fs::create_dir_all(&dir).unwrap();
        let filename = format!("{}_{}.flac", role_name(role), index);
        fs::write(dir.join(&filename), vec![0_u8; bytes as usize]).unwrap();
        fs::write(
            dir.join("journal.ndjson"),
            format!("{{\"kind\":\"commit\",\"file\":\"{filename}\",\"bytes\":{bytes}}}\n"),
        )
        .unwrap();
    }

    fn write_torn_part(&self, role: TrackRole, index: u64, contents: &[u8]) {
        fs::write(
            self.conversation_dir()
                .join(format!("{}_{}.part", role_name(role), index)),
            contents,
        )
        .unwrap();
    }
}

fn role_name(role: TrackRole) -> &'static str {
    match role {
        TrackRole::Microphone => "microphone",
        TrackRole::System => "system",
    }
}

#[test]
fn recovery_keeps_committed_segment_and_reports_torn_tail() {
    let fixture = CrashFixture::new();
    fixture.write_committed_flac(TrackRole::System, 0, 48_000);
    fixture.write_torn_part(TrackRole::System, 1, b"partial-frame");
    let recovered = recover_all(fixture.root()).unwrap();
    assert_eq!(recovered[0].committed_segments, 1);
    assert_eq!(recovered[0].lost_tail_bytes, 13);
    assert_eq!(recovered[0].state, RecoveryState::Sealable);
}

#[test]
fn recovery_ignores_a_torn_journal_tail() {
    let fixture = CrashFixture::new();
    fixture.write_committed_flac(TrackRole::System, 0, 11);
    fs::OpenOptions::new()
        .append(true)
        .open(fixture.conversation_dir().join("journal.ndjson"))
        .unwrap()
        .write_all(b"{\"kind\":\"commit\"")
        .unwrap();
    assert_eq!(
        recover_all(fixture.root()).unwrap()[0].committed_segments,
        1
    );
}

#[derive(Default)]
struct FailingFs {
    fail_at: std::cell::Cell<Option<usize>>,
    calls: std::cell::Cell<usize>,
}
impl FailingFs {
    fn at(n: usize) -> Self {
        Self {
            fail_at: std::cell::Cell::new(Some(n)),
            calls: std::cell::Cell::new(0),
        }
    }
    fn call(&self) -> io::Result<()> {
        let n = self.calls.get() + 1;
        self.calls.set(n);
        if self.fail_at.get() == Some(n) {
            Err(io::Error::other("injected"))
        } else {
            Ok(())
        }
    }
}
impl DurableFs for FailingFs {
    fn sync_file(&self, _: &Path) -> io::Result<()> {
        self.call()
    }
    fn sync_dir(&self, _: &Path) -> io::Result<()> {
        self.call()
    }
    fn atomic_rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.call()?;
        fs::rename(from, to)
    }
    fn append_journal(&self, path: &Path, line: &[u8]) -> io::Result<()> {
        self.call()?;
        fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?
            .write_all(line)
    }
}

#[test]
fn failures_at_every_durable_commit_step_never_create_a_false_journal_commit() {
    // Steps: sync PCM part, sync FLAC part, rename, sync dir, journal append, sync journal.
    // A sub-second append stages without a durable step, so every failure lands in rotate.
    for fail_at in 1..=6 {
        let root = tempfile::tempdir().unwrap();
        let id = ConversationId::new();
        let mut spool =
            SpoolStore::begin_with_fs(root.path(), id, FailingFs::at(fail_at), 48_000).unwrap();
        spool
            .append_pcm(
                TrackRole::System,
                CanonicalPcmBuffer {
                    samples: vec![1, 2],
                    sample_rate_hz: 48_000,
                    channels: 2,
                },
            )
            .unwrap();
        let result = spool.rotate(
            TrackRole::System,
            SegmentBoundary {
                start: voxi_domain::TimestampNs(0),
                end: voxi_domain::TimestampNs(1),
            },
        );
        assert!(
            matches!(result, Err(StorageError::Io(_))),
            "failure step {fail_at}: {result:?}"
        );
        let records = recover_all(root.path()).unwrap();
        assert_eq!(
            records[0].committed_segments,
            if fail_at == 6 { 1 } else { 0 },
            "failure step {fail_at}"
        );
    }
}

#[test]
fn sealing_hashes_published_segment_without_rewriting_it() {
    let root = tempfile::tempdir().unwrap();
    let id = ConversationId::new();
    let mut spool = SpoolStore::begin(root.path(), id, 48_000).unwrap();
    spool
        .append_pcm(
            TrackRole::Microphone,
            CanonicalPcmBuffer::mono_48khz(vec![1, -2, 3]),
        )
        .unwrap();
    spool
        .rotate(
            TrackRole::Microphone,
            SegmentBoundary {
                start: voxi_domain::TimestampNs(0),
                end: voxi_domain::TimestampNs(3),
            },
        )
        .unwrap();
    let source = spool.root().join("microphone_0.flac");
    let before = fs::read(&source).unwrap();
    assert_eq!(&before[..4], b"fLaC");
    let mut decoder = claxon::FlacReader::open(&source).unwrap();
    assert_eq!(decoder.streaminfo().sample_rate, 48_000);
    assert_eq!(decoder.streaminfo().channels, 1);
    assert_eq!(decoder.streaminfo().samples, Some(3));
    assert_eq!(
        decoder
            .samples()
            .take(3)
            .collect::<Result<Vec<_>, _>>()
            .unwrap(),
        vec![1, -2, 3]
    );
    let sealed = spool.stop_and_seal().unwrap();
    assert_eq!(fs::read(&source).unwrap(), before);
    assert_eq!(sealed.manifest.artifacts.len(), 1);
    assert_eq!(
        sealed.manifest.artifacts[0].sha256,
        format!("{:x}", Sha256::digest(&before))
    );
}

#[test]
fn sealing_rejects_a_corrupted_published_flac_without_rewriting_it() {
    let root = tempfile::tempdir().unwrap();
    let id = ConversationId::new();
    let mut spool = SpoolStore::begin(root.path(), id, 48_000).unwrap();
    spool
        .append_pcm(
            TrackRole::System,
            CanonicalPcmBuffer {
                samples: vec![7, 8, 9, 10],
                sample_rate_hz: 48_000,
                channels: 2,
            },
        )
        .unwrap();
    spool
        .rotate(
            TrackRole::System,
            SegmentBoundary {
                start: voxi_domain::TimestampNs(0),
                end: voxi_domain::TimestampNs(2),
            },
        )
        .unwrap();
    let source = spool.root().join("system_0.flac");
    let mut corrupt = fs::read(&source).unwrap();
    corrupt.truncate(8);
    fs::write(&source, &corrupt).unwrap();
    assert!(matches!(
        spool.stop_and_seal(),
        Err(StorageError::InvalidSegment(_))
    ));
    assert_eq!(fs::read(&source).unwrap(), corrupt);
}

#[test]
fn recovery_commits_only_safe_regular_flac_paths() {
    let fixture = CrashFixture::new();
    let dir = fixture.conversation_dir();
    fs::create_dir_all(dir.join("nested.flac")).unwrap();
    fs::write(dir.join("ok.flac"), b"ok").unwrap();
    fs::write(dir.join("wrong.wav"), b"no").unwrap();
    fs::write(
        dir.join("journal.ndjson"),
        concat!(
            "{\"kind\":\"commit\",\"file\":\"ok.flac\",\"bytes\":2}\n",
            "{\"kind\":\"commit\",\"file\":\"../outside.flac\",\"bytes\":2}\n",
            "{\"kind\":\"commit\",\"file\":\"/tmp/rooted.flac\",\"bytes\":2}\n",
            "{\"kind\":\"commit\",\"file\":\"wrong.wav\",\"bytes\":2}\n",
            "{\"kind\":\"commit\",\"file\":\"nested.flac\",\"bytes\":2}\n",
        ),
    )
    .unwrap();
    assert_eq!(
        recover_all(fixture.root()).unwrap()[0].committed_segments,
        1
    );
}

#[test]
fn append_pcm_enforces_canonical_role_formats_and_rejects_mixed_buffers() {
    let root = tempfile::tempdir().unwrap();
    let mut spool = SpoolStore::begin(root.path(), ConversationId::new(), 8).unwrap();
    assert!(matches!(
        spool.append_pcm(
            TrackRole::System,
            CanonicalPcmBuffer {
                samples: vec![1],
                sample_rate_hz: 48_000,
                channels: 1
            }
        ),
        Err(StorageError::InvalidPcmFormat(_))
    ));
    assert!(matches!(
        spool.append_pcm(
            TrackRole::Microphone,
            CanonicalPcmBuffer {
                samples: vec![1, 2],
                sample_rate_hz: 44_100,
                channels: 1
            }
        ),
        Err(StorageError::InvalidPcmFormat(_))
    ));
    spool
        .append_pcm(
            TrackRole::Microphone,
            CanonicalPcmBuffer::mono_48khz(vec![1, 2]),
        )
        .unwrap();
    assert!(matches!(
        spool.append_pcm(
            TrackRole::Microphone,
            CanonicalPcmBuffer {
                samples: vec![3, 4],
                sample_rate_hz: 48_000,
                channels: 2
            }
        ),
        Err(StorageError::InvalidPcmFormat(_))
    ));
}

#[test]
fn segment_frame_boundary_rotates_exactly_without_losing_samples_per_track() {
    let root = tempfile::tempdir().unwrap();
    let mut spool = SpoolStore::begin(root.path(), ConversationId::new(), 2).unwrap();
    spool
        .append_pcm(
            TrackRole::Microphone,
            CanonicalPcmBuffer::mono_48khz(vec![1]),
        )
        .unwrap();
    assert!(!spool.root().join("microphone_0.flac").exists());
    spool
        .append_pcm(
            TrackRole::Microphone,
            CanonicalPcmBuffer::mono_48khz(vec![2]),
        )
        .unwrap();
    assert!(spool.root().join("microphone_0.flac").exists());
    spool
        .append_pcm(
            TrackRole::Microphone,
            CanonicalPcmBuffer::mono_48khz(vec![3]),
        )
        .unwrap();
    spool
        .append_pcm(
            TrackRole::System,
            CanonicalPcmBuffer {
                samples: vec![10, 11, 12, 13],
                sample_rate_hz: 48_000,
                channels: 2,
            },
        )
        .unwrap();
    assert!(spool.root().join("system_0.flac").exists());
    spool
        .rotate(
            TrackRole::Microphone,
            SegmentBoundary {
                start: voxi_domain::TimestampNs(2),
                end: voxi_domain::TimestampNs(3),
            },
        )
        .unwrap();
    let mic0 = claxon::FlacReader::open(spool.root().join("microphone_0.flac")).unwrap();
    let mic1 = claxon::FlacReader::open(spool.root().join("microphone_1.flac")).unwrap();
    let sys0 = claxon::FlacReader::open(spool.root().join("system_0.flac")).unwrap();
    assert_eq!(mic0.streaminfo().samples, Some(2));
    assert_eq!(mic1.streaminfo().samples, Some(1));
    assert_eq!(sys0.streaminfo().samples, Some(2));
}

struct FixedFreeSpace(u64);
impl FreeSpaceProvider for FixedFreeSpace {
    fn free_bytes(&self) -> io::Result<u64> {
        Ok(self.0)
    }
}

#[test]
fn disk_budget_warning_and_stop_are_operational_and_testable() {
    let root = tempfile::tempdir().unwrap();
    let mut spool = SpoolStore::begin(root.path(), ConversationId::new(), 8).unwrap();
    assert_eq!(
        spool.check_disk_budget(&FixedFreeSpace(5 * GIB)).unwrap(),
        DiskBudgetState::Healthy
    );
    assert_eq!(
        spool
            .check_disk_budget(&FixedFreeSpace(5 * GIB - 1))
            .unwrap(),
        DiskBudgetState::Warning
    );
    assert!(spool.take_disk_warnings().next().is_some());
    spool
        .append_pcm(
            TrackRole::Microphone,
            CanonicalPcmBuffer::mono_48khz(vec![1, 2]),
        )
        .unwrap();
    assert_eq!(
        spool.check_disk_budget(&FixedFreeSpace(512 * MIB)).unwrap(),
        DiskBudgetState::Warning
    );
    assert_eq!(
        spool
            .check_disk_budget(&FixedFreeSpace(512 * MIB - 1))
            .unwrap(),
        DiskBudgetState::Stop
    );
    assert_eq!(
        recover_all(root.path()).unwrap()[0].state,
        RecoveryState::Sealable
    );
}

#[test]
fn rotate_encodes_segments_longer_than_flac_max_block_size() {
    // flacenc rejects block_size > 32767. A few seconds of 48 kHz audio is
    // already larger; the encoder must use a fixed block size instead of the
    // full frame count.
    let root = tempfile::tempdir().unwrap();
    let mut spool = SpoolStore::begin(root.path(), ConversationId::new(), 48_000 * 5).unwrap();
    let frames = 40_000_usize;
    let samples: Vec<i16> = (0..frames).map(|i| (i % 17) as i16).collect();
    spool
        .append_pcm(
            TrackRole::Microphone,
            CanonicalPcmBuffer::mono_48khz(samples),
        )
        .unwrap();
    spool
        .rotate(
            TrackRole::Microphone,
            SegmentBoundary {
                start: voxi_domain::TimestampNs(0),
                end: voxi_domain::TimestampNs(frames as u64),
            },
        )
        .unwrap();
    let path = spool.root().join("microphone_0.flac");
    let decoder = claxon::FlacReader::open(&path).unwrap();
    assert_eq!(decoder.streaminfo().sample_rate, 48_000);
    assert_eq!(decoder.streaminfo().channels, 1);
    assert_eq!(decoder.streaminfo().samples, Some(frames as u64));
}

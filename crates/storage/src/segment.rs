use std::{
    collections::{HashMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

use flacenc::{component::BitRepr, error::Verify};
use voxi_domain::{ConversationId, TimestampNs, TrackRole};

use crate::{
    disk_budget::{DiskBudget, DiskBudgetState, FreeSpaceProvider},
    journal::{encode_commit, CommitRecord},
    seal::{seal, SealedConversation},
};

#[derive(Debug)]
pub enum StorageError {
    Io(io::Error),
    Json(serde_json::Error),
    InvalidSegment(String),
    Encode(String),
    InvalidPcmFormat(String),
    Stopped,
}

impl std::fmt::Display for StorageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "storage I/O error: {e}"),
            Self::Json(e) => write!(f, "storage journal error: {e}"),
            Self::InvalidSegment(p) => write!(f, "invalid published segment: {p}"),
            Self::Encode(e) => write!(f, "FLAC encoding error: {e}"),
            Self::InvalidPcmFormat(e) => write!(f, "invalid canonical PCM format: {e}"),
            Self::Stopped => write!(f, "recording was stopped by disk budget"),
        }
    }
}
impl std::error::Error for StorageError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            Self::Json(e) => Some(e),
            Self::InvalidSegment(_) => None,
            Self::Encode(_) => None,
            Self::InvalidPcmFormat(_) | Self::Stopped => None,
        }
    }
}
impl From<serde_json::Error> for StorageError {
    fn from(value: serde_json::Error) -> Self {
        Self::Json(value)
    }
}

/// Operations whose durability semantics are injectable in tests.
pub trait DurableFs {
    fn sync_file(&self, path: &Path) -> io::Result<()>;
    fn sync_dir(&self, path: &Path) -> io::Result<()>;
    fn atomic_rename(&self, from: &Path, to: &Path) -> io::Result<()>;
    /// Creates or truncates a private staging file with the given contents.
    fn write_file(&self, path: &Path, contents: &[u8]) -> io::Result<()> {
        fs::write(path, contents)
    }
    /// The journal entry is appended only after the final file and its parent directory are durable.
    fn append_journal(&self, path: &Path, line: &[u8]) -> io::Result<()> {
        let mut file = OpenOptions::new().create(true).append(true).open(path)?;
        file.write_all(line)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct StdDurableFs;
impl DurableFs for StdDurableFs {
    fn sync_file(&self, path: &Path) -> io::Result<()> {
        sync_file(path)
    }
    fn sync_dir(&self, path: &Path) -> io::Result<()> {
        sync_directory(path)
    }
    fn atomic_rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        fs::rename(from, to)
    }
}

/// Flush file contents. On Windows, `FlushFileBuffers` requires write access, so a
/// read-only open returns `PermissionDenied`.
#[cfg(not(windows))]
fn sync_file(path: &Path) -> io::Result<()> {
    OpenOptions::new().read(true).open(path)?.sync_all()
}

#[cfg(windows)]
fn sync_file(path: &Path) -> io::Result<()> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)?
        .sync_all()
}

/// Flush directory metadata. On Windows, opening a directory requires
/// `FILE_FLAG_BACKUP_SEMANTICS` or `File::open` returns `PermissionDenied`.
/// `FlushFileBuffers` also needs write access on the directory handle.
#[cfg(not(windows))]
fn sync_directory(path: &Path) -> io::Result<()> {
    fs::File::open(path)?.sync_all()
}

#[cfg(windows)]
fn sync_directory(path: &Path) -> io::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;

    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?
        .sync_all()
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CanonicalPcmBuffer {
    pub samples: Vec<i16>,
    pub sample_rate_hz: u32,
    pub channels: u8,
}
impl CanonicalPcmBuffer {
    pub fn mono_48khz(samples: Vec<i16>) -> Self {
        Self {
            samples,
            sample_rate_hz: 48_000,
            channels: 1,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SegmentBoundary {
    pub start: TimestampNs,
    pub end: TimestampNs,
}

/// The open staging `.part` of one track.
///
/// Frame counts live in memory so the capture path never stats the file, and
/// each append is a single write of whole frames.
struct PartWriter {
    file: File,
    channels: u8,
    staged_frames: u64,
    unsynced_frames: u64,
}

/// Lifecycle of a track's current `.part` across a rotation.
enum PartState {
    /// Accepting PCM appends.
    Staging(PartWriter),
    /// The encoded FLAC stream is in `<file>.flac.tmp` and the PCM part is kept;
    /// a retried rotation must not re-encode it.
    Encoded { bytes: u64 },
    /// The FLAC stream is in place under its final name but not yet committed.
    /// The index has not advanced, so no PCM is staged until a retried
    /// rotation commits it; `journaled` records whether its commit line was
    /// appended, so a retry never writes a second one.
    Renamed { bytes: u64, journaled: bool },
}

pub struct SpoolStore<F: DurableFs> {
    root: PathBuf,
    conversation_id: ConversationId,
    fs: F,
    pub segment_frames: u64,
    next_index: HashMap<TrackRole, u64>,
    parts: HashMap<TrackRole, PartState>,
    published: HashSet<String>,
    /// Journal length before an append that failed and may have left a torn line.
    journal_repair_len: Option<u64>,
    disk_warnings: Vec<String>,
    stopped: bool,
    /// Refused PCM frames are retried at most once per this many refused
    /// frames of a track (about one second of audio by default).
    pub rotation_retry_frames: u64,
    /// Largest refused span per track, in frames, that is replaced by
    /// silence once the track recovers. A larger span is never filled.
    pub max_gap_frames: u64,
    gaps: HashMap<TrackRole, TrackGap>,
    /// A buffer was rejected for its format; that audio is not a gap.
    format_rejected: bool,
}

/// Audio a track refused while it could not stage PCM.
#[derive(Clone, Copy, Debug, Default)]
struct TrackGap {
    /// Refused frames not yet replaced by silence.
    pending_frames: u64,
    /// Every refused frame of the recording, replaced by silence or not.
    total_frames: u64,
    /// Refused frames since the last attempt to retry a pending rotation.
    frames_since_retry: u64,
}

/// Frames of audio each track refused during the recording. They are
/// replaced by the same number of silent frames, so both tracks stay
/// time-aligned, but the audio itself is gone.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AudioGap {
    pub microphone_frames: u64,
    pub system_frames: u64,
}

impl SpoolStore<StdDurableFs> {
    pub fn begin(
        root: impl Into<PathBuf>,
        conversation_id: ConversationId,
        segment_frames: u64,
    ) -> Result<Self, StorageError> {
        Self::begin_with_fs(root, conversation_id, StdDurableFs, segment_frames)
    }
}

impl<F: DurableFs> SpoolStore<F> {
    pub const DEFAULT_SEGMENT_FRAMES: u64 = 60 * 48_000;
    /// Staged audio is made durable once per second of audio per track, which
    /// bounds power-loss exposure to about one second of audio per track.
    pub const SYNC_INTERVAL_FRAMES: u64 = 48_000;
    /// Default for [`Self::rotation_retry_frames`]: one second of audio.
    pub const ROTATION_RETRY_FRAMES: u64 = 48_000;
    /// Default for [`Self::max_gap_frames`]: five seconds of audio.
    pub const MAX_GAP_FRAMES: u64 = 240_000;
    pub fn begin_with_fs(
        root: impl Into<PathBuf>,
        conversation_id: ConversationId,
        fs: F,
        segment_frames: u64,
    ) -> Result<Self, StorageError> {
        let root = root.into().join(conversation_id.to_string());
        fs::create_dir_all(&root)?;
        Ok(Self {
            root,
            conversation_id,
            fs,
            segment_frames: if segment_frames == 0 {
                Self::DEFAULT_SEGMENT_FRAMES
            } else {
                segment_frames
            },
            next_index: HashMap::new(),
            parts: HashMap::new(),
            published: HashSet::new(),
            journal_repair_len: None,
            disk_warnings: Vec::new(),
            stopped: false,
            rotation_retry_frames: Self::ROTATION_RETRY_FRAMES,
            max_gap_frames: Self::MAX_GAP_FRAMES,
            gaps: HashMap::new(),
            format_rejected: false,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Stages PCM for the track, rotating whenever a segment is full.
    ///
    /// Audio the track cannot stage is refused with an error and counted. A
    /// rotation that failed part-way is retried at most once per
    /// [`Self::rotation_retry_frames`] refused frames, and once the track
    /// accepts audio again a refused span of at most [`Self::max_gap_frames`]
    /// is first replaced by the same number of silent frames, so both tracks
    /// stay time-aligned. A longer span is never filled: the track stays
    /// refused and [`Self::gaps_recovered`] reports it.
    pub fn append_pcm(
        &mut self,
        role: TrackRole,
        buffer: CanonicalPcmBuffer,
    ) -> Result<(), StorageError> {
        if self.stopped {
            return Err(StorageError::Stopped);
        }
        if let Err(error) = validate_format(role, &buffer) {
            self.format_rejected = true;
            return Err(error);
        }
        let frames = (buffer.samples.len() / usize::from(buffer.channels)) as u64;
        if self.rotation_pending(role) {
            let since_retry = self.gaps.get(&role).map_or(0, |gap| gap.frames_since_retry);
            if since_retry < self.rotation_retry_frames {
                self.refuse(role, frames);
                return Err(StorageError::InvalidSegment(
                    self.part_path(role).display().to_string(),
                ));
            }
            if let Err(error) = self.rotate(role, zero_boundary()) {
                self.refuse_after_attempt(role, frames);
                return Err(error);
            }
        }
        if let Err(error) = self.fill_gap(role) {
            if self.rotation_pending(role) {
                self.refuse_after_attempt(role, frames);
            } else {
                self.refuse(role, frames);
            }
            return Err(error);
        }
        match self.stage(role, &buffer) {
            Ok(()) => Ok(()),
            Err((error, staged)) => {
                if self.rotation_pending(role) {
                    self.refuse_after_attempt(role, frames - staged);
                } else {
                    self.refuse(role, frames - staged);
                }
                Err(error)
            }
        }
    }

    fn rotation_pending(&self, role: TrackRole) -> bool {
        matches!(
            self.parts.get(&role),
            Some(PartState::Encoded { .. } | PartState::Renamed { .. })
        )
    }

    fn refuse(&mut self, role: TrackRole, frames: u64) {
        let gap = self.gaps.entry(role).or_default();
        gap.pending_frames += frames;
        gap.total_frames += frames;
        gap.frames_since_retry += frames;
    }

    /// Counts frames refused by a rotation attempt that has just failed; the
    /// retry interval restarts from this attempt.
    fn refuse_after_attempt(&mut self, role: TrackRole, frames: u64) {
        self.gaps.entry(role).or_default().frames_since_retry = 0;
        self.refuse(role, frames);
    }

    /// Stages the track's pending refused span as silence, through the same
    /// rotation-aware path as captured audio. A track that has refused more
    /// than [`Self::max_gap_frames`] is never filled and stays refused.
    fn fill_gap(&mut self, role: TrackRole) -> Result<(), StorageError> {
        if self
            .gaps
            .get(&role)
            .is_some_and(|gap| gap.pending_frames > 0 && gap.total_frames > self.max_gap_frames)
        {
            return Err(StorageError::InvalidSegment(
                self.part_path(role).display().to_string(),
            ));
        }
        let channels = match role {
            TrackRole::Microphone => 1,
            TrackRole::System => 2,
        };
        loop {
            let pending = self.gaps.get(&role).map_or(0, |gap| gap.pending_frames);
            if pending == 0 {
                return Ok(());
            }
            let chunk = pending.min(Self::SYNC_INTERVAL_FRAMES);
            let silence = CanonicalPcmBuffer {
                samples: vec![0; chunk as usize * usize::from(channels)],
                sample_rate_hz: 48_000,
                channels,
            };
            let outcome = self.stage(role, &silence);
            let staged = match &outcome {
                Ok(()) => chunk,
                Err((_, staged)) => *staged,
            };
            if let Some(gap) = self.gaps.get_mut(&role) {
                gap.pending_frames -= staged;
            }
            outcome.map_err(|(error, _)| error)?;
        }
    }

    /// Appends whole frames, rotating each time the segment fills. On error,
    /// returns how many frames of the buffer were staged before it.
    fn stage(
        &mut self,
        role: TrackRole,
        buffer: &CanonicalPcmBuffer,
    ) -> Result<(), (StorageError, u64)> {
        let channels = usize::from(buffer.channels);
        let mut cursor = 0;
        let staged = |cursor: usize| (cursor / channels) as u64;
        while cursor < buffer.samples.len() {
            let staged_frames = match self.writer(role, buffer) {
                Ok(writer) => writer.staged_frames,
                Err(error) => return Err((error, staged(cursor))),
            };
            let available_frames = self.segment_frames - staged_frames;
            let available_samples = (available_frames as usize) * channels;
            let take_samples = available_samples.min(buffer.samples.len() - cursor);
            self.append_staged(role, &buffer.samples[cursor..cursor + take_samples])
                .map_err(|error| (error, staged(cursor)))?;
            cursor += take_samples;
            let outcome = if staged_frames + (take_samples / channels) as u64 == self.segment_frames
            {
                // Rotation syncs the part itself before reading it.
                self.rotate(role, zero_boundary())
            } else {
                self.sync_if_due(role)
            };
            outcome.map_err(|error| (error, staged(cursor)))?;
        }
        Ok(())
    }

    /// Whether every refused span of the recording was recovered during
    /// capture: no rotation is pending, every refused span within the cap was
    /// already replaced by silence, and no buffer was rejected for its format.
    pub fn gaps_recovered(&self) -> bool {
        !self.format_rejected
            && [TrackRole::Microphone, TrackRole::System]
                .into_iter()
                .all(|role| !self.rotation_pending(role))
            && self
                .gaps
                .values()
                .all(|gap| gap.pending_frames == 0 && gap.total_frames <= self.max_gap_frames)
    }

    /// Frames each track has refused so far in this recording.
    pub fn audio_gap(&self) -> AudioGap {
        let total = |role| self.gaps.get(&role).map_or(0, |gap| gap.total_frames);
        AudioGap {
            microphone_frames: total(TrackRole::Microphone),
            system_frames: total(TrackRole::System),
        }
    }

    pub fn check_disk_budget<P: FreeSpaceProvider>(
        &mut self,
        provider: &P,
    ) -> Result<DiskBudgetState, StorageError> {
        let state = DiskBudget::new(provider.free_bytes()?).state();
        match state {
            DiskBudgetState::Healthy => {}
            DiskBudgetState::Warning => self
                .disk_warnings
                .push("recording disk space is below 5 GiB".into()),
            DiskBudgetState::Stop => {
                self.disk_warnings
                    .push("recording disk space is below 512 MiB; stopping safely".into());
                for role in [TrackRole::Microphone, TrackRole::System] {
                    self.rotate(
                        role,
                        SegmentBoundary {
                            start: TimestampNs(0),
                            end: TimestampNs(0),
                        },
                    )?;
                }
                self.stopped = true;
            }
        }
        Ok(state)
    }

    pub fn take_disk_warnings(&mut self) -> impl Iterator<Item = String> + '_ {
        self.disk_warnings.drain(..)
    }

    /// Publishes the track's current part as the next FLAC segment.
    ///
    /// Every step is resumable: after a failure the track keeps its state and
    /// index, and a retry -- an explicit call, or an append once the retry
    /// interval has passed -- continues from the failed step. Appends are
    /// refused and counted as a gap meanwhile. The index advances only once
    /// the commit is durable.
    pub fn rotate(
        &mut self,
        role: TrackRole,
        _boundary: SegmentBoundary,
    ) -> Result<(), StorageError> {
        let part = self.part_path(role);
        let index = self.next_index.get(&role).copied().unwrap_or(0);
        let filename = format!("{}_{}.flac", role_name(role), index);
        let final_path = self.root.join(&filename);
        // Private until renamed; recovery reclaims it like a `.part`.
        let encoded = self.root.join(format!("{filename}.tmp"));
        let bytes = match self.parts.get(&role) {
            Some(PartState::Encoded { bytes } | PartState::Renamed { bytes, .. }) => *bytes,
            Some(PartState::Staging(_)) | None => {
                // Close the staging writer before the part is read. Each append is
                // written straight through, so nothing is left buffered.
                self.parts.remove(&role);
                if !part.exists() {
                    return Ok(());
                }
                // The staging PCM is durable before it is finalised into a standard FLAC stream.
                self.fs.sync_file(&part)?;
                let (sample_rate_hz, channels, samples) = read_staged_pcm(&part)?;
                let flac = encode_flac(&samples, sample_rate_hz, channels)?;
                // The durable PCM part is kept until the commit; the FLAC stream goes
                // to its own private file. Published files are never opened for writing.
                self.fs.write_file(&encoded, &flac)?;
                let bytes = flac.len() as u64;
                self.parts.insert(role, PartState::Encoded { bytes });
                bytes
            }
        };
        // Finalize FLAC -> fsync file -> rename -> fsync directory -> journal append+fsync.
        if matches!(self.parts.get(&role), Some(PartState::Encoded { .. })) {
            // A rename that took effect but reported an error leaves only the final file.
            if encoded.exists() || !final_path.exists() {
                self.fs.sync_file(&encoded)?;
                self.fs.atomic_rename(&encoded, &final_path)?;
            }
            self.parts.insert(
                role,
                PartState::Renamed {
                    bytes,
                    journaled: false,
                },
            );
        }
        self.fs.sync_dir(&self.root)?;
        let journal = self.root.join("journal.ndjson");
        if matches!(
            self.parts.get(&role),
            Some(PartState::Renamed {
                journaled: false,
                ..
            })
        ) {
            let line = encode_commit(&CommitRecord {
                kind: "commit".into(),
                file: filename.clone(),
                bytes,
            })?;
            self.append_commit(&journal, &line)?;
            self.parts.insert(
                role,
                PartState::Renamed {
                    bytes,
                    journaled: true,
                },
            );
        }
        self.fs.sync_file(&journal)?;
        // Committed: the next append for this track opens a fresh writer on the next index.
        self.parts.remove(&role);
        self.published.insert(filename);
        *self.next_index.entry(role).or_default() += 1;
        // The PCM source is redundant once its segment is committed. Removal is
        // best effort: a leftover is reclaimed by recovery and never reused,
        // because the track has moved on to the next index.
        let _ = fs::remove_file(&part);
        Ok(())
    }

    /// Appends one commit line. A failed append may leave a torn line, which
    /// would make every later line unreadable, so the journal is cut back to
    /// its last complete line before the next append of any track.
    fn append_commit(&mut self, journal: &Path, line: &[u8]) -> Result<(), StorageError> {
        let len = match self.journal_repair_len {
            Some(len) => {
                // Cut exactly to the last complete line; earlier commits are kept.
                let file = OpenOptions::new()
                    .create(true)
                    .truncate(false)
                    .write(true)
                    .open(journal)?;
                file.set_len(len)?;
                file.sync_all()?;
                self.journal_repair_len = None;
                len
            }
            None => match fs::metadata(journal) {
                Ok(metadata) => metadata.len(),
                Err(error) if error.kind() == io::ErrorKind::NotFound => 0,
                Err(error) => return Err(error.into()),
            },
        };
        if let Err(error) = self.fs.append_journal(journal, line) {
            self.journal_repair_len = Some(len);
            return Err(error.into());
        }
        Ok(())
    }

    pub fn stop_and_seal(mut self) -> Result<SealedConversation, StorageError> {
        for role in [TrackRole::Microphone, TrackRole::System] {
            self.rotate(
                role,
                SegmentBoundary {
                    start: TimestampNs(0),
                    end: TimestampNs(0),
                },
            )?;
        }
        let mut files: Vec<_> = self.published.into_iter().collect();
        files.sort();
        seal(self.root, self.conversation_id, files)
    }

    fn part_path(&self, role: TrackRole) -> PathBuf {
        self.root.join(format!(
            "{}_{}.part",
            role_name(role),
            self.next_index.get(&role).copied().unwrap_or(0)
        ))
    }

    /// Returns the staging writer for the track's current part, opening it on
    /// first use.
    fn writer(
        &mut self,
        role: TrackRole,
        buffer: &CanonicalPcmBuffer,
    ) -> Result<&mut PartWriter, StorageError> {
        let path = self.part_path(role);
        match self.parts.get(&role) {
            // The segment is being published; PCM would corrupt it or reuse its index.
            Some(PartState::Encoded { .. } | PartState::Renamed { .. }) => {
                return Err(StorageError::InvalidSegment(path.display().to_string()))
            }
            Some(PartState::Staging(writer)) if writer.channels != buffer.channels => {
                return Err(StorageError::InvalidSegment(path.display().to_string()))
            }
            Some(PartState::Staging(_)) => {}
            None => {
                let writer = open_part(&path, buffer)?;
                self.parts.insert(role, PartState::Staging(writer));
            }
        }
        match self.parts.get_mut(&role) {
            Some(PartState::Staging(writer)) => Ok(writer),
            _ => Err(StorageError::InvalidSegment(path.display().to_string())),
        }
    }

    /// Appends whole frames to the open staging writer with a single write.
    fn append_staged(&mut self, role: TrackRole, samples: &[i16]) -> Result<(), StorageError> {
        let Some(PartState::Staging(writer)) = self.parts.get_mut(&role) else {
            return Err(StorageError::InvalidSegment(
                self.part_path(role).display().to_string(),
            ));
        };
        let mut bytes = Vec::with_capacity(samples.len() * 2);
        for sample in samples {
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        if let Err(error) = writer.file.write_all(&bytes) {
            // A failed write may have been short, so the in-memory frame count can
            // no longer be trusted. Dropping the writer makes the next append
            // re-validate the part on disk and fail closed if it is misaligned.
            self.parts.remove(&role);
            return Err(error.into());
        }
        let frames = (samples.len() / usize::from(writer.channels)) as u64;
        writer.staged_frames += frames;
        writer.unsynced_frames += frames;
        Ok(())
    }

    /// Syncs the track's part once a second of audio has been staged since the
    /// previous sync.
    fn sync_if_due(&mut self, role: TrackRole) -> Result<(), StorageError> {
        let due = matches!(
            self.parts.get(&role),
            Some(PartState::Staging(writer)) if writer.unsynced_frames >= Self::SYNC_INTERVAL_FRAMES
        );
        if !due {
            return Ok(());
        }
        self.fs.sync_file(&self.part_path(role))?;
        if let Some(PartState::Staging(writer)) = self.parts.get_mut(&role) {
            writer.unsynced_frames = 0;
        }
        Ok(())
    }
}

/// Opens the staging part for appends. A new part gets the `PCM0` header; a
/// part left by an earlier failed rotation is resumed only if its header
/// matches the buffer format and it holds whole frames.
fn open_part(path: &Path, buffer: &CanonicalPcmBuffer) -> Result<PartWriter, StorageError> {
    let mut header = Vec::with_capacity(PCM_HEADER_LEN);
    header.extend_from_slice(b"PCM0");
    header.extend_from_slice(&buffer.sample_rate_hz.to_le_bytes());
    header.push(buffer.channels);
    match OpenOptions::new().append(true).create_new(true).open(path) {
        Ok(mut file) => {
            file.write_all(&header)?;
            Ok(PartWriter {
                file,
                channels: buffer.channels,
                staged_frames: 0,
                unsynced_frames: 0,
            })
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            let mut file = OpenOptions::new().read(true).append(true).open(path)?;
            let invalid = || StorageError::InvalidSegment(path.display().to_string());
            let bytes = file.metadata()?.len();
            let frame_bytes = 2 * u64::from(buffer.channels);
            if bytes < PCM_HEADER_LEN as u64 || (bytes - PCM_HEADER_LEN as u64) % frame_bytes != 0 {
                return Err(invalid());
            }
            let mut existing = [0_u8; PCM_HEADER_LEN];
            file.read_exact(&mut existing)?;
            if existing[..] != header[..] {
                return Err(invalid());
            }
            let staged_frames = (bytes - PCM_HEADER_LEN as u64) / frame_bytes;
            Ok(PartWriter {
                file,
                channels: buffer.channels,
                staged_frames,
                // Durability of the resumed bytes is unknown; count them as unsynced.
                unsynced_frames: staged_frames,
            })
        }
        Err(error) => Err(error.into()),
    }
}

/// `PCM0` magic, little-endian sample rate, channel count.
const PCM_HEADER_LEN: usize = 9;

fn validate_format(role: TrackRole, buffer: &CanonicalPcmBuffer) -> Result<(), StorageError> {
    let expected_channels = match role {
        TrackRole::System => 2,
        TrackRole::Microphone => 1,
    };
    if buffer.sample_rate_hz != 48_000
        || buffer.channels != expected_channels
        || buffer.samples.len() % usize::from(buffer.channels) != 0
    {
        return Err(StorageError::InvalidPcmFormat(format!(
            "{role:?} requires 48 kHz/{expected_channels} channels"
        )));
    }
    Ok(())
}

fn read_staged_pcm(path: &Path) -> Result<(u32, u8, Vec<i16>), StorageError> {
    let bytes = fs::read(path)?;
    if bytes.len() < 9 || &bytes[..4] != b"PCM0" {
        return Err(StorageError::InvalidSegment(path.display().to_string()));
    }
    let sample_rate_hz = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    let channels = bytes[8];
    if channels == 0 || (bytes.len() - 9) % 2 != 0 {
        return Err(StorageError::InvalidSegment(path.display().to_string()));
    }
    let samples = bytes[9..]
        .chunks_exact(2)
        .map(|sample| i16::from_le_bytes([sample[0], sample[1]]))
        .collect();
    Ok((sample_rate_hz, channels, samples))
}

fn encode_flac(
    samples: &[i16],
    sample_rate_hz: u32,
    channels: u8,
) -> Result<Vec<u8>, StorageError> {
    if samples.len() % usize::from(channels) != 0 {
        return Err(StorageError::Encode(
            "sample count is not interleaved by channel".into(),
        ));
    }
    let frames = samples.len() / usize::from(channels);
    let mut encoder = flacenc::config::Encoder::default();
    // Fixed-size FLAC blocks. Using the full stream length used to set
    // block_size to minutes of 48 kHz audio, which exceeds flacenc's
    // MAX_BLOCK_SIZE (32767) and failed every stop after ~0.7s of capture.
    encoder.block_size = frames.clamp(
        flacenc::constant::MIN_BLOCK_SIZE,
        flacenc::constant::DEFAULT_BLOCK_SIZE,
    );
    let config = encoder
        .into_verified()
        .map_err(|error| StorageError::Encode(format!("{error:?}")))?;
    let signal: Vec<i32> = samples.iter().copied().map(i32::from).collect();
    let source = flacenc::source::MemSource::from_samples(
        &signal,
        usize::from(channels),
        16,
        sample_rate_hz as usize,
    );
    let stream = flacenc::encode_with_fixed_block_size(&config, source, config.block_size)
        .map_err(|error| StorageError::Encode(format!("{error:?}")))?;
    let mut sink = flacenc::bitsink::ByteSink::new();
    stream
        .write(&mut sink)
        .map_err(|error| StorageError::Encode(format!("{error:?}")))?;
    Ok(sink.as_slice().to_vec())
}

fn zero_boundary() -> SegmentBoundary {
    SegmentBoundary {
        start: TimestampNs(0),
        end: TimestampNs(0),
    }
}

fn role_name(role: TrackRole) -> &'static str {
    match role {
        TrackRole::Microphone => "microphone",
        TrackRole::System => "system",
    }
}

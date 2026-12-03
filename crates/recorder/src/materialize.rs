//! Canonical dual-track FLAC materialization.
//!
//! Consumes a verified [`SealedConversation`] and produces one canonical
//! application input directory containing `microphone.flac`, `system.flac`,
//! and a canonical source manifest with byte sizes, SHA-256 values, sample
//! rate, channel count, frame count, and duration in milliseconds.
//!
//! The materializer never shells out and never invokes FFmpeg: segments are
//! decoded with the workspace-pinned `claxon` and re-encoded with the
//! workspace-pinned `flacenc`. Segments are decoded and re-encoded one at a
//! time (each recorder segment is itself bounded in length), and re-encoded
//! output is streamed straight to disk one FLAC frame at a time, so
//! materializing an arbitrarily long recording never requires holding the
//! whole recording -- decoded or re-encoded -- in memory at once. Only the
//! fixed-size `STREAMINFO` header (34 bytes) is ever rewritten in place,
//! once, after every frame has already been flushed to disk.
//!
//! Publication follows a same-parent candidate directory: every output file
//! is written and file-synced inside a temporary candidate directory next to
//! the final destination, the candidate directory itself is synced, and only
//! then is it atomically renamed into place, followed by a sync of the parent
//! directory. A prior, verifiable completed materialization for the same
//! conversation is reused idempotently instead of being redone.

use std::{
    collections::HashMap,
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use flacenc::{
    bitsink::{BitSink, ByteSink},
    component::{BitRepr, StreamInfo},
    error::Verify,
    source::Fill,
};
use md5::Md5;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use voxi_domain::{ArtifactV1, ConversationId, ManifestV1, TrackRole};

use crate::SealedConversation;

const MANIFEST_FILE_NAME: &str = "manifest.json";
const MIN_FLAC_BLOCK: usize = 64;
const MAX_FLAC_BLOCK: usize = 32767;
const TARGET_FLAC_BLOCK: usize = 4096;

/// FLAC metadata block type tag for `STREAMINFO`, per the format
/// specification (<https://xiph.org/flac/format.html#metadata_block_streaminfo>).
/// This is stable, spec-mandated data, not a `flacenc`-internal detail.
const STREAMINFO_BLOCK_TYPE: u8 = 0;

/// Windows `FILE_ATTRIBUTE_REPARSE_POINT`, per the Win32 API. This is
/// platform-independent data (not an API call), so the constant and the
/// classification helper below are defined and unit-tested unconditionally,
/// even though the only caller is `#[cfg(windows)]`.
#[cfg_attr(not(windows), allow(dead_code))]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;

#[cfg_attr(not(windows), allow(dead_code))]
fn is_reparse_point_attribute(attributes: u32) -> bool {
    attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

/// True if a filesystem link count indicates the file has additional hard
/// links beyond the one path being verified. Shared by the Unix (`nlink`)
/// and Windows (`nNumberOfLinks`) identity checks.
fn exceeds_single_link(link_count: u64) -> bool {
    link_count != 1
}

/// One canonical output track produced by materialization.
#[derive(Clone, Eq, PartialEq)]
pub struct MaterializedArtifact {
    pub relative_path: &'static str,
    pub bytes: u64,
    pub sha256: [u8; 32],
    pub frames: u64,
    pub sample_rate: u32,
    pub channels: u32,
}

/// The canonical materialized dual-track result for one conversation.
#[derive(Clone, Eq, PartialEq)]
pub struct MaterializedDualTrack {
    pub conversation_id: ConversationId,
    pub root: PathBuf,
    pub microphone: MaterializedArtifact,
    pub system: MaterializedArtifact,
    pub duration_ms: u64,
}

/// Failure reasons for materialization.
///
/// Every variant is intentionally fieldless: no path, hash, or transcript
/// content is ever carried inside this error, so both [`std::fmt::Debug`]
/// (derived) and [`std::fmt::Display`] (below) are constant, privacy-safe
/// strings.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MaterializeError {
    Io,
    MissingTrack,
    ForeignArtifact,
    DuplicateArtifact,
    ManifestGap,
    InconsistentFormat,
    SymlinkRejected,
    HardlinkRejected,
    NotRegularFile,
    SourceMutated,
    ZeroDuration,
    Overflow,
    OutputAliasesSource,
    OutputCollision,
    CandidateCleanupFailed,
    Decode,
    Encode,
}

impl std::fmt::Display for MaterializeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Io => "materialization failed: I/O error",
            Self::MissingTrack => "materialization failed: a required track is missing",
            Self::ForeignArtifact => "materialization failed: unexpected source artifact",
            Self::DuplicateArtifact => "materialization failed: duplicate source segment",
            Self::ManifestGap => "materialization failed: source segment sequence has a gap",
            Self::InconsistentFormat => "materialization failed: inconsistent audio format",
            Self::SymlinkRejected => "materialization failed: source is a symlink",
            Self::HardlinkRejected => "materialization failed: source is hard-linked",
            Self::NotRegularFile => "materialization failed: source is not a regular file",
            Self::SourceMutated => "materialization failed: verified source audio changed",
            Self::ZeroDuration => "materialization failed: zero duration",
            Self::Overflow => "materialization failed: arithmetic overflow",
            Self::OutputAliasesSource => "materialization failed: output aliases source",
            Self::OutputCollision => "materialization failed: output already exists and differs",
            Self::CandidateCleanupFailed => "materialization failed: candidate cleanup failed",
            Self::Decode => "materialization failed: audio decode error",
            Self::Encode => "materialization failed: audio encode error",
        })
    }
}

impl std::error::Error for MaterializeError {}

/// Materializes a verified sealed dual-track recording into one canonical,
/// immutable output directory under `output_parent`.
pub fn materialize_dual_track(
    sealed: &SealedConversation,
    output_parent: &Path,
) -> Result<MaterializedDualTrack, MaterializeError> {
    check_output_not_aliasing_source(output_parent, &sealed.root)?;

    let final_dir = output_parent.join(sealed.conversation_id.to_string());
    if final_dir.exists() {
        return reuse_existing(&final_dir, sealed.conversation_id);
    }

    let by_role = ordered_segments_by_role(&sealed.manifest)?;
    let artifacts_by_path: HashMap<&str, &ArtifactV1> = sealed
        .manifest
        .artifacts
        .iter()
        .map(|artifact| (artifact.relative_path.as_str(), artifact))
        .collect();

    let microphone_plan = build_role_plan(
        &sealed.root,
        &by_role,
        &artifacts_by_path,
        TrackRole::Microphone,
    )?;
    let system_plan = build_role_plan(
        &sealed.root,
        &by_role,
        &artifacts_by_path,
        TrackRole::System,
    )?;

    if microphone_plan.frames == 0 || system_plan.frames == 0 {
        return Err(MaterializeError::ZeroDuration);
    }

    let candidate_dir = create_candidate_dir(output_parent, sealed.conversation_id)?;

    match materialize_into_candidate(
        &sealed.root,
        &candidate_dir,
        sealed.conversation_id,
        &microphone_plan,
        &system_plan,
    ) {
        Ok((microphone, system, duration_ms)) => match fs::rename(&candidate_dir, &final_dir) {
            Ok(()) => {
                sync_dir(output_parent)?;
                Ok(MaterializedDualTrack {
                    conversation_id: sealed.conversation_id,
                    root: final_dir,
                    microphone,
                    system,
                    duration_ms,
                })
            }
            Err(_) => Err(finish_with_cleanup(
                &candidate_dir,
                MaterializeError::OutputCollision,
            )),
        },
        Err(error) => Err(finish_with_cleanup(&candidate_dir, error)),
    }
}

fn finish_with_cleanup(candidate_dir: &Path, error: MaterializeError) -> MaterializeError {
    match fs::remove_dir_all(candidate_dir) {
        Ok(()) => error,
        Err(_) => MaterializeError::CandidateCleanupFailed,
    }
}

struct RoleFormat {
    sample_rate: u32,
    channels: u32,
    bits_per_sample: u32,
}
impl PartialEq for RoleFormat {
    fn eq(&self, other: &Self) -> bool {
        self.sample_rate == other.sample_rate
            && self.channels == other.channels
            && self.bits_per_sample == other.bits_per_sample
    }
}

#[derive(Clone, Copy)]
struct SegmentRecord {
    len: u64,
    sha256: [u8; 32],
}

struct RolePlan {
    paths: Vec<String>,
    format: RoleFormat,
    frames: u64,
    records: Vec<SegmentRecord>,
}

fn build_role_plan(
    root: &Path,
    by_role: &HashMap<TrackRole, Vec<String>>,
    artifacts_by_path: &HashMap<&str, &ArtifactV1>,
    role: TrackRole,
) -> Result<RolePlan, MaterializeError> {
    let paths = by_role
        .get(&role)
        .cloned()
        .ok_or(MaterializeError::MissingTrack)?;
    let (records, format, frames) = verify_and_probe_role(root, &paths, artifacts_by_path)?;
    Ok(RolePlan {
        paths,
        format,
        frames,
        records,
    })
}

fn materialize_into_candidate(
    root: &Path,
    candidate_dir: &Path,
    conversation_id: ConversationId,
    microphone_plan: &RolePlan,
    system_plan: &RolePlan,
) -> Result<(MaterializedArtifact, MaterializedArtifact, u64), MaterializeError> {
    // The tracks share nothing, so the system track is decoded and encoded
    // while the microphone track is; decoding is serial within a track.
    let (microphone, system) = std::thread::scope(|scope| {
        let system = scope.spawn(|| {
            encode_role(
                root,
                &system_plan.paths,
                &system_plan.format,
                system_plan.frames,
                &candidate_dir.join("system.flac"),
                "system.flac",
            )
        });
        let microphone = encode_role(
            root,
            &microphone_plan.paths,
            &microphone_plan.format,
            microphone_plan.frames,
            &candidate_dir.join("microphone.flac"),
            "microphone.flac",
        );
        let system = system.join().map_err(|_| MaterializeError::Encode);
        (microphone, system)
    });
    let microphone = microphone?;
    let system = system??;

    // Second hash pass: reject any source mutation that happened while we
    // were busy decoding and re-encoding.
    verify_segments_unchanged(root, &microphone_plan.paths, &microphone_plan.records)?;
    verify_segments_unchanged(root, &system_plan.paths, &system_plan.records)?;

    let (duration_frames, duration_rate) = if microphone.frames >= system.frames {
        (microphone.frames, microphone.sample_rate)
    } else {
        (system.frames, system.sample_rate)
    };
    let duration_ms = duration_ms_from_frames(duration_frames, duration_rate)?;
    if duration_ms == 0 {
        return Err(MaterializeError::ZeroDuration);
    }

    write_canonical_manifest(
        candidate_dir,
        conversation_id,
        &microphone,
        &system,
        duration_ms,
    )?;
    sync_dir(candidate_dir)?;

    Ok((microphone, system, duration_ms))
}

fn check_output_not_aliasing_source(
    output_parent: &Path,
    source_root: &Path,
) -> Result<(), MaterializeError> {
    let output_canonical = fs::canonicalize(output_parent).map_err(|_| MaterializeError::Io)?;
    let source_canonical = fs::canonicalize(source_root).map_err(|_| MaterializeError::Io)?;
    if output_canonical == source_canonical
        || output_canonical.starts_with(&source_canonical)
        || source_canonical.starts_with(&output_canonical)
    {
        return Err(MaterializeError::OutputAliasesSource);
    }
    Ok(())
}

fn parse_segment_name(name: &str) -> Option<(TrackRole, u64)> {
    let (role, rest) = if let Some(rest) = name.strip_prefix("microphone_") {
        (TrackRole::Microphone, rest)
    } else {
        (TrackRole::System, name.strip_prefix("system_")?)
    };
    let digits = rest.strip_suffix(".flac")?;
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    if digits.len() > 1 && digits.starts_with('0') {
        return None;
    }
    digits.parse::<u64>().ok().map(|index| (role, index))
}

fn ordered_segments_by_role(
    manifest: &ManifestV1,
) -> Result<HashMap<TrackRole, Vec<String>>, MaterializeError> {
    let mut buckets: HashMap<TrackRole, Vec<(u64, String)>> = HashMap::new();
    for artifact in &manifest.artifacts {
        let (role, index) =
            parse_segment_name(&artifact.relative_path).ok_or(MaterializeError::ForeignArtifact)?;
        let bucket = buckets.entry(role).or_default();
        if bucket.iter().any(|(existing, _)| *existing == index) {
            return Err(MaterializeError::DuplicateArtifact);
        }
        bucket.push((index, artifact.relative_path.clone()));
    }
    let mut result = HashMap::new();
    for role in [TrackRole::Microphone, TrackRole::System] {
        let mut bucket = buckets
            .remove(&role)
            .ok_or(MaterializeError::MissingTrack)?;
        bucket.sort_by_key(|(index, _)| *index);
        for (expected, (index, _)) in bucket.iter().enumerate() {
            if *index != expected as u64 {
                return Err(MaterializeError::ManifestGap);
            }
        }
        result.insert(role, bucket.into_iter().map(|(_, name)| name).collect());
    }
    Ok(result)
}

/// Cross-platform file identity, captured without trusting a decode/encode
/// pass to detect a swapped or additionally-hard-linked source file.
///
/// - Unix: `(nlink, dev, ino)`.
/// - Windows: `(nNumberOfLinks, dwVolumeSerialNumber, file index)`, obtained
///   via `GetFileInformationByHandle` (the link count and file identity are
///   not exposed through stable `std::fs::Metadata` on Windows).
#[derive(Clone, Copy)]
struct FileIdentity {
    len: u64,
    link_count: u64,
    device_id: u64,
    file_id: u64,
}

fn verify_regular_file(path: &Path) -> Result<FileIdentity, MaterializeError> {
    let meta = fs::symlink_metadata(path).map_err(|_| MaterializeError::Io)?;
    if meta.file_type().is_symlink() {
        return Err(MaterializeError::SymlinkRejected);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if is_reparse_point_attribute(meta.file_attributes()) {
            return Err(MaterializeError::SymlinkRejected);
        }
    }
    if !meta.is_file() {
        return Err(MaterializeError::NotRegularFile);
    }
    #[cfg(unix)]
    let (link_count, device_id, file_id) = {
        use std::os::unix::fs::MetadataExt;
        (meta.nlink(), meta.dev(), meta.ino())
    };
    #[cfg(windows)]
    let (link_count, device_id, file_id) =
        windows_path_identity(path).map_err(|_| MaterializeError::Io)?;
    if exceeds_single_link(link_count) {
        return Err(MaterializeError::HardlinkRejected);
    }
    Ok(FileIdentity {
        len: meta.len(),
        link_count,
        device_id,
        file_id,
    })
}

fn verify_identity(file: &File, expected: &FileIdentity) -> Result<(), MaterializeError> {
    let actual_len = file.metadata().map_err(|_| MaterializeError::Io)?.len();
    if actual_len != expected.len {
        return Err(MaterializeError::SourceMutated);
    }
    #[cfg(unix)]
    let (link_count, device_id, file_id) = {
        use std::os::unix::fs::MetadataExt;
        let meta = file.metadata().map_err(|_| MaterializeError::Io)?;
        (meta.nlink(), meta.dev(), meta.ino())
    };
    #[cfg(windows)]
    let (link_count, device_id, file_id) =
        opened_file_identity(file).map_err(|_| MaterializeError::Io)?;
    if link_count != expected.link_count
        || device_id != expected.device_id
        || file_id != expected.file_id
    {
        return Err(MaterializeError::SourceMutated);
    }
    Ok(())
}

#[cfg(unix)]
fn open_no_follow(path: &Path) -> std::io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
}

#[cfg(windows)]
fn open_no_follow(path: &Path) -> std::io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
    // If the path was swapped for a reparse point after `verify_regular_file`
    // checked it, this opens the reparse point itself (which fails ordinary
    // reads) instead of silently following it to an attacker-controlled
    // target -- the same TOCTOU protection `O_NOFOLLOW` gives on Unix.
    fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

#[cfg(not(any(unix, windows)))]
fn open_no_follow(path: &Path) -> std::io::Result<File> {
    fs::OpenOptions::new().read(true).open(path)
}

/// Queries `(nNumberOfLinks, dwVolumeSerialNumber, file index)` for a path
/// without following a reparse point at the final component.
#[cfg(windows)]
fn windows_path_identity(path: &Path) -> std::io::Result<(u64, u64, u64)> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    opened_file_identity(&file)
}

/// Queries `(nNumberOfLinks, dwVolumeSerialNumber, file index)` for an
/// already-open handle via `GetFileInformationByHandle`. Stable
/// `std::fs::Metadata` does not expose any of these on Windows
/// (`MetadataExt::number_of_links`/`volume_serial_number`/`file_index` are
/// nightly-only, gated behind the unstable `windows_by_handle` feature).
#[cfg(windows)]
fn opened_file_identity(file: &File) -> std::io::Result<(u64, u64, u64)> {
    use std::{mem::MaybeUninit, os::windows::io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    };
    let mut information = MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::zeroed();
    // SAFETY: `file.as_raw_handle()` is a valid, open handle for the
    // lifetime of this call, and `information` is a correctly-sized,
    // zero-initialized out-buffer for `GetFileInformationByHandle`.
    let succeeded = unsafe {
        GetFileInformationByHandle(file.as_raw_handle() as isize, information.as_mut_ptr())
    };
    if succeeded == 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: `succeeded != 0` guarantees the API populated `information`.
    let information = unsafe { information.assume_init() };
    Ok((
        u64::from(information.nNumberOfLinks),
        u64::from(information.dwVolumeSerialNumber),
        (u64::from(information.nFileIndexHigh) << 32) | u64::from(information.nFileIndexLow),
    ))
}

fn hash_reader<R: Read>(reader: &mut R) -> Result<[u8; 32], MaterializeError> {
    let mut digest = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let count = reader.read(&mut buffer).map_err(|_| MaterializeError::Io)?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
    }
    Ok(digest.finalize().into())
}

fn to_hex(bytes: &[u8; 32]) -> String {
    let mut out = String::with_capacity(64);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn from_hex(value: &str) -> Option<[u8; 32]> {
    if value.len() != 64 {
        return None;
    }
    let mut out = [0_u8; 32];
    for (index, slot) in out.iter_mut().enumerate() {
        *slot = u8::from_str_radix(value.get(index * 2..index * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

fn probe_segment(path: &Path) -> Result<(RoleFormat, u64), MaterializeError> {
    let file = open_no_follow(path).map_err(|_| MaterializeError::Io)?;
    let reader = claxon::FlacReader::new(file).map_err(|_| MaterializeError::Decode)?;
    let info = reader.streaminfo();
    if info.sample_rate == 0 || info.channels == 0 || info.bits_per_sample == 0 {
        return Err(MaterializeError::InconsistentFormat);
    }
    let frames = info.samples.ok_or(MaterializeError::Decode)?;
    Ok((
        RoleFormat {
            sample_rate: info.sample_rate,
            channels: info.channels,
            bits_per_sample: info.bits_per_sample,
        },
        frames,
    ))
}

fn verify_and_probe_role(
    root: &Path,
    relative_paths: &[String],
    artifacts_by_path: &HashMap<&str, &ArtifactV1>,
) -> Result<(Vec<SegmentRecord>, RoleFormat, u64), MaterializeError> {
    let verified = map_ordered_in_parallel(relative_paths, |relative_path| {
        let artifact = artifacts_by_path
            .get(relative_path.as_str())
            .ok_or(MaterializeError::ForeignArtifact)?;
        let path = root.join(relative_path);
        let stat_meta = verify_regular_file(&path)?;
        if stat_meta.len != artifact.bytes {
            return Err(MaterializeError::SourceMutated);
        }
        let expected_sha256 = from_hex(&artifact.sha256).ok_or(MaterializeError::SourceMutated)?;
        let mut file = open_no_follow(&path).map_err(|_| MaterializeError::Io)?;
        verify_identity(&file, &stat_meta)?;
        let actual_sha256 = hash_reader(&mut file)?;
        if actual_sha256 != expected_sha256 {
            return Err(MaterializeError::SourceMutated);
        }
        let (segment_format, segment_frames) = probe_segment(&path)?;
        Ok((
            SegmentRecord {
                len: stat_meta.len,
                sha256: actual_sha256,
            },
            segment_format,
            segment_frames,
        ))
    })?;
    let mut records = Vec::with_capacity(verified.len());
    let mut format: Option<RoleFormat> = None;
    let mut total_frames = 0_u64;
    for (record, segment_format, segment_frames) in verified {
        match &format {
            None => format = Some(segment_format),
            Some(existing) if *existing == segment_format => {}
            Some(_) => return Err(MaterializeError::InconsistentFormat),
        }
        total_frames = total_frames
            .checked_add(segment_frames)
            .ok_or(MaterializeError::Overflow)?;
        records.push(record);
    }
    let format = format.ok_or(MaterializeError::MissingTrack)?;
    Ok((records, format, total_frames))
}

fn verify_segments_unchanged(
    root: &Path,
    relative_paths: &[String],
    records: &[SegmentRecord],
) -> Result<(), MaterializeError> {
    let pairs: Vec<_> = relative_paths.iter().zip(records).collect();
    map_ordered_in_parallel(&pairs, |(relative_path, record)| {
        let path = root.join(relative_path);
        let stat_meta = verify_regular_file(&path)?;
        if stat_meta.len != record.len {
            return Err(MaterializeError::SourceMutated);
        }
        let mut file = open_no_follow(&path).map_err(|_| MaterializeError::Io)?;
        let actual_sha256 = hash_reader(&mut file)?;
        if actual_sha256 != record.sha256 {
            return Err(MaterializeError::SourceMutated);
        }
        Ok(())
    })?;
    Ok(())
}

/// Applies `check` to every item on the available cores. Results keep the
/// input order, and the error reported is the one of the earliest failing
/// item, exactly as a sequential pass would report it.
fn map_ordered_in_parallel<I: Sync, T: Send>(
    items: &[I],
    check: impl Fn(&I) -> Result<T, MaterializeError> + Sync,
) -> Result<Vec<T>, MaterializeError> {
    map_indexed_in_parallel(items, encode_workers(), MaterializeError::Io, |_, item| {
        check(item)
    })
}

/// Splits `items` into at most `workers` contiguous chunks, applies `work`
/// (with each item's index) on its own thread per chunk, and returns the
/// results in input order. Every worker is joined before anything is
/// reported, so a later worker's panic can never escape; a panic becomes
/// `panic_error`, and the earliest failing chunk's first error wins.
fn map_indexed_in_parallel<I: Sync, T: Send>(
    items: &[I],
    workers: usize,
    panic_error: MaterializeError,
    work: impl Fn(usize, &I) -> Result<T, MaterializeError> + Sync,
) -> Result<Vec<T>, MaterializeError> {
    let per_worker = items.len().div_ceil(workers.max(1)).max(1);
    let outcomes: Vec<_> = std::thread::scope(|scope| {
        let work = &work;
        let handles: Vec<_> = items
            .chunks(per_worker)
            .enumerate()
            .map(|(chunk, chunk_items)| {
                scope.spawn(move || {
                    chunk_items
                        .iter()
                        .enumerate()
                        .map(|(index, item)| work(chunk * per_worker + index, item))
                        .collect::<Result<Vec<_>, _>>()
                })
            })
            .collect();
        handles.into_iter().map(|handle| handle.join()).collect()
    });
    let mut results = Vec::with_capacity(items.len());
    for outcome in outcomes {
        results.extend(outcome.map_err(|_| panic_error)??);
    }
    Ok(results)
}

/// Decodes ordered FLAC segments on demand, one segment at a time.
///
/// Only one segment's decoded PCM is ever resident in memory: segments are
/// bounded in length by the recorder's spool, so this keeps materialization
/// memory bounded regardless of how long the overall recording is.
struct SegmentFeed<'a> {
    root: &'a Path,
    relative_paths: &'a [String],
    next_index: usize,
    current: Vec<i32>,
    cursor: usize,
    channels: usize,
}

impl<'a> SegmentFeed<'a> {
    fn new(root: &'a Path, relative_paths: &'a [String], channels: usize) -> Self {
        Self {
            root,
            relative_paths,
            next_index: 0,
            current: Vec::new(),
            cursor: 0,
            channels,
        }
    }

    fn take_frames(&mut self, want_frames: usize) -> Result<Vec<i32>, MaterializeError> {
        let want_samples = want_frames
            .checked_mul(self.channels)
            .ok_or(MaterializeError::Overflow)?;
        let mut out = Vec::with_capacity(want_samples);
        while out.len() < want_samples {
            if self.cursor >= self.current.len() && !self.advance_segment()? {
                return Err(MaterializeError::Decode);
            }
            let available = self.current.len() - self.cursor;
            let needed = want_samples - out.len();
            let take = available.min(needed);
            out.extend_from_slice(&self.current[self.cursor..self.cursor + take]);
            self.cursor += take;
        }
        Ok(out)
    }

    fn advance_segment(&mut self) -> Result<bool, MaterializeError> {
        if self.next_index >= self.relative_paths.len() {
            return Ok(false);
        }
        let path = self.root.join(&self.relative_paths[self.next_index]);
        self.next_index += 1;
        let file = open_no_follow(&path).map_err(|_| MaterializeError::Io)?;
        let mut reader = claxon::FlacReader::new(file).map_err(|_| MaterializeError::Decode)?;
        let declared = reader.streaminfo().samples;
        let mut samples = Vec::new();
        for sample in reader.samples() {
            samples.push(sample.map_err(|_| MaterializeError::Decode)?);
        }
        if self.channels == 0 || samples.len() % self.channels != 0 {
            return Err(MaterializeError::Decode);
        }
        if let Some(limit) = declared {
            let limit_samples = usize::try_from(limit)
                .ok()
                .and_then(|frames| frames.checked_mul(self.channels))
                .ok_or(MaterializeError::Overflow)?;
            if limit_samples > samples.len() {
                return Err(MaterializeError::Decode);
            }
            // Ignore any trailing padding beyond the encoder-declared true length.
            samples.truncate(limit_samples);
        }
        self.current = samples;
        self.cursor = 0;
        Ok(true)
    }
}

/// Splits `total_frames` into a sequence of FLAC block sizes, each within
/// the valid `[MIN_FLAC_BLOCK, MAX_FLAC_BLOCK]` range, that sum exactly to
/// `total_frames`. Every block is filled with real decoded samples (never
/// padded), so the produced FLAC stream never contains synthesized silence.
fn block_plan(total_frames: usize) -> Result<Vec<usize>, MaterializeError> {
    if total_frames == 0 {
        return Ok(Vec::new());
    }
    if total_frames < MIN_FLAC_BLOCK {
        return Err(MaterializeError::Encode);
    }
    let mut blocks = Vec::new();
    let mut remaining = total_frames;
    while remaining > MAX_FLAC_BLOCK {
        let take = if remaining - TARGET_FLAC_BLOCK >= MIN_FLAC_BLOCK
            || remaining - TARGET_FLAC_BLOCK == 0
        {
            TARGET_FLAC_BLOCK
        } else {
            // Merge the undersized tail into this block instead of leaving a
            // final block below MIN_FLAC_BLOCK.
            remaining - MIN_FLAC_BLOCK
        };
        blocks.push(take);
        remaining -= take;
    }
    blocks.push(remaining);
    Ok(blocks)
}

/// Blocks handed to each encoding worker per batch. A batch is the only PCM
/// held in memory at once: with 4096-frame stereo blocks this is about
/// 256 KiB per worker.
const BLOCKS_PER_WORKER: usize = 8;

/// Encoding is the dominant cost of materialization, and every FLAC frame
/// encodes independently, so frames are spread over the available cores.
fn encode_workers() -> usize {
    std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get)
}

/// Encodes consecutive blocks into fixed-size FLAC frames numbered from
/// `first_frame_number`, in order. Each frame depends only on its own block
/// and number, so the result is byte-identical to encoding them one at a time.
fn encode_frames(
    config: &flacenc::error::Verified<flacenc::config::Encoder>,
    stream_info: &StreamInfo,
    channels: usize,
    blocks: &[Vec<i32>],
    first_frame_number: usize,
    workers: usize,
) -> Result<Vec<flacenc::component::Frame>, MaterializeError> {
    let encode_one = |offset: usize, samples: &Vec<i32>| {
        let block_len = samples
            .len()
            .checked_div(channels)
            .ok_or(MaterializeError::Encode)?;
        let frame_number = first_frame_number
            .checked_add(offset)
            .ok_or(MaterializeError::Overflow)?;
        let mut framebuf = flacenc::source::FrameBuf::with_size(channels, block_len)
            .map_err(|_| MaterializeError::Encode)?;
        framebuf
            .fill_interleaved(samples)
            .map_err(|_| MaterializeError::Encode)?;
        flacenc::encode_fixed_size_frame(config, &framebuf, frame_number, stream_info)
            .map_err(|_| MaterializeError::Encode)
    };
    map_indexed_in_parallel(
        blocks,
        workers,
        MaterializeError::Encode,
        |offset, samples| encode_one(offset, samples),
    )
}

/// Writes the FLAC magic and the (fixed 34-byte) `STREAMINFO` metadata
/// block. `STREAMINFO` is always the sole, last metadata block this
/// materializer emits, so it is always tagged `is_last`. Since its encoded
/// size never depends on field values, this is called twice: once to
/// reserve/placeholder the header before any frame is written, and once
/// more at the end to patch it in place with final statistics.
fn write_flac_header(sink: &mut ByteSink, info: &StreamInfo) -> Result<(), MaterializeError> {
    sink.write_bytes_aligned(&[0x66, 0x4c, 0x61, 0x43]) // "fLaC"
        .map_err(|_| MaterializeError::Encode)?;
    let block_type: u8 = STREAMINFO_BLOCK_TYPE | 0x80; // is_last = true
    sink.write(block_type)
        .map_err(|_| MaterializeError::Encode)?;
    let data_size = u32::try_from(info.count_bits() / 8).map_err(|_| MaterializeError::Encode)?;
    sink.write_lsbs(data_size, 24)
        .map_err(|_| MaterializeError::Encode)?;
    info.write(sink).map_err(|_| MaterializeError::Encode)?;
    Ok(())
}

/// Encodes one role's ordered segments into a canonical FLAC file, writing
/// each encoded frame to disk immediately after encoding it.
///
/// Memory is bounded by exactly one PCM block (via [`SegmentFeed`]) and one
/// encoded frame's bytes at a time -- the whole re-encoded track is never
/// buffered as a `flacenc::component::Stream` (which internally accumulates
/// every `Frame` in a `Vec`). The `STREAMINFO` header is written as a
/// placeholder up front, then patched in place with final block/frame-size
/// bounds, total sample count, and a real PCM MD5 once every frame has
/// already been flushed to disk.
fn encode_role(
    root: &Path,
    relative_paths: &[String],
    format: &RoleFormat,
    total_frames: u64,
    output_path: &Path,
    canonical_name: &'static str,
) -> Result<MaterializedArtifact, MaterializeError> {
    let channels = usize::try_from(format.channels).map_err(|_| MaterializeError::Overflow)?;
    let total = usize::try_from(total_frames).map_err(|_| MaterializeError::Overflow)?;
    let blocks = block_plan(total)?;
    let bytes_per_sample = usize::try_from(format.bits_per_sample)
        .map_err(|_| MaterializeError::Overflow)?
        .div_ceil(8);

    let config = flacenc::config::Encoder::default()
        .into_verified()
        .map_err(|_| MaterializeError::Encode)?;
    let mut stream_info = StreamInfo::new(
        format.sample_rate as usize,
        channels,
        format.bits_per_sample as usize,
    )
    .map_err(|_| MaterializeError::Encode)?;

    let mut file = create_private_file(output_path).map_err(|_| MaterializeError::Io)?;
    let mut header_sink = ByteSink::new();
    write_flac_header(&mut header_sink, &stream_info)?;
    let header_len = header_sink.as_slice().len();
    file.write_all(header_sink.as_slice())
        .map_err(|_| MaterializeError::Io)?;

    let mut feed = SegmentFeed::new(root, relative_paths, channels);
    let mut pcm_md5 = Md5::new();
    let mut frame_number = 0_usize;
    let mut frames_written = 0_u64;
    let mut frame_sink = ByteSink::new();
    let workers = encode_workers();
    for batch_plan in blocks.chunks(workers * BLOCKS_PER_WORKER) {
        let mut batch = Vec::with_capacity(batch_plan.len());
        for &block_len in batch_plan {
            let samples = feed.take_frames(block_len)?;
            for sample in &samples {
                // Matches the FLAC `STREAMINFO.md5sum` convention: the raw,
                // little-endian, interleaved PCM bytes actually encoded, with no
                // padding (every block here is fed at its exact, final length).
                pcm_md5.update(&sample.to_le_bytes()[..bytes_per_sample]);
            }
            batch.push(samples);
        }
        let frames = encode_frames(
            &config,
            &stream_info,
            channels,
            &batch,
            frame_number,
            workers,
        )?;
        for (frame, block_len) in frames.iter().zip(batch_plan) {
            stream_info.update_frame_info(frame);
            frame_sink.clear();
            frame
                .write(&mut frame_sink)
                .map_err(|_| MaterializeError::Encode)?;
            file.write_all(frame_sink.as_slice())
                .map_err(|_| MaterializeError::Io)?;
            frame_number = frame_number
                .checked_add(1)
                .ok_or(MaterializeError::Overflow)?;
            frames_written = frames_written
                .checked_add(*block_len as u64)
                .ok_or(MaterializeError::Overflow)?;
        }
    }

    stream_info.set_total_samples(
        usize::try_from(frames_written).map_err(|_| MaterializeError::Overflow)?,
    );
    let digest: [u8; 16] = pcm_md5.finalize().into();
    stream_info.set_md5_digest(&digest);

    let mut final_header_sink = ByteSink::new();
    write_flac_header(&mut final_header_sink, &stream_info)?;
    // `STREAMINFO` is a fixed-size metadata block: this must never change.
    if final_header_sink.as_slice().len() != header_len {
        return Err(MaterializeError::Encode);
    }
    file.flush().map_err(|_| MaterializeError::Io)?;
    file.seek(SeekFrom::Start(0))
        .map_err(|_| MaterializeError::Io)?;
    file.write_all(final_header_sink.as_slice())
        .map_err(|_| MaterializeError::Io)?;
    file.flush().map_err(|_| MaterializeError::Io)?;
    drop(file);
    sync_file(output_path)?;

    // Hash/size reopen verification: never trust the in-memory encode state.
    let mut reopened = File::open(output_path).map_err(|_| MaterializeError::Io)?;
    let sha256 = hash_reader(&mut reopened)?;
    let disk_bytes = reopened.metadata().map_err(|_| MaterializeError::Io)?.len();

    Ok(MaterializedArtifact {
        relative_path: canonical_name,
        bytes: disk_bytes,
        sha256,
        frames: frames_written,
        sample_rate: format.sample_rate,
        channels: format.channels,
    })
}

fn duration_ms_from_frames(frames: u64, sample_rate: u32) -> Result<u64, MaterializeError> {
    if sample_rate == 0 {
        return Err(MaterializeError::InconsistentFormat);
    }
    let scaled = u128::from(frames)
        .checked_mul(1000)
        .ok_or(MaterializeError::Overflow)?;
    let rounded = scaled
        .checked_add(u128::from(sample_rate) / 2)
        .ok_or(MaterializeError::Overflow)?;
    let ms = rounded / u128::from(sample_rate);
    u64::try_from(ms).map_err(|_| MaterializeError::Overflow)
}

#[derive(Serialize, Deserialize)]
struct CanonicalManifestV1 {
    schema_version: u32,
    conversation_id: ConversationId,
    duration_ms: u64,
    microphone: CanonicalArtifactV1,
    system: CanonicalArtifactV1,
}

#[derive(Serialize, Deserialize)]
struct CanonicalArtifactV1 {
    relative_path: String,
    bytes: u64,
    sha256: String,
    frames: u64,
    sample_rate: u32,
    channels: u32,
}

impl From<&MaterializedArtifact> for CanonicalArtifactV1 {
    fn from(artifact: &MaterializedArtifact) -> Self {
        Self {
            relative_path: artifact.relative_path.to_string(),
            bytes: artifact.bytes,
            sha256: to_hex(&artifact.sha256),
            frames: artifact.frames,
            sample_rate: artifact.sample_rate,
            channels: artifact.channels,
        }
    }
}

fn write_canonical_manifest(
    candidate_dir: &Path,
    conversation_id: ConversationId,
    microphone: &MaterializedArtifact,
    system: &MaterializedArtifact,
    duration_ms: u64,
) -> Result<(), MaterializeError> {
    let manifest = CanonicalManifestV1 {
        schema_version: 1,
        conversation_id,
        duration_ms,
        microphone: microphone.into(),
        system: system.into(),
    };
    let bytes = serde_json::to_vec_pretty(&manifest).map_err(|_| MaterializeError::Encode)?;
    let path = candidate_dir.join(MANIFEST_FILE_NAME);
    create_private_file(&path)
        .and_then(|mut file| file.write_all(&bytes))
        .map_err(|_| MaterializeError::Io)?;
    sync_file(&path)
}

fn reuse_existing(
    final_dir: &Path,
    conversation_id: ConversationId,
) -> Result<MaterializedDualTrack, MaterializeError> {
    let manifest_path = final_dir.join(MANIFEST_FILE_NAME);
    let bytes = fs::read(manifest_path).map_err(|_| MaterializeError::OutputCollision)?;
    let manifest: CanonicalManifestV1 =
        serde_json::from_slice(&bytes).map_err(|_| MaterializeError::OutputCollision)?;
    if manifest.schema_version != 1 || manifest.conversation_id != conversation_id {
        return Err(MaterializeError::OutputCollision);
    }
    if manifest.duration_ms == 0 {
        return Err(MaterializeError::OutputCollision);
    }
    let microphone = reopen_verified_artifact(final_dir, &manifest.microphone, "microphone.flac")?;
    let system = reopen_verified_artifact(final_dir, &manifest.system, "system.flac")?;
    Ok(MaterializedDualTrack {
        conversation_id,
        root: final_dir.to_path_buf(),
        microphone,
        system,
        duration_ms: manifest.duration_ms,
    })
}

fn reopen_verified_artifact(
    final_dir: &Path,
    entry: &CanonicalArtifactV1,
    expected_name: &'static str,
) -> Result<MaterializedArtifact, MaterializeError> {
    if entry.relative_path != expected_name || entry.channels == 0 || entry.sample_rate == 0 {
        return Err(MaterializeError::OutputCollision);
    }
    let path = final_dir.join(expected_name);
    let meta = verify_regular_file(&path).map_err(|_| MaterializeError::OutputCollision)?;
    if meta.len != entry.bytes {
        return Err(MaterializeError::OutputCollision);
    }
    let mut file = open_no_follow(&path).map_err(|_| MaterializeError::OutputCollision)?;
    let sha256 = hash_reader(&mut file).map_err(|_| MaterializeError::OutputCollision)?;
    let expected_sha256 = from_hex(&entry.sha256).ok_or(MaterializeError::OutputCollision)?;
    if sha256 != expected_sha256 {
        return Err(MaterializeError::OutputCollision);
    }
    Ok(MaterializedArtifact {
        relative_path: expected_name,
        bytes: meta.len,
        sha256,
        frames: entry.frames,
        sample_rate: entry.sample_rate,
        channels: entry.channels,
    })
}

static CANDIDATE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

fn create_candidate_dir(
    output_parent: &Path,
    conversation_id: ConversationId,
) -> Result<PathBuf, MaterializeError> {
    let unique = format!(
        ".materialize-{}-{}-{}-{}.tmp",
        conversation_id,
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        CANDIDATE_SEQUENCE.fetch_add(1, Ordering::Relaxed),
    );
    let candidate = output_parent.join(unique);
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    builder
        .create(&candidate)
        .map_err(|_| MaterializeError::Io)?;
    Ok(candidate)
}

/// Canonical sources are read back by the upload client, which refuses any
/// file that is group- or world-reachable. Creating them private closes the
/// window in which a materialized recording is readable by another account.
fn create_private_file(path: &Path) -> std::io::Result<File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options.open(path)
}

#[cfg(not(windows))]
fn sync_file(path: &Path) -> Result<(), MaterializeError> {
    fs::OpenOptions::new()
        .read(true)
        .open(path)
        .and_then(|file| file.sync_all())
        .map_err(|_| MaterializeError::Io)
}

#[cfg(windows)]
fn sync_file(path: &Path) -> Result<(), MaterializeError> {
    fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .and_then(|file| file.sync_all())
        .map_err(|_| MaterializeError::Io)
}

#[cfg(not(windows))]
fn sync_dir(path: &Path) -> Result<(), MaterializeError> {
    File::open(path)
        .and_then(|file| file.sync_all())
        .map_err(|_| MaterializeError::Io)
}

#[cfg(windows)]
fn sync_dir(path: &Path) -> Result<(), MaterializeError> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
        .and_then(|file| file.sync_all())
        .map_err(|_| MaterializeError::Io)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reparse_point_attribute_classification() {
        const FILE_ATTRIBUTE_ARCHIVE: u32 = 0x20;
        const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
        assert!(!is_reparse_point_attribute(0));
        assert!(!is_reparse_point_attribute(FILE_ATTRIBUTE_ARCHIVE));
        assert!(!is_reparse_point_attribute(FILE_ATTRIBUTE_DIRECTORY));
        assert!(is_reparse_point_attribute(FILE_ATTRIBUTE_REPARSE_POINT));
        assert!(is_reparse_point_attribute(
            FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY
        ));
    }

    #[test]
    fn single_link_count_is_not_flagged_as_hardlinked() {
        assert!(!exceeds_single_link(1));
    }

    #[test]
    fn link_counts_other_than_one_are_flagged_as_hardlinked() {
        for count in [0, 2, 3, 255] {
            assert!(exceeds_single_link(count), "count={count}");
        }
    }

    #[test]
    fn block_plan_partitions_sum_exactly_and_stay_in_range() {
        for total in [64, 100, 4096, 4097, 32767, 32768, 32831, 100_000, 1_000_003] {
            let blocks = block_plan(total).unwrap();
            assert_eq!(blocks.iter().sum::<usize>(), total);
            for block in blocks {
                assert!((MIN_FLAC_BLOCK..=MAX_FLAC_BLOCK).contains(&block));
            }
        }
    }

    #[test]
    fn block_plan_of_zero_is_empty() {
        assert_eq!(block_plan(0), Ok(Vec::new()));
    }

    #[test]
    fn block_plan_rejects_totals_below_the_minimum_block() {
        for total in [1, 32, 63] {
            assert_eq!(block_plan(total), Err(MaterializeError::Encode));
        }
    }

    #[test]
    fn duration_rounds_to_nearest_millisecond() {
        assert_eq!(duration_ms_from_frames(48_000, 48_000).unwrap(), 1000);
        assert_eq!(duration_ms_from_frames(24_000, 48_000).unwrap(), 500);
        // 24001/48000 s = 500.02ms rounds down to 500.
        assert_eq!(duration_ms_from_frames(24_001, 48_000).unwrap(), 500);
        // 24025/48000 s = 500.52ms rounds up to 501.
        assert_eq!(duration_ms_from_frames(24_025, 48_000).unwrap(), 501);
    }

    #[test]
    fn duration_rejects_overflow() {
        assert_eq!(
            duration_ms_from_frames(u64::MAX, 1),
            Err(MaterializeError::Overflow)
        );
    }

    #[test]
    fn duration_rejects_zero_sample_rate() {
        assert_eq!(
            duration_ms_from_frames(1000, 0),
            Err(MaterializeError::InconsistentFormat)
        );
    }

    #[test]
    fn segment_name_parsing_is_canonical() {
        assert_eq!(
            parse_segment_name("microphone_0.flac"),
            Some((TrackRole::Microphone, 0))
        );
        assert_eq!(
            parse_segment_name("system_12.flac"),
            Some((TrackRole::System, 12))
        );
        assert_eq!(parse_segment_name("microphone_00.flac"), None);
        assert_eq!(parse_segment_name("microphone_-1.flac"), None);
        assert_eq!(parse_segment_name("../microphone_0.flac"), None);
        assert_eq!(parse_segment_name("microphone_0.wav"), None);
        assert_eq!(parse_segment_name("notes.txt"), None);
    }

    #[test]
    fn hex_round_trips() {
        let bytes = Sha256::digest(b"materialize").into();
        assert_eq!(from_hex(&to_hex(&bytes)), Some(bytes));
        assert_eq!(from_hex("not-hex"), None);
        assert_eq!(from_hex("00"), None);
    }

    fn frame_bytes(frame: &flacenc::component::Frame) -> Vec<u8> {
        let mut sink = ByteSink::new();
        frame.write(&mut sink).unwrap();
        sink.as_slice().to_vec()
    }

    #[test]
    fn parallel_frame_encoding_matches_one_frame_at_a_time_encoding() {
        let channels = 2;
        let config = flacenc::config::Encoder::default().into_verified().unwrap();
        let stream_info = StreamInfo::new(48_000, channels, 16).unwrap();
        let blocks: Vec<Vec<i32>> = [4096, 4096, 64, 4096, 1000, 4096, 4096, 333, 4096, 4096]
            .iter()
            .enumerate()
            .map(|(block, &frames)| {
                (0..frames * channels)
                    .map(|i| ((i as i32 * 31 + block as i32 * 977) % 4_000) - 2_000)
                    .collect()
            })
            .collect();
        let expected: Vec<Vec<u8>> = blocks
            .iter()
            .enumerate()
            .map(|(offset, samples)| {
                let mut framebuf =
                    flacenc::source::FrameBuf::with_size(channels, samples.len() / channels)
                        .unwrap();
                framebuf.fill_interleaved(samples).unwrap();
                let frame =
                    flacenc::encode_fixed_size_frame(&config, &framebuf, 7 + offset, &stream_info)
                        .unwrap();
                frame_bytes(&frame)
            })
            .collect();
        for workers in [1, 3, 16] {
            let frames =
                encode_frames(&config, &stream_info, channels, &blocks, 7, workers).unwrap();
            let actual: Vec<Vec<u8>> = frames.iter().map(frame_bytes).collect();
            assert_eq!(actual, expected, "workers={workers}");
        }
    }

    #[test]
    fn a_parallel_check_reports_the_earliest_error_even_when_a_later_worker_panics() {
        let items: Vec<usize> = (0..encode_workers() * 2 + 2).collect();
        let last = items.len() - 1;
        let outcome = map_ordered_in_parallel(&items, |&item| {
            if item == 0 {
                // Let the later worker reach its panic before this error returns.
                std::thread::sleep(std::time::Duration::from_millis(50));
                Err(MaterializeError::SourceMutated)
            } else if item == last {
                panic!("injected worker panic");
            } else {
                Ok(item)
            }
        });
        assert_eq!(outcome, Err(MaterializeError::SourceMutated));
    }

    #[test]
    fn a_panicking_parallel_check_is_reported_as_an_error() {
        let items: Vec<usize> = (0..encode_workers() * 2 + 2).collect();
        let last = items.len() - 1;
        let outcome = map_ordered_in_parallel(&items, |&item| {
            if item == last {
                panic!("injected worker panic");
            }
            Ok(item)
        });
        assert!(outcome.is_err());
    }
}

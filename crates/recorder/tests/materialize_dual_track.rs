//! Black-box tests for canonical dual-track FLAC materialization.

use std::{fs, path::Path};

use flacenc::{component::BitRepr, error::Verify};
use sha2::{Digest, Sha256};
use voxi_domain::{ArtifactV1, ConversationId, ManifestV1, TimestampNs, TrackRole};
use voxi_recorder::{
    materialize_dual_track, MaterializeError, MaterializedDualTrack, SealedConversation,
};
use voxi_storage::{CanonicalPcmBuffer, SegmentBoundary, SpoolStore};

// ---------------------------------------------------------------------------
// Fixture helpers
// ---------------------------------------------------------------------------

fn boundary() -> SegmentBoundary {
    SegmentBoundary {
        start: TimestampNs(0),
        end: TimestampNs(0),
    }
}

/// Builds a sealed dual-track conversation through the real recorder spool
/// (`voxi_storage::SpoolStore`), one rotated segment per PCM chunk supplied.
fn seal_via_spool(
    root: &Path,
    microphone_segments: &[Vec<i16>],
    system_segments: &[Vec<i16>],
) -> SealedConversation {
    let conversation_id = ConversationId::new();
    let mut spool = SpoolStore::begin(root, conversation_id, 0).unwrap();
    for segment in microphone_segments {
        spool
            .append_pcm(
                TrackRole::Microphone,
                CanonicalPcmBuffer::mono_48khz(segment.clone()),
            )
            .unwrap();
        spool.rotate(TrackRole::Microphone, boundary()).unwrap();
    }
    for segment in system_segments {
        spool
            .append_pcm(
                TrackRole::System,
                CanonicalPcmBuffer {
                    samples: segment.clone(),
                    sample_rate_hz: 48_000,
                    channels: 2,
                },
            )
            .unwrap();
        spool.rotate(TrackRole::System, boundary()).unwrap();
    }
    let raw = spool.stop_and_seal().unwrap();
    SealedConversation {
        conversation_id: raw.manifest.conversation_id,
        root: raw.root,
        manifest: raw.manifest,
    }
}

fn ramp(start: i16, count: usize) -> Vec<i16> {
    (0..count)
        .map(|offset| start.wrapping_add(offset as i16))
        .collect()
}

/// Encodes raw PCM directly with the pinned FLAC encoder, bypassing the
/// recorder spool. Used only to hand-craft adversarial fixtures (mismatched
/// formats, zero-frame tracks) that the spool's own format guards forbid.
fn encode_flac_bytes(samples: &[i16], sample_rate: u32, channels: u8) -> Vec<u8> {
    let channels_usize = channels as usize;
    let frames = samples.len() / channels_usize;
    let block_size = frames.clamp(64, 32_767);
    let mut encoder = flacenc::config::Encoder::default();
    encoder.block_size = block_size;
    let config = encoder.into_verified().unwrap();
    let signal: Vec<i32> = samples.iter().copied().map(i32::from).collect();
    let source =
        flacenc::source::MemSource::from_samples(&signal, channels_usize, 16, sample_rate as usize);
    let stream = flacenc::encode_with_fixed_block_size(&config, source, block_size).unwrap();
    let mut sink = flacenc::bitsink::ByteSink::new();
    stream.write(&mut sink).unwrap();
    sink.as_slice().to_vec()
}

fn write_custom_segment(
    conversation_dir: &Path,
    filename: &str,
    samples: &[i16],
    sample_rate: u32,
    channels: u8,
) -> ArtifactV1 {
    let bytes = encode_flac_bytes(samples, sample_rate, channels);
    fs::write(conversation_dir.join(filename), &bytes).unwrap();
    let mut digest = Sha256::new();
    digest.update(&bytes);
    ArtifactV1 {
        relative_path: filename.to_string(),
        mime_type: "audio/flac".to_string(),
        bytes: bytes.len() as u64,
        sha256: format!("{:x}", digest.finalize()),
    }
}

/// Builds a sealed conversation by hand-crafting each segment file and its
/// manifest artifact directly, for adversarial fixtures that the recorder
/// spool's own format/rotation guards cannot express.
struct CustomSegment {
    role: TrackRole,
    index: u64,
    samples: Vec<i16>,
    sample_rate: u32,
    channels: u8,
}

fn seal_via_custom_segments(root: &Path, segments: &[CustomSegment]) -> SealedConversation {
    let conversation_id = ConversationId::new();
    let conversation_dir = root.join(conversation_id.to_string());
    fs::create_dir_all(&conversation_dir).unwrap();
    let mut artifacts = Vec::new();
    for segment in segments {
        let role_name = match segment.role {
            TrackRole::Microphone => "microphone",
            TrackRole::System => "system",
        };
        let filename = format!("{role_name}_{}.flac", segment.index);
        artifacts.push(write_custom_segment(
            &conversation_dir,
            &filename,
            &segment.samples,
            segment.sample_rate,
            segment.channels,
        ));
    }
    SealedConversation {
        conversation_id,
        root: conversation_dir,
        manifest: ManifestV1::new(conversation_id, artifacts),
    }
}

fn decode_flac(path: &Path) -> Vec<i32> {
    let mut reader = claxon::FlacReader::open(path).unwrap();
    reader.samples().map(|sample| sample.unwrap()).collect()
}

/// `MaterializedDualTrack` intentionally has no `Debug` impl (privacy-safe,
/// verbatim interface), so negative-case assertions compare only the error.
fn assert_materialize_err(
    result: Result<MaterializedDualTrack, MaterializeError>,
    expected: MaterializeError,
) {
    match result {
        Err(error) => assert_eq!(error, expected),
        Ok(_) => panic!("expected materialization to fail with {expected:?}"),
    }
}

// ---------------------------------------------------------------------------
// Positive cases
// ---------------------------------------------------------------------------

#[test]
fn materialize_concatenates_segments_in_order_with_canonical_names_and_reopen_verification() {
    let spool_root = tempfile::tempdir().unwrap();
    let output_root = tempfile::tempdir().unwrap();

    let microphone_segments = vec![ramp(0, 100), ramp(100, 100), ramp(200, 100)];
    // The system track is intentionally longer than the microphone track so
    // the duration-from-longer-track rule is exercised.
    let system_segments = [ramp(-300, 200), ramp(-100, 200)];
    let system_stereo: Vec<Vec<i16>> = system_segments
        .iter()
        .map(|segment| segment.iter().flat_map(|&s| [s, -s]).collect())
        .collect();

    let sealed = seal_via_spool(spool_root.path(), &microphone_segments, &system_stereo);
    let result = materialize_dual_track(&sealed, output_root.path()).unwrap();

    assert_eq!(result.conversation_id, sealed.conversation_id);
    assert_eq!(
        result.root,
        output_root.path().join(sealed.conversation_id.to_string())
    );
    assert_eq!(result.microphone.relative_path, "microphone.flac");
    assert_eq!(result.system.relative_path, "system.flac");
    assert_eq!(result.microphone.sample_rate, 48_000);
    assert_eq!(result.system.sample_rate, 48_000);
    assert_eq!(result.microphone.channels, 1);
    assert_eq!(result.system.channels, 2);

    let expected_microphone: Vec<i32> = microphone_segments
        .iter()
        .flatten()
        .map(|&sample| i32::from(sample))
        .collect();
    let expected_system: Vec<i32> = system_stereo
        .iter()
        .flatten()
        .map(|&sample| i32::from(sample))
        .collect();

    assert_eq!(result.microphone.frames, expected_microphone.len() as u64);
    assert_eq!(result.system.frames, (expected_system.len() / 2) as u64);

    let microphone_path = result.root.join("microphone.flac");
    let system_path = result.root.join("system.flac");
    assert_eq!(decode_flac(&microphone_path), expected_microphone);
    assert_eq!(decode_flac(&system_path), expected_system);

    // Hash/size reopen verification: the returned artifact must describe
    // exactly what is on disk right now, not just what was buffered in memory.
    for (artifact, path) in [
        (&result.microphone, &microphone_path),
        (&result.system, &system_path),
    ] {
        let bytes = fs::read(path).unwrap();
        assert_eq!(artifact.bytes, bytes.len() as u64);
        let mut digest = Sha256::new();
        digest.update(&bytes);
        let expected: [u8; 32] = digest.finalize().into();
        assert_eq!(artifact.sha256, expected);
    }

    // Duration must come from the longer (system) track's verified frames.
    let expected_duration_ms = (result.system.frames * 1000 + 24_000) / 48_000;
    assert_eq!(result.duration_ms, expected_duration_ms);
    assert!(result.duration_ms > 0);

    // Canonical manifest is present alongside the two FLAC files.
    assert!(result.root.join("manifest.json").is_file());
}

/// Regression test for streaming, in-place `STREAMINFO` finalization
/// (Important finding 1, fix round 1): a track spanning several encoder
/// blocks must decode back exactly, and the finalized header must carry
/// real per-block statistics, the exact total sample count, and a real
/// (non-zero) PCM MD5 -- none of which the previous, fully-buffered
/// `flacenc::component::Stream::add_frame` path ever populated, since that
/// API explicitly does not update MD5 or the total sample count.
#[test]
fn materialize_streams_multi_block_track_with_real_streaminfo() {
    let spool_root = tempfile::tempdir().unwrap();
    let output_root = tempfile::tempdir().unwrap();

    // 3 segments totalling ~4.5 FLAC blocks (block target is 4096 frames),
    // forcing multiple distinct block sizes so `min_block_size` <
    // `max_block_size` only if the encoder actually wrote more than one
    // frame -- a fully-buffered-then-written-once implementation would
    // still pass this, but a broken finalize (e.g. no seek-back patch)
    // would leave the header's block/frame-size bounds at their sentinel
    // defaults (`u16::MAX`/`u32::MAX` min, `0` max).
    let microphone_segments = vec![ramp(0, 5_000), ramp(1_000, 5_000), ramp(2_000, 8_500)];
    let system_segments = [
        ramp(-5_000, 5_000),
        ramp(-4_000, 5_000),
        ramp(-3_000, 8_500),
    ];
    let system_stereo: Vec<Vec<i16>> = system_segments
        .iter()
        .map(|segment| segment.iter().flat_map(|&s| [s, -s]).collect())
        .collect();

    let sealed = seal_via_spool(spool_root.path(), &microphone_segments, &system_stereo);
    let result = materialize_dual_track(&sealed, output_root.path()).unwrap();

    let expected_microphone: Vec<i32> = microphone_segments
        .iter()
        .flatten()
        .map(|&sample| i32::from(sample))
        .collect();
    let expected_frames = expected_microphone.len() as u64;
    assert!(
        expected_frames > 4_096,
        "fixture must span multiple encoder blocks"
    );
    assert_eq!(result.microphone.frames, expected_frames);

    let microphone_path = result.root.join("microphone.flac");
    assert_eq!(decode_flac(&microphone_path), expected_microphone);

    let reader = claxon::FlacReader::open(&microphone_path).unwrap();
    let info = reader.streaminfo();
    assert_eq!(
        info.samples,
        Some(expected_frames),
        "total_samples must be finalized to the real frame count, not left at 0"
    );
    assert_ne!(
        info.md5sum, [0u8; 16],
        "STREAMINFO md5sum must be a real PCM digest, not the zero/disabled sentinel"
    );
    assert!(
        info.min_block_size > 0 && info.min_block_size <= info.max_block_size,
        "block-size bounds must be finalized from real per-frame statistics"
    );
    assert!(
        info.min_frame_size.unwrap_or(0) > 0
            && info.min_frame_size.unwrap() <= info.max_frame_size.unwrap(),
        "frame-size bounds must be finalized from real per-frame statistics"
    );
}

#[test]
fn materialize_is_idempotent_across_repeated_calls() {
    let spool_root = tempfile::tempdir().unwrap();
    let output_root = tempfile::tempdir().unwrap();
    let sealed = seal_via_spool(spool_root.path(), &[ramp(0, 200)], &[ramp(0, 400)]);

    let first = materialize_dual_track(&sealed, output_root.path()).unwrap();
    let manifest_path = first.root.join("manifest.json");
    let first_mtime = fs::metadata(&manifest_path).unwrap().modified().unwrap();

    let second = materialize_dual_track(&sealed, output_root.path()).unwrap();
    let second_mtime = fs::metadata(&manifest_path).unwrap().modified().unwrap();

    assert_eq!(first.conversation_id, second.conversation_id);
    assert_eq!(first.root, second.root);
    assert_eq!(first.duration_ms, second.duration_ms);
    assert_eq!(first.microphone.bytes, second.microphone.bytes);
    assert_eq!(first.microphone.sha256, second.microphone.sha256);
    assert_eq!(first.microphone.frames, second.microphone.frames);
    assert_eq!(first.system.bytes, second.system.bytes);
    assert_eq!(first.system.sha256, second.system.sha256);
    assert_eq!(first.system.frames, second.system.frames);
    // The candidate/publish pipeline must not run again: the manifest file
    // on disk is untouched by the second call.
    assert_eq!(first_mtime, second_mtime);
}

// ---------------------------------------------------------------------------
// Negative cases
// ---------------------------------------------------------------------------

#[test]
fn materialize_rejects_missing_role() {
    let root = tempfile::tempdir().unwrap();
    let output_root = tempfile::tempdir().unwrap();
    let sealed = seal_via_custom_segments(
        root.path(),
        &[CustomSegment {
            role: TrackRole::Microphone,
            index: 0,
            samples: ramp(0, 200),
            sample_rate: 48_000,
            channels: 1,
        }],
    );

    assert_materialize_err(
        materialize_dual_track(&sealed, output_root.path()),
        MaterializeError::MissingTrack,
    );
}

#[test]
fn materialize_rejects_duplicate_segment_index() {
    let root = tempfile::tempdir().unwrap();
    let output_root = tempfile::tempdir().unwrap();
    let mut sealed = seal_via_custom_segments(
        root.path(),
        &[
            CustomSegment {
                role: TrackRole::Microphone,
                index: 0,
                samples: ramp(0, 200),
                sample_rate: 48_000,
                channels: 1,
            },
            CustomSegment {
                role: TrackRole::System,
                index: 0,
                samples: ramp(0, 400),
                sample_rate: 48_000,
                channels: 2,
            },
        ],
    );
    let duplicate = sealed.manifest.artifacts[0].clone();
    sealed.manifest.artifacts.push(duplicate);

    assert_materialize_err(
        materialize_dual_track(&sealed, output_root.path()),
        MaterializeError::DuplicateArtifact,
    );
}

#[test]
fn materialize_rejects_foreign_artifact() {
    let root = tempfile::tempdir().unwrap();
    let output_root = tempfile::tempdir().unwrap();
    let mut sealed = seal_via_custom_segments(
        root.path(),
        &[
            CustomSegment {
                role: TrackRole::Microphone,
                index: 0,
                samples: ramp(0, 200),
                sample_rate: 48_000,
                channels: 1,
            },
            CustomSegment {
                role: TrackRole::System,
                index: 0,
                samples: ramp(0, 400),
                sample_rate: 48_000,
                channels: 2,
            },
        ],
    );
    fs::write(sealed.root.join("notes.txt"), b"not audio").unwrap();
    sealed.manifest.artifacts.push(ArtifactV1 {
        relative_path: "notes.txt".to_string(),
        mime_type: "text/plain".to_string(),
        bytes: 9,
        sha256: "0".repeat(64),
    });

    assert_materialize_err(
        materialize_dual_track(&sealed, output_root.path()),
        MaterializeError::ForeignArtifact,
    );
}

#[test]
fn materialize_rejects_manifest_gap() {
    let root = tempfile::tempdir().unwrap();
    let output_root = tempfile::tempdir().unwrap();
    let sealed = seal_via_custom_segments(
        root.path(),
        &[
            CustomSegment {
                role: TrackRole::Microphone,
                index: 0,
                samples: ramp(0, 200),
                sample_rate: 48_000,
                channels: 1,
            },
            // index 1 is intentionally missing.
            CustomSegment {
                role: TrackRole::Microphone,
                index: 2,
                samples: ramp(0, 200),
                sample_rate: 48_000,
                channels: 1,
            },
            CustomSegment {
                role: TrackRole::System,
                index: 0,
                samples: ramp(0, 400),
                sample_rate: 48_000,
                channels: 2,
            },
        ],
    );

    assert_materialize_err(
        materialize_dual_track(&sealed, output_root.path()),
        MaterializeError::ManifestGap,
    );
}

#[test]
fn materialize_rejects_inconsistent_sample_rate_across_segments() {
    let root = tempfile::tempdir().unwrap();
    let output_root = tempfile::tempdir().unwrap();
    let sealed = seal_via_custom_segments(
        root.path(),
        &[
            CustomSegment {
                role: TrackRole::Microphone,
                index: 0,
                samples: ramp(0, 200),
                sample_rate: 48_000,
                channels: 1,
            },
            CustomSegment {
                role: TrackRole::Microphone,
                index: 1,
                samples: ramp(0, 200),
                sample_rate: 44_100,
                channels: 1,
            },
            CustomSegment {
                role: TrackRole::System,
                index: 0,
                samples: ramp(0, 400),
                sample_rate: 48_000,
                channels: 2,
            },
        ],
    );

    assert_materialize_err(
        materialize_dual_track(&sealed, output_root.path()),
        MaterializeError::InconsistentFormat,
    );
}

#[test]
fn materialize_rejects_zero_frame_segment_as_undecodable() {
    // A FLAC stream with zero encoded frames can never carry valid
    // STREAMINFO block-size bounds (the spec requires min <= max, but an
    // empty stream leaves both at their unset sentinel values), so a
    // zero-frame segment can never be a well-formed FLAC file on disk. It is
    // therefore correctly rejected at decode/probe time, not at the later
    // duration check.
    let root = tempfile::tempdir().unwrap();
    let output_root = tempfile::tempdir().unwrap();
    let sealed = seal_via_custom_segments(
        root.path(),
        &[
            CustomSegment {
                role: TrackRole::Microphone,
                index: 0,
                samples: Vec::new(),
                sample_rate: 48_000,
                channels: 1,
            },
            CustomSegment {
                role: TrackRole::System,
                index: 0,
                samples: ramp(0, 400),
                sample_rate: 48_000,
                channels: 2,
            },
        ],
    );

    assert_materialize_err(
        materialize_dual_track(&sealed, output_root.path()),
        MaterializeError::Decode,
    );
}

#[cfg(unix)]
#[test]
fn materialize_rejects_symlinked_segment() {
    let root = tempfile::tempdir().unwrap();
    let output_root = tempfile::tempdir().unwrap();
    let sealed = seal_via_spool(root.path(), &[ramp(0, 200)], &[ramp(0, 400)]);

    let segment_path = sealed.root.join("microphone_0.flac");
    let real_path = sealed.root.join("microphone_0.flac.real");
    fs::rename(&segment_path, &real_path).unwrap();
    std::os::unix::fs::symlink(&real_path, &segment_path).unwrap();

    assert_materialize_err(
        materialize_dual_track(&sealed, output_root.path()),
        MaterializeError::SymlinkRejected,
    );
}

#[cfg(unix)]
#[test]
fn materialize_rejects_fifo_segment() {
    let root = tempfile::tempdir().unwrap();
    let output_root = tempfile::tempdir().unwrap();
    let sealed = seal_via_spool(root.path(), &[ramp(0, 200)], &[ramp(0, 400)]);

    let segment_path = sealed.root.join("microphone_0.flac");
    fs::remove_file(&segment_path).unwrap();
    let c_path = std::ffi::CString::new(segment_path.to_str().unwrap()).unwrap();
    let rc = unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) };
    assert_eq!(rc, 0, "mkfifo failed: {}", std::io::Error::last_os_error());

    assert_materialize_err(
        materialize_dual_track(&sealed, output_root.path()),
        MaterializeError::NotRegularFile,
    );
}

#[cfg(unix)]
#[test]
fn materialize_rejects_hardlinked_segment() {
    let root = tempfile::tempdir().unwrap();
    let output_root = tempfile::tempdir().unwrap();
    let sealed = seal_via_spool(root.path(), &[ramp(0, 200)], &[ramp(0, 400)]);

    let segment_path = sealed.root.join("microphone_0.flac");
    let extra_link = sealed.root.join("microphone_0.flac.extra-link");
    fs::hard_link(segment_path, extra_link).unwrap();

    assert_materialize_err(
        materialize_dual_track(&sealed, output_root.path()),
        MaterializeError::HardlinkRejected,
    );
}

#[test]
fn materialize_rejects_segment_mutated_after_sealing() {
    let root = tempfile::tempdir().unwrap();
    let output_root = tempfile::tempdir().unwrap();
    let sealed = seal_via_spool(root.path(), &[ramp(0, 200)], &[ramp(0, 400)]);

    let segment_path = sealed.root.join("microphone_0.flac");
    let tampered = encode_flac_bytes(&ramp(1, 200), 48_000, 1);
    fs::write(segment_path, tampered).unwrap();

    assert_materialize_err(
        materialize_dual_track(&sealed, output_root.path()),
        MaterializeError::SourceMutated,
    );
}

#[test]
fn materialize_rejects_output_collision_with_an_incompatible_existing_directory() {
    let root = tempfile::tempdir().unwrap();
    let output_root = tempfile::tempdir().unwrap();
    let sealed = seal_via_spool(root.path(), &[ramp(0, 200)], &[ramp(0, 400)]);

    let final_dir = output_root.path().join(sealed.conversation_id.to_string());
    fs::create_dir_all(&final_dir).unwrap();
    fs::write(final_dir.join("unrelated.txt"), b"not a materialization").unwrap();

    assert_materialize_err(
        materialize_dual_track(&sealed, output_root.path()),
        MaterializeError::OutputCollision,
    );
}

#[test]
fn materialize_rejects_output_parent_aliasing_source_root() {
    let root = tempfile::tempdir().unwrap();
    let sealed = seal_via_spool(root.path(), &[ramp(0, 200)], &[ramp(0, 400)]);

    assert_materialize_err(
        materialize_dual_track(&sealed, &sealed.root),
        MaterializeError::OutputAliasesSource,
    );
    assert_materialize_err(
        materialize_dual_track(&sealed, root.path()),
        MaterializeError::OutputAliasesSource,
    );
}

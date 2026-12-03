use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};
use voxi_domain::{ArtifactV1, ConversationId, ManifestV1};

use crate::StorageError;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SealedConversation {
    pub root: PathBuf,
    pub manifest: ManifestV1,
}

pub(crate) fn seal(
    root: PathBuf,
    conversation_id: ConversationId,
    files: Vec<String>,
) -> Result<SealedConversation, StorageError> {
    // Verifying a segment is independent of every other segment, and sealing
    // a long recording verifies hundreds of them, so they are spread over the
    // available cores. Results keep the input order, and so does the first
    // error reported.
    let artifacts =
        map_ordered_in_parallel(&files, |relative_path| verify_segment(&root, relative_path))?;
    Ok(SealedConversation {
        root,
        manifest: ManifestV1::new(conversation_id, artifacts),
    })
}

fn verify_segment(root: &Path, relative_path: &str) -> Result<ArtifactV1, StorageError> {
    let path = root.join(relative_path);
    // Fully consume a standards-compliant FLAC decoder; magic alone is not trusted.
    let mut decoder = claxon::FlacReader::new(File::open(&path)?)
        .map_err(|_| StorageError::InvalidSegment(relative_path.to_string()))?;
    for sample in decoder.samples() {
        sample.map_err(|_| StorageError::InvalidSegment(relative_path.to_string()))?;
    }
    let mut file = File::open(&path)?;
    let mut digest = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    let mut bytes = 0_u64;
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
        bytes += count as u64;
    }
    Ok(ArtifactV1 {
        relative_path: relative_path.to_string(),
        mime_type: "audio/flac".into(),
        bytes,
        sha256: format!("{:x}", digest.finalize()),
    })
}

/// Applies `check` to every item on the available cores and returns the
/// results in input order. Every worker is joined before anything is
/// reported, so a later worker's panic can never escape; a panic becomes an
/// error, and the earliest failing item's error wins.
fn map_ordered_in_parallel<I: Sync, T: Send>(
    items: &[I],
    check: impl Fn(&I) -> Result<T, StorageError> + Sync,
) -> Result<Vec<T>, StorageError> {
    let workers = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
    let per_worker = items.len().div_ceil(workers).max(1);
    let outcomes: Vec<_> = std::thread::scope(|scope| {
        let check = &check;
        let handles: Vec<_> = items
            .chunks(per_worker)
            .map(|chunk| {
                scope.spawn(move || chunk.iter().map(check).collect::<Result<Vec<_>, _>>())
            })
            .collect();
        handles.into_iter().map(|handle| handle.join()).collect()
    });
    let mut results = Vec::with_capacity(items.len());
    for outcome in outcomes {
        let verified = outcome.map_err(|_| {
            StorageError::Io(std::io::Error::other("segment verification panicked"))
        })?;
        results.extend(verified?);
    }
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workers() -> usize {
        std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get)
    }

    #[test]
    fn the_earliest_error_is_reported_even_when_a_later_worker_panics() {
        let items: Vec<usize> = (0..workers() * 2 + 2).collect();
        let last = items.len() - 1;
        let outcome = map_ordered_in_parallel(&items, |&item| {
            if item == 0 {
                // Let the later worker reach its panic before this error returns.
                std::thread::sleep(std::time::Duration::from_millis(50));
                Err(StorageError::InvalidSegment("first".into()))
            } else if item == last {
                panic!("injected worker panic");
            } else {
                Ok(item)
            }
        });
        assert!(matches!(outcome, Err(StorageError::InvalidSegment(ref name)) if name == "first"));
    }

    #[test]
    fn a_panicking_worker_is_reported_as_an_error() {
        let items: Vec<usize> = (0..workers() * 2 + 2).collect();
        let outcome = map_ordered_in_parallel(&items, |&item| {
            if item == 1 {
                panic!("injected worker panic");
            }
            Ok(item)
        });
        assert!(matches!(outcome, Err(StorageError::Io(_))));
    }
}

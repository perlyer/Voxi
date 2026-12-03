use std::{
    collections::HashSet,
    fs, io,
    path::{Component, Path, PathBuf},
};

use voxi_domain::ConversationId;

use crate::{journal::read_commits, StorageError};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecoveryState {
    Empty,
    Sealable,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecoveredConversation {
    pub conversation_id: ConversationId,
    pub root: PathBuf,
    pub committed_segments: usize,
    pub lost_tail_bytes: u64,
    pub state: RecoveryState,
}

pub fn recover_all(root: &Path) -> Result<Vec<RecoveredConversation>, StorageError> {
    let mut recovered = Vec::new();
    if !root.exists() {
        return Ok(recovered);
    }
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let Ok(conversation_id) = ConversationId::parse(name) else {
            continue;
        };
        let dir = entry.path();
        let records = read_commits(&dir.join("journal.ndjson"))?;
        let committed: HashSet<String> = records
            .into_iter()
            .filter(|record| {
                let relative = Path::new(&record.file);
                record.kind == "commit"
                    && relative
                        .extension()
                        .is_some_and(|extension| extension == "flac")
                    && relative.components().count() == 1
                    && matches!(relative.components().next(), Some(Component::Normal(_)))
                    && fs::symlink_metadata(dir.join(relative))
                        .map(|m| {
                            m.file_type().is_file()
                                && !m.file_type().is_symlink()
                                && m.len() == record.bytes
                        })
                        .unwrap_or(false)
            })
            .map(|record| record.file)
            .collect();
        let committed_segments = committed.len();
        let mut lost_tail_bytes = 0;
        for file in fs::read_dir(&dir)? {
            let file = file?;
            if !file.file_type()?.is_file() {
                continue;
            }
            let name = file.file_name();
            let Some(name) = name.to_str() else { continue };
            if let Some(stem) = name.strip_suffix(".part") {
                // A part whose segment was committed is only its leftover PCM source.
                if !committed.contains(&format!("{stem}.flac")) {
                    lost_tail_bytes += file.metadata()?.len();
                }
            } else if !name.ends_with(".flac.tmp") {
                continue;
            }
            // Staging files are explicitly unpublished; removing them prevents replay on
            // next recovery. An encoded `.flac.tmp` duplicates its part's audio.
            fs::remove_file(file.path())?;
        }
        recovered.push(RecoveredConversation {
            conversation_id,
            root: dir,
            committed_segments,
            lost_tail_bytes,
            state: if committed_segments == 0 {
                RecoveryState::Empty
            } else {
                RecoveryState::Sealable
            },
        });
    }
    recovered.sort_by_key(|item| item.conversation_id.to_string());
    Ok(recovered)
}

impl From<io::Error> for StorageError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

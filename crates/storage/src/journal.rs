use std::{io, path::Path};

use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize)]
pub(crate) struct CommitRecord {
    pub(crate) kind: String,
    pub(crate) file: String,
    pub(crate) bytes: u64,
}

pub(crate) fn encode_commit(record: &CommitRecord) -> Result<Vec<u8>, serde_json::Error> {
    let mut encoded = serde_json::to_vec(record)?;
    encoded.push(b'\n');
    Ok(encoded)
}

/// Reads complete journal records only. A partial final line is a crash-torn tail.
pub(crate) fn read_commits(path: &Path) -> io::Result<Vec<CommitRecord>> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e),
    };
    let mut records = Vec::new();
    for line in bytes.split_inclusive(|b| *b == b'\n') {
        if !line.ends_with(b"\n") {
            break;
        }
        let line = &line[..line.len() - 1];
        if line.is_empty() {
            continue;
        }
        match serde_json::from_slice(line) {
            Ok(record) => records.push(record),
            Err(_) => break,
        }
    }
    Ok(records)
}

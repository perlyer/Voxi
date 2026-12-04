mod analysis;
mod ids;
mod manifest;
mod transcript;

use serde::{Deserialize, Deserializer, Serializer};

pub use analysis::{AnalysisActionItem, AnalysisEntity, AnalysisKeyPoint, AnalysisV1};
pub use ids::{ConversationId, TimestampNs, TrackRole, VoxiError};
pub use manifest::{ArtifactV1, ManifestV1};
pub use transcript::{TranscriptTurn, TranscriptV1};

pub(crate) fn deserialize_v1_schema_version<'de, D>(deserializer: D) -> Result<u32, D::Error>
where
    D: Deserializer<'de>,
{
    let version = u32::deserialize(deserializer)?;
    if version == 1 {
        Ok(version)
    } else {
        Err(serde::de::Error::custom("schema_version must be 1"))
    }
}

pub(crate) fn serialize_v1_schema_version<S>(
    version: &u32,
    serializer: S,
) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    if *version == 1 {
        serializer.serialize_u32(*version)
    } else {
        Err(serde::ser::Error::custom("schema_version must be 1"))
    }
}

pub(crate) fn deserialize_portable_relative_path<'de, D>(
    deserializer: D,
) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    let path = String::deserialize(deserializer)?;
    if is_portable_relative_path(&path) {
        Ok(path)
    } else {
        Err(serde::de::Error::custom(
            "relative_path must be a portable relative path",
        ))
    }
}

pub(crate) fn serialize_portable_relative_path<S>(
    path: &str,
    serializer: S,
) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    if is_portable_relative_path(path) {
        serializer.serialize_str(path)
    } else {
        Err(serde::ser::Error::custom(
            "relative_path must be a portable relative path",
        ))
    }
}

fn is_portable_relative_path(path: &str) -> bool {
    !path.is_empty()
        && !path.contains(['\\', ':'])
        && path
            .split('/')
            .all(|component| !component.is_empty() && component != "." && component != "..")
}

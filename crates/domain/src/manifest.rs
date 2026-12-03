use serde::{Deserialize, Serialize};

use crate::ConversationId;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArtifactV1 {
    #[serde(
        deserialize_with = "crate::deserialize_portable_relative_path",
        serialize_with = "crate::serialize_portable_relative_path"
    )]
    pub relative_path: String,
    pub mime_type: String,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManifestV1 {
    #[serde(
        deserialize_with = "crate::deserialize_v1_schema_version",
        serialize_with = "crate::serialize_v1_schema_version"
    )]
    pub schema_version: u32,
    pub conversation_id: ConversationId,
    pub artifacts: Vec<ArtifactV1>,
}

impl ManifestV1 {
    pub fn new(conversation_id: ConversationId, artifacts: Vec<ArtifactV1>) -> Self {
        Self {
            schema_version: 1,
            conversation_id,
            artifacts,
        }
    }
}

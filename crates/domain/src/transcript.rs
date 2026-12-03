use serde::{Deserialize, Serialize};

use crate::{ConversationId, TrackRole};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TranscriptTurn {
    pub start_ms: u64,
    pub end_ms: u64,
    pub speaker: String,
    pub track: TrackRole,
    pub text: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TranscriptV1 {
    #[serde(
        deserialize_with = "crate::deserialize_v1_schema_version",
        serialize_with = "crate::serialize_v1_schema_version"
    )]
    pub schema_version: u32,
    pub conversation_id: ConversationId,
    pub turns: Vec<TranscriptTurn>,
}

impl TranscriptV1 {
    pub fn new(conversation_id: ConversationId, turns: Vec<TranscriptTurn>) -> Self {
        Self {
            schema_version: 1,
            conversation_id,
            turns,
        }
    }
}

use serde::{Deserialize, Serialize};

use crate::ConversationId;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnalysisKeyPoint {
    pub timestamp_ms: u64,
    pub label: String,
    pub detail: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnalysisActionItem {
    #[serde(default)]
    pub owner: Option<String>,
    pub task: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnalysisEntity {
    pub kind: String,
    pub name: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnalysisV1 {
    #[serde(
        deserialize_with = "crate::deserialize_v1_schema_version",
        serialize_with = "crate::serialize_v1_schema_version"
    )]
    pub schema_version: u32,
    pub conversation_id: ConversationId,
    pub generated_at_ms: i64,
    pub model: String,
    pub title: String,
    pub summary: String,
    #[serde(default)]
    pub key_points: Vec<AnalysisKeyPoint>,
    #[serde(default)]
    pub action_items: Vec<AnalysisActionItem>,
    #[serde(default)]
    pub entities: Vec<AnalysisEntity>,
}

impl AnalysisV1 {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        conversation_id: ConversationId,
        generated_at_ms: i64,
        model: String,
        title: String,
        summary: String,
        key_points: Vec<AnalysisKeyPoint>,
        action_items: Vec<AnalysisActionItem>,
        entities: Vec<AnalysisEntity>,
    ) -> Self {
        Self {
            schema_version: 1,
            conversation_id,
            generated_at_ms,
            model,
            title,
            summary,
            key_points,
            action_items,
            entities,
        }
    }
}

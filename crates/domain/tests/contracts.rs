use voxi_domain::{
    ArtifactV1, ConversationId, ManifestV1, TrackRole, TranscriptTurn, TranscriptV1,
};

#[test]
fn schema_backed_objects_reject_unknown_fields() {
    let manifest_json = serde_json::json!({
        "schema_version": 1,
        "conversation_id": "018f6f6e-7f19-7f28-a735-2b315d9e7f43",
        "artifacts": [{
            "relative_path": "audio/mix.flac",
            "mime_type": "audio/flac",
            "bytes": 12,
            "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            "unexpected": true
        }]
    });
    assert!(serde_json::from_value::<ManifestV1>(manifest_json).is_err());

    let manifest_with_unknown_field = serde_json::json!({
        "schema_version": 1,
        "conversation_id": "018f6f6e-7f19-7f28-a735-2b315d9e7f43",
        "artifacts": [],
        "unexpected": true
    });
    assert!(serde_json::from_value::<ManifestV1>(manifest_with_unknown_field).is_err());

    let transcript_json = serde_json::json!({
        "schema_version": 1,
        "conversation_id": "018f6f6e-7f19-7f28-a735-2b315d9e7f43",
        "turns": [{
            "start_ms": 0,
            "end_ms": 1200,
            "speaker": "You",
            "track": "microphone",
            "text": "Hello",
            "unexpected": true
        }]
    });
    assert!(serde_json::from_value::<TranscriptV1>(transcript_json).is_err());
}

#[test]
fn v1_contracts_reject_non_v1_schema_versions() {
    let manifest_json = serde_json::json!({
        "schema_version": 2,
        "conversation_id": "018f6f6e-7f19-7f28-a735-2b315d9e7f43",
        "artifacts": []
    });
    assert!(serde_json::from_value::<ManifestV1>(manifest_json).is_err());

    let transcript_json = serde_json::json!({
        "schema_version": 2,
        "conversation_id": "018f6f6e-7f19-7f28-a735-2b315d9e7f43",
        "turns": []
    });
    assert!(serde_json::from_value::<TranscriptV1>(transcript_json).is_err());

    let invalid_manifest = ManifestV1 {
        schema_version: 2,
        conversation_id: ConversationId::parse("018f6f6e-7f19-7f28-a735-2b315d9e7f43").unwrap(),
        artifacts: vec![],
    };
    assert!(serde_json::to_value(invalid_manifest).is_err());

    let invalid_transcript = TranscriptV1 {
        schema_version: 2,
        conversation_id: ConversationId::parse("018f6f6e-7f19-7f28-a735-2b315d9e7f43").unwrap(),
        turns: vec![TranscriptTurn {
            start_ms: 0,
            end_ms: 500,
            speaker: "You".to_owned(),
            track: TrackRole::Microphone,
            text: "Hi".to_owned(),
        }],
    };
    assert!(serde_json::to_value(invalid_transcript).is_err());
}

#[test]
fn artifact_paths_are_portable_and_cannot_escape_the_artifact_root() {
    for path in ["audio/mix.flac", "segments/0001.flac"] {
        let artifact = ArtifactV1 {
            relative_path: path.to_owned(),
            mime_type: "audio/flac".to_owned(),
            bytes: 12,
            sha256: "a".repeat(64),
        };
        assert!(serde_json::to_value(artifact).is_ok());
    }

    for path in [
        "/other.flac",
        "../other.flac",
        "C:\\other.flac",
        "\\other.flac",
    ] {
        let artifact = ArtifactV1 {
            relative_path: path.to_owned(),
            mime_type: "audio/flac".to_owned(),
            bytes: 12,
            sha256: "a".repeat(64),
        };
        assert!(serde_json::to_value(artifact).is_err());
    }
}

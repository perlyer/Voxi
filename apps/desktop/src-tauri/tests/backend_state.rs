use std::{fs, sync::Arc};

use voxi_desktop::{
    ai::{AiProvider, AiSettings},
    state::{AppBackend, AppSettings, DesktopStage, NullEmitter, TranscriptionMode},
};
use voxi_whisper::{AsrEngine, ModelId};

#[test]
fn opens_zero_config_and_persists_settings_and_redacted_diagnostics() {
    let dir = tempfile::tempdir().unwrap();
    let backend = AppBackend::open(dir.path().to_path_buf(), Arc::new(NullEmitter)).unwrap();

    let initial = backend.snapshot();
    assert_eq!(initial.stage, DesktopStage::Ready);
    assert!(initial.recordings.is_empty());
    assert_eq!(initial.settings.ai.provider, AiProvider::Disabled);
    assert!(initial.analysis.is_none());

    let updated = backend
        .update_settings(AppSettings {
            asr_engine: AsrEngine::GigaAm,
            model_id: ModelId::GigaAmV3E2eRnnt,
            language: "ru".to_owned(),
            transcription_mode: TranscriptionMode::PostCall,
            custom_vocabulary: vec!["Kubernetes".to_owned(), "Tauri".to_owned()],
            custom_sherpa_path: Some("/usr/local/bin/sherpa-onnx-offline".to_owned()),
            ai: AiSettings {
                provider: AiProvider::Cloud,
                base_url: "https://api.openai.com/v1".to_owned(),
                model: "gpt-4o-mini".to_owned(),
                api_key: "sk-test-secret-do-not-leak".to_owned(),
                auto_analyze: true,
                ..AiSettings::default()
            },
            ..AppSettings::default()
        })
        .unwrap();
    assert_eq!(updated.settings.asr_engine, AsrEngine::GigaAm);
    assert_eq!(updated.settings.model_id, ModelId::GigaAmV3E2eRnnt);
    assert_eq!(
        updated.settings.transcription_mode,
        TranscriptionMode::PostCall
    );
    assert_eq!(updated.settings.ai.provider, AiProvider::Cloud);

    // Reopen from disk and confirm settings persisted.
    let reopened = AppBackend::open(dir.path().to_path_buf(), Arc::new(NullEmitter)).unwrap();
    let view = reopened.snapshot();
    assert_eq!(view.settings.asr_engine, AsrEngine::GigaAm);
    assert_eq!(view.settings.model_id, ModelId::GigaAmV3E2eRnnt);
    assert_eq!(view.settings.custom_vocabulary, vec!["Kubernetes", "Tauri"]);
    assert_eq!(view.settings.ai.model, "gpt-4o-mini");
    assert!(view.settings.ai.auto_analyze);

    let g = reopened.knowledge_graph(None, None);
    assert!(g.conversations.is_empty());
    assert!(g.entities.is_empty());

    // Storage listing & selective deletion.
    let model_file = dir
        .path()
        .join("whisper")
        .join("models")
        .join("ggml-small.bin");
    fs::create_dir_all(model_file.parent().unwrap()).unwrap();
    fs::write(&model_file, b"dummy-model-bytes").unwrap();
    let storage = reopened.list_storage_items();
    assert!(storage.iter().any(|item| item.id == "model:small"));

    assert!(reopened
        .delete_storage_items(vec!["unknown:thing".to_owned()])
        .is_err());

    reopened
        .delete_storage_items(vec!["model:small".to_owned()])
        .unwrap();
    assert!(!model_file.exists());
    assert!(!reopened
        .list_storage_items()
        .iter()
        .any(|item| item.id == "model:small"));

    // Diagnostics never leak actual user home directory or AI API key.
    let diag = reopened.diagnostics_report();
    assert!(!diag.contains("sk-test-secret-do-not-leak"));
    assert!(diag.contains("\"ai_configured\": true"));
    assert!(diag.contains("\"asr_engine\": \"giga_am\""));
    if let Ok(home) = std::env::var("HOME") {
        if !home.is_empty() {
            assert!(!diag.contains(&home));
        }
    }
}

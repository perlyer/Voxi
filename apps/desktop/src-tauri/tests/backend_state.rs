use std::sync::Arc;

use voxi_desktop::state::{AppBackend, AppSettings, DesktopStage, NullEmitter, TranscriptionMode};
use voxi_whisper::ModelId;

#[test]
fn opens_zero_config_and_persists_settings_and_redacted_diagnostics() {
    let dir = tempfile::tempdir().unwrap();
    let backend = AppBackend::open(dir.path().to_path_buf(), Arc::new(NullEmitter)).unwrap();

    let initial = backend.snapshot();
    assert_eq!(initial.stage, DesktopStage::Ready);
    assert!(initial.recordings.is_empty());

    let updated = backend
        .update_settings(AppSettings {
            model_id: ModelId::Small,
            language: "ru".to_owned(),
            transcription_mode: TranscriptionMode::PostCall,
            custom_vocabulary: vec!["Kubernetes".to_owned(), "Tauri".to_owned()],
            ..AppSettings::default()
        })
        .unwrap();
    assert_eq!(updated.settings.model_id, ModelId::Small);
    assert_eq!(
        updated.settings.transcription_mode,
        TranscriptionMode::PostCall
    );

    // Reopen from disk and confirm settings persisted.
    let reopened = AppBackend::open(dir.path().to_path_buf(), Arc::new(NullEmitter)).unwrap();
    let view = reopened.snapshot();
    assert_eq!(view.settings.model_id, ModelId::Small);
    assert_eq!(view.settings.custom_vocabulary, vec!["Kubernetes", "Tauri"]);

    // Diagnostics never leak actual user home directory.
    let diag = reopened.diagnostics_report();
    if let Ok(home) = std::env::var("HOME") {
        if !home.is_empty() {
            assert!(!diag.contains(&home));
        }
    }
}

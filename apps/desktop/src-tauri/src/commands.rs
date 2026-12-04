use std::sync::Arc;

use tauri::{AppHandle, State};
use voxi_whisper::{ModelId, WindowsEngineKind};

use crate::{
    ai::{
        test_connection as run_ai_connection_test, AiConnectionCheck, AiSettings, AnalysisPreset,
        AskAnswer, AskHistoryTurn,
    },
    graph::{KnowledgeGraphView, ObsidianExportResult},
    platform::{self, UpdateCheckResult},
    state::{AppBackend, AppSettings, DesktopViewState, StorageItem},
};

type Backend<'a> = State<'a, Arc<AppBackend>>;

#[tauri::command]
pub async fn get_state(backend: Backend<'_>) -> Result<DesktopViewState, String> {
    Ok(backend.snapshot())
}

#[tauri::command]
pub async fn start_recording(backend: Backend<'_>) -> Result<DesktopViewState, String> {
    backend.start_recording().await
}

#[tauri::command]
pub async fn stop_recording(backend: Backend<'_>) -> Result<DesktopViewState, String> {
    backend.stop_recording().await
}

#[tauri::command]
pub async fn re_transcribe(
    backend: Backend<'_>,
    conversation_id: String,
) -> Result<DesktopViewState, String> {
    backend.re_transcribe(conversation_id)
}

#[tauri::command]
pub async fn analyze_recording(
    backend: Backend<'_>,
    conversation_id: String,
    preset: Option<AnalysisPreset>,
) -> Result<DesktopViewState, String> {
    backend.analyze_recording(conversation_id, preset)
}

#[tauri::command]
pub async fn batch_analyze_unanalyzed(
    backend: Backend<'_>,
    preset: Option<AnalysisPreset>,
) -> Result<DesktopViewState, String> {
    backend.batch_analyze_unanalyzed(preset)
}

#[tauri::command]
pub async fn cancel_batch(backend: Backend<'_>) -> Result<DesktopViewState, String> {
    Ok(backend.cancel_batch())
}

#[tauri::command]
pub async fn rename_speaker(
    backend: Backend<'_>,
    conversation_id: String,
    old_speaker: String,
    new_speaker: String,
) -> Result<DesktopViewState, String> {
    backend.rename_speaker(conversation_id, old_speaker, new_speaker)
}

#[tauri::command]
pub async fn start_llama_server(
    backend: Backend<'_>,
    model_path: String,
) -> Result<DesktopViewState, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.start_llama_server(model_path))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn stop_llama_server(backend: Backend<'_>) -> Result<DesktopViewState, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.stop_llama_server())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn download_llama_model(
    backend: Backend<'_>,
    model_id: String,
) -> Result<DesktopViewState, String> {
    let backend = Arc::clone(backend.inner());
    let cloned = Arc::clone(&backend);
    tokio::task::spawn_blocking(move || cloned.download_llama_model(model_id))
        .await
        .map_err(|e| e.to_string())??;
    Ok(backend.emit_current())
}

#[tauri::command]
pub async fn test_ai_connection(ai: AiSettings) -> Result<AiConnectionCheck, String> {
    tokio::task::spawn_blocking(move || run_ai_connection_test(&ai))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn select_recording(
    backend: Backend<'_>,
    conversation_id: String,
) -> Result<DesktopViewState, String> {
    backend.select_recording(conversation_id)
}

#[tauri::command]
pub async fn rename_recording(
    backend: Backend<'_>,
    conversation_id: String,
    title: Option<String>,
) -> Result<DesktopViewState, String> {
    backend.rename_recording(conversation_id, title)
}

#[tauri::command]
pub async fn delete_recording(
    backend: Backend<'_>,
    conversation_id: String,
) -> Result<DesktopViewState, String> {
    backend.delete_recording(conversation_id)
}

#[tauri::command]
pub async fn copy_transcript(app: AppHandle, backend: Backend<'_>) -> Result<(), String> {
    let text = backend.selected_transcript_markdown()?;
    copy_on_main_if_macos(&app, text).await
}

#[tauri::command]
pub async fn copy_analysis(app: AppHandle, backend: Backend<'_>) -> Result<(), String> {
    let text = backend.selected_analysis_markdown()?;
    copy_on_main_if_macos(&app, text).await
}

#[tauri::command]
pub async fn copy_result_path(
    app: AppHandle,
    backend: Backend<'_>,
    kind: String,
) -> Result<(), String> {
    let path = backend.selected_result_path(&kind)?;
    copy_on_main_if_macos(&app, path.display().to_string()).await
}

#[tauri::command]
pub async fn open_result_folder(backend: Backend<'_>) -> Result<(), String> {
    let dir = backend.selected_result_folder()?;
    tokio::task::spawn_blocking(move || platform::reveal_folder(&dir))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn update_settings(
    app: AppHandle,
    backend: Backend<'_>,
    settings: AppSettings,
) -> Result<DesktopViewState, String> {
    let view = backend.update_settings(settings)?;
    crate::sync_global_shortcut(&app, view.settings.global_shortcut_enabled);
    Ok(view)
}

#[tauri::command]
pub async fn download_model(
    backend: Backend<'_>,
    model_id: ModelId,
) -> Result<DesktopViewState, String> {
    backend.download_model(model_id).await
}

#[tauri::command]
pub async fn download_engine(
    backend: Backend<'_>,
    kind: WindowsEngineKind,
) -> Result<DesktopViewState, String> {
    backend.download_engine(kind).await
}

#[tauri::command]
pub async fn download_sherpa_engine(backend: Backend<'_>) -> Result<DesktopViewState, String> {
    backend.download_sherpa_engine().await
}

#[tauri::command]
pub async fn get_storage_usage(backend: Backend<'_>) -> Result<Vec<StorageItem>, String> {
    Ok(backend.list_storage_items())
}

#[tauri::command]
pub async fn delete_storage_items(
    backend: Backend<'_>,
    item_ids: Vec<String>,
) -> Result<DesktopViewState, String> {
    backend.delete_storage_items(item_ids)
}

#[tauri::command]
pub async fn cancel_download(backend: Backend<'_>) -> Result<(), String> {
    backend.cancel_download();
    Ok(())
}

#[tauri::command]
pub async fn check_preflight(backend: Backend<'_>) -> Result<DesktopViewState, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.refresh_preflight())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn copy_diagnostics(app: AppHandle, backend: Backend<'_>) -> Result<(), String> {
    let report = backend.diagnostics_report();
    copy_on_main_if_macos(&app, report).await
}

#[tauri::command]
pub async fn open_permission_settings(kind: String) -> Result<(), String> {
    tokio::task::spawn_blocking(move || platform::open_permission_settings(&kind))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn get_knowledge_graph(
    backend: Backend<'_>,
    query: Option<String>,
    entity_kind: Option<String>,
) -> Result<KnowledgeGraphView, String> {
    Ok(backend.knowledge_graph(query, entity_kind))
}

#[tauri::command]
pub async fn ask_voxi(
    backend: Backend<'_>,
    question: String,
    scope_conversation_id: Option<String>,
    history: Vec<AskHistoryTurn>,
) -> Result<AskAnswer, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.ask_voxi(question, scope_conversation_id, history))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn export_obsidian(
    backend: Backend<'_>,
    target_dir: Option<String>,
    conversation_id: Option<String>,
) -> Result<ObsidianExportResult, String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.export_obsidian(target_dir, conversation_id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn open_directory(backend: Backend<'_>, path: String) -> Result<(), String> {
    let backend = Arc::clone(backend.inner());
    tokio::task::spawn_blocking(move || backend.open_directory(path))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn check_updates() -> Result<UpdateCheckResult, String> {
    tokio::task::spawn_blocking(|| platform::check_github_updates(env!("CARGO_PKG_VERSION")))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn open_external_url(url: String) -> Result<(), String> {
    tokio::task::spawn_blocking(move || platform::open_external_url(&url))
        .await
        .map_err(|e| e.to_string())?
}

async fn copy_on_main_if_macos(app: &AppHandle, text: String) -> Result<(), String> {
    if cfg!(target_os = "macos") {
        let (tx, rx) = tokio::sync::oneshot::channel();
        app.run_on_main_thread(move || {
            let _ = tx.send(platform::copy_to_clipboard(&text));
        })
        .map_err(|e| e.to_string())?;
        rx.await.map_err(|e| e.to_string())?
    } else {
        tokio::task::spawn_blocking(move || platform::copy_to_clipboard(&text))
            .await
            .map_err(|e| e.to_string())?
    }
}

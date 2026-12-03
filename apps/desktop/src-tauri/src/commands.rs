use std::sync::Arc;

use tauri::{AppHandle, State};
use voxi_whisper::{ModelId, WindowsEngineKind};

use crate::{
    platform,
    state::{AppBackend, AppSettings, DesktopViewState},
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
    backend: Backend<'_>,
    settings: AppSettings,
) -> Result<DesktopViewState, String> {
    backend.update_settings(settings)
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
pub async fn cancel_download(backend: Backend<'_>) -> Result<(), String> {
    backend.cancel_download();
    Ok(())
}

#[tauri::command]
pub async fn check_preflight(backend: Backend<'_>) -> Result<DesktopViewState, String> {
    Ok(backend.emit_current())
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

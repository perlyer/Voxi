pub mod ai;
pub mod audio_stream;
pub mod capture;
pub mod commands;
pub mod graph;
pub mod llama;
pub mod platform;
pub mod state;

use std::sync::Arc;

use tauri::{
    image::Image,
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager, RunEvent,
};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

use crate::state::{AppBackend, TauriEmitter};

const RECORDING_SHORTCUT: &str = "CmdOrCtrl+Shift+R";

fn toggle_recording_async(handle: AppHandle) {
    tauri::async_runtime::spawn(async move {
        if let Some(backend) = handle.try_state::<Arc<AppBackend>>() {
            let backend = Arc::clone(backend.inner());
            if backend.is_recording() {
                let _ = backend.stop_recording().await;
            } else {
                let _ = backend.start_recording().await;
            }
        }
    });
}

fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

pub fn sync_global_shortcut(app: &AppHandle, enabled: bool) {
    let manager = app.global_shortcut();
    let _ = manager.unregister_all();
    if enabled {
        let _ = manager.register(RECORDING_SHORTCUT);
    }
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let app = tauri::Builder::default()
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state() == ShortcutState::Pressed {
                        toggle_recording_async(app.clone());
                    }
                })
                .build(),
        )
        .setup(|app| {
            let data_root = app.path().app_data_dir()?;
            let emitter = Arc::new(TauriEmitter(app.handle().clone()));
            let backend = AppBackend::open(data_root, emitter).map_err(std::io::Error::other)?;
            let shortcut_enabled = backend.snapshot().settings.global_shortcut_enabled;
            app.manage(backend);

            let toggle_item = MenuItem::with_id(
                app,
                "toggle_rec",
                "Начать / Остановить запись (⌘⇧R)",
                true,
                None::<&str>,
            )?;
            let show_item = MenuItem::with_id(app, "show", "Открыть Voxi", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "Выйти", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&toggle_item, &show_item, &quit_item])?;

            if let Ok(icon) = Image::from_bytes(include_bytes!("../icons/32x32.png")) {
                let _ = TrayIconBuilder::with_id("voxi-tray")
                    .icon(icon)
                    .tooltip("Voxi")
                    .menu(&menu)
                    .show_menu_on_left_click(false)
                    .on_tray_icon_event(|tray, event| {
                        if let TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        } = event
                        {
                            show_main_window(tray.app_handle());
                        }
                    })
                    .on_menu_event(|app, event| match event.id.as_ref() {
                        "toggle_rec" => toggle_recording_async(app.clone()),
                        "show" => show_main_window(app),
                        "quit" => {
                            if let Some(backend) = app.try_state::<Arc<AppBackend>>() {
                                backend.shutdown();
                            }
                            app.exit(0);
                        }
                        _ => {}
                    })
                    .build(app);
            }

            sync_global_shortcut(app.handle(), shortcut_enabled);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_state,
            commands::start_recording,
            commands::stop_recording,
            commands::re_transcribe,
            commands::analyze_recording,
            commands::batch_analyze_unanalyzed,
            commands::cancel_batch,
            commands::rename_speaker,
            commands::start_llama_server,
            commands::stop_llama_server,
            commands::download_llama_model,
            commands::test_ai_connection,
            commands::select_recording,
            commands::rename_recording,
            commands::delete_recording,
            commands::copy_transcript,
            commands::copy_analysis,
            commands::copy_result_path,
            commands::open_result_folder,
            commands::update_settings,
            commands::download_model,
            commands::download_engine,
            commands::download_sherpa_engine,
            commands::get_storage_usage,
            commands::delete_storage_items,
            commands::cancel_download,
            commands::check_preflight,
            commands::copy_diagnostics,
            commands::open_permission_settings,
            commands::get_knowledge_graph,
            commands::ask_voxi,
            commands::export_obsidian,
            commands::open_directory,
            commands::check_updates,
            commands::open_external_url,
        ])
        .build(tauri::generate_context!())?;

    app.run(|handle, event| {
        if let RunEvent::Exit = event {
            if let Some(backend) = handle.try_state::<Arc<AppBackend>>() {
                backend.shutdown();
            }
        }
    });

    Ok(())
}

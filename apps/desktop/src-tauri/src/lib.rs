pub mod capture;
pub mod commands;
pub mod platform;
pub mod state;

use std::sync::Arc;

use tauri::{Manager, RunEvent};

use crate::state::{AppBackend, TauriEmitter};

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let app = tauri::Builder::default()
        .setup(|app| {
            let data_root = app.path().app_data_dir()?;
            let emitter = Arc::new(TauriEmitter(app.handle().clone()));
            let backend = AppBackend::open(data_root, emitter).map_err(std::io::Error::other)?;
            app.manage(backend);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_state,
            commands::start_recording,
            commands::stop_recording,
            commands::re_transcribe,
            commands::select_recording,
            commands::rename_recording,
            commands::delete_recording,
            commands::copy_transcript,
            commands::copy_result_path,
            commands::open_result_folder,
            commands::update_settings,
            commands::download_model,
            commands::download_engine,
            commands::cancel_download,
            commands::check_preflight,
            commands::copy_diagnostics,
            commands::open_permission_settings,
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

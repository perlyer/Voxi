use std::{path::Path, process::Command};

pub fn copy_to_clipboard(text: &str) -> Result<(), String> {
    let mut clipboard = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    clipboard
        .set_text(text.to_owned())
        .map_err(|e| e.to_string())
}

pub fn reveal_folder(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let status = Command::new("open").arg(path).status();

    #[cfg(windows)]
    let status = Command::new("explorer").arg(path).status();

    #[cfg(target_os = "linux")]
    let status = Command::new("xdg-open").arg(path).status();

    let status = status.map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("file manager exited with status {status}"))
    }
}

pub fn open_permission_settings(kind: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let uri = match kind {
            "microphone" => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"
            }
            _ => "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture",
        };
        let status = Command::new("open")
            .arg(uri)
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err("could not open System Settings".to_owned())
        }
    }
    #[cfg(windows)]
    {
        let uri = match kind {
            "microphone" => "ms-settings:privacy-microphone",
            _ => "ms-settings:sound",
        };
        let status = Command::new("cmd")
            .args(["/C", "start", "", uri])
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err("could not open Windows Settings".to_owned())
        }
    }
    #[cfg(target_os = "linux")]
    {
        let _ = kind;
        Ok(())
    }
}

/// Scrubs user home directory prefixes from diagnostic strings.
pub fn redact_home_paths(input: &str) -> String {
    let mut out = input.to_owned();
    for var in ["HOME", "USERPROFILE"] {
        if let Ok(home) = std::env::var(var) {
            if !home.is_empty() {
                out = out.replace(&home, "~");
            }
        }
    }
    out
}

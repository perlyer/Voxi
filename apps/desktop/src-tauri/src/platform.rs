use std::{path::Path, process::Command, time::Duration};

use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};

const GITHUB_LATEST_RELEASE_API: &str = "https://api.github.com/repos/perlyer/Voxi/releases/latest";
const GITHUB_RELEASES_PAGE: &str = "https://github.com/perlyer/Voxi/releases";
const UPDATE_CHECK_TIMEOUT: Duration = Duration::from_secs(8);

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct UpdateCheckResult {
    pub current_version: String,
    pub latest_version: Option<String>,
    pub update_available: bool,
    pub release_url: String,
    pub notes: Option<String>,
    pub error: Option<String>,
}

#[derive(Deserialize)]
struct GithubLatestRelease {
    tag_name: Option<String>,
    html_url: Option<String>,
    body: Option<String>,
    draft: Option<bool>,
    prerelease: Option<bool>,
}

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

pub fn open_external_url(url: &str) -> Result<(), String> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return Err("Only http:// or https:// URLs can be opened".to_owned());
    }

    #[cfg(target_os = "macos")]
    let status = Command::new("open").arg(trimmed).status();

    #[cfg(windows)]
    let status = Command::new("cmd")
        .args(["/C", "start", "", trimmed])
        .status();

    #[cfg(target_os = "linux")]
    let status = Command::new("xdg-open").arg(trimmed).status();

    let status = status.map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("browser opener exited with status {status}"))
    }
}

fn parse_semver_triplet(raw: &str) -> Option<(u64, u64, u64)> {
    let cleaned = raw.trim().trim_start_matches(['v', 'V']);
    let core = cleaned.split(['-', '+']).next()?.trim();
    if core.is_empty() {
        return None;
    }
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer_version(current: &str, latest: &str) -> bool {
    match (parse_semver_triplet(current), parse_semver_triplet(latest)) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => false,
    }
}

pub fn check_github_updates(current_version: &str) -> UpdateCheckResult {
    let user_agent = format!("voxi-desktop/{current_version}");
    let client = match Client::builder()
        .timeout(UPDATE_CHECK_TIMEOUT)
        .user_agent(user_agent)
        .build()
    {
        Ok(c) => c,
        Err(err) => {
            return UpdateCheckResult {
                current_version: current_version.to_owned(),
                latest_version: None,
                update_available: false,
                release_url: GITHUB_RELEASES_PAGE.to_owned(),
                notes: None,
                error: Some(format!("HTTP client init failed: {err}")),
            };
        }
    };

    let resp = match client
        .get(GITHUB_LATEST_RELEASE_API)
        .header("Accept", "application/vnd.github+json")
        .header("connection", "close")
        .send()
    {
        Ok(r) => r,
        Err(err) => {
            return UpdateCheckResult {
                current_version: current_version.to_owned(),
                latest_version: None,
                update_available: false,
                release_url: GITHUB_RELEASES_PAGE.to_owned(),
                notes: None,
                error: Some(format!("Update check failed: {err}")),
            };
        }
    };

    let status = resp.status();
    if status.as_u16() == 404 {
        return UpdateCheckResult {
            current_version: current_version.to_owned(),
            latest_version: Some(current_version.to_owned()),
            update_available: false,
            release_url: GITHUB_RELEASES_PAGE.to_owned(),
            notes: None,
            error: None,
        };
    }

    let body_text = resp.text().unwrap_or_default();
    if !status.is_success() {
        return UpdateCheckResult {
            current_version: current_version.to_owned(),
            latest_version: None,
            update_available: false,
            release_url: GITHUB_RELEASES_PAGE.to_owned(),
            notes: None,
            error: Some(format!("GitHub API returned HTTP {status}")),
        };
    }

    let parsed: GithubLatestRelease = match serde_json::from_str(&body_text) {
        Ok(r) => r,
        Err(err) => {
            return UpdateCheckResult {
                current_version: current_version.to_owned(),
                latest_version: None,
                update_available: false,
                release_url: GITHUB_RELEASES_PAGE.to_owned(),
                notes: None,
                error: Some(format!("Invalid release payload: {err}")),
            };
        }
    };

    if parsed.draft.unwrap_or(false) || parsed.prerelease.unwrap_or(false) {
        return UpdateCheckResult {
            current_version: current_version.to_owned(),
            latest_version: Some(current_version.to_owned()),
            update_available: false,
            release_url: GITHUB_RELEASES_PAGE.to_owned(),
            notes: None,
            error: None,
        };
    }

    let raw_tag = parsed.tag_name.unwrap_or_default();
    let normalized_tag = raw_tag.trim().trim_start_matches(['v', 'V']).to_owned();
    let latest_version = if normalized_tag.is_empty() {
        None
    } else {
        Some(normalized_tag.clone())
    };
    let update_available = latest_version
        .as_deref()
        .is_some_and(|lat| is_newer_version(current_version, lat));
    let release_url = parsed
        .html_url
        .filter(|u| u.starts_with("https://"))
        .unwrap_or_else(|| GITHUB_RELEASES_PAGE.to_owned());
    let notes = parsed
        .body
        .map(|b| b.trim().chars().take(600).collect::<String>())
        .filter(|b| !b.is_empty());

    UpdateCheckResult {
        current_version: current_version.to_owned(),
        latest_version,
        update_available,
        release_url,
        notes,
        error: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_release_versions_cleanly() {
        assert!(is_newer_version("0.1.0", "v0.2.0"));
        assert!(is_newer_version("0.1.0", "0.1.1"));
        assert!(is_newer_version("0.9.9", "1.0.0"));
        assert!(!is_newer_version("0.1.0", "v0.1.0"));
        assert!(!is_newer_version("0.2.0", "0.1.9"));
        assert!(!is_newer_version("0.1.0", "invalid"));
    }

    #[test]
    fn rejects_non_http_external_urls() {
        assert!(open_external_url("javascript:alert(1)").is_err());
        assert!(open_external_url("file:///etc/passwd").is_err());
    }
}

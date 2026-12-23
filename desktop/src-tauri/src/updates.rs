//! In-app updates. The updater plugin checks the signed release feed and
//! installs dmg, NSIS, AppImage, deb and rpm builds. It does not know pacman,
//! so the Arch package is downloaded and verified by the plugin, then handed to
//! `pacman -U` here.

use std::path::Path;
use std::process::Command;

use tauri::ipc::Channel;
use tauri::{AppHandle, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

/// Key of the Arch package in `latest.json`, added by the release workflow.
const PACMAN_TARGET: &str = "linux-x86_64-pacman";
/// File that only the Arch package installs (see `packaging/arch/PKGBUILD`).
const PACMAN_MARKER: &str = "/usr/share/couchline/pacman";
const PACKAGED_EXE: &str = "/usr/bin/couchline";

#[derive(Debug, thiserror::Error)]
enum UpdateError {
    #[error("Could not download the update. Check your connection and try again.")]
    Download,
    #[error("Could not install the update. Try again, or download it from the releases page.")]
    Install,
    #[error("There is no update to install.")]
    NoUpdate,
}

/// True when this process runs from the Arch package. An AppImage started on a
/// machine that also has the package must still update itself as an AppImage.
fn is_pacman_install(exe: &Path, marker: &Path) -> bool {
    exe == Path::new(PACKAGED_EXE) && marker.exists()
}

fn installed_with_pacman() -> bool {
    cfg!(target_os = "linux")
        && std::env::current_exe()
            .is_ok_and(|exe| is_pacman_install(&exe, Path::new(PACMAN_MARKER)))
}

async fn find_update(app: &AppHandle) -> tauri_plugin_updater::Result<Option<Update>> {
    let mut builder = app.updater_builder();
    if installed_with_pacman() {
        builder = builder.target(PACMAN_TARGET);
    }
    builder.build()?.check().await
}

/// Installs a verified package. The file goes to the user's own cache folder,
/// not a shared temp folder, so another account cannot swap it before pacman
/// reads it as root.
fn install_with_pacman(app: &AppHandle, bytes: &[u8]) -> Result<(), UpdateError> {
    let dir = app
        .path()
        .app_cache_dir()
        .map_err(|_| UpdateError::Install)?;
    std::fs::create_dir_all(&dir).map_err(|_| UpdateError::Install)?;
    let package = dir.join("update.pkg.tar.zst");
    std::fs::write(&package, bytes).map_err(|_| UpdateError::Install)?;
    let status = Command::new("pkexec")
        .args(["pacman", "-U", "--noconfirm"])
        .arg(&package)
        .status();
    let _ = std::fs::remove_file(&package);
    match status {
        Ok(status) if status.success() => Ok(()),
        _ => Err(UpdateError::Install),
    }
}

fn percent(received: u64, total: Option<u64>) -> Option<u8> {
    let total = total.filter(|t| *t > 0)?;
    u8::try_from(received.saturating_mul(100) / total)
        .ok()
        .map(|p| p.min(100))
}

/// The version of a newer release, if there is one. Development builds never
/// offer an update.
#[tauri::command]
pub async fn check_for_update(app: AppHandle) -> Result<Option<String>, String> {
    if tauri::is_dev() {
        return Ok(None);
    }
    let update = find_update(&app).await.map_err(|e| e.to_string())?;
    Ok(update.map(|u| u.version))
}

/// Downloads the newest release, checks its signature, installs it and restarts
/// the app. `progress` receives the download percentage.
#[tauri::command]
pub async fn install_update(app: AppHandle, progress: Channel<u8>) -> Result<(), String> {
    let update = find_update(&app)
        .await
        .map_err(|_| UpdateError::Download.to_string())?
        .ok_or_else(|| UpdateError::NoUpdate.to_string())?;

    let mut received = 0u64;
    let mut shown = None;
    let bytes = update
        .download(
            |chunk, total| {
                received += chunk as u64;
                let now = percent(received, total);
                if now != shown {
                    shown = now;
                    if let Some(value) = now {
                        let _ = progress.send(value);
                    }
                }
            },
            || {},
        )
        .await
        .map_err(|error| {
            log::warn!("update download failed: {error}");
            UpdateError::Download.to_string()
        })?;

    // Installing can wait on a password prompt, so keep it off the async threads.
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if installed_with_pacman() {
            install_with_pacman(&handle, &bytes)
        } else {
            update.install(bytes).map_err(|error| {
                log::warn!("update install failed: {error}");
                UpdateError::Install
            })
        }
    })
    .await
    .map_err(|_| UpdateError::Install.to_string())?
    .map_err(|error| error.to_string())?;

    app.request_restart();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pacman_needs_both_the_marker_and_the_packaged_binary() {
        let present = std::env::current_exe().expect("test binary path");
        let missing = Path::new("/nonexistent/couchline/pacman");
        assert!(is_pacman_install(Path::new(PACKAGED_EXE), &present));
        assert!(!is_pacman_install(Path::new(PACKAGED_EXE), missing));
        assert!(!is_pacman_install(
            Path::new("/tmp/.mount_Couch/usr/bin/couchline"),
            &present
        ));
    }

    #[test]
    fn percent_is_capped_and_needs_a_total() {
        assert_eq!(percent(50, Some(200)), Some(25));
        assert_eq!(percent(201, Some(200)), Some(100));
        assert_eq!(percent(50, None), None);
        assert_eq!(percent(50, Some(0)), None);
    }
}

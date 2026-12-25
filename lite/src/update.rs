//! In-app updates, as in the full Glowtune: Lite looks on GitHub for a new
//! version, offers it in a small pop-up and in Settings › About, and installs
//! it with one click.
//!
//! ```text
//!  GitHub release ── latest.json (version, notes, signed installer)
//!        │  checked 45 s after start, then every 6 h (a sleeping thread)
//!        ▼
//!  Updates (main Lite) ── the bridge ──► the pop-up and Settings › About
//!        │  "Update now": download, check the signature, close Lite, run
//!        ▼  the installer (passive), which starts the new one
//! ```
//!
//! Only a copy installed with Lite's installer updates itself; a plain exe
//! (every test build) never checks. Nothing installs on its own, and nothing
//! is offered over a full-screen game. An installer must be signed with
//! Lite's update key (`plugins.updater.pubkey` in tauri.conf.json) or it is
//! refused; while that key is empty, updates are off.
//!
//! The Microsoft Store copy never checks: the Store updates it, and Store
//! policy forbids updating it any other way.

use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tauri::{AppHandle, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::{Lite, bridge, corner, support};

const FIRST_CHECK: Duration = Duration::from_secs(45);
const EVERY: Duration = Duration::from_secs(6 * 60 * 60);
/// While a game is full screen, look again this often before offering.
const COVERED_RETRY: Duration = Duration::from_secs(60);
const TIMEOUT: Duration = Duration::from_secs(30);
const SIGNATURE: &str = "The download isn't signed by Glowtune, so it wasn't installed.";
const NOT_HERE: &str = "Only a copy installed with the Glowtune Lite installer updates itself.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Channel {
    /// Installed with Lite's installer: updates itself.
    Installed,
    /// A plain exe (a test build): installs nothing.
    Manual,
    /// The Microsoft Store package: the Store updates it.
    Store,
}

/// What the windows show.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct View {
    pub channel: Channel,
    pub current: String,
    /// "idle", "checking", "latest", "available", "downloading",
    /// "installing" or "error".
    pub status: &'static str,
    /// The new version, while one is available or installing.
    pub version: Option<String>,
    /// Its release notes (Markdown, shown as plain text).
    pub notes: Option<String>,
    pub date: Option<String>,
    /// Download progress, 0 to 1.
    pub progress: Option<f32>,
    /// A short, plain reason when `status` is "error".
    pub error: Option<String>,
    /// When the last check finished (ms since 1970).
    pub checked_at: Option<u64>,
}

pub(crate) struct Updates {
    view: Mutex<View>,
    /// The update found by the last check.
    found: Mutex<Option<Update>>,
    /// The version the pop-up was last shown for, so "Later" holds until the
    /// next start.
    offered: Mutex<Option<String>>,
}

impl Updates {
    pub(crate) fn new(app: &AppHandle) -> Self {
        let installed =
            tauri::utils::platform::bundle_type() == Some(tauri::utils::config::BundleType::Nsis);
        let key = app
            .config()
            .plugins
            .0
            .get("updater")
            .and_then(|updater| updater["pubkey"].as_str())
            .unwrap_or_default();
        Self {
            view: Mutex::new(View {
                channel: channel(crate::sys::packaged(), installed, key),
                current: app.package_info().version.to_string(),
                status: "idle",
                version: None,
                notes: None,
                date: None,
                progress: None,
                error: None,
                checked_at: None,
            }),
            found: Mutex::new(None),
            offered: Mutex::new(None),
        }
    }

    pub(crate) fn view(&self) -> View {
        self.view
            .lock()
            .map(|v| v.clone())
            .unwrap_or_else(|p| p.into_inner().clone())
    }

    fn change(&self, f: impl FnOnce(&mut View)) -> View {
        let mut view = self.view.lock().unwrap_or_else(|p| p.into_inner());
        f(&mut view);
        view.clone()
    }

    /// Takes the status, unless a check or a download is already going.
    fn claim(&self, status: &'static str) -> bool {
        let mut view = self.view.lock().unwrap_or_else(|p| p.into_inner());
        if matches!(view.status, "checking" | "downloading" | "installing") {
            return false;
        }
        view.status = status;
        view.error = None;
        view.progress = None;
        true
    }
}

fn channel(packaged: bool, installed: bool, key: &str) -> Channel {
    if packaged {
        Channel::Store
    } else if installed && !key.trim().is_empty() {
        Channel::Installed
    } else {
        Channel::Manual
    }
}

/// Whether the pop-up should come up for `version`.
fn should_offer(version: &str, skipped: &str, offered: Option<&str>) -> bool {
    version != skipped && offered != Some(version)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or_default()
}

/// Starts the background checks (installed copies only).
pub(crate) fn start(lite: Arc<Lite>, address: bridge::Address) {
    if lite.app.state::<Updates>().view().channel != Channel::Installed {
        return;
    }
    let started = std::thread::Builder::new()
        .name("lite-updates".into())
        .spawn(move || {
            std::thread::sleep(FIRST_CHECK);
            loop {
                if lite.settings().update_check && lite.app.state::<Updates>().claim("checking") {
                    let view = tauri::async_runtime::block_on(check(&lite.app));
                    if view.status == "available"
                        && let Some(version) = view.version
                    {
                        offer(&lite, &address, &version);
                    }
                }
                std::thread::sleep(EVERY);
            }
        });
    if let Err(e) = started {
        tracing::warn!("updates: {e}");
    }
}

/// Shows the pop-up once the screen is free.
fn offer(lite: &Lite, address: &bridge::Address, version: &str) {
    let updates = lite.app.state::<Updates>();
    loop {
        let offered = updates.offered.lock().ok().and_then(|o| o.clone());
        if !should_offer(version, &lite.settings().skipped_update, offered.as_deref()) {
            return;
        }
        if !support::busy(lite) {
            break;
        }
        std::thread::sleep(COVERED_RETRY);
    }
    if let Ok(mut o) = updates.offered.lock() {
        *o = Some(version.to_string());
    }
    // Both cards sit in the same corner; the newer news wins.
    corner::close(&corner::SUPPORT);
    if let Err(e) = corner::open(&corner::UPDATE, address) {
        tracing::warn!("updates: pop-up: {e}");
    }
}

/// Asks GitHub for the newest version. The status is already "checking".
async fn check(app: &AppHandle) -> View {
    let updates = app.state::<Updates>();
    let closing = app.clone();
    let result = match app
        .updater_builder()
        .timeout(TIMEOUT)
        // The installer replaces this process: tidy up first.
        .on_before_exit(move || {
            tracing::info!("updates: closing for the installer");
            crate::close_windows(&closing);
        })
        .build()
    {
        Ok(updater) => updater.check().await,
        Err(e) => Err(e),
    };
    let found = match result {
        Ok(found) => found,
        // No release, or one without an update file: nothing to offer.
        Err(
            tauri_plugin_updater::Error::ReleaseNotFound
            | tauri_plugin_updater::Error::TargetNotFound(_)
            | tauri_plugin_updater::Error::TargetsNotFound(_),
        ) => None,
        Err(e) => {
            tracing::warn!("updates: check failed: {e}");
            let offline = matches!(
                e,
                tauri_plugin_updater::Error::Reqwest(_) | tauri_plugin_updater::Error::Network(_)
            );
            return updates.change(|v| {
                v.status = "error";
                v.error = Some(
                    if offline {
                        "Couldn't reach GitHub. Check your internet connection and try again."
                    } else {
                        "Couldn't check for updates right now. Try again later."
                    }
                    .into(),
                );
                v.checked_at = Some(now_ms());
            });
        }
    };
    let view = updates.change(|v| {
        v.checked_at = Some(now_ms());
        v.status = if found.is_some() {
            "available"
        } else {
            "latest"
        };
        v.version = found.as_ref().map(|u| u.version.clone());
        v.notes = found.as_ref().and_then(|u| u.body.clone());
        v.date = found
            .as_ref()
            .and_then(|u| u.raw_json.get("pub_date"))
            .and_then(|d| d.as_str())
            .map(String::from);
    });
    if let Ok(mut f) = updates.found.lock() {
        *f = found;
    }
    view
}

/// "Check for updates" in Settings › About.
pub(crate) fn check_now(app: &AppHandle) -> Result<(), String> {
    let updates = app.state::<Updates>();
    if updates.view().channel != Channel::Installed {
        return Err(NOT_HERE.into());
    }
    if updates.claim("checking") {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            check(&app).await;
        });
    }
    Ok(())
}

/// "Update now". The answer comes back at once; the windows follow the status.
pub(crate) fn install(app: &AppHandle) -> Result<(), String> {
    let updates = app.state::<Updates>();
    if updates.view().channel != Channel::Installed {
        return Err(NOT_HERE.into());
    }
    let found = updates.found.lock().ok().and_then(|f| f.clone());
    let Some(update) = found else {
        return Err("No update to install. Check for updates first.".into());
    };
    if updates.claim("downloading") {
        let app = app.clone();
        tauri::async_runtime::spawn(download(app, update));
    }
    Ok(())
}

async fn download(app: AppHandle, update: Update) {
    let updates = app.state::<Updates>();
    updates.change(|v| v.progress = Some(0.0));
    let mut done = 0usize;
    let bytes = update
        .download(
            |chunk, total| {
                done += chunk;
                if let Some(total) = total.filter(|t| *t > 0) {
                    let p = (done as f64 / total as f64).min(1.0) as f32;
                    updates.change(|v| v.progress = Some(p));
                }
            },
            || {},
        )
        .await;
    let bytes = match bytes {
        Ok(bytes) => bytes,
        Err(e) => {
            tracing::warn!("updates: download failed: {e}");
            return refused(
                &updates,
                &e,
                "The download failed. Check your internet connection and try again.",
            );
        }
    };
    updates.change(|v| {
        v.status = "installing";
        v.progress = Some(1.0);
    });
    tracing::info!("updates: installing {}", update.version);
    // Give the windows a moment to show "Restarting…".
    let _ = tauri::async_runtime::spawn_blocking(|| std::thread::sleep(Duration::from_millis(900)))
        .await;
    if let Err(e) = update.install(bytes) {
        tracing::warn!("updates: install failed: {e}");
        refused(
            &updates,
            &e,
            "The installer couldn't start. Try again, or download it from GitHub.",
        );
    }
}

/// Shows why an update didn't install. A download that isn't signed with the
/// update key is forgotten: trying the same file again can't work.
fn refused(updates: &Updates, e: &tauri_plugin_updater::Error, otherwise: &str) {
    use tauri_plugin_updater::Error as E;
    let forged = matches!(
        e,
        E::Minisign(_)
            | E::Base64(_)
            | E::SignatureUtf8(_)
            | E::SignedVersionMismatch { .. }
            | E::MissingSignedVersion
    );
    if forged && let Ok(mut f) = updates.found.lock() {
        *f = None;
    }
    updates.change(|v| {
        v.status = "error";
        v.progress = None;
        v.error = Some(if forged { SIGNATURE } else { otherwise }.into());
        if forged {
            v.version = None;
            v.notes = None;
            v.date = None;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_installed_copy_with_a_key_updates() {
        assert_eq!(channel(false, true, "key"), Channel::Installed);
        assert_eq!(channel(false, false, "key"), Channel::Manual);
        assert_eq!(channel(false, true, ""), Channel::Manual);
        // The Store copy never updates itself, whatever else is true.
        assert_eq!(channel(true, true, "key"), Channel::Store);
    }

    #[test]
    fn a_skipped_or_shown_version_is_not_offered_again() {
        assert!(should_offer("0.2.0", "", None));
        assert!(should_offer("0.3.0", "0.2.0", Some("0.2.0")));
        assert!(!should_offer("0.2.0", "0.2.0", None));
        assert!(!should_offer("0.2.0", "", Some("0.2.0")));
    }
}

mod core;

use core::model::App;
use core::plan::PlanInfo;
use std::path::Path;
use tauri::{Emitter, Manager};

/// Collect the inventory of installed programs from all available sources (merged).
#[tauri::command]
async fn scan_installed() -> Result<Vec<App>, String> {
    Ok(core::scan_installed().await)
}

/// Save the selection to `.phx`. `password = Some(..)` → encryption; `sign` → signing.
#[tauri::command]
async fn save_plan(
    path: String,
    apps: Vec<App>,
    password: Option<String>,
    sign: bool,
) -> Result<(), String> {
    core::plan::save(Path::new(&path), &apps, password.as_deref(), sign).map_err(|e| e.to_string())
}

/// Load a `.phx` plan. If password-protected without a password — returns `needs_password`.
#[tauri::command]
async fn load_plan(path: String, password: Option<String>) -> Result<PlanInfo, String> {
    core::plan::load(Path::new(&path), password.as_deref()).map_err(|e| e.to_string())
}

/// Path to the `.phx` the app was launched with (double-click on the file).
#[tauri::command]
fn get_launch_file() -> Option<String> {
    first_phx(std::env::args().skip(1))
}

#[derive(serde::Serialize, Clone)]
struct InstallProgress {
    key: String,
    name: String,
    status: String, // "installing" | "ok" | "queued" | "failed" | "skipped"
    detail: String,
}

/// Program key — must match keyOf() on the frontend.
fn app_key(a: &App) -> String {
    format!(
        "{}|{}|{}",
        a.name,
        a.winget_id.clone().unwrap_or_default(),
        a.choco_id.clone().unwrap_or_default()
    )
}

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Control for the current reinstall (cancel all / skip current).
#[derive(Default)]
struct InstallControl {
    cancel: AtomicBool,
    skip: AtomicBool,
}

/// Cancel the whole reinstall queue.
#[tauri::command]
fn reinstall_cancel(app: tauri::AppHandle) {
    app.state::<Arc<InstallControl>>().cancel.store(true, Ordering::SeqCst);
}

/// Skip the current program (e.g. Steam stuck on a no-license dialog).
#[tauri::command]
fn reinstall_skip(app: tauri::AppHandle) {
    app.state::<Arc<InstallControl>>().skip.store(true, Ordering::SeqCst);
}

enum Wait {
    Accepted,
    Skipped,
    Cancelled,
    Timeout,
}

/// Reinstall the selected programs. Progress is streamed via `install-progress`
/// events. `dry_run = true` only shows commands, installs nothing.
///
/// Order: winget/choco first (blocking, real ok/fail), then Steam games — one by
/// one, waiting for the client to accept. The user can skip the current one
/// (reinstall_skip) or stop everything (reinstall_cancel) so a no-license game
/// doesn't block the queue.
#[tauri::command]
async fn reinstall(app: tauri::AppHandle, apps: Vec<App>, dry_run: bool) -> Result<(), String> {
    let ctrl = app.state::<Arc<InstallControl>>().inner().clone();
    ctrl.cancel.store(false, Ordering::SeqCst);
    ctrl.skip.store(false, Ordering::SeqCst);

    let emit = |key: String, name: String, status: &str, detail: String| {
        let _ = app.emit(
            "install-progress",
            InstallProgress {
                key,
                name,
                status: status.to_string(),
                detail,
            },
        );
    };

    // Steam-only goes in a separate phase; the rest are blocking package managers.
    let (steam_apps, pkg_apps): (Vec<App>, Vec<App>) = apps.into_iter().partition(|a| {
        a.winget_id.is_none() && a.choco_id.is_none() && a.steam_app_id.is_some()
    });

    // — winget / choco —
    for item in &pkg_apps {
        if ctrl.cancel.load(Ordering::SeqCst) {
            return Ok(());
        }
        let key = app_key(item);
        let Some(method) = core::install::Method::for_app(item) else {
            emit(key, item.name.clone(), "skipped", "немає winget/choco/steam id".to_string());
            continue;
        };
        emit(key.clone(), item.name.clone(), "installing", method.preview());
        if dry_run {
            emit(key, item.name.clone(), "ok", format!("(пробний) {}", method.preview()));
            continue;
        }
        match method.run().await {
            Ok(()) => emit(key, item.name.clone(), "ok", "встановлено".to_string()),
            Err(e) => emit(key, item.name.clone(), "failed", e),
        }
    }

    // — Steam — one by one, waiting for the client to accept —
    for item in &steam_apps {
        if ctrl.cancel.load(Ordering::SeqCst) {
            return Ok(());
        }
        let key = app_key(item);
        let appid = item.steam_app_id.clone().unwrap_or_default();
        let url = format!("steam://install/{appid}");

        if dry_run {
            emit(key.clone(), item.name.clone(), "installing", url.clone());
            emit(key, item.name.clone(), "ok", format!("(пробний) {url}"));
            continue;
        }
        if core::scanners::steam_is_installed(&appid) {
            emit(key, item.name.clone(), "ok", "вже встановлено в Steam".to_string());
            continue;
        }

        emit(key.clone(), item.name.clone(), "installing", "відкрито в Steam — натисни Install (або «Пропустити»)".to_string());
        if let Err(e) = open::that(&url) {
            emit(key, item.name.clone(), "failed", format!("не вдалося відкрити Steam: {e}"));
            continue;
        }

        match wait_steam_accept(&ctrl, &appid, std::time::Duration::from_secs(120)).await {
            Wait::Accepted => emit(key, item.name.clone(), "queued", "завантаження почалось у Steam".to_string()),
            Wait::Skipped => emit(key, item.name.clone(), "skipped", "пропущено вручну".to_string()),
            Wait::Timeout => emit(key, item.name.clone(), "skipped", "не підтверджено в Steam (таймаут)".to_string()),
            Wait::Cancelled => {
                emit(key, item.name.clone(), "skipped", "скасовано".to_string());
                return Ok(());
            }
        }
    }
    Ok(())
}

/// Wait until Steam accepts the install (the appmanifest appears), or the user
/// skips/cancels, or it times out.
async fn wait_steam_accept(ctrl: &InstallControl, appid: &str, timeout: std::time::Duration) -> Wait {
    let start = std::time::Instant::now();
    loop {
        if ctrl.cancel.load(Ordering::SeqCst) {
            return Wait::Cancelled;
        }
        if ctrl.skip.swap(false, Ordering::SeqCst) {
            return Wait::Skipped;
        }
        if core::scanners::steam_manifest_exists(appid) {
            return Wait::Accepted;
        }
        if start.elapsed() >= timeout {
            return Wait::Timeout;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
}

fn first_phx<I: IntoIterator<Item = String>>(args: I) -> Option<String> {
    args.into_iter().find(|a| a.to_lowercase().ends_with(".phx"))
}

/// Whether to show the first-run prompt about the `.phx` association.
#[tauri::command]
fn assoc_should_prompt() -> bool {
    #[cfg(windows)]
    {
        core::assoc::should_prompt() && !core::assoc::is_associated()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Register `.phx` → Phoenix (HKCU, no admin).
#[tauri::command]
fn assoc_associate() -> Result<(), String> {
    #[cfg(windows)]
    {
        core::assoc::associate().map_err(|e| e.to_string())
    }
    #[cfg(not(windows))]
    {
        Ok(())
    }
}

/// The user declined — don't ask again.
#[tauri::command]
fn assoc_skip() -> Result<(), String> {
    #[cfg(windows)]
    {
        core::assoc::mark_prompted().map_err(|e| e.to_string())
    }
    #[cfg(not(windows))]
    {
        Ok(())
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(Arc::new(InstallControl::default()))
        // must be the FIRST plugin: catches repeated launches
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            // second launch (double-click on .phx while a window is open):
            // raise the existing window and pass the file to the frontend
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.set_focus();
            }
            if let Some(path) = first_phx(argv.into_iter().skip(1)) {
                let _ = app.emit("open-file", path);
            }
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            scan_installed,
            save_plan,
            load_plan,
            get_launch_file,
            assoc_should_prompt,
            assoc_associate,
            assoc_skip,
            reinstall,
            reinstall_cancel,
            reinstall_skip
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

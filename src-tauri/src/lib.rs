mod core;

use core::model::App;
use core::plan::PlanInfo;
use std::path::Path;
use tauri::{Emitter, Manager};

/// Зібрати інвентар встановлених програм з усіх доступних джерел (зведений).
#[tauri::command]
async fn scan_installed() -> Result<Vec<App>, String> {
    Ok(core::scan_installed().await)
}

/// Зберегти вибрані у `.phx`. `password = Some(..)` → шифрування; `sign` → підпис.
#[tauri::command]
async fn save_plan(
    path: String,
    apps: Vec<App>,
    password: Option<String>,
    sign: bool,
) -> Result<(), String> {
    core::plan::save(Path::new(&path), &apps, password.as_deref(), sign).map_err(|e| e.to_string())
}

/// Завантажити `.phx` план. Якщо під паролем без пароля — повертає `needs_password`.
#[tauri::command]
async fn load_plan(path: String, password: Option<String>) -> Result<PlanInfo, String> {
    core::plan::load(Path::new(&path), password.as_deref()).map_err(|e| e.to_string())
}

/// Шлях до `.phx`, з яким застосунок запущено (подвійний клік по файлу).
#[tauri::command]
fn get_launch_file() -> Option<String> {
    first_phx(std::env::args().skip(1))
}

#[derive(serde::Serialize, Clone)]
struct InstallProgress {
    key: String,
    name: String,
    status: String, // "installing" | "ok" | "failed" | "skipped"
    detail: String,
}

/// Ключ програми — має збігатися з keyOf() на фронті.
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

/// Керування поточним перевстановленням (скасувати все / пропустити поточну).
#[derive(Default)]
struct InstallControl {
    cancel: AtomicBool,
    skip: AtomicBool,
}

/// Скасувати всю чергу перевстановлення.
#[tauri::command]
fn reinstall_cancel(app: tauri::AppHandle) {
    app.state::<Arc<InstallControl>>().cancel.store(true, Ordering::SeqCst);
}

/// Пропустити поточну програму (напр. Steam завис на діалозі без ліцензії).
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

/// Перевстановити вибрані програми. Прогрес стрімиться подіями
/// `install-progress`. `dry_run = true` лише показує команди, нічого не ставить.
///
/// Послідовність: спершу winget/choco (блокуючі, реальний ok/fail), потім
/// Steam-ігри — по одній, із очікуванням підтвердження в клієнті. Користувач
/// може пропустити поточну (reinstall_skip) або зупинити все (reinstall_cancel)
/// — щоб гра без ліцензії не блокувала чергу.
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

    // Steam-only — окремою фазою; решта — блокуючі менеджери.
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

    // — Steam — по одній, чекаючи прийняття клієнтом —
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

/// Чекати, поки Steam прийме встановлення (зʼявиться appmanifest), або поки
/// користувач пропустить/скасує, або таймаут.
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

/// Чи показувати першо-запускове вікно про асоціацію `.phx`.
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

/// Зареєструвати `.phx` → Phoenix (HKCU, без адмінки).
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

/// Користувач відмовився — більше не питати.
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
        // має бути ПЕРШИМ плагіном: ловить повторні запуски
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            // другий запуск (дабл-клік по .phx при відкритому вікні):
            // піднімаємо наявне вікно і передаємо файл у фронт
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

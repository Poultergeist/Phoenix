//! Скрапер Steam-ігор.
//!
//! Steam-ігри не ставляться через winget/choco — їх ставить сам клієнт за
//! **AppID** (`steam://install/<appid>`). Тут ми знаходимо встановлені ігри,
//! читаючи файли самого Steam:
//! - шлях до Steam → `HKCU\Software\Valve\Steam\SteamPath`
//! - бібліотеки → `<steam>/steamapps/libraryfolders.vdf`
//! - кожна гра → `<lib>/steamapps/appmanifest_<appid>.acf` (формат Valve KV)
//!
//! Зчитуємо `appid` + `name`. AppID кладемо в `source_id` — далі він іде у
//! `steam://install/<appid>`.

use crate::core::model::{RawApp, Source};
use crate::core::scanners::Scanner;
use async_trait::async_trait;
use std::path::{Path, PathBuf};

pub struct SteamScanner;

#[async_trait]
impl Scanner for SteamScanner {
    fn id(&self) -> &'static str {
        "steam"
    }

    fn source(&self) -> Source {
        Source::Steam
    }

    async fn is_available(&self) -> bool {
        steam_path().is_some()
    }

    async fn scan(&self) -> anyhow::Result<Vec<RawApp>> {
        tokio::task::spawn_blocking(scan_blocking).await?
    }
}

#[cfg(windows)]
fn steam_path() -> Option<PathBuf> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let key = hkcu.open_subkey(r"Software\Valve\Steam").ok()?;
    let p: String = key.get_value("SteamPath").ok()?;
    Some(PathBuf::from(p))
}

#[cfg(not(windows))]
fn steam_path() -> Option<PathBuf> {
    None
}

fn scan_blocking() -> anyhow::Result<Vec<RawApp>> {
    let Some(steam) = steam_path() else {
        return Ok(Vec::new());
    };

    let mut apps = Vec::new();
    for lib in library_paths(&steam) {
        let dir = lib.join("steamapps");
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let fname = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or_default();
            if !(fname.starts_with("appmanifest_") && fname.ends_with(".acf")) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };

            let mut appid = None;
            let mut name = None;
            for line in text.lines() {
                if appid.is_none() {
                    appid = kv_value(line, "appid");
                }
                if name.is_none() {
                    name = kv_value(line, "name");
                }
                if appid.is_some() && name.is_some() {
                    break;
                }
            }

            if let (Some(appid), Some(name)) = (appid, name) {
                let is_runtime = is_steam_runtime(&appid, &name);
                apps.push(RawApp {
                    name,
                    version: None,
                    publisher: Some("Steam".to_string()),
                    source: Source::Steam,
                    source_id: Some(appid),
                    install_location: None,
                    is_system_component: is_runtime,
                });
            }
        }
    }
    Ok(apps)
}

/// Усі бібліотеки Steam (включно з основною).
fn library_paths(steam: &Path) -> Vec<PathBuf> {
    let mut libs = vec![steam.to_path_buf()];
    let vdf = steam.join("steamapps").join("libraryfolders.vdf");
    if let Ok(text) = std::fs::read_to_string(&vdf) {
        for line in text.lines() {
            if let Some(p) = kv_value(line, "path") {
                // у vdf шляхи з подвоєними слешами
                libs.push(PathBuf::from(p.replace(r"\\", r"\")));
            }
        }
    }
    libs
}

/// Чи існує appmanifest для AppID (Steam створює його, коли користувач
/// підтвердив встановлення і почалось завантаження) — у будь-якій бібліотеці.
pub(crate) fn manifest_exists(appid: &str) -> bool {
    let Some(steam) = steam_path() else {
        return false;
    };
    library_paths(&steam).iter().any(|lib| {
        lib.join("steamapps")
            .join(format!("appmanifest_{appid}.acf"))
            .exists()
    })
}

/// `StateFlags` з appmanifest (біт `4` = повністю встановлено).
fn app_state_flags(appid: &str) -> Option<u32> {
    let steam = steam_path()?;
    for lib in library_paths(&steam) {
        let acf = lib
            .join("steamapps")
            .join(format!("appmanifest_{appid}.acf"));
        if let Ok(text) = std::fs::read_to_string(&acf) {
            for line in text.lines() {
                if let Some(v) = kv_value(line, "StateFlags") {
                    return v.parse().ok();
                }
            }
        }
    }
    None
}

/// Чи гра вже повністю встановлена.
pub(crate) fn is_installed(appid: &str) -> bool {
    app_state_flags(appid).map(|f| f & 4 != 0).unwrap_or(false)
}

/// Рантайми/редисти Steam (не ігри) — щоб позначити як системні компоненти.
fn is_steam_runtime(appid: &str, name: &str) -> bool {
    matches!(appid, "228980" | "1070560" | "1391110" | "1628350")
        || name.contains("Steamworks Common Redistributables")
        || name.starts_with("Steam Linux Runtime")
        || name.starts_with("Proton")
}

/// Витягти значення з рядка Valve KV: `"key"   "value"` → `value`.
fn kv_value(line: &str, key: &str) -> Option<String> {
    let line = line.trim();
    let needle = format!("\"{key}\"");
    let rest = line.strip_prefix(&needle)?;
    rest.split('"')
        .find(|s| !s.trim().is_empty())
        .map(|s| s.to_string())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// Запуск: `cargo test scans_steam_games -- --nocapture`.
    #[tokio::test]
    async fn scans_steam_games() {
        let s = SteamScanner;
        if !s.is_available().await {
            eprintln!("Steam не знайдено — тест пропущено");
            return;
        }
        let apps = s.scan().await.expect("steam scan ok");
        println!("\n== steam: {} ігор ==", apps.len());
        for a in apps.iter().take(20) {
            println!("- {} (appid {})", a.name, a.source_id.as_deref().unwrap_or("?"));
        }
    }
}


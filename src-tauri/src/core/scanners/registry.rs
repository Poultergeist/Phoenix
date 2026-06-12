//! Скрапер гілок `...\Uninstall` у реєстрі Windows.
//!
//! Покриває класичний desktop-софт (MSI та більшість інсталяторів). Читає три
//! місця:
//! - `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall` (64-біт)
//! - `HKLM\SOFTWARE\WOW6432Node\...\Uninstall` (32-біт на 64-біт ОС)
//! - `HKCU\...\Uninstall` (встановлене для поточного користувача)
//!
//! Читання синхронне (winreg), тому загорнуте у `spawn_blocking`, щоб не
//! блокувати async-рантайм.

use crate::core::model::{RawApp, Source};
use crate::core::scanners::Scanner;
use async_trait::async_trait;

#[cfg(windows)]
use winreg::enums::*;
#[cfg(windows)]
use winreg::RegKey;

pub struct RegistryUninstallScanner;

const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
const UNINSTALL_WOW: &str =
    r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";

#[async_trait]
impl Scanner for RegistryUninstallScanner {
    fn id(&self) -> &'static str {
        "registry"
    }

    fn source(&self) -> Source {
        Source::Registry
    }

    async fn is_available(&self) -> bool {
        cfg!(windows)
    }

    async fn scan(&self) -> anyhow::Result<Vec<RawApp>> {
        tokio::task::spawn_blocking(scan_blocking).await?
    }
}

#[cfg(windows)]
fn scan_blocking() -> anyhow::Result<Vec<RawApp>> {
    let mut apps = Vec::new();

    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);

    // (root, підшлях) для кожної з трьох локацій
    let roots: [(&RegKey, &str); 3] = [
        (&hklm, UNINSTALL),
        (&hklm, UNINSTALL_WOW),
        (&hkcu, UNINSTALL),
    ];

    for (root, path) in roots {
        // Локація може бути відсутня (напр. немає WOW6432Node) — це не помилка.
        let Ok(uninstall) = root.open_subkey(path) else {
            continue;
        };
        for entry_name in uninstall.enum_keys().flatten() {
            let Ok(entry) = uninstall.open_subkey(&entry_name) else {
                continue;
            };
            if let Some(app) = parse_entry(&entry, &entry_name) {
                apps.push(app);
            }
        }
    }

    Ok(apps)
}

/// На не-Windows платформах скрапер просто не дає записів (для крос-компіляції/CI).
#[cfg(not(windows))]
fn scan_blocking() -> anyhow::Result<Vec<RawApp>> {
    Ok(Vec::new())
}

#[cfg(windows)]
fn parse_entry(entry: &RegKey, entry_name: &str) -> Option<RawApp> {
    // Без DisplayName запис не показуємо — це або сміття, або службовий ключ.
    let name: String = entry.get_value("DisplayName").ok()?;
    let name = name.trim().to_string();
    if name.is_empty() {
        return None;
    }

    let version: Option<String> = entry.get_value("DisplayVersion").ok();
    let publisher: Option<String> = entry.get_value("Publisher").ok();
    let install_location: Option<String> = entry
        .get_value::<String, _>("InstallLocation")
        .ok()
        .filter(|s| !s.trim().is_empty());

    Some(RawApp {
        name,
        version,
        publisher,
        source: Source::Registry,
        // Ключ реєстру часто == ProductCode (GUID) для MSI; беремо як source_id.
        source_id: Some(entry_name.to_string()),
        install_location,
        is_system_component: is_system_component(entry),
    })
}

/// Евристика «це системний компонент / оновлення, а не юзерська прога».
///
/// Такі записи (VC++ Redist, оновлення безпеки, дочірні патчі) ми не хочемо
/// перевстановлювати окремо — їх підтягнуть самі програми або сама ОС.
#[cfg(windows)]
fn is_system_component(entry: &RegKey) -> bool {
    // SystemComponent = 1 → прихований системний запис.
    if entry.get_value::<u32, _>("SystemComponent").unwrap_or(0) == 1 {
        return true;
    }
    // ReleaseType = "Update"/"Security Update"/"Hotfix" → це патч.
    if let Ok(rt) = entry.get_value::<String, _>("ReleaseType") {
        let rt = rt.to_ascii_lowercase();
        if rt.contains("update") || rt.contains("hotfix") {
            return true;
        }
    }
    // ParentKeyName/ParentDisplayName → дочірній запис (патч до іншої проги).
    if entry.get_value::<String, _>("ParentKeyName").is_ok()
        || entry.get_value::<String, _>("ParentDisplayName").is_ok()
    {
        return true;
    }
    false
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// Інтеграційний тест проти живого реєстру цієї машини: запускати з
    /// `cargo test scans_live_registry -- --nocapture`, щоб побачити вибірку.
    #[test]
    fn scans_live_registry() {
        let apps = scan_blocking().expect("registry scan should succeed");
        let total = apps.len();
        let user = apps.iter().filter(|a| !a.is_system_component).count();
        println!("\n== registry scan: {total} entries ({user} user-facing) ==");
        for a in apps.iter().filter(|a| !a.is_system_component).take(15) {
            println!(
                "- {} {} [{}]",
                a.name,
                a.version.as_deref().unwrap_or("?"),
                a.publisher.as_deref().unwrap_or("?")
            );
        }
        assert!(total > 0, "expected at least one installed program");
    }
}

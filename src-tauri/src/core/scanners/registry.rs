//! Scanner for the Windows registry `...\Uninstall` keys.
//!
//! Covers classic desktop software (MSI and most installers). Reads three
//! locations:
//! - `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall` (64-bit)
//! - `HKLM\SOFTWARE\WOW6432Node\...\Uninstall` (32-bit on a 64-bit OS)
//! - `HKCU\...\Uninstall` (installed for the current user)
//!
//! Reading is synchronous (winreg), so it is wrapped in `spawn_blocking` to
//! avoid blocking the async runtime.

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

    // (root, subpath) for each of the three locations
    let roots: [(&RegKey, &str); 3] = [
        (&hklm, UNINSTALL),
        (&hklm, UNINSTALL_WOW),
        (&hkcu, UNINSTALL),
    ];

    for (root, path) in roots {
        // A location may be missing (e.g. no WOW6432Node) — that is not an error.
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

/// On non-Windows platforms the scanner yields nothing (for cross-compile/CI).
#[cfg(not(windows))]
fn scan_blocking() -> anyhow::Result<Vec<RawApp>> {
    Ok(Vec::new())
}

#[cfg(windows)]
fn parse_entry(entry: &RegKey, entry_name: &str) -> Option<RawApp> {
    // No DisplayName → don't show it: either junk or a service key.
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
        // The registry key is often the ProductCode (GUID) for MSI; use it as source_id.
        source_id: Some(entry_name.to_string()),
        install_location,
        is_system_component: is_system_component(entry),
    })
}

/// Heuristic for "this is a system component / update, not a user app".
///
/// Such entries (VC++ Redist, security updates, child patches) should not be
/// reinstalled separately — apps or the OS itself pull them in.
#[cfg(windows)]
fn is_system_component(entry: &RegKey) -> bool {
    // SystemComponent = 1 → hidden system entry.
    if entry.get_value::<u32, _>("SystemComponent").unwrap_or(0) == 1 {
        return true;
    }
    // ReleaseType = "Update"/"Security Update"/"Hotfix" → it's a patch.
    if let Ok(rt) = entry.get_value::<String, _>("ReleaseType") {
        let rt = rt.to_ascii_lowercase();
        if rt.contains("update") || rt.contains("hotfix") {
            return true;
        }
    }
    // ParentKeyName/ParentDisplayName → a child entry (patch for another app).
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

    /// Integration test against this machine's live registry: run with
    /// `cargo test scans_live_registry -- --nocapture` to see a sample.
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

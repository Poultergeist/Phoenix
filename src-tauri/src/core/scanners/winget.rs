//! winget scanner.
//!
//! `winget export` produces JSON (schema 2.0) with exact `PackageIdentifier`s —
//! the best source of **portable** ids for the transfer plan. Only packages
//! winget can find in its sources are exported; the rest (e.g. Telegram from
//! its own installer) are picked up by the registry scanner.

use crate::core::model::{RawApp, Source};
use crate::core::scanners::Scanner;
use async_trait::async_trait;
use serde::Deserialize;

pub struct WingetScanner;

#[derive(Deserialize)]
struct Export {
    #[serde(rename = "Sources", default)]
    sources: Vec<ExportSource>,
}

#[derive(Deserialize)]
struct ExportSource {
    #[serde(rename = "Packages", default)]
    packages: Vec<ExportPkg>,
}

#[derive(Deserialize)]
struct ExportPkg {
    #[serde(rename = "PackageIdentifier")]
    id: String,
    #[serde(rename = "Version")]
    version: Option<String>,
}

#[async_trait]
impl Scanner for WingetScanner {
    fn id(&self) -> &'static str {
        "winget"
    }

    fn source(&self) -> Source {
        Source::Winget
    }

    async fn is_available(&self) -> bool {
        tool_exists("winget").await
    }

    async fn scan(&self) -> anyhow::Result<Vec<RawApp>> {
        let path =
            std::env::temp_dir().join(format!("phoenix_winget_{}.json", std::process::id()));
        let path_str = path.to_string_lossy().to_string();

        let output = tokio::process::Command::new("winget")
            .args([
                "export",
                "-o",
                &path_str,
                "--include-versions",
                "--accept-source-agreements",
            ])
            .output()
            .await?;

        // winget returns non-zero even when some packages are "not available
        // from any source" — the file is still valid, so don't fail outright.
        if !output.status.success() {
            tracing::warn!(
                code = ?output.status.code(),
                "winget export returned non-zero (often fine: some packages are out of sources)"
            );
        }

        let bytes = tokio::fs::read(&path)
            .await
            .map_err(|e| anyhow::anyhow!("failed to read winget export ({path_str}): {e}"))?;
        let _ = tokio::fs::remove_file(&path).await; // clean up the temp file

        let text = strip_bom(&bytes);
        let export: Export = serde_json::from_str(text)?;

        let apps = export
            .sources
            .into_iter()
            .flat_map(|s| s.packages)
            .map(|pkg| RawApp {
                name: pkg.id.clone(),
                version: normalize_version(pkg.version),
                publisher: None,
                source: Source::Winget,
                source_id: Some(pkg.id),
                install_location: None,
                is_system_component: false,
            })
            .collect();

        Ok(apps)
    }
}

/// winget writes "Unknown" instead of a version when it can't determine one.
fn normalize_version(v: Option<String>) -> Option<String> {
    v.filter(|s| !s.trim().is_empty() && !s.eq_ignore_ascii_case("unknown"))
}

fn strip_bom(bytes: &[u8]) -> &str {
    let s = std::str::from_utf8(bytes).unwrap_or("");
    s.strip_prefix('\u{feff}').unwrap_or(s)
}

/// Whether an executable exists in PATH (via `where` on Windows).
pub(crate) async fn tool_exists(name: &str) -> bool {
    #[cfg(windows)]
    {
        tokio::process::Command::new("where")
            .arg(name)
            .output()
            .await
            .map(|o| o.status.success())
            .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        let _ = name;
        false
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// Run: `cargo test scans_winget_export -- --nocapture`.
    #[tokio::test]
    async fn scans_winget_export() {
        let s = WingetScanner;
        if !s.is_available().await {
            eprintln!("winget unavailable — test skipped");
            return;
        }
        let apps = s.scan().await.expect("winget scan should succeed");
        println!("\n== winget: {} packages ==", apps.len());
        for a in apps.iter().take(15) {
            println!(
                "- {} {}",
                a.source_id.as_deref().unwrap_or("?"),
                a.version.as_deref().unwrap_or("(version unknown)")
            );
        }
        assert!(!apps.is_empty(), "expected at least one winget package");
    }
}

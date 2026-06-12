//! Скрапер Chocolatey.
//!
//! `choco list --limit-output` дає по рядку `id|version` без шапки/підвалу.
//! choco 2.x за замовчуванням показує локально встановлені пакети.
//!
//! Серед них чимало інфраструктури/рантаймів (сам `chocolatey`, `*.extension`,
//! `KB*`-апдейти, `vcredist*`), які позначаємо як системні компоненти —
//! фільтрувати чи ні вирішує користувач у UI.

use crate::core::model::{RawApp, Source};
use crate::core::scanners::winget::tool_exists;
use crate::core::scanners::Scanner;
use async_trait::async_trait;

pub struct ChocoScanner;

#[async_trait]
impl Scanner for ChocoScanner {
    fn id(&self) -> &'static str {
        "choco"
    }

    fn source(&self) -> Source {
        Source::Choco
    }

    async fn is_available(&self) -> bool {
        tool_exists("choco").await
    }

    async fn scan(&self) -> anyhow::Result<Vec<RawApp>> {
        let output = tokio::process::Command::new("choco")
            .args(["list", "--limit-output"])
            .output()
            .await?;

        let stdout = String::from_utf8_lossy(&output.stdout);
        if stdout.trim().is_empty() && !output.status.success() {
            anyhow::bail!("choco list завершився помилкою (code {:?})", output.status.code());
        }

        let apps = stdout.lines().filter_map(parse_line).collect();
        Ok(apps)
    }
}

fn parse_line(line: &str) -> Option<RawApp> {
    let line = line.trim();
    let (id, version) = line.split_once('|')?;
    let id = id.trim();
    if id.is_empty() {
        return None;
    }
    let version = version.trim();
    Some(RawApp {
        name: id.to_string(),
        version: (!version.is_empty()).then(|| version.to_string()),
        publisher: None,
        source: Source::Choco,
        source_id: Some(id.to_string()),
        install_location: None,
        is_system_component: is_choco_noise(id),
    })
}

/// Евристика «це інфраструктура/рантайм choco, а не прикладна програма».
fn is_choco_noise(id: &str) -> bool {
    let l = id.to_ascii_lowercase();
    if l == "chocolatey" || l == "visualstudio-installer" {
        return true;
    }
    if l.starts_with("chocolatey-") || l.ends_with(".extension") || l.contains("-workload") {
        return true;
    }
    if l.starts_with("vcredist") || l.starts_with("dotnetfx") {
        return true;
    }
    // KB-оновлення Windows: "kb" + лише цифри.
    if let Some(rest) = l.strip_prefix("kb") {
        if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
            return true;
        }
    }
    false
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// Запуск: `cargo test scans_choco_list -- --nocapture`.
    #[tokio::test]
    async fn scans_choco_list() {
        let s = ChocoScanner;
        if !s.is_available().await {
            eprintln!("choco недоступний — тест пропущено");
            return;
        }
        let apps = s.scan().await.expect("choco scan should succeed");
        let user = apps.iter().filter(|a| !a.is_system_component).count();
        println!("\n== choco: {} пакетів ({user} прикладних) ==", apps.len());
        for a in &apps {
            println!(
                "- {} {} {}",
                a.source_id.as_deref().unwrap_or("?"),
                a.version.as_deref().unwrap_or("?"),
                if a.is_system_component { "[sys]" } else { "" }
            );
        }
        assert!(!apps.is_empty(), "очікували хоча б один choco-пакет");
    }
}

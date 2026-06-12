//! Phoenix core: data model, scanning strategies, inventory merge.

#[cfg(windows)]
pub mod assoc;
pub mod install;
pub mod merge;
pub mod model;
pub mod plan;
pub mod scanners;
pub mod sign;

use model::App;
use scanners::ScannerRegistry;

/// Run all available scanners and merge the result into machine-independent [`App`]s.
pub async fn scan_installed() -> Vec<App> {
    let registry = ScannerRegistry::with_defaults();
    let raws = registry
        .scan_all()
        .await
        .into_iter()
        .filter_map(|outcome| outcome.result.ok())
        .flatten()
        .collect();
    merge::merge(raws)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// Full run against the live system: `cargo test merge_live_system -- --nocapture`.
    #[tokio::test]
    async fn merge_live_system() {
        let apps = scan_installed().await;
        let with_winget = apps.iter().filter(|a| a.winget_id.is_some()).count();
        let with_choco = apps.iter().filter(|a| a.choco_id.is_some()).count();
        let multi = apps.iter().filter(|a| a.sources.len() > 1).count();
        let user = apps.iter().filter(|a| !a.is_system_component).count();

        println!("\n== merge: {} unique ({user} user-facing) ==", apps.len());
        println!("   with winget_id: {with_winget} · with choco_id: {with_choco} · multi-source: {multi}");
        println!("   --- multi-source examples ---");
        for a in apps.iter().filter(|a| a.sources.len() > 1).take(20) {
            println!(
                "   {} | winget={:?} choco={:?} {:?}",
                a.name, a.winget_id, a.choco_id, a.sources
            );
        }
        assert!(!apps.is_empty());
    }
}

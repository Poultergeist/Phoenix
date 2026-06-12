//! Scanning strategies and their registry.
//!
//! Each program source (registry, winget, choco, …) implements [`Scanner`].
//! [`ScannerRegistry`] holds a set of strategies and runs them all, skipping
//! unavailable ones (e.g. choco not installed) and not failing if one errors.
//!
//! Registration is manual for now ([`ScannerRegistry::with_defaults`]). Later
//! this can move to auto-registration (the `inventory`/`linkme` crate) so
//! strategies register without editing this list.

mod registry;
mod winget;
mod choco;
mod steam;

pub use registry::RegistryUninstallScanner;
pub use winget::WingetScanner;
pub use choco::ChocoScanner;
pub use steam::SteamScanner;
pub(crate) use steam::{is_installed as steam_is_installed, manifest_exists as steam_manifest_exists};

use crate::core::model::{RawApp, Source};
use async_trait::async_trait;

/// Common interface for all inventory sources.
///
/// Intentionally object-safe (no generic methods) so we can hold `Box<dyn Scanner>`.
#[async_trait]
pub trait Scanner: Send + Sync {
    /// Stable machine identifier of the strategy, e.g. `"registry"`.
    fn id(&self) -> &'static str;

    /// Which source this strategy produces.
    fn source(&self) -> Source;

    /// Whether the strategy is available on this machine (required tool present, etc.).
    async fn is_available(&self) -> bool;

    /// Collect raw records. An error here fails only this strategy, not the whole scan.
    async fn scan(&self) -> anyhow::Result<Vec<RawApp>>;
}

/// Result of a single scanner within an overall scan.
#[derive(Debug)]
pub struct ScanOutcome {
    pub scanner_id: &'static str,
    pub source: Source,
    pub result: anyhow::Result<Vec<RawApp>>,
}

/// Set of registered strategies.
pub struct ScannerRegistry {
    scanners: Vec<Box<dyn Scanner>>,
}

impl ScannerRegistry {
    pub fn new() -> Self {
        Self { scanners: Vec::new() }
    }

    pub fn register(&mut self, scanner: Box<dyn Scanner>) {
        self.scanners.push(scanner);
    }

    /// Registry with the default set of strategies.
    pub fn with_defaults() -> Self {
        let mut r = Self::new();
        r.register(Box::new(RegistryUninstallScanner));
        r.register(Box::new(WingetScanner));
        r.register(Box::new(ChocoScanner));
        r.register(Box::new(SteamScanner));
        r
    }

    /// Run all available strategies. Unavailable ones are skipped; per-strategy
    /// errors are returned in their [`ScanOutcome`] rather than aborting.
    pub async fn scan_all(&self) -> Vec<ScanOutcome> {
        let mut outcomes = Vec::with_capacity(self.scanners.len());
        for scanner in &self.scanners {
            if !scanner.is_available().await {
                tracing::info!(scanner = scanner.id(), "skip: unavailable");
                continue;
            }
            tracing::info!(scanner = scanner.id(), "scanning");
            let result = scanner.scan().await;
            if let Err(e) = &result {
                tracing::warn!(scanner = scanner.id(), error = %e, "scan failed");
            }
            outcomes.push(ScanOutcome {
                scanner_id: scanner.id(),
                source: scanner.source(),
                result,
            });
        }
        outcomes
    }
}

impl Default for ScannerRegistry {
    fn default() -> Self {
        Self::with_defaults()
    }
}

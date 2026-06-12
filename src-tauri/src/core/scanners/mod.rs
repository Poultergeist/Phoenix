//! Стратегії сканування + їхній реєстр.
//!
//! Кожне джерело програм (реєстр, winget, choco, …) реалізує [`Scanner`].
//! [`ScannerRegistry`] тримає набір стратегій і запускає їх усі, пропускаючи
//! недоступні (напр. choco не встановлено) і не падаючи через помилку однієї.
//!
//! Поки що реєстрація ручна ([`ScannerRegistry::with_defaults`]). Пізніше можна
//! перейти на авто-реєстрацію (crate `inventory`/`linkme`), щоб стратегії
//! додавались без редагування цього списку.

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

/// Спільний інтерфейс для всіх джерел інвентаря.
///
/// Object-safe навмисно (без generic-методів), щоб тримати `Box<dyn Scanner>`.
#[async_trait]
pub trait Scanner: Send + Sync {
    /// Стабільний машинний ідентифікатор стратегії, напр. `"registry"`.
    fn id(&self) -> &'static str;

    /// Яке джерело породжує ця стратегія.
    fn source(&self) -> Source;

    /// Чи доступна стратегія на цій машині (є потрібний інструмент тощо).
    async fn is_available(&self) -> bool;

    /// Зібрати сирі записи. Помилка тут не валить увесь скан — лише цю стратегію.
    async fn scan(&self) -> anyhow::Result<Vec<RawApp>>;
}

/// Результат одного скрапера в межах загального скану.
#[derive(Debug)]
pub struct ScanOutcome {
    pub scanner_id: &'static str,
    pub source: Source,
    pub result: anyhow::Result<Vec<RawApp>>,
}

/// Набір зареєстрованих стратегій.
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

    /// Реєстр зі стандартним набором стратегій.
    pub fn with_defaults() -> Self {
        let mut r = Self::new();
        r.register(Box::new(RegistryUninstallScanner));
        r.register(Box::new(WingetScanner));
        r.register(Box::new(ChocoScanner));
        r.register(Box::new(SteamScanner));
        r
    }

    /// Запустити всі доступні стратегії. Недоступні пропускаються, помилки
    /// окремих стратегій повертаються в їхньому [`ScanOutcome`], а не перериванням.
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

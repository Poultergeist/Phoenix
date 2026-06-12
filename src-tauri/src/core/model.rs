//! Дані про програми.
//!
//! Два рівні навмисно розділені:
//! - [`RawApp`] — сирий вихід окремого скрапера. Прив'язаний до конкретної
//!   машини (шляхи встановлення, GUID-и реєстру). Не годиться для переносу.
//! - [`App`] — дедупнутий, машинно-НЕзалежний запис для плану `.phoenix`.
//!   Тримається на портативних ідентифікаторах (winget/choco id), щоб план
//!   можна було розгорнути на іншому компі.

use serde::{Deserialize, Serialize};

/// Джерело, з якого знайдено програму.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// Гілки `...\Uninstall` у реєстрі.
    Registry,
    Winget,
    Choco,
    Scoop,
    /// UWP / Microsoft Store.
    Uwp,
    /// Steam (встановлюється самим клієнтом за AppID).
    Steam,
}

/// Сирий запис від одного скрапера (специфіка конкретної машини).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RawApp {
    pub name: String,
    pub version: Option<String>,
    pub publisher: Option<String>,
    pub source: Source,
    /// Ідентифікатор у термінах джерела: winget id, choco id або
    /// ключ реєстру. Саме він робить запис придатним для перевстановлення.
    pub source_id: Option<String>,
    /// Шлях встановлення — машинно-специфічний, у план НЕ потрапляє.
    pub install_location: Option<String>,
    /// `true` для системних компонентів (VC++ Redist, оновлення, драйвери),
    /// які перевстановлювати окремо не треба. Скрапер лише позначає —
    /// рішення фільтрувати приймає рівень вище / користувач.
    pub is_system_component: bool,
}

/// Машинно-незалежний запис для плану перенесення.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct App {
    pub name: String,
    pub publisher: Option<String>,
    pub version: Option<String>,
    /// Портативні ID для перевстановлення на будь-якому компі.
    pub winget_id: Option<String>,
    pub choco_id: Option<String>,
    /// Steam AppID — для `steam://install/<id>`.
    pub steam_app_id: Option<String>,
    /// Де саме цю прогу було видно під час скану (для діагностики).
    pub sources: Vec<Source>,
    /// Системний компонент/рантайм — true, якщо хоч одне джерело так вважає.
    pub is_system_component: bool,
}

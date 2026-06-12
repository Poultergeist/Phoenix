//! Application data.
//!
//! Two levels are intentionally kept separate:
//! - [`RawApp`] — raw output of a single scanner. Tied to a specific machine
//!   (install paths, registry GUIDs). Not suitable for transfer.
//! - [`App`] — deduplicated, machine-INDEPENDENT record for the `.phx` plan.
//!   Built on portable identifiers (winget/choco id) so the plan can be
//!   deployed on another machine.

use serde::{Deserialize, Serialize};

/// Source a program was discovered from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// `...\Uninstall` registry keys.
    Registry,
    Winget,
    Choco,
    Scoop,
    /// UWP / Microsoft Store.
    Uwp,
    /// Steam (installed by the client itself, by AppID).
    Steam,
}

/// Raw record from a single scanner (specific to this machine).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RawApp {
    pub name: String,
    pub version: Option<String>,
    pub publisher: Option<String>,
    pub source: Source,
    /// Identifier in the source's terms: winget id, choco id, or a registry
    /// key. This is what makes the record reinstallable.
    pub source_id: Option<String>,
    /// Install path — machine-specific, NOT included in the plan.
    pub install_location: Option<String>,
    /// `true` for system components (VC++ Redist, updates, drivers) that should
    /// not be reinstalled separately. The scanner only flags them — the
    /// decision to filter is taken higher up / by the user.
    pub is_system_component: bool,
}

/// Machine-independent record for the transfer plan.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct App {
    pub name: String,
    pub publisher: Option<String>,
    pub version: Option<String>,
    /// Portable IDs for reinstalling on any machine.
    pub winget_id: Option<String>,
    pub choco_id: Option<String>,
    /// Steam AppID — for `steam://install/<id>`.
    pub steam_app_id: Option<String>,
    /// Where this program was seen during the scan (for diagnostics).
    pub sources: Vec<Source>,
    /// System component/runtime — true if any source considers it so.
    pub is_system_component: bool,
}

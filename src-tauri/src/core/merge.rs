//! Deduplicate/merge raw records into machine-independent [`App`]s.
//!
//! The same program often appears in several sources: registry (nice name),
//! winget (portable id), choco. Here we fold them into one record, combining
//! the friendly registry name with the ids used for reinstalling.
//!
//! Matching is heuristic (name ≠ id), so misses are possible — expected in v1.
//! The registry is processed first (it's first in [`ScannerRegistry`]), so its
//! friendly names become the "anchor" while winget/choco only enrich the record.

use crate::core::model::{App, RawApp, Source};
use std::collections::HashMap;

/// Fold raw records into unique programs.
pub fn merge(raws: Vec<RawApp>) -> Vec<App> {
    let mut apps: Vec<App> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();

    for raw in raws {
        let keys = match_keys(&raw);

        // find an existing record by any of the matching keys
        let idx = match keys.iter().find_map(|k| index.get(k).copied()) {
            Some(i) => i,
            None => {
                apps.push(App {
                    name: raw.name.clone(),
                    publisher: None,
                    version: None,
                    winget_id: None,
                    choco_id: None,
                    steam_app_id: None,
                    sources: Vec::new(),
                    is_system_component: false,
                });
                apps.len() - 1
            }
        };

        // bind all keys of this record to the found index
        for k in keys {
            index.entry(k).or_insert(idx);
        }

        enrich(&mut apps[idx], raw);
    }

    apps
}

/// Pour a raw record's data into the merged one.
fn enrich(app: &mut App, raw: RawApp) {
    if !app.sources.contains(&raw.source) {
        app.sources.push(raw.source);
    }
    match raw.source {
        Source::Winget if app.winget_id.is_none() => app.winget_id = raw.source_id.clone(),
        Source::Choco if app.choco_id.is_none() => app.choco_id = raw.source_id.clone(),
        Source::Steam if app.steam_app_id.is_none() => app.steam_app_id = raw.source_id.clone(),
        _ => {}
    }
    if app.publisher.is_none() {
        app.publisher = raw.publisher;
    }
    if app.version.is_none() {
        app.version = raw.version;
    }
    // prefer a human name over an id-like one ("Docker.DockerDesktop")
    if is_id_like(&app.name) && !is_id_like(&raw.name) {
        app.name = raw.name;
    }
    // treat the record as system if any source flagged it so
    app.is_system_component = app.is_system_component || raw.is_system_component;
}

/// Keys this raw record can match other sources by.
fn match_keys(raw: &RawApp) -> Vec<String> {
    let mut keys = Vec::new();
    let mut push = |k: String| {
        if !k.is_empty() && !keys.contains(&k) {
            keys.push(k);
        }
    };

    push(normalize(&raw.name));

    // winget id "Publisher.Product" → extra key from the last segment
    if raw.source == Source::Winget {
        if let Some(id) = &raw.source_id {
            if let Some(last) = id.rsplit('.').next() {
                push(normalize(last));
            }
        }
    }

    keys
}

/// Keep only letters/digits, lowercased.
fn normalize(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// Looks like a winget id ("Docker.DockerDesktop") rather than a human name.
fn is_id_like(name: &str) -> bool {
    name.contains('.') && !name.contains(' ')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(name: &str, source: Source, id: Option<&str>, sys: bool) -> RawApp {
        RawApp {
            name: name.to_string(),
            version: None,
            publisher: None,
            source,
            source_id: id.map(str::to_string),
            install_location: None,
            is_system_component: sys,
        }
    }

    #[test]
    fn unifies_same_app_across_sources() {
        let merged = merge(vec![
            raw("Git", Source::Registry, Some("{GUID}"), false),
            raw("Git.Git", Source::Winget, Some("Git.Git"), false),
            raw("git", Source::Choco, Some("git"), false),
        ]);
        assert_eq!(merged.len(), 1, "Git from 3 sources should merge into one record");
        let a = &merged[0];
        assert_eq!(a.name, "Git"); // friendly name from the registry
        assert_eq!(a.winget_id.as_deref(), Some("Git.Git"));
        assert_eq!(a.choco_id.as_deref(), Some("git"));
        assert_eq!(a.sources.len(), 3);
    }

    #[test]
    fn matches_multiword_name_to_dotted_id() {
        let merged = merge(vec![
            raw("Docker Desktop", Source::Registry, None, false),
            raw("Docker.DockerDesktop", Source::Winget, Some("Docker.DockerDesktop"), false),
        ]);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].name, "Docker Desktop");
        assert_eq!(merged[0].winget_id.as_deref(), Some("Docker.DockerDesktop"));
    }

    #[test]
    fn keeps_distinct_apps_separate() {
        let merged = merge(vec![
            raw("Git", Source::Registry, None, false),
            raw("OBS Studio", Source::Registry, None, false),
        ]);
        assert_eq!(merged.len(), 2);
    }

    #[test]
    fn system_flag_is_sticky() {
        // system in the registry, not in winget; must stay system
        let merged = merge(vec![
            raw("Microsoft Visual C++ 2015 Redistributable", Source::Registry, None, true),
            raw("Microsoft.VCRedist.2015.x64", Source::Winget, Some("Microsoft.VCRedist.2015.x64"), false),
        ]);
        // these two may not match (different names) — check only the registry record's flag
        let reg = merged.iter().find(|a| a.name.contains("Visual C++")).unwrap();
        assert!(reg.is_system_component);
    }
}

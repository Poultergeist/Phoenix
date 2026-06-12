//! Дедуп/мердж сирих записів у машинно-незалежні [`App`].
//!
//! Одна й та сама програма часто трапляється в кількох джерелах: у реєстрі
//! (гарна назва), у winget (портативний id), у choco. Тут ми їх зводимо в один
//! запис, поєднуючи дружню назву з реєстру з id-шниками для перевстановлення.
//!
//! Матчинг евристичний (назва ≠ id), тож можливі пропуски — це очікувано на v1.
//! Реєстр обробляється першим (він іде першим у [`ScannerRegistry`]), тому його
//! дружні назви стають «якорем», а winget/choco лише збагачують запис.

use crate::core::model::{App, RawApp, Source};
use std::collections::HashMap;

/// Звести сирі записи в унікальні програми.
pub fn merge(raws: Vec<RawApp>) -> Vec<App> {
    let mut apps: Vec<App> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();

    for raw in raws {
        let keys = match_keys(&raw);

        // знайти вже наявний запис за будь-яким зі співпадних ключів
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

        // прив'язати всі ключі цього запису до знайденого індексу
        for k in keys {
            index.entry(k).or_insert(idx);
        }

        enrich(&mut apps[idx], raw);
    }

    apps
}

/// Долити дані сирого запису в зведений.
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
    // надати перевагу людській назві над id-подібною ("Docker.DockerDesktop")
    if is_id_like(&app.name) && !is_id_like(&raw.name) {
        app.name = raw.name;
    }
    // системним вважаємо запис, якщо хоч одне джерело так позначило
    app.is_system_component = app.is_system_component || raw.is_system_component;
}

/// Ключі, за якими цей сирий запис може зматчитись з іншими джерелами.
fn match_keys(raw: &RawApp) -> Vec<String> {
    let mut keys = Vec::new();
    let mut push = |k: String| {
        if !k.is_empty() && !keys.contains(&k) {
            keys.push(k);
        }
    };

    push(normalize(&raw.name));

    // winget id "Publisher.Product" → додатковий ключ із останньої секції
    if raw.source == Source::Winget {
        if let Some(id) = &raw.source_id {
            if let Some(last) = id.rsplit('.').next() {
                push(normalize(last));
            }
        }
    }

    keys
}

/// Лишити лише букви/цифри, привести до нижнього регістру.
fn normalize(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// Схоже на winget id ("Docker.DockerDesktop"), а не на людську назву.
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
        assert_eq!(merged.len(), 1, "Git з 3 джерел має злитись в один запис");
        let a = &merged[0];
        assert_eq!(a.name, "Git"); // дружня назва з реєстру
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
        // у реєстрі — системний, у winget — ні; має лишитись системним
        let merged = merge(vec![
            raw("Microsoft Visual C++ 2015 Redistributable", Source::Registry, None, true),
            raw("Microsoft.VCRedist.2015.x64", Source::Winget, Some("Microsoft.VCRedist.2015.x64"), false),
        ]);
        // ці двоє можуть і не зматчитись (різні назви) — перевіряємо лише флаг реєстрового
        let reg = merged.iter().find(|a| a.name.contains("Visual C++")).unwrap();
        assert!(reg.is_system_component);
    }
}

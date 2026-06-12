//! Program reinstall — dispatch by source.
//!
//! Each program is installed "its own way":
//! - winget → `winget install --id <id> -e --silent ...`
//! - choco  → `choco install <id> -y`
//! - Steam  → open `steam://install/<appid>` (later: Epic, GOG …)
//!
//! A program with no portable id (registry-only, e.g. Telegram) can't be
//! installed automatically — we return `None`, and the UI marks it as skipped.

use crate::core::model::App;

/// Install method for a specific program.
pub enum Method {
    Winget(String),
    Choco(String),
    /// Steam game by AppID → `steam://install/<id>` (the Steam client installs it).
    Steam(String),
}

impl Method {
    /// Pick the method: winget (exact ids) → choco → Steam.
    pub fn for_app(app: &App) -> Option<Method> {
        if let Some(id) = &app.winget_id {
            return Some(Method::Winget(id.clone()));
        }
        if let Some(id) = &app.choco_id {
            return Some(Method::Choco(id.clone()));
        }
        if let Some(id) = &app.steam_app_id {
            return Some(Method::Steam(id.clone()));
        }
        None
    }

    /// Command text — for preview and dry-run.
    pub fn preview(&self) -> String {
        match self {
            Method::Winget(id) => format!(
                "winget install --id {id} -e --silent --accept-package-agreements --accept-source-agreements"
            ),
            Method::Choco(id) => format!("choco install {id} -y"),
            Method::Steam(id) => format!("steam://install/{id}"),
        }
    }

    /// Actually run the install.
    pub async fn run(&self) -> Result<(), String> {
        // Steam: open the protocol — the client queues the download itself.
        if let Method::Steam(id) = self {
            return open::that(format!("steam://install/{id}"))
                .map_err(|e| format!("failed to open Steam: {e}"));
        }

        let (prog, args): (&str, Vec<&str>) = match self {
            Method::Winget(id) => (
                "winget",
                vec![
                    "install",
                    "--id",
                    id,
                    "-e",
                    "--silent",
                    "--accept-package-agreements",
                    "--accept-source-agreements",
                ],
            ),
            Method::Choco(id) => ("choco", vec!["install", id, "-y"]),
            Method::Steam(_) => unreachable!("Steam handled above"),
        };

        let out = tokio::process::Command::new(prog)
            .args(&args)
            .output()
            .await
            .map_err(|e| format!("failed to launch {prog}: {e}"))?;

        if out.status.success() {
            return Ok(());
        }

        let stderr = String::from_utf8_lossy(&out.stderr);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let msg = if !stderr.trim().is_empty() {
            stderr
        } else {
            stdout
        };
        Err(format!("code {:?}: {}", out.status.code(), tail(&msg, 300)))
    }
}

/// Last `n` characters (trims long installer output).
fn tail(s: &str, n: usize) -> String {
    let t = s.trim();
    let count = t.chars().count();
    if count <= n {
        t.to_string()
    } else {
        t.chars().skip(count - n).collect()
    }
}

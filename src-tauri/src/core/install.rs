//! Перевстановлення програм — диспетчер за джерелом.
//!
//! Кожна прога ставиться «своїм» способом:
//! - winget → `winget install --id <id> -e --silent ...`
//! - choco  → `choco install <id> -y`
//! - (надалі) Steam → відкрити `steam://install/<appid>`, Epic, GOG …
//!
//! Прога без жодного портативного id (лише в реєстрі, напр. Telegram чи
//! Steam-гра поки що) автоматично не ставиться — повертаємо `None`, а UI
//! позначає її як пропущену.

use crate::core::model::App;

/// Спосіб встановлення конкретної програми.
pub enum Method {
    Winget(String),
    Choco(String),
    /// Steam-гра за AppID → `steam://install/<id>` (ставить клієнт Steam).
    Steam(String),
}

impl Method {
    /// Обрати спосіб: пріоритет winget (точні id) → choco → Steam.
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

    /// Текст команди — для прев'ю та пробного запуску.
    pub fn preview(&self) -> String {
        match self {
            Method::Winget(id) => format!(
                "winget install --id {id} -e --silent --accept-package-agreements --accept-source-agreements"
            ),
            Method::Choco(id) => format!("choco install {id} -y"),
            Method::Steam(id) => format!("steam://install/{id}"),
        }
    }

    /// Реально запустити встановлення.
    pub async fn run(&self) -> Result<(), String> {
        // Steam: відкриваємо протокол — клієнт сам ставить гру в чергу.
        if let Method::Steam(id) = self {
            return open::that(format!("steam://install/{id}"))
                .map_err(|e| format!("не вдалося відкрити Steam: {e}"));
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
            Method::Steam(_) => unreachable!("Steam оброблено вище"),
        };

        let out = tokio::process::Command::new(prog)
            .args(&args)
            .output()
            .await
            .map_err(|e| format!("не вдалося запустити {prog}: {e}"))?;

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
        Err(format!("код {:?}: {}", out.status.code(), tail(&msg, 300)))
    }
}

/// Останні `n` символів (обрізаємо довгий вивід інсталятора).
fn tail(s: &str, n: usize) -> String {
    let t = s.trim();
    let count = t.chars().count();
    if count <= n {
        t.to_string()
    } else {
        t.chars().skip(count - n).collect()
    }
}

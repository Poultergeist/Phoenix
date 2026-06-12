//! Реєстрація асоціації `.phx` → Phoenix у поточного користувача.
//!
//! Пишемо в `HKEY_CURRENT_USER\Software\Classes` — **без прав адміністратора**.
//! Шлях до exe беремо актуальний (`current_exe`), тож після переміщення
//! портативного exe асоціація само-лікується при повторній реєстрації.
//!
//! Лише Windows.

use anyhow::Context;
use winreg::enums::*;
use winreg::RegKey;

const EXT: &str = ".phx";
const PROGID: &str = "Phoenix.Plan";
const FLAG_PATH: &str = r"Software\Phoenix";
const FLAG_NAME: &str = "AssocPrompted";

/// Чи варто показувати першо-запускове вікно (ще не питали).
pub fn should_prompt() -> bool {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    match hkcu.open_subkey(FLAG_PATH) {
        Ok(k) => k.get_value::<u32, _>(FLAG_NAME).unwrap_or(0) == 0,
        Err(_) => true,
    }
}

/// Позначити, що питання вже ставили (щоб не показувати вдруге).
pub fn mark_prompted() -> anyhow::Result<()> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (k, _) = hkcu.create_subkey(FLAG_PATH)?;
    k.set_value(FLAG_NAME, &1u32)?;
    Ok(())
}

/// Чи вже асоційовано `.phx` саме з нашим ProgId.
pub fn is_associated() -> bool {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    hkcu.open_subkey(format!(r"Software\Classes\{EXT}"))
        .and_then(|k| k.get_value::<String, _>(""))
        .map(|v| v == PROGID)
        .unwrap_or(false)
}

/// Зареєструвати `.phx` → Phoenix для поточного користувача.
pub fn associate() -> anyhow::Result<()> {
    let exe = std::env::current_exe()
        .context("не вдалося визначити шлях до exe")?
        .to_string_lossy()
        .to_string();

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);

    // .phx → ProgId
    let (ext_key, _) = hkcu.create_subkey(format!(r"Software\Classes\{EXT}"))?;
    ext_key.set_value("", &PROGID)?;

    // ProgId + назва
    let (prog, _) = hkcu.create_subkey(format!(r"Software\Classes\{PROGID}"))?;
    prog.set_value("", &"Phoenix plan")?;

    // іконка файлу = іконка exe
    let (icon, _) = hkcu.create_subkey(format!(r"Software\Classes\{PROGID}\DefaultIcon"))?;
    icon.set_value("", &format!("{exe},0"))?;

    // команда відкриття: phoenix.exe "шлях-до-файлу"
    let (cmd, _) =
        hkcu.create_subkey(format!(r"Software\Classes\{PROGID}\shell\open\command"))?;
    cmd.set_value("", &format!("\"{exe}\" \"%1\""))?;

    notify_shell();
    mark_prompted()?;
    Ok(())
}

/// Сказати Explorer перечитати асоціації (оновити іконку/«відкрити за допомогою»).
fn notify_shell() {
    use windows_sys::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
    unsafe {
        SHChangeNotify(
            SHCNE_ASSOCCHANGED as i32,
            SHCNF_IDLIST,
            std::ptr::null(),
            std::ptr::null(),
        );
    }
}

//! Registering the `.phx` → Phoenix association for the current user.
//!
//! Writes to `HKEY_CURRENT_USER\Software\Classes` — **no admin rights needed**.
//! The exe path is taken live (`current_exe`), so after a portable exe is moved
//! the association self-heals on the next registration.
//!
//! Windows only.

use anyhow::Context;
use winreg::enums::*;
use winreg::RegKey;

const EXT: &str = ".phx";
const PROGID: &str = "Phoenix.Plan";
const FLAG_PATH: &str = r"Software\Phoenix";
const FLAG_NAME: &str = "AssocPrompted";

/// Whether to show the first-run prompt (not asked yet).
pub fn should_prompt() -> bool {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    match hkcu.open_subkey(FLAG_PATH) {
        Ok(k) => k.get_value::<u32, _>(FLAG_NAME).unwrap_or(0) == 0,
        Err(_) => true,
    }
}

/// Mark that the prompt was already shown (so it isn't shown again).
pub fn mark_prompted() -> anyhow::Result<()> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (k, _) = hkcu.create_subkey(FLAG_PATH)?;
    k.set_value(FLAG_NAME, &1u32)?;
    Ok(())
}

/// Whether `.phx` is already associated with our ProgId.
pub fn is_associated() -> bool {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    hkcu.open_subkey(format!(r"Software\Classes\{EXT}"))
        .and_then(|k| k.get_value::<String, _>(""))
        .map(|v| v == PROGID)
        .unwrap_or(false)
}

/// Register `.phx` → Phoenix for the current user.
pub fn associate() -> anyhow::Result<()> {
    let exe = std::env::current_exe()
        .context("could not determine exe path")?
        .to_string_lossy()
        .to_string();

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);

    // .phx → ProgId
    let (ext_key, _) = hkcu.create_subkey(format!(r"Software\Classes\{EXT}"))?;
    ext_key.set_value("", &PROGID)?;

    // ProgId + display name
    let (prog, _) = hkcu.create_subkey(format!(r"Software\Classes\{PROGID}"))?;
    prog.set_value("", &"Phoenix plan")?;

    // file icon = exe icon
    let (icon, _) = hkcu.create_subkey(format!(r"Software\Classes\{PROGID}\DefaultIcon"))?;
    icon.set_value("", &format!("{exe},0"))?;

    // open command: phoenix.exe "path-to-file"
    let (cmd, _) =
        hkcu.create_subkey(format!(r"Software\Classes\{PROGID}\shell\open\command"))?;
    cmd.set_value("", &format!("\"{exe}\" \"%1\""))?;

    notify_shell();
    mark_prompted()?;
    Ok(())
}

/// Tell Explorer to re-read associations (refresh icon / "open with").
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

#![deny(unsafe_op_in_unsafe_fn)]

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

use crate::error::{FurinaError, FurinaResult};

const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const ENTRY_NAME: &str = "MademoiselleCrabaletta";
const LEGACY_ENTRY_NAME: &str = "FurinaControlCenter";

/// Registers or removes Furina Control Center from Windows current-user startup (`HKCU\...\Run`).
pub fn sync_windows_autostart(enabled: bool) -> FurinaResult<()> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu
        .create_subkey(RUN_SUBKEY)
        .map_err(|e| FurinaError::Provider {
            provider: "WindowsAutostart".to_string(),
            message: format!("Failed to open HKCU Run registry key: {e}"),
        })?;

    if key.get_value::<String, _>(LEGACY_ENTRY_NAME).is_ok() {
        let _ = key.delete_value(LEGACY_ENTRY_NAME);
    }

    if enabled {
        let exe_path = std::env::current_exe().map_err(|e| FurinaError::Provider {
            provider: "WindowsAutostart".to_string(),
            message: format!("Cannot resolve current executable path: {e}"),
        })?;
        let command = format!("\"{}\" --minimized", exe_path.display());
        key.set_value(ENTRY_NAME, &command)
            .map_err(|e| FurinaError::Provider {
                provider: "WindowsAutostart".to_string(),
                message: format!("Failed to write startup registry entry: {e}"),
            })?;
    } else if key.get_value::<String, _>(ENTRY_NAME).is_ok() {
        key.delete_value(ENTRY_NAME)
            .map_err(|e| FurinaError::Provider {
                provider: "WindowsAutostart".to_string(),
                message: format!("Failed to remove startup registry entry: {e}"),
            })?;
    }

    Ok(())
}

/// Checks whether the Windows HKCU startup entry is currently registered.
pub fn is_windows_autostart_enabled() -> bool {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(RUN_SUBKEY)
        .and_then(|k| k.get_value::<String, _>(ENTRY_NAME))
        .is_ok()
}

/// Returns `true` when the current process token is elevated (Administrator).
pub fn is_process_elevated() -> bool {
    let mut token = HANDLE::default();
    // SAFETY: `GetCurrentProcess()` returns a pseudo-handle; `token` is stack-allocated.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }.is_err() {
        return false;
    }

    let mut elevation = TOKEN_ELEVATION::default();
    let mut ret_len = 0u32;
    // SAFETY: `token` is a valid queryable token handle and `elevation` buffer matches `size_of::<TOKEN_ELEVATION>()`.
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            Some((&raw mut elevation).cast::<c_void>()),
            u32::try_from(std::mem::size_of::<TOKEN_ELEVATION>()).unwrap_or(4),
            &mut ret_len,
        )
    }
    .is_ok();

    // SAFETY: `token` was opened by `OpenProcessToken` above.
    unsafe {
        let _ = CloseHandle(token);
    }

    ok && elevation.TokenIsElevated != 0
}

/// Launches an elevated copy of the current executable via the standard Windows UAC prompt (`runas`).
pub fn relaunch_as_admin() -> FurinaResult<()> {
    let exe_path = std::env::current_exe().map_err(|e| FurinaError::Provider {
        provider: "WindowsElevation".to_string(),
        message: format!("Cannot resolve current executable path: {e}"),
    })?;

    let verb: Vec<u16> = "runas\0".encode_utf16().collect();
    let file: Vec<u16> = exe_path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    // SAFETY: `verb` and `file` are null-terminated UTF-16 strings alive for the duration of `ShellExecuteW`.
    let res = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };

    if (res.0 as isize) <= 32 {
        return Err(FurinaError::Provider {
            provider: "WindowsElevation".to_string(),
            message: format!(
                "Elevation prompt cancelled or failed (ShellExecuteW code {})",
                res.0 as isize
            ),
        });
    }

    Ok(())
}

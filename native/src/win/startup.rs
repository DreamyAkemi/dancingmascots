//! Launch with Windows: an entry in the current user's "Run" registry key. No admin rights needed,
//! and it is easy for the user to see and remove in Windows' Startup apps settings.

use super::util::wide;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE,
    KEY_SET_VALUE, REG_SZ,
};

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const VALUE_NAME: PCWSTR = w!("DancingMascotsNative");

/// Turn "start with Windows" on or off. When on, it starts hidden in the tray (`--hidden`).
pub fn set_enabled(enabled: bool) -> Result<(), String> {
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, 0, KEY_SET_VALUE, &mut key) != ERROR_SUCCESS {
            return Err("Could not open the Windows startup list".into());
        }
        let result = if enabled {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let command = wide(&format!("\"{}\" --hidden", exe.display()));
            let bytes = std::slice::from_raw_parts(command.as_ptr() as *const u8, command.len() * 2);
            if RegSetValueExW(key, VALUE_NAME, 0, REG_SZ, Some(bytes)) == ERROR_SUCCESS {
                Ok(())
            } else {
                Err("Could not add the app to Windows startup".to_string())
            }
        } else {
            let _ = RegDeleteValueW(key, VALUE_NAME); // fine if it wasn't there
            Ok(())
        };
        let _ = RegCloseKey(key);
        result
    }
}

/// Is the startup entry currently present?
pub fn is_enabled() -> bool {
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, 0, KEY_QUERY_VALUE, &mut key) != ERROR_SUCCESS {
            return false;
        }
        let present = RegQueryValueExW(key, VALUE_NAME, None, None, None, None) == ERROR_SUCCESS;
        let _ = RegCloseKey(key);
        present
    }
}

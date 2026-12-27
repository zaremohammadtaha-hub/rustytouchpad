//! Start with Windows: one value under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, turned on by the user (the tray menu
//! or `--send "startup on"`) and taken out again by `--uninstall` (docs/addons.md: no surprises, undoes itself).

use std::path::PathBuf;

use windows::core::PCWSTR;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SAM_FLAGS, REG_SZ, RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "RustyTouchpad";

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn open_key(access: REG_SAM_FLAGS) -> Option<HKEY> {
    let sub = wide(RUN_KEY);
    let mut key = HKEY::default();
    let result = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), Some(0), access, &mut key) };
    (result == ERROR_SUCCESS).then_some(key)
}

/// The command line the Run value holds, if the value is there.
pub fn registered_command() -> Option<String> {
    let key = open_key(KEY_QUERY_VALUE)?;
    let name = wide(VALUE_NAME);
    let mut size = 0u32;
    let first = unsafe { RegQueryValueExW(key, PCWSTR(name.as_ptr()), None, None, None, Some(&mut size)) };
    if first != ERROR_SUCCESS || size == 0 {
        unsafe {
            let _ = RegCloseKey(key);
        }
        return None;
    }
    let mut data = vec![0u8; size as usize];
    let second = unsafe { RegQueryValueExW(key, PCWSTR(name.as_ptr()), None, None, Some(data.as_mut_ptr()), Some(&mut size)) };
    unsafe {
        let _ = RegCloseKey(key);
    }
    if second != ERROR_SUCCESS {
        return None;
    }
    let units: Vec<u16> = data[..(size as usize).min(data.len())].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let end = units.iter().position(|&c| c == 0).unwrap_or(units.len());
    Some(String::from_utf16_lossy(&units[..end]))
}

pub fn is_enabled() -> bool {
    registered_command().is_some()
}

/// The path that stays the same across updates: through the add-on's `current` junction when it is installed under
/// `rustyfiles-addons\<id>\<version>\`, otherwise this very program.
pub fn steady_exe() -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("rustytouchpad.exe"));
    if let Some(dir) = exe.parent() {
        if dir.file_name().is_some_and(|n| n.eq_ignore_ascii_case("current")) {
            return exe;
        }
        if let (Some(addon_dir), Some(name)) = (dir.parent(), exe.file_name()) {
            let current = addon_dir.join("current").join(name);
            if current.is_file() {
                return current;
            }
        }
    }
    exe
}

/// Writes or removes the Run value. True when the registry now says what was asked.
pub fn set_enabled(on: bool) -> Result<(), String> {
    let key = open_key(KEY_SET_VALUE).ok_or_else(|| "the Run key could not be opened".to_string())?;
    let name = wide(VALUE_NAME);
    let result = if on {
        let command = format!("\"{}\"", steady_exe().display());
        let data = wide(&command);
        let bytes = unsafe { std::slice::from_raw_parts(data.as_ptr() as *const u8, data.len() * 2) };
        unsafe { RegSetValueExW(key, PCWSTR(name.as_ptr()), None, REG_SZ, Some(bytes)) }
    } else {
        unsafe { RegDeleteValueW(key, PCWSTR(name.as_ptr())) }
    };
    unsafe {
        let _ = RegCloseKey(key);
    }
    if result == ERROR_SUCCESS || (!on && result.0 == 2) {
        Ok(())
    } else {
        Err(format!("the Run key answered error {}", result.0))
    }
}

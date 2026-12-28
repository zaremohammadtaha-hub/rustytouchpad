//! What RustyFiles itself is doing, read-only: who owns the Windows shell window, and whether RustyFiles' own HyperIsland
//! capsule will show a change of the built-in panel's brightness.
//!
//! RustyFiles shows its capsule for a panel brightness change when it runs as the Windows shell (its own code's
//! `shell == Shell::Nobody`: no Explorer owns the shell window, or Windows' Store-app host `ShellAppRuntime.exe` does) and
//! HyperIsland is on (`dock_hyperisland = true` and `desktop_only = false` in `%APPDATA%\rustyfiles\settings.toml`, or in
//! `RUSTYFILES_CONFIG_DIR` when that is set). The add-on's brightness step goes through `\\.\LCD`, and Windows broadcasts the
//! same power notification to RustyFiles, which raises its own capsule in the same spot for 1.5 s. Without this check both
//! capsules rose together there ("several of them came up, one fading behind the other"). So when RustyFiles will show its
//! own, the add-on lets it show alone (the launcher's "one capsule" switch, on by default); a DDC/CI monitor sends no such
//! notification and a non-shell RustyFiles ignores it, so the add-on's capsule still shows there.

use std::path::PathBuf;

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId};
use windows::core::PWSTR;

/// The file RustyFiles keeps its settings in: `RUSTYFILES_CONFIG_DIR\settings.toml` when that is set, else
/// `%APPDATA%\rustyfiles\settings.toml` (as RustyFiles' own `rf_settings::path`).
pub fn settings_path() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("RUSTYFILES_CONFIG_DIR").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(dir).join("settings.toml"));
    }
    std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("rustyfiles").join("settings.toml"))
}

/// One top-level boolean of a TOML document. Only lines before the first `[table]` count; comments and spaces are ignored;
/// the last assignment wins. `None` when the key is absent or is not a boolean. Pure.
pub fn toml_bool(text: &str, key: &str) -> Option<bool> {
    let mut found = None;
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('[') {
            break;
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((name, value)) = line.split_once('=') else { continue };
        if name.trim() != key {
            continue;
        }
        match value.split('#').next().unwrap_or("").trim() {
            "true" => found = Some(true),
            "false" => found = Some(false),
            _ => {}
        }
    }
    found
}

/// Whether RustyFiles' settings turn its own HyperIsland capsule on: `dock_hyperisland = true` and `desktop_only = false`
/// (missing keys or a missing file are RustyFiles' defaults: both off / false, so off). Pure.
pub fn hyperisland_on(settings_toml: Option<&str>) -> bool {
    let Some(text) = settings_toml else { return false };
    let on = toml_bool(text, "dock_hyperisland").unwrap_or(false);
    let desktop_only = toml_bool(text, "desktop_only").unwrap_or(false);
    on && !desktop_only
}

/// Whether the shell window's owner is RustyFiles, or Windows' Store-app host that RustyFiles' shell guard starts and
/// RustyFiles' own check counts as nobody (`shell_of`). `owner_program` is the image's file name, any case. Pure.
pub fn rustyfiles_is_shell(owner_program: Option<&str>) -> bool {
    matches!(owner_program.map(|p| p.to_ascii_lowercase()).as_deref(), Some("rustyfiles.exe") | Some("shellappruntime.exe"))
}

/// The file name of the program that owns the Windows shell window (`GetShellWindow()`), `None` when there is none or its
/// image cannot be read.
fn shell_owner_program() -> Option<String> {
    unsafe {
        let hwnd = GetShellWindow();
        if hwnd.0.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        let read = QueryFullProcessImageNameW(process, PROCESS_NAME_FORMAT(0), PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(process);
        if read.is_err() {
            return None;
        }
        let path = String::from_utf16_lossy(&buf[..(len as usize).min(buf.len())]);
        let name = path.rsplit(['\\', '/']).next().unwrap_or(&path);
        Some(name.to_string())
    }
}

/// Whether RustyFiles' own HyperIsland capsule will show a change of the built-in panel's brightness right now: RustyFiles
/// is the shell and HyperIsland is on in its settings.
pub fn shows_own_brightness_capsule() -> bool {
    let owner = shell_owner_program();
    if !rustyfiles_is_shell(owner.as_deref()) {
        return false;
    }
    let text = settings_path().and_then(|p| std::fs::read_to_string(p).ok());
    hyperisland_on(text.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn top_level_booleans_are_read_and_tables_comments_and_spaces_are_ignored() {
        let text = "\
# a comment
dock_hyperisland = true
desktop_only = false   # trailing comment
other = \"dock_hyperisland = true\"
[section]
dock_hyperisland = false
";
        assert_eq!(toml_bool(text, "dock_hyperisland"), Some(true));
        assert_eq!(toml_bool(text, "desktop_only"), Some(false));
        assert_eq!(toml_bool(text, "missing"), None);
        assert_eq!(toml_bool("dock_hyperisland = 1\n", "dock_hyperisland"), None, "only a TOML boolean counts");
        assert_eq!(toml_bool("  dock_hyperisland=true\n", "dock_hyperisland"), Some(true));
        assert_eq!(toml_bool("a = true\ndock_hyperisland = true\ndock_hyperisland = false\n", "dock_hyperisland"), Some(false), "the last wins");
    }

    #[test]
    fn hyperisland_is_on_only_when_its_switch_is_on_and_desktop_only_is_off() {
        assert!(hyperisland_on(Some("dock_hyperisland = true\n")));
        assert!(hyperisland_on(Some("dock_enabled = true\ndock_hyperisland = true\ndesktop_only = false\n")));
        assert!(!hyperisland_on(Some("dock_hyperisland = false\n")));
        assert!(!hyperisland_on(Some("dock_enabled = true\n")), "missing dock_hyperisland is off, as RustyFiles' default");
        assert!(!hyperisland_on(Some("dock_hyperisland = true\ndesktop_only = true\n")));
        assert!(!hyperisland_on(None), "no settings file: RustyFiles' defaults, off");
    }

    #[test]
    fn rustyfiles_is_the_shell_when_it_or_the_store_app_host_owns_the_shell_window() {
        assert!(rustyfiles_is_shell(Some("rustyfiles.exe")));
        assert!(rustyfiles_is_shell(Some("RustyFiles.EXE")));
        assert!(rustyfiles_is_shell(Some("ShellAppRuntime.exe")), "the guard's Store-app host counts as nobody in RustyFiles");
        assert!(!rustyfiles_is_shell(Some("explorer.exe")));
        assert!(!rustyfiles_is_shell(Some("other_shell.exe")));
        assert!(!rustyfiles_is_shell(None), "no shell window: nothing about RustyFiles is known");
    }
}

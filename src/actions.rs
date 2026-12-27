//! The actions a gesture can be given in the launcher, and the ones that are neither a sound/brightness level step nor a
//! desktop toggle (those are carried out by the action thread, which owns Core Audio, the display handles and Show Desktop).
//!
//! The list follows what touchpad-gesture tools on Windows offer (Touch, GestureSign): window and desktop commands, launching
//! apps and system pages, the everyday keyboard shortcuts (tabs, navigation, editing), and the media keys. Everything here is
//! carried out with what a normal program may do without administrator rights: `SendInput` chords, window messages to the
//! foreground window, and ShellExecute for apps and ms- pages. Pure catalogue + thin Win32 helpers.

use windows::core::{PCWSTR, w};
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VK_A, VK_C, VK_CONTROL, VK_F, VK_LEFT, VK_MENU, VK_OEM_MINUS, VK_OEM_PLUS, VK_RIGHT, VK_SHIFT, VK_T, VK_TAB, VK_V, VK_W, VK_Y, VK_Z,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetForegroundWindow, GetWindowThreadProcessId, IsIconic, IsWindowVisible, IsZoomed, PostMessageW, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, SW_SHOWNORMAL, SetForegroundWindow, ShowWindowAsync,
    WM_CLOSE,
};

use crate::media;

pub struct ActionDef {
    pub id: &'static str,
    pub group: &'static str,
    pub label: &'static str,
}

/// Every action a gesture slot can be given, grouped as the launcher's dropdown shows them.
pub const ACTIONS: &[ActionDef] = &[
    ActionDef { id: "none", group: "General", label: "Do nothing" },
    ActionDef { id: "show_desktop", group: "Desktop & windows", label: "Show desktop" },
    ActionDef { id: "last_window", group: "Desktop & windows", label: "Last window" },
    ActionDef { id: "switch_window", group: "Desktop & windows", label: "Next window" },
    ActionDef { id: "minimize_window", group: "Desktop & windows", label: "Minimize window" },
    ActionDef { id: "maximize_window", group: "Desktop & windows", label: "Maximize / restore" },
    ActionDef { id: "close_window", group: "Desktop & windows", label: "Close window" },
    ActionDef { id: "lock_pc", group: "Desktop & windows", label: "Lock the PC" },
    ActionDef { id: "open_rustyfiles", group: "Launch", label: "Open RustyFiles" },
    ActionDef { id: "open_explorer", group: "Launch", label: "File Explorer" },
    ActionDef { id: "open_terminal", group: "Launch", label: "Windows Terminal" },
    ActionDef { id: "open_settings", group: "Launch", label: "Windows Settings" },
    ActionDef { id: "screenshot", group: "Launch", label: "Screenshot" },
    ActionDef { id: "tab_next", group: "Tabs & navigation", label: "Next tab" },
    ActionDef { id: "tab_previous", group: "Tabs & navigation", label: "Previous tab" },
    ActionDef { id: "tab_new", group: "Tabs & navigation", label: "New tab" },
    ActionDef { id: "tab_close", group: "Tabs & navigation", label: "Close tab" },
    ActionDef { id: "tab_reopen", group: "Tabs & navigation", label: "Reopen closed tab" },
    ActionDef { id: "go_back", group: "Tabs & navigation", label: "Back" },
    ActionDef { id: "go_forward", group: "Tabs & navigation", label: "Forward" },
    ActionDef { id: "zoom_in", group: "Tabs & navigation", label: "Zoom in" },
    ActionDef { id: "zoom_out", group: "Tabs & navigation", label: "Zoom out" },
    ActionDef { id: "find_in_page", group: "Tabs & navigation", label: "Find on page" },
    ActionDef { id: "copy", group: "Editing", label: "Copy" },
    ActionDef { id: "paste", group: "Editing", label: "Paste" },
    ActionDef { id: "undo", group: "Editing", label: "Undo" },
    ActionDef { id: "redo", group: "Editing", label: "Redo" },
    ActionDef { id: "select_all", group: "Editing", label: "Select all" },
    ActionDef { id: "volume_up", group: "Sound, brightness & media", label: "Volume up (step)" },
    ActionDef { id: "volume_down", group: "Sound, brightness & media", label: "Volume down (step)" },
    ActionDef { id: "volume_mute", group: "Sound, brightness & media", label: "Mute / unmute" },
    ActionDef { id: "brightness_up", group: "Sound, brightness & media", label: "Brightness up (step)" },
    ActionDef { id: "brightness_down", group: "Sound, brightness & media", label: "Brightness down (step)" },
    ActionDef { id: "play_pause", group: "Sound, brightness & media", label: "Play / pause" },
    ActionDef { id: "next_track", group: "Sound, brightness & media", label: "Next track" },
    ActionDef { id: "prev_track", group: "Sound, brightness & media", label: "Previous track" },
    ActionDef { id: "stop_media", group: "Sound, brightness & media", label: "Stop media" },
];

/// The action's definition; an unknown id reads as "Do nothing".
pub fn find(id: &str) -> &'static ActionDef {
    ACTIONS.iter().find(|a| a.id == id).unwrap_or(&ACTIONS[0])
}

pub fn label(id: &str) -> &'static str {
    find(id).label
}

/// Actions that repeat while the fingers keep swiping (the sound and brightness levels); every other action fires once per
/// swipe, on its first step.
pub fn is_step(id: &str) -> bool {
    matches!(id, "volume_up" | "volume_down" | "brightness_up" | "brightness_down")
}

fn shell_open(file: &str) -> bool {
    let wide: Vec<u16> = file.encode_utf16().chain(std::iter::once(0)).collect();
    let result = unsafe { ShellExecuteW(None, w!("open"), PCWSTR(wide.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
    let ok = result.0 as isize > 32;
    crate::note!("action: open {file} ({})", if ok { "ok" } else { "failed" });
    ok
}

fn foreground() -> HWND {
    unsafe { GetForegroundWindow() }
}

fn own_process(hwnd: HWND) -> bool {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid == unsafe { GetCurrentProcessId() }
}

/// Minimizes, maximizes/restores or closes the window in front. Never touches the add-on's own windows (the launcher).
fn window_command(what: &str) -> bool {
    let hwnd = foreground();
    if hwnd.0.is_null() || own_process(hwnd) {
        crate::note!("action: {what}: no other window in front");
        return false;
    }
    let ok = match what {
        "minimize_window" => unsafe { ShowWindowAsync(hwnd, SW_MINIMIZE) }.as_bool(),
        "maximize_window" => {
            let restore = unsafe { IsZoomed(hwnd) }.as_bool();
            unsafe { ShowWindowAsync(hwnd, if restore { SW_RESTORE } else { SW_MAXIMIZE }) }.as_bool()
        }
        "close_window" => unsafe { PostMessageW(Some(hwnd), WM_CLOSE, windows::Win32::Foundation::WPARAM(0), LPARAM(0)) }.is_ok(),
        _ => false,
    };
    crate::note!("action: {what} ({})", if ok { "ok" } else { "failed" });
    ok
}

unsafe extern "system" fn collect_app_windows(hwnd: HWND, lp: LPARAM) -> windows::core::BOOL {
    // SAFETY: `lp` is the Vec the caller passes, alive for the call
    let out = unsafe { &mut *(lp.0 as *mut Vec<HWND>) };
    if IsWindowVisible(hwnd).as_bool() && !crate::showdesktop::is_shell_class(&crate::showdesktop::class_of(hwnd)) && !own_process(hwnd) {
        use windows::Win32::UI::WindowsAndMessaging::{GWL_EXSTYLE, GW_OWNER, GetWindow, GetWindowLongPtrW, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW};
        let ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
        let app = ex & WS_EX_APPWINDOW.0 != 0;
        let tool = !app && (ex & WS_EX_TOOLWINDOW.0 != 0 || unsafe { GetWindow(hwnd, GW_OWNER) }.is_ok_and(|o| !o.0.is_null()));
        if !tool && !crate::showdesktop::cloaked(hwnd) {
            out.push(hwnd);
        }
    }
    windows::core::BOOL(1)
}

/// Brings the next normal application window (in z-order, after the one in front) to the front, restoring it if minimized.
fn switch_window() -> bool {
    let mut list: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(collect_app_windows), LPARAM(&mut list as *mut Vec<HWND> as isize));
    }
    if list.is_empty() {
        crate::note!("action: next window: no application windows");
        return false;
    }
    let fg = foreground();
    let next = list.iter().position(|w| *w == fg).map_or(0, |i| (i + 1) % list.len());
    let target = list[next];
    if unsafe { IsIconic(target) }.as_bool() {
        let _ = unsafe { ShowWindowAsync(target, SW_RESTORE) };
    }
    let ok = unsafe { SetForegroundWindow(target) }.as_bool();
    crate::note!("action: next window ({})", if ok { "ok" } else { "failed" });
    ok
}

fn open_rustyfiles() -> bool {
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let exe = std::path::PathBuf::from(local).join(r"rustyfiles\current\rustyfiles.exe");
        if exe.is_file() {
            let ok = std::process::Command::new(&exe).spawn().is_ok();
            crate::note!("action: open RustyFiles ({})", if ok { "ok" } else { "failed" });
            return ok;
        }
    }
    shell_open("rustyfiles.exe")
}

/// Carries out the actions that are not a sound/brightness step, a Show Desktop toggle or a media key. Unknown ids do nothing.
pub fn run(id: &str) -> bool {
    match id {
        "none" => true,
        "minimize_window" | "maximize_window" | "close_window" => window_command(id),
        "switch_window" => switch_window(),
        "lock_pc" => {
            let ok = std::process::Command::new("rundll32.exe").args(["user32.dll,LockWorkStation"]).spawn().is_ok();
            crate::note!("action: lock the PC ({})", if ok { "ok" } else { "failed" });
            ok
        }
        "open_rustyfiles" => open_rustyfiles(),
        "open_explorer" => shell_open("explorer.exe"),
        "open_terminal" => shell_open("wt.exe"),
        "open_settings" => shell_open("ms-settings:"),
        "screenshot" => shell_open("ms-screenclip:"),
        "tab_next" => media::chord(&[VK_CONTROL, VK_TAB], "next tab"),
        "tab_previous" => media::chord(&[VK_CONTROL, VK_SHIFT, VK_TAB], "previous tab"),
        "tab_new" => media::chord(&[VK_CONTROL, VK_T], "new tab"),
        "tab_close" => media::chord(&[VK_CONTROL, VK_W], "close tab"),
        "tab_reopen" => media::chord(&[VK_CONTROL, VK_SHIFT, VK_T], "reopen closed tab"),
        "go_back" => media::chord(&[VK_MENU, VK_LEFT], "back"),
        "go_forward" => media::chord(&[VK_MENU, VK_RIGHT], "forward"),
        "zoom_in" => media::chord(&[VK_CONTROL, VK_OEM_PLUS], "zoom in"),
        "zoom_out" => media::chord(&[VK_CONTROL, VK_OEM_MINUS], "zoom out"),
        "find_in_page" => media::chord(&[VK_CONTROL, VK_F], "find on page"),
        "copy" => media::chord(&[VK_CONTROL, VK_C], "copy"),
        "paste" => media::chord(&[VK_CONTROL, VK_V], "paste"),
        "undo" => media::chord(&[VK_CONTROL, VK_Z], "undo"),
        "redo" => media::chord(&[VK_CONTROL, VK_Y], "redo"),
        "select_all" => media::chord(&[VK_CONTROL, VK_A], "select all"),
        "play_pause" => media::play_pause(),
        "next_track" => media::next_track(),
        "prev_track" => media::previous_track(),
        "stop_media" => media::stop_media(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_default_gesture_action_exists_in_the_catalogue_and_ids_are_unique() {
        let mut ids: Vec<&str> = ACTIONS.iter().map(|a| a.id).collect();
        ids.sort_unstable();
        let before = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), before, "action ids are unique");
        let defaults = crate::settings::Gestures::default();
        for slot in crate::settings::GestureSlot::ALL {
            let id = defaults.get(slot);
            assert!(ACTIONS.iter().any(|a| a.id == id), "{slot:?}'s default action {id} is in the catalogue");
        }
        assert_eq!(find("no_such_action").id, "none");
        assert_eq!(label("volume_up"), "Volume up (step)");
    }

    #[test]
    fn only_the_level_actions_step_while_the_fingers_keep_swiping() {
        let steps: Vec<&str> = ACTIONS.iter().filter(|a| is_step(a.id)).map(|a| a.id).collect();
        assert_eq!(steps, ["volume_up", "volume_down", "brightness_up", "brightness_down"]);
    }
}

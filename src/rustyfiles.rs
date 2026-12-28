//! What RustyFiles itself is doing, read-only (and one window put away for a moment): who owns the Windows shell window,
//! whether RustyFiles' own HyperIsland capsule will show a change of the built-in panel's brightness, and keeping that capsule
//! out of sight while the add-on shows the same change in its own capsule.
//!
//! RustyFiles shows its capsule for a panel brightness change when it runs as the Windows shell (its own code's
//! `shell == Shell::Nobody`: no Explorer owns the shell window, or Windows' Store-app host `ShellAppRuntime.exe` does) and
//! HyperIsland is on (`dock_hyperisland = true` and `desktop_only = false` in `%APPDATA%\rustyfiles\settings.toml`, or in
//! `RUSTYFILES_CONFIG_DIR` when that is set). The add-on's brightness step goes through `\\.\LCD`, and Windows broadcasts the
//! same power notification to RustyFiles, which raises its own capsule in the same spot for about two seconds.
//!
//! RustyFiles has no switch for only that capsule, and its look is not the add-on's capsule (from 0.4.0 the add-on's brightness
//! step always shows the same capsule as volume, as the user asked). So when RustyFiles' own capsule will come up, the add-on
//! hides that one window for the moment: HyperIsland draws every activity in one window (class `GPUI::Window` of RustyFiles'
//! process, a topmost tool window in a fixed frame of about 446 x 175 logical px), and the watcher hides it only while its window
//! region is the compact capsule (about 220 x 36 logical px, or smaller while it grows in) or not laid out yet. RustyFiles'
//! other windows, menus and panels do not match, and the HyperIsland window comes back on RustyFiles' next activity (a later
//! brightness step, volume changed over the dock, a new track, ...), hidden again if it is another brightness capsule.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::GetWindowRgnBox;
use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_EXSTYLE, GetClassNameW, GetShellWindow, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible, SW_HIDE, ShowWindow, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};
use windows::core::{BOOL, PWSTR};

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

/// Whether an image's file name is RustyFiles: `rustyfiles.exe`, or Windows' Store-app host `ShellAppRuntime.exe` that
/// RustyFiles' shell guard starts and its own check counts as nobody (`shell_of`). Any case. Pure.
pub fn is_rustyfiles_program(name: &str) -> bool {
    matches!(name.to_ascii_lowercase().as_str(), "rustyfiles.exe" | "shellappruntime.exe")
}

/// Whether the shell window's owner is RustyFiles (or the Store-app host above). `owner_program` is the image's file name, any
/// case. Pure.
pub fn rustyfiles_is_shell(owner_program: Option<&str>) -> bool {
    owner_program.is_some_and(is_rustyfiles_program)
}

/// The image file name of a process (`rustyfiles.exe`, ...), `None` when it cannot be opened or its path cannot be read.
fn program_of(pid: u32) -> Option<String> {
    unsafe {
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

/// The file name of the program that owns the Windows shell window (`GetShellWindow()`), `None` when there is none or its
/// image cannot be read.
fn shell_owner_program() -> Option<String> {
    let hwnd = unsafe { GetShellWindow() };
    if hwnd.0.is_null() {
        return None;
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid == 0 {
        return None;
    }
    program_of(pid)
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

// ---------------------------------------------------------------- keeping HyperIsland's brightness capsule out of sight

/// How long after the last brightness step RustyFiles' HyperIsland capsule can still come up. HyperIsland holds its capsule
/// 1.5 s after the change and then fades it out; measured on RustyFiles 1.2.x it is visible from about 0.05 s to 2.1 s.
const WATCH_FOR: Duration = Duration::from_millis(2400);
/// How often the watcher looks while a step's window is open.
const WATCH_EVERY: Duration = Duration::from_millis(6);
/// Logical bounds of the frame HyperIsland's window has on RustyFiles 1.2.x (446 x 175 logical px at 125% DPI), with room for
/// neighbouring builds; its aspect keeps menus and panels of other shapes out.
const ISLAND_FRAME_W: (f32, f32) = (380.0, 520.0);
const ISLAND_FRAME_H: (f32, f32) = (120.0, 240.0);
const ISLAND_FRAME_ASPECT: (f32, f32) = (1.8, 3.2);
/// Logical bounds of the compact capsule's window region: the capsule is 220 x 36 logical px, a wide thin seed while it grows
/// in (57 x 4 measured at 125% DPI), and never wider or taller than this once it is any compact activity.
const CAPSULE_REGION_W: (f32, f32) = (8.0, 250.0);
const CAPSULE_REGION_H: (f32, f32) = (1.0, 64.0);
const CAPSULE_REGION_ASPECT: f32 = 2.5;

/// Whether a top-level window is the one RustyFiles' HyperIsland shows its activities in, while it is the compact capsule.
/// `frame_w`/`frame_h` are the window frame's size and `region_w`/`region_h` the size of its window region's box, all in
/// logical px (device px divided by the window's DPI scale). A zero region is one not laid out yet (nothing is drawn yet).
/// Pure.
pub fn is_hyperisland_capsule_window(class: &str, owner_is_rustyfiles: bool, ex_style: u32, frame_w: f32, frame_h: f32, region_w: f32, region_h: f32) -> bool {
    const TOPMOST: u32 = 0x0000_0008;
    const TOOLWINDOW: u32 = 0x0000_0080;
    const APPWINDOW: u32 = 0x0004_0000;
    if class != "GPUI::Window" || !owner_is_rustyfiles {
        return false;
    }
    if ex_style & TOPMOST == 0 || ex_style & TOOLWINDOW == 0 || ex_style & APPWINDOW != 0 {
        return false;
    }
    if !(ISLAND_FRAME_W.0..=ISLAND_FRAME_W.1).contains(&frame_w) || !(ISLAND_FRAME_H.0..=ISLAND_FRAME_H.1).contains(&frame_h) {
        return false;
    }
    if !(ISLAND_FRAME_ASPECT.0..=ISLAND_FRAME_ASPECT.1).contains(&(frame_w / frame_h)) {
        return false;
    }
    let not_laid_out = region_w <= 0.0 || region_h <= 0.0;
    not_laid_out
        || ((CAPSULE_REGION_W.0..=CAPSULE_REGION_W.1).contains(&region_w)
            && (CAPSULE_REGION_H.0..=CAPSULE_REGION_H.1).contains(&region_h)
            && region_w / region_h >= CAPSULE_REGION_ASPECT)
}

fn window_scale(hwnd: HWND) -> f32 {
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi >= 48 { dpi as f32 / 96.0 } else { 1.0 }
}

struct Search {
    hidden: bool,
    /// Whether each process met in this search is RustyFiles (one process open per pid, not per window and poll).
    owners: HashMap<u32, bool>,
}

unsafe extern "system" fn hide_capsule_proc(hwnd: HWND, lp: LPARAM) -> BOOL {
    // SAFETY: `lp` is the address of the `Search` the caller passed, on the same thread `EnumWindows` runs on.
    let search = unsafe { &mut *(lp.0 as *mut Search) };
    // (the cheap tests first: the process is opened only for a visible, topmost tool window named `GPUI::Window`)
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        return BOOL(1);
    }
    let mut class = [0u16; 64];
    let n = unsafe { GetClassNameW(hwnd, &mut class) };
    if n <= 0 || !String::from_utf16_lossy(&class[..n as usize]).eq("GPUI::Window") {
        return BOOL(1);
    }
    let ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
    let tool = WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0;
    if ex & tool != tool || ex & WS_EX_APPWINDOW.0 != 0 {
        return BOOL(1);
    }
    let scale = window_scale(hwnd);
    let mut frame = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut frame) }.is_err() {
        return BOOL(1);
    }
    let (frame_w, frame_h) = ((frame.right - frame.left) as f32 / scale, (frame.bottom - frame.top) as f32 / scale);
    if !(ISLAND_FRAME_W.0..=ISLAND_FRAME_W.1).contains(&frame_w) || !(ISLAND_FRAME_H.0..=ISLAND_FRAME_H.1).contains(&frame_h) {
        return BOOL(1);
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    let owner = match search.owners.get(&pid) {
        Some(known) => *known,
        None => {
            let known = program_of(pid).is_some_and(|name| is_rustyfiles_program(&name));
            search.owners.insert(pid, known);
            known
        }
    };
    let mut region = RECT::default();
    let _ = unsafe { GetWindowRgnBox(hwnd, &mut region) };
    let (region_w, region_h) = ((region.right - region.left) as f32 / scale, (region.bottom - region.top) as f32 / scale);
    if is_hyperisland_capsule_window("GPUI::Window", owner, ex, frame_w, frame_h, region_w, region_h) {
        let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
        search.hidden = true;
        crate::note!("hyperisland: hid RustyFiles' own brightness capsule ({frame_w:.0}x{frame_h:.0}, region {region_w:.0}x{region_h:.0} logical px)");
    }
    BOOL(1)
}

/// Hides RustyFiles' HyperIsland window if it is showing the compact capsule right now. True when it hid one.
fn hide_capsule_window() -> bool {
    let mut search = Search { hidden: false, owners: HashMap::new() };
    unsafe {
        let _ = EnumWindows(Some(hide_capsule_proc), LPARAM(&mut search as *mut Search as isize));
    }
    search.hidden
}

/// The watcher's doorbell: a send asks for another [`WATCH_FOR`] of hiding; the thread starts on first use.
static WATCH: OnceLock<Mutex<Option<Sender<()>>>> = OnceLock::new();

/// Keeps RustyFiles' own HyperIsland brightness capsule hidden for the next couple of seconds. Call it right after a
/// brightness step of the built-in panel when [`shows_own_brightness_capsule`] is true: the add-on's capsule shows the step
/// (the same one as for volume) and RustyFiles' window is hidden as it comes up, so only the add-on's capsule is seen. Cheap:
/// it only rings a watcher thread's doorbell and returns.
pub fn suppress_own_brightness_capsule() {
    let slot = WATCH.get_or_init(|| Mutex::new(None));
    let mut guard = slot.lock().unwrap_or_else(|poison| poison.into_inner());
    if guard.is_none() {
        let (tx, rx) = channel::<()>();
        if std::thread::Builder::new().name("rustytouchpad-hyperisland".into()).spawn(move || watch(rx)).is_err() {
            crate::note!("hyperisland: the watcher thread did not start");
            return;
        }
        *guard = Some(tx);
    }
    if let Some(tx) = guard.as_ref() {
        let _ = tx.send(());
    }
}

fn watch(rx: Receiver<()>) {
    let mut until: Option<Instant> = None;
    loop {
        if until.is_none() {
            match rx.recv() {
                Ok(()) => until = Some(Instant::now() + WATCH_FOR),
                Err(_) => return,
            }
        }
        // (another step pushes the end of the watch further: HyperIsland holds its capsule longer with each change)
        while rx.try_recv().is_ok() {
            until = Some(Instant::now() + WATCH_FOR);
        }
        let Some(end) = until else { continue };
        if Instant::now() >= end {
            until = None;
            continue;
        }
        hide_capsule_window();
        std::thread::sleep(WATCH_EVERY);
    }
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

    #[test]
    fn the_hyperisland_capsule_window_is_told_by_its_class_style_frame_and_capsule_region() {
        // (as measured on RustyFiles 1.2.x at 125% DPI: a 558 x 219 device px frame, 0x00200188, region 277 x 47 growing in
        // from 71 x 5; logical px below)
        let ex = 0x0020_0188;
        assert!(is_hyperisland_capsule_window("GPUI::Window", true, ex, 446.4, 175.2, 221.6, 37.6), "the settled compact capsule");
        assert!(is_hyperisland_capsule_window("GPUI::Window", true, ex, 446.4, 175.2, 56.8, 4.0), "the wide seed while it grows in");
        assert!(is_hyperisland_capsule_window("GPUI::Window", true, ex, 446.0, 175.0, 0.0, 0.0), "just shown, region not laid out yet");
        // (not it: an expanded panel, a whole-window region, other shapes)
        assert!(!is_hyperisland_capsule_window("GPUI::Window", true, ex, 446.4, 175.2, 360.0, 96.0), "the expanded form is no compact capsule");
        assert!(!is_hyperisland_capsule_window("GPUI::Window", true, ex, 446.4, 175.2, 446.0, 175.0), "a full-window region is not the capsule");
        assert!(!is_hyperisland_capsule_window("GPUI::Window", true, ex, 380.0, 239.0, 0.0, 0.0), "another RustyFiles pop-up (380 x 239) has another frame");
        assert!(!is_hyperisland_capsule_window("GPUI::Window", true, ex, 356.0, 97.0, 0.0, 0.0), "a small pop-up is no HyperIsland frame");
        assert!(!is_hyperisland_capsule_window("GPUI::Window", true, ex, 360.0, 641.0, 0.0, 0.0), "a panel is no HyperIsland frame");
        // (not it: another class, process or style)
        assert!(!is_hyperisland_capsule_window("Chrome_WidgetWin_1", true, ex, 446.4, 175.2, 221.6, 37.6));
        assert!(!is_hyperisland_capsule_window("GPUI::Window", false, ex, 446.4, 175.2, 221.6, 37.6), "only RustyFiles' own windows");
        assert!(!is_hyperisland_capsule_window("GPUI::Window", true, 0x0820_0180, 446.4, 175.2, 221.6, 37.6), "not topmost (a dock pop-up)");
        assert!(!is_hyperisland_capsule_window("GPUI::Window", true, 0x0020_0008, 446.4, 175.2, 221.6, 37.6), "not a tool window");
        assert!(!is_hyperisland_capsule_window("GPUI::Window", true, 0x0024_0188, 446.4, 175.2, 221.6, 37.6), "an app window is no island");
        assert!(!is_hyperisland_capsule_window("GPUI::Window", true, ex, 446.4, 175.2, 221.6, 100.0), "too tall for the compact capsule");
    }
}

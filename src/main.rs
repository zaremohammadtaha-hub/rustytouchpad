//! RustyTouchpad: touchpad gestures for RustyFiles as a standalone add-on.
//!
//! * Three fingers swiped down: Show Desktop. Three fingers swiped up, while on the desktop: back to the last window.
//! * Four fingers swiped up or down: the output volume, 1% a step (up is louder; smooth, not in 5% blocks).
//! * Four fingers swiped right or left: the display brightness, 1% a step (right is brighter).
//! * Two fingers tapped: play/pause what is playing. Three fingers tapped: next track; two quick three-finger taps: previous.
//!
//! The gestures come from the touchpad's raw HID reports (`touchpad`), so they work wherever the pointer is. A HUD capsule at the
//! bottom centre of the monitor follows the level steps (`hud`), drawn in Windows' own dark or light theme and accent (`look`,
//! with the font, text size and language from rustyfiles' look). The add-on lives in the notification area (`tray icon`): its
//! menu turns the gestures on or off, starts it with Windows, or exits.
//!
//! Control from the outside: a second start shows the current volume in the HUD; `--send <command>` talks to the running copy over
//! its named pipe (`pipe`); `--uninstall` removes the start-with-Windows entry and the add-on's own settings and log.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod brightness;
mod gfx;
mod hud;
mod logger;
mod look;
mod media;
mod pipe;
mod settings;
mod showdesktop;
mod startup;
mod step;
mod touchpad;
mod tray_icon;

use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::{Duration, Instant};

use windows::core::{PCWSTR, w};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::Shell::{NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, HICON, MF_CHECKED, MF_SEPARATOR, MF_STRING,
    MF_UNCHECKED, MSG, PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SetForegroundWindow, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage,
    WM_APP, WM_COMMAND, WM_CONTEXTMENU, WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WNDCLASSW, WS_OVERLAPPED,
};

use hud::{HudKind, HudMsg};
use look::Ink;
use showdesktop::DesktopCmd;
use touchpad::GestureEvent;

/// What the action thread carries out, one at a time: a gesture, a HUD preview, or the current volume.
enum Action {
    Gesture(GestureEvent),
    PreviewVolume { level: f32, muted: bool },
    PreviewBrightness { level: f32 },
    ShowCurrentVolume,
    SetMuted(bool),
    /// The pause after a single three-finger tap: if no second tap took it back, it becomes "next track".
    ResolveTapThree(u64),
}

/// How close two three-finger taps must follow each other to count as a double tap (previous track instead of next).
const TAP_THREE_DOUBLE_MS: u64 = 360;

const WM_TRAY: u32 = WM_APP + 1;
const WM_REFRESH_ICON: u32 = WM_APP + 2;
const WM_QUIT_REQUEST: u32 = WM_APP + 3;

const CMD_ENABLED: usize = 1001;
const CMD_STARTUP: usize = 1002;
const CMD_EXIT: usize = 1003;

static ACTIONS: OnceLock<Sender<Action>> = OnceLock::new();
static HUD: OnceLock<Sender<HudMsg>> = OnceLock::new();
static INK: OnceLock<RwLock<Arc<Ink>>> = OnceLock::new();
static TRAY_HWND: AtomicIsize = AtomicIsize::new(0);
static TRAY_ICON: AtomicIsize = AtomicIsize::new(0);
static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        attach_parent_console();
        print_help();
        return;
    }
    if args.iter().any(|a| a == "--uninstall") {
        uninstall();
        return;
    }
    if let Some(pos) = args.iter().position(|a| a == "--send") {
        attach_parent_console();
        let command = args[pos + 1..].join(" ");
        if command.trim().is_empty() {
            eprintln!("usage: rustytouchpad --send <command>");
            std::process::exit(2);
        }
        match pipe::send(&command) {
            Ok(reply) => {
                println!("{reply}");
                return;
            }
            Err(e) => {
                eprintln!("rustytouchpad: {e}");
                std::process::exit(1);
            }
        }
    }
    let mut cli_lang = String::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            // (`--theme` is accepted and ignored: the HUD draws in Windows' own dark or light theme, as the user asked)
            "--theme" if i + 1 < args.len() => i += 2,
            "--lang" if i + 1 < args.len() => {
                cli_lang = args[i + 1].clone();
                i += 2;
            }
            // (unknown arguments are accepted quietly: a later rustyfiles may pass more, docs/addons.md)
            _ => i += 1,
        }
    }

    logger::init();
    crate::note!(
        "rustytouchpad {} starting (exe {})",
        env!("CARGO_PKG_VERSION"),
        std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default()
    );
    if pipe::already_running() {
        // another copy is in charge: ask it to show itself, then leave
        for _ in 0..12 {
            if pipe::send("activate").is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(120));
        }
        crate::note!("another copy was already running; this one exits");
        return;
    }

    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    gfx::startup();

    // RustyFiles' look when it is there (docs/addons.md: the add-on follows it while running), the system theme when it is not.
    let look_path = look::look_path();
    let look_now = look_path.as_ref().and_then(|p| look::Look::load(p)).unwrap_or_else(|| look::Look::from_system(&cli_lang));
    let ink_now = Arc::new(look::ink(&look_now));
    let _ = INK.set(RwLock::new(ink_now.clone()));
    crate::note!(
        "look: {:?} -> {} theme, language {}, accent #{:06X}",
        look_path,
        look_now.theme,
        look_now.language,
        look_now.accent.argb() & 0x00FF_FFFF
    );

    // The HUD thread, then the action thread (volume, brightness, Show Desktop).
    let (hud_tx, hud_rx) = channel::<HudMsg>();
    let _ = HUD.set(hud_tx.clone());
    hud::spawn(hud_rx, ink_now);
    let sd_tx = showdesktop::spawn_worker();
    let (act_tx, act_rx) = channel::<Action>();
    let _ = ACTIONS.set(act_tx.clone());
    spawn_actions(act_rx, act_tx.clone(), hud_tx.clone(), sd_tx);

    // The touchpad worker hands its gestures to the action thread.
    let gesture_tx = act_tx.clone();
    touchpad::set_handler(Some(Box::new(move |event| {
        let _ = gesture_tx.send(Action::Gesture(event));
    })));
    let enabled = settings::current().enabled;
    touchpad::set_enabled(enabled);
    crate::note!("gestures {}", if enabled { "enabled" } else { "disabled in settings" });

    // The tray window (hidden) receives the icon's clicks, the TaskbarCreated broadcast and the menu commands.
    let tray = create_tray_window();
    if tray.0.is_null() {
        crate::note!("tray: window could not be created");
        return;
    }
    TRAY_HWND.store(tray.0 as isize, Ordering::Release);
    add_tray_icon(tray);

    // Commands from `--send` and from a second start.
    pipe::serve(handle_command);

    // Follow RustyFiles' look (theme, colours, accent, font, text size, language) while running.
    look::watch(look_path.clone(), look_now, move |new_look| {
        let new_ink = Arc::new(look::ink(&new_look));
        if let Some(lock) = INK.get() {
            if let Ok(mut guard) = lock.write() {
                *guard = new_ink.clone();
            }
        }
        if let Some(tx) = HUD.get() {
            let _ = tx.send(HudMsg::Look(new_ink));
        }
        post_to_tray(WM_REFRESH_ICON);
        crate::note!(
            "look: changed -> {} theme, language {}, accent #{:06X}, font {} / {}%",
            new_look.theme,
            new_look.language,
            new_look.accent.argb() & 0x00FF_FFFF,
            new_look.font,
            new_look.text_percent
        );
    });

    // The tray's message loop: lives until Exit, `--send quit`, or Windows ending the process.
    let mut msg = MSG::default();
    loop {
        let got = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if got.0 <= 0 {
            break;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    // Leave quietly: stop listening (never waiting for the raw input worker), remove the icon.
    touchpad::set_enabled(false);
    if !tray.0.is_null() {
        let nid = notify_data(tray);
        let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &nid) };
    }
    let icon = TRAY_ICON.swap(0, Ordering::AcqRel);
    if icon != 0 {
        let _ = unsafe { DestroyIcon(HICON(icon as *mut _)) };
    }
    crate::note!("rustytouchpad exiting");
}

/// A release build is a GUI program (so no console window flashes when rustyfiles starts it): for `--send` and `--help`, which
/// are typed into a console, attach to the caller's console so the reply is seen.
fn attach_parent_console() {
    use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
    let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}

fn print_help() {
    println!(
        "rustytouchpad {} - touchpad gestures for RustyFiles\n\
         usage: rustytouchpad [--theme <system|light|dark|black>] [--lang <code>]\n\
         \x20      rustytouchpad --send <command>\n\
         \x20      rustytouchpad --uninstall\n\
         commands: ping, status, activate, enable, disable, toggle, volume-up, volume-down, brightness-up, brightness-down,\n\
         \x20         show-desktop, last-window, play-pause, next, prev, mute on|off,\n\
         \x20         preview volume <0-100> [muted], preview brightness <0-100>, startup [on|off], quit",
        env!("CARGO_PKG_VERSION")
    );
}

/// `--uninstall`: takes the Run entry out and removes the add-on's own settings and log. RustyFiles runs this just before Remove.
fn uninstall() {
    logger::init();
    crate::note!("uninstall requested");
    let _ = startup::set_enabled(false);
    let _ = pipe::send("quit");
    let until = std::time::Instant::now() + Duration::from_millis(900);
    while std::time::Instant::now() < until && pipe::send("ping").is_ok() {
        std::thread::sleep(Duration::from_millis(80));
    }
    logger::close();
    if let Some(dir) = settings::dir() {
        let _ = std::fs::remove_dir_all(dir);
    }
    if let Some(dir) = logger::data_dir() {
        let _ = std::fs::remove_dir_all(dir);
    }
}

fn spawn_actions(rx: Receiver<Action>, act_tx: Sender<Action>, hud_tx: Sender<HudMsg>, sd_tx: Sender<DesktopCmd>) {
    let spawned = std::thread::Builder::new().name("rustytouchpad-actions".into()).spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let mut audio = audio::Audio::new();
        let mut brightness = brightness::Brightness::new();
        // (a single three-finger tap waits a moment for a second one; see Action::ResolveTapThree)
        let mut tap_three_pending: Option<(u64, Instant)> = None;
        let mut tap_three_next_id: u64 = 1;
        while let Ok(action) = rx.recv() {
            match action {
                Action::Gesture(GestureEvent::ShowDesktop) => {
                    crate::note!("gesture: three fingers down -> show desktop");
                    let _ = sd_tx.send(DesktopCmd::Toggle);
                }
                Action::Gesture(GestureEvent::LastWindow) => {
                    crate::note!("gesture: three fingers up -> last window");
                    let _ = sd_tx.send(DesktopCmd::ReturnToLast);
                }
                Action::Gesture(GestureEvent::VolumeUp) => volume_step(&mut audio, 1, &hud_tx),
                Action::Gesture(GestureEvent::VolumeDown) => volume_step(&mut audio, -1, &hud_tx),
                Action::Gesture(GestureEvent::BrightnessUp) => brightness_step(&mut brightness, 1, &hud_tx),
                Action::Gesture(GestureEvent::BrightnessDown) => brightness_step(&mut brightness, -1, &hud_tx),
                Action::Gesture(GestureEvent::TapTwo) => {
                    crate::note!("gesture: two-finger tap -> play/pause");
                    media::play_pause();
                }
                Action::Gesture(GestureEvent::TapThree) => {
                    let now = Instant::now();
                    let double = tap_three_pending.is_some_and(|(_, at)| now.saturating_duration_since(at).as_millis() as u64 <= TAP_THREE_DOUBLE_MS);
                    if double {
                        tap_three_pending = None;
                        crate::note!("gesture: double three-finger tap -> previous track");
                        media::previous_track();
                    } else {
                        let id = tap_three_next_id;
                        tap_three_next_id += 1;
                        tap_three_pending = Some((id, now));
                        let tx = act_tx.clone();
                        std::thread::spawn(move || {
                            std::thread::sleep(Duration::from_millis(TAP_THREE_DOUBLE_MS));
                            let _ = tx.send(Action::ResolveTapThree(id));
                        });
                    }
                }
                Action::ResolveTapThree(id) => {
                    if tap_three_pending.is_some_and(|(pending, _)| pending == id) {
                        tap_three_pending = None;
                        crate::note!("gesture: three-finger tap -> next track");
                        media::next_track();
                    }
                }
                Action::PreviewVolume { level, muted } => {
                    let _ = hud_tx.send(HudMsg::Show { kind: HudKind::Volume, level, muted });
                }
                Action::PreviewBrightness { level } => {
                    let _ = hud_tx.send(HudMsg::Show { kind: HudKind::Brightness, level, muted: false });
                }
                Action::ShowCurrentVolume => match audio.current() {
                    Some(v) => {
                        let _ = hud_tx.send(HudMsg::Show { kind: HudKind::Volume, level: v.level, muted: v.muted });
                    }
                    None => crate::note!("activate: no output device answered"),
                },
                Action::SetMuted(muted) => match audio.set_muted(muted) {
                    Some(v) => {
                        crate::note!("mute: {} (level {}%)", if v.muted { "on" } else { "off" }, (v.level * 100.0).round());
                        let _ = hud_tx.send(HudMsg::Show { kind: HudKind::Volume, level: v.level, muted: v.muted });
                    }
                    None => crate::note!("mute: no output device answered"),
                },
            }
        }
    });
    if let Err(e) = spawned {
        crate::note!("actions: thread did not start: {e}");
    }
}

fn volume_step(audio: &mut audio::Audio, delta: i32, hud_tx: &Sender<HudMsg>) {
    match audio.step(delta) {
        Some(v) => {
            crate::note!("volume {:+}: {}%{}", delta, (v.level * 100.0).round(), if v.muted { " (muted)" } else { "" });
            let _ = hud_tx.send(HudMsg::Show { kind: HudKind::Volume, level: v.level, muted: v.muted });
        }
        None => crate::note!("volume: no output device answered"),
    }
}

fn brightness_step(brightness: &mut brightness::Brightness, delta: i32, hud_tx: &Sender<HudMsg>) {
    match brightness.step(delta) {
        Some(level) => {
            crate::note!("brightness {:+}: {}%", delta, (level * 100.0).round());
            let _ = hud_tx.send(HudMsg::Show { kind: HudKind::Brightness, level, muted: false });
        }
        None => crate::note!("brightness: no display answered"),
    }
}

fn current_ink() -> Arc<Ink> {
    INK.get().and_then(|lock| lock.read().ok().map(|guard| guard.clone())).unwrap_or_else(|| Arc::new(look::ink(&look::Look::from_system("en"))))
}

fn tray_hwnd() -> HWND {
    HWND(TRAY_HWND.load(Ordering::Acquire) as *mut _)
}

fn post_to_tray(message: u32) {
    let hwnd = tray_hwnd();
    if !hwnd.0.is_null() {
        let _ = unsafe { PostMessageW(Some(hwnd), message, WPARAM(0), LPARAM(0)) };
    }
}

fn send_action(action: Action) {
    if let Some(tx) = ACTIONS.get() {
        let _ = tx.send(action);
    }
}

// ---------------------------------------------------------------- the tray window and its menu

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn create_tray_window() -> HWND {
    let instance = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
    let class = w!("RustyTouchpad.Tray");
    let wc = WNDCLASSW { lpfnWndProc: Some(tray_proc), hInstance: instance.into(), lpszClassName: class, ..Default::default() };
    unsafe {
        RegisterClassW(&wc);
    }
    unsafe { CreateWindowExW(Default::default(), class, w!("RustyTouchpad"), WS_OVERLAPPED, 0, 0, 0, 0, None, None, Some(instance.into()), None) }.unwrap_or_default()
}

fn notify_data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    nid
}

fn set_tip(nid: &mut NOTIFYICONDATAW, text: &str) {
    let units: Vec<u16> = text.encode_utf16().take(nid.szTip.len() - 1).collect();
    nid.szTip = [0; 128];
    nid.szTip[..units.len()].copy_from_slice(&units);
}

fn store_icon(icon: HICON) {
    let old = TRAY_ICON.swap(icon.0 as isize, Ordering::AcqRel);
    if old != 0 {
        let _ = unsafe { DestroyIcon(HICON(old as *mut _)) };
    }
}

fn add_tray_icon(hwnd: HWND) {
    let Some(icon) = tray_icon::make_icon(&current_ink()) else {
        crate::note!("tray: icon could not be drawn");
        return;
    };
    let mut nid = notify_data(hwnd);
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY;
    nid.hIcon = icon;
    set_tip(&mut nid, "RustyTouchpad");
    let ok = unsafe { Shell_NotifyIconW(NIM_ADD, &nid) }.as_bool();
    crate::note!("tray: icon added: {ok}");
    if ok {
        store_icon(icon);
    } else {
        let _ = unsafe { DestroyIcon(icon) };
    }
}

fn refresh_tray_icon() {
    let hwnd = tray_hwnd();
    if hwnd.0.is_null() {
        return;
    }
    let Some(icon) = tray_icon::make_icon(&current_ink()) else { return };
    let mut nid = notify_data(hwnd);
    nid.uFlags = NIF_ICON;
    nid.hIcon = icon;
    let ok = unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) }.as_bool();
    if ok {
        store_icon(icon);
        crate::note!("tray: icon redrawn for the new look");
    } else {
        let _ = unsafe { DestroyIcon(icon) };
    }
}

fn show_menu(hwnd: HWND) {
    let ink = current_ink();
    let words = look::words(&ink.lang);
    let enabled = settings::current().enabled;
    let startup_on = startup::is_enabled();
    let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
    let check = |on: bool| if on { MF_CHECKED } else { MF_UNCHECKED };
    let enabled_text = wide(words.enabled);
    let startup_text = wide(words.start_with_windows);
    let exit_text = wide(words.exit);
    unsafe {
        let _ = AppendMenuW(menu, MF_STRING | check(enabled), CMD_ENABLED, PCWSTR(enabled_text.as_ptr()));
        let _ = AppendMenuW(menu, MF_STRING | check(startup_on), CMD_STARTUP, PCWSTR(startup_text.as_ptr()));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, CMD_EXIT, PCWSTR(exit_text.as_ptr()));
    }
    let mut pt = POINT::default();
    let _ = unsafe { GetCursorPos(&mut pt) };
    let _ = unsafe { SetForegroundWindow(hwnd) };
    let picked = unsafe { TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, pt.x, pt.y, Some(0), hwnd, None) };
    let _ = unsafe { PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0)) };
    let _ = unsafe { DestroyMenu(menu) };
    match picked.0 as usize {
        CMD_ENABLED => toggle_enabled(),
        CMD_STARTUP => toggle_startup(),
        CMD_EXIT => post_to_tray(WM_QUIT_REQUEST),
        _ => {}
    }
}

fn toggle_enabled() {
    let on = !settings::current().enabled;
    settings::set_enabled(on);
    touchpad::set_enabled(on);
    crate::note!("gestures {} from the tray", if on { "enabled" } else { "disabled" });
}

fn toggle_startup() {
    let on = !startup::is_enabled();
    match startup::set_enabled(on) {
        Ok(()) => crate::note!("start with Windows {}", if on { "on" } else { "off" }),
        Err(e) => crate::note!("start with Windows failed: {e}"),
    }
}

unsafe extern "system" fn tray_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let taskbar_created = *TASKBAR_CREATED.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) });
    if taskbar_created != 0 && message == taskbar_created {
        // (the shell (rustyfiles' tray host, or Explorer) started again: its icons are gone, put ours back)
        add_tray_icon(hwnd);
        return LRESULT(0);
    }
    match message {
        WM_TRAY => {
            let event = (lparam.0 & 0xFFFF) as u32;
            match event {
                WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(hwnd),
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => send_action(Action::ShowCurrentVolume),
                _ => {}
            }
            LRESULT(0)
        }
        WM_REFRESH_ICON => {
            refresh_tray_icon();
            LRESULT(0)
        }
        WM_QUIT_REQUEST => {
            let _ = unsafe { DestroyWindow(hwnd) };
            LRESULT(0)
        }
        WM_COMMAND => {
            match (wparam.0 & 0xFFFF) as usize {
                CMD_ENABLED => toggle_enabled(),
                CMD_STARTUP => toggle_startup(),
                CMD_EXIT => {
                    let _ = unsafe { DestroyWindow(hwnd) };
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

// ---------------------------------------------------------------- commands over the named pipe

fn handle_command(command: &str) -> String {
    let lower = command.trim().to_ascii_lowercase();
    let mut parts = lower.split_whitespace();
    let first = parts.next().unwrap_or("");
    match first {
        "ping" => "pong".to_string(),
        "status" => format!(
            "enabled={} startup={} version={}",
            if settings::current().enabled { 1 } else { 0 },
            if startup::is_enabled() { 1 } else { 0 },
            env!("CARGO_PKG_VERSION")
        ),
        "activate" => {
            send_action(Action::ShowCurrentVolume);
            "ok".to_string()
        }
        "enable" | "disable" => {
            let on = first == "enable";
            settings::set_enabled(on);
            touchpad::set_enabled(on);
            crate::note!("gestures {} by command", if on { "enabled" } else { "disabled" });
            "ok".to_string()
        }
        "toggle" => {
            let on = !settings::current().enabled;
            settings::set_enabled(on);
            touchpad::set_enabled(on);
            crate::note!("gestures {} by command", if on { "enabled" } else { "disabled" });
            if on { "enabled".to_string() } else { "disabled".to_string() }
        }
        "startup" => match parts.next() {
            Some("on") => match startup::set_enabled(true) {
                Ok(()) => "ok".to_string(),
                Err(e) => format!("error: {e}"),
            },
            Some("off") => match startup::set_enabled(false) {
                Ok(()) => "ok".to_string(),
                Err(e) => format!("error: {e}"),
            },
            _ => if startup::is_enabled() { "on".to_string() } else { "off".to_string() },
        },
        "quit" => {
            // (the reply must reach the caller before the process goes)
            crate::note!("quit requested over the pipe");
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_millis(180));
                post_to_tray(WM_QUIT_REQUEST);
            });
            "bye".to_string()
        }
        "volume-up" => {
            send_action(Action::Gesture(GestureEvent::VolumeUp));
            "ok".to_string()
        }
        "volume-down" => {
            send_action(Action::Gesture(GestureEvent::VolumeDown));
            "ok".to_string()
        }
        "brightness-up" => {
            send_action(Action::Gesture(GestureEvent::BrightnessUp));
            "ok".to_string()
        }
        "brightness-down" => {
            send_action(Action::Gesture(GestureEvent::BrightnessDown));
            "ok".to_string()
        }
        "show-desktop" => {
            send_action(Action::Gesture(GestureEvent::ShowDesktop));
            "ok".to_string()
        }
        "last-window" => {
            send_action(Action::Gesture(GestureEvent::LastWindow));
            "ok".to_string()
        }
        "play-pause" => {
            send_action(Action::Gesture(GestureEvent::TapTwo));
            "ok".to_string()
        }
        "next" => {
            send_action(Action::Gesture(GestureEvent::TapThree));
            "ok".to_string()
        }
        "prev" => {
            // (two three-finger taps in quick succession: the second turns the pending first into "previous")
            send_action(Action::Gesture(GestureEvent::TapThree));
            send_action(Action::Gesture(GestureEvent::TapThree));
            "ok".to_string()
        }
        "mute" => match parts.next() {
            Some("on") | Some("true") | Some("1") => {
                send_action(Action::SetMuted(true));
                "ok".to_string()
            }
            Some("off") | Some("false") | Some("0") => {
                send_action(Action::SetMuted(false));
                "ok".to_string()
            }
            _ => "usage: mute on|off".to_string(),
        },
        "preview" => match parts.next() {
            Some("volume") => {
                let level = parts.next().and_then(|v| v.parse::<f32>().ok()).map(|v| v / 100.0).unwrap_or(0.5).clamp(0.0, 1.0);
                let muted = matches!(parts.next(), Some("muted") | Some("true") | Some("1"));
                send_action(Action::PreviewVolume { level, muted });
                "ok".to_string()
            }
            Some("brightness") => {
                let level = parts.next().and_then(|v| v.parse::<f32>().ok()).map(|v| v / 100.0).unwrap_or(0.5).clamp(0.0, 1.0);
                send_action(Action::PreviewBrightness { level });
                "ok".to_string()
            }
            _ => "usage: preview volume <0-100> [muted] | preview brightness <0-100>".to_string(),
        },
        "" => "error: empty command".to_string(),
        other => format!("error: unknown command {other}"),
    }
}

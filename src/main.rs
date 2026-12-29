//! RustyTouchpad: touchpad gestures for RustyFiles as a standalone add-on.
//!
//! The gestures come from the touchpad's raw HID reports (`touchpad`), so they work wherever the pointer is. What each gesture
//! does is chosen in the launcher (`launcher`, opened from the tray, `--launcher`, or `--send launcher`) and saved in
//! `%APPDATA%\rustytouchpad\settings.json`: every swipe direction, tap and double tap of two, three and four fingers, tuning
//! (distances, tap times, step size, inverted axes, unmute), and the HUD's theme, material and position.
//! The default map is the add-on's original behaviour: three fingers down shows the desktop, three fingers up goes back to the
//! last window, four fingers change the volume and brightness in smooth 1% steps, two fingers tap toggles play/pause, three
//! fingers tap goes to the next track and two quick ones to the previous. Two-finger swipes, the two-finger double tap and the
//! four-finger double tap are `none` until someone gives them an action.
//!
//! Brightness steps show the same capsule as volume steps, on every display. A step of the built-in panel makes Windows
//! announce the change to RustyFiles too, whose HyperIsland would raise its own capsule in the same spot for about two seconds
//! when RustyFiles is the shell and HyperIsland is on; `rustyfiles` hides that one window for the moment so only the add-on's
//! capsule is seen (the launcher's 0.3.0 "one capsule" switch, which left brightness to HyperIsland's look, is gone).
//!
//! The HUD capsule (`hud`) follows RustyFiles' look (`look`, watched live, with the launcher's overrides) and the tray icon's
//! menu turns the gestures on or off, opens the launcher, starts the add-on with Windows, or exits.
//!
//! Control from the outside: a second start asks the running copy for a sign of life; `--send <command>` talks to the running
//! copy over its named pipe (`pipe`); `--uninstall` removes the start-with-Windows entry and the add-on's own settings and log.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod audio;
mod brightness;
mod canvas;
mod gfx;
mod hud;
mod i18n;
mod launcher;
mod logger;
mod look;
mod media;
mod pipe;
mod rustyfiles;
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
use look::{Ink, Look};
use settings::{GestureSlot, Settings};
use showdesktop::DesktopCmd;
use touchpad::{Dir, GestureEvent};

/// What the action thread carries out, one at a time: a recognised gesture, a slot triggered by hand (`--send trigger`), an
/// action run by id (`--send action`), a HUD preview, or a mute toggle.
enum Action {
    Gesture(GestureEvent),
    TriggerSlot(GestureSlot),
    RunAction(String),
    /// The double-tap window of a pending single tap ran out (`fingers`: two, three or four; `id`: which pending tap).
    ResolveTap { fingers: u8, id: u64 },
    PreviewVolume { level: f32, muted: bool },
    PreviewBrightness { level: f32 },
    ShowCurrentVolume,
    SetMuted(bool),
}

const WM_TRAY: u32 = WM_APP + 1;
const WM_REFRESH_ICON: u32 = WM_APP + 2;
const WM_QUIT_REQUEST: u32 = WM_APP + 3;
const WM_OPEN_LAUNCHER: u32 = WM_APP + 4;

const CMD_OPEN: usize = 1000;
const CMD_ENABLED: usize = 1001;
const CMD_STARTUP: usize = 1002;
const CMD_EXIT: usize = 1003;

static ACTIONS: OnceLock<Sender<Action>> = OnceLock::new();
static HUD: OnceLock<Sender<HudMsg>> = OnceLock::new();
static LOOK: OnceLock<RwLock<Look>> = OnceLock::new();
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
    let want_launcher = args.iter().any(|a| a == "--launcher" || a == "--settings");
    let mut cli_lang = String::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            // (`--theme` is accepted and ignored: the HUD draws in RustyFiles' look, or the launcher's theme choice)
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
        // another copy is in charge: ask it for the launcher or a sign of life, then leave
        let command = if want_launcher { "launcher" } else { "activate" };
        for _ in 0..12 {
            if pipe::send(command).is_ok() {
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
    let s_now = settings::current();
    let ink_now = Arc::new(look::ink_for(&look_now, &s_now.hud));
    let _ = LOOK.set(RwLock::new(look_now.clone()));
    let _ = INK.set(RwLock::new(ink_now.clone()));
    crate::note!(
        "look: {:?} -> {} theme, material {}, language {}, accent #{:06X}; settings: enabled {}, {} gestures",
        look_path,
        look_now.theme,
        ink_now.material.label(),
        look_now.language,
        look_now.accent.argb() & 0x00FF_FFFF,
        s_now.enabled,
        GestureSlot::ALL.iter().filter(|slot| s_now.gestures.get(**slot) != "none").count()
    );

    // The HUD thread, then the action thread (gestures, actions, volume, brightness, Show Desktop).
    let (hud_tx, hud_rx) = channel::<HudMsg>();
    let _ = HUD.set(hud_tx.clone());
    hud::spawn(hud_rx, ink_now);
    let sd_tx = showdesktop::spawn_worker();
    let (act_tx, act_rx) = channel::<Action>();
    let _ = ACTIONS.set(act_tx.clone());
    spawn_actions(act_rx, act_tx.clone(), hud_tx.clone(), sd_tx);

    // The touchpad worker hands its gestures to the action thread; the settings decide what each one does.
    let gesture_tx = act_tx.clone();
    touchpad::set_handler(Some(Box::new(move |event| {
        let _ = gesture_tx.send(Action::Gesture(event));
    })));
    apply_settings();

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

    // Follow RustyFiles' look (theme, colours, accent, font, text size, language, material) while running.
    look::watch(look_path.clone(), look_now, move |new_look| {
        if let Some(lock) = LOOK.get() {
            if let Ok(mut guard) = lock.write() {
                *guard = new_look.clone();
            }
        }
        apply_settings();
        crate::note!(
            "look: changed -> {} theme, material {}, language {}, accent #{:06X}, font {} / {}%",
            new_look.theme,
            new_look.material,
            new_look.language,
            new_look.accent.argb() & 0x00FF_FFFF,
            new_look.font,
            new_look.text_percent
        );
    });

    if want_launcher {
        let _ = launcher::open();
    }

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
         usage: rustytouchpad [--launcher] [--lang <code>]\n\
         \x20      rustytouchpad --send <command>\n\
         \x20      rustytouchpad --uninstall\n\
         commands: ping, status, activate, launcher, enable, disable, toggle,\n\
         \x20         trigger <slot> (tap2, tap2_double, two_up, two_down, two_left, two_right,\n\
         \x20                         tap3, tap3_double, three_up, three_down, three_left, three_right,\n\
         \x20                         tap4, tap4_double, four_up, four_down, four_left, four_right),\n\
         \x20         set <slot> <action id> (changes one gesture's action, as the launcher's dropdown does),\n\
         \x20         action <id> (any action of the launcher, e.g. show_desktop, volume_up, next_track, copy),\n\
         \x20         volume-up, volume-down, brightness-up, brightness-down, show-desktop, last-window, play-pause, next, prev,\n\
         \x20         mute on|off, preview volume <0-100> [muted], preview brightness <0-100>, startup [on|off], reset, quit",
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

/// The RustyFiles look in force (the look file, or the system theme when there is none).
pub(crate) fn current_look() -> Look {
    LOOK.get().and_then(|lock| lock.read().ok().map(|guard| guard.clone())).unwrap_or_else(|| Look::from_system("en"))
}

/// The HUD's resolved look now (look + the launcher's theme/material/position/show choices).
pub(crate) fn current_ink() -> Arc<Ink> {
    INK.get().and_then(|lock| lock.read().ok().map(|guard| guard.clone())).unwrap_or_else(|| Arc::new(look::ink_for(&current_look(), &settings::current().hud)))
}

fn update_ink(new_ink: Arc<Ink>) -> bool {
    let Some(lock) = INK.get() else { return false };
    let changed = {
        let mut guard = lock.write().unwrap_or_else(|poison| poison.into_inner());
        if *guard == new_ink {
            false
        } else {
            *guard = new_ink.clone();
            true
        }
    };
    if changed {
        if let Some(tx) = HUD.get() {
            let _ = tx.send(HudMsg::Look(new_ink));
        }
        post_to_tray(WM_REFRESH_ICON);
    }
    changed
}

/// Pushes the current settings everywhere they are read: the recogniser's distances and tap time, whether gestures are on, and
/// the HUD's resolved look (theme, material, position, show) for the HUD thread and the tray icon. Called at start, whenever the
/// launcher changes a setting and whenever look.json changes.
pub(crate) fn apply_settings() {
    let s = settings::current();
    touchpad::set_config(touchpad::Config {
        four_start_mm: s.tuning.swipe_start_mm as f64,
        step_mm: s.tuning.step_mm as f64,
        three_start_mm: s.tuning.three_finger_mm as f64,
        tap_ms: s.tuning.tap_ms as u64,
    });
    touchpad::set_enabled(s.enabled);
    let new_ink = Arc::new(look::ink_for(&current_look(), &s.hud));
    if update_ink(new_ink) {
        crate::note!(
            "look: applied theme {} / material {} / position {} (show {})",
            s.hud.theme,
            look::ink_for(&current_look(), &s.hud).material.label(),
            s.hud.position,
            s.hud.show
        );
    }
}

fn spawn_actions(rx: Receiver<Action>, act_tx: Sender<Action>, hud_tx: Sender<HudMsg>, sd_tx: Sender<DesktopCmd>) {
    let spawned = std::thread::Builder::new().name("rustytouchpad-actions".into()).spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let mut audio = audio::Audio::new();
        let mut brightness = brightness::Brightness::new();
        // (every single tap waits the double-tap window for a second tap of the same finger count; see Action::ResolveTap)
        let mut taps = TapTracker::default();
        while let Ok(action) = rx.recv() {
            let s = settings::current();
            match action {
                Action::Gesture(GestureEvent::Tap { fingers }) => {
                    let Some((_, double)) = tap_slots(fingers) else { continue };
                    let window = s.tuning.double_tap_ms as u64;
                    match taps.tap(fingers, Instant::now(), window) {
                        Some(TapOutcome::Double) => {
                            crate::note!("gesture: {} x2", tap_words(fingers));
                            run_gesture_action(double, true, &s, &mut audio, &mut brightness, &hud_tx, &sd_tx);
                        }
                        Some(TapOutcome::Pending(id)) => {
                            let tx = act_tx.clone();
                            std::thread::spawn(move || {
                                std::thread::sleep(Duration::from_millis(window));
                                let _ = tx.send(Action::ResolveTap { fingers, id });
                            });
                        }
                        None => {}
                    }
                }
                Action::Gesture(GestureEvent::Swipe { fingers, dir, first }) => {
                    let dir = invert_dir(dir, &s.tuning);
                    if let Some(slot) = swipe_slot(fingers, dir) {
                        run_gesture_action(slot, first, &s, &mut audio, &mut brightness, &hud_tx, &sd_tx);
                    }
                }
                Action::TriggerSlot(slot) => {
                    crate::note!("trigger: {}", slot.key());
                    run_gesture_action(slot, true, &s, &mut audio, &mut brightness, &hud_tx, &sd_tx);
                }
                Action::RunAction(id) => {
                    crate::note!("action requested: {id}");
                    run_action(&id, &s, &mut audio, &mut brightness, &hud_tx, &sd_tx);
                }
                Action::ResolveTap { fingers, id } => {
                    if taps.resolve(fingers, id) {
                        if let Some((single, _)) = tap_slots(fingers) {
                            crate::note!("gesture: {}", tap_words(fingers));
                            run_gesture_action(single, true, &s, &mut audio, &mut brightness, &hud_tx, &sd_tx);
                        }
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

/// What a tap turns out to be once the double-tap window has passed, or a second tap came inside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TapOutcome {
    /// A second tap of the same finger count came within the window: run the double-tap slot now.
    Double,
    /// A first tap: wait for the window to pass (timer `id`) before running the single-tap slot.
    Pending(u64),
}

/// Single taps waiting out the double-tap window, one per finger count (two, three and four fingers), so a two-finger tap
/// never pairs with a three-finger one. Pure.
#[derive(Default)]
struct TapTracker {
    pending: [Option<(u64, Instant)>; 5],
    next_id: u64,
}

impl TapTracker {
    /// A tap of `fingers` fingers finished at `now`: a double tap when the same finger count is still waiting and `now` is
    /// within `window_ms` of it, else a new pending single tap with its timer id. `None` for a finger count that is no tap.
    fn tap(&mut self, fingers: u8, now: Instant, window_ms: u64) -> Option<TapOutcome> {
        if !(2..=4).contains(&fingers) {
            return None;
        }
        let slot = self.pending.get_mut(fingers as usize)?;
        let double = slot.is_some_and(|(_, at)| now.saturating_duration_since(at).as_millis() as u64 <= window_ms);
        if double {
            *slot = None;
            return Some(TapOutcome::Double);
        }
        let id = self.next_id;
        self.next_id += 1;
        *slot = Some((id, now));
        Some(TapOutcome::Pending(id))
    }

    /// The timer of pending tap `id` for `fingers` ran out: true when that tap is still waiting (no second tap came in
    /// time). A timer of a tap that was already paired (or replaced) does nothing.
    fn resolve(&mut self, fingers: u8, id: u64) -> bool {
        if !(2..=4).contains(&fingers) {
            return false;
        }
        let Some(slot) = self.pending.get_mut(fingers as usize) else { return false };
        if slot.is_some_and(|(pending, _)| pending == id) {
            *slot = None;
            true
        } else {
            false
        }
    }
}

/// The single-tap and double-tap slots of a finger count (two, three or four). Pure.
fn tap_slots(fingers: u8) -> Option<(GestureSlot, GestureSlot)> {
    match fingers {
        2 => Some((GestureSlot::Tap2, GestureSlot::Tap2Double)),
        3 => Some((GestureSlot::Tap3, GestureSlot::Tap3Double)),
        4 => Some((GestureSlot::Tap4, GestureSlot::Tap4Double)),
        _ => None,
    }
}

/// The swipe slot of a finger count and direction (two, three or four fingers). Pure.
fn swipe_slot(fingers: u8, dir: Dir) -> Option<GestureSlot> {
    Some(match (fingers, dir) {
        (2, Dir::Up) => GestureSlot::TwoUp,
        (2, Dir::Down) => GestureSlot::TwoDown,
        (2, Dir::Left) => GestureSlot::TwoLeft,
        (2, Dir::Right) => GestureSlot::TwoRight,
        (3, Dir::Up) => GestureSlot::ThreeUp,
        (3, Dir::Down) => GestureSlot::ThreeDown,
        (3, Dir::Left) => GestureSlot::ThreeLeft,
        (3, Dir::Right) => GestureSlot::ThreeRight,
        (4, Dir::Up) => GestureSlot::FourUp,
        (4, Dir::Down) => GestureSlot::FourDown,
        (4, Dir::Left) => GestureSlot::FourLeft,
        (4, Dir::Right) => GestureSlot::FourRight,
        _ => return None,
    })
}

/// The gesture's name for the log: "two-finger tap", "three-finger tap", "four-finger tap". Pure.
fn tap_words(fingers: u8) -> &'static str {
    match fingers {
        2 => "two-finger tap",
        3 => "three-finger tap",
        4 => "four-finger tap",
        _ => "tap",
    }
}

/// Applies the tuning's "swap up / down" and "swap left / right" switches to a swipe's direction. Pure.
fn invert_dir(dir: Dir, t: &settings::Tuning) -> Dir {
    match dir {
        Dir::Up if t.invert_vertical => Dir::Down,
        Dir::Down if t.invert_vertical => Dir::Up,
        Dir::Left if t.invert_horizontal => Dir::Right,
        Dir::Right if t.invert_horizontal => Dir::Left,
        other => other,
    }
}

/// Runs the action the settings give `slot`, if it applies: a swipe's later steps only run step actions (sound and brightness
/// levels); every other action fires once, on the swipe's first step (or its tap).
fn run_gesture_action(slot: GestureSlot, first: bool, s: &Settings, audio: &mut audio::Audio, brightness: &mut brightness::Brightness, hud_tx: &Sender<HudMsg>, sd_tx: &Sender<DesktopCmd>) {
    let action = s.gestures.get(slot).to_string();
    if action == "none" {
        return;
    }
    if !first && !actions::is_step(&action) {
        return;
    }
    crate::note!("gesture: {} ({}) -> {action}", slot.key(), if first { "first" } else { "step" });
    run_action(&action, s, audio, brightness, hud_tx, sd_tx);
}

/// Carries one action out. The sound and brightness steps use Core Audio and the display handles (and show the HUD); Show
/// Desktop goes to its worker; the media keys have their own sender; everything else is in `actions::run`.
fn run_action(action: &str, s: &Settings, audio: &mut audio::Audio, brightness: &mut brightness::Brightness, hud_tx: &Sender<HudMsg>, sd_tx: &Sender<DesktopCmd>) {
    let step = s.tuning.step_percent as f32 / 100.0;
    match action {
        "none" => {}
        "show_desktop" => {
            let _ = sd_tx.send(DesktopCmd::Toggle);
        }
        "last_window" => {
            let _ = sd_tx.send(DesktopCmd::ReturnToLast);
        }
        "volume_up" => volume_step(audio, 1, step, s.tuning.unmute_on_volume_up, hud_tx),
        "volume_down" => volume_step(audio, -1, step, false, hud_tx),
        "volume_mute" => match audio.toggle_muted() {
            Some(v) => {
                crate::note!("volume: mute {}", if v.muted { "on" } else { "off" });
                let _ = hud_tx.send(HudMsg::Show { kind: HudKind::Volume, level: v.level, muted: v.muted });
            }
            None => crate::note!("volume: no output device answered"),
        },
        "brightness_up" => brightness_step(brightness, 1, step, hud_tx),
        "brightness_down" => brightness_step(brightness, -1, step, hud_tx),
        "play_pause" => {
            media::play_pause();
        }
        "next_track" => {
            media::next_track();
        }
        "prev_track" => {
            media::previous_track();
        }
        "stop_media" => {
            media::stop_media();
        }
        other => {
            actions::run(other);
        }
    }
}

fn volume_step(audio: &mut audio::Audio, delta: i32, step: f32, unmute_on_up: bool, hud_tx: &Sender<HudMsg>) {
    match audio.step(delta, step, unmute_on_up) {
        Some(v) => {
            crate::note!(
                "volume {:+} step {}%: {}%{}",
                delta,
                (step * 100.0).round() as i32,
                (v.level * 100.0).round(),
                if v.muted { " (muted)" } else { "" }
            );
            let _ = hud_tx.send(HudMsg::Show { kind: HudKind::Volume, level: v.level, muted: v.muted });
        }
        None => crate::note!("volume: no output device answered"),
    }
}

/// One brightness step and its capsule: always the add-on's own capsule, the same one volume steps show. A step of the
/// built-in panel (`\\.\LCD`) makes Windows announce the change to every listener, RustyFiles included: when RustyFiles is the
/// shell and its own HyperIsland capsule would come up in the same spot, the add-on hides that window for the moment, so only
/// the add-on's capsule is seen. A DDC/CI monitor's step is heard by nobody else.
fn brightness_step(brightness: &mut brightness::Brightness, delta: i32, step: f32, hud_tx: &Sender<HudMsg>) {
    match brightness.step(delta, step) {
        Some((level, source)) => {
            // (started before anything else in this step, so the watcher is watching by the time RustyFiles' window comes up)
            if source == brightness::Source::Lcd && rustyfiles::shows_own_brightness_capsule() {
                rustyfiles::suppress_own_brightness_capsule();
            }
            crate::note!("brightness {:+} step {}%: {}%", delta, (step * 100.0).round() as i32, (level * 100.0).round() as i32);
            let _ = hud_tx.send(HudMsg::Show { kind: HudKind::Brightness, level, muted: false });
        }
        None => crate::note!("brightness: no display answered"),
    }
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
    let open_text = wide(i18n::text(i18n::is_korean(&ink.lang), "Open RustyTouchpad…"));
    let enabled_text = wide(words.enabled);
    let startup_text = wide(words.start_with_windows);
    let exit_text = wide(words.exit);
    unsafe {
        let _ = AppendMenuW(menu, MF_STRING, CMD_OPEN, PCWSTR(open_text.as_ptr()));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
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
        CMD_OPEN => {
            let _ = launcher::open();
        }
        CMD_ENABLED => toggle_enabled(),
        CMD_STARTUP => toggle_startup(),
        CMD_EXIT => post_to_tray(WM_QUIT_REQUEST),
        _ => {}
    }
}

fn toggle_enabled() {
    let on = !settings::current().enabled;
    settings::update(|s| s.enabled = on);
    apply_settings();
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
                // (a left click opens the launcher, like Touch's tray icon opens its settings)
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => post_to_tray(WM_OPEN_LAUNCHER),
                _ => {}
            }
            LRESULT(0)
        }
        WM_REFRESH_ICON => {
            refresh_tray_icon();
            LRESULT(0)
        }
        WM_OPEN_LAUNCHER => {
            let _ = launcher::open();
            LRESULT(0)
        }
        WM_QUIT_REQUEST => {
            let _ = unsafe { DestroyWindow(hwnd) };
            LRESULT(0)
        }
        WM_COMMAND => {
            match (wparam.0 & 0xFFFF) as usize {
                CMD_OPEN => {
                    let _ = launcher::open();
                }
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
    let rest: Vec<&str> = parts.collect();
    match first {
        "ping" => "pong".to_string(),
        "status" => format!(
            "enabled={} startup={} hud_theme={} hud_material={} hud_position={} version={}",
            if settings::current().enabled { 1 } else { 0 },
            if startup::is_enabled() { 1 } else { 0 },
            settings::current().hud.theme,
            settings::current().hud.material,
            settings::current().hud.position,
            env!("CARGO_PKG_VERSION")
        ),
        "activate" => {
            send_action(Action::ShowCurrentVolume);
            "ok".to_string()
        }
        "launcher" | "settings" => {
            post_to_tray(WM_OPEN_LAUNCHER);
            "ok".to_string()
        }
        "enable" | "disable" => {
            let on = first == "enable";
            settings::update(|s| s.enabled = on);
            apply_settings();
            crate::note!("gestures {} by command", if on { "enabled" } else { "disabled" });
            "ok".to_string()
        }
        "toggle" => {
            let on = !settings::current().enabled;
            settings::update(|s| s.enabled = on);
            apply_settings();
            crate::note!("gestures {} by command", if on { "enabled" } else { "disabled" });
            if on { "enabled".to_string() } else { "disabled".to_string() }
        }
        "startup" => match rest.first().copied() {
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
        "reset" => {
            settings::update(|s| *s = Settings::default());
            apply_settings();
            "ok".to_string()
        }
        "trigger" => match rest.first().and_then(|key| GestureSlot::from_key(key)) {
            Some(slot) => {
                send_action(Action::TriggerSlot(slot));
                "ok".to_string()
            }
            None => "usage: trigger <tap2|tap2_double|two_up|two_down|two_left|two_right|tap3|tap3_double|three_up|three_down|three_left|three_right|tap4|tap4_double|four_up|four_down|four_left|four_right>".to_string(),
        },
        "set" => match (rest.first().and_then(|key| GestureSlot::from_key(key)), rest.get(1).copied()) {
            (Some(slot), Some(action)) if actions::ACTIONS.iter().any(|a| a.id == action) => {
                settings::update(|s| s.gestures.set(slot, action));
                apply_settings();
                "ok".to_string()
            }
            _ => "usage: set <slot> <action id>".to_string(),
        },
        "action" => {
            let id = rest.join(" ");
            if actions::ACTIONS.iter().any(|a| a.id == id) {
                send_action(Action::RunAction(id));
                "ok".to_string()
            } else {
                format!("error: unknown action {id}")
            }
        }
        // The original commands, kept for scripts: each runs its action through the same path a gesture takes.
        "show-desktop" => {
            send_action(Action::RunAction("show_desktop".into()));
            "ok".to_string()
        }
        "last-window" => {
            send_action(Action::RunAction("last_window".into()));
            "ok".to_string()
        }
        "play-pause" => {
            send_action(Action::RunAction("play_pause".into()));
            "ok".to_string()
        }
        "next" => {
            send_action(Action::RunAction("next_track".into()));
            "ok".to_string()
        }
        "prev" => {
            send_action(Action::RunAction("prev_track".into()));
            "ok".to_string()
        }
        "volume-up" => {
            send_action(Action::RunAction("volume_up".into()));
            "ok".to_string()
        }
        "volume-down" => {
            send_action(Action::RunAction("volume_down".into()));
            "ok".to_string()
        }
        "brightness-up" => {
            send_action(Action::RunAction("brightness_up".into()));
            "ok".to_string()
        }
        "brightness-down" => {
            send_action(Action::RunAction("brightness_down".into()));
            "ok".to_string()
        }
        "mute" => match rest.first().copied() {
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
        "preview" => match rest.first().copied() {
            Some("volume") => {
                let level = rest.get(1).and_then(|v| v.parse::<f32>().ok()).map(|v| v / 100.0).unwrap_or(0.5).clamp(0.0, 1.0);
                let muted = matches!(rest.get(2).copied(), Some("muted") | Some("true") | Some("1"));
                send_action(Action::PreviewVolume { level, muted });
                "ok".to_string()
            }
            Some("brightness") => {
                let level = rest.get(1).and_then(|v| v.parse::<f32>().ok()).map(|v| v / 100.0).unwrap_or(0.5).clamp(0.0, 1.0);
                send_action(Action::PreviewBrightness { level });
                "ok".to_string()
            }
            _ => "usage: preview volume <0-100> [muted] | preview brightness <0-100>".to_string(),
        },
        "" => "error: empty command".to_string(),
        other => format!("error: unknown command {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_invert_switches_swap_only_the_axes_they_name() {
        let plain = settings::Tuning::default();
        for dir in [Dir::Up, Dir::Down, Dir::Left, Dir::Right] {
            assert_eq!(invert_dir(dir, &plain), dir);
        }
        let vertical = settings::Tuning { invert_vertical: true, ..settings::Tuning::default() };
        assert_eq!(invert_dir(Dir::Up, &vertical), Dir::Down);
        assert_eq!(invert_dir(Dir::Down, &vertical), Dir::Up);
        assert_eq!(invert_dir(Dir::Left, &vertical), Dir::Left);
        assert_eq!(invert_dir(Dir::Right, &vertical), Dir::Right);
        let both = settings::Tuning { invert_vertical: true, invert_horizontal: true, ..settings::Tuning::default() };
        assert_eq!(invert_dir(Dir::Left, &both), Dir::Right);
        assert_eq!(invert_dir(Dir::Up, &both), Dir::Down);
    }

    #[test]
    fn taps_pair_only_with_the_same_finger_count_inside_the_window() {
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let mut taps = TapTracker::default();
        let Some(TapOutcome::Pending(two)) = taps.tap(2, ms(0), 360) else { panic!("a first two-finger tap waits") };
        let Some(TapOutcome::Pending(three)) = taps.tap(3, ms(100), 360) else { panic!("a three-finger tap waits on its own") };
        assert_eq!(taps.tap(2, ms(300), 360), Some(TapOutcome::Double), "a second two-finger tap inside the window is a double tap");
        assert!(!taps.resolve(2, two), "the paired two-finger tap's timer does nothing");
        assert!(taps.resolve(3, three), "the three-finger tap was not paired by the two-finger double tap");
        assert!(!taps.resolve(3, three), "a single tap fires once");
        let Some(TapOutcome::Pending(four)) = taps.tap(4, ms(500), 360) else { panic!("a four-finger tap waits") };
        assert_eq!(taps.tap(4, ms(860), 360), Some(TapOutcome::Double), "exactly the window is still inside it");
        let Some(TapOutcome::Pending(later)) = taps.tap(4, ms(900), 360) else { panic!("after a double tap the next tap is a fresh single one") };
        assert!(later != four);
        assert!(!taps.resolve(4, four), "the replaced four-finger tap's timer does nothing");
        assert!(matches!(taps.tap(4, ms(1300), 360), Some(TapOutcome::Pending(_))), "past the window a second tap is a new single tap, not a double");
        assert_eq!(taps.tap(5, ms(0), 360), None);
        assert_eq!(taps.tap(1, ms(0), 360), None);
    }

    #[test]
    fn every_finger_count_maps_to_its_tap_and_swipe_slots() {
        assert_eq!(tap_slots(2), Some((GestureSlot::Tap2, GestureSlot::Tap2Double)));
        assert_eq!(tap_slots(3), Some((GestureSlot::Tap3, GestureSlot::Tap3Double)));
        assert_eq!(tap_slots(4), Some((GestureSlot::Tap4, GestureSlot::Tap4Double)));
        assert_eq!(tap_slots(1), None);
        assert_eq!(tap_slots(5), None);
        let mut reached = Vec::new();
        for fingers in [2u8, 3, 4] {
            let (single, double) = tap_slots(fingers).unwrap();
            assert_eq!(single.fingers(), fingers);
            assert_eq!(double.fingers(), fingers);
            reached.push(single);
            reached.push(double);
            for dir in [Dir::Up, Dir::Down, Dir::Left, Dir::Right] {
                let slot = swipe_slot(fingers, dir).unwrap();
                assert_eq!(slot.fingers(), fingers);
                assert!(slot.key().ends_with(match dir {
                    Dir::Up => "up",
                    Dir::Down => "down",
                    Dir::Left => "left",
                    Dir::Right => "right",
                }));
                reached.push(slot);
            }
        }
        assert_eq!(swipe_slot(1, Dir::Up), None);
        assert_eq!(swipe_slot(5, Dir::Up), None);
        for slot in GestureSlot::ALL {
            assert!(reached.contains(&slot), "{slot:?} is reachable by a gesture");
        }
        let flipped = settings::Tuning { invert_vertical: true, invert_horizontal: true, ..settings::Tuning::default() };
        assert_eq!(swipe_slot(2, invert_dir(Dir::Up, &flipped)), Some(GestureSlot::TwoDown));
        assert_eq!(swipe_slot(2, invert_dir(Dir::Left, &flipped)), Some(GestureSlot::TwoRight));
        assert_eq!(swipe_slot(3, invert_dir(Dir::Down, &flipped)), Some(GestureSlot::ThreeUp));
    }
}

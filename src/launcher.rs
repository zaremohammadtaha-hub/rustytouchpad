//! The launcher window: one native window drawn with GDI+ into a layered surface (rounded, with its own shadow), where every
//! gesture's action, the tuning (distances, tap times, step size, inverted axes, unmute) and the HUD's theme, material and
//! position can be chosen. Everything applies at once to the running add-on: the same process owns the gesture worker, the HUD
//! and the tray icon, so a change is written to `settings.json`, pushed to the recogniser and the HUD, and shown in the live
//! preview in the Appearance tab.
//!
//! Opened from the tray menu ("Open RustyTouchpad…"), by a left click on the tray icon, by `rustytouchpad.exe --launcher`, or by
//! `--send launcher` to a running copy. Closing it leaves the add-on running in the tray.

use std::sync::atomic::{AtomicIsize, Ordering};

use windows::core::{PCWSTR, w};
use windows::Win32::Foundation::{HMODULE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{ClientToScreen, ValidateRect};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow, GetCursorPos, GetSystemMetrics, GetWindowLongPtrW, GetWindowRect, HWND_NOTOPMOST, HWND_TOPMOST, ICON_BIG, ICON_SMALL,
    IMAGE_ICON, IsIconic, LR_DEFAULTCOLOR, LR_SHARED, LoadImageW, MF_CHECKED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, PostMessageW, RegisterClassW, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_RESTORE, SW_SHOW, SendMessageW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu,
    GWLP_USERDATA, HTCAPTION, HTCLIENT, WM_CLOSE, WM_NULL, WM_SETICON, WS_EX_APPWINDOW, WS_EX_LAYERED, WS_POPUP,
};

use crate::actions::ACTIONS;
use crate::canvas::Canvas;
use crate::gfx::{Align, Gfx};
use crate::hud::{self, HudKind};
use crate::look::{Col, HUD_MATERIALS, HUD_POSITIONS, HUD_THEMES, Ink};
use crate::settings::{self, GestureSlot, Settings};
use crate::startup;

const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_NCHITTEST: u32 = 0x0084;
const WM_KEYDOWN: u32 = 0x0100;
const WM_PAINT: u32 = 0x000F;
const WM_ERASEBKGND: u32 = 0x0014;
const WM_MOVE: u32 = 0x0003;
const WM_NCDESTROY: u32 = 0x0082;

/// Room around the body for the shadow (logical px).
const PAD: f32 = 24.0;
const BODY_W: f32 = 960.0;
const BODY_H: f32 = 690.0;
const CANVAS_W: f32 = BODY_W + 2.0 * PAD;
const CANVAS_H: f32 = BODY_H + 2.0 * PAD;
const SIDEBAR_W: f32 = 206.0;
const MAIN_X: f32 = SIDEBAR_W + 24.0;
const MAIN_W: f32 = BODY_W - MAIN_X - 26.0;
const TOP: f32 = 104.0;

static LAUNCHER_HWND: AtomicIsize = AtomicIsize::new(0);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tab {
    Gestures,
    Tuning,
    Appearance,
    General,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SliderId {
    Start,
    Step,
    ThreeStart,
    StepPercent,
    TapMs,
    DoubleMs,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ToggleId {
    Enabled,
    Startup,
    ShowHud,
    InvertV,
    InvertH,
    Unmute,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum BtnId {
    ResetGestures,
    ResetAll,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Id {
    Tab(Tab),
    Close,
    Gesture(GestureSlot),
    Slider(SliderId),
    Toggle(ToggleId),
    ChipTheme(usize),
    ChipMaterial(usize),
    ChipPos(usize),
    Button(BtnId),
}

#[derive(Clone, Copy)]
struct Region {
    id: Id,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Region {
    fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x <= self.x + self.w && y >= self.y && y <= self.y + self.h
    }
}

#[derive(Clone, Copy)]
struct SliderDef {
    id: SliderId,
    label: &'static str,
    min: f32,
    max: f32,
    step: f32,
    percent: bool,
    ms: bool,
}

const SLIDERS: [SliderDef; 6] = [
    SliderDef { id: SliderId::Start, label: "Swipe start distance (two and four fingers)", min: 3.0, max: 15.0, step: 0.5, percent: false, ms: false },
    SliderDef { id: SliderId::Step, label: "Step distance (between steps)", min: 0.5, max: 6.0, step: 0.1, percent: false, ms: false },
    SliderDef { id: SliderId::ThreeStart, label: "Three-finger swipe distance", min: 6.0, max: 24.0, step: 0.5, percent: false, ms: false },
    SliderDef { id: SliderId::StepPercent, label: "Level step (volume and brightness)", min: 1.0, max: 10.0, step: 1.0, percent: true, ms: false },
    SliderDef { id: SliderId::TapMs, label: "Longest tap time", min: 120.0, max: 500.0, step: 10.0, percent: false, ms: true },
    SliderDef { id: SliderId::DoubleMs, label: "Double-tap window (two, three and four fingers)", min: 150.0, max: 700.0, step: 10.0, percent: false, ms: true },
];

fn slider_get(id: SliderId, s: &Settings) -> f32 {
    match id {
        SliderId::Start => s.tuning.swipe_start_mm,
        SliderId::Step => s.tuning.step_mm,
        SliderId::ThreeStart => s.tuning.three_finger_mm,
        SliderId::StepPercent => s.tuning.step_percent as f32,
        SliderId::TapMs => s.tuning.tap_ms as f32,
        SliderId::DoubleMs => s.tuning.double_tap_ms as f32,
    }
}

fn slider_set(id: SliderId, value: f32, s: &mut Settings) {
    match id {
        SliderId::Start => s.tuning.swipe_start_mm = value,
        SliderId::Step => s.tuning.step_mm = value,
        SliderId::ThreeStart => s.tuning.three_finger_mm = value,
        SliderId::StepPercent => s.tuning.step_percent = value.round() as i32,
        SliderId::TapMs => s.tuning.tap_ms = value.round() as u32,
        SliderId::DoubleMs => s.tuning.double_tap_ms = value.round() as u32,
    }
}

fn fmt_value(def: &SliderDef, v: f32) -> String {
    if def.percent {
        format!("{:.0}%", v)
    } else if def.ms {
        format!("{:.0} ms", v)
    } else {
        format!("{:.1} mm", v)
    }
}

struct LState {
    hwnd: HWND,
    tab: Tab,
    hot: Option<Id>,
    active_slider: Option<SliderId>,
    dpi: f32,
    canvas: Option<Canvas>,
    regions: Vec<Region>,
    win_pos: Option<(i32, i32)>,
    presenting: bool,
    tracking: bool,
}

/// The launcher's own colours, taken from the HUD's resolved look (so it matches the selected theme and accent).
struct Ui {
    ko: bool,
    dark: bool,
    bg: Col,
    sidebar: Col,
    card: Col,
    card_hover: Col,
    pill: Col,
    text: Col,
    secondary: Col,
    border: Col,
    track: Col,
    accent: Col,
    accent_text: Col,
}

impl Ui {
    fn tr<'a>(&self, english: &'a str) -> &'a str {
        crate::i18n::text(self.ko, english)
    }
}

fn ui() -> Ui {
    let ink = crate::current_ink();
    if ink.dark {
        Ui {
            ko: crate::i18n::is_korean(&ink.lang),
            dark: true,
            bg: Col::rgb8(0x16, 0x18, 0x17),
            sidebar: Col::rgb8(0x11, 0x13, 0x12),
            card: Col::rgb8(0x1F, 0x22, 0x21),
            card_hover: Col::rgb8(0x28, 0x2C, 0x2A),
            pill: Col::rgb8(0x15, 0x17, 0x16),
            text: Col::rgb8(0xF1, 0xF3, 0xF1),
            secondary: Col::rgb8(0x9B, 0xA4, 0x9E),
            border: Col::WHITE.scale_a(0.09),
            track: Col::WHITE.scale_a(0.13),
            accent: ink.accent,
            accent_text: ink.accent_text,
        }
    } else {
        Ui {
            ko: crate::i18n::is_korean(&ink.lang),
            dark: false,
            bg: Col::rgb8(0xEE, 0xF1, 0xED),
            sidebar: Col::rgb8(0xE2, 0xE7, 0xE1),
            card: Col::WHITE,
            card_hover: Col::rgb8(0xF5, 0xF7, 0xF5),
            pill: Col::rgb8(0xEA, 0xEE, 0xEA),
            text: Col::rgb8(0x17, 0x20, 0x1A),
            secondary: Col::rgb8(0x5B, 0x67, 0x60),
            border: Col::BLACK.scale_a(0.09),
            track: Col::BLACK.scale_a(0.12),
            accent: ink.accent,
            accent_text: ink.accent_text,
        }
    }
}

/// Opens the launcher (or brings the open one to the front).
pub fn open() -> bool {
    let existing = LAUNCHER_HWND.load(Ordering::Acquire);
    if existing != 0 {
        let hwnd = HWND(existing as *mut _);
        bring_to_front(hwnd);
        if let Some(st) = state_mut(hwnd) {
            render(st);
        }
        return true;
    }
    if !crate::gfx::startup() {
        return false;
    }
    let instance = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
    let class = w!("RustyTouchpad.Launcher");
    let wc = windows::Win32::UI::WindowsAndMessaging::WNDCLASSW { lpfnWndProc: Some(launcher_proc), hInstance: instance.into(), lpszClassName: class, ..Default::default() };
    unsafe {
        RegisterClassW(&wc);
    }
    let hwnd = match unsafe { CreateWindowExW(WS_EX_LAYERED | WS_EX_APPWINDOW, class, w!("RustyTouchpad"), WS_POPUP, 0, 0, 100, 100, None, None, Some(instance.into()), None) } {
        Ok(hwnd) if !hwnd.0.is_null() => hwnd,
        _ => {
            crate::note!("launcher: the window could not be created");
            return false;
        }
    };
    set_window_icons(hwnd, instance);
    let (_, dpi) = hud::cursor_monitor();
    let mut st = Box::new(LState { hwnd, tab: Tab::Gestures, hot: None, active_slider: None, dpi, canvas: None, regions: Vec::new(), win_pos: None, presenting: false, tracking: false });
    // The first frame holds the window's position and size (UpdateLayeredWindow places it on the monitor the pointer is on).
    render(&mut st);
    let ptr = Box::into_raw(st);
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, ptr as isize);
    }
    LAUNCHER_HWND.store(hwnd.0 as isize, Ordering::Release);
    bring_to_front(hwnd);
    render(unsafe { &mut *ptr });
    true
}

/// Gives the launcher the executable's embedded icon (big and small): the taskbar button, Alt+Tab and the taskbar's
/// window preview use the window's icon, which otherwise falls back to the generic executable icon.
fn set_window_icons(hwnd: HWND, instance: HMODULE) {
    // (MAKEINTRESOURCEW(1): the single RT_GROUP_ICON in the .rsrc section that build.rs links in)
    let resource = PCWSTR(1 as *const u16);
    for (kind, cx_metric, cy_metric) in [(ICON_BIG, SM_CXICON, SM_CYICON), (ICON_SMALL, SM_CXSMICON, SM_CYSMICON)] {
        let (cx, cy) = unsafe { (GetSystemMetrics(cx_metric), GetSystemMetrics(cy_metric)) };
        // (LR_SHARED: the icon belongs to the module for the life of the process; the window does not own it)
        if let Ok(image) = unsafe { LoadImageW(Some(instance.into()), resource, IMAGE_ICON, cx, cy, LR_DEFAULTCOLOR | LR_SHARED) } {
            unsafe {
                SendMessageW(hwnd, WM_SETICON, Some(WPARAM(kind as usize)), Some(LPARAM(image.0 as isize)));
            }
        }
    }
}

/// Shows the launcher and brings it in front of the window that had the foreground (a full-screen editor would hide a plain
/// `SetForegroundWindow` from a background process): briefly topmost, then back in the normal band at the top, then focused.
fn bring_to_front(hwnd: HWND) {
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        } else {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        let _ = SetWindowPos(hwnd, Some(HWND_NOTOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
    }
}

fn state_mut(hwnd: HWND) -> Option<&'static mut LState> {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut LState;
    if ptr.is_null() {
        None
    } else {
        Some(unsafe { &mut *ptr })
    }
}

fn ellipsize(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn lparam_xy(lparam: LPARAM) -> (f32, f32) {
    let x = (lparam.0 & 0xFFFF) as i16 as f32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
    (x, y)
}

unsafe extern "system" fn launcher_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_MOUSEMOVE => {
            if let Some(st) = state_mut(hwnd) {
                let (px, py) = lparam_xy(lparam);
                let (lx, ly) = (px / st.dpi, py / st.dpi);
                if let Some(id) = st.active_slider {
                    update_slider(st, id, lx);
                    render(st);
                    return LRESULT(0);
                }
                if !st.tracking {
                    let mut te = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                    let _ = unsafe { TrackMouseEvent(&mut te) };
                    st.tracking = true;
                }
                let hot = st.regions.iter().rev().find(|r| r.contains(lx, ly)).map(|r| r.id);
                if hot != st.hot {
                    st.hot = hot;
                    render(st);
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            if let Some(st) = state_mut(hwnd) {
                st.tracking = false;
                if st.hot.is_some() && st.active_slider.is_none() {
                    st.hot = None;
                    render(st);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if let Some(st) = state_mut(hwnd) {
                let (px, py) = lparam_xy(lparam);
                let (lx, ly) = (px / st.dpi, py / st.dpi);
                let hit = st.regions.iter().rev().find(|r| r.contains(lx, ly)).map(|r| r.id);
                if let Some(id) = hit {
                    on_click(st, id, lx);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if let Some(st) = state_mut(hwnd) {
                if st.active_slider.take().is_some() {
                    let _ = unsafe { ReleaseCapture() };
                    render(st);
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wparam.0 as u32 == 0x1B {
                let _ = unsafe { DestroyWindow(hwnd) };
            }
            LRESULT(0)
        }
        WM_NCHITTEST => {
            if let Some(st) = state_mut(hwnd) {
                let mut pt = POINT::default();
                let _ = unsafe { GetCursorPos(&mut pt) };
                let mut rc = RECT::default();
                if unsafe { GetWindowRect(hwnd, &mut rc) }.is_ok() {
                    let (lx, ly) = (((pt.x - rc.left) as f32) / st.dpi, ((pt.y - rc.top) as f32) / st.dpi);
                    if lx >= PAD + 16.0 && lx <= PAD + BODY_W - 100.0 && ly >= PAD + 12.0 && ly <= PAD + 80.0 {
                        return LRESULT(HTCAPTION as isize);
                    }
                }
            }
            LRESULT(HTCLIENT as isize)
        }
        WM_MOVE => {
            if let Some(st) = state_mut(hwnd) {
                if !st.presenting && st.win_pos.is_some() {
                    let x = (wparam.0 & 0xFFFF) as i16 as i32;
                    let y = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32;
                    // (a minimized window is parked far off screen: that is no place the user dragged it to)
                    if x > -10000 && y > -10000 {
                        st.win_pos = Some((x, y));
                    }
                }
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let _ = unsafe { ValidateRect(Some(hwnd), None) };
            if let Some(st) = state_mut(hwnd) {
                render(st);
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_CLOSE => {
            let _ = unsafe { DestroyWindow(hwnd) };
            LRESULT(0)
        }
        WM_NCDESTROY => {
            let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut LState;
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            }
            if !ptr.is_null() {
                drop(unsafe { Box::from_raw(ptr) });
            }
            LAUNCHER_HWND.store(0, Ordering::Release);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

fn on_click(st: &mut LState, id: Id, lx: f32) {
    match id {
        Id::Tab(tab) => {
            st.tab = tab;
            render(st);
        }
        Id::Close => {
            let _ = unsafe { DestroyWindow(st.hwnd) };
        }
        Id::Gesture(slot) => open_gesture_menu(st, slot),
        Id::Slider(slider) => {
            st.active_slider = Some(slider);
            unsafe {
                SetCapture(st.hwnd);
            }
            update_slider(st, slider, lx);
            render(st);
        }
        Id::Toggle(toggle) => {
            match toggle {
                ToggleId::Enabled => {
                    settings::update(|s| s.enabled = !s.enabled);
                    crate::apply_settings();
                }
                ToggleId::Startup => {
                    let on = !startup::is_enabled();
                    if let Err(e) = startup::set_enabled(on) {
                        crate::note!("launcher: start with Windows failed: {e}");
                    }
                }
                ToggleId::ShowHud => {
                    settings::update(|s| s.hud.show = !s.hud.show);
                    crate::apply_settings();
                }
                ToggleId::InvertV => {
                    settings::update(|s| s.tuning.invert_vertical = !s.tuning.invert_vertical);
                    crate::apply_settings();
                }
                ToggleId::InvertH => {
                    settings::update(|s| s.tuning.invert_horizontal = !s.tuning.invert_horizontal);
                    crate::apply_settings();
                }
                ToggleId::Unmute => {
                    settings::update(|s| s.tuning.unmute_on_volume_up = !s.tuning.unmute_on_volume_up);
                    crate::apply_settings();
                }
            }
            render(st);
        }
        Id::ChipTheme(i) => {
            if let Some(t) = HUD_THEMES.get(i) {
                settings::update(|s| s.hud.theme = t.0.to_string());
                crate::apply_settings();
                render(st);
            }
        }
        Id::ChipMaterial(i) => {
            if let Some(m) = HUD_MATERIALS.get(i) {
                settings::update(|s| s.hud.material = m.0.to_string());
                crate::apply_settings();
                render(st);
            }
        }
        Id::ChipPos(i) => {
            if let Some(p) = HUD_POSITIONS.get(i) {
                settings::update(|s| s.hud.position = p.0.to_string());
                crate::apply_settings();
                render(st);
            }
        }
        Id::Button(btn) => {
            match btn {
                BtnId::ResetGestures => {
                    settings::update(|s| s.gestures = settings::Gestures::default());
                }
                BtnId::ResetAll => {
                    settings::update(|s| {
                        let enabled = s.enabled;
                        *s = Settings::default();
                        s.enabled = enabled;
                    });
                }
            }
            crate::apply_settings();
            render(st);
        }
    }
}

fn update_slider(st: &mut LState, id: SliderId, lx: f32) {
    let def = SLIDERS.iter().find(|d| d.id == id).copied();
    let Some(def) = def else { return };
    let tx = PAD + MAIN_X + 16.0;
    let tw = MAIN_W - 32.0;
    let t = ((lx - tx) / tw).clamp(0.0, 1.0);
    let raw = def.min + t * (def.max - def.min);
    let value = ((raw / def.step).round() * def.step).clamp(def.min, def.max);
    let changed = settings::update(|s| slider_set(id, value, s));
    if (slider_get(id, &changed) - value).abs() < 1e-4 {
        crate::apply_settings();
    }
    let _ = st;
}

fn open_gesture_menu(st: &mut LState, slot: GestureSlot) {
    let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
    let current = settings::current().gestures.get(slot).to_string();
    let mut prev_group = "";
    for (idx, action) in ACTIONS.iter().enumerate() {
        unsafe {
            if !prev_group.is_empty() && action.group != prev_group {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            }
            prev_group = action.group;
        }
        let wide: Vec<u16> = crate::i18n::text(crate::i18n::is_korean(&crate::current_ink().lang), action.label).encode_utf16().chain(std::iter::once(0)).collect();
        let flags = MF_STRING | if action.id == current { MF_CHECKED } else { MF_UNCHECKED };
        unsafe {
            let _ = AppendMenuW(menu, flags, 2000 + idx, PCWSTR(wide.as_ptr()));
        }
    }
    // (the menu drops down from the gesture's row)
    let region = st.regions.iter().rev().find(|r| r.id == Id::Gesture(slot)).copied();
    let (lx, ly) = region.map_or((PAD + MAIN_X, PAD + TOP), |r| (r.x, r.y + r.h));
    let mut pt = POINT { x: (lx * st.dpi).round() as i32, y: (ly * st.dpi).round() as i32 };
    unsafe {
        let _ = ClientToScreen(st.hwnd, &mut pt);
        let _ = SetForegroundWindow(st.hwnd);
    }
    let picked = unsafe { TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, pt.x, pt.y, Some(0), st.hwnd, None) };
    unsafe {
        let _ = PostMessageW(Some(st.hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
    }
    let id = picked.0 as usize;
    if let Some(idx) = id.checked_sub(2000) {
        if let Some(action) = ACTIONS.get(idx) {
            settings::update(|s| s.gestures.set(slot, action.id));
            crate::apply_settings();
            render(st);
        }
    }
}

// ---------------------------------------------------------------- drawing

fn text(g: &Gfx, font: &str, s: &str, x: f32, y: f32, w: f32, h: f32, size: f32, bold: bool, color: Col, align: Align) {
    g.text_in(s, font, x, y, w, h, size, bold, color, align);
}

/// Vertical offset to centre a line of `size` px in a row of `h` px (GDI+ typographic draws from the top of the line).
fn mid(row_y: f32, h: f32, size: f32) -> f32 {
    row_y + (h - size) / 2.0 - 0.5
}

fn render(st: &mut LState) {
    let (work, _) = hud::cursor_monitor();
    let w_px = (CANVAS_W * st.dpi).round() as i32;
    let h_px = (CANVAS_H * st.dpi).round() as i32;
    if st.canvas.as_ref().is_none_or(|c| c.w != w_px || c.h != h_px) {
        st.canvas = Canvas::new(w_px, h_px);
    }
    let Some(canvas) = st.canvas.as_mut() else { return };
    canvas.clear();
    let ui = ui();
    let ink = crate::current_ink();
    let s = settings::current();
    let font = ink.font.clone();
    let mut regions: Vec<Region> = Vec::new();
    let g = Gfx::new(canvas.graphics, st.dpi);
    let tab = st.tab;
    let hot = st.hot;

    // Window placement: centred on the monitor the pointer is on the first time; after a drag, where the user put it.
    if st.win_pos.is_none() {
        let x = work.left + ((work.right - work.left) - w_px) / 2;
        let y = work.top + ((work.bottom - work.top) - h_px) / 2;
        st.win_pos = Some((x.max(work.left), y.max(work.top)));
    }

    // Body shadow and body.
    let shadow = if ui.dark { 1.0 } else { 0.55 };
    for (inflate, a) in [(11.0, 0.05), (7.0, 0.07), (3.0, 0.09)] {
        g.fill_round(PAD - inflate, PAD + 4.0 + inflate * 0.2, BODY_W + 2.0 * inflate, BODY_H + 2.0 * inflate, 16.0 + inflate, Col::BLACK.scale_a(a * shadow));
    }
    g.fill_round(PAD, PAD, BODY_W, BODY_H, 16.0, ui.sidebar);
    // main panel: rounded on the right, square against the sidebar
    g.fill_round(PAD + SIDEBAR_W, PAD, BODY_W - SIDEBAR_W, BODY_H, 16.0, ui.bg);
    g.fill_round(PAD + SIDEBAR_W, PAD, 20.0, BODY_H, 0.0, ui.bg);
    g.stroke_round(PAD + 0.5, PAD + 0.5, BODY_W - 1.0, BODY_H - 1.0, 15.5, 1.0, ui.border);

    // ---- sidebar
    let sx = |v: f32| PAD + v;
    let sy = |v: f32| PAD + v;
    crate::tray_icon::draw_mark(&g, sx(20.0), sy(20.0), 36.0, ui.accent);
    text(&g, &font, "RustyTouchpad", sx(66.0), sy(23.0), 132.0, 22.0, 15.0, true, ui.text, Align::Left);
    text(&g, &font, ui.tr("Launcher"), sx(66.0), sy(45.0), 120.0, 16.0, 11.0, false, ui.secondary, Align::Left);

    let nav = [(Tab::Gestures, ui.tr("Gestures")), (Tab::Tuning, ui.tr("Tuning")), (Tab::Appearance, ui.tr("Appearance")), (Tab::General, ui.tr("General"))];
    let mut ny = 104.0;
    for (tab_id, label) in nav {
        let active = tab == tab_id;
        let hovered = hot == Some(Id::Tab(tab_id));
        if active || hovered {
            g.fill_round(sx(14.0), sy(ny), 178.0, 40.0, 10.0, if active { ui.accent.scale_a(0.17) } else { ui.card.scale_a(0.55) });
        }
        if active {
            g.fill_round(sx(9.0), sy(ny + 11.0), 3.0, 18.0, 1.5, ui.accent);
        }
        text(&g, &font, label, sx(30.0), sy(mid(ny, 40.0, 13.0)), 150.0, 20.0, 13.0, active, if active { ui.text } else { ui.secondary }, Align::Left);
        regions.push(Region { id: Id::Tab(tab_id), x: sx(14.0), y: sy(ny), w: 178.0, h: 40.0 });
        ny += 46.0;
    }
    let on = s.enabled;
    g.fill_circle(sx(28.0), sy(BODY_H - 66.0), 4.0, if on { ui.accent } else { ui.secondary.scale_a(0.6) });
    text(&g, &font, if on { ui.tr("Gestures on") } else { ui.tr("Gestures off") }, sx(40.0), sy(mid(BODY_H - 78.0, 24.0, 12.0)), 140.0, 18.0, 12.0, false, ui.text, Align::Left);
    text(&g, &font, &format!("v{}", env!("CARGO_PKG_VERSION")), sx(22.0), sy(BODY_H - 44.0), 140.0, 16.0, 10.5, false, ui.secondary, Align::Left);

    // close button (top right of the body)
    let cb_hot = hot == Some(Id::Close);
    if cb_hot {
        g.fill_round(sx(BODY_W - 52.0), sy(20.0), 30.0, 30.0, 9.0, ui.card_hover);
    }
    let ccx = sx(BODY_W - 37.0);
    let ccy = sy(35.0);
    g.line(ccx - 5.0, ccy - 5.0, ccx + 5.0, ccy + 5.0, 1.7, if cb_hot { ui.text } else { ui.secondary });
    g.line(ccx + 5.0, ccy - 5.0, ccx - 5.0, ccy + 5.0, 1.7, if cb_hot { ui.text } else { ui.secondary });
    regions.push(Region { id: Id::Close, x: sx(BODY_W - 52.0), y: sy(20.0), w: 30.0, h: 30.0 });

    // ---- main header
    let (title, subtitle) = match tab {
        Tab::Gestures => (ui.tr("Gestures"), ui.tr("Choose what every touchpad gesture does, for two, three and four fingers. Changes apply at once.")),
        Tab::Tuning => (ui.tr("Tuning"), ui.tr("How far the fingers travel, how long a tap may last, and how big a level step is.")),
        Tab::Appearance => (ui.tr("Appearance"), ui.tr("The HUD capsule's theme, material and place. The tray icon follows the accent.")),
        Tab::General => (ui.tr("General"), ui.tr("Turn the gestures on, start with Windows, or reset everything.")),
    };
    text(&g, &font, title, sx(MAIN_X), sy(24.0), 520.0, 30.0, 21.0, true, ui.text, Align::Left);
    text(&g, &font, subtitle, sx(MAIN_X), sy(58.0), 620.0, 18.0, 11.5, false, ui.secondary, Align::Left);

    let mx = |v: f32| PAD + MAIN_X + v;
    let my = |v: f32| PAD + v;
    match tab {
        Tab::Gestures => draw_gestures_tab(&g, &mut regions, &ui, &font, &s, hot, [mx(0.0), my(0.0)]),
        Tab::Tuning => draw_tuning_tab(&g, &mut regions, &ui, &font, &s, hot, mx(0.0), my(0.0)),
        Tab::Appearance => draw_appearance_tab(&g, &mut regions, &ui, &ink, &font, &s, hot, mx(0.0), my(0.0)),
        Tab::General => draw_general_tab(&g, &mut regions, &ui, &font, &s, hot, mx(0.0), my(0.0)),
    }

    canvas.flush();
    let (x, y) = st.win_pos.unwrap_or((work.left, work.top));
    st.presenting = true;
    canvas.present(st.hwnd, x, y, 255);
    st.presenting = false;
    st.regions = regions;
}

fn section_label(g: &Gfx, font: &str, ui: &Ui, label: &str, x: f32, y: f32) {
    text(g, font, label, x, y, 300.0, 16.0, 10.5, true, ui.secondary, Align::Left);
}

/// One gesture row on the Gestures page: compact enough for six gestures of two, three and four fingers each.
const ROW_H: f32 = 36.0;
const ROW_GAP: f32 = 5.0;

/// The "Good to know" note beside the four-finger rows (wrapped at 42 characters).
const GESTURE_NOTES: [&str; 5] = [
    "Volume and brightness steps repeat while you keep swiping in the same direction.",
    "Every other action fires once per swipe, on its first step.",
    "Two quick taps of the same finger count run its double-tap action (three fingers: previous track).",
    "Two-finger swipes are free for scrolling until you give them an action.",
    "Set Windows' own 3- and 4-finger touchpad gestures to Nothing in Windows Settings so they don't run twice.",
];

#[allow(clippy::too_many_arguments)]
fn gesture_row(g: &Gfx, regions: &mut Vec<Region>, ui: &Ui, font: &str, slot: GestureSlot, x: f32, y: f32, w: f32, action: &str, hot: Option<Id>) {
    let hovered = hot == Some(Id::Gesture(slot));
    g.fill_round(x, y, w, ROW_H, 10.0, if hovered { ui.card_hover } else { ui.card });
    g.stroke_round(x + 0.5, y + 0.5, w - 1.0, ROW_H - 1.0, 9.5, 1.0, if hovered { ui.accent.scale_a(0.55) } else { ui.border });
    // finger count badge
    g.fill_round(x + 10.0, y + 7.0, 30.0, 22.0, 7.0, ui.accent.scale_a(0.17));
    text(g, font, &slot.fingers().to_string(), x + 10.0, mid(y + 7.0, 22.0, 12.0), 30.0, 16.0, 12.0, true, ui.accent, Align::Center);
    let ghost = ui.tr(slot.gesture_label());
    text(g, font, ghost, x + 48.0, mid(y, ROW_H, 13.0), 105.0, 20.0, 13.0, false, ui.text, Align::Left);
    // dropdown pill
    let dw = 160.0;
    let dx = x + w - 10.0 - dw;
    let dy = y + 4.0;
    g.fill_round(dx, dy, dw, 28.0, 9.0, ui.pill);
    g.stroke_round(dx + 0.5, dy + 0.5, dw - 1.0, 27.0, 8.5, 1.0, if hovered { ui.accent.scale_a(0.65) } else { ui.border });
    let picked = ellipsize(ui.tr(action_label(action)), 21);
    text(g, font, &picked, dx + 11.0, mid(dy, 28.0, 11.0), dw - 34.0, 18.0, 11.0, false, ui.text, Align::Left);
    let chx = dx + dw - 17.0;
    let chy = dy + 12.0;
    g.polyline(&[(chx - 4.0, chy), (chx, chy + 4.0), (chx + 4.0, chy)], 1.6, ui.secondary);
    regions.push(Region { id: Id::Gesture(slot), x, y, w, h: ROW_H });
}

fn action_label(id: &str) -> &'static str {
    crate::actions::label(id)
}

fn draw_gestures_tab(g: &Gfx, regions: &mut Vec<Region>, ui: &Ui, font: &str, s: &Settings, hot: Option<Id>, _origin: [f32; 2]) {
    let (c1, c2, cw) = (PAD + MAIN_X, PAD + MAIN_X + 338.0 + 28.0, 338.0);

    // column 1: two and three fingers (tap, double tap, then the four swipe directions each)
    let mut y = PAD + TOP;
    section_label(g, font, ui, ui.tr("TWO FINGERS"), c1, y);
    y += 22.0;
    for slot in GestureSlot::for_fingers(2) {
        gesture_row(g, regions, ui, font, *slot, c1, y, cw, s.gestures.get(*slot), hot);
        y += ROW_H + ROW_GAP;
    }
    y += 12.0 - ROW_GAP;
    section_label(g, font, ui, ui.tr("THREE FINGERS"), c1, y);
    y += 22.0;
    for slot in GestureSlot::for_fingers(3) {
        gesture_row(g, regions, ui, font, *slot, c1, y, cw, s.gestures.get(*slot), hot);
        y += ROW_H + ROW_GAP;
    }

    // column 2: four fingers and a note
    let mut y = PAD + TOP;
    section_label(g, font, ui, ui.tr("FOUR FINGERS"), c2, y);
    y += 22.0;
    for slot in GestureSlot::for_fingers(4) {
        gesture_row(g, regions, ui, font, *slot, c2, y, cw, s.gestures.get(*slot), hot);
        y += ROW_H + ROW_GAP;
    }
    y += 12.0 - ROW_GAP;
    let note_h = (PAD + BODY_H - 22.0 - y).max(90.0);
    g.fill_round(c2, y, cw, note_h, 12.0, ui.card);
    g.stroke_round(c2 + 0.5, y + 0.5, cw - 1.0, note_h - 1.0, 11.5, 1.0, ui.border);
    text(g, font, ui.tr("Good to know"), c2 + 16.0, y + 14.0, cw - 32.0, 18.0, 12.5, true, ui.text, Align::Left);
    let mut ty = y + 42.0;
    for line in GESTURE_NOTES {
        let line = ui.tr(line);
        text(g, font, "•", c2 + 16.0, ty, 12.0, 16.0, 11.5, false, ui.accent, Align::Left);
        for (i, wrapped) in wrap_text(line, if ui.ko { 24 } else { 42 }).iter().enumerate() {
            text(g, font, wrapped, c2 + 30.0, ty + i as f32 * 16.0, cw - 46.0, 16.0, 11.5, false, ui.secondary, Align::Left);
        }
        ty += wrap_text(line, if ui.ko { 24 } else { 42 }).len() as f32 * 16.0 + 8.0;
    }
}

/// Breaks `text` into lines of at most `width` characters, at spaces. Pure.
fn wrap_text(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > width {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

fn draw_tuning_tab(g: &Gfx, regions: &mut Vec<Region>, ui: &Ui, font: &str, s: &Settings, hot: Option<Id>, mx: f32, my: f32) {
    let mut y = TOP;
    for def in SLIDERS {
        let hovered = hot == Some(Id::Slider(def.id)) || false;
        let v = slider_get(def.id, s);
        let ry = my + y;
        g.fill_round(mx, ry, MAIN_W, 52.0, 11.0, ui.card);
        g.stroke_round(mx + 0.5, ry + 0.5, MAIN_W - 1.0, 51.0, 10.5, 1.0, ui.border);
        text(g, font, ui.tr(def.label), mx + 16.0, ry + 9.0, 460.0, 18.0, 13.0, false, ui.text, Align::Left);
        text(g, font, &fmt_value(&def, v), mx + MAIN_W - 156.0, ry + 9.0, 140.0, 18.0, 12.0, true, ui.accent, Align::Right);
        let tx = mx + 16.0;
        let tw = MAIN_W - 32.0;
        let ty = ry + 36.0;
        g.fill_round(tx, ty, tw, 6.0, 3.0, ui.track);
        let t = ((v - def.min) / (def.max - def.min)).clamp(0.0, 1.0);
        let fw = (tw * t).max(6.0);
        g.fill_round_grad_h(tx, ty, fw, 6.0, 3.0, ui.accent, ui.accent.lighten(0.25));
        let kx = (tx + tw * t).clamp(tx + 5.0, tx + tw - 5.0);
        g.fill_circle(kx, ty + 3.0, if hovered { 7.5 } else { 6.8 }, ui.card);
        g.fill_circle(kx, ty + 3.0, if hovered { 5.6 } else { 5.0 }, ui.accent);
        regions.push(Region { id: Id::Slider(def.id), x: mx + 4.0, y: ry + 24.0, w: MAIN_W - 8.0, h: 28.0 });
        y += 52.0 + 6.0;
    }
    y += 4.0;
    let toggles = [
        (ToggleId::InvertV, ui.tr("Swap up / down swipe actions"), s.tuning.invert_vertical),
        (ToggleId::InvertH, ui.tr("Swap left / right swipe actions"), s.tuning.invert_horizontal),
        (ToggleId::Unmute, ui.tr("Unmute when the volume goes up"), s.tuning.unmute_on_volume_up),
    ];
    for (id, label, on) in toggles {
        toggle_row(g, regions, ui, font, id, label, on, hot, mx, my + y, MAIN_W);
        y += 46.0 + 6.0;
    }
}

#[allow(clippy::too_many_arguments)]
fn toggle_row(g: &Gfx, regions: &mut Vec<Region>, ui: &Ui, font: &str, id: ToggleId, label: &str, on: bool, hot: Option<Id>, x: f32, y: f32, w: f32) {
    let hovered = hot == Some(Id::Toggle(id));
    g.fill_round(x, y, w, 46.0, 11.0, if hovered { ui.card_hover } else { ui.card });
    g.stroke_round(x + 0.5, y + 0.5, w - 1.0, 45.0, 10.5, 1.0, ui.border);
    text(g, font, label, x + 16.0, mid(y, 46.0, 13.0), w - 90.0, 20.0, 13.0, false, ui.text, Align::Left);
    let sx = x + w - 16.0 - 44.0;
    let sy = y + 11.0;
    g.fill_round(sx, sy, 44.0, 24.0, 12.0, if on { ui.accent } else { ui.track });
    let kx = if on { sx + 44.0 - 12.0 } else { sx + 12.0 };
    g.fill_circle(kx, sy + 12.0, 8.5, if on { ui.accent_text } else { ui.card });
    regions.push(Region { id: Id::Toggle(id), x, y, w, h: 46.0 });
}

fn chip_width(label: &str) -> f32 {
    26.0 + label.chars().map(|c| if ('가'..='힣').contains(&c) { 12.0 } else { 7.3 }).sum::<f32>()
}

#[allow(clippy::too_many_arguments)]
fn chips_row(g: &Gfx, regions: &mut Vec<Region>, ui: &Ui, font: &str, x: f32, y: f32, items: &[(&str, &str)], selected: &str, make_id: impl Fn(usize) -> Id, hot: Option<Id>) {
    let mut cx = x;
    for (i, (id, label)) in items.iter().enumerate() {
        let label = ui.tr(label);
        let w = chip_width(label);
        let chip_id = make_id(i);
        let is_sel = *id == selected;
        let hovered = hot == Some(chip_id);
        if is_sel {
            g.fill_round(cx, y, w, 34.0, 10.0, ui.accent);
            g.stroke_round(cx + 0.5, y + 0.5, w - 1.0, 33.0, 9.5, 1.0, ui.accent.lighten(0.25));
        } else {
            g.fill_round(cx, y, w, 34.0, 10.0, if hovered { ui.card_hover } else { ui.card });
            g.stroke_round(cx + 0.5, y + 0.5, w - 1.0, 33.0, 9.5, 1.0, if hovered { ui.accent.scale_a(0.6) } else { ui.border });
        }
        text(g, font, label, cx, mid(y, 34.0, 12.0), w, 18.0, 12.0, is_sel, if is_sel { ui.accent_text } else { ui.text }, Align::Center);
        regions.push(Region { id: chip_id, x: cx, y, w, h: 34.0 });
        cx += w + 8.0;
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_appearance_tab(g: &Gfx, regions: &mut Vec<Region>, ui: &Ui, ink: &Ink, font: &str, s: &Settings, hot: Option<Id>, mx: f32, my: f32) {
    let mut y = TOP;
    // theme
    section_label(g, font, ui, ui.tr("THEME"), mx, my + y);
    y += 22.0;
    chips_row(g, regions, ui, font, mx, my + y, &HUD_THEMES.map(|(id, label, _)| (id, label)), &s.hud.theme, Id::ChipTheme, hot);
    y += 34.0 + 10.0;
    let theme_desc = HUD_THEMES.iter().find(|(id, _, _)| *id == s.hud.theme).map(|(_, _, d)| *d).unwrap_or("");
    text(g, font, ui.tr(theme_desc), mx, my + y, MAIN_W, 18.0, 11.5, false, ui.secondary, Align::Left);
    y += 24.0;

    // material
    section_label(g, font, ui, ui.tr("MATERIAL"), mx, my + y);
    y += 22.0;
    chips_row(g, regions, ui, font, mx, my + y, &HUD_MATERIALS, &s.hud.material, Id::ChipMaterial, hot);
    y += 34.0 + 10.0;
    text(
        g,
        font,
        ui.tr("Auto uses the material of look.json. Glass materials let what is behind the capsule show through, with a brighter sheen and edge."),
        mx,
        my + y,
        MAIN_W,
        18.0,
        11.5,
        false,
        ui.secondary,
        Align::Left,
    );
    y += 24.0;

    // position + show the HUD
    section_label(g, font, ui, ui.tr("POSITION"), mx, my + y);
    let show_on = s.hud.show;
    let show_hot = hot == Some(Id::Toggle(ToggleId::ShowHud));
    text(g, font, ui.tr("Show the HUD capsule"), mx + MAIN_W - 226.0, my + y - 3.0, 170.0, 18.0, 12.0, false, if show_hot { ui.text } else { ui.secondary }, Align::Right);
    let sx = mx + MAIN_W - 44.0;
    let sy = my + y - 6.0;
    g.fill_round(sx, sy, 44.0, 24.0, 12.0, if show_on { ui.accent } else { ui.track });
    let kx = if show_on { sx + 44.0 - 12.0 } else { sx + 12.0 };
    g.fill_circle(kx, sy + 12.0, 8.5, if show_on { ui.accent_text } else { ui.card });
    regions.push(Region { id: Id::Toggle(ToggleId::ShowHud), x: mx + MAIN_W - 190.0, y: my + y - 10.0, w: 190.0, h: 30.0 });
    y += 24.0;
    chips_row(g, regions, ui, font, mx, my + y, &HUD_POSITIONS, &s.hud.position, Id::ChipPos, hot);
    y += 34.0 + 14.0;

    // live preview card over a small wallpaper, so translucent materials visibly let it show through
    let card_y = my + y;
    let card_h = (PAD + BODY_H - 22.0) - card_y;
    g.fill_round(mx, card_y, MAIN_W, card_h, 12.0, ui.card);
    g.stroke_round(mx + 0.5, card_y + 0.5, MAIN_W - 1.0, card_h - 1.0, 11.5, 1.0, ui.border);
    section_label(g, font, ui, ui.tr("PREVIEW"), mx + 16.0, card_y + 11.0);
    let ix = mx + 16.0;
    let iy = card_y + 30.0;
    let iw = MAIN_W - 32.0;
    let ih = card_h - 46.0;
    let (wa, wb) = if ink.dark { (Col::rgb8(0x3A, 0x5A, 0x78), Col::rgb8(0x1D, 0x2B, 0x3C)) } else { (Col::rgb8(0xBF, 0xD8, 0xEE), Col::rgb8(0x8F, 0xB4, 0xD2)) };
    g.fill_round_grad_h(ix, iy, iw, ih, 10.0, wa, wb);
    // a few soft colour blobs, kept inside the rounded backdrop
    let r = (ih * 0.28).min(iw * 0.14);
    g.fill_circle(ix + iw * 0.20, iy + ih * 0.36, r, ui.accent.scale_a(0.55));
    g.fill_circle(ix + iw * 0.80, iy + ih * 0.60, r, Col::rgb8(0xE8, 0xA4, 0x5C).scale_a(0.55));
    g.fill_circle(ix + iw * 0.55, iy + ih * 0.26, r * 0.8, Col::WHITE.scale_a(0.16));
    // two capsules: volume 62% and brightness 70%, drawn by the HUD's own renderer with the chosen theme and material
    let (cap_w, cap_h, gap) = (244.0, 60.0, 12.0);
    let total = cap_w * 2.0 + gap;
    let ox = ix + (iw - total) / 2.0;
    let oy = iy + (ih - cap_h) / 2.0;
    hud::draw_preview(g, ox, oy, ink, HudKind::Volume, 0.62, false);
    hud::draw_preview(g, ox + cap_w + gap, oy, ink, HudKind::Brightness, 0.70, false);
}

#[allow(clippy::too_many_arguments)]
fn draw_general_tab(g: &Gfx, regions: &mut Vec<Region>, ui: &Ui, font: &str, s: &Settings, hot: Option<Id>, mx: f32, my: f32) {
    let mut y = TOP;
    toggle_row(g, regions, ui, font, ToggleId::Enabled, ui.tr("Gestures enabled"), s.enabled, hot, mx, my + y, MAIN_W);
    y += 46.0 + 8.0;
    toggle_row(g, regions, ui, font, ToggleId::Startup, ui.tr("Start with Windows"), startup::is_enabled(), hot, mx, my + y, MAIN_W);
    y += 46.0 + 14.0;

    // reset buttons
    let bw = (MAIN_W - 12.0) / 2.0;
    for (i, (id, label)) in [(BtnId::ResetGestures, ui.tr("Reset gestures to defaults")), (BtnId::ResetAll, ui.tr("Reset all settings"))].into_iter().enumerate() {
        let bx = mx + i as f32 * (bw + 12.0);
        let hovered = hot == Some(Id::Button(id));
        g.fill_round(bx, my + y, bw, 44.0, 11.0, if hovered { ui.card_hover } else { ui.card });
        g.stroke_round(bx + 0.5, my + y + 0.5, bw - 1.0, 43.0, 10.5, 1.0, if hovered { ui.accent.scale_a(0.6) } else { ui.border });
        text(g, font, label, bx, mid(my + y, 44.0, 12.5), bw, 18.0, 12.5, true, if hovered { ui.accent } else { ui.text }, Align::Center);
        regions.push(Region { id: Id::Button(id), x: bx, y: my + y, w: bw, h: 44.0 });
    }
    y += 44.0 + 16.0;

    // about card
    let card_y = my + y;
    let card_h = (PAD + BODY_H - 22.0) - card_y;
    g.fill_round(mx, card_y, MAIN_W, card_h, 12.0, ui.card);
    g.stroke_round(mx + 0.5, card_y + 0.5, MAIN_W - 1.0, card_h - 1.0, 11.5, 1.0, ui.border);
    let mut ty = card_y + 16.0;
    text(g, font, &format!("RustyTouchpad {}", env!("CARGO_PKG_VERSION")), mx + 18.0, ty, MAIN_W - 36.0, 20.0, 14.0, true, ui.text, Align::Left);
    ty += 26.0;
    text(g, font, ui.tr("Touchpad gestures for RustyFiles — github.com/zaremohammadtaha-hub/rustytouchpad"), mx + 18.0, ty, MAIN_W - 36.0, 18.0, 11.5, false, ui.accent, Align::Left);
    ty += 28.0;
    let lines = [
        ui.tr("Settings are saved in %APPDATA%\\rustytouchpad\\settings.json."),
        ui.tr("The add-on sends nothing over the network and asks for no administrator rights."),
        ui.tr("Uninstall (--uninstall) removes the start-with-Windows entry and these settings."),
        "",
        ui.tr("Windows' own three- and four-finger touchpad gestures should be set to Nothing in"),
        ui.tr("Settings › Bluetooth & devices › Touchpad, otherwise both act on the same swipe."),
        "",
        ui.tr("Open this launcher again from the tray icon, or with:  rustytouchpad.exe --launcher"),
    ];
    for line in lines {
        text(g, font, line, mx + 18.0, ty, MAIN_W - 36.0, 18.0, 11.5, false, ui.secondary, Align::Left);
        ty += 19.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn korean_action_gesture_theme_and_slider_labels_are_complete() {
        let translated = |label: &str| {
            let ko = crate::i18n::text(true, label);
            assert!(ko.chars().any(|c| ('가'..='힣').contains(&c)), "{label}");
        };
        for action in ACTIONS { translated(action.label); }
        for fingers in 2..=4 {
            for slot in GestureSlot::for_fingers(fingers) { translated(slot.gesture_label()); }
        }
        for slider in SLIDERS { translated(slider.label); }
        for note in GESTURE_NOTES { translated(note); }
        for (id, label, desc) in HUD_THEMES {
            if !matches!(id, "auto" | "windows") { translated(label); }
            translated(desc);
        }
        for (id, label) in HUD_MATERIALS {
            if !matches!(id, "hyperglass" | "mica") { translated(label); }
        }
        for (_, label) in HUD_POSITIONS { translated(label); }
        // Preserve existing untranslated product and material brands.
        assert_eq!(crate::i18n::text(true, "HyperGlass"), "HyperGlass");
        assert_eq!(crate::look::words("ko-KR").exit, "종료");
        let note_y = PAD + TOP + 22.0 + 6.0 * (ROW_H + ROW_GAP) - ROW_GAP + 12.0;
        let height = 42.0 + GESTURE_NOTES.iter().map(|line| {
            wrap_text(crate::i18n::text(true, line), 24).len() as f32 * 16.0 + 8.0
        }).sum::<f32>() - 8.0;
        assert!(note_y + height <= PAD + BODY_H - 22.0);
        for items in [
            HUD_THEMES.map(|(id, label, _)| (id, label)).as_slice(),
            HUD_MATERIALS.as_slice(),
            HUD_POSITIONS.as_slice(),
        ] {
            let width: f32 = items.iter().map(|(_, label)| chip_width(crate::i18n::text(true, label)) + 8.0).sum();
            assert!(width - 8.0 <= MAIN_W);
        }
    }

    #[test]
    fn a_long_label_is_shortened_with_an_ellipsis_and_short_ones_are_left_alone() {
        assert_eq!(ellipsize("Copy", 21), "Copy");
        assert_eq!(ellipsize("Brightness down (step)", 21).chars().count(), 21);
        assert!(ellipsize("Brightness down (step)", 21).ends_with('…'));
        assert_eq!(ellipsize("", 5), "");
        assert_eq!(ellipsize("abcdef", 1), "…");
    }

    #[test]
    fn wrapped_notes_never_exceed_the_line_width_and_keep_every_word() {
        let text = "Volume and brightness steps repeat while you keep swiping in the same direction.";
        let lines = wrap_text(text, 42);
        assert!(lines.iter().all(|l| l.chars().count() <= 42));
        assert_eq!(lines.join(" "), text);
        assert_eq!(wrap_text("", 10), Vec::<String>::new());
    }

    #[test]
    fn the_tuning_sliders_cover_each_tuning_field_with_its_range() {
        let s = Settings::default();
        let ids: Vec<SliderId> = SLIDERS.iter().map(|d| d.id).collect();
        assert_eq!(ids, [SliderId::Start, SliderId::Step, SliderId::ThreeStart, SliderId::StepPercent, SliderId::TapMs, SliderId::DoubleMs]);
        for def in SLIDERS {
            let v = slider_get(def.id, &s);
            assert!(v >= def.min && v <= def.max, "{:?}'s default is in range", def.id);
            assert_eq!(slider_get(def.id, &settings::parse(&settings::to_json(&s))), v);
        }
        assert_eq!(fmt_value(&SLIDERS[0], 5.0), "5.0 mm");
        assert_eq!(fmt_value(&SLIDERS[3], 1.0), "1%");
        assert_eq!(fmt_value(&SLIDERS[4], 320.0), "320 ms");
        let mut s2 = s.clone();
        slider_set(SliderId::StepPercent, 3.0, &mut s2);
        assert_eq!(s2.tuning.step_percent, 3);
        slider_set(SliderId::DoubleMs, 400.0, &mut s2);
        assert_eq!(s2.tuning.double_tap_ms, 400);
    }

    #[test]
    fn the_gestures_page_fits_all_eighteen_slots_and_the_note_inside_the_body() {
        let top = PAD + TOP;
        let group = 22.0 + 6.0 * (ROW_H + ROW_GAP) - ROW_GAP;
        let col1_bottom = top + group + 12.0 + group;
        let limit = PAD + BODY_H - 22.0;
        assert!(col1_bottom <= limit, "two and three fingers fit in column 1: bottom {col1_bottom} > {limit}");
        let note_y = top + group + 12.0;
        let mut ty = 42.0;
        for line in GESTURE_NOTES {
            ty += wrap_text(line, 42).len() as f32 * 16.0 + 8.0;
        }
        assert!(note_y + ty - 8.0 <= limit, "the note fits under four fingers: bottom {} > {limit}", note_y + ty - 8.0);
    }
}

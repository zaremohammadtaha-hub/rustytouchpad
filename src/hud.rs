//! The HUD: RustyFiles' own compact capsule (220 x 36 logical px, fully rounded), at the bottom centre of the monitor the pointer
//! is on, drawn with GDI+ into a click-through, never-activated, topmost layered window (per-pixel alpha) at about 60 frames a
//! second while visible.
//!
//! It is the HUD the add-on's user liked from RustyFiles' HyperIsland: a round accent-tinted plate with the speaker or the sun,
//! the 7 px level bar across it, and the percent at the end. A step makes the bar surge from where it is drawn to the new level
//! (a small overshoot, [`HUD_FILL_MS`]); the capsule rises into place, holds for a moment after the last step and sinks away.
//! There is deliberately no glow, ring or wash around the symbol on a change: the user asked for that halo to be gone, so the
//! plate and the capsule keep their rest colours and only the bar and the number move.
//!
//! It stands where HyperIsland's own capsule stands (centred, its bottom [`BOTTOM_LIFT`] logical px above the work area's bottom
//! edge) and keeps itself at the top of the topmost band while shown. Windows announces a laptop panel's brightness change to
//! RustyFiles and to every HUD add-on alike, so on a brightness step RustyFiles' HyperIsland capsule may come up too; the add-on's
//! capsule, the same size in the same place and drawn on top, covers it.
//!
//! The window never takes focus (`WS_EX_NOACTIVATE`) and never takes a click (`WS_EX_TRANSPARENT`). All drawing happens on the HUD
//! thread; other threads only send [`HudMsg`].

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::null_mut;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetMonitorInfoW, HDC, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, MonitorFromPoint, SelectObject,
};
use windows::Win32::Graphics::GdiPlus::{
    FlushIntentionSync, GdipCreateBitmapFromScan0, GdipDeleteGraphics, GdipDisposeImage, GdipFlush, GdipGetImageGraphicsContext, GdipGraphicsClear, GdipSetPixelOffsetMode, GdipSetSmoothingMode,
    GdipSetTextRenderingHint, GpBitmap, GpGraphics, GpImage, PixelOffsetModeHalf, SmoothingModeAntiAlias, TextRenderingHintAntiAlias,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetCursorPos, HWND_TOPMOST, RegisterClassW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetWindowPos, ShowWindow, ULW_ALPHA,
    UpdateLayeredWindow, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::gfx::{Gfx, draw_speaker, draw_sun};
use crate::look::{Col, Ink};

/// GDI+'s `PixelFormat32bppPARGB`: 32-bit premultiplied ARGB, what `UpdateLayeredWindow` with `AC_SRC_ALPHA` wants.
const PIXEL_FORMAT_32BPP_PARGB: i32 = 0x000E200B;

/// How long the level bar takes to reach a new level (it overshoots a little and settles).
pub const HUD_FILL_MS: f32 = 420.0;
/// How long the capsule stays after the last step before it fades, how long the fade takes, and how long it takes to rise in.
pub const HOLD_MS: f32 = 1250.0;
pub const FADE_MS: f32 = 240.0;
pub const APPEAR_MS: f32 = 200.0;
/// The capsule's logical size: RustyFiles' compact HyperIsland capsule (220 x 36, fully rounded), so the HUD reads and sits
/// exactly where RustyFiles' own volume and brightness capsule does.
pub const PILL_W: f32 = 220.0;
pub const PILL_H: f32 = 36.0;
/// How far above the work area's bottom edge the capsule's bottom stands, in logical px: the height of RustyFiles' bottom dock
/// (about 65) and the 8 px gap HyperIsland leaves above it.
pub const BOTTOM_LIFT: f32 = 73.0;
/// Room around the capsule in the layered window for its soft shadow and the plate's glow.
const PAD: f32 = 12.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HudKind {
    Volume,
    Brightness,
}

pub enum HudMsg {
    /// A volume or brightness level (0..1) to show. `muted` empties the bar for the volume (the number stays the actual level).
    Show { kind: HudKind, level: f32, muted: bool },
    /// A new look from `look.json`.
    Look(Arc<Ink>),
}

struct HudState {
    kind: HudKind,
    muted: bool,
    /// The level whose percent is shown (the actual volume even while muted).
    value: f32,
    shown_at: Instant,
    last_step: Instant,
    /// The surge: the bar's fill animates from `from` to `to`, started at `surge_started`.
    from: f32,
    to: f32,
    surge_started: Instant,
    window_shown: bool,
}

/// Starts the HUD thread: it owns the layered window and lives until the channel closes (the process ends).
pub fn spawn(rx: Receiver<HudMsg>, initial: Arc<Ink>) {
    let spawned = std::thread::Builder::new().name("rustytouchpad-hud".into()).spawn(move || run(rx, initial));
    if let Err(e) = spawned {
        crate::note!("hud: thread did not start: {e}");
    }
}

fn run(rx: Receiver<HudMsg>, initial: Arc<Ink>) {
    if !crate::gfx::startup() {
        return;
    }
    let hwnd = create_hud_window();
    if hwnd.0.is_null() {
        crate::note!("hud: the layered window could not be created");
        return;
    }
    let mut ink = initial;
    let mut state: Option<HudState> = None;
    let mut surface: Option<Surface> = None;
    loop {
        let msg = match state {
            None => match rx.recv() {
                Ok(m) => Some(m),
                Err(_) => break,
            },
            Some(_) => match rx.recv_timeout(Duration::from_millis(8)) {
                Ok(m) => Some(m),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            },
        };
        match msg {
            Some(HudMsg::Look(new_ink)) => ink = new_ink,
            Some(HudMsg::Show { kind, level, muted }) => apply_show(&mut state, kind, level, muted),
            None => {}
        }
        if let Some(st) = state.as_mut() {
            if render_frame(hwnd, st, &ink, &mut surface) {
                let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
                state = None;
            }
        }
    }
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

fn apply_show(state: &mut Option<HudState>, kind: HudKind, level: f32, muted: bool) {
    let now = Instant::now();
    let level = if level.is_nan() { 0.0 } else { level.clamp(0.0, 1.0) };
    let target_fill = if kind == HudKind::Volume && muted { 0.0 } else { level };
    match state {
        Some(st) if st.kind == kind => {
            // (a new step starts from where the bar is drawn at this instant, so quick steps flow into one another)
            let elapsed = now.saturating_duration_since(st.surge_started).as_secs_f32() * 1000.0;
            let drawn = surge_fill(st.from, st.to, elapsed);
            st.from = drawn;
            st.to = target_fill;
            st.surge_started = now;
            // (a step that lands after the capsule had started sinking brings it back in as at first, not with a blink)
            if now.saturating_duration_since(st.last_step).as_secs_f32() * 1000.0 > HOLD_MS {
                st.shown_at = now;
            }
            st.last_step = now;
            st.value = level;
            st.muted = muted;
        }
        Some(st) => {
            let shown = st.window_shown;
            *st = HudState { kind, muted, value: level, shown_at: now, last_step: now, from: 0.0, to: target_fill, surge_started: now, window_shown: shown };
        }
        None => {
            *state = Some(HudState { kind, muted, value: level, shown_at: now, last_step: now, from: 0.0, to: target_fill, surge_started: now, window_shown: false });
        }
    }
}

/// Ease out with a small overshoot: past 1 by about 7% at its furthest, then settling on 1. Pure.
pub fn ease_out_back(t: f32) -> f32 {
    const C1: f32 = 1.4;
    const C3: f32 = C1 + 1.0;
    let u = t.clamp(0.0, 1.0) - 1.0;
    1.0 + C3 * u * u * u + C1 * u * u
}

pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t) * (1.0 - t) * (1.0 - t)
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The bar's fill `ms` after a change from `from` to `to` (0 to 1): eased out, overshooting a little, kept inside the bar. Pure.
pub fn surge_fill(from: f32, to: f32, ms: f32) -> f32 {
    let t = (ms / HUD_FILL_MS).clamp(0.0, 1.0);
    (from + (to - from) * ease_out_back(t)).clamp(0.0, 1.0)
}

/// The capsule's layout in logical pixels (before the monitor's DPI scale): RustyFiles' compact capsule proportions (6 px left
/// padding, a 24 px plate, 10 px gaps, the level bar, the right-aligned percent in a box at least 36 px wide, 14 px right padding).
struct Layout {
    s: f32,
    pad: f32,
    pill_w: f32,
    pill_h: f32,
    radius: f32,
    plate_d: f32,
    plate_cx: f32,
    plate_cy: f32,
    glyph_k: f32,
    bar_x: f32,
    bar_y: f32,
    bar_w: f32,
    bar_h: f32,
    pct_x: f32,
    pct_y: f32,
    pct_w: f32,
    pct_px: f32,
    canvas_w: i32,
    canvas_h: i32,
}

impl Layout {
    fn new(text_scale: f32, scale: f32) -> Layout {
        let ts = text_scale.clamp(0.85, 1.25);
        let pad = PAD;
        let (pill_w, pill_h) = (PILL_W, PILL_H);
        let plate_d = 24.0;
        let plate_cx = pad + 6.0 + plate_d / 2.0;
        let plate_cy = pad + pill_h / 2.0;
        let pct_px = 13.0 * ts;
        // (a wider number box for larger text takes its room from the bar, so the capsule keeps the capsule's width)
        let pct_w = 36.0 * ts.max(1.0);
        let bar_h = 7.0;
        let bar_w = pill_w - 6.0 - plate_d - 10.0 - 10.0 - pct_w - 14.0;
        let bar_x = pad + 6.0 + plate_d + 10.0;
        let bar_y = pad + (pill_h - bar_h) / 2.0;
        let pct_x = bar_x + bar_w + 10.0;
        // (generic typographic draws from the top of the line; the percent's digits centre on the capsule at this offset)
        let pct_y = pad + (pill_h - pct_px) / 2.0 - 0.5;
        Layout {
            s: scale,
            pad,
            pill_w,
            pill_h,
            radius: pill_h / 2.0,
            plate_d,
            plate_cx,
            plate_cy,
            // (RustyFiles draws its 13 px icon in the 24 px plate; the vector glyphs here are drawn for a 54 px plate)
            glyph_k: 0.56,
            bar_x,
            bar_y,
            bar_w,
            bar_h,
            pct_x,
            pct_y,
            pct_w,
            pct_px,
            canvas_w: ((pill_w + 2.0 * pad) * scale).round().max(1.0) as i32,
            canvas_h: ((pill_h + 2.0 * pad) * scale).round().max(1.0) as i32,
        }
    }
}

/// The work area of the monitor the pointer is on, and its DPI scale (1.0 at 96 DPI).
fn cursor_monitor() -> (RECT, f32) {
    let mut pt = POINT::default();
    let _ = unsafe { GetCursorPos(&mut pt) };
    let hmon = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let ok = unsafe { GetMonitorInfoW(hmon, &mut info) }.as_bool();
    let work = if ok { info.rcWork } else { RECT { left: 0, top: 0, right: 1280, bottom: 720 } };
    let (mut dx, mut dy) = (96u32, 96u32);
    let _ = unsafe { GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) };
    let scale = if dx >= 48 { dx as f32 / 96.0 } else { 1.0 };
    (work, scale)
}

unsafe extern "system" fn hud_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

fn create_hud_window() -> HWND {
    let instance = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
    let class = w!("RustyTouchpad.Hud");
    let wc = WNDCLASSW { lpfnWndProc: Some(hud_proc), hInstance: instance.into(), lpszClassName: class, ..Default::default() };
    unsafe {
        RegisterClassW(&wc);
    }
    let ex = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST;
    unsafe { CreateWindowExW(ex, class, w!(""), WS_POPUP, 0, 0, 10, 10, None, None, Some(instance.into()), None) }.unwrap_or_default()
}

/// The DIB section, its memory DC, and the GDI+ bitmap and graphics that draw straight into its bits.
struct Surface {
    w: i32,
    h: i32,
    hdc: HDC,
    hbmp: windows::Win32::Graphics::Gdi::HBITMAP,
    bitmap: *mut GpBitmap,
    graphics: *mut GpGraphics,
}

impl Surface {
    fn new(w: i32, h: i32) -> Option<Surface> {
        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h, // top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };
        let mut bits: *mut c_void = null_mut();
        let hbmp = unsafe { CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) }.ok()?;
        if bits.is_null() {
            unsafe {
                let _ = DeleteObject(hbmp.into());
            }
            return None;
        }
        let hdc = unsafe { CreateCompatibleDC(None) };
        if hdc.0.is_null() {
            unsafe {
                let _ = DeleteObject(hbmp.into());
            }
            return None;
        }
        unsafe {
            SelectObject(hdc, hbmp.into());
        }
        let mut bitmap: *mut GpBitmap = null_mut();
        let status = unsafe { GdipCreateBitmapFromScan0(w, h, w * 4, PIXEL_FORMAT_32BPP_PARGB, Some(bits as *const u8), &mut bitmap) };
        if status.0 != 0 || bitmap.is_null() {
            unsafe {
                let _ = DeleteDC(hdc);
                let _ = DeleteObject(hbmp.into());
            }
            crate::note!("hud: GdipCreateBitmapFromScan0 failed (status {})", status.0);
            return None;
        }
        let mut graphics: *mut GpGraphics = null_mut();
        let status = unsafe { GdipGetImageGraphicsContext(bitmap as *mut GpImage, &mut graphics) };
        if status.0 != 0 || graphics.is_null() {
            unsafe {
                let _ = GdipDisposeImage(bitmap as *mut GpImage);
                let _ = DeleteDC(hdc);
                let _ = DeleteObject(hbmp.into());
            }
            crate::note!("hud: GdipGetImageGraphicsContext failed (status {})", status.0);
            return None;
        }
        unsafe {
            GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
            GdipSetPixelOffsetMode(graphics, PixelOffsetModeHalf);
            GdipSetTextRenderingHint(graphics, TextRenderingHintAntiAlias);
        }
        Some(Surface { w, h, hdc, hbmp, bitmap, graphics })
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            let _ = GdipDeleteGraphics(self.graphics);
            let _ = GdipDisposeImage(self.bitmap as *mut GpImage);
            let _ = DeleteObject(self.hbmp.into());
            let _ = DeleteDC(self.hdc);
        }
    }
}

/// Draws one frame and updates the layered window. True when the capsule has finished fading out (the caller hides the window).
fn render_frame(hwnd: HWND, st: &mut HudState, ink: &Ink, surface: &mut Option<Surface>) -> bool {
    let now = Instant::now();
    let (work, scale) = cursor_monitor();
    let layout = Layout::new(ink.text_scale, scale);
    let (w, h) = (layout.canvas_w, layout.canvas_h);
    if surface.as_ref().is_none_or(|s| s.w != w || s.h != h) {
        *surface = Surface::new(w, h);
        if surface.is_none() {
            return true;
        }
    }
    let surf = match surface.as_mut() {
        Some(s) => s,
        None => return true,
    };

    let appear_ms = now.saturating_duration_since(st.shown_at).as_secs_f32() * 1000.0;
    let appear = (appear_ms / APPEAR_MS).clamp(0.0, 1.0);
    let since_ms = now.saturating_duration_since(st.surge_started).as_secs_f32() * 1000.0;
    let hold_ms = now.saturating_duration_since(st.last_step).as_secs_f32() * 1000.0;
    let fade = ((hold_ms - HOLD_MS) / FADE_MS).clamp(0.0, 1.0);
    let fill = surge_fill(st.from, st.to, since_ms);
    let alpha = ease_out_cubic(appear) * (1.0 - smooth(fade));
    // (rises into place from a little below, and sinks away again as it fades)
    let shift = (1.0 - ease_out_cubic(appear)) * 12.0 + smooth(fade) * 5.0;
    let win_x = work.left + ((work.right - work.left) - w) / 2;
    let rest_y = work.bottom as f32 - (BOTTOM_LIFT + layout.pad + layout.pill_h) * scale;
    let win_y = (rest_y + shift * scale).round() as i32;

    if !st.window_shown {
        let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
        st.window_shown = true;
    }

    draw_frame(surf, &layout, ink, st, fill);

    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: (alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    let dst = POINT { x: win_x, y: win_y };
    let size = SIZE { cx: w, cy: h };
    let src = POINT { x: 0, y: 0 };
    // (topmost again on every frame: the capsule stays above RustyFiles' HyperIsland when both show a brightness change)
    let _ = unsafe { SetWindowPos(hwnd, Some(HWND_TOPMOST), win_x, win_y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW) };
    let _ = unsafe { UpdateLayeredWindow(hwnd, None, Some(&dst), Some(&size), Some(surf.hdc), Some(&src), COLORREF(0), Some(&blend), ULW_ALPHA) };

    hold_ms >= HOLD_MS + FADE_MS
}

fn draw_frame(surf: &Surface, l: &Layout, ink: &Ink, st: &HudState, fill: f32) {
    unsafe {
        let _ = GdipGraphicsClear(surf.graphics, 0x00000000);
    }
    let g = Gfx::new(surf.graphics, l.s);
    let (pad, pw, ph, r) = (l.pad, l.pill_w, l.pill_h, l.radius);

    // 1. Soft shadow behind the capsule: rounded rectangles, widest and faintest outermost.
    let shadow = if ink.dark { 1.0 } else { 0.55 };
    for (inflate, a) in [(8.0, 0.030), (6.0, 0.045), (4.0, 0.060), (2.4, 0.080), (1.1, 0.100)] {
        g.fill_round(pad - inflate, pad + 2.5 + inflate * 0.22, pw + 2.0 * inflate, ph + 2.0 * inflate, r + inflate, Col::BLACK.scale_a(a * shadow));
    }

    // 2. The capsule surface: the system theme's neutral dark or light, with a soft top-to-bottom gradient.
    g.fill_round_grad_v(pad, pad, pw, ph, r, ink.surface_top, ink.surface_bottom);

    // 3. Sheen on top and a quiet border.
    let sheen = if ink.dark { Col::WHITE.scale_a(0.07) } else { Col::WHITE.scale_a(0.55) };
    g.stroke_round(pad + 0.6, pad + 0.6, pw - 1.2, ph - 1.2, r - 0.6, 1.0, sheen);
    g.stroke_round(pad + 0.5, pad + 0.5, pw - 1.0, ph - 1.0, r - 0.5, 1.0, ink.border);

    // 4. The symbol plate: a round accent-tinted disc with the speaker or the sun in the accent colour. Nothing glows around
    //    it while the level changes (the user asked for the halo to be gone); only the bar and the number move.
    let pr = l.plate_d / 2.0;
    g.fill_circle(l.plate_cx, l.plate_cy, pr, ink.accent.a(0.22));
    match st.kind {
        HudKind::Brightness => draw_sun(&g, l.plate_cx, l.plate_cy, l.glyph_k, ink.accent),
        HudKind::Volume => {
            let waves = if st.muted || st.value <= 0.0 {
                0
            } else if st.value >= 0.5 {
                2
            } else {
                1
            };
            draw_speaker(&g, l.plate_cx, l.plate_cy, l.glyph_k, waves, st.muted, ink.accent);
        }
    }

    // 5. The level bar: a quiet track, the accent-coloured fill that glides to the new level, and its small bead.
    let (bx, by, bw, bh) = (l.bar_x, l.bar_y, l.bar_w, l.bar_h);
    let br = bh / 2.0;
    g.fill_round(bx, by, bw, bh, br, ink.track);
    let fw = bw * fill.clamp(0.0, 1.0);
    if fw > 0.4 {
        let c_left = ink.accent;
        let c_right = ink.accent.lighten(0.20);
        if fw < bh {
            g.fill_circle(bx + br, by + br, br, c_right);
        } else {
            g.fill_round_grad_h(bx, by, fw, bh, br, c_left, c_right);
        }
        let bead_x = (bx + fw - br).max(bx + br);
        // (the bead is a plain light dot at the fill's edge; it does not glow either)
        let bead = if ink.dark { Col::WHITE.scale_a(0.85) } else { Col::WHITE };
        g.fill_circle(bead_x, by + br, br, bead);
    }

    // 6. The percent, right-aligned at the capsule's end.
    let pct = format!("{}%", (st.value * 100.0).round().clamp(0.0, 100.0) as i32);
    g.text(&pct, &ink.font, l.pct_x, l.pct_y, l.pct_w, l.pct_px * 1.6, l.pct_px, true, ink.text, true);

    unsafe {
        let _ = GdipFlush(surf.graphics, FlushIntentionSync);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_surge_fills_to_the_new_level_with_a_small_overshoot_and_settles() {
        assert_eq!(surge_fill(0.0, 0.5, 0.0), 0.0, "starts where it was");
        assert_eq!(surge_fill(0.0, 0.5, HUD_FILL_MS), 0.5, "ends on the level");
        assert_eq!(surge_fill(0.0, 0.5, HUD_FILL_MS * 2.0), 0.5, "and stays");
        assert!((ease_out_back(0.0) - 0.0).abs() < 1e-6);
        assert!((ease_out_back(1.0) - 1.0).abs() < 1e-6);
        let mut peak: f32 = 0.0;
        let mut past_target = false;
        for i in 0..=100 {
            let v = surge_fill(0.0, 0.5, HUD_FILL_MS * i as f32 / 100.0);
            peak = peak.max(v);
            past_target |= v > 0.5;
        }
        assert!(past_target, "the fill overshoots the new level");
        assert!(peak > 0.5 && peak < 0.6, "by a small share of the step, kept in the bar: {peak}");
        assert_eq!(surge_fill(1.0, 1.0, HUD_FILL_MS * 0.5), 1.0);
        assert_eq!(surge_fill(0.0, 0.0, HUD_FILL_MS * 0.5), 0.0);
        assert!((surge_fill(0.98, 1.0, HUD_FILL_MS * 0.6) - 1.0).abs() < 1e-6, "clamped at the bar's end");
    }

    #[test]
    fn a_muted_volume_empties_the_bar_but_keeps_the_number() {
        let mut state = None;
        apply_show(&mut state, HudKind::Volume, 0.4, true);
        let st = state.as_ref().unwrap();
        assert_eq!(st.to, 0.0, "the bar is empty while muted");
        assert_eq!(st.value, 0.4, "the number still says 40%");
        apply_show(&mut state, HudKind::Volume, 0.4, false);
        assert_eq!(state.as_ref().unwrap().to, 0.4);
        apply_show(&mut state, HudKind::Brightness, 0.7, false);
        assert_eq!(state.as_ref().unwrap().kind, HudKind::Brightness);
        assert_eq!(state.as_ref().unwrap().to, 0.7);
    }

    #[test]
    fn a_step_that_lands_while_the_capsule_is_fading_brings_it_back_in_full() {
        let mut state = None;
        apply_show(&mut state, HudKind::Volume, 0.3, false);
        {
            let st = state.as_mut().unwrap();
            st.last_step = Instant::now() - Duration::from_millis(1400);
        }
        let before = state.as_ref().unwrap().shown_at;
        apply_show(&mut state, HudKind::Volume, 0.35, false);
        let st = state.as_ref().unwrap();
        assert!(st.shown_at > before, "the rise-in plays again instead of a blink");
        assert_eq!(st.to, 0.35);
    }

    #[test]
    fn the_layout_is_rustyfiles_compact_capsule_and_keeps_its_parts_inside() {
        let normal = Layout::new(1.0, 1.0);
        assert_eq!(normal.pill_w, PILL_W);
        assert_eq!(normal.pill_h, PILL_H);
        assert_eq!(normal.radius, PILL_H / 2.0);
        assert_eq!(normal.canvas_w, (PILL_W + 2.0 * PAD) as i32);
        assert_eq!(normal.canvas_h, (PILL_H + 2.0 * PAD) as i32);
        let large = Layout::new(1.25, 1.0);
        assert!(large.pct_w > normal.pct_w);
        assert!(large.bar_w < normal.bar_w, "the wider number box takes its room from the bar; the capsule stays 220 wide");
        assert_eq!(large.pill_w, normal.pill_w);
        assert_eq!(large.canvas_w, normal.canvas_w);
        // (the plate, the bar and the number sit in a row inside the capsule)
        assert!(normal.bar_x > normal.plate_cx + normal.plate_d / 2.0);
        assert!((normal.bar_x + normal.bar_w + 10.0 - normal.pct_x).abs() < 0.01);
        assert!(normal.pct_x + normal.pct_w < normal.pad + normal.pill_w);
        assert!(normal.bar_y + normal.bar_h < normal.pad + normal.pill_h);
        // (the plate's ring, up to 5.5 px beyond its edge, stays inside the capsule's height)
        assert!(normal.plate_cy - (normal.plate_d / 2.0 + 5.5) >= normal.pad - 0.01);
        // (two thirds of the height of the plate's plate: the capsule's bottom lift keeps it above RustyFiles' dock)
        assert!(BOTTOM_LIFT >= 60.0 && BOTTOM_LIFT < 120.0);
        let scaled = Layout::new(1.0, 1.25);
        assert_eq!(scaled.canvas_w, (normal.canvas_w as f32 * 1.25).round() as i32);
        assert_eq!(scaled.canvas_h, (normal.canvas_h as f32 * 1.25).round() as i32);
    }
}

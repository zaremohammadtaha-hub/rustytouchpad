//! GDI+ drawing for the HUD and the tray icon: rounded shapes, gradients, text and the two vector symbols.
//!
//! Every helper takes logical pixels (96 DPI, the add-on's base layout); the [`Gfx`] scale turns them into physical pixels for the
//! monitor the HUD is on. GDI+ objects are created and released inside each call: a 60 fps HUD that leaked one brush a frame would
//! run into GDI+'s handle limits within minutes.

use std::ptr::null_mut;
use std::sync::OnceLock;

use windows::core::PCWSTR;
use windows::Win32::Graphics::GdiPlus::*;

use crate::look::Col;

/// Horizontal alignment of a line of text inside its box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// Starts GDI+ once for the process. False when it could not start (the HUD then simply stays hidden).
pub fn startup() -> bool {
    static OK: OnceLock<bool> = OnceLock::new();
    *OK.get_or_init(|| {
        let input = GdiplusStartupInput { GdiplusVersion: 1, ..Default::default() };
        let mut token = 0usize;
        let status = unsafe { GdiplusStartup(&mut token, &input, null_mut()) };
        if status == Ok && token != 0 {
            crate::note!("gdi+: started");
            true
        } else {
            crate::note!("gdi+: GdiplusStartup failed (status {})", status.0);
            false
        }
    })
}

/// A GDI+ drawing context and the logical→physical scale of the monitor it draws for.
pub struct Gfx {
    g: *mut GpGraphics,
    s: f32,
}

impl Gfx {
    pub fn new(g: *mut GpGraphics, scale: f32) -> Gfx {
        Gfx { g, s: scale.max(0.5) }
    }

    fn round_path(&self, x: f32, y: f32, w: f32, h: f32, r: f32) -> *mut GpPath {
        let s = self.s;
        let (x, y, w, h) = (x * s, y * s, w * s, h * s);
        let r = r.min(w.max(0.0) / s / 2.0).min(h.max(0.0) / s / 2.0).max(0.0) * s;
        let mut path: *mut GpPath = null_mut();
        unsafe {
            if GdipCreatePath(FillModeWinding, &mut path) != Ok {
                return null_mut();
            }
            if r < 0.5 {
                let _ = GdipAddPathRectangle(path, x, y, w.max(0.1), h.max(0.1));
            } else {
                let d = 2.0 * r;
                let _ = GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
                let _ = GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
                let _ = GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
                let _ = GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
                let _ = GdipClosePathFigure(path);
            }
        }
        path
    }

    fn solid(&self, c: Col) -> *mut GpSolidFill {
        let mut brush: *mut GpSolidFill = null_mut();
        unsafe {
            let _ = GdipCreateSolidFill(c.argb(), &mut brush);
        }
        brush
    }

    fn fill_path_with(&self, path: *mut GpPath, brush: *mut GpBrush) {
        if path.is_null() || brush.is_null() {
            return;
        }
        unsafe {
            let _ = GdipFillPath(self.g, brush, path);
            let _ = GdipDeletePath(path);
        }
    }

    /// Filled rounded rectangle with one colour.
    pub fn fill_round(&self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Col) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let path = self.round_path(x, y, w, h, r);
        let brush = self.solid(c);
        self.fill_path_with(path, brush as *mut GpBrush);
        unsafe {
            let _ = GdipDeleteBrush(brush as *mut GpBrush);
        }
    }

    fn fill_path_grad(&self, path: *mut GpPath, rect: (f32, f32, f32, f32), c1: Col, c2: Col, mode: LinearGradientMode) {
        if path.is_null() {
            return;
        }
        let (x, y, w, h) = rect;
        let r = RectF { X: x * self.s, Y: y * self.s, Width: w * self.s, Height: h * self.s };
        let mut grad: *mut GpLineGradient = null_mut();
        unsafe {
            if GdipCreateLineBrushFromRect(&r, c1.argb(), c2.argb(), mode, WrapModeTile, &mut grad) != Ok || grad.is_null() {
                let _ = GdipDeletePath(path);
                return;
            }
            let _ = GdipFillPath(self.g, grad as *mut GpBrush, path);
            let _ = GdipDeleteBrush(grad as *mut GpBrush);
            let _ = GdipDeletePath(path);
        }
    }

    /// Filled rounded rectangle, a vertical gradient from `top` to `bottom`.
    pub fn fill_round_grad_v(&self, x: f32, y: f32, w: f32, h: f32, r: f32, top: Col, bottom: Col) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let path = self.round_path(x, y, w, h, r);
        self.fill_path_grad(path, (x, y, w, h), top, bottom, LinearGradientModeVertical);
    }

    /// Filled rounded rectangle, a horizontal gradient from `left` to `right`.
    pub fn fill_round_grad_h(&self, x: f32, y: f32, w: f32, h: f32, r: f32, left: Col, right: Col) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let path = self.round_path(x, y, w, h, r);
        self.fill_path_grad(path, (x, y, w, h), left, right, LinearGradientModeHorizontal);
    }

    /// Strokes a rounded rectangle outline.
    pub fn stroke_round(&self, x: f32, y: f32, w: f32, h: f32, r: f32, width: f32, c: Col) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let path = self.round_path(x, y, w, h, r);
        let mut pen: *mut GpPen = null_mut();
        unsafe {
            if GdipCreatePen1(c.argb(), width * self.s, UnitPixel, &mut pen) == Ok && !path.is_null() {
                let _ = GdipDrawPath(self.g, pen, path);
            }
            if !pen.is_null() {
                let _ = GdipDeletePen(pen);
            }
            if !path.is_null() {
                let _ = GdipDeletePath(path);
            }
        }
    }

    pub fn fill_circle(&self, cx: f32, cy: f32, r: f32, c: Col) {
        if r <= 0.0 {
            return;
        }
        let brush = self.solid(c);
        unsafe {
            let _ = GdipFillEllipse(self.g, brush as *mut GpBrush, (cx - r) * self.s, (cy - r) * self.s, 2.0 * r * self.s, 2.0 * r * self.s);
            let _ = GdipDeleteBrush(brush as *mut GpBrush);
        }
    }

    /// A line with round caps.
    pub fn line(&self, x1: f32, y1: f32, x2: f32, y2: f32, width: f32, c: Col) {
        let mut pen: *mut GpPen = null_mut();
        unsafe {
            if GdipCreatePen1(c.argb(), width * self.s, UnitPixel, &mut pen) == Ok {
                let _ = GdipSetPenStartCap(pen, LineCapRound);
                let _ = GdipSetPenEndCap(pen, LineCapRound);
                let _ = GdipDrawLine(self.g, pen, x1 * self.s, y1 * self.s, x2 * self.s, y2 * self.s);
                let _ = GdipDeletePen(pen);
            }
        }
    }

    /// An arc of a circle, round-capped. Angles in degrees, clockwise from 3 o'clock (GDI+).
    pub fn arc(&self, cx: f32, cy: f32, r: f32, start_deg: f32, sweep_deg: f32, width: f32, c: Col) {
        let mut path: *mut GpPath = null_mut();
        let mut pen: *mut GpPen = null_mut();
        unsafe {
            if GdipCreatePath(FillModeWinding, &mut path) != Ok {
                return;
            }
            let _ = GdipAddPathArc(path, (cx - r) * self.s, (cy - r) * self.s, 2.0 * r * self.s, 2.0 * r * self.s, start_deg, sweep_deg);
            if GdipCreatePen1(c.argb(), width * self.s, UnitPixel, &mut pen) == Ok {
                let _ = GdipSetPenStartCap(pen, LineCapRound);
                let _ = GdipSetPenEndCap(pen, LineCapRound);
                let _ = GdipDrawPath(self.g, pen, path);
                let _ = GdipDeletePen(pen);
            }
            let _ = GdipDeletePath(path);
        }
    }

    /// Filled polygon.
    pub fn fill_poly(&self, points: &[(f32, f32)], c: Col) {
        if points.len() < 3 {
            return;
        }
        let scaled: Vec<PointF> = points.iter().map(|&(x, y)| PointF { X: x * self.s, Y: y * self.s }).collect();
        let mut path: *mut GpPath = null_mut();
        unsafe {
            if GdipCreatePath(FillModeWinding, &mut path) != Ok {
                return;
            }
            let _ = GdipAddPathLine2(path, scaled.as_ptr(), scaled.len() as i32);
            let _ = GdipClosePathFigure(path);
        }
        let brush = self.solid(c);
        self.fill_path_with(path, brush as *mut GpBrush);
        unsafe {
            let _ = GdipDeleteBrush(brush as *mut GpBrush);
        }
    }

    /// A polyline with round caps and joins (the tray icon's chevron).
    pub fn polyline(&self, points: &[(f32, f32)], width: f32, c: Col) {
        if points.len() < 2 {
            return;
        }
        let scaled: Vec<PointF> = points.iter().map(|&(x, y)| PointF { X: x * self.s, Y: y * self.s }).collect();
        let mut path: *mut GpPath = null_mut();
        let mut pen: *mut GpPen = null_mut();
        unsafe {
            if GdipCreatePath(FillModeWinding, &mut path) != Ok {
                return;
            }
            let _ = GdipAddPathLine2(path, scaled.as_ptr(), scaled.len() as i32);
            if GdipCreatePen1(c.argb(), width * self.s, UnitPixel, &mut pen) == Ok {
                let _ = GdipSetPenStartCap(pen, LineCapRound);
                let _ = GdipSetPenEndCap(pen, LineCapRound);
                let _ = GdipSetPenLineJoin(pen, LineJoinRound);
                let _ = GdipDrawPath(self.g, pen, path);
                let _ = GdipDeletePen(pen);
            }
            let _ = GdipDeletePath(path);
        }
    }

    /// Text at `(x, y)` inside a box of `(w, h)` logical pixels, drawn with the generic typographic format (no leading margin).
    #[allow(clippy::too_many_arguments)]
    pub fn text(&self, text: &str, family: &str, x: f32, y: f32, w: f32, h: f32, size_px: f32, bold: bool, c: Col, align_right: bool) {
        self.text_in(text, family, x, y, w, h, size_px, bold, c, if align_right { Align::Right } else { Align::Left });
    }

    /// Like [`Gfx::text`], with left, centre or right alignment inside the box.
    #[allow(clippy::too_many_arguments)]
    pub fn text_in(&self, text: &str, family: &str, x: f32, y: f32, w: f32, h: f32, size_px: f32, bold: bool, c: Col, align: Align) {
        if text.is_empty() {
            return;
        }
        let wide: Vec<u16> = text.encode_utf16().collect();
        let names: Vec<Vec<u16>> = [family, "Segoe UI", "Arial"].iter().map(|n| n.encode_utf16().chain(std::iter::once(0)).collect()).collect();
        let style = if bold { FontStyleBold.0 } else { FontStyleRegular.0 };
        unsafe {
            let mut brush: *mut GpSolidFill = null_mut();
            if GdipCreateSolidFill(c.argb(), &mut brush) != Ok {
                return;
            }
            // (the generic typographic format is GDI+'s one global object shared with the HUD thread: work on a clone and always
            // set the alignment, so a centred line here cannot leave the next left-aligned line centred)
            let mut generic: *mut GpStringFormat = null_mut();
            if GdipStringFormatGetGenericTypographic(&mut generic) != Ok || generic.is_null() {
                let _ = GdipDeleteBrush(brush as *mut GpBrush);
                return;
            }
            let mut format: *mut GpStringFormat = null_mut();
            if GdipCloneStringFormat(generic, &mut format) != Ok || format.is_null() {
                let _ = GdipDeleteBrush(brush as *mut GpBrush);
                return;
            }
            let _ = GdipSetStringFormatFlags(format, StringFormatFlagsNoWrap.0 | StringFormatFlagsNoClip.0);
            let _ = GdipSetStringFormatTrimming(format, StringTrimmingNone);
            let alignment = match align {
                Align::Left => StringAlignmentNear,
                Align::Center => StringAlignmentCenter,
                Align::Right => StringAlignmentFar,
            };
            let _ = GdipSetStringFormatAlign(format, alignment);
            let rect = RectF { X: x * self.s, Y: y * self.s, Width: w * self.s, Height: h * self.s };
            let mut drawn = false;
            for name in &names {
                let mut font_family: *mut GpFontFamily = null_mut();
                if GdipCreateFontFamilyFromName(PCWSTR(name.as_ptr()), null_mut(), &mut font_family) != Ok || font_family.is_null() {
                    continue;
                }
                let mut font: *mut GpFont = null_mut();
                if GdipCreateFont(font_family, size_px * self.s, style, UnitPixel, &mut font) == Ok && !font.is_null() {
                    let _ = GdipDrawString(self.g, PCWSTR(wide.as_ptr()), wide.len() as i32, font, &rect, format, brush as *const GpBrush);
                    let _ = GdipDeleteFont(font);
                    drawn = true;
                }
                let _ = GdipDeleteFontFamily(font_family);
                if drawn {
                    break;
                }
            }
            let _ = GdipDeleteStringFormat(format);
            let _ = GdipDeleteBrush(brush as *mut GpBrush);
        }
    }
}

/// The speaker symbol, centred at `(cx, cy)` in logical units, `k` times the size it was drawn for a 54 px plate: `waves` 0, 1
/// or 2 for silent, half or loud, and a cross when muted.
pub fn draw_speaker(g: &Gfx, cx: f32, cy: f32, k: f32, waves: u8, muted: bool, c: Col) {
    let p = |x: f32, y: f32| (cx + x * k, cy + y * k);
    let pen = |w: f32| (w * k).max(1.35);
    g.fill_round(cx - 11.6 * k, cy - 3.7 * k, 5.4 * k, 7.4 * k, 1.5 * k, c);
    let cone = [p(-6.6, -3.9), p(0.6, -9.4), p(0.6, 9.4), p(-6.6, 3.9)];
    g.fill_poly(&cone, c);
    if muted {
        let (a, b) = (p(4.8, -4.6), p(12.2, 4.6));
        g.line(a.0, a.1, b.0, b.1, pen(2.2), c);
        let (a, b) = (p(12.2, -4.6), p(4.8, 4.6));
        g.line(a.0, a.1, b.0, b.1, pen(2.2), c);
    } else {
        if waves >= 1 {
            g.arc(cx + 0.6 * k, cy, 6.4 * k, -48.0, 96.0, pen(2.0), c);
        }
        if waves >= 2 {
            g.arc(cx + 0.6 * k, cy, 11.2 * k, -48.0, 96.0, pen(2.0), c);
        }
    }
}

/// The sun symbol (brightness), centred at `(cx, cy)` in logical units, `k` times the size it was drawn for a 54 px plate.
pub fn draw_sun(g: &Gfx, cx: f32, cy: f32, k: f32, c: Col) {
    g.fill_circle(cx, cy, 4.6 * k, c);
    for i in 0..8 {
        let a = i as f32 * std::f32::consts::TAU / 8.0;
        let (sin, cos) = a.sin_cos();
        g.line(cx + cos * 7.9 * k, cy + sin * 7.9 * k, cx + cos * 11.3 * k, cy + sin * 11.3 * k, (2.2 * k).max(1.35), c);
    }
}


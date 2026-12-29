//! The RustyTouchpad mark drawn at run time with GDI+ for the tray icon and the launcher's sidebar: the accent's rounded
//! tile with a dark glass touchpad slab, three finger dots and a downward swipe arrow in white. Drawn at run time so the
//! tile follows `look.json`'s accent like the HUD does.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::null_mut;

use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS, DeleteObject};
use windows::Win32::Graphics::GdiPlus::{
    FlushIntentionSync, GdipCreateBitmapFromScan0, GdipDeleteGraphics, GdipDisposeImage, GdipFlush, GdipGetImageGraphicsContext, GdipGraphicsClear, GdipSetPixelOffsetMode, GdipSetSmoothingMode,
    GpBitmap, GpGraphics, GpImage, PixelOffsetModeHalf, SmoothingModeAntiAlias,
};
use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, HICON, ICONINFO};

use crate::gfx::{Gfx, startup};
use crate::look::{Col, Ink};

const ICON: i32 = 32;

/// Draws the mark in a `size` x `size` box at `(x, y)`: the accent-rounded tile, its inset dark touchpad slab, and the
/// white glyph of three fingertip dots over a down arrow. Geometry follows `assets/rustytouchpad-256.png` (the plate is
/// mapped onto the box); the glyph is a touch bolder than the 256 px artwork so it stays crisp at 28–36 px.
pub fn draw_mark(g: &Gfx, x: f32, y: f32, size: f32, accent: Col) {
    let k = size / 223.0;
    let ux = |v: f32| x + (v - 16.5) * k;
    let uy = |v: f32| y + (v - 16.5) * k;
    let cx = x + size * 0.5;
    let cy = y + size * 0.5;
    let top = accent.lighten(0.24);
    let bottom = accent.darken(0.20);
    // (rounded plate with a light inner rim)
    g.fill_round_grad_v(x, y, size, size, size * 0.22, top, bottom);
    g.stroke_round(x + 0.6, y + 0.6, size - 1.2, size - 1.2, size * 0.215, 0.9, Col::WHITE.scale_a(0.20));
    // (inset touchpad slab: dark translucent glass with its own top-lit rim)
    g.fill_round(ux(52.0), uy(54.0), 152.0 * k, 148.0 * k, 34.0 * k, accent.darken(0.68).a(0.60));
    g.stroke_round(ux(52.0), uy(54.0), 152.0 * k, 148.0 * k, 34.0 * k, 0.8, Col::WHITE.scale_a(0.22));
    // (three fingers over a downward arrow, around the plate's centre)
    let s = k * 1.08;
    g.fill_circle(cx + (90.0 - 128.0) * s, cy + (103.0 - 128.0) * s, 12.5 * s, Col::WHITE);
    g.fill_circle(cx, cy + (95.0 - 128.0) * s, 15.0 * s, Col::WHITE);
    g.fill_circle(cx + (166.0 - 128.0) * s, cy + (103.0 - 128.0) * s, 12.5 * s, Col::WHITE);
    g.line(cx, cy, cx, cy + (172.0 - 128.0) * s, 18.0 * s, Col::WHITE);
    g.polyline(&[(cx + (100.0 - 128.0) * s, cy + (147.0 - 128.0) * s), (cx, cy + (175.5 - 128.0) * s), (cx + (156.0 - 128.0) * s, cy + (147.0 - 128.0) * s)], 18.0 * s, Col::WHITE);
}

/// Draws the 32 x 32 tray icon for `ink`. The caller owns the HICON (`DestroyIcon` when it is replaced or the add-on exits).
pub fn make_icon(ink: &Ink) -> Option<HICON> {
    if !startup() {
        return None;
    }
    let mut bmi = BITMAPINFO::default();
    bmi.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: ICON, biHeight: -ICON, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() };
    let mut bits: *mut c_void = null_mut();
    let hcolor = match unsafe { CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) } {
        Ok(h) => h,
        Err(e) => {
            crate::note!("tray icon: CreateDIBSection failed: {e}");
            return None;
        }
    };
    if bits.is_null() {
        unsafe {
            let _ = DeleteObject(hcolor.into());
        }
        crate::note!("tray icon: CreateDIBSection gave no pixels");
        return None;
    }
    let mut bitmap: *mut GpBitmap = null_mut();
    let status = unsafe { GdipCreateBitmapFromScan0(ICON, ICON, ICON * 4, 0x000E200B, Some(bits as *const u8), &mut bitmap) };
    if status.0 != 0 || bitmap.is_null() {
        unsafe {
            let _ = DeleteObject(hcolor.into());
        }
        crate::note!("tray icon: GdipCreateBitmapFromScan0 failed (status {})", status.0);
        return None;
    }
    let mut graphics: *mut GpGraphics = null_mut();
    let status = unsafe { GdipGetImageGraphicsContext(bitmap as *mut GpImage, &mut graphics) };
    if status.0 != 0 || graphics.is_null() {
        unsafe {
            let _ = GdipDisposeImage(bitmap as *mut GpImage);
            let _ = DeleteObject(hcolor.into());
        }
        crate::note!("tray icon: GdipGetImageGraphicsContext failed (status {})", status.0);
        return None;
    }
    unsafe {
        GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
        GdipSetPixelOffsetMode(graphics, PixelOffsetModeHalf);
        let _ = GdipGraphicsClear(graphics, 0);
    }
    {
        let g = Gfx::new(graphics, 1.0);
        draw_mark(&g, 2.0, 2.0, 28.0, ink.accent);
    }
    unsafe {
        let _ = GdipFlush(graphics, FlushIntentionSync);
        let _ = GdipDeleteGraphics(graphics);
        let _ = GdipDisposeImage(bitmap as *mut GpImage);
    }
    // (icon bitmaps take straight alpha; GDI+ drew premultiplied pixels)
    let pixels = unsafe { std::slice::from_raw_parts_mut(bits as *mut u32, (ICON * ICON) as usize) };
    for p in pixels.iter_mut() {
        let c = *p;
        let a = c >> 24;
        if a == 0 {
            *p = 0;
        } else if a < 255 {
            let straight = |v: u32| ((v * 255 + a / 2) / a).min(255);
            *p = (a << 24) | (straight((c >> 16) & 0xFF) << 16) | (straight((c >> 8) & 0xFF) << 8) | straight(c & 0xFF);
        }
    }
    // (an all-zero monochrome mask: transparency comes from the colour bitmap's alpha channel)
    let mask = unsafe { CreateBitmap(ICON, ICON, 1, 1, None) };
    let info = ICONINFO { fIcon: true.into(), xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: hcolor };
    let icon = match unsafe { CreateIconIndirect(&info) } {
        Ok(icon) => Some(icon),
        Err(e) => {
            crate::note!("tray icon: CreateIconIndirect failed: {e}");
            None
        }
    };
    unsafe {
        let _ = DeleteObject(hcolor.into());
        let _ = DeleteObject(mask.into());
    }
    icon
}

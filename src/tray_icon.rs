//! The tray icon, drawn from the current look: a rounded tile in the accent colour with three finger dots and a downward swipe
//! chevron in the accent's text colour. Drawn at run time so it follows `look.json` like the HUD does.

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
        let top = ink.accent.mix(Col::WHITE, 0.22).a(1.0);
        let bottom = ink.accent.darken(0.12).a(1.0);
        g.fill_round_grad_v(2.0, 2.0, 28.0, 28.0, 8.5, top, bottom);
        g.stroke_round(2.8, 2.8, 26.4, 26.4, 7.8, 1.0, Col::WHITE.scale_a(0.22));
        let glyph = ink.accent_text;
        // (three fingers over a downward arrow: three fingers swiped down)
        g.fill_circle(11.0, 10.5, 2.1, glyph);
        g.fill_circle(16.0, 9.9, 2.3, glyph);
        g.fill_circle(21.0, 10.5, 2.1, glyph);
        g.line(16.0, 15.2, 16.0, 22.6, 2.6, glyph);
        g.polyline(&[(12.6, 19.6), (16.0, 23.0), (19.4, 19.6)], 2.6, glyph);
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

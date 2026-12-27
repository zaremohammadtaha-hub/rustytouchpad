//! An offscreen surface for the layered windows (the HUD capsule and the launcher): a 32-bit top-down DIB section whose bits
//! GDI+ draws straight into, ready for `UpdateLayeredWindow` with per-pixel alpha. Reused while the size stays the same.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::null_mut;

use windows::Win32::Foundation::{COLORREF, HWND, POINT, SIZE};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HBITMAP, HDC, SelectObject,
};
use windows::Win32::Graphics::GdiPlus::{
    FlushIntentionSync, GdipCreateBitmapFromScan0, GdipDeleteGraphics, GdipDisposeImage, GdipFlush, GdipGetImageGraphicsContext, GdipGraphicsClear, GdipSetPixelOffsetMode, GdipSetSmoothingMode,
    GdipSetTextRenderingHint, GpBitmap, GpGraphics, GpImage, PixelOffsetModeHalf, SmoothingModeAntiAlias, TextRenderingHintAntiAlias,
};
use windows::Win32::UI::WindowsAndMessaging::{ULW_ALPHA, UpdateLayeredWindow};

/// GDI+'s `PixelFormat32bppPARGB`: 32-bit premultiplied ARGB, what `UpdateLayeredWindow` with `AC_SRC_ALPHA` wants.
const PIXEL_FORMAT_32BPP_PARGB: i32 = 0x000E200B;

pub struct Canvas {
    pub w: i32,
    pub h: i32,
    hdc: HDC,
    hbmp: HBITMAP,
    bitmap: *mut GpBitmap,
    pub graphics: *mut GpGraphics,
}

impl Canvas {
    /// A drawing surface `w` x `h` pixels. `None` when Windows or GDI+ refused it (the caller logs and stays hidden).
    pub fn new(w: i32, h: i32) -> Option<Canvas> {
        if w <= 0 || h <= 0 {
            return None;
        }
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
            crate::note!("canvas: GdipCreateBitmapFromScan0 failed (status {})", status.0);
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
            crate::note!("canvas: GdipGetImageGraphicsContext failed (status {})", status.0);
            return None;
        }
        unsafe {
            GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
            GdipSetPixelOffsetMode(graphics, PixelOffsetModeHalf);
            GdipSetTextRenderingHint(graphics, TextRenderingHintAntiAlias);
        }
        Some(Canvas { w, h, hdc, hbmp, bitmap, graphics })
    }

    pub fn clear(&self) {
        unsafe {
            let _ = GdipGraphicsClear(self.graphics, 0);
        }
    }

    pub fn flush(&self) {
        unsafe {
            let _ = GdipFlush(self.graphics, FlushIntentionSync);
        }
    }

    /// Puts the surface on the screen at `(x, y)` as a layered window, with a whole-window opacity `alpha` (255 opaque).
    pub fn present(&self, hwnd: HWND, x: i32, y: i32, alpha: u8) {
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: alpha, AlphaFormat: AC_SRC_ALPHA as u8 };
        let dst = POINT { x, y };
        let size = SIZE { cx: self.w, cy: self.h };
        let src = POINT { x: 0, y: 0 };
        let _ = unsafe { UpdateLayeredWindow(hwnd, None, Some(&dst), Some(&size), Some(self.hdc), Some(&src), COLORREF(0), Some(&blend), ULW_ALPHA) };
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            let _ = GdipDeleteGraphics(self.graphics);
            let _ = GdipDisposeImage(self.bitmap as *mut GpImage);
            let _ = DeleteObject(self.hbmp.into());
            let _ = DeleteDC(self.hdc);
        }
    }
}

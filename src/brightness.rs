//! Display brightness in 5% steps: the laptop's own panel first (`\\.\LCD`, the way Windows' brightness slider asks it), and
//! when that does not answer, the first monitor that answers DDC/CI (the luminance control 0x10, else Windows' own call).
//!
//! `step` returns the level it set (0..1) so the HUD can show it, or `None` when no display answered. Call from one thread,
//! after COM has been initialised as a multithreaded apartment.

use std::mem::size_of;
use std::time::{Duration, Instant};

use windows::core::{BOOL, w};
use windows::Win32::Devices::Display::{
    DISPLAY_BRIGHTNESS, DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR, GetPhysicalMonitorsFromHMONITOR,
    GetVCPFeatureAndVCPFeatureReply, IOCTL_VIDEO_QUERY_DISPLAY_BRIGHTNESS, IOCTL_VIDEO_SET_DISPLAY_BRIGHTNESS, PHYSICAL_MONITOR, SetMonitorBrightness,
    SetVCPFeature,
};
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR, MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint};
use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

use crate::step::step_level;

/// The luminance control of the DDC/CI command set.
const VCP_LUMINANCE: u8 = 0x10;
/// The shortest time between two DDC/CI writes (the standard asks hosts to wait 50 ms; some monitors need more).
const WRITE_GAP: Duration = Duration::from_millis(150);

/// A laptop's own panel: its backlight through the display driver. The level is a percent.
struct Lcd(HANDLE);

impl Lcd {
    fn open() -> Option<Lcd> {
        unsafe {
            CreateFileW(w!(r"\\.\LCD"), (GENERIC_READ | GENERIC_WRITE).0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None)
        }
        .ok()
        .map(Lcd)
    }

    /// The level the panel is at now: Windows keeps one for mains and one for the battery, and the reading is the one of now.
    fn read_level(&self) -> Option<u32> {
        let (mut levels, mut got) = (DISPLAY_BRIGHTNESS::default(), 0u32);
        unsafe {
            DeviceIoControl(
                self.0,
                IOCTL_VIDEO_QUERY_DISPLAY_BRIGHTNESS,
                None,
                0,
                Some(&mut levels as *mut _ as *mut _),
                size_of::<DISPLAY_BRIGHTNESS>() as u32,
                Some(&mut got),
                None,
            )
        }
        .ok()?;
        let mut power = SYSTEM_POWER_STATUS::default();
        let mains = unsafe { GetSystemPowerStatus(&mut power) }.is_ok() && power.ACLineStatus == 1;
        let level = if mains { levels.ucACBrightness } else { levels.ucDCBrightness };
        Some(u32::from(level.min(100)))
    }

    /// Sets the level for both ways of running (as Windows' own slider does).
    fn write_level(&self, percent: u8) -> bool {
        const BOTH: u8 = 3;
        let level = percent.min(100);
        let (levels, mut got) = (DISPLAY_BRIGHTNESS { ucDisplayPolicy: BOTH, ucACBrightness: level, ucDCBrightness: level }, 0u32);
        unsafe {
            DeviceIoControl(
                self.0,
                IOCTL_VIDEO_SET_DISPLAY_BRIGHTNESS,
                Some(&levels as *const _ as *const _),
                size_of::<DISPLAY_BRIGHTNESS>() as u32,
                None,
                0,
                Some(&mut got),
                None,
            )
        }
        .is_ok()
    }
}

impl Drop for Lcd {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// One monitor's brightness range and current value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Snap {
    min: u32,
    value: u32,
    max: u32,
}

impl Snap {
    fn fraction(&self) -> f32 {
        if self.max <= self.min {
            return 0.0;
        }
        (self.value.clamp(self.min, self.max) - self.min) as f32 / (self.max - self.min) as f32
    }
}

/// The monitor's own value for a level 0..1, rounded to a whole step and kept inside its range.
fn value_at(min: u32, max: u32, fraction: f32) -> u32 {
    if max <= min {
        return min;
    }
    let f = if fraction.is_nan() { 0.0 } else { fraction.clamp(0.0, 1.0) };
    min + (f * (max - min) as f32).round() as u32
}

/// A desktop monitor reached over DDC/CI.
struct Ddc {
    all: Vec<PHYSICAL_MONITOR>,
    /// The monitor that answered, and how (`true`: the luminance control itself).
    answered: Option<(usize, bool)>,
    last_write: Option<Instant>,
}

unsafe extern "system" fn collect_display(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
    // SAFETY: `list` is the vector `monitors_primary_first` passes for the time of the call
    unsafe {
        (*(list.0 as *mut Vec<isize>)).push(monitor.0 as isize);
    }
    BOOL(1)
}

/// Every display's HMONITOR, the primary one first.
fn monitors_primary_first() -> Vec<isize> {
    let mut all: Vec<isize> = Vec::new();
    let primary = unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(collect_display), LPARAM(&mut all as *mut Vec<isize> as isize));
        MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY).0 as isize
    };
    let mut ordered: Vec<isize> = all.iter().copied().filter(|m| *m == primary).take(1).collect();
    ordered.extend(all.into_iter().filter(|m| *m != primary));
    ordered
}

impl Ddc {
    /// Opens the displays one after another and keeps the first that answers a reading.
    fn open_first() -> Option<(Ddc, Snap)> {
        for raw in monitors_primary_first() {
            let hmon = HMONITOR(raw as *mut _);
            let Some(all) = physical_monitors(hmon) else { continue };
            let mut ddc = Ddc { all, answered: None, last_write: None };
            if let Some(snap) = ddc.read() {
                return Some((ddc, snap));
            }
        }
        None
    }

    /// The first monitor that answers: its luminance control, else Windows' high-level call.
    fn read(&mut self) -> Option<Snap> {
        for (i, m) in self.all.iter().enumerate() {
            let handle = m.hPhysicalMonitor;
            let (mut cur, mut max) = (0u32, 0u32);
            // (a nonzero return is success)
            if unsafe { GetVCPFeatureAndVCPFeatureReply(handle, VCP_LUMINANCE, None, &mut cur, Some(&mut max)) } != 0 && max > 0 {
                self.answered = Some((i, true));
                return Some(Snap { min: 0, value: cur.min(max), max });
            }
        }
        for (i, m) in self.all.iter().enumerate() {
            let handle = m.hPhysicalMonitor;
            let (mut min, mut cur, mut max) = (0u32, 0u32, 0u32);
            if unsafe { GetMonitorBrightness(handle, &mut min, &mut cur, &mut max) } != 0 && max > min {
                self.answered = Some((i, false));
                return Some(Snap { min, value: cur.clamp(min, max), max });
            }
        }
        None
    }

    fn write(&mut self, value: u32) {
        let Some((i, direct)) = self.answered else { return };
        let Some(m) = self.all.get(i) else { return };
        if let Some(wait) = self.last_write.and_then(|t| WRITE_GAP.checked_sub(t.elapsed())) {
            std::thread::sleep(wait);
        }
        let handle = m.hPhysicalMonitor;
        unsafe {
            if direct {
                let _ = SetVCPFeature(handle, VCP_LUMINANCE, value);
            } else {
                let _ = SetMonitorBrightness(handle, value);
            }
        }
        self.last_write = Some(Instant::now());
    }
}

fn physical_monitors(hmon: HMONITOR) -> Option<Vec<PHYSICAL_MONITOR>> {
    unsafe {
        let mut n = 0u32;
        if GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut n).is_err() || n == 0 {
            return None;
        }
        let mut all = vec![PHYSICAL_MONITOR::default(); n as usize];
        if GetPhysicalMonitorsFromHMONITOR(hmon, &mut all).is_err() {
            return None;
        }
        Some(all)
    }
}

impl Drop for Ddc {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyPhysicalMonitors(&self.all);
        }
    }
}

/// Which display answered a brightness step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The laptop's built-in panel (`\\.\LCD`): Windows announces the change to every listener, RustyFiles included.
    Lcd,
    /// A monitor reached over DDC/CI: nothing outside the add-on hears of it.
    Ddc,
}

/// The displays, opened lazily by the first step.
pub struct Brightness {
    lcd: Option<Lcd>,
    /// `\\.\LCD` could not even be opened (a desktop, no laptop panel): not tried again.
    lcd_missing: bool,
    ddc: Option<Ddc>,
    ddc_snap: Option<Snap>,
    ddc_tried: bool,
}

impl Brightness {
    pub fn new() -> Brightness {
        Brightness { lcd: None, lcd_missing: false, ddc: None, ddc_snap: None, ddc_tried: false }
    }

    /// One step of `step` (e.g. 0.01 for 1%; the launcher's "Level step") in the `delta` direction (+1 or -1) on the first
    /// display that answers. Returns the new level 0..1 and which display answered.
    pub fn step(&mut self, delta: i32, step: f32) -> Option<(f32, Source)> {
        if let Some(level) = self.step_lcd(delta, step) {
            return Some((level, Source::Lcd));
        }
        self.step_ddc(delta, step).map(|level| (level, Source::Ddc))
    }

    fn step_lcd(&mut self, delta: i32, step: f32) -> Option<f32> {
        if self.lcd.is_none() {
            if self.lcd_missing {
                return None;
            }
            match Lcd::open() {
                Some(lcd) => self.lcd = Some(lcd),
                None => {
                    self.lcd_missing = true;
                    return None;
                }
            }
        }
        let current = match self.lcd.as_ref().and_then(|l| l.read_level()) {
            Some(level) => level,
            None => {
                // (the handle went stale, e.g. after sleep: dropped, and the next step opens it again)
                self.lcd = None;
                return None;
            }
        };
        let after = step_level(current as f32 / 100.0, delta, step);
        let percent = (after * 100.0).round().clamp(0.0, 100.0) as u8;
        let written = self.lcd.as_ref().is_some_and(|l| l.write_level(percent));
        if written {
            Some(after)
        } else {
            self.lcd = None;
            None
        }
    }

    fn step_ddc(&mut self, delta: i32, step: f32) -> Option<f32> {
        if self.ddc.is_none() && !self.ddc_tried {
            self.ddc_tried = true;
            if let Some((ddc, snap)) = Ddc::open_first() {
                self.ddc = Some(ddc);
                self.ddc_snap = Some(snap);
                crate::note!("brightness: no laptop panel, using a DDC/CI monitor ({}..{})", snap.min, snap.max);
            }
        }
        let ddc = self.ddc.as_mut()?;
        let snap = self.ddc_snap?;
        let after = step_level(snap.fraction(), delta, step);
        let value = value_at(snap.min, snap.max, after);
        ddc.write(value);
        self.ddc_snap = Some(Snap { min: snap.min, value, max: snap.max });
        Some(after)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_monitors_range_maps_both_ways() {
        for (min, max) in [(0u32, 100u32), (10, 90), (0, 255), (5, 6)] {
            for value in min..=max {
                let snap = Snap { min, value, max };
                assert_eq!(value_at(min, max, snap.fraction()), value, "range {min}..={max}, value {value}");
            }
        }
        assert_eq!(value_at(0, 0, 0.5), 0, "an empty range stays at its minimum");
        assert_eq!(value_at(0, 100, 2.0), 100, "past the top is the top");
        assert_eq!(Snap { min: 0, value: 0, max: 0 }.fraction(), 0.0);
    }
}

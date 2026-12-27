//! The default output device's volume (Core Audio): read, step by 5%, lift the mute on an upward step.
//!
//! One call reads the default endpoint fresh, so a headset plugged in between two swipes is followed without any change
//! notification. Call from one thread, after COM has been initialised as a multithreaded apartment.

use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eMultimedia, eRender};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};

use crate::step::step_level;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VolumeState {
    pub level: f32,
    pub muted: bool,
}

pub struct Audio {
    enumerator: Option<IMMDeviceEnumerator>,
}

impl Audio {
    pub fn new() -> Audio {
        Audio { enumerator: None }
    }

    fn ensure(&mut self) -> Option<&IMMDeviceEnumerator> {
        if self.enumerator.is_none() {
            match unsafe { CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) } {
                Ok(en) => self.enumerator = Some(en),
                Err(e) => crate::note!("audio: no device enumerator: {e}"),
            }
        }
        self.enumerator.as_ref()
    }

    fn endpoint(&mut self) -> Option<IAudioEndpointVolume> {
        let en = self.ensure()?;
        let device = unsafe { en.GetDefaultAudioEndpoint(eRender, eMultimedia).or_else(|_| en.GetDefaultAudioEndpoint(eRender, eConsole)) }.ok()?;
        unsafe { device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) }.ok()
    }

    /// The default output's volume and mute now.
    pub fn current(&mut self) -> Option<VolumeState> {
        let ep = self.endpoint()?;
        unsafe {
            let level = ep.GetMasterVolumeLevelScalar().ok()?.clamp(0.0, 1.0);
            let muted = ep.GetMute().ok()?.as_bool();
            Some(VolumeState { level, muted })
        }
    }

    /// Mutes or unmutes the default output without changing its level (`--send "mute on|off"`; the tray and the gestures only
    /// ever lift the mute on an upward step). `None` when no output device answers.
    pub fn set_muted(&mut self, muted: bool) -> Option<VolumeState> {
        let ep = self.endpoint()?;
        unsafe {
            ep.SetMute(muted, std::ptr::null()).ok()?;
            let level = ep.GetMasterVolumeLevelScalar().ok()?.clamp(0.0, 1.0);
            let now_muted = ep.GetMute().ok()?.as_bool();
            Some(VolumeState { level, muted: now_muted })
        }
    }

    /// Toggles the default output's mute without changing its level. `None` when no output device answers.
    pub fn toggle_muted(&mut self) -> Option<VolumeState> {
        let ep = self.endpoint()?;
        unsafe {
            let level = ep.GetMasterVolumeLevelScalar().ok()?.clamp(0.0, 1.0);
            let muted = ep.GetMute().ok()?.as_bool();
            let after_muted = !muted;
            ep.SetMute(after_muted, std::ptr::null()).ok()?;
            Some(VolumeState { level, muted: after_muted })
        }
    }

    /// One step of `step` (e.g. 0.01 for 1%; the launcher's "Level step") in the `delta` direction (+1 or -1). An upward step
    /// lifts the mute once the level is above nothing when `unmute_on_up` is on, as the wheel over RustyFiles' volume symbol
    /// does. `None` when there is no output device that answers.
    pub fn step(&mut self, delta: i32, step: f32, unmute_on_up: bool) -> Option<VolumeState> {
        let ep = self.endpoint()?;
        unsafe {
            let level = ep.GetMasterVolumeLevelScalar().ok()?.clamp(0.0, 1.0);
            let muted = ep.GetMute().ok()?.as_bool();
            let after = step_level(level, delta, step);
            let unmute = unmute_on_up && muted && delta > 0 && after > 0.0;
            ep.SetMasterVolumeLevelScalar(after, std::ptr::null()).ok()?;
            if unmute {
                let _ = ep.SetMute(false, std::ptr::null());
            }
            Some(VolumeState { level: after, muted: muted && !unmute })
        }
    }
}

//! Media keys for the tap gestures: a two-finger tap toggles play/pause, a three-finger tap goes to the next track and two
//! three-finger taps close together go to the previous one.
//!
//! The keys are sent as injected keyboard input (`SendInput`) so they take the same path as a keyboard's media keys: Windows
//! hands them to whatever owns media keys on this PC — Explorer, or RustyFiles' shell host when it is the shell, which passes
//! them on to the playing program's media session — so the same tap pauses a video in a browser, a track in a player, or
//! anything else that is playing.

use std::mem::size_of;

use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK,
};

fn key(vk: VIRTUAL_KEY, release: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: if release { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, time: 0, dwExtraInfo: 0 },
        },
    }
}

/// Sends one media key (down and up in one call). True when Windows took both events.
fn send(vk: VIRTUAL_KEY) -> bool {
    let inputs = [key(vk, false), key(vk, true)];
    let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
    sent == 2
}

pub fn play_pause() -> bool {
    let ok = send(VK_MEDIA_PLAY_PAUSE);
    crate::note!("media: play/pause ({})", if ok { "sent" } else { "SendInput failed" });
    ok
}

pub fn next_track() -> bool {
    let ok = send(VK_MEDIA_NEXT_TRACK);
    crate::note!("media: next track ({})", if ok { "sent" } else { "SendInput failed" });
    ok
}

pub fn previous_track() -> bool {
    let ok = send(VK_MEDIA_PREV_TRACK);
    crate::note!("media: previous track ({})", if ok { "sent" } else { "SendInput failed" });
    ok
}

//! Media keys and key chords for the gesture actions: media keys (play/pause, next, previous, stop) and ordinary shortcuts
//! (copy, paste, next tab, back, ...) sent as injected keyboard input (`SendInput`) so they take the same path as a keyboard:
//! Windows hands media keys to whatever owns them on this PC — Explorer, or RustyFiles' shell host when it is the shell, which
//! passes them on to the playing program's media session — and ordinary chords go to the window in front.

use std::mem::size_of;

use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK, VK_MEDIA_STOP,
};

fn key(vk: VIRTUAL_KEY, release: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: if release { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, time: 0, dwExtraInfo: 0 },
        },
    }
}

/// Sends one key (down and up in one call). True when Windows took both events.
fn send(vk: VIRTUAL_KEY) -> bool {
    let inputs = [key(vk, false), key(vk, true)];
    let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
    sent == 2
}

/// Sends a chord: the keys held in order (modifiers first), then released in reverse. True when Windows took every event.
pub fn chord(vks: &[VIRTUAL_KEY], what: &str) -> bool {
    let mut inputs: Vec<INPUT> = Vec::with_capacity(vks.len() * 2);
    for vk in vks {
        inputs.push(key(*vk, false));
    }
    for vk in vks.iter().rev() {
        inputs.push(key(*vk, true));
    }
    let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
    let ok = sent as usize == inputs.len();
    crate::note!("action: {what} ({})", if ok { "sent" } else { "SendInput failed" });
    ok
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

pub fn stop_media() -> bool {
    let ok = send(VK_MEDIA_STOP);
    crate::note!("media: stop ({})", if ok { "sent" } else { "SendInput failed" });
    ok
}

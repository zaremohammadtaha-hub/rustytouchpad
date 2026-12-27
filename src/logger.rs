//! A tiny append-only log in `%LOCALAPPDATA%\rustytouchpad\rustytouchpad.log` (kept under 512 KB).
//!
//! A tray helper has nowhere to print to, and a log file is the only way to see what a gesture did when nobody is looking at
//! the screen. The add-on folder itself is replaced on every update, so the log lives with the add-on's data instead.

use std::io::Write;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::time::Instant;

static START: OnceLock<Instant> = OnceLock::new();
static FILE: Mutex<Option<std::fs::File>> = Mutex::new(None);

/// Where the add-on keeps its own files: logs and the uninstall-stamped "off" state.
pub fn data_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|d| std::path::PathBuf::from(d).join("rustytouchpad"))
}

pub fn init() {
    START.get_or_init(Instant::now);
    let Some(dir) = data_dir() else { return };
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("rustytouchpad.log");
    if let Ok(meta) = std::fs::metadata(&path) {
        // (a log that grew too long starts over: it only ever describes the last few runs)
        if meta.len() > 512 * 1024 {
            let _ = std::fs::remove_file(&path);
        }
    }
    if let Ok(file) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        if let Ok(mut slot) = FILE.lock() {
            *slot = Some(file);
        }
    }
}

pub fn close() {
    if let Ok(mut slot) = FILE.lock() {
        *slot = None;
    }
}

pub fn line(message: impl AsRef<str>) {
    let ms = START.get_or_init(Instant::now).elapsed().as_millis();
    let text = format!("[+{ms:>7}ms] {}\n", message.as_ref());
    if let Ok(mut slot) = FILE.lock() {
        if let Some(file) = slot.as_mut() {
            let _ = file.write_all(text.as_bytes());
        }
    }
}

#[macro_export]
macro_rules! note {
    ($($arg:tt)*) => {
        $crate::logger::line(format!($($arg)*))
    };
}

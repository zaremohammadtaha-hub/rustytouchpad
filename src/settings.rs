//! The add-on's own settings, in `%APPDATA%\rustytouchpad\settings.json` (outside the add-on folder, which every update replaces).
//! Only one switch so far: whether the touchpad gestures are followed.

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub enabled: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { enabled: true }
    }
}

pub fn dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("rustytouchpad"))
}

pub fn path() -> Option<PathBuf> {
    dir().map(|d| d.join("settings.json"))
}

fn parse(text: &str) -> Settings {
    match serde_json::from_str::<serde_json::Value>(text) {
        Ok(v) => Settings { enabled: v.get("enabled").and_then(|b| b.as_bool()).unwrap_or(true) },
        Err(_) => Settings::default(),
    }
}

pub fn load() -> Settings {
    path().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| parse(&t)).unwrap_or_default()
}

pub fn save(s: Settings) {
    let Some(p) = path() else { return };
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let text = format!("{{\"enabled\":{}}}\n", s.enabled);
    let tmp = p.with_extension("json.tmp");
    if std::fs::write(&tmp, text).is_ok() && std::fs::rename(&tmp, &p).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

fn slot() -> &'static Mutex<Settings> {
    static CURRENT: OnceLock<Mutex<Settings>> = OnceLock::new();
    CURRENT.get_or_init(|| Mutex::new(load()))
}

pub fn current() -> Settings {
    *slot().lock().unwrap_or_else(|poison| poison.into_inner())
}

pub fn set_enabled(enabled: bool) {
    let snapshot = {
        let mut guard = slot().lock().unwrap_or_else(|poison| poison.into_inner());
        guard.enabled = enabled;
        *guard
    };
    save(snapshot);
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn the_switch_defaults_on_and_reads_what_was_saved() {
        assert!(parse("{}").enabled);
        assert!(parse("not json").enabled);
        assert!(!parse(r#"{"enabled":false}"#).enabled);
        assert!(parse(r#"{"enabled":true}"#).enabled);
    }
}

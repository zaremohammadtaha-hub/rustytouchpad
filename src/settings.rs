//! The add-on's own settings, in `%APPDATA%\rustytouchpad\settings.json` (outside the add-on folder, which every update replaces).
//!
//! What the launcher edits lives here: which action every gesture runs, the tuning of the recognisers (distances, times, step
//! size, inverted axes, unmute), and the HUD's theme, material, position and whether it is shown. The file is a readable JSON
//! document; a file from an older version (only `enabled`, without the newest slots, or with keys a later version dropped, such
//! as `hud.one_capsule` from 0.3.0) loads with defaults for everything new and drops what is no longer used.

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use crate::look::HudSettings;

/// One gesture slot a user can give an action to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GestureSlot {
    Tap2,
    Tap2Double,
    TwoUp,
    TwoDown,
    TwoLeft,
    TwoRight,
    Tap3,
    Tap3Double,
    ThreeUp,
    ThreeDown,
    ThreeLeft,
    ThreeRight,
    Tap4,
    Tap4Double,
    FourUp,
    FourDown,
    FourLeft,
    FourRight,
}

impl GestureSlot {
    pub const ALL: [GestureSlot; 18] = [
        GestureSlot::Tap2,
        GestureSlot::Tap2Double,
        GestureSlot::TwoUp,
        GestureSlot::TwoDown,
        GestureSlot::TwoLeft,
        GestureSlot::TwoRight,
        GestureSlot::Tap3,
        GestureSlot::Tap3Double,
        GestureSlot::ThreeUp,
        GestureSlot::ThreeDown,
        GestureSlot::ThreeLeft,
        GestureSlot::ThreeRight,
        GestureSlot::Tap4,
        GestureSlot::Tap4Double,
        GestureSlot::FourUp,
        GestureSlot::FourDown,
        GestureSlot::FourLeft,
        GestureSlot::FourRight,
    ];

    /// Every slot of one finger count, in the order the launcher lists them: tap, double tap, then the four swipe directions.
    pub fn for_fingers(fingers: u8) -> &'static [GestureSlot] {
        match fingers {
            2 => &GestureSlot::ALL[0..6],
            3 => &GestureSlot::ALL[6..12],
            4 => &GestureSlot::ALL[12..18],
            _ => &[],
        }
    }

    pub fn index(self) -> usize {
        GestureSlot::ALL.iter().position(|s| *s == self).unwrap_or(0)
    }

    /// The field name in `settings.json`.
    pub fn key(self) -> &'static str {
        match self {
            GestureSlot::Tap2 => "tap2",
            GestureSlot::Tap2Double => "tap2_double",
            GestureSlot::TwoUp => "two_up",
            GestureSlot::TwoDown => "two_down",
            GestureSlot::TwoLeft => "two_left",
            GestureSlot::TwoRight => "two_right",
            GestureSlot::Tap3 => "tap3",
            GestureSlot::Tap3Double => "tap3_double",
            GestureSlot::ThreeUp => "three_up",
            GestureSlot::ThreeDown => "three_down",
            GestureSlot::ThreeLeft => "three_left",
            GestureSlot::ThreeRight => "three_right",
            GestureSlot::Tap4 => "tap4",
            GestureSlot::Tap4Double => "tap4_double",
            GestureSlot::FourUp => "four_up",
            GestureSlot::FourDown => "four_down",
            GestureSlot::FourLeft => "four_left",
            GestureSlot::FourRight => "four_right",
        }
    }

    pub fn from_key(key: &str) -> Option<GestureSlot> {
        GestureSlot::ALL.into_iter().find(|s| s.key() == key)
    }

    pub fn fingers(self) -> u8 {
        match self {
            GestureSlot::Tap2 | GestureSlot::Tap2Double | GestureSlot::TwoUp | GestureSlot::TwoDown | GestureSlot::TwoLeft | GestureSlot::TwoRight => 2,
            GestureSlot::Tap3 | GestureSlot::Tap3Double | GestureSlot::ThreeUp | GestureSlot::ThreeDown | GestureSlot::ThreeLeft | GestureSlot::ThreeRight => 3,
            GestureSlot::Tap4 | GestureSlot::Tap4Double | GestureSlot::FourUp | GestureSlot::FourDown | GestureSlot::FourLeft | GestureSlot::FourRight => 4,
        }
    }

    /// The gesture's name in the launcher, e.g. "Swipe up", "Tap", "Double tap".
    pub fn gesture_label(self) -> &'static str {
        match self {
            GestureSlot::Tap2 | GestureSlot::Tap3 | GestureSlot::Tap4 => "Tap",
            GestureSlot::Tap2Double | GestureSlot::Tap3Double | GestureSlot::Tap4Double => "Double tap",
            GestureSlot::TwoUp | GestureSlot::ThreeUp | GestureSlot::FourUp => "Swipe up",
            GestureSlot::TwoDown | GestureSlot::ThreeDown | GestureSlot::FourDown => "Swipe down",
            GestureSlot::TwoLeft | GestureSlot::ThreeLeft | GestureSlot::FourLeft => "Swipe left",
            GestureSlot::TwoRight | GestureSlot::ThreeRight | GestureSlot::FourRight => "Swipe right",
        }
    }
}

/// The action of every gesture slot (an action id from `actions::ACTIONS`, or "none").
#[derive(Clone, Debug, PartialEq)]
pub struct Gestures {
    actions: [String; 18],
}

impl Default for Gestures {
    fn default() -> Self {
        let mut g = Gestures { actions: std::array::from_fn(|_| "none".to_string()) };
        // (the original gestures: the new two-finger swipes, two-finger double tap and four-finger double tap stay "none")
        g.set(GestureSlot::Tap2, "play_pause");
        g.set(GestureSlot::Tap3, "next_track");
        g.set(GestureSlot::Tap3Double, "prev_track");
        g.set(GestureSlot::Tap4, "none");
        g.set(GestureSlot::ThreeUp, "last_window");
        g.set(GestureSlot::ThreeDown, "show_desktop");
        g.set(GestureSlot::ThreeLeft, "none");
        g.set(GestureSlot::ThreeRight, "none");
        g.set(GestureSlot::FourUp, "volume_up");
        g.set(GestureSlot::FourDown, "volume_down");
        g.set(GestureSlot::FourLeft, "brightness_down");
        g.set(GestureSlot::FourRight, "brightness_up");
        g
    }
}

impl Gestures {
    pub fn get(&self, slot: GestureSlot) -> &str {
        self.actions.get(slot.index()).map(String::as_str).unwrap_or("none")
    }

    pub fn set(&mut self, slot: GestureSlot, action: &str) {
        if let Some(entry) = self.actions.get_mut(slot.index()) {
            *entry = if action.trim().is_empty() { "none".to_string() } else { action.trim().to_string() };
        }
    }
}

/// How the recognisers and the level steps feel.
#[derive(Clone, Debug, PartialEq)]
pub struct Tuning {
    /// Finger travel (mm) before a two- or four-finger swipe fires its first step.
    pub swipe_start_mm: f32,
    /// Finger travel (mm) between the steps that follow (volume, brightness, or any repeated step action).
    pub step_mm: f32,
    /// Finger travel (mm) before a three-finger swipe fires.
    pub three_finger_mm: f32,
    /// How much one level step turns the volume or the brightness, in percent.
    pub step_percent: i32,
    /// Longest touch, in ms, that still counts as a tap.
    pub tap_ms: u32,
    /// How close two taps of the same finger count must follow each other for the double-tap action, in ms.
    pub double_tap_ms: u32,
    /// Swaps the up and down swipe actions for swipes that go to one.
    pub invert_vertical: bool,
    /// Swaps the left and right swipe actions for swipes that go to one.
    pub invert_horizontal: bool,
    /// An upward volume step lifts the mute (on by default).
    pub unmute_on_volume_up: bool,
}

impl Default for Tuning {
    fn default() -> Self {
        Tuning {
            swipe_start_mm: 5.0,
            step_mm: 1.5,
            three_finger_mm: 12.0,
            step_percent: 1,
            tap_ms: 320,
            double_tap_ms: 360,
            invert_vertical: false,
            invert_horizontal: false,
            unmute_on_volume_up: true,
        }
    }
}

impl Tuning {
    pub fn clamped(mut self) -> Tuning {
        self.swipe_start_mm = self.swipe_start_mm.clamp(2.0, 20.0);
        self.step_mm = self.step_mm.clamp(0.5, 8.0);
        self.three_finger_mm = self.three_finger_mm.clamp(5.0, 30.0);
        self.step_percent = self.step_percent.clamp(1, 10);
        self.tap_ms = self.tap_ms.clamp(100, 600);
        self.double_tap_ms = self.double_tap_ms.clamp(150, 900);
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub enabled: bool,
    pub gestures: Gestures,
    pub tuning: Tuning,
    pub hud: HudSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { enabled: true, gestures: Gestures::default(), tuning: Tuning::default(), hud: HudSettings::default() }
    }
}

pub fn dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("rustytouchpad"))
}

pub fn path() -> Option<PathBuf> {
    dir().map(|d| d.join("settings.json"))
}

fn as_bool(v: Option<&serde_json::Value>, default: bool) -> bool {
    v.and_then(|b| b.as_bool()).unwrap_or(default)
}

fn as_f32(v: Option<&serde_json::Value>, default: f32) -> f32 {
    v.and_then(|n| n.as_f64()).map(|n| n as f32).filter(|n| n.is_finite()).unwrap_or(default)
}

fn as_u32(v: Option<&serde_json::Value>, default: u32) -> u32 {
    v.and_then(|n| n.as_f64()).filter(|n| n.is_finite() && *n >= 0.0).map(|n| n.round() as u32).unwrap_or(default)
}

fn as_str(v: Option<&serde_json::Value>, default: &str) -> String {
    v.and_then(|s| s.as_str()).map(str::trim).filter(|s| !s.is_empty()).unwrap_or(default).to_string()
}

/// Parses the settings file. Anything missing or of the wrong type keeps its default; a document that is not a JSON object
/// gives the defaults.
pub fn parse(text: &str) -> Settings {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else { return Settings::default() };
    if !v.is_object() {
        return Settings::default();
    }
    let mut s = Settings::default();
    s.enabled = as_bool(v.get("enabled"), s.enabled);
    if let Some(g) = v.get("gestures").and_then(|g| g.as_object()) {
        for slot in GestureSlot::ALL {
            if let Some(action) = g.get(slot.key()).and_then(|a| a.as_str()) {
                s.gestures.set(slot, action);
            }
        }
    }
    if let Some(t) = v.get("tuning") {
        let d = Tuning::default();
        s.tuning = Tuning {
            swipe_start_mm: as_f32(t.get("swipe_start_mm"), d.swipe_start_mm),
            step_mm: as_f32(t.get("step_mm"), d.step_mm),
            three_finger_mm: as_f32(t.get("three_finger_mm"), d.three_finger_mm),
            step_percent: as_u32(t.get("step_percent"), d.step_percent as u32).min(100) as i32,
            tap_ms: as_u32(t.get("tap_ms"), d.tap_ms),
            double_tap_ms: as_u32(t.get("double_tap_ms"), d.double_tap_ms),
            invert_vertical: as_bool(t.get("invert_vertical"), d.invert_vertical),
            invert_horizontal: as_bool(t.get("invert_horizontal"), d.invert_horizontal),
            unmute_on_volume_up: as_bool(t.get("unmute_on_volume_up"), d.unmute_on_volume_up),
        }
        .clamped();
    }
    if let Some(h) = v.get("hud") {
        let d = HudSettings::default();
        let theme = as_str(h.get("theme"), &d.theme);
        let material = as_str(h.get("material"), &d.material);
        let position = as_str(h.get("position"), &d.position);
        s.hud = HudSettings {
            theme: if crate::look::HUD_THEMES.iter().any(|t| t.0 == theme) { theme } else { d.theme },
            material: if crate::look::HUD_MATERIALS.iter().any(|m| m.0 == material) { material } else { d.material },
            position: if crate::look::HUD_POSITIONS.iter().any(|p| p.0 == position) { position } else { d.position },
            show: as_bool(h.get("show"), d.show),
        };
    }
    s
}

pub fn to_json(s: &Settings) -> String {
    let mut gestures = serde_json::Map::new();
    for slot in GestureSlot::ALL {
        gestures.insert(slot.key().to_string(), serde_json::Value::String(s.gestures.get(slot).to_string()));
    }
    let v = serde_json::json!({
        "version": 4,
        "enabled": s.enabled,
        "gestures": gestures,
        "tuning": {
            "swipe_start_mm": s.tuning.swipe_start_mm,
            "step_mm": s.tuning.step_mm,
            "three_finger_mm": s.tuning.three_finger_mm,
            "step_percent": s.tuning.step_percent,
            "tap_ms": s.tuning.tap_ms,
            "double_tap_ms": s.tuning.double_tap_ms,
            "invert_vertical": s.tuning.invert_vertical,
            "invert_horizontal": s.tuning.invert_horizontal,
            "unmute_on_volume_up": s.tuning.unmute_on_volume_up,
        },
        "hud": {
            "theme": s.hud.theme,
            "material": s.hud.material,
            "position": s.hud.position,
            "show": s.hud.show,
        },
    });
    format!("{}\n", serde_json::to_string_pretty(&v).unwrap_or_else(|_| "{}".to_string()))
}

pub fn load() -> Settings {
    path().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| parse(&t)).unwrap_or_default()
}

pub fn save(s: Settings) {
    let Some(p) = path() else { return };
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let text = to_json(&s);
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
    slot().lock().unwrap_or_else(|poison| poison.into_inner()).clone()
}

/// Changes the settings, saves the file and gives the new settings back.
pub fn update(change: impl FnOnce(&mut Settings)) -> Settings {
    let snapshot = {
        let mut guard = slot().lock().unwrap_or_else(|poison| poison.into_inner());
        change(&mut guard);
        guard.tuning = guard.tuning.clone().clamped();
        guard.clone()
    };
    save(snapshot.clone());
    snapshot
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_are_the_gestures_the_add_on_started_with() {
        let s = Settings::default();
        assert!(s.enabled);
        assert_eq!(s.gestures.get(GestureSlot::Tap2), "play_pause");
        assert_eq!(s.gestures.get(GestureSlot::Tap3), "next_track");
        assert_eq!(s.gestures.get(GestureSlot::Tap3Double), "prev_track");
        assert_eq!(s.gestures.get(GestureSlot::Tap4), "none");
        assert_eq!(s.gestures.get(GestureSlot::ThreeDown), "show_desktop");
        assert_eq!(s.gestures.get(GestureSlot::ThreeUp), "last_window");
        assert_eq!(s.gestures.get(GestureSlot::FourUp), "volume_up");
        assert_eq!(s.gestures.get(GestureSlot::FourDown), "volume_down");
        assert_eq!(s.gestures.get(GestureSlot::FourLeft), "brightness_down");
        assert_eq!(s.gestures.get(GestureSlot::FourRight), "brightness_up");
        // (the new slots stay out of the way until someone gives them an action)
        for slot in [
            GestureSlot::Tap2Double,
            GestureSlot::TwoUp,
            GestureSlot::TwoDown,
            GestureSlot::TwoLeft,
            GestureSlot::TwoRight,
            GestureSlot::Tap4Double,
        ] {
            assert_eq!(s.gestures.get(slot), "none", "{slot:?} is none by default");
        }
        assert_eq!(s.tuning.swipe_start_mm, 5.0);
        assert_eq!(s.tuning.step_mm, 1.5);
        assert_eq!(s.tuning.step_percent, 1);
        assert_eq!(s.tuning.tap_ms, 320);
        assert_eq!(s.tuning.double_tap_ms, 360);
        assert!(s.tuning.unmute_on_volume_up);
        assert_eq!(s.hud, HudSettings::default());
        assert_eq!(GestureSlot::ALL.len(), 18);
        assert!(GestureSlot::ALL.iter().enumerate().all(|(i, s)| s.index() == i));
        assert!(GestureSlot::ALL.iter().all(|s| GestureSlot::from_key(s.key()) == Some(*s)));
        assert_eq!(GestureSlot::for_fingers(2).len(), 6);
        assert_eq!(GestureSlot::for_fingers(3).len(), 6);
        assert_eq!(GestureSlot::for_fingers(4).len(), 6);
        assert!(GestureSlot::for_fingers(2).iter().all(|s| s.fingers() == 2));
        assert!(GestureSlot::for_fingers(3).iter().all(|s| s.fingers() == 3));
        assert!(GestureSlot::for_fingers(4).iter().all(|s| s.fingers() == 4));
        let mut listed: Vec<GestureSlot> = [2u8, 3, 4].into_iter().flat_map(|f| GestureSlot::for_fingers(f).iter().copied()).collect();
        listed.sort_by_key(|s| s.index());
        let mut all = GestureSlot::ALL.to_vec();
        all.sort_by_key(|s| s.index());
        assert_eq!(listed, all, "every slot is listed under exactly one finger count");
    }

    #[test]
    fn an_old_settings_file_only_had_enabled_and_loads_the_rest_as_defaults() {
        let s = parse(r#"{"enabled":false}"#);
        assert!(!s.enabled);
        assert_eq!(s.gestures, Gestures::default());
        assert_eq!(s.tuning, Tuning::default());
        assert_eq!(s.hud, HudSettings::default());
        assert!(parse("not json").enabled);
        assert!(parse("[]").enabled);
    }

    #[test]
    fn a_version_2_file_from_before_the_new_slots_keeps_the_new_ones_at_none() {
        let s = parse(r#"{"version":2,"gestures":{"tap2":"next_track","four_up":"none"},"hud":{"theme":"dark","show":true}}"#);
        assert_eq!(s.gestures.get(GestureSlot::Tap2), "next_track");
        assert_eq!(s.gestures.get(GestureSlot::FourUp), "none");
        assert_eq!(s.gestures.get(GestureSlot::Tap2Double), "none");
        assert_eq!(s.gestures.get(GestureSlot::TwoUp), "none");
        assert_eq!(s.gestures.get(GestureSlot::Tap4Double), "none");
        assert_eq!(s.gestures.get(GestureSlot::FourRight), "brightness_up", "the untouched old slots keep their defaults");
        assert_eq!(s.hud.theme, "dark");
    }

    #[test]
    fn a_version_3_file_with_the_dropped_one_capsule_switch_loads_and_saves_without_it() {
        // (0.3.0 left built-in panel brightness to RustyFiles' own capsule when `hud.one_capsule` was on; from 0.4.0 the add-on
        // always shows its own capsule and hides RustyFiles' for the moment, so the switch is gone, whatever the old file says.)
        for one_capsule in ["true", "false"] {
            let text = format!(r#"{{"version":3,"enabled":false,"hud":{{"theme":"light","material":"solid","position":"top","show":false,"one_capsule":{one_capsule}}}}}"#);
            let s = parse(&text);
            assert!(!s.enabled);
            assert_eq!(s.hud, HudSettings { theme: "light".into(), material: "solid".into(), position: "top".into(), show: false });
            let saved = to_json(&s);
            assert!(!saved.contains("one_capsule"), "the dropped switch is not written back: {saved}");
            assert!(saved.contains("\"version\": 4"));
            assert_eq!(parse(&saved), s);
        }
    }

    #[test]
    fn every_setting_round_trips_through_the_file() {
        let mut s = Settings::default();
        s.enabled = false;
        s.gestures.set(GestureSlot::Tap4, "show_desktop");
        s.gestures.set(GestureSlot::ThreeLeft, "previous_tab");
        s.gestures.set(GestureSlot::FourRight, "next_track");
        s.gestures.set(GestureSlot::Tap2Double, "volume_mute");
        s.gestures.set(GestureSlot::TwoUp, "volume_up");
        s.gestures.set(GestureSlot::TwoDown, "volume_down");
        s.gestures.set(GestureSlot::TwoLeft, "brightness_down");
        s.gestures.set(GestureSlot::TwoRight, "brightness_up");
        s.gestures.set(GestureSlot::Tap4Double, "show_desktop");
        s.tuning.swipe_start_mm = 7.5;
        s.tuning.step_mm = 2.0;
        s.tuning.three_finger_mm = 15.0;
        s.tuning.step_percent = 2;
        s.tuning.tap_ms = 280;
        s.tuning.double_tap_ms = 420;
        s.tuning.invert_vertical = true;
        s.tuning.invert_horizontal = true;
        s.tuning.unmute_on_volume_up = false;
        s.hud = HudSettings { theme: "dark".into(), material: "hyperglass".into(), position: "top_right".into(), show: false };
        let back = parse(&to_json(&s));
        assert_eq!(back, s);
    }

    #[test]
    fn out_of_range_values_are_clamped_and_unknown_choices_fall_back() {
        let s = parse(
            r#"{"gestures":{"tap4":"show_desktop"},"tuning":{"swipe_start_mm":99,"step_mm":0,"step_percent":50,"tap_ms":5,"double_tap_ms":99999},
               "hud":{"theme":"nonsense","material":"nonsense","position":"nonsense","show":false}}"#,
        );
        assert_eq!(s.gestures.get(GestureSlot::Tap4), "show_desktop");
        assert_eq!(s.gestures.get(GestureSlot::FourUp), "volume_up", "fields left out keep their defaults");
        assert_eq!(s.tuning.swipe_start_mm, 20.0);
        assert_eq!(s.tuning.step_mm, 0.5);
        assert_eq!(s.tuning.step_percent, 10);
        assert_eq!(s.tuning.tap_ms, 100);
        assert_eq!(s.tuning.double_tap_ms, 900);
        assert_eq!(s.hud.theme, "auto");
        assert_eq!(s.hud.material, "auto");
        assert_eq!(s.hud.position, "bottom");
        assert!(!s.hud.show);
    }
}

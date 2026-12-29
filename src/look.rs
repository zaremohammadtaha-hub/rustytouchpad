//! RustyFiles' look (`look.json`) as the HUD and the tray icon draw it (docs/addons.md, the list's "look" rule): the theme and
//! its palette (card, text, border, accent, accent text), the material, the interface font, the text size and the language.
//! Read at start and watched while running.
//!
//! The launcher lets the user pick a theme, a material and the HUD's position of its own (the add-on's own settings override
//! the look, which docs/addons.md allows): `auto` follows `look.json`; `windows`, `light`, `dark` and `black` use the system or a
//! fixed dark/light base with RustyFiles' accent colour; the material can be overridden with `HyperGlass`, `Glass`, `Solid`,
//! `Mica` or `Acrylic`.
//!
//! When there is no `look.json` the add-on draws in the system's own theme instead: dark or light from Windows, with Windows'
//! accent colour, as docs/addons.md says.

use std::path::PathBuf;
use std::time::Duration;

use windows::core::PCWSTR;

/// A colour in 0..1 channels, RGBA.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Col {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Col {
    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Col {
        Col { r, g, b, a }
    }

    pub const fn rgb8(r: u8, g: u8, b: u8) -> Col {
        Col { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a: 1.0 }
    }

    pub const WHITE: Col = Col::rgba(1.0, 1.0, 1.0, 1.0);
    pub const BLACK: Col = Col::rgba(0.0, 0.0, 0.0, 1.0);

    /// `#RRGGBB` or `#RRGGBBAA` (the `#` optional). `None` for anything else.
    pub fn hex(text: &str) -> Option<Col> {
        let h = text.trim().strip_prefix('#').unwrap_or(text.trim());
        if h.len() != 6 && h.len() != 8 {
            return None;
        }
        let byte = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok().map(|v| v as f32 / 255.0);
        let (r, g, b) = (byte(0)?, byte(2)?, byte(4)?);
        let a = if h.len() == 8 { byte(6)? } else { 1.0 };
        Some(Col { r, g, b, a })
    }

    /// GDI+'s ARGB word (`0xAARRGGBB`).
    pub fn argb(&self) -> u32 {
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
        (byte(self.a) << 24) | (byte(self.r) << 16) | (byte(self.g) << 8) | byte(self.b)
    }

    pub fn a(&self, alpha: f32) -> Col {
        Col { a: alpha.clamp(0.0, 1.0), ..*self }
    }

    pub fn scale_a(&self, k: f32) -> Col {
        Col { a: (self.a * k).clamp(0.0, 1.0), ..*self }
    }

    /// Linear mix of the channels (alpha included).
    pub fn mix(&self, other: Col, t: f32) -> Col {
        let t = if t.is_nan() { 0.0 } else { t.clamp(0.0, 1.0) };
        Col {
            r: self.r + (other.r - self.r) * t,
            g: self.g + (other.g - self.g) * t,
            b: self.b + (other.b - self.b) * t,
            a: self.a + (other.a - self.a) * t,
        }
    }

    /// Toward white, keeping the alpha.
    pub fn lighten(&self, t: f32) -> Col {
        let t = t.clamp(0.0, 1.0);
        Col { r: self.r + (1.0 - self.r) * t, g: self.g + (1.0 - self.g) * t, b: self.b + (1.0 - self.b) * t, a: self.a }
    }

    /// Toward black, keeping the alpha.
    pub fn darken(&self, t: f32) -> Col {
        let t = t.clamp(0.0, 1.0);
        Col { r: self.r * (1.0 - t), g: self.g * (1.0 - t), b: self.b * (1.0 - t), a: self.a }
    }

    pub fn luminance(&self) -> f32 {
        0.2126 * self.r + 0.7152 * self.g + 0.0722 * self.b
    }
}

/// The HUD's material. There is no real backdrop behind a click-through layered capsule, so the glass materials are drawn as
/// translucent, tinted surfaces with a stronger sheen and edge (they let the desktop show through, blurred only in spirit).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Material {
    Solid,
    Mica,
    Acrylic,
    Glass,
    HyperGlass,
}

impl Material {
    pub fn from_id(id: &str) -> Option<Material> {
        match id.trim().to_ascii_lowercase().as_str() {
            "solid" => Some(Material::Solid),
            "mica" | "mica_alt" => Some(Material::Mica),
            "acrylic" => Some(Material::Acrylic),
            "glass" => Some(Material::Glass),
            "hyperglass" => Some(Material::HyperGlass),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Material::Solid => "Solid",
            Material::Mica => "Mica",
            Material::Acrylic => "Acrylic",
            Material::Glass => "Glass",
            Material::HyperGlass => "HyperGlass",
        }
    }
}

/// The launcher's choices for the HUD (saved in the add-on's settings; `auto` follows `look.json`).
#[derive(Clone, Debug, PartialEq)]
pub struct HudSettings {
    /// `auto` | `windows` | `light` | `dark` | `black`
    pub theme: String,
    /// `auto` | `hyperglass` | `glass` | `solid` | `mica` | `acrylic`
    pub material: String,
    /// `bottom` | `top` | `top_right` | `top_left`
    pub position: String,
    pub show: bool,
}

impl Default for HudSettings {
    fn default() -> Self {
        HudSettings { theme: "auto".into(), material: "auto".into(), position: "bottom".into(), show: true }
    }
}

/// The launcher's theme choices: (id, label, description).
pub const HUD_THEMES: [(&str, &str, &str); 5] = [
    ("auto", "RustyFiles", "Follows RustyFiles' theme, colours and accent from look.json, live."),
    ("windows", "Windows", "Follows Windows' own dark or light theme and accent colour."),
    ("light", "Light", "A light capsule with RustyFiles' accent colour."),
    ("dark", "Dark", "A dark capsule with RustyFiles' accent colour."),
    ("black", "Black", "A nearly black capsule with RustyFiles' accent colour."),
];

/// The launcher's material choices: (id, label).
pub const HUD_MATERIALS: [(&str, &str); 6] = [("auto", "Auto (look)"), ("hyperglass", "HyperGlass"), ("glass", "Glass"), ("solid", "Solid"), ("mica", "Mica"), ("acrylic", "Acrylic")];

/// The launcher's position choices: (id, label).
pub const HUD_POSITIONS: [(&str, &str); 4] = [("bottom", "Bottom centre"), ("top", "Top centre"), ("top_right", "Top right"), ("top_left", "Top left")];

/// What the add-on takes from `look.json`.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub theme: String,
    pub language: String,
    pub accent: Col,
    pub accent_text: Col,
    pub text: Col,
    pub border: Col,
    pub card: Col,
    pub font: String,
    pub text_percent: f32,
    pub material: String,
}

/// The colours a look file leaves out: warm-neutral defaults for dark, Windows-like ones for light.
fn theme_defaults(theme: &str) -> (Col, Col, Col, Col) {
    // (card, text, border, accent)
    if theme == "light" {
        (
            Col::hex("#FFFFFF").unwrap(),
            Col::hex("#1A1A1A").unwrap(),
            Col::hex("#00000014").unwrap(),
            Col::hex("#0067C0").unwrap(),
        )
    } else {
        (
            Col::hex("#2C2C2C").unwrap(),
            Col::hex("#FFFFFFF0").unwrap(),
            Col::hex("#FFFFFF14").unwrap(),
            Col::hex("#29F7FF").unwrap(),
        )
    }
}

/// BGR (Windows' `0xAABBGGRR` DWORDs, as `DWM\AccentColor` is kept) to `0xRRGGBB`. Pure.
fn bgr_to_rgb(value: u32) -> u32 {
    ((value & 0xFF) << 16) | (value & 0xFF00) | ((value >> 16) & 0xFF)
}

fn reg_dword(subkey: &str, name: &str) -> Option<u32> {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_DWORD, RRF_RT_REG_DWORD, RegGetValueW};
    let sub: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
    let value: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let mut data = 0u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    let mut kind = REG_DWORD;
    let ok = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), PCWSTR(value.as_ptr()), RRF_RT_REG_DWORD, Some(&mut kind), Some(&mut data as *mut u32 as *mut _), Some(&mut size))
    };
    ok.is_ok().then_some(data)
}

impl Look {
    /// The look to draw with when there is no `look.json`: the system's theme (Windows dark or light) and its accent colour,
    /// with the language rustyfiles passed.
    pub fn from_system(cli_lang: &str) -> Look {
        let dark = reg_dword(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "AppsUseLightTheme").map_or(true, |light| light == 0);
        let theme = if dark { "dark" } else { "light" };
        let (card, text, border, def_accent) = theme_defaults(theme);
        let accent = reg_dword(r"Software\Microsoft\Windows\DWM", "AccentColor")
            .map(bgr_to_rgb)
            .filter(|rgb| *rgb != 0)
            .map(|rgb| Col::rgb8(((rgb >> 16) & 0xFF) as u8, ((rgb >> 8) & 0xFF) as u8, (rgb & 0xFF) as u8))
            .unwrap_or(def_accent);
        let accent = if dark { accent.mix(Col::WHITE, 0.22) } else { accent };
        let accent_text = if accent.luminance() > 0.6 { Col::rgb8(0x0A, 0x0A, 0x0A).a(0.95) } else { Col::WHITE };
        let lang = if cli_lang.trim().is_empty() || cli_lang.trim().eq_ignore_ascii_case("system") { "en" } else { cli_lang.trim() };
        Look {
            theme: theme.to_string(),
            language: lang.to_ascii_lowercase(),
            accent,
            accent_text,
            text,
            border,
            card,
            font: "Segoe UI Variable Text".to_string(),
            text_percent: 100.0,
            material: "mica".to_string(),
        }
    }

    /// Reads the layout docs/addons.md describes. `None` when the text is not a JSON object.
    pub fn parse(text: &str) -> Option<Look> {
        let v: serde_json::Value = serde_json::from_str(text).ok()?;
        if !v.is_object() {
            return None;
        }
        let theme = match v.get("theme").and_then(|t| t.as_str()).map(|t| t.trim().to_ascii_lowercase()) {
            Some(t) if t == "light" || t == "dark" || t == "black" => t,
            _ => "dark".to_string(),
        };
        let (def_card, def_text, def_border, def_accent) = theme_defaults(&theme);
        let colors = v.get("colors");
        let col = |key: &str, default: Col| -> Col {
            colors.and_then(|c| c.get(key)).and_then(|c| c.as_str()).and_then(Col::hex).unwrap_or(default)
        };
        let accent = v
            .get("accent")
            .and_then(|a| a.as_str())
            .and_then(Col::hex)
            .or_else(|| colors.and_then(|c| c.get("accent")).and_then(|c| c.as_str()).and_then(Col::hex))
            .unwrap_or(def_accent);
        let accent_text = colors.and_then(|c| c.get("accent_text")).and_then(|c| c.as_str()).and_then(Col::hex).unwrap_or_else(|| {
            if accent.luminance() > 0.55 { Col::rgb8(0x0A, 0x0A, 0x0A).a(0.9) } else { Col::WHITE }
        });
        let language = v
            .get("language")
            .and_then(|l| l.as_str())
            .map(|l| l.trim().to_ascii_lowercase())
            .filter(|l| !l.is_empty() && l != "system")
            .unwrap_or_else(|| "en".to_string());
        let font = v.get("font").and_then(|f| f.as_str()).map(str::trim).filter(|f| !f.is_empty()).unwrap_or("Segoe UI Variable Text").to_string();
        let text_percent = v
            .get("text_percent")
            .and_then(|p| p.as_f64())
            .map(|p| p as f32)
            .filter(|p| p.is_finite() && *p > 0.0)
            .unwrap_or(100.0);
        let material = v.get("material").and_then(|m| m.as_str()).unwrap_or("solid").trim().to_ascii_lowercase();
        Some(Look {
            theme,
            language,
            accent,
            accent_text,
            text: col("text", def_text),
            border: col("border", def_border),
            card: col("card", def_card),
            font,
            text_percent,
            material,
        })
    }

    pub fn load(path: &std::path::Path) -> Option<Look> {
        let text = std::fs::read_to_string(path).ok()?;
        Look::parse(&text)
    }
}

/// Where `look.json` is: `RUSTYFILES_LOOK` when rustyfiles started us, otherwise two folders above the program's folder
/// (`<add-ons folder>\look.json`, docs/addons.md). The path is returned even when the file is not there yet, so the watcher can
/// pick it up when rustyfiles first writes it.
pub fn look_path() -> Option<PathBuf> {
    if let Some(from_env) = std::env::var_os("RUSTYFILES_LOOK").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(from_env));
    }
    let exe = std::env::current_exe().ok()?;
    let exe_dir = exe.parent()?;
    let addons_root = exe_dir.parent()?.parent()?;
    Some(addons_root.join("look.json"))
}

/// The colours and fonts the HUD and the tray icon draw with, worked out from a [`Look`].
#[derive(Clone, Debug, PartialEq)]
pub struct Ink {
    pub dark: bool,
    pub accent: Col,
    pub accent_text: Col,
    pub text: Col,
    pub border: Col,
    pub surface_top: Col,
    pub surface_bottom: Col,
    pub track: Col,
    pub font: String,
    pub text_scale: f32,
    pub lang: String,
    pub material: Material,
    /// `bottom`, `top`, `top_right` or `top_left`.
    pub position: String,
    pub show: bool,
}

pub fn ink(look: &Look) -> Ink {
    let dark = look.theme != "light";
    let black = look.theme == "black";
    let (surface_top, surface_bottom, track) = if black {
        let base = Col::rgb8(0x0B, 0x0B, 0x0B);
        (base.lighten(0.07).a(0.97), base.a(0.97), Col::WHITE.a(0.14))
    } else if dark {
        // (the card colour at almost full strength: a floating capsule lies over whatever is behind it, not inside a window)
        let base = look.card.a(0.96);
        (base.lighten(0.07), base, Col::WHITE.a(0.14))
    } else {
        let base = look.card.a(0.97);
        (base.lighten(0.55).a(0.97), base, Col::BLACK.a(0.10))
    };
    let lang = look.language.to_ascii_lowercase();
    // (Segoe UI has the Persian letters; the variable text face the look names is Latin only)
    let font = if lang == "fa" {
        "Segoe UI".to_string()
    } else if crate::i18n::is_korean(&lang) && look.font == "Segoe UI Variable Text" {
        "Malgun Gothic".to_string()
    } else {
        look.font.clone()
    };
    Ink {
        dark,
        accent: look.accent.a(1.0),
        accent_text: look.accent_text.a(1.0),
        text: look.text.a(look.text.a.max(0.92)),
        border: look.border.a(look.border.a.max(0.08)),
        surface_top,
        surface_bottom,
        track,
        font,
        text_scale: (look.text_percent / 100.0).clamp(0.85, 1.25),
        lang,
        material: Material::from_id(&look.material).unwrap_or(Material::Solid),
        position: "bottom".to_string(),
        show: true,
    }
}

/// The material a look.json names: RustyFiles' glass is HyperGlass; mica/mica_alt, crylic and solid map to their
/// own; anything unknown is Mica. Pure.
fn material_of_look(material: &str) -> Material {
    match material.trim().to_ascii_lowercase().as_str() {
        "glass" | "hyperglass" => Material::HyperGlass,
        "mica" | "mica_alt" => Material::Mica,
        "acrylic" => Material::Acrylic,
        "solid" => Material::Solid,
        _ => Material::Mica,
    }
}

/// The HUD's effective look: RustyFiles' look and the user's own choices from the launcher (theme, material, position, show).
pub fn ink_for(look: &Look, hud: &HudSettings) -> Ink {
    // 1. The base theme: the look file itself (`auto`), the system's theme, or a fixed light / dark / black with the look's accent.
    let base: Look = match hud.theme.as_str() {
        "windows" => {
            let mut sys = Look::from_system(&look.language);
            sys.font = look.font.clone();
            sys.text_percent = look.text_percent;
            sys.material = look.material.clone();
            sys
        }
        "light" | "dark" | "black" => {
            let theme = hud.theme.as_str();
            let (card, text, border, _) = theme_defaults(theme);
            let raw_accent = look.accent;
            // (a dark fixed theme with a dark accent from a light theme gets the same lift Windows gives its dark accent)
            let accent = if theme != "light" && raw_accent.luminance() < 0.42 { raw_accent.mix(Col::WHITE, 0.24) } else { raw_accent };
            let accent_text = if accent.luminance() > 0.58 { Col::rgb8(0x0A, 0x0A, 0x0A).a(0.95) } else { Col::WHITE };
            Look {
                theme: theme.to_string(),
                language: look.language.clone(),
                accent,
                accent_text,
                text,
                border,
                card,
                font: look.font.clone(),
                text_percent: look.text_percent,
                material: look.material.clone(),
            }
        }
        // ("auto" and anything unknown follow RustyFiles' look)
        _ => look.clone(),
    };

    // 2. The material: the user's choice, or the one of the look file (`auto`).
    let material = if hud.material == "auto" { material_of_look(&look.material) } else { Material::from_id(&hud.material).unwrap_or(Material::Solid) };

    // 3. Material treatment: translucency, tint and a stronger edge for the glass materials.
    let mut out = ink(&base);
    let (top_a, bottom_a, tint, border_min) = match material {
        Material::Solid => (0.96, 0.96, 0.0, 0.08),
        Material::Mica => (0.93, 0.92, 0.10, 0.12),
        Material::Acrylic => (0.80, 0.78, 0.05, 0.22),
        Material::Glass => (0.70, 0.68, 0.0, 0.24),
        Material::HyperGlass => (0.58, 0.56, 0.08, 0.30),
    };
    if material != Material::Solid {
        let top = out.surface_top;
        let bottom = out.surface_bottom;
        let tinted_top = top.mix(out.accent.a(top.a), tint);
        let tinted_bottom = bottom.mix(out.accent.a(bottom.a), tint);
        out.surface_top = tinted_top.a(if out.dark { top_a } else { (top_a + 0.14).min(0.98) });
        out.surface_bottom = tinted_bottom.a(if out.dark { bottom_a } else { (bottom_a + 0.16).min(0.98) });
        out.border = out.border.a(out.border.a.max(border_min));
    }
    out.material = material;
    out.position = match hud.position.as_str() {
        "top" | "top_right" | "top_left" => hud.position.clone(),
        _ => "bottom".to_string(),
    };
    out.show = hud.show;
    out
}

/// The add-on's own words in the language rustyfiles is set to (English when it has none).
pub struct Words {
    pub enabled: &'static str,
    pub start_with_windows: &'static str,
    pub exit: &'static str,
}

pub fn words(lang: &str) -> Words {
    if crate::i18n::is_korean(lang) {
        return Words { enabled: "사용", start_with_windows: "Windows와 함께 시작", exit: "종료" };
    }
    match lang {
        "fa" => Words { enabled: "فعال", start_with_windows: "اجرا با ویندوز", exit: "خروج" },
        "tr" => Words { enabled: "Etkin", start_with_windows: "Windows ile başlat", exit: "Çıkış" },
        _ => Words { enabled: "Enabled", start_with_windows: "Start with Windows", exit: "Exit" },
    }
}

fn file_stamp(path: &std::path::Path) -> Option<(u128, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    Some((modified, meta.len()))
}

/// Calls `on_change` whenever the look file changes while the add-on runs (polled: one small stat a second).
pub fn watch(path: Option<PathBuf>, initial: Look, on_change: impl Fn(Look) + Send + 'static) {
    let Some(path) = path else { return };
    let spawned = std::thread::Builder::new().name("rustytouchpad-look".into()).spawn(move || {
        let mut stamp = file_stamp(&path);
        let mut last = initial;
        loop {
            std::thread::sleep(Duration::from_millis(700));
            let cur = file_stamp(&path);
            if cur.is_some() && cur != stamp {
                stamp = cur;
                if let Some(look) = Look::load(&path) {
                    if look != last {
                        last = look.clone();
                        on_change(look);
                    }
                }
            }
        }
    });
    if let Err(e) = spawned {
        crate::note!("look: watcher thread did not start: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn auto() -> HudSettings {
        HudSettings::default()
    }

    #[test]
    fn colours_parse_with_and_without_alpha() {
        assert_eq!(Col::hex("#FF8000").unwrap().argb(), 0xFFFF8000);
        assert_eq!(Col::hex("#CFE8D426").unwrap().a, 0x26 as f32 / 255.0);
        assert!(Col::hex("#12345").is_none());
        assert!(Col::hex("not a colour").is_none());
    }

    #[test]
    fn windows_accent_dword_is_bgr_and_becomes_rgb() {
        // (DWM\AccentColor 0xFFAE7831 on this PC: R=31 G=78 B=AE)
        assert_eq!(bgr_to_rgb(0xFFAE7831), 0x3178AE);
    }

    const SAGE: &str = r##"{
      "version": 1, "theme": "light", "language": "en", "accent": "#2F7D4F", "font": "Segoe UI Variable Text", "text_percent": 100,
      "material": "glass", "colors": { "card": "#FFFFFF", "text": "#1B2A1E", "border": "#22382633", "accent_text": "#FFFFFF" }
    }"##;

    #[test]
    fn a_look_file_gives_the_theme_accent_palette_font_and_material() {
        let look = Look::parse(SAGE).unwrap();
        assert_eq!(look.theme, "light");
        assert_eq!(look.language, "en");
        assert_eq!(look.accent.argb(), 0xFF2F7D4F);
        assert_eq!(look.accent_text.argb(), 0xFFFFFFFF);
        assert_eq!(look.material, "glass");
        assert_eq!(look.font, "Segoe UI Variable Text");
        let i = ink_for(&look, &auto());
        assert!(!i.dark);
        // auto: the HUD follows RustyFiles' look: accent, card colour, text and the look's material (glass -> hyperglass)
        assert_eq!(i.accent.argb(), 0xFF2F7D4F);
        // (glass is a translucent card: mostly white, tinted a little with the accent, with a lowered alpha)
        assert!(i.surface_bottom.r > 0.85 && i.surface_bottom.luminance() > 0.8, "the white card is the capsule's bottom colour, tinted");
        assert!(i.surface_bottom.a < 0.75, "glass lets what is behind show through");
        assert_eq!(i.material, Material::HyperGlass);
        assert_eq!(i.position, "bottom");
        assert!(i.show);
        assert_eq!(words(&i.lang).enabled, "Enabled");
        assert_eq!(words("fa").exit, "خروج");
    }

    #[test]
    fn theme_material_and_position_choices_override_the_look() {
        let look = Look::parse(SAGE).unwrap();
        // fixed dark theme: dark card, light text, the look's accent lifted for dark, chosen material
        let dark = ink_for(&look, &HudSettings { theme: "dark".into(), material: "solid".into(), position: "top_right".into(), show: true });
        assert!(dark.dark);
        assert!(dark.text.luminance() > 0.8);
        assert!(dark.surface_bottom.luminance() < 0.25);
        assert!(dark.accent.g > dark.accent.r, "still RustyFiles' green accent, lifted");
        assert_eq!(dark.material, Material::Solid);
        assert_eq!(dark.position, "top_right");
        // black: nearly black; light: light even from a dark look
        let black = ink_for(&look, &HudSettings { theme: "black".into(), material: "auto".into(), position: "bottom".into(), show: true });
        assert!(black.surface_bottom.luminance() < 0.1, "black theme is nearly black even tinted by the look's glass material");
        let black_solid = ink_for(&look, &HudSettings { theme: "black".into(), material: "solid".into(), position: "bottom".into(), show: true });
        assert!(black_solid.surface_bottom.luminance() < 0.05, "solid black is opaque, nearly black");
        let light = ink_for(&look, &HudSettings { theme: "light".into(), material: "auto".into(), position: "bottom".into(), show: true });
        assert!(!light.dark);
        assert!(light.text.luminance() < 0.25);
        // windows: neutral, independent of the light look's green card
        let win = ink_for(&look, &HudSettings { theme: "windows".into(), material: "acrylic".into(), position: "top".into(), show: false });
        assert_eq!(win.material, Material::Acrylic);
        assert_eq!(win.position, "top");
        assert!(!win.show);
        assert_eq!(win.font, look.font, "the font still comes from the look");
    }

    #[test]
    fn materials_make_the_capsule_more_translucent_with_a_stronger_edge() {
        let look = Look::parse(SAGE).unwrap();
        let alpha = |m: &str| {
            let i = ink_for(&look, &HudSettings { theme: "dark".into(), material: m.into(), position: "bottom".into(), show: true });
            (i.surface_top.a, i.border.a)
        };
        let (solid_a, solid_b) = alpha("solid");
        let (mica_a, mica_b) = alpha("mica");
        let (acrylic_a, acrylic_b) = alpha("acrylic");
        let (glass_a, glass_b) = alpha("glass");
        let (hyper_a, hyper_b) = alpha("hyperglass");
        assert!(solid_a >= mica_a && mica_a > acrylic_a && acrylic_a > glass_a && glass_a > hyper_a, "solid > mica > acrylic > glass > hyperglass");
        assert!(solid_b < mica_b && mica_b < acrylic_b && acrylic_b < glass_b && glass_b < hyper_b, "the glassier, the stronger the border");
    }

    #[test]
    fn missing_fields_get_the_theme_defaults_and_light_is_not_dark() {
        let look = Look::parse(r##"{ "theme": "light" }"##).unwrap();
        let i = ink_for(&look, &auto());
        assert!(!i.dark);
        assert!(i.text.luminance() < 0.25, "light theme text is dark");
        assert!(i.surface_bottom.luminance() > 0.8, "light theme surface is light");
        let unknown = Look::parse(r##"{ "theme": "neon" }"##).unwrap();
        assert_eq!(unknown.theme, "dark");
        assert!(Look::parse("[]").is_none());
        assert!(Look::parse("not json").is_none());
        let black = ink_for(&Look::parse(r##"{ "theme": "black", "accent": "#29F7FF" }"##).unwrap(), &auto());
        assert!(black.dark);
        assert!(black.surface_bottom.luminance() < 0.05, "black theme is opaque, nearly black");
    }

    #[test]
    fn text_size_scales_the_hud_text_between_sane_limits() {
        let mut look = Look::from_system("en");
        look.text_percent = 125.0;
        assert_eq!(ink_for(&look, &auto()).text_scale, 1.25);
        look.text_percent = 300.0;
        assert_eq!(ink_for(&look, &auto()).text_scale, 1.25);
        look.text_percent = 10.0;
        assert_eq!(ink_for(&look, &auto()).text_scale, 0.85);
    }

    #[test]
    fn korean_locale_uses_a_native_font_and_preserves_custom_font() {
        let mut look = Look::parse(r#"{"language":"ko-KR"}"#).unwrap();
        assert_eq!(ink(&look).font, "Malgun Gothic");
        assert_eq!(words("KO_kr").enabled, "사용");
        look.font = "Custom Font".to_string();
        assert_eq!(ink(&look).font, "Custom Font");
        assert_eq!(words("tr").exit, "Çıkış");
        assert_eq!(words("de").exit, "Exit");
    }

    #[test]
    fn persian_uses_a_font_with_its_letters_and_its_own_words() {
        let mut look = Look::from_system("fa");
        look.language = "fa".into();
        let i = ink_for(&look, &auto());
        assert_eq!(i.font, "Segoe UI");
        assert_eq!(words(&i.lang).enabled, "فعال");
        assert_eq!(words("de").enabled, "Enabled", "a language the add-on does not have falls back to English");
    }

    #[test]
    fn with_no_look_file_the_system_theme_gives_a_sane_palette() {
        // (reads the PC it runs on: only the properties every Windows theme has are asserted)
        let look = Look::from_system("en");
        assert!(look.theme == "dark" || look.theme == "light");
        assert_eq!(look.language, "en");
        assert_eq!(look.text_percent, 100.0);
        let i = ink_for(&look, &auto());
        assert_eq!(i.dark, look.theme == "dark");
        assert!(i.text.luminance() != 0.5, "text has a definite lightness");
        let fallback = Look::from_system("system");
        assert_eq!(fallback.language, "en", "'system' is never a language code");
    }
}

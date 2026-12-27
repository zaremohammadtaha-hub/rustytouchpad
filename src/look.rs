//! RustyFiles' look (`look.json`) as the HUD and the tray icon draw it (docs/addons.md, the list's "look" rule): the theme and
//! its palette (card, text, border, accent, accent text), the interface font, the text size and the language. Read at start and
//! watched while running.
//!
//! When there is no `look.json` (a first start, or a shortcut before rustyfiles ever wrote one) the add-on draws in the system's
//! own theme instead: dark or light from Windows, with Windows' accent colour, as docs/addons.md says.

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
}

/// The colours a look file leaves out: the sage-like defaults of docs/addons.md for dark, neutral ones for light.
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
        // (Windows' accent is used as it is; on a dark capsule a touch of white keeps it readable, like Windows lightens its own)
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
    let font = if lang == "fa" { "Segoe UI".to_string() } else { look.font.clone() };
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
    }
}

/// The add-on's own words in the language rustyfiles is set to (English when it has none).
pub struct Words {
    pub enabled: &'static str,
    pub start_with_windows: &'static str,
    pub exit: &'static str,
}

pub fn words(lang: &str) -> Words {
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

    #[test]
    fn a_look_file_gives_the_theme_accent_palette_font_and_words() {
        let text = r##"{
          "version": 1, "theme": "dark", "language": "en", "accent": "#6FCF97", "font": "Segoe UI Variable Text", "text_percent": 100,
          "material": "glass", "colors": { "card": "#232B25", "text": "#E4EDE6", "border": "#CFE8D426", "accent_text": "#06241A" }
        }"##;
        let look = Look::parse(text).unwrap();
        assert_eq!(look.theme, "dark");
        assert_eq!(look.language, "en");
        assert_eq!(look.accent.argb(), 0xFF6FCF97);
        assert_eq!(look.accent_text.argb(), 0xFF06241A);
        assert_eq!(look.font, "Segoe UI Variable Text");
        let i = ink(&look);
        assert!(i.dark);
        // the HUD follows RustyFiles' look: its accent, card colour, text, border and font come straight from the file
        assert_eq!(i.accent.argb(), 0xFF6FCF97);
        assert_eq!((i.surface_bottom.r * 255.0).round() as u8, 0x23);
        assert_eq!((i.surface_bottom.g * 255.0).round() as u8, 0x2B);
        assert_eq!((i.surface_bottom.b * 255.0).round() as u8, 0x25);
        assert_eq!(i.font, "Segoe UI Variable Text");
        assert_eq!(words(&i.lang).enabled, "Enabled");
        assert_eq!(words("fa").exit, "خروج");
    }

    #[test]
    fn missing_fields_get_the_theme_defaults_and_light_is_not_dark() {
        let look = Look::parse(r##"{ "theme": "light" }"##).unwrap();
        let i = ink(&look);
        assert!(!i.dark);
        assert!(i.text.luminance() < 0.25, "light theme text is dark");
        assert!(i.surface_bottom.luminance() > 0.8, "light theme surface is light");
        assert!(i.accent.b > i.accent.r, "light default accent is Windows' blue");
        let unknown = Look::parse(r##"{ "theme": "neon" }"##).unwrap();
        assert_eq!(unknown.theme, "dark");
        assert!(Look::parse("[]").is_none());
        assert!(Look::parse("not json").is_none());
        let black = ink(&Look::parse(r##"{ "theme": "black", "accent": "#29F7FF" }"##).unwrap());
        assert!(black.dark);
        assert!(black.surface_bottom.luminance() < 0.05, "black theme is opaque, nearly black");
    }

    #[test]
    fn text_size_scales_the_hud_text_between_sane_limits() {
        let mut look = Look::from_system("en");
        look.text_percent = 125.0;
        assert_eq!(ink(&look).text_scale, 1.25);
        look.text_percent = 300.0;
        assert_eq!(ink(&look).text_scale, 1.25);
        look.text_percent = 10.0;
        assert_eq!(ink(&look).text_scale, 0.85);
    }

    #[test]
    fn persian_uses_a_font_with_its_letters_and_its_own_words() {
        let mut look = Look::from_system("fa");
        look.language = "fa".into();
        let i = ink(&look);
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
        let i = ink(&look);
        assert_eq!(i.dark, look.theme == "dark");
        assert!(i.text.luminance() != 0.5, "text has a definite lightness");
        let fallback = Look::from_system("system");
        assert_eq!(fallback.language, "en", "'system' is never a language code");
    }
}

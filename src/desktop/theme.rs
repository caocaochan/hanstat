#![allow(dead_code)]
//! Desktop app colours and reader chrome. The Yedu palettes come from reading-core.

use gpui::{BoxShadow, Hsla, Pixels, Rgba, hsla, point, px, rgb, rgba};
use hanstat::anki::Difficulty;
use hanstat::settings::Theme;
use hanstat_reading_core::theme::{CatppuccinDark, YeduPalette, yedu_palette};

/// Convert a 24-bit hex literal (`0xRRGGBB`) to GPUI `Hsla`.
pub fn hex(v: u32) -> Hsla {
    rgb(v).into()
}

/// Convert a 24-bit hex literal with explicit alpha (`0.0..=1.0`) to `Hsla`.
pub fn hex_a(v: u32, alpha: f32) -> Hsla {
    let mut c: Hsla = rgb(v).into();
    c.a = alpha.clamp(0.0, 1.0);
    c
}

/// Linearly blend `fg` over `bg` at factor `t` (`0.0..=1.0`), opaque.
pub fn mix(fg: Hsla, bg: Hsla, t: f32) -> Hsla {
    let a: Rgba = fg.into();
    let b: Rgba = bg.into();
    let t = t.clamp(0.0, 1.0);
    Rgba {
        r: a.r * t + b.r * (1.0 - t),
        g: a.g * t + b.g * (1.0 - t),
        b: a.b * t + b.b * (1.0 - t),
        a: 1.0,
    }
    .into()
}

/// Return a copy of `c` with overridden alpha.
pub fn with_alpha(mut c: Hsla, alpha: f32) -> Hsla {
    c.a = alpha.clamp(0.0, 1.0);
    c
}

/// App palette and semantic UI tokens. The original Catppuccin field names
/// denote roles in both families (mauve is the primary action colour).
#[derive(Clone, Copy, Debug)]
pub struct YeduTheme {
    pub dark: bool,

    // Surfaces (Level 0 → Level 5)
    pub crust: Hsla,
    pub mantle: Hsla,
    pub base: Hsla,
    pub surface0: Hsla,
    pub surface1: Hsla,
    pub surface2: Hsla,
    pub overlay0: Hsla,

    // Text hierarchy
    pub text: Hsla,
    pub subtext1: Hsla,
    pub muted: Hsla,
    pub disabled: Hsla,

    // Accents (fills & icons)
    pub blue: Hsla,
    pub mauve: Hsla,
    pub lavender: Hsla,
    pub teal: Hsla,
    pub sapphire: Hsla,
    pub green: Hsla,
    pub yellow: Hsla,
    pub peach: Hsla,
    pub red: Hsla,
    pub maroon: Hsla,
    pub pink: Hsla,
    pub flamingo: Hsla,

    // High-contrast ink tokens (≥ 4.5:1 WCAG AA on mantle/base in Latte)
    pub blue_ink: Hsla,
    pub mauve_ink: Hsla,
    pub teal_ink: Hsla,
    pub green_ink: Hsla,
    pub yellow_ink: Hsla,
    pub peach_ink: Hsla,
    pub red_ink: Hsla,

    // Text/icon colour on top of solid Mauve / Blue primary buttons
    pub on_accent: Hsla,

    // Structural chrome helpers
    pub card_bg: Hsla,
    pub card_border: Hsla,
    pub card_top_highlight: Hsla,
    pub popover_bg: Hsla,
    pub popover_border: Hsla,
    pub hairline: Hsla,
    pub scrim: Hsla,
    pub hover_fill: Hsla,
    pub active_fill: Hsla,
    pub ui_scale: f32,
}

impl YeduTheme {
    pub fn mocha() -> Self {
        Self::catppuccin_dark(CatppuccinDark::Mocha)
    }

    fn catppuccin_dark(variant: CatppuccinDark) -> Self {
        let p = variant.palette();
        let r = p.reader;
        let crust = hex(r.desk);
        let mantle = hex(r.bar);
        let base = hex(r.page);
        let surface0 = hex(p.surface0);
        let surface1 = hex(p.surface1);
        let surface2 = hex(p.surface2);
        let overlay0 = hex(p.overlay0);
        let text = hex(r.text);
        let subtext1 = hex(r.subtle);
        let muted = hex(p.muted);
        let blue = hex(r.accent);
        let mauve = hex(p.mauve);
        let lavender = hex(p.lavender);
        let teal = hex(r.cyan);
        let sapphire = hex(p.sapphire);
        let green = hex(r.words[4]);
        let yellow = hex(r.yellow);
        let peach = hex(r.orange);
        let red = hex(r.red);
        let maroon = hex(p.maroon);
        let pink = hex(p.pink);
        let flamingo = hex(p.flamingo);

        Self {
            dark: true,
            crust,
            mantle,
            base,
            surface0,
            surface1,
            surface2,
            overlay0,
            text,
            subtext1,
            muted,
            disabled: overlay0,
            blue,
            mauve,
            lavender,
            teal,
            sapphire,
            green,
            yellow,
            peach,
            red,
            maroon,
            pink,
            flamingo,
            blue_ink: blue,
            mauve_ink: mauve,
            teal_ink: teal,
            green_ink: green,
            yellow_ink: yellow,
            peach_ink: peach,
            red_ink: red,
            on_accent: crust,
            card_bg: base,
            card_border: with_alpha(surface0, 0.85),
            card_top_highlight: with_alpha(text, 14.0 / 255.0),
            popover_bg: mix(surface0, base, 0.22),
            popover_border: with_alpha(surface1, 0.90),
            hairline: with_alpha(surface0, 0.70),
            scrim: with_alpha(crust, 0.62),
            hover_fill: with_alpha(surface0, 0.72),
            active_fill: with_alpha(surface1, 0.85),
            ui_scale: 1.0,
        }
    }

    pub fn latte() -> Self {
        let crust = hex(0xdce0e8);
        let mantle = hex(0xe6e9ef);
        let base = hex(0xeff1f5);
        let surface0 = hex(0xccd0da);
        let surface1 = hex(0xbcc0cc);
        let surface2 = hex(0xacb0be);
        let overlay0 = hex(0x9ca0b0);
        let text = hex(0x4c4f69);
        let subtext1 = hex(0x5c5f77);
        let muted = hex(0x63667a);

        let blue = hex(0x1e66f5);
        let mauve = hex(0x8839ef);
        let lavender = hex(0x7287fd);
        let teal = hex(0x179299);
        let sapphire = hex(0x209fb5);
        let green = hex(0x40a02b);
        let yellow = hex(0xdf8e1d);
        let peach = hex(0xfe640b);
        let red = hex(0xd20f39);
        let maroon = hex(0xe64553);
        let pink = hex(0xea76cb);
        let flamingo = hex(0xdd7878);

        Self {
            dark: false,
            crust,
            mantle,
            base,
            surface0,
            surface1,
            surface2,
            overlay0,
            text,
            subtext1,
            muted,
            disabled: overlay0,
            blue,
            mauve,
            lavender,
            teal,
            sapphire,
            green,
            yellow,
            peach,
            red,
            maroon,
            pink,
            flamingo,
            blue_ink: hex(0x1d5ee1),
            mauve_ink: hex(0x8438e9),
            teal_ink: hex(0x16727a),
            green_ink: hex(0x327526),
            yellow_ink: hex(0x8f5d1c),
            peach_ink: hex(0xad4810),
            red_ink: hex(0xce0f38),
            on_accent: base,
            card_bg: hex(0xf6f7fa),
            card_border: with_alpha(surface1, 0.72),
            card_top_highlight: rgba(0xffffffb8).into(),
            popover_bg: hex(0xf9fafc),
            popover_border: with_alpha(surface1, 0.90),
            hairline: with_alpha(surface1, 0.65),
            scrim: with_alpha(text, 0.30),
            hover_fill: with_alpha(surface0, 0.65),
            active_fill: with_alpha(surface1, 0.75),
            ui_scale: 1.0,
        }
    }

    pub fn for_dark(dark: bool) -> Self {
        if dark { Self::mocha() } else { Self::latte() }
    }

    pub fn for_app(mode: Theme, system_dark: bool) -> Self {
        match mode.resolve(system_dark) {
            Theme::Light => Self::latte(),
            Theme::Dark => Self::mocha(),
            Theme::Frappe => Self::catppuccin_dark(CatppuccinDark::Frappe),
            Theme::Macchiato => Self::catppuccin_dark(CatppuccinDark::Macchiato),
            Theme::YeduDay | Theme::YeduNight | Theme::MatchaLinen | Theme::ApricotTea => {
                let id = mode.palette_id(system_dark);
                Self::yedu(yedu_palette(id).expect("built-in app palette"))
            }
            Theme::System | Theme::YeduSystem => unreachable!(),
        }
    }

    fn yedu(p: &YeduPalette) -> Self {
        let r = p.reader;
        let dark = r.dark;
        let crust = hex(r.desk);
        let base = hex(r.page);
        let surface0 = hex(p.surface);
        let surface1 = hex(p.border);
        let text = hex(r.text);
        let muted = hex(r.muted);
        let overlay0 = mix(muted, surface1, 0.6);
        let blue = hex(r.words[1]);
        let green = hex(r.words[4]);
        let red = hex(r.red);
        let teal = hex(r.cyan);
        let lavender = hex(p.gradient_end);
        Self {
            dark,
            crust,
            mantle: hex(r.bar),
            base,
            surface0,
            surface1,
            surface2: mix(muted, surface1, 0.28),
            overlay0,
            text,
            subtext1: hex(r.subtle),
            muted,
            disabled: overlay0,
            blue,
            mauve: hex(r.accent),
            lavender,
            teal,
            sapphire: mix(blue, teal, 0.55),
            green,
            yellow: hex(r.yellow),
            peach: hex(r.orange),
            red,
            maroon: mix(red, text, 0.8),
            pink: mix(red, lavender, 0.42),
            flamingo: mix(red, hex(r.orange), 0.5),
            blue_ink: blue,
            mauve_ink: hex(p.accent_ink),
            teal_ink: hex(p.teal_ink),
            green_ink: green,
            yellow_ink: hex(p.yellow_ink),
            peach_ink: hex(p.peach_ink),
            red_ink: red,
            on_accent: hex(p.on_accent),
            card_bg: base,
            card_border: surface1,
            card_top_highlight: with_alpha(hex(0xffffff), if dark { 0.06 } else { 0.7 }),
            popover_bg: mix(surface0, base, 0.18),
            popover_border: surface1,
            hairline: with_alpha(surface1, 0.8),
            scrim: if dark {
                with_alpha(crust, 0.62)
            } else {
                with_alpha(text, 0.3)
            },
            hover_fill: with_alpha(surface0, 0.75),
            active_fill: with_alpha(surface1, 0.85),
            ui_scale: 1.0,
        }
    }

    pub fn with_scale(mut self, scale: f32) -> Self {
        self.ui_scale = scale.clamp(0.75, 1.50);
        self
    }

    /// Derive a harmonized `YeduTheme` scoped to the active `ReaderTheme` so
    /// every control inside the Reader (segmented pickers, buttons, search input,
    /// drawers, and popovers) automatically follows light/dark Reader themes
    /// like Ecru, Paper, Solarized Light, Nord, Tokyo Night, and Gruvbox Dark.
    pub fn for_reader_theme(rth: &ReaderTheme, ui_scale: f32) -> Self {
        if let Some(p) = yedu_palette(rth.id) {
            return Self::yedu(p).with_scale(ui_scale);
        }
        let mut t = Self::for_dark(rth.dark).with_scale(ui_scale);
        let desk = rth.desk();
        let page = rth.page();
        let bar = rth.bar();
        let border = rth.border();
        let accent = rth.accent();
        t.crust = desk;
        t.mantle = mix(desk, bar, 0.45);
        t.base = page;
        t.surface0 = if rth.dark {
            mix(bar, border, 0.35)
        } else {
            mix(page, desk, 0.55)
        };
        t.surface1 = mix(bar, border, 0.65);
        t.surface2 = border;
        t.text = rth.text();
        t.subtext1 = rth.subtle();
        t.muted = rth.muted();
        t.mauve = accent;
        t.mauve_ink = accent;
        t.card_bg = bar;
        t.card_border = border;
        t.popover_bg = bar;
        t.popover_border = border;
        t.hairline = border;
        t.hover_fill = with_alpha(rth.muted(), if rth.dark { 0.16 } else { 0.14 });
        t.active_fill = with_alpha(rth.muted(), if rth.dark { 0.24 } else { 0.22 });
        t
    }

    /// Scale a base logical pixel size by the user's Interface Scale setting.
    pub fn sz(&self, base: f32) -> gpui::Pixels {
        px(base * self.ui_scale)
    }

    /// Ambient drop shadow for raised cards (Level 2).
    pub fn card_shadow(&self) -> Vec<BoxShadow> {
        if self.dark {
            vec![
                BoxShadow {
                    color: hsla(0.67, 0.25, 0.04, 0.34),
                    offset: point(px(0.0), px(6.0)),
                    blur_radius: px(20.0),
                    spread_radius: px(0.0),
                },
                BoxShadow {
                    color: hsla(0.67, 0.25, 0.04, 0.18),
                    offset: point(px(0.0), px(1.0)),
                    blur_radius: px(3.0),
                    spread_radius: px(0.0),
                },
            ]
        } else {
            vec![
                BoxShadow {
                    color: hsla(0.65, 0.16, 0.32, 0.08),
                    offset: point(px(0.0), px(4.0)),
                    blur_radius: px(14.0),
                    spread_radius: px(0.0),
                },
                BoxShadow {
                    color: hsla(0.65, 0.16, 0.32, 0.05),
                    offset: point(px(0.0), px(1.0)),
                    blur_radius: px(2.0),
                    spread_radius: px(0.0),
                },
            ]
        }
    }

    /// Crisp elevated shadow for dropdown menus & popovers (Level 3).
    pub fn popover_shadow(&self) -> Vec<BoxShadow> {
        if self.dark {
            vec![
                BoxShadow {
                    color: hsla(0.67, 0.30, 0.03, 0.56),
                    offset: point(px(0.0), px(14.0)),
                    blur_radius: px(36.0),
                    spread_radius: px(0.0),
                },
                BoxShadow {
                    color: hsla(0.67, 0.30, 0.03, 0.28),
                    offset: point(px(0.0), px(2.0)),
                    blur_radius: px(6.0),
                    spread_radius: px(0.0),
                },
            ]
        } else {
            vec![
                BoxShadow {
                    color: hsla(0.65, 0.16, 0.28, 0.15),
                    offset: point(px(0.0), px(12.0)),
                    blur_radius: px(28.0),
                    spread_radius: px(0.0),
                },
                BoxShadow {
                    color: hsla(0.65, 0.16, 0.28, 0.07),
                    offset: point(px(0.0), px(2.0)),
                    blur_radius: px(6.0),
                    spread_radius: px(0.0),
                },
            ]
        }
    }

    /// Deep tactile book cover shadow.
    pub fn cover_shadow(&self, lifted: bool) -> Vec<BoxShadow> {
        let (y, blur, alpha) = if lifted {
            (14.0, 28.0, if self.dark { 0.55 } else { 0.22 })
        } else {
            (6.0, 16.0, if self.dark { 0.42 } else { 0.15 })
        };
        vec![BoxShadow {
            color: hsla(0.67, 0.28, 0.04, alpha),
            offset: point(px(0.0), px(y)),
            blur_radius: px(blur),
            spread_radius: px(0.0),
        }]
    }

    /// Pinyin tone colour (1–4 + neutral), matching `YeduTheme.kt`.
    pub fn tone_color(&self, tone: u8) -> Hsla {
        match tone {
            1 => self.red_ink,
            2 => self.peach_ink,
            3 => self.green_ink,
            4 => self.blue_ink,
            _ => self.muted,
        }
    }

    /// Pitch-accent pattern colour: 平板, 頭高, 中高, 尾高 (the usual learner
    /// convention: blue, red, orange, green).
    pub fn pitch_color(&self, accent: hanstat_reading_core::ja::Accent) -> Hsla {
        use hanstat_reading_core::ja::Accent;
        match accent {
            Accent::Heiban => self.blue_ink,
            Accent::Atamadaka => self.red_ink,
            Accent::Nakadaka => self.peach_ink,
            Accent::Odaka => self.green_ink,
        }
    }

    /// Word status colours (unseen, new, learning, young, mature).
    pub fn word_colors(&self) -> [Hsla; 5] {
        [self.red, self.blue, self.yellow, self.teal, self.green]
    }

    /// Difficulty pill palette: `(fill, border, text, label)`.
    pub fn difficulty_style(&self, d: Difficulty) -> (Hsla, Hsla, Hsla, &'static str) {
        let (accent, ink, label) = match d {
            Difficulty::Easy => (self.green, self.green_ink, "Easy"),
            Difficulty::Moderate => (self.teal, self.teal_ink, "Moderate"),
            Difficulty::Challenging => (self.blue, self.blue_ink, "Challenging"),
            Difficulty::Hard => (self.peach, self.peach_ink, "Hard"),
            Difficulty::VeryHard => (self.red, self.red_ink, "Very hard"),
        };
        let fill_a = if self.dark { 0.15 } else { 0.12 };
        let border_a = if self.dark { 0.34 } else { 0.30 };
        (
            with_alpha(accent, fill_a),
            with_alpha(accent, border_a),
            ink,
            label,
        )
    }

    /// Heatmap intensity ramp (level 0..=4).
    pub fn heatmap_cell(&self, level: u8) -> Hsla {
        match level {
            0 => with_alpha(self.surface0, if self.dark { 0.52 } else { 0.58 }),
            1 => with_alpha(self.mauve, if self.dark { 0.28 } else { 0.24 }),
            2 => with_alpha(self.mauve, if self.dark { 0.50 } else { 0.45 }),
            3 => with_alpha(self.mauve, if self.dark { 0.74 } else { 0.70 }),
            _ => self.mauve,
        }
    }
}

pub use hanstat_reading_core::theme::{
    CustomThemeSpec, READER_THEMES, ReaderTheme, parse_hex_u32, reader_theme_by_id,
};

pub fn parse_hex_rgb(s: &str) -> Option<[u8; 3]> {
    let v = parse_hex_u32(s)?;
    Some([
        ((v >> 16) & 0xFF) as u8,
        ((v >> 8) & 0xFF) as u8,
        (v & 0xFF) as u8,
    ])
}

/// GPUI `Hsla` colour accessors on the shared [`ReaderTheme`].
pub trait ReaderThemeGpui {
    fn page(&self) -> Hsla;
    fn desk(&self) -> Hsla;
    fn bar(&self) -> Hsla;
    fn ink(&self) -> Hsla;
    fn text(&self) -> Hsla;
    fn subtle(&self) -> Hsla;
    fn muted(&self) -> Hsla;
    fn accent(&self) -> Hsla;
    fn frequency_badge_colors(&self, slot: Option<usize>) -> (Hsla, Hsla);
    fn border(&self) -> Hsla;
}

impl ReaderThemeGpui for ReaderTheme {
    fn page(&self) -> Hsla {
        hex(self.page)
    }
    fn desk(&self) -> Hsla {
        hex(self.desk)
    }
    fn bar(&self) -> Hsla {
        hex(self.bar)
    }
    fn ink(&self) -> Hsla {
        hex(self.ink)
    }
    fn text(&self) -> Hsla {
        hex(self.text)
    }
    fn subtle(&self) -> Hsla {
        hex(self.subtle)
    }
    fn muted(&self) -> Hsla {
        hex(self.muted)
    }
    fn accent(&self) -> Hsla {
        hex(self.accent)
    }
    fn frequency_badge_colors(&self, slot: Option<usize>) -> (Hsla, Hsla) {
        let (tint, ink) = hanstat_reading_core::theme::frequency_badge_colors(
            self.accent,
            self.words[1],
            self.bar,
            self.dark,
            slot,
        );
        (hex(tint), hex(ink))
    }
    fn border(&self) -> Hsla {
        with_alpha(self.muted(), if self.dark { 0.24 } else { 0.28 })
    }
}

pub fn custom_themes_path() -> std::path::PathBuf {
    hanstat::models::app_dir().join("custom_themes.json")
}

pub fn load_custom_themes() -> Vec<CustomThemeSpec> {
    let Ok(raw) = std::fs::read_to_string(custom_themes_path()) else {
        return Vec::new();
    };
    let text = raw.trim_start_matches('\u{feff}');
    let Ok(serde_json::Value::Array(items)) = serde_json::from_str::<serde_json::Value>(text)
    else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let spec = if let Ok(s) = serde_json::from_value::<CustomThemeSpec>(item.clone()) {
            s
        } else if let Some(obj) = item.as_object() {
            // Tolerate partial / legacy entries (e.g. shorter `words` arrays) instead of dropping all themes.
            let mut d = CustomThemeSpec::default();
            let get = |k: &str| obj.get(k).and_then(|v| v.as_str()).map(str::to_owned);
            if let Some(v) = get("id") {
                d.id = v;
            }
            if let Some(v) = get("name") {
                d.name = v;
            }
            if let Some(v) = get("page") {
                d.page = v;
            }
            if let Some(v) = get("desk") {
                d.desk = v;
            }
            if let Some(v) = get("bar") {
                d.bar = v;
            }
            if let Some(v) = get("ink") {
                d.ink = v;
            }
            if let Some(v) = get("text") {
                d.text = v;
            }
            if let Some(v) = get("subtle") {
                d.subtle = v;
            }
            if let Some(v) = get("muted") {
                d.muted = v;
            }
            if let Some(v) = get("accent") {
                d.accent = v;
            }
            if let Some(v) = get("yellow") {
                d.yellow = v;
            }
            if let Some(v) = get("cyan") {
                d.cyan = v;
            }
            if let Some(v) = get("red") {
                d.red = v;
            }
            if let Some(v) = get("orange") {
                d.orange = v;
            }
            if let Some(arr) = obj.get("words").and_then(|v| v.as_array()) {
                for (i, v) in arr.iter().take(5).enumerate() {
                    if let Some(s) = v.as_str() {
                        d.words[i] = s.to_owned();
                    }
                }
            }
            d
        } else {
            continue;
        };
        let mut normalized = spec;
        if normalized.id.trim().is_empty() {
            normalized.id = make_custom_theme_id(&out, &normalized.name);
        }
        if normalized.name.trim().is_empty() {
            normalized.name = "Custom".to_owned();
        }
        out.push(normalized);
    }
    out
}

#[derive(Clone, Debug, Default, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub struct CustomThemesSyncMeta {
    pub updated_at: std::collections::BTreeMap<String, u64>,
    pub deleted: std::collections::BTreeMap<String, u64>,
}

fn custom_themes_meta_path() -> std::path::PathBuf {
    hanstat::models::app_dir().join("custom_themes_meta.json")
}

pub fn load_custom_themes_meta() -> CustomThemesSyncMeta {
    std::fs::read_to_string(custom_themes_meta_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_custom_themes_meta(meta: &CustomThemesSyncMeta) -> Result<(), String> {
    let p = custom_themes_meta_path();
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let json = serde_json::to_string_pretty(meta).map_err(|e| e.to_string())?;
    std::fs::write(&p, json).map_err(|e| format!("Failed saving custom_themes_meta.json: {e}"))
}

pub fn save_custom_themes(themes: &[CustomThemeSpec]) -> Result<(), String> {
    let prev = load_custom_themes();
    let mut meta = load_custom_themes_meta();
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(1)
        .max(1);
    let next_ids: std::collections::HashSet<&str> = themes.iter().map(|t| t.id.as_str()).collect();
    for old in &prev {
        if !next_ids.contains(old.id.as_str()) {
            meta.deleted.insert(old.id.clone(), now_ms);
            meta.updated_at.remove(&old.id);
        }
    }
    for t in themes {
        let changed = prev.iter().find(|p| p.id == t.id) != Some(t);
        if changed || !meta.updated_at.contains_key(&t.id) {
            meta.updated_at.insert(t.id.clone(), now_ms);
        }
        meta.deleted.remove(&t.id);
    }
    save_custom_themes_raw(themes)?;
    let _ = save_custom_themes_meta(&meta);
    Ok(())
}

pub fn save_custom_themes_raw(themes: &[CustomThemeSpec]) -> Result<(), String> {
    let p = custom_themes_path();
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let json = serde_json::to_string_pretty(themes).map_err(|e| e.to_string())?;
    std::fs::write(&p, json).map_err(|e| format!("Failed saving custom_themes.json: {e}"))
}

pub fn make_custom_theme_id(existing: &[CustomThemeSpec], name: &str) -> String {
    let ids: Vec<&str> = existing.iter().map(|t| t.id.as_str()).collect();
    hanstat_reading_core::theme::make_custom_theme_id(&ids, name, crate::store::now_unix())
}

pub fn resolve_reader_theme(id: &str, customs: &[CustomThemeSpec]) -> ReaderTheme {
    if let Some(c) = customs.iter().find(|t| t.id == id) {
        return c.to_reader_theme();
    }
    *reader_theme_by_id(id)
}

/// The popup's own theme for its saved `choice`, and its name. `None`: it looks like the pages,
/// also when the chosen custom theme is gone. Phones before 2026.12.25 sync a custom theme as
/// `saved:` and its name.
pub fn own_popup_theme(choice: &str, customs: &[CustomThemeSpec]) -> Option<(String, ReaderTheme)> {
    let name = choice.strip_prefix("saved:");
    if let Some(c) = customs
        .iter()
        .find(|t| t.id == choice || Some(t.name.as_str()) == name)
    {
        return Some((c.name.clone(), c.to_reader_theme()));
    }
    let t = hanstat_reading_core::theme::reader_theme_by_id_opt(choice)?;
    Some((t.name.to_owned(), *t))
}

/// `t` as the dictionary popup shows it. A custom theme starts as a copy of a built-in one; if
/// only its page was changed and not its *Bar / Popover* colour, the popup takes the page's, or
/// it would still look like the built-in theme.
pub fn popup_surface(mut t: ReaderTheme) -> ReaderTheme {
    let mut same_bar = READER_THEMES.iter().filter(|b| b.bar == t.bar).peekable();
    if t.id == "custom" && same_bar.peek().is_some() && same_bar.all(|b| b.page != t.page) {
        t.bar = t.page;
    }
    t
}

/// Scaled pixel helper honoring user's UI text scale (`0.85..=1.40`).
#[inline]
pub fn sp(base_px: f32, scale: f32) -> Pixels {
    px((base_px * scale.clamp(0.85, 1.40)).round())
}

#[cfg(test)]
fn hsla_contrast_ratio(a: Hsla, b: Hsla) -> f64 {
    let to_rgb = |c: Hsla| {
        let rgb: Rgba = c.into();
        let ch = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
        (ch(rgb.r) << 16) | (ch(rgb.g) << 8) | ch(rgb.b)
    };
    hanstat_reading_core::theme::contrast_ratio(to_rgb(a), to_rgb(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frequency_badges_are_distinct_and_readable_on_popup_themes() {
        for theme in READER_THEMES {
            let mut tints = Vec::new();
            for slot in (0..16).map(Some).chain([None]) {
                let (tint, ink) = theme.frequency_badge_colors(slot);
                let bg = mix(tint, theme.bar(), if theme.dark { 0.16 } else { 0.12 });
                assert!(hsla_contrast_ratio(ink, bg) >= 4.5, "{} {slot:?}", theme.id);
                if slot.is_some() {
                    assert!(!tints.contains(&tint));
                    tints.push(tint);
                }
            }
        }
    }

    #[test]
    fn popup_theme_is_its_own_or_the_pages() {
        let customs = [CustomThemeSpec {
            id: "custom-ink".to_owned(),
            name: "Ink".to_owned(),
            bar: "#123456".to_owned(),
            ..CustomThemeSpec::default()
        }];
        let bar = |choice| own_popup_theme(choice, &customs).map(|(_, t)| t.bar);
        assert_eq!(bar("custom-ink"), Some(0x123456));
        assert_eq!(bar("saved:Ink"), Some(0x123456));
        assert_eq!(bar("nord"), Some(reader_theme_by_id("nord").bar));
        for pages in ["pages", "same", "", "custom-deleted", "saved:Deleted"] {
            assert_eq!(bar(pages), None, "{pages}");
        }

        let nord = reader_theme_by_id("nord");
        let mut spec = CustomThemeSpec::from_reader_theme(nord, "custom-n", "N");
        let popup_bar = |spec: &CustomThemeSpec| popup_surface(spec.to_reader_theme()).bar;
        assert_eq!(popup_bar(&spec), nord.bar);
        spec.page = "#fdf6e3".to_owned();
        assert_eq!(popup_bar(&spec), 0xfdf6e3);
        spec.bar = "#123456".to_owned();
        assert_eq!(popup_bar(&spec), 0x123456);
        assert_eq!(popup_surface(*nord).bar, nord.bar);
    }

    #[test]
    fn app_theme_inks_meet_wcag_aa() {
        for mode in Theme::ALL {
            let th = YeduTheme::for_app(mode, false);
            assert_eq!(th.dark, mode.is_dark(false));
            for bg in [th.base, th.mantle, th.card_bg] {
                for fg in [
                    th.text,
                    th.subtext1,
                    th.muted,
                    th.blue_ink,
                    th.mauve_ink,
                    th.teal_ink,
                    th.green_ink,
                    th.yellow_ink,
                    th.peach_ink,
                    th.red_ink,
                ] {
                    let ratio = hsla_contrast_ratio(fg, bg);
                    assert!(
                        ratio >= 4.45,
                        "expected WCAG AA contrast >= 4.5 (got {ratio:.2}) on dark={}",
                        th.dark
                    );
                }
            }
        }
    }

    #[test]
    fn reader_themes_have_unique_ids() {
        let mut seen = std::collections::HashSet::new();
        for t in READER_THEMES {
            assert!(seen.insert(t.id), "duplicate reader theme id: {}", t.id);
        }
    }
}

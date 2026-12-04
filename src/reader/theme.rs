//! The reader's colour themes: the page, the desk around it, the bar and
//! menus, and what the book's own colours become on a dark page.
//!
//! Palettes: Solarized (Ethan Schoonover); Catppuccin 1.8.0 and Rosé Pine as
//! published in their `palette.json`; Ecru from ttsu reader's
//! `theme-option.ts`; Gruvbox, Nord and Tokyo Night from their authors'
//! palettes. Paper and Black are hanstat's own, and Paper (dark) draws on
//! a screenshot of the Furoshiki popup.
//!
//! The theme in use is kept in the egui context, so each window (and each
//! test's context) has its own.

use eframe::egui::{self, Color32, Stroke};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::sync::Arc;

/// Prefix for user-created custom theme ids so they never collide with built-ins.
pub(super) const CUSTOM_PREFIX: &str = "custom-";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Theme {
    /// Saved in the reader's settings.
    pub(super) id: Cow<'static, str>,
    pub(super) name: Cow<'static, str>,
    pub(super) dark: bool,
    /// The sheet of paper.
    pub(super) page: Color32,
    /// Around the pages.
    pub(super) desk: Color32,
    /// The top bar and panels.
    pub(super) bar: Color32,
    /// Body text.
    pub(super) ink: Color32,
    /// Interface text: the title, menus, labels.
    pub(super) text: Color32,
    /// Secondary labels.
    pub(super) subtle: Color32,
    /// Running heads, folios, hints.
    pub(super) muted: Color32,
    /// Links and selection.
    pub(super) accent: Color32,
    /// The word looked up (see-through).
    pub(super) yellow: Color32,
    /// The sentence read aloud (see-through).
    pub(super) cyan: Color32,
    pub(super) red: Color32,
    pub(super) orange: Color32,
    /// Words by status: not in Anki (or unknown), new, learning, young, mature.
    pub(super) words: [Color32; 5],
}

const fn hex(x: u32) -> Color32 {
    Color32::from_rgb((x >> 16) as u8, (x >> 8) as u8, x as u8)
}

/// `page, desk, bar, ink, text, subtle, muted, accent, yellow, cyan, red, orange`, then the
/// words' colours ([`Theme::words`]).
const fn theme(
    id: &'static str,
    name: &'static str,
    dark: bool,
    c: [u32; 12],
    w: [u32; 5],
) -> Theme {
    Theme {
        id: Cow::Borrowed(id),
        name: Cow::Borrowed(name),
        dark,
        page: hex(c[0]),
        desk: hex(c[1]),
        bar: hex(c[2]),
        ink: hex(c[3]),
        text: hex(c[4]),
        subtle: hex(c[5]),
        muted: hex(c[6]),
        accent: hex(c[7]),
        yellow: hex(c[8]),
        cyan: hex(c[9]),
        red: hex(c[10]),
        orange: hex(c[11]),
        words: [hex(w[0]), hex(w[1]), hex(w[2]), hex(w[3]), hex(w[4])],
    }
}

/// Light themes first, then dark; the chooser lists them in this order.
///
/// Published palettes keep their original colours where provided. Paper (dark)
/// extends the screenshot colours for reader and dictionary states.
#[rustfmt::skip]
pub(super) static THEMES: [Theme; 17] = [
    // Solarized: base3 page, base2 desk and bar; base00 body text, base01
    // emphasised (the title, menus), base1 secondary.
    theme("solarized-light", "Solarized Light", false, [
        0xfdf6e3, 0xeee8d5, 0xeee8d5, 0x657b83, 0x586e75, 0x657b83,
        0x93a1a1, 0x268bd2, 0xb58900, 0x2aa198, 0xdc322f, 0xcb4b16,
    ], [0xdc322f, 0x268bd2, 0xb58900, 0x2aa198, 0x859900]),
    // ttsu reader's Ecru: its page everywhere, its 87% black text, 60%
    // black tooltips and 33% black hints (laid over the page), its grey
    // selection for links. It has no other colours: the marks and warnings
    // are Paper's.
    theme("ecru", "Ecru", false, [
        0xf7f6eb, 0xf7f6eb, 0xf7f6eb, 0x20201f, 0x20201f, 0x63625e,
        0xa5a59d, 0x979797, 0xf0b400, 0x2a9d9d, 0xcf222e, 0xbc4c00,
    ], [0xcf222e, 0x1f6feb, 0xf0b400, 0x2a9d9d, 0x1a7f37]),
    // hanstat's own: near-white paper, near-black ink.
    theme("paper", "Paper", false, [
        0xfdfdfc, 0xe6e6e3, 0xf1f1ef, 0x1b1b1b, 0x3a3a3a, 0x5c5c5c,
        0x8c8c8c, 0x1f6feb, 0xf0b400, 0x2a9d9d, 0xcf222e, 0xbc4c00,
    ], [0xcf222e, 0x1f6feb, 0xf0b400, 0x2a9d9d, 0x1a7f37]),
    // Catppuccin: base, crust, mantle, text, text, subtext1, overlay1;
    // blue, yellow, teal, red, peach.
    theme("catppuccin-latte", "Catppuccin Latte", false, [
        0xeff1f5, 0xdce0e8, 0xe6e9ef, 0x4c4f69, 0x4c4f69, 0x5c5f77,
        0x8c8fa1, 0x1e66f5, 0xdf8e1d, 0x179299, 0xd20f39, 0xfe640b,
    ], [0xd20f39, 0x1e66f5, 0xdf8e1d, 0x179299, 0x40a02b]),
    // Rosé Pine Dawn: base page, overlay desk and bar; text, text, subtle,
    // muted; pine, gold, foam, love, rose.
    theme("rose-pine-dawn", "Rosé Pine Dawn", false, [
        0xfaf4ed, 0xf2e9e1, 0xf2e9e1, 0x464261, 0x464261, 0x797593,
        0x9893a5, 0x286983, 0xea9d34, 0x56949f, 0xb4637a, 0xd7827e,
    ], [0xb4637a, 0x907aa9, 0xea9d34, 0x56949f, 0x286983]),
    // Gruvbox light: bg0, bg1, bg0_s, fg1, fg1, fg3, gray; faded blue,
    // neutral yellow and aqua, faded red and orange.
    theme("gruvbox-light", "Gruvbox Light", false, [
        0xfbf1c7, 0xebdbb2, 0xf2e5bc, 0x3c3836, 0x3c3836, 0x665c54,
        0x928374, 0x076678, 0xd79921, 0x689d6a, 0x9d0006, 0xaf3a03,
    ], [0x9d0006, 0x076678, 0xd79921, 0x689d6a, 0x79740e]),
    // Espresso and ivory from the Furoshiki reference, with brass for lookup
    // and muted clay, slate and sage for reader and dictionary states.
    theme("paper-dark", "Paper (dark)", true, [
        0x2c1f1b, 0x211713, 0x3d3324, 0xede6d3, 0xede6d3, 0xc4b8a5,
        0xae9d87, 0xd4ad75, 0xc19753, 0xa9b5a0, 0xd78a80, 0xd3956d,
    ], [0xd78a80, 0x9fb3c1, 0xc19753, 0x8db8ad, 0xb2b988]),
    // Solarized: base03 page, base02 desk and bar; base0 body text, base1
    // emphasised, base01 secondary.
    theme("solarized-dark", "Solarized Dark", true, [
        0x002b36, 0x073642, 0x073642, 0x839496, 0x93a1a1, 0x839496,
        0x586e75, 0x268bd2, 0xb58900, 0x2aa198, 0xdc322f, 0xcb4b16,
    ], [0xdc322f, 0x268bd2, 0xb58900, 0x2aa198, 0x859900]),
    theme("catppuccin-frappe", "Catppuccin Frappé", true, [
        0x303446, 0x232634, 0x292c3c, 0xc6d0f5, 0xc6d0f5, 0xb5bfe2,
        0x838ba7, 0x8caaee, 0xe5c890, 0x81c8be, 0xe78284, 0xef9f76,
    ], [0xe78284, 0x8caaee, 0xe5c890, 0x81c8be, 0xa6d189]),
    theme("catppuccin-macchiato", "Catppuccin Macchiato", true, [
        0x24273a, 0x181926, 0x1e2030, 0xcad3f5, 0xcad3f5, 0xb8c0e0,
        0x8087a2, 0x8aadf4, 0xeed49f, 0x8bd5ca, 0xed8796, 0xf5a97f,
    ], [0xed8796, 0x8aadf4, 0xeed49f, 0x8bd5ca, 0xa6da95]),
    theme("catppuccin-mocha", "Catppuccin Mocha", true, [
        0x1e1e2e, 0x11111b, 0x181825, 0xcdd6f4, 0xcdd6f4, 0xbac2de,
        0x7f849c, 0x89b4fa, 0xf9e2af, 0x94e2d5, 0xf38ba8, 0xfab387,
    ], [0xf38ba8, 0x89b4fa, 0xf9e2af, 0x94e2d5, 0xa6e3a1]),
    // Rosé Pine: base page, surface desk and bar; text, text, subtle,
    // muted; iris, gold, foam, love, rose.
    theme("rose-pine", "Rosé Pine", true, [
        0x191724, 0x1f1d2e, 0x1f1d2e, 0xe0def4, 0xe0def4, 0x908caa,
        0x6e6a86, 0xc4a7e7, 0xf6c177, 0x9ccfd8, 0xeb6f92, 0xebbcba,
    ], [0xeb6f92, 0xc4a7e7, 0xf6c177, 0x9ccfd8, 0x31748f]),
    theme("rose-pine-moon", "Rosé Pine Moon", true, [
        0x232136, 0x2a273f, 0x2a273f, 0xe0def4, 0xe0def4, 0x908caa,
        0x6e6a86, 0xc4a7e7, 0xf6c177, 0x9ccfd8, 0xeb6f92, 0xea9a97,
    ], [0xeb6f92, 0xc4a7e7, 0xf6c177, 0x9ccfd8, 0x3e8fb0]),
    // Gruvbox dark: bg0, bg0_h, bg0_s, fg1, fg1, fg2, gray; bright blue,
    // yellow, aqua, red, orange.
    theme("gruvbox-dark", "Gruvbox Dark", true, [
        0x282828, 0x1d2021, 0x32302f, 0xebdbb2, 0xebdbb2, 0xd5c4a1,
        0x928374, 0x83a598, 0xfabd2f, 0x8ec07c, 0xfb4934, 0xfe8019,
    ], [0xfb4934, 0x83a598, 0xfabd2f, 0x8ec07c, 0xb8bb26]),
    // Nord: nord0 page, nord1 desk and bar; nord4 text, nord5 emphasised,
    // nord3 secondary; nord8, nord13, nord7, nord11, nord12.
    theme("nord", "Nord", true, [
        0x2e3440, 0x3b4252, 0x3b4252, 0xd8dee9, 0xe5e9f0, 0xd8dee9,
        0x4c566a, 0x88c0d0, 0xebcb8b, 0x8fbcbb, 0xbf616a, 0xd08770,
    ], [0xbf616a, 0x5e81ac, 0xebcb8b, 0x8fbcbb, 0xa3be8c]),
    // Tokyo Night (night): bg page, bg_dark desk and bar; fg, fg, fg_dark,
    // comment; blue, yellow, cyan, red, orange.
    theme("tokyo-night", "Tokyo Night", true, [
        0x1a1b26, 0x16161e, 0x16161e, 0xc0caf5, 0xc0caf5, 0xa9b1d6,
        0x565f89, 0x7aa2f7, 0xe0af68, 0x7dcfff, 0xf7768e, 0xff9e64,
    ], [0xf7768e, 0x7aa2f7, 0xe0af68, 0x73daca, 0x9ece6a]),
    // hanstat's own, for OLED screens and dark rooms: black, with grey ink
    // that doesn't glare.
    theme("black", "Black", true, [
        0x000000, 0x000000, 0x111111, 0xbdbdbd, 0xc8c8c8, 0x9e9e9e,
        0x6e6e6e, 0x6ea8fe, 0xe0b000, 0x4fb3b3, 0xff6b6b, 0xff9f43,
    ], [0xff6b6b, 0x6ea8fe, 0xe0b000, 0x4fb3b3, 0x7cc46f]),
];

/// The index of the built-in theme saved as `id` (the first, Solarized Light, if
/// none is: a theme removed in a later release, or a hand-edited file).
pub(super) fn index(id: &str) -> usize {
    THEMES.iter().position(|t| t.id == id).unwrap_or(0)
}

fn key() -> egui::Id {
    egui::Id::unique("reader-theme")
}

fn custom_key() -> egui::Id {
    egui::Id::unique("reader-custom-themes")
}

/// Serializable representation of a user-created custom theme (`custom_themes.json`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct CustomTheme {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) page: String,
    pub(super) desk: String,
    pub(super) bar: String,
    pub(super) ink: String,
    pub(super) text: String,
    pub(super) subtle: String,
    pub(super) muted: String,
    pub(super) accent: String,
    pub(super) yellow: String,
    pub(super) cyan: String,
    pub(super) red: String,
    pub(super) orange: String,
    pub(super) words: [String; 5],
}

pub(super) fn color_to_hex(c: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

pub(super) fn parse_hex(s: &str) -> Option<Color32> {
    let s = s.trim().strip_prefix('#').unwrap_or(s.trim());
    if s.len() != 6 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let v = u32::from_str_radix(s, 16).ok()?;
    Some(hex(v))
}

impl CustomTheme {
    pub(super) fn from_theme(t: &Theme) -> Self {
        CustomTheme {
            id: t.id.clone().into_owned(),
            name: t.name.clone().into_owned(),
            page: color_to_hex(t.page),
            desk: color_to_hex(t.desk),
            bar: color_to_hex(t.bar),
            ink: color_to_hex(t.ink),
            text: color_to_hex(t.text),
            subtle: color_to_hex(t.subtle),
            muted: color_to_hex(t.muted),
            accent: color_to_hex(t.accent),
            yellow: color_to_hex(t.yellow),
            cyan: color_to_hex(t.cyan),
            red: color_to_hex(t.red),
            orange: color_to_hex(t.orange),
            words: t.words.map(color_to_hex),
        }
    }

    pub(super) fn to_theme(&self) -> Theme {
        let fb = &THEMES[0];
        let c = |s: &str, def: Color32| parse_hex(s).unwrap_or(def);
        let page = c(&self.page, fb.page);
        let id = if self.id.starts_with(CUSTOM_PREFIX) {
            self.id.clone()
        } else {
            format!("{CUSTOM_PREFIX}{}", self.id)
        };
        let name = if self.name.trim().is_empty() {
            "Custom".to_owned()
        } else {
            self.name.clone()
        };
        Theme {
            id: Cow::Owned(id),
            name: Cow::Owned(name),
            dark: luminance(page) < 0.2,
            page,
            desk: c(&self.desk, fb.desk),
            bar: c(&self.bar, fb.bar),
            ink: c(&self.ink, fb.ink),
            text: c(&self.text, fb.text),
            subtle: c(&self.subtle, fb.subtle),
            muted: c(&self.muted, fb.muted),
            accent: c(&self.accent, fb.accent),
            yellow: c(&self.yellow, fb.yellow),
            cyan: c(&self.cyan, fb.cyan),
            red: c(&self.red, fb.red),
            orange: c(&self.orange, fb.orange),
            words: [
                c(&self.words[0], fb.words[0]),
                c(&self.words[1], fb.words[1]),
                c(&self.words[2], fb.words[2]),
                c(&self.words[3], fb.words[3]),
                c(&self.words[4], fb.words[4]),
            ],
        }
    }
}

fn custom_themes_path() -> std::path::PathBuf {
    hanstat::models::app_dir().join("custom_themes.json")
}

/// All saved custom themes, cached in `ctx` (loaded from `custom_themes.json`
/// on first use in non-test builds; empty by default in tests).
pub(super) fn custom_themes(ctx: &egui::Context) -> Arc<Vec<Theme>> {
    if let Some(list) = ctx.data(|d| d.get_temp::<Arc<Vec<Theme>>>(custom_key())) {
        return list;
    }
    #[cfg(not(test))]
    let loaded: Vec<Theme> = hanstat::saver::load_json::<Vec<CustomTheme>>(&custom_themes_path())
        .unwrap_or_default()
        .iter()
        .map(CustomTheme::to_theme)
        .collect();
    #[cfg(test)]
    let loaded: Vec<Theme> = Vec::new();
    let list = Arc::new(loaded);
    ctx.data_mut(|d| d.insert_temp(custom_key(), list.clone()));
    list
}

/// Replace the custom themes cached in `ctx` and (when `persist` is true) write
/// them to `custom_themes.json`.
pub(super) fn save_custom_themes(
    ctx: &egui::Context,
    themes: Vec<Theme>,
    persist: bool,
) -> Result<(), String> {
    let serialized: Vec<CustomTheme> = themes.iter().map(CustomTheme::from_theme).collect();
    ctx.data_mut(|d| d.insert_temp(custom_key(), Arc::new(themes)));
    if persist {
        hanstat::saver::write(
            &custom_themes_path(),
            serde_json::to_vec_pretty(&serialized).unwrap(),
        )?;
    }
    Ok(())
}

/// Generate a unique custom theme id from `name`.
pub(super) fn make_custom_id(existing: &[Theme], name: &str) -> String {
    let mut slug = String::new();
    let mut prev_dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !slug.is_empty() && !prev_dash {
            slug.push('-');
            prev_dash = true;
        }
    }
    let slug = slug.trim_matches('-');
    let base = if slug.is_empty() {
        format!("{CUSTOM_PREFIX}theme")
    } else {
        format!("{CUSTOM_PREFIX}{slug}")
    };
    if !existing.iter().any(|t| t.id == base) {
        return base;
    }
    for n in 2.. {
        let cand = format!("{base}-{n}");
        if !existing.iter().any(|t| t.id == cand) {
            return cand;
        }
    }
    unreachable!()
}

/// Find a built-in or custom theme by `id`.
pub(super) fn find(ctx: &egui::Context, id: &str) -> Option<Theme> {
    if let Some(t) = THEMES.iter().find(|t| t.id == id) {
        return Some(t.clone());
    }
    custom_themes(ctx).iter().find(|t| t.id == id).cloned()
}

/// Resolve `id` to a built-in or custom theme, falling back to Solarized Light.
pub(super) fn resolve(ctx: &egui::Context, id: &str) -> Theme {
    find(ctx, id).unwrap_or_else(|| THEMES[0].clone())
}

/// The theme in use in `ctx`.
pub(super) fn get(ctx: &egui::Context) -> Arc<Theme> {
    ctx.data(|d| d.get_temp::<Arc<Theme>>(key()))
        .unwrap_or_else(|| Arc::new(THEMES[0].clone()))
}

/// Use `t` in `ctx`.
pub(super) fn set_theme(ctx: &egui::Context, t: Theme) {
    ctx.data_mut(|d| d.insert_temp(key(), Arc::new(t)));
}

/// `fg` laid over `bg` at `a`, as an opaque colour.
pub(super) fn mix(fg: Color32, bg: Color32, a: f32) -> Color32 {
    let m = |f: u8, b: u8| (f as f32 * a + b as f32 * (1.0 - a)).round() as u8;
    Color32::from_rgb(m(fg.r(), bg.r()), m(fg.g(), bg.g()), m(fg.b(), bg.b()))
}

fn luminance(c: Color32) -> f32 {
    let lin = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
}

/// WCAG contrast ratio of two opaque colours.
fn contrast(a: Color32, b: Color32) -> f32 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// Alpha-composite `fg` over opaque `bg`.
pub(super) fn over(fg: Color32, bg: Color32) -> Color32 {
    let [r, g, b, a] = fg.to_srgba_unmultiplied();
    if a == 255 {
        return Color32::from_rgb(r, g, b);
    }
    if a == 0 {
        return bg;
    }
    mix(Color32::from_rgb(r, g, b), bg, a as f32 / 255.0)
}

fn to_hsl(c: Color32) -> (f32, f32, f32) {
    let [r, g, b, _] = c.to_srgba_unmultiplied();
    let [r, g, b] = [r, g, b].map(|v| v as f32 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let d = max - min;
    if d == 0.0 {
        (0.0, 0.0, l)
    } else {
        let s = d / (1.0 - (2.0 * l - 1.0).abs());
        let h = if max == r {
            ((g - b) / d).rem_euclid(6.0)
        } else if max == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        };
        (h * 60.0, s, l)
    }
}

fn from_hsl(h: f32, s: f32, l: f32, a: u8) -> Color32 {
    let c2 = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c2 * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = l - c2 / 2.0;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c2, x, 0.0),
        1 => (x, c2, 0.0),
        2 => (0.0, c2, x),
        3 => (0.0, x, c2),
        4 => (x, 0.0, c2),
        _ => (c2, 0.0, x),
    };
    let to = |v: f32| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_unmultiplied(to(r), to(g), to(b), a)
}

/// The colour with its HSL lightness turned over (hue, saturation and alpha
/// kept): a book's dark blue becomes a light blue, a pale grey box a dark one.
fn flip(c: Color32) -> Color32 {
    let a = c.to_srgba_unmultiplied()[3];
    let (h, s, l) = to_hsl(c);
    from_hsl(h, s, 1.0 - l, a)
}

/// Adjust `c`'s HSL lightness just enough to meet `min_contrast` against
/// opaque `bg` (preserving hue, saturation and alpha). Works for both dark
/// and light surfaces.
pub(super) fn readable(c: Color32, bg: Color32, min_contrast: f32) -> Color32 {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    if a == 0 {
        return c;
    }
    let opaque = Color32::from_rgb(r, g, b);
    if contrast(opaque, bg) >= min_contrast {
        return c;
    }
    let (h, s, l) = to_hsl(c);
    let target = if luminance(bg) < 0.2 { 1.0 } else { 0.0 };
    let end = from_hsl(h, s, target, 255);
    if contrast(end, bg) <= contrast(opaque, bg) {
        return c;
    }
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..10 {
        let mid = (lo + hi) * 0.5;
        let cand = from_hsl(h, s, l + (target - l) * mid, 255);
        if contrast(cand, bg) >= min_contrast {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    from_hsl(h, s, l + (target - l) * hi, a)
}

/// A book's text colour, readable on `page`: on a dark page, colours that
/// would be hard to read there (the book's dark grey or navy) turn light.
pub(super) fn book_text(c: Color32, page: Color32, dark: bool) -> Color32 {
    if !dark || c.a() == 0 {
        return c;
    }
    let opaque = Color32::from_rgb(c.r(), c.g(), c.b());
    let before = contrast(opaque, page);
    if before >= 3.0 || contrast(flip(opaque), page) <= before {
        c
    } else {
        flip(c)
    }
}

/// A book's background: on a dark page, light boxes turn dark.
pub(super) fn book_fill(c: Color32, dark: bool) -> Color32 {
    if dark { flip(c) } else { c }
}

impl Theme {
    /// The word looked up.
    /// A search match on the page (see-through).
    pub(super) fn search_hit(&self) -> Color32 {
        self.orange
            .gamma_multiply(if self.dark { 0.32 } else { 0.38 })
    }

    pub(super) fn highlight(&self) -> Color32 {
        let [r, g, b, _] = self.yellow.to_array();
        Color32::from_rgba_unmultiplied(r, g, b, if self.dark { 80 } else { 96 })
    }

    /// The sentence read aloud.
    pub(super) fn reading(&self) -> Color32 {
        let [r, g, b, _] = self.cyan.to_array();
        Color32::from_rgba_unmultiplied(r, g, b, if self.dark { 60 } else { 56 })
    }

    /// A word of status `i` ([`Theme::words`]): its underline.
    pub(super) fn word_line(&self, i: usize) -> Color32 {
        self.words[i]
    }

    /// Its background (see-through, the page's ink stays readable on it).
    pub(super) fn word_fill(&self, i: usize) -> Color32 {
        let [r, g, b, _] = self.words[i].to_array();
        Color32::from_rgba_unmultiplied(r, g, b, if self.dark { 72 } else { 64 })
    }

    /// The shade toward a spread's fold, at full strength.
    pub(super) fn fold(&self) -> (Color32, f32) {
        if self.dark {
            (Color32::BLACK, 40.0)
        } else {
            (mix(self.ink, self.desk, 0.35), 16.0)
        }
    }

    /// The bar, menus and windows while the reader is open.
    pub(super) fn visuals(&self) -> egui::Visuals {
        let mut v = if self.dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        let toward = |a| mix(self.text, self.bar, a);
        let (fill, hover, active) = if self.dark {
            (toward(0.09), toward(0.15), toward(0.22))
        } else {
            (toward(0.06), toward(0.11), toward(0.17))
        };
        v.panel_fill = self.bar;
        v.window_fill = self.page;
        v.extreme_bg_color = if self.dark { self.desk } else { self.page };
        v.faint_bg_color = mix(self.bar, self.page, 0.5);
        v.code_bg_color = self.bar;
        v.hyperlink_color = self.accent;
        v.override_text_color = Some(self.text);
        v.weak_text_color = Some(self.subtle);
        v.warn_fg_color = self.orange;
        v.error_fg_color = self.red;
        v.window_stroke = Stroke::new(1.0, toward(0.14));
        let [r, g, b, _] = self.accent.to_array();
        v.selection.bg_fill =
            Color32::from_rgba_unmultiplied(r, g, b, if self.dark { 110 } else { 90 });
        v.selection.stroke = Stroke::new(1.0, self.accent);
        v.widgets.noninteractive.bg_fill = self.page;
        v.widgets.noninteractive.weak_bg_fill = self.page;
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, mix(self.text, self.page, 0.12));
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, self.text);
        for (w, c) in [
            (&mut v.widgets.inactive, fill),
            (&mut v.widgets.hovered, hover),
            (&mut v.widgets.active, active),
            (&mut v.widgets.open, hover),
        ] {
            w.bg_fill = c;
            w.weak_bg_fill = c;
            w.bg_stroke = Stroke::NONE;
            w.fg_stroke = Stroke::new(1.0, self.ink);
        }
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, self.muted);
        v
    }
}

/// One theme in the chooser: a strip of its page with its name in its ink,
/// and dots of its link, highlight and read-aloud colours.
pub(super) fn swatch(ui: &mut egui::Ui, t: &Theme, selected: bool) -> egui::Response {
    swatch_as(ui, t, &t.name, selected)
}

/// [`swatch`] with another name on it.
pub(super) fn swatch_as(
    ui: &mut egui::Ui,
    t: &Theme,
    name: &str,
    selected: bool,
) -> egui::Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 30.0), egui::Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), selected, name)
    });
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let r = rect.shrink2(egui::vec2(1.0, 2.0));
        p.rect_filled(r, 5.0, t.page);
        let outline = if selected {
            Stroke::new(2.0, t.accent)
        } else if resp.hovered() {
            Stroke::new(1.5, t.muted)
        } else {
            Stroke::new(1.0, mix(t.ink, t.page, 0.15))
        };
        p.rect_stroke(r, 5.0, outline, egui::StrokeKind::Inside);
        let max_text_w = (r.width() - 62.0).max(20.0);
        let mut job = egui::text::LayoutJob::simple_singleline(
            name.to_owned(),
            egui::FontId::proportional(14.0),
            t.ink,
        );
        job.wrap.max_width = max_text_w;
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        p.galley(
            egui::pos2(r.left() + 10.0, r.center().y - galley.size().y * 0.5),
            galley,
            t.ink,
        );
        for (k, c) in [t.accent, t.yellow, t.cyan].into_iter().enumerate() {
            p.circle_filled(
                r.right_center() - egui::vec2(38.0 - 13.0 * k as f32, 0.0),
                4.5,
                c,
            );
        }
    }
    resp
}

/// A theme list's column width.
pub(super) const THEME_COLUMN: f32 = 210.0;

/// The themes to choose from, each shown in its own colours, light and dark
/// side by side (plus a Custom section below when the user has saved any).
/// Returns the clicked theme's id (and closes the list); `items` gets each
/// built-in entry's rect, its index and whether it is in full view.
pub(super) fn theme_columns(
    ui: &mut egui::Ui,
    current_id: Option<&str>,
    #[cfg(test)] items: &mut Vec<(egui::Rect, usize, bool)>,
) -> Option<String> {
    let muted = ui.visuals().weak_text_color();
    let mut chosen: Option<String> = None;
    ui.horizontal_top(|ui| {
        for dark in [false, true] {
            ui.vertical(|ui| {
                ui.set_width(THEME_COLUMN);
                ui.label(
                    egui::RichText::new(if dark { "Dark" } else { "Light" })
                        .size(12.0)
                        .color(muted),
                );
                for (i, t) in THEMES.iter().enumerate().filter(|(_, t)| t.dark == dark) {
                    let r = swatch(ui, t, current_id == Some(t.id.as_ref()));
                    if r.clicked() {
                        chosen = Some(t.id.clone().into_owned());
                        ui.close();
                    }
                    #[cfg(test)]
                    items.push((r.rect, i, ui.clip_rect().contains_rect(r.rect)));
                    #[cfg(not(test))]
                    let _ = i;
                }
            });
        }
    });
    let custom = custom_themes(ui.ctx());
    if !custom.is_empty() {
        ui.add_space(6.0);
        ui.label(egui::RichText::new("Custom").size(12.0).color(muted));
        let col_w = THEME_COLUMN;
        for chunk in custom.chunks(2) {
            ui.horizontal(|ui| {
                for t in chunk {
                    ui.allocate_ui(egui::vec2(col_w, 30.0), |ui| {
                        let r = swatch(ui, t, current_id == Some(t.id.as_ref()));
                        if r.clicked() {
                            chosen = Some(t.id.clone().into_owned());
                            ui.close();
                        }
                    });
                }
            });
        }
    }
    chosen
}

/// Interactive window for creating, editing, and deleting custom reader themes.
pub(super) struct ThemeEditor {
    /// Existing custom theme id being edited, or `None` when creating a new one.
    editing_id: Option<String>,
    /// The reader's active theme id before opening the editor (restored on cancel).
    pub(super) original_theme_id: String,
    /// Editable name.
    name: String,
    /// Draft colors being edited.
    draft: Theme,
    /// Hex text buffers for the 12 main colors + 5 word-mark colors.
    hex_bufs: [String; 17],
    confirm_delete: bool,
    error: Option<String>,
}

pub(super) enum EditorAction {
    /// Preview the draft theme live on the reader.
    Preview(Theme),
    /// Save the custom theme and select it.
    Saved(Theme),
    /// A custom theme was deleted; if it was active, switch to the given fallback id.
    Deleted { deleted_id: String },
    /// Editor closed without saving: restore `original_theme_id`.
    Cancelled,
}

impl ThemeEditor {
    pub(super) fn new(ctx: &egui::Context, active_id: &str) -> Self {
        let active = resolve(ctx, active_id);
        let custom = custom_themes(ctx);
        if let Some(existing) = custom.iter().find(|t| t.id == active_id) {
            Self::from_existing(existing.clone(), active_id.to_owned())
        } else {
            Self::new_from_base(&active, active_id.to_owned())
        }
    }

    pub(super) fn new_from_base(base: &Theme, original_theme_id: String) -> Self {
        let mut draft = base.clone();
        draft.id = Cow::Owned(String::new());
        draft.name = Cow::Owned(format!("{} (Custom)", base.name));
        let hex_bufs = Self::bufs_from(&draft);
        ThemeEditor {
            editing_id: None,
            original_theme_id,
            name: draft.name.clone().into_owned(),
            draft,
            hex_bufs,
            confirm_delete: false,
            error: None,
        }
    }

    fn from_existing(t: Theme, original_theme_id: String) -> Self {
        let editing_id = Some(t.id.clone().into_owned());
        let name = t.name.clone().into_owned();
        let hex_bufs = Self::bufs_from(&t);
        ThemeEditor {
            editing_id,
            original_theme_id,
            name,
            draft: t,
            hex_bufs,
            confirm_delete: false,
            error: None,
        }
    }

    fn bufs_from(t: &Theme) -> [String; 17] {
        [
            color_to_hex(t.page),
            color_to_hex(t.desk),
            color_to_hex(t.bar),
            color_to_hex(t.ink),
            color_to_hex(t.text),
            color_to_hex(t.subtle),
            color_to_hex(t.muted),
            color_to_hex(t.accent),
            color_to_hex(t.yellow),
            color_to_hex(t.cyan),
            color_to_hex(t.orange),
            color_to_hex(t.red),
            color_to_hex(t.words[0]),
            color_to_hex(t.words[1]),
            color_to_hex(t.words[2]),
            color_to_hex(t.words[3]),
            color_to_hex(t.words[4]),
        ]
    }

    fn color_slot_mut(&mut self, i: usize) -> &mut Color32 {
        match i {
            0 => &mut self.draft.page,
            1 => &mut self.draft.desk,
            2 => &mut self.draft.bar,
            3 => &mut self.draft.ink,
            4 => &mut self.draft.text,
            5 => &mut self.draft.subtle,
            6 => &mut self.draft.muted,
            7 => &mut self.draft.accent,
            8 => &mut self.draft.yellow,
            9 => &mut self.draft.cyan,
            10 => &mut self.draft.orange,
            11 => &mut self.draft.red,
            12..=16 => &mut self.draft.words[i - 12],
            _ => unreachable!(),
        }
    }

    fn color_row(&mut self, ui: &mut egui::Ui, idx: usize, label: &str, hover: &str) -> bool {
        let mut changed = false;
        ui.label(label).on_hover_text(hover);
        ui.horizontal(|ui| {
            let slot = self.color_slot_mut(idx);
            let mut rgb = [slot.r(), slot.g(), slot.b()];
            if ui.color_edit_button_srgb(&mut rgb).changed() {
                let c = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                *slot = c;
                self.hex_bufs[idx] = color_to_hex(c);
                changed = true;
            }
            let r = ui.add(
                egui::TextEdit::singleline(&mut self.hex_bufs[idx])
                    .desired_width(76.0)
                    .font(egui::TextStyle::Monospace),
            );
            if r.changed()
                && let Some(c) = parse_hex(&self.hex_bufs[idx])
            {
                *self.color_slot_mut(idx) = c;
                changed = true;
            }
            if r.lost_focus() {
                let c = *self.color_slot_mut(idx);
                self.hex_bufs[idx] = color_to_hex(c);
            }
        });
        ui.end_row();
        changed
    }

    /// Draw the Custom themes window. Returns `(keep_open, optional_action)`.
    pub(super) fn ui(
        &mut self,
        ctx: &egui::Context,
        persist: bool,
    ) -> (bool, Option<EditorAction>) {
        let mut open = true;
        let mut close_win = false;
        let mut action: Option<EditorAction> = None;
        let mut color_changed = false;
        let custom = custom_themes(ctx);
        let bounds = crate::palette::popup_bounds(ctx);
        let max_inner = crate::palette::popup_max_inner(ctx, bounds);
        crate::palette::popup_window(ctx, "Custom themes")
            .id(egui::Id::unique("reader-custom-theme-editor"))
            .open(&mut open)
            .collapsible(false)
            .default_width(440.0_f32.min(max_inner.x))
            .default_height((max_inner.y * 0.85).min(600.0))
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(bounds.center())
            .show(ctx, |ui| {
                // Saved custom themes bar + "+ New" button.
                ui.horizontal_wrapped(|ui| {
                    ui.label("Theme");
                    let selected_label = self
                        .editing_id
                        .as_deref()
                        .and_then(|id| custom.iter().find(|t| t.id == id))
                        .map_or("New theme", |t| t.name.as_ref());
                    egui::ComboBox::from_id_salt("custom-theme-select")
                        .selected_text(selected_label)
                        .width(180.0)
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(self.editing_id.is_none(), "+ New theme")
                                .clicked()
                            {
                                let base = resolve(ctx, &self.original_theme_id);
                                *self = Self::new_from_base(&base, self.original_theme_id.clone());
                                color_changed = true;
                            }
                            if !custom.is_empty() {
                                ui.separator();
                            }
                            for t in custom.iter() {
                                let sel = self.editing_id.as_deref() == Some(t.id.as_ref());
                                if ui.selectable_label(sel, t.name.as_ref()).clicked() {
                                    *self = Self::from_existing(
                                        t.clone(),
                                        self.original_theme_id.clone(),
                                    );
                                    color_changed = true;
                                }
                            }
                        });
                    if ui
                        .button("+ New")
                        .on_hover_text(
                            "Create a new custom theme starting from the current colours",
                        )
                        .clicked()
                    {
                        let base = self.draft.clone();
                        *self = Self::new_from_base(&base, self.original_theme_id.clone());
                        color_changed = true;
                    }
                    // Copy colours from any built-in or saved custom theme.
                    let mut copy_from: Option<Theme> = None;
                    egui::ComboBox::from_id_salt("custom-theme-copy-from")
                        .selected_text("Copy from…")
                        .width(110.0)
                        .show_ui(ui, |ui| {
                            for t in &THEMES {
                                if ui.selectable_label(false, t.name.as_ref()).clicked() {
                                    copy_from = Some(t.clone());
                                }
                            }
                            if !custom.is_empty() {
                                ui.separator();
                                for t in custom.iter() {
                                    if ui.selectable_label(false, t.name.as_ref()).clicked() {
                                        copy_from = Some(t.clone());
                                    }
                                }
                            }
                        });
                    if let Some(src) = copy_from {
                        let keep_id = self.draft.id.clone();
                        self.draft = src;
                        self.draft.id = keep_id;
                        self.draft.name = Cow::Owned(self.name.clone());
                        self.hex_bufs = Self::bufs_from(&self.draft);
                        color_changed = true;
                    }
                });
                ui.add_space(6.0);

                // Name + live preview swatch.
                ui.horizontal(|ui| {
                    ui.label("Name");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.name)
                            .desired_width(220.0)
                            .hint_text("My theme"),
                    );
                    let mode_label = if self.draft.dark { "Dark" } else { "Light" };
                    ui.label(
                        egui::RichText::new(mode_label)
                            .size(12.0)
                            .color(ui.visuals().weak_text_color()),
                    )
                    .on_hover_text("Detected automatically from the page background brightness");
                });
                ui.add_space(4.0);
                let preview_name = if self.name.trim().is_empty() {
                    "Untitled"
                } else {
                    self.name.trim()
                };
                let _ = swatch_as(ui, &self.draft, preview_name, true);
                ui.add_space(6.0);

                let scroll_h = (ui.available_height() - 42.0).max(120.0);
                egui::ScrollArea::vertical()
                    .id_salt("custom-theme-colors-scroll")
                    .max_height(scroll_h)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        egui::Grid::new("custom-theme-main-colors")
                            .num_columns(2)
                            .spacing([12.0, 6.0])
                            .show(ui, |ui| {
                                color_changed |=
                                    self.color_row(ui, 0, "Page", "Background of the reading page");
                                color_changed |=
                                    self.color_row(ui, 1, "Desk", "Background around the pages");
                                color_changed |=
                                    self.color_row(ui, 2, "Bar & panels", "Top bar and menus");
                                color_changed |=
                                    self.color_row(ui, 3, "Body text", "Main book text colour");
                                color_changed |=
                                    self.color_row(ui, 4, "UI text", "Titles, menus and labels");
                                color_changed |= self.color_row(
                                    ui,
                                    5,
                                    "Secondary text",
                                    "Secondary labels and subheadings",
                                );
                                color_changed |= self.color_row(
                                    ui,
                                    6,
                                    "Muted text",
                                    "Running heads, page numbers and hints",
                                );
                                color_changed |= self.color_row(
                                    ui,
                                    7,
                                    "Accent",
                                    "Links, selections and progress bar",
                                );
                            });
                        ui.add_space(6.0);
                        egui::CollapsingHeader::new("Highlights & word marks")
                            .id_salt("custom-theme-extra-colors")
                            .show(ui, |ui| {
                                egui::Grid::new("custom-theme-extra-grid")
                                    .num_columns(2)
                                    .spacing([12.0, 6.0])
                                    .show(ui, |ui| {
                                        color_changed |= self.color_row(
                                            ui,
                                            8,
                                            "Lookup highlight",
                                            "Highlight behind a looked-up word",
                                        );
                                        color_changed |= self.color_row(
                                            ui,
                                            9,
                                            "Read aloud",
                                            "Highlight behind the sentence read aloud",
                                        );
                                        color_changed |= self.color_row(
                                            ui,
                                            10,
                                            "Search match",
                                            "Highlight behind a search hit",
                                        );
                                        color_changed |= self.color_row(
                                            ui,
                                            11,
                                            "Warning / error",
                                            "Errors and warning indicators",
                                        );
                                        color_changed |= self.color_row(
                                            ui,
                                            12,
                                            "Word: unknown",
                                            "Words not in Anki / unknown",
                                        );
                                        color_changed |= self.color_row(
                                            ui,
                                            13,
                                            "Word: new",
                                            "New words in Anki",
                                        );
                                        color_changed |= self.color_row(
                                            ui,
                                            14,
                                            "Word: learning",
                                            "Words being learned in Anki",
                                        );
                                        color_changed |= self.color_row(
                                            ui,
                                            15,
                                            "Word: young",
                                            "Young words in Anki",
                                        );
                                        color_changed |= self.color_row(
                                            ui,
                                            16,
                                            "Word: mature",
                                            "Mature words in Anki",
                                        );
                                    });
                            });
                    });

                if let Some(err) = &self.error {
                    ui.colored_label(ui.visuals().error_fg_color, err);
                }

                ui.separator();
                ui.horizontal(|ui| {
                    let trimmed = self.name.trim();
                    let can_save = !trimmed.is_empty();
                    if ui
                        .add_enabled(can_save, egui::Button::new("Save & apply"))
                        .on_disabled_hover_text("Enter a name for the theme")
                        .clicked()
                    {
                        let mut list = (*custom).clone();
                        let id = self
                            .editing_id
                            .clone()
                            .unwrap_or_else(|| make_custom_id(&list, trimmed));
                        let mut saved = self.draft.clone();
                        saved.id = Cow::Owned(id.clone());
                        saved.name = Cow::Owned(trimmed.to_owned());
                        saved.dark = luminance(saved.page) < 0.2;
                        if let Some(slot) = list.iter_mut().find(|t| t.id == id) {
                            *slot = saved.clone();
                        } else {
                            list.push(saved.clone());
                        }
                        match save_custom_themes(ctx, list, persist) {
                            Ok(()) => {
                                self.editing_id = Some(id.clone());
                                self.original_theme_id = id;
                                self.error = None;
                                action = Some(EditorAction::Saved(saved));
                                close_win = true;
                            }
                            Err(e) => self.error = Some(e),
                        }
                    }
                    if ui.button("Cancel").clicked() {
                        close_win = true;
                        action = Some(EditorAction::Cancelled);
                    }
                    if let Some(del_id) = self.editing_id.clone() {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if self.confirm_delete {
                                if ui.button("Keep").clicked() {
                                    self.confirm_delete = false;
                                }
                                if ui
                                    .button(
                                        egui::RichText::new("Confirm delete")
                                            .color(ui.visuals().error_fg_color),
                                    )
                                    .clicked()
                                {
                                    let mut list = (*custom).clone();
                                    list.retain(|t| t.id != del_id);
                                    match save_custom_themes(ctx, list, persist) {
                                        Ok(()) => {
                                            self.confirm_delete = false;
                                            action =
                                                Some(EditorAction::Deleted { deleted_id: del_id });
                                            close_win = true;
                                        }
                                        Err(e) => self.error = Some(e),
                                    }
                                }
                            } else if ui
                                .button(
                                    egui::RichText::new("Delete")
                                        .color(ui.visuals().error_fg_color),
                                )
                                .clicked()
                            {
                                self.confirm_delete = true;
                            }
                        });
                    }
                });
            });

        if close_win {
            open = false;
        }

        if color_changed {
            self.draft.dark = luminance(self.draft.page) < 0.2;
            self.draft.name = Cow::Owned(self.name.clone());
            if action.is_none() {
                action = Some(EditorAction::Preview(self.draft.clone()));
            }
        }
        if !open && action.is_none() {
            action = Some(EditorAction::Cancelled);
        }
        (open, action)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_known() {
        for (i, t) in THEMES.iter().enumerate() {
            assert_eq!(index(&t.id), i, "{} listed twice", t.id);
        }
        assert_eq!(index("no-such-theme"), 0);
        assert_eq!(THEMES[0].id, "solarized-light", "the default stays first");
        let darks: Vec<bool> = THEMES.iter().map(|t| t.dark).collect();
        assert!(darks.is_sorted(), "light themes before dark ones");
    }

    #[test]
    fn dark_flag_matches_the_page() {
        for t in &THEMES {
            assert_eq!(t.dark, luminance(t.page) < 0.2, "{}", t.id);
        }
    }

    #[test]
    fn custom_theme_hex_and_roundtrip() {
        assert_eq!(parse_hex("#fdf6e3"), Some(hex(0xfdf6e3)));
        assert_eq!(parse_hex("002B36"), Some(hex(0x002b36)));
        assert_eq!(parse_hex("#12345"), None);
        assert_eq!(parse_hex("zzzzzz"), None);

        let mut base = THEMES[index("catppuccin-mocha")].clone();
        base.id = Cow::Owned("custom-midnight".into());
        base.name = Cow::Owned("Midnight Ink".into());
        let saved = CustomTheme::from_theme(&base);
        let json = serde_json::to_string(&saved).unwrap();
        let back: CustomTheme = serde_json::from_str(&json).unwrap();
        let theme = back.to_theme();
        assert_eq!(theme, base);
        assert!(theme.dark);

        let ctx = egui::Context::default();
        save_custom_themes(&ctx, vec![theme.clone()], false).unwrap();
        assert_eq!(find(&ctx, "custom-midnight").as_ref(), Some(&theme));
        assert_eq!(resolve(&ctx, "custom-midnight"), theme);
        assert_eq!(resolve(&ctx, "missing"), THEMES[0]);

        let id1 = make_custom_id(std::slice::from_ref(&theme), "Midnight");
        assert_eq!(id1, "custom-midnight-2");
        let id2 = make_custom_id(std::slice::from_ref(&theme), "夜读");
        assert_eq!(id2, "custom-theme");
    }

    #[test]
    fn flip_turns_lightness_over() {
        assert_eq!(flip(Color32::BLACK), Color32::WHITE);
        assert_eq!(flip(Color32::WHITE), Color32::BLACK);
        assert_eq!(flip(hex(0xeeeeee)), hex(0x111111));
        // Navy becomes a light blue of the same hue.
        let navy = flip(hex(0x000080));
        assert!(
            navy.b() > 200 && navy.r() == navy.g() && navy.r() > 100,
            "{navy:?}"
        );
        // Alpha is kept.
        assert_eq!(flip(Color32::from_rgba_unmultiplied(0, 0, 0, 128)).a(), 128);
    }

    #[test]
    fn book_colours_on_dark_pages() {
        let mocha = &THEMES[index("catppuccin-mocha")];
        let latte = &THEMES[index("catppuccin-latte")];
        let navy = hex(0x000080);
        assert_eq!(
            book_text(navy, latte.page, latte.dark),
            navy,
            "light pages keep the book's colours"
        );
        assert!(contrast(book_text(navy, mocha.page, mocha.dark), mocha.page) >= 4.5);
        let red = hex(0xff4040);
        assert_eq!(
            book_text(red, mocha.page, mocha.dark),
            red,
            "readable colours stay"
        );
        assert!(luminance(book_fill(hex(0xeeeeee), mocha.dark)) < 0.02);
        // readable() ensures contrast on both dark and light surfaces.
        let dim_blue = hex(0x257de4);
        assert!(contrast(readable(dim_blue, mocha.page, 4.0), mocha.page) >= 3.9);
        let pale_yellow = hex(0xddcd4b);
        assert!(contrast(readable(pale_yellow, latte.page, 4.0), latte.page) >= 3.9);
    }
}

//! Canonical reader colour themes, app palettes, custom theme schema, WCAG
//! contrast helpers, golden-angle frequency badge colours, and EPUB dark-mode
//! contrast flipping (`BookColors`), shared by desktop and Android.
//!
//! Palette colours (Solarized, Catppuccin, Rosé Pine, Ecru, Gruvbox, Nord,
//! Tokyo Night…) are stored as published and never altered for contrast.

/// One of the built-in reader themes (or a resolved custom theme).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReaderTheme {
    pub id: &'static str,
    pub name: &'static str,
    pub dark: bool,
    pub page: u32,
    pub desk: u32,
    pub bar: u32,
    pub ink: u32,
    pub text: u32,
    pub subtle: u32,
    pub muted: u32,
    pub accent: u32,
    pub yellow: u32,
    pub cyan: u32,
    pub red: u32,
    pub orange: u32,
    pub words: [u32; 5],
}

const fn make_theme(
    id: &'static str,
    name: &'static str,
    dark: bool,
    c: [u32; 12],
    words: [u32; 5],
) -> ReaderTheme {
    ReaderTheme {
        id,
        name,
        dark,
        page: c[0],
        desk: c[1],
        bar: c[2],
        ink: c[3],
        text: c[4],
        subtle: c[5],
        muted: c[6],
        accent: c[7],
        yellow: c[8],
        cyan: c[9],
        red: c[10],
        orange: c[11],
        words,
    }
}

/// App palettes that share paper, typography and semantic colours with the
/// reader. Both front ends consume these same sRGB values.
pub struct YeduPalette {
    pub reader: ReaderTheme,
    pub surface: u32,
    pub border: u32,
    pub accent_ink: u32,
    pub on_accent: u32,
    pub gradient_end: u32,
    pub teal_ink: u32,
    pub peach_ink: u32,
    pub yellow_ink: u32,
}

pub const YEDU_DAY: YeduPalette = YeduPalette {
    reader: ReaderTheme {
        id: "yedu-day",
        name: "Yedu Day",
        dark: false,
        page: 0xfcfbff,
        desk: 0xe5e1f2,
        bar: 0xf1eff9,
        ink: 0x292540,
        text: 0x292540,
        subtle: 0x4a4560,
        muted: 0x68617f,
        accent: 0x6843ab,
        yellow: 0xd59829,
        cyan: 0x258880,
        red: 0xb63859,
        orange: 0xe38347,
        words: [0xb63859, 0x3e61ab, 0xd59829, 0x258880, 0x3c7151],
    },
    surface: 0xe8e4f4,
    border: 0xd6d0e6,
    accent_ink: 0x52328a,
    on_accent: 0xfffbff,
    gradient_end: 0xa48ddd,
    teal_ink: 0x11625d,
    peach_ink: 0x914019,
    yellow_ink: 0x805611,
};

pub const YEDU_NIGHT: YeduPalette = YeduPalette {
    reader: ReaderTheme {
        id: "yedu-night",
        name: "Yedu Night",
        dark: true,
        page: 0x1d2540,
        desk: 0x0c1020,
        bar: 0x13192e,
        ink: 0xf4eedd,
        text: 0xf4eedd,
        subtle: 0xd2d4ec,
        muted: 0xa6aecf,
        accent: 0xfadc95,
        yellow: 0xfadc95,
        cyan: 0x80ddcf,
        red: 0xff91a6,
        orange: 0xf3a39c,
        words: [0xff91a6, 0xa1c6ff, 0xfadc95, 0x80ddcf, 0xaddfa1],
    },
    surface: 0x303958,
    border: 0x354063,
    accent_ink: 0xfadc95,
    on_accent: 0x231b30,
    gradient_end: 0xd59fd7,
    teal_ink: 0x80ddcf,
    peach_ink: 0xf3a39c,
    yellow_ink: 0xfadc95,
};

pub const MATCHA_LINEN: YeduPalette = YeduPalette {
    reader: ReaderTheme {
        id: "matcha-linen",
        name: "Matcha Linen",
        dark: false,
        page: 0xf9f8f1,
        desk: 0xe3e6d9,
        bar: 0xeff0e7,
        ink: 0x40423a,
        text: 0x40423a,
        subtle: 0x595e51,
        muted: 0x686d60,
        accent: 0x5f7054,
        yellow: 0xb49752,
        cyan: 0x608984,
        red: 0x994755,
        orange: 0xbb9375,
        words: [0x994755, 0x465e78, 0xb49752, 0x608984, 0x4d6b40],
    },
    surface: 0xdde4d1,
    border: 0xd8dbcd,
    accent_ink: 0x485a40,
    on_accent: 0xfffdf7,
    gradient_end: 0xa6b196,
    teal_ink: 0x3c665e,
    peach_ink: 0x865042,
    yellow_ink: 0x815a27,
};

pub const APRICOT_TEA: YeduPalette = YeduPalette {
    reader: ReaderTheme {
        id: "apricot-tea",
        name: "Apricot Tea",
        dark: false,
        page: 0xfcf7f1,
        desk: 0xece0d7,
        bar: 0xf4ebe4,
        ink: 0x473e39,
        text: 0x473e39,
        subtle: 0x69594f,
        muted: 0x79675e,
        accent: 0x885c49,
        yellow: 0xac946b,
        cyan: 0x648888,
        red: 0x984757,
        orange: 0xc98e6d,
        words: [0x984757, 0x515e7b, 0xac946b, 0x648888, 0x52683f],
    },
    surface: 0xeed8cb,
    border: 0xe7d7ca,
    accent_ink: 0x734835,
    on_accent: 0xfffdf8,
    gradient_end: 0xcca38e,
    teal_ink: 0x3e6264,
    peach_ink: 0x84522b,
    yellow_ink: 0x795926,
};

pub fn yedu_palette(id: &str) -> Option<&'static YeduPalette> {
    [&YEDU_DAY, &YEDU_NIGHT, &MATCHA_LINEN, &APRICOT_TEA]
        .into_iter()
        .find(|p| p.reader.id == id)
}

#[rustfmt::skip]
pub const READER_THEMES: &[ReaderTheme] = &[
    // Light themes
    make_theme("solarized-light", "Solarized Light", false, [
        0xfdf6e3, 0xeee8d5, 0xeee8d5, 0x657b83, 0x586e75, 0x657b83,
        0x93a1a1, 0x268bd2, 0xb58900, 0x2aa198, 0xdc322f, 0xcb4b16,
    ], [0xdc322f, 0x268bd2, 0xb58900, 0x2aa198, 0x859900]),
    make_theme("ecru", "Ecru", false, [
        0xf7f6eb, 0xf7f6eb, 0xf7f6eb, 0x20201f, 0x20201f, 0x63625e,
        0xa5a59d, 0x979797, 0xf0b400, 0x2a9d9d, 0xcf222e, 0xbc4c00,
    ], [0xcf222e, 0x1f6feb, 0xf0b400, 0x2a9d9d, 0x1a7f37]),
    make_theme("paper", "Paper", false, [
        0xfdfdfc, 0xe6e6e3, 0xf1f1ef, 0x1b1b1b, 0x3a3a3a, 0x5c5c5c,
        0x8c8c8c, 0x1f6feb, 0xf0b400, 0x2a9d9d, 0xcf222e, 0xbc4c00,
    ], [0xcf222e, 0x1f6feb, 0xf0b400, 0x2a9d9d, 0x1a7f37]),
    make_theme("catppuccin-latte", "Catppuccin Latte", false, [
        0xeff1f5, 0xdce0e8, 0xe6e9ef, 0x4c4f69, 0x4c4f69, 0x5c5f77,
        0x8c8fa1, 0x1e66f5, 0xdf8e1d, 0x179299, 0xd20f39, 0xfe640b,
    ], [0xd20f39, 0x1e66f5, 0xdf8e1d, 0x179299, 0x40a02b]),
    make_theme("rose-pine-dawn", "Rosé Pine Dawn", false, [
        0xfaf4ed, 0xf2e9e1, 0xf2e9e1, 0x464261, 0x464261, 0x797593,
        0x9893a5, 0x286983, 0xea9d34, 0x56949f, 0xb4637a, 0xd7827e,
    ], [0xb4637a, 0x907aa9, 0xea9d34, 0x56949f, 0x286983]),
    make_theme("gruvbox-light", "Gruvbox Light", false, [
        0xfbf1c7, 0xebdbb2, 0xf2e5bc, 0x3c3836, 0x3c3836, 0x665c54,
        0x928374, 0x076678, 0xd79921, 0x689d6a, 0x9d0006, 0xaf3a03,
    ], [0x9d0006, 0x076678, 0xd79921, 0x689d6a, 0x79740e]),
    YEDU_DAY.reader,
    MATCHA_LINEN.reader,
    APRICOT_TEA.reader,
    // Dark themes
    YEDU_NIGHT.reader,
    make_theme("paper-dark", "Paper (dark)", true, [
        0x2c1f1b, 0x211713, 0x3d3324, 0xede6d3, 0xede6d3, 0xc4b8a5,
        0xae9d87, 0xd4ad75, 0xc19753, 0xa9b5a0, 0xd78a80, 0xd3956d,
    ], [0xd78a80, 0x9fb3c1, 0xc19753, 0x8db8ad, 0xb2b988]),
    make_theme("solarized-dark", "Solarized Dark", true, [
        0x002b36, 0x073642, 0x073642, 0x839496, 0x93a1a1, 0x839496,
        0x586e75, 0x268bd2, 0xb58900, 0x2aa198, 0xdc322f, 0xcb4b16,
    ], [0xdc322f, 0x268bd2, 0xb58900, 0x2aa198, 0x859900]),
    make_theme("catppuccin-frappe", "Catppuccin Frappé", true, [
        0x303446, 0x232634, 0x292c3c, 0xc6d0f5, 0xc6d0f5, 0xb5bfe2,
        0x838ba7, 0x8caaee, 0xe5c890, 0x81c8be, 0xe78284, 0xef9f76,
    ], [0xe78284, 0x8caaee, 0xe5c890, 0x81c8be, 0xa6d189]),
    make_theme("catppuccin-macchiato", "Catppuccin Macchiato", true, [
        0x24273a, 0x181926, 0x1e2030, 0xcad3f5, 0xcad3f5, 0xb8c0e0,
        0x8087a2, 0x8aadf4, 0xeed49f, 0x8bd5ca, 0xed8796, 0xf5a97f,
    ], [0xed8796, 0x8aadf4, 0xeed49f, 0x8bd5ca, 0xa6da95]),
    make_theme("catppuccin-mocha", "Catppuccin Mocha", true, [
        0x1e1e2e, 0x11111b, 0x181825, 0xcdd6f4, 0xcdd6f4, 0xbac2de,
        0x7f849c, 0x89b4fa, 0xf9e2af, 0x94e2d5, 0xf38ba8, 0xfab387,
    ], [0xf38ba8, 0x89b4fa, 0xf9e2af, 0x94e2d5, 0xa6e3a1]),
    make_theme("rose-pine", "Rosé Pine", true, [
        0x191724, 0x1f1d2e, 0x1f1d2e, 0xe0def4, 0xe0def4, 0x908caa,
        0x6e6a86, 0xc4a7e7, 0xf6c177, 0x9ccfd8, 0xeb6f92, 0xebbcba,
    ], [0xeb6f92, 0xc4a7e7, 0xf6c177, 0x9ccfd8, 0x31748f]),
    make_theme("rose-pine-moon", "Rosé Pine Moon", true, [
        0x232136, 0x2a273f, 0x2a273f, 0xe0def4, 0xe0def4, 0x908caa,
        0x6e6a86, 0xc4a7e7, 0xf6c177, 0x9ccfd8, 0xeb6f92, 0xea9a97,
    ], [0xeb6f92, 0xc4a7e7, 0xf6c177, 0x9ccfd8, 0x3e8fb0]),
    make_theme("gruvbox-dark", "Gruvbox Dark", true, [
        0x282828, 0x1d2021, 0x32302f, 0xebdbb2, 0xebdbb2, 0xd5c4a1,
        0x928374, 0x83a598, 0xfabd2f, 0x8ec07c, 0xfb4934, 0xfe8019,
    ], [0xfb4934, 0x83a598, 0xfabd2f, 0x8ec07c, 0xb8bb26]),
    make_theme("nord", "Nord", true, [
        0x2e3440, 0x3b4252, 0x3b4252, 0xd8dee9, 0xe5e9f0, 0xd8dee9,
        0x4c566a, 0x88c0d0, 0xebcb8b, 0x8fbcbb, 0xbf616a, 0xd08770,
    ], [0xbf616a, 0x5e81ac, 0xebcb8b, 0x8fbcbb, 0xa3be8c]),
    make_theme("tokyo-night", "Tokyo Night", true, [
        0x1a1b26, 0x16161e, 0x16161e, 0xc0caf5, 0xc0caf5, 0xa9b1d6,
        0x565f89, 0x7aa2f7, 0xe0af68, 0x7dcfff, 0xf7768e, 0xff9e64,
    ], [0xf7768e, 0x7aa2f7, 0xe0af68, 0x73daca, 0x9ece6a]),
    make_theme("black", "Black", true, [
        0x000000, 0x000000, 0x111111, 0xbdbdbd, 0xc8c8c8, 0x9e9e9e,
        0x6e6e6e, 0x6ea8fe, 0xe0b000, 0x4fb3b3, 0xff6b6b, 0xff9f43,
    ], [0xff6b6b, 0x6ea8fe, 0xe0b000, 0x4fb3b3, 0x7cc46f]),
];

/// Look up a built-in reader theme by desktop/sync id (supporting legacy
/// `"oled-black"` → `"black"`).
pub fn reader_theme_by_id_opt(id: &str) -> Option<&'static ReaderTheme> {
    let lookup = if id == "oled-black" { "black" } else { id };
    READER_THEMES.iter().find(|t| t.id == lookup)
}

/// Dark flavour used by both the fixed and system-controlled Catppuccin modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatppuccinDark {
    Frappe,
    Macchiato,
    Mocha,
}

/// App-only roles from https://catppuccin.com/palette/. The reader already
/// supplies the base surfaces, text, blue, teal, green, yellow, peach and red.
pub struct CatppuccinPalette {
    pub reader: &'static ReaderTheme,
    pub surface0: u32,
    pub surface1: u32,
    pub surface2: u32,
    pub overlay0: u32,
    pub muted: u32,
    pub mauve: u32,
    pub lavender: u32,
    pub sapphire: u32,
    pub maroon: u32,
    pub pink: u32,
    pub flamingo: u32,
}

impl CatppuccinDark {
    pub const ALL: [Self; 3] = [Self::Frappe, Self::Macchiato, Self::Mocha];

    pub fn id(self) -> &'static str {
        match self {
            Self::Frappe => "catppuccin-frappe",
            Self::Macchiato => "catppuccin-macchiato",
            Self::Mocha => "catppuccin-mocha",
        }
    }

    pub fn palette(self) -> CatppuccinPalette {
        let reader = reader_theme_by_id(self.id());
        match self {
            Self::Frappe => CatppuccinPalette {
                reader,
                surface0: 0x414559,
                surface1: 0x51576d,
                surface2: 0x626880,
                overlay0: 0x737994,
                muted: 0xa5adce,
                mauve: 0xca9ee6,
                lavender: 0xbabbf1,
                sapphire: 0x85c1dc,
                maroon: 0xea999c,
                pink: 0xf4b8e4,
                flamingo: 0xeebebe,
            },
            Self::Macchiato => CatppuccinPalette {
                reader,
                surface0: 0x363a4f,
                surface1: 0x494d64,
                surface2: 0x5b6078,
                overlay0: 0x6e738d,
                muted: 0xa5adcb,
                mauve: 0xc6a0f6,
                lavender: 0xb7bdf8,
                sapphire: 0x7dc4e4,
                maroon: 0xee99a0,
                pink: 0xf5bde6,
                flamingo: 0xf0c6c6,
            },
            Self::Mocha => CatppuccinPalette {
                reader,
                surface0: 0x313244,
                surface1: 0x45475a,
                surface2: 0x585b70,
                overlay0: 0x6c7086,
                muted: 0x898ea7,
                mauve: 0xcba6f7,
                lavender: 0xb4befe,
                sapphire: 0x74c7ec,
                maroon: 0xeba0ac,
                pink: 0xf5c2e7,
                flamingo: 0xf2cdcd,
            },
        }
    }
}

/// Look up a built-in reader theme by id, defaulting to Catppuccin Mocha.
pub fn reader_theme_by_id(id: &str) -> &'static ReaderTheme {
    reader_theme_by_id_opt(id).unwrap_or_else(|| {
        READER_THEMES
            .iter()
            .find(|t| t.id == "catppuccin-mocha")
            .unwrap_or(&READER_THEMES[0])
    })
}

/// Format a 24-bit `0xRRGGBB` value as lowercase `#rrggbb`.
pub fn fmt_hex_u32(v: u32) -> String {
    format!("#{:06x}", v & 0x00ff_ffff)
}

/// Parse `#rrggbb` or `rrggbb` into `0x00RRGGBB`.
pub fn parse_hex_u32(s: &str) -> Option<u32> {
    let t = s.trim().strip_prefix('#').unwrap_or(s.trim());
    if t.len() == 6 && t.bytes().all(|b| b.is_ascii_hexdigit()) {
        u32::from_str_radix(t, 16).ok()
    } else {
        None
    }
}

/// Linearize an 8-bit sRGB channel (IEC 61966-2-1 / WCAG 2.1 `0.04045` cutoff).
fn srgb_linear(channel: u8) -> f64 {
    let v = f64::from(channel) / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// WCAG 2.1 relative luminance in `0.0..=1.0` for `0xAARRGGBB` or `0x00RRGGBB`.
pub fn relative_luminance(rgb: u32) -> f64 {
    let r = srgb_linear(((rgb >> 16) & 0xff) as u8);
    let g = srgb_linear(((rgb >> 8) & 0xff) as u8);
    let b = srgb_linear((rgb & 0xff) as u8);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// WCAG 2.1 contrast ratio in `1.0..=21.0`.
pub fn contrast_ratio(a: u32, b: u32) -> f64 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Single canonical dark-surface classifier across desktop and Android.
pub fn is_dark_surface(rgb: u32) -> bool {
    relative_luminance(rgb) < 0.20
}

/// Blend `fg` over `bg` by `alpha` (`0.0` = all `bg`, `1.0` = all `fg`), returning `0x00RRGGBB`.
pub fn blend_rgb(bg: u32, fg: u32, alpha: f32) -> u32 {
    let t = alpha.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    let mix_ch = |shift: u32| -> u32 {
        let b = ((bg >> shift) & 0xff) as f32;
        let f = ((fg >> shift) & 0xff) as f32;
        (b * inv + f * t).round().clamp(0.0, 255.0) as u32
    };
    (mix_ch(16) << 16) | (mix_ch(8) << 8) | mix_ch(0)
}

/// Convert `0x00RRGGBB` to `(h, s, l)` in `0.0..=1.0`.
pub fn rgb_to_hsl(rgb: u32) -> (f32, f32, f32) {
    let r = ((rgb >> 16) & 0xff) as f32 / 255.0;
    let g = ((rgb >> 8) & 0xff) as f32 / 255.0;
    let b = (rgb & 0xff) as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let l = (max + min) * 0.5;
    if d == 0.0 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let mut h = if (max - r).abs() < f32::EPSILON {
        ((g - b) / d + if g < b { 6.0 } else { 0.0 }) / 6.0
    } else if (max - g).abs() < f32::EPSILON {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    h = h.rem_euclid(1.0);
    (h, s.clamp(0.0, 1.0), l.clamp(0.0, 1.0))
}

/// Convert `(h, s, l)` in `0.0..=1.0` to `0x00RRGGBB`.
pub fn hsl_to_rgb(h: f32, s: f32, l: f32) -> u32 {
    let h = h.rem_euclid(1.0);
    let s = s.clamp(0.0, 1.0);
    let l = l.clamp(0.0, 1.0);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h * 6.0) % 2.0 - 1.0).abs());
    let m = l - c * 0.5;
    let (rf, gf, bf) = match ((h * 6.0) as i32).clamp(0, 5) {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let ch = |v: f32| ((v + m).clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    (ch(rf).min(255) << 16) | (ch(gf).min(255) << 8) | ch(bf).min(255)
}

/// Flip HSL lightness (`1 - L`) while preserving alpha (EPUB dark-mode contrast flipping).
pub fn flip_argb(argb: u32) -> u32 {
    let a = argb & 0xff00_0000;
    let (h, s, l) = rgb_to_hsl(argb & 0x00ff_ffff);
    a | hsl_to_rgb(h, s, 1.0 - l)
}

/// Adjust an EPUB book text colour on dark themes when contrast against `page_argb` is `< 3.0`.
pub fn book_text_argb(argb: u32, page_argb: u32, dark: bool) -> u32 {
    if !dark || ((argb >> 24) & 0xff) == 0 {
        return argb;
    }
    let before = contrast_ratio(argb, page_argb);
    if before >= 3.0 {
        return argb;
    }
    let flipped = flip_argb(argb);
    if contrast_ratio(flipped, page_argb) > before {
        flipped
    } else {
        argb
    }
}

/// Adjust an EPUB book background/fill colour on dark themes.
pub fn book_fill_argb(argb: u32, dark: bool) -> u32 {
    if dark { flip_argb(argb) } else { argb }
}

/// Golden-angle frequency badge `(tint_rgb, ink_rgb)` with WCAG >= 4.6 text contrast.
///
/// `slot = None` uses `accent_rgb` (harmonic mean rank); `slot = Some(i)` spaces
/// hues by the golden angle starting from `word_new_rgb`.
pub fn frequency_badge_colors(
    accent_rgb: u32,
    word_new_rgb: u32,
    surface_rgb: u32,
    dark: bool,
    slot: Option<usize>,
) -> (u32, u32) {
    let tint = match slot {
        None => accent_rgb & 0x00ff_ffff,
        Some(i) => {
            let (h, s, l) = rgb_to_hsl(word_new_rgb);
            let h2 = (h + i as f32 * 0.381_966).rem_euclid(1.0);
            hsl_to_rgb(h2, s.max(0.35), l.clamp(0.35, 0.80))
        }
    };
    let bg = blend_rgb(surface_rgb, tint, if dark { 0.16 } else { 0.12 });
    let target = if relative_luminance(bg) < 0.179 {
        0x00ff_ffff
    } else {
        0x0000_0000
    };
    let ink = (0..10)
        .map(|step| blend_rgb(tint, target, step as f32 / 10.0))
        .find(|&c| contrast_ratio(c, bg) >= 4.6)
        .unwrap_or(target);
    (tint, ink)
}

/// Canonical 17-role custom reader theme specification shared between desktop
/// (`custom_themes.json`) and Android (`ReaderAppearance.kt`).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct CustomThemeSpec {
    pub id: String,
    pub name: String,
    pub page: String,
    pub desk: String,
    pub bar: String,
    pub ink: String,
    pub text: String,
    pub subtle: String,
    pub muted: String,
    pub accent: String,
    pub yellow: String,
    pub cyan: String,
    pub red: String,
    pub orange: String,
    pub words: [String; 5],
}

impl Default for CustomThemeSpec {
    fn default() -> Self {
        Self::from_reader_theme(
            reader_theme_by_id("catppuccin-mocha"),
            "custom-1",
            "My Custom Theme",
        )
    }
}

impl CustomThemeSpec {
    pub fn from_reader_theme(t: &ReaderTheme, id: &str, name: &str) -> Self {
        Self {
            id: id.to_owned(),
            name: name.to_owned(),
            page: fmt_hex_u32(t.page),
            desk: fmt_hex_u32(t.desk),
            bar: fmt_hex_u32(t.bar),
            ink: fmt_hex_u32(t.ink),
            text: fmt_hex_u32(t.text),
            subtle: fmt_hex_u32(t.subtle),
            muted: fmt_hex_u32(t.muted),
            accent: fmt_hex_u32(t.accent),
            yellow: fmt_hex_u32(t.yellow),
            cyan: fmt_hex_u32(t.cyan),
            red: fmt_hex_u32(t.red),
            orange: fmt_hex_u32(t.orange),
            words: [
                fmt_hex_u32(t.words[0]),
                fmt_hex_u32(t.words[1]),
                fmt_hex_u32(t.words[2]),
                fmt_hex_u32(t.words[3]),
                fmt_hex_u32(t.words[4]),
            ],
        }
    }

    /// Derive all 17 roles from just a paper & ink colour pair (matching Android's `fromPaperInk`).
    pub fn from_paper_ink(paper: &str, ink: &str) -> Self {
        let paper_rgb = parse_hex_u32(paper).unwrap_or(0xf6eee3);
        let ink_rgb = parse_hex_u32(ink).unwrap_or(0x302723);
        let base = if is_dark_surface(paper_rgb) {
            reader_theme_by_id("paper-dark")
        } else {
            reader_theme_by_id("paper")
        };
        let mut out = Self::from_reader_theme(base, "custom", "Custom");
        out.page = fmt_hex_u32(paper_rgb);
        out.desk = fmt_hex_u32(blend_rgb(paper_rgb, ink_rgb, 0.06));
        out.bar = fmt_hex_u32(blend_rgb(paper_rgb, ink_rgb, 0.10));
        out.ink = fmt_hex_u32(ink_rgb);
        out.text = fmt_hex_u32(ink_rgb);
        out.subtle = fmt_hex_u32(blend_rgb(paper_rgb, ink_rgb, 0.72));
        out.muted = fmt_hex_u32(blend_rgb(paper_rgb, ink_rgb, 0.30));
        out
    }

    pub fn valid(&self) -> bool {
        [
            self.page.as_str(),
            &self.desk,
            &self.bar,
            &self.ink,
            &self.text,
            &self.subtle,
            &self.muted,
            &self.accent,
            &self.yellow,
            &self.cyan,
            &self.red,
            &self.orange,
            &self.words[0],
            &self.words[1],
            &self.words[2],
            &self.words[3],
            &self.words[4],
        ]
        .iter()
        .all(|s| parse_hex_u32(s).is_some())
    }

    pub fn to_reader_theme(&self) -> ReaderTheme {
        let fb = reader_theme_by_id("catppuccin-mocha");
        let p = |s: &str, d: u32| parse_hex_u32(s).unwrap_or(d);
        let page = p(&self.page, fb.page);
        ReaderTheme {
            id: "custom",
            name: "Custom",
            dark: is_dark_surface(page),
            page,
            desk: p(&self.desk, fb.desk),
            bar: p(&self.bar, fb.bar),
            ink: p(&self.ink, fb.ink),
            text: p(&self.text, fb.text),
            subtle: p(&self.subtle, fb.subtle),
            muted: p(&self.muted, fb.muted),
            accent: p(&self.accent, fb.accent),
            yellow: p(&self.yellow, fb.yellow),
            cyan: p(&self.cyan, fb.cyan),
            red: p(&self.red, fb.red),
            orange: p(&self.orange, fb.orange),
            words: [
                p(&self.words[0], fb.words[0]),
                p(&self.words[1], fb.words[1]),
                p(&self.words[2], fb.words[2]),
                p(&self.words[3], fb.words[3]),
                p(&self.words[4], fb.words[4]),
            ],
        }
    }
}

/// Generate a unique slug id (`custom-<slug>[-N]`) for a new custom theme.
pub fn make_custom_theme_id(existing_ids: &[&str], name: &str, fallback_ts: u64) -> String {
    let slug: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .map(|c| c.to_ascii_lowercase())
        .take(24)
        .collect();
    let base = if slug.is_empty() {
        "custom-theme".to_owned()
    } else {
        format!("custom-{slug}")
    };
    if !existing_ids.contains(&base.as_str()) {
        return base;
    }
    for n in 2..1000 {
        let cand = format!("{base}-{n}");
        if !existing_ids.contains(&cand.as_str()) {
            return cand;
        }
    }
    format!("custom-{fallback_ts}")
}

/// Unified grammatical gender badge/headword RGB colour shared across Desktop and Android.
/// `gender`: `"m"`, `"f"`, `"n"`, `"mf"`; `palette`: `"theme"` | `"pastel"` | `"bright"`.
/// Returns `None` when the caller should use the active theme's semantic palette colours
/// (for `"theme"`) or when `gender` is unknown.
pub fn gender_color_rgb(gender: &str, palette: &str, dark: bool) -> Option<u32> {
    match palette.to_ascii_lowercase().as_str() {
        "pastel" => match gender {
            "m" => Some(if dark { 0x89b4fa } else { 0x4c8bf5 }),
            "f" => Some(if dark { 0xf38ba8 } else { 0xd94b70 }),
            "n" => Some(if dark { 0xa6e3a1 } else { 0x4aa95c }),
            "mf" => Some(if dark { 0xcba6f7 } else { 0x8839ef }),
            _ => None,
        },
        "bright" => match gender {
            "m" => Some(if dark { 0x3b82f6 } else { 0x2563eb }),
            "f" => Some(if dark { 0xf43f5e } else { 0xdc2626 }),
            "n" => Some(if dark { 0x22c55e } else { 0x16a34a }),
            "mf" => Some(if dark { 0xa855f7 } else { 0x7c3aed }),
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_themes_match_dark_classification_and_alias() {
        assert_eq!(READER_THEMES.len(), 21);
        for t in READER_THEMES {
            assert_eq!(
                is_dark_surface(t.page),
                t.dark,
                "dark detection mismatch for {}",
                t.id
            );
        }
        assert_eq!(reader_theme_by_id("oled-black").id, "black");
    }

    #[test]
    fn catppuccin_dark_flavours_match_their_reader_palettes() {
        for flavour in CatppuccinDark::ALL {
            let p = flavour.palette();
            assert_eq!(p.reader.id, flavour.id());
            assert!(p.reader.dark);
            assert!(contrast_ratio(p.reader.desk, p.mauve) >= 4.5);
            assert!(contrast_ratio(p.reader.page, p.muted) >= 4.5);
        }
    }

    #[test]
    fn yedu_ui_contrast_and_reader_identity() {
        for id in ["yedu-day", "yedu-night", "matcha-linen", "apricot-tea"] {
            let p = yedu_palette(id).unwrap();
            let r = p.reader;
            assert_eq!(reader_theme_by_id_opt(r.id), Some(&r));
            assert_eq!(r.dark, id == "yedu-night");
            assert!(contrast_ratio(r.accent, p.on_accent) >= 4.5);
            for bg in [r.page, r.bar] {
                for fg in [
                    r.text,
                    r.subtle,
                    r.muted,
                    p.accent_ink,
                    r.words[1],
                    p.teal_ink,
                    p.peach_ink,
                    p.yellow_ink,
                    r.red,
                    r.words[4],
                ] {
                    assert!(
                        contrast_ratio(fg, bg) >= 4.5,
                        "{} {fg:06x} on {bg:06x}",
                        r.id
                    );
                }
            }
        }
    }

    #[test]
    fn book_colors_flip_dark_text_on_dark_page() {
        let dark_page = 0xff1e_1e2e;
        let dark_text = 0xff11_1111;
        let fixed = book_text_argb(dark_text, dark_page, true);
        assert!(contrast_ratio(fixed, dark_page) > contrast_ratio(dark_text, dark_page));
        assert_eq!(book_text_argb(dark_text, dark_page, false), dark_text);
    }

    #[test]
    fn frequency_badge_meets_wcag_contrast() {
        for t in READER_THEMES {
            for slot in [None, Some(0), Some(1), Some(4)] {
                let (tint, ink) = frequency_badge_colors(t.accent, t.words[1], t.bar, t.dark, slot);
                let bg = blend_rgb(t.bar, tint, if t.dark { 0.16 } else { 0.12 });
                assert!(contrast_ratio(ink, bg) >= 4.5, "{} slot={slot:?}", t.id);
            }
        }
    }
}

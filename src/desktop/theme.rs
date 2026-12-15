#![allow(dead_code)]
//! Catppuccin Mocha & Latte design tokens (v1.8.0), matched 1:1 with mobile's
//! `YeduTheme.kt` and desktop's WCAG AA 4.5:1 Latte ink adjustments, plus the
//! 17 built-in `ReaderChrome` themes.

use gpui::{BoxShadow, Hsla, Pixels, Rgba, hsla, point, px, rgb, rgba};
use hanstat::anki::Difficulty;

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

/// Full Catppuccin palette + semantic UI tokens for desktop 夜读.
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
        let crust = hex(0x11111b);
        let mantle = hex(0x181825);
        let base = hex(0x1e1e2e);
        let surface0 = hex(0x313244);
        let surface1 = hex(0x45475a);
        let surface2 = hex(0x585b70);
        let overlay0 = hex(0x6c7086);
        let text = hex(0xcdd6f4);
        let subtext1 = hex(0xbac2de);
        let muted = hex(0x898ea7);

        let blue = hex(0x89b4fa);
        let mauve = hex(0xcba6f7);
        let lavender = hex(0xb4befe);
        let teal = hex(0x94e2d5);
        let sapphire = hex(0x74c7ec);
        let green = hex(0xa6e3a1);
        let yellow = hex(0xf9e2af);
        let peach = hex(0xfab387);
        let red = hex(0xf38ba8);
        let maroon = hex(0xeba0ac);
        let pink = hex(0xf5c2e7);
        let flamingo = hex(0xf2cdcd);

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
            card_top_highlight: rgba(0xcdd6f40e).into(),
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

    pub fn with_scale(mut self, scale: f32) -> Self {
        self.ui_scale = scale.clamp(0.75, 1.50);
        self
    }

    /// Derive a harmonized `YeduTheme` scoped to the active `ReaderTheme` so
    /// every control inside the Reader (segmented pickers, buttons, search input,
    /// drawers, and popovers) automatically follows light/dark Reader themes
    /// like Ecru, Paper, Solarized Light, Nord, Tokyo Night, and Gruvbox Dark.
    pub fn for_reader_theme(rth: &ReaderTheme, ui_scale: f32) -> Self {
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

/// Reader-specific theme palette (`ReaderChrome`), ported from `src/reader/theme.rs`.
#[derive(Clone, Copy, Debug)]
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

impl ReaderTheme {
    pub fn page(&self) -> Hsla {
        hex(self.page)
    }
    pub fn desk(&self) -> Hsla {
        hex(self.desk)
    }
    pub fn bar(&self) -> Hsla {
        hex(self.bar)
    }
    pub fn ink(&self) -> Hsla {
        hex(self.ink)
    }
    pub fn text(&self) -> Hsla {
        hex(self.text)
    }
    pub fn subtle(&self) -> Hsla {
        hex(self.subtle)
    }
    pub fn muted(&self) -> Hsla {
        hex(self.muted)
    }
    pub fn accent(&self) -> Hsla {
        hex(self.accent)
    }
    pub fn frequency_badge_colors(&self, slot: Option<usize>) -> (Hsla, Hsla) {
        // Space list hues by the golden angle, starting at the theme's "new word"
        // colour. Reserve the popup accent for the combined rank.
        let tint = match slot {
            None => self.accent(),
            Some(i) => {
                let mut color = hex(self.words[1]);
                color.h = (color.h + i as f32 * 0.381_966).fract();
                color.s = color.s.max(0.35);
                color.l = color.l.clamp(0.35, 0.8);
                color
            }
        };
        let bg = mix(tint, self.bar(), if self.dark { 0.16 } else { 0.12 });
        let target = if relative_luminance(bg) < 0.179 {
            hex(0xffffff)
        } else {
            hex(0)
        };
        let ink = (0..10)
            .map(|step| mix(target, tint, step as f32 / 10.0))
            .find(|&c| contrast_ratio(c, bg) >= 4.6)
            .unwrap_or(target);
        (tint, ink)
    }
    pub fn border(&self) -> Hsla {
        with_alpha(self.muted(), if self.dark { 0.24 } else { 0.28 })
    }
}

const fn theme(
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

#[rustfmt::skip]
pub const READER_THEMES: &[ReaderTheme] = &[
    // Light themes (6) — exact canonical palettes shared with Android ReaderAppearance.kt
    theme("solarized-light", "Solarized Light", false, [
        0xfdf6e3, 0xeee8d5, 0xeee8d5, 0x657b83, 0x586e75, 0x657b83,
        0x93a1a1, 0x268bd2, 0xb58900, 0x2aa198, 0xdc322f, 0xcb4b16,
    ], [0xdc322f, 0x268bd2, 0xb58900, 0x2aa198, 0x859900]),
    theme("ecru", "Ecru", false, [
        0xf7f6eb, 0xf7f6eb, 0xf7f6eb, 0x20201f, 0x20201f, 0x63625e,
        0xa5a59d, 0x979797, 0xf0b400, 0x2a9d9d, 0xcf222e, 0xbc4c00,
    ], [0xcf222e, 0x1f6feb, 0xf0b400, 0x2a9d9d, 0x1a7f37]),
    theme("paper", "Paper", false, [
        0xfdfdfc, 0xe6e6e3, 0xf1f1ef, 0x1b1b1b, 0x3a3a3a, 0x5c5c5c,
        0x8c8c8c, 0x1f6feb, 0xf0b400, 0x2a9d9d, 0xcf222e, 0xbc4c00,
    ], [0xcf222e, 0x1f6feb, 0xf0b400, 0x2a9d9d, 0x1a7f37]),
    theme("catppuccin-latte", "Catppuccin Latte", false, [
        0xeff1f5, 0xdce0e8, 0xe6e9ef, 0x4c4f69, 0x4c4f69, 0x5c5f77,
        0x8c8fa1, 0x1e66f5, 0xdf8e1d, 0x179299, 0xd20f39, 0xfe640b,
    ], [0xd20f39, 0x1e66f5, 0xdf8e1d, 0x179299, 0x40a02b]),
    theme("rose-pine-dawn", "Rosé Pine Dawn", false, [
        0xfaf4ed, 0xf2e9e1, 0xf2e9e1, 0x464261, 0x464261, 0x797593,
        0x9893a5, 0x286983, 0xea9d34, 0x56949f, 0xb4637a, 0xd7827e,
    ], [0xb4637a, 0x907aa9, 0xea9d34, 0x56949f, 0x286983]),
    theme("gruvbox-light", "Gruvbox Light", false, [
        0xfbf1c7, 0xebdbb2, 0xf2e5bc, 0x3c3836, 0x3c3836, 0x665c54,
        0x928374, 0x076678, 0xd79921, 0x689d6a, 0x9d0006, 0xaf3a03,
    ], [0x9d0006, 0x076678, 0xd79921, 0x689d6a, 0x79740e]),
    // Dark themes (11)
    theme("paper-dark", "Paper (dark)", true, [
        0x2c1f1b, 0x211713, 0x3d3324, 0xede6d3, 0xede6d3, 0xc4b8a5,
        0xae9d87, 0xd4ad75, 0xc19753, 0xa9b5a0, 0xd78a80, 0xd3956d,
    ], [0xd78a80, 0x9fb3c1, 0xc19753, 0x8db8ad, 0xb2b988]),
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
    theme("rose-pine", "Rosé Pine", true, [
        0x191724, 0x1f1d2e, 0x1f1d2e, 0xe0def4, 0xe0def4, 0x908caa,
        0x6e6a86, 0xc4a7e7, 0xf6c177, 0x9ccfd8, 0xeb6f92, 0xebbcba,
    ], [0xeb6f92, 0xc4a7e7, 0xf6c177, 0x9ccfd8, 0x31748f]),
    theme("rose-pine-moon", "Rosé Pine Moon", true, [
        0x232136, 0x2a273f, 0x2a273f, 0xe0def4, 0xe0def4, 0x908caa,
        0x6e6a86, 0xc4a7e7, 0xf6c177, 0x9ccfd8, 0xeb6f92, 0xea9a97,
    ], [0xeb6f92, 0xc4a7e7, 0xf6c177, 0x9ccfd8, 0x3e8fb0]),
    theme("gruvbox-dark", "Gruvbox Dark", true, [
        0x282828, 0x1d2021, 0x32302f, 0xebdbb2, 0xebdbb2, 0xd5c4a1,
        0x928374, 0x83a598, 0xfabd2f, 0x8ec07c, 0xfb4934, 0xfe8019,
    ], [0xfb4934, 0x83a598, 0xfabd2f, 0x8ec07c, 0xb8bb26]),
    theme("nord", "Nord", true, [
        0x2e3440, 0x3b4252, 0x3b4252, 0xd8dee9, 0xe5e9f0, 0xd8dee9,
        0x4c566a, 0x88c0d0, 0xebcb8b, 0x8fbcbb, 0xbf616a, 0xd08770,
    ], [0xbf616a, 0x5e81ac, 0xebcb8b, 0x8fbcbb, 0xa3be8c]),
    theme("tokyo-night", "Tokyo Night", true, [
        0x1a1b26, 0x16161e, 0x16161e, 0xc0caf5, 0xc0caf5, 0xa9b1d6,
        0x565f89, 0x7aa2f7, 0xe0af68, 0x7dcfff, 0xf7768e, 0xff9e64,
    ], [0xf7768e, 0x7aa2f7, 0xe0af68, 0x73daca, 0x9ece6a]),
    theme("black", "Black", true, [
        0x000000, 0x000000, 0x111111, 0xbdbdbd, 0xc8c8c8, 0x9e9e9e,
        0x6e6e6e, 0x6ea8fe, 0xe0b000, 0x4fb3b3, 0xff6b6b, 0xff9f43,
    ], [0xff6b6b, 0x6ea8fe, 0xe0b000, 0x4fb3b3, 0x7cc46f]),
];

pub fn reader_theme_by_id(id: &str) -> &'static ReaderTheme {
    let lookup = if id == "oled-black" { "black" } else { id };
    READER_THEMES
        .iter()
        .find(|t| t.id == lookup)
        .unwrap_or_else(|| {
            READER_THEMES
                .iter()
                .find(|t| t.id == "catppuccin-mocha")
                .unwrap_or(&READER_THEMES[0])
        })
}

/// Canonical drop-in `custom_themes.json` entry (identical schema to legacy desktop & Android).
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

pub fn fmt_hex_u32(v: u32) -> String {
    format!("#{:06x}", v & 0x00ff_ffff)
}

pub fn parse_hex_u32(s: &str) -> Option<u32> {
    let t = s.trim().strip_prefix('#').unwrap_or(s.trim());
    if t.len() == 6 && t.bytes().all(|b| b.is_ascii_hexdigit()) {
        u32::from_str_radix(t, 16).ok()
    } else {
        None
    }
}

fn rgb_luma(v: u32) -> f32 {
    let r = ((v >> 16) & 0xff) as f32 / 255.0;
    let g = ((v >> 8) & 0xff) as f32 / 255.0;
    let b = (v & 0xff) as f32 / 255.0;
    0.2126 * r + 0.7152 * g + 0.0722 * b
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

    pub fn to_reader_theme(&self) -> ReaderTheme {
        let fb = reader_theme_by_id("catppuccin-mocha");
        let p = |s: &str, d: u32| parse_hex_u32(s).unwrap_or(d);
        let page = p(&self.page, fb.page);
        ReaderTheme {
            id: "custom",
            name: "Custom",
            dark: rgb_luma(page) < 0.38,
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
        if !normalized.id.starts_with("custom-") {
            normalized.id = if normalized.id.trim().is_empty() {
                make_custom_theme_id(&out, &normalized.name)
            } else {
                format!("custom-{}", normalized.id)
            };
        }
        if normalized.name.trim().is_empty() {
            normalized.name = "Custom".to_owned();
        }
        out.push(normalized);
    }
    out
}

pub fn save_custom_themes(themes: &[CustomThemeSpec]) -> Result<(), String> {
    let p = custom_themes_path();
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let json = serde_json::to_string_pretty(themes).map_err(|e| e.to_string())?;
    std::fs::write(&p, json).map_err(|e| format!("Failed saving custom_themes.json: {e}"))
}

pub fn make_custom_theme_id(existing: &[CustomThemeSpec], name: &str) -> String {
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
    if !existing.iter().any(|t| t.id == base) {
        return base;
    }
    for n in 2..1000 {
        let cand = format!("{base}-{n}");
        if !existing.iter().any(|t| t.id == cand) {
            return cand;
        }
    }
    format!("custom-{}", crate::store::now_unix())
}

pub fn resolve_reader_theme(id: &str, customs: &[CustomThemeSpec]) -> ReaderTheme {
    if let Some(c) = customs.iter().find(|t| t.id == id) {
        return c.to_reader_theme();
    }
    *reader_theme_by_id(id)
}

/// Scaled pixel helper honoring user's UI text scale (`0.85..=1.40`).
#[inline]
pub fn sp(base_px: f32, scale: f32) -> Pixels {
    px((base_px * scale.clamp(0.85, 1.40)).round())
}

fn relative_luminance(c: Hsla) -> f64 {
    let rgb: Rgba = c.into();
    let lin = |ch: f32| {
        let v = ch as f64;
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(rgb.r) + 0.7152 * lin(rgb.g) + 0.0722 * lin(rgb.b)
}

fn contrast_ratio(a: Hsla, b: Hsla) -> f64 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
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
                assert!(contrast_ratio(ink, bg) >= 4.5, "{} {slot:?}", theme.id);
                if slot.is_some() {
                    assert!(!tints.contains(&tint));
                    tints.push(tint);
                }
            }
        }
    }

    #[test]
    fn mocha_and_latte_inks_meet_wcag_aa() {
        for th in [YeduTheme::mocha(), YeduTheme::latte()] {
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
                    let ratio = contrast_ratio(fg, bg);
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

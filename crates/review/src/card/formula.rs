//! Formulas (TeX, with chemistry) as pictures in the colour of the text.

use super::picture::{Image, paint};
use resvg::usvg::fontdb;
use std::path::PathBuf;
use std::sync::Arc;

/// Fonts for what formulas and drawings write that the maths fonts lack,
/// such as Chinese or Korean words.
#[derive(Debug, Default)]
pub struct Fonts {
    pub(super) db: Arc<fontdb::Database>,
    pub(super) name: Option<String>,
}

impl Fonts {
    /// The first font that can be read is the usual one. The files stay on
    /// the disk until one of their letters is needed.
    pub fn load(files: &[PathBuf]) -> Self {
        let mut db = fontdb::Database::new();
        for f in files {
            let _ = db.load_font_file(f);
        }
        let name = db.faces().next().and_then(|f| f.families.first());
        let name = name.map(|f| f.0.clone());
        if let Some(n) = &name {
            db.set_serif_family(n);
            db.set_sans_serif_family(n);
            db.set_monospace_family(n);
        }
        Self {
            db: Arc::new(db),
            name,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Drawn {
    pub image: Image,
    /// Pixels from the top to the line the text stands on.
    pub baseline: f32,
}

/// Longer ones are shown as they are written.
const LONG: usize = 8000;

/// `size`: pixels of the text's font. `color` and `accent` as `0xRRGGBB`.
/// `None` if it can't be read: show the source then.
pub fn draw(
    tex: &str,
    display: bool,
    size: f32,
    color: u32,
    accent: u32,
    fonts: &Arc<Fonts>,
) -> Option<Drawn> {
    if tex.len() > LONG || !(1.0..=400.0).contains(&size) {
        return None;
    }
    let (tex, fonts) = (tex.to_owned(), fonts.clone());
    // Decks hold anything: a formula that breaks the engine is only text.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let made = |tex: &str| {
            use ratex_layout::{LayoutOptions, layout, to_display_list, validate_layout};
            let tree = ratex_parser::parser::parse(tex).ok()?;
            let mut o = LayoutOptions::default();
            if !display {
                o.style = ratex_types::math_style::MathStyle::Text;
            }
            let part = |shift: u32| ((color >> shift) & 255) as f32 / 255.0;
            o.color = ratex_types::color::Color {
                r: part(16),
                g: part(8),
                b: part(0),
                a: 1.0,
            };
            let laid = layout(&tree, &o);
            validate_layout(&laid).ok()?;
            Some(to_display_list(&laid))
        };
        // Known macros mustn't be defined again, so the plain text comes first.
        let list = made(&rewrite(&tex, accent))?;
        const PAD: f64 = 1.0;
        let options = ratex_svg::SvgOptions {
            embed_glyphs: true,
            font_size: f64::from(size),
            padding: PAD,
            stroke_width: f64::from(size) / 26.0,
            ..Default::default()
        };
        let svg = ratex_svg::render_to_svg_with_color_syntax(
            &list,
            &options,
            ratex_svg::SvgColorSyntax::Rgb,
        );
        // It gives its size in points, which would be a third too large.
        let wide = (list.width * f64::from(size) + 2.0 * PAD) as f32;
        let image = paint(svg.as_bytes(), &fonts, wide)?;
        let blank = image.pixels.iter().all(|b| *b == 0);
        (!blank).then_some(Drawn {
            image,
            baseline: (list.height * f64::from(size) + PAD) as f32,
        })
    }))
    .ok()?
}

/// Old spellings that the engine doesn't know, and the colour of a gap.
fn rewrite(tex: &str, accent: u32) -> String {
    let mut s = tex.replace("\\mbox", "\\text");
    // Anki shows line breaks of the field as spaces.
    s = s.replace(['\n', '\r', '\u{a0}'], " ");
    if s.contains("\\yedu{") {
        let to = format!("\\textcolor{{#{accent:06x}}}{{");
        s = s.replace("\\yedu{", &to);
    }
    // \root 3 \of x
    while let Some(at) = s.find("\\root") {
        let Some(of) = s[at..].find("\\of").map(|o| o + at) else {
            break;
        };
        let n = s[at + 5..of]
            .trim()
            .trim_matches(['{', '}'])
            .trim()
            .to_owned();
        let after = s[of + 3..].trim_start().to_owned();
        s = format!("{}\\sqrt[{n}]{after}", &s[..at]);
    }
    s = s.replace("\\newcommand", "\\providecommand");
    // Signs for lining up, but nothing to line up in.
    if (s.contains('&') || s.contains("\\\\")) && !s.contains("\\begin") && !s.contains("\\cases") {
        let bare = s.replace("\\&", "");
        if bare.contains('&') || bare.contains("\\\\") {
            s = format!("\\begin{{aligned}}{s}\\end{{aligned}}");
        }
    }
    s
}

/// The inside of `[latex]…[/latex]`, which is a whole TeX document's text:
/// formulas between `$` signs. And whether it stands on its own line.
pub(super) fn from_latex(s: &str) -> (String, bool) {
    let s = s.trim();
    for (open, close) in [
        ("$$", "$$"),
        ("\\[", "\\]"),
        ("\\begin{displaymath}", "\\end{displaymath}"),
        ("\\begin{math}", "\\end{math}"),
    ] {
        let inner = s.strip_prefix(open).and_then(|s| s.strip_suffix(close));
        if let Some(inner) = inner.filter(|i| !i.contains('$')) {
            return (inner.trim().into(), !open.contains("{math}"));
        }
    }
    if !s.contains('$') {
        return (s.into(), s.contains("\\begin"));
    }
    let mut out = String::new();
    for (i, part) in s.replace("\\$", "\u{1}").split('$').enumerate() {
        let part = part.replace('\u{1}', "\\$");
        if part.is_empty() {
            continue;
        }
        if i % 2 == 1 {
            out.push_str(&part);
        } else {
            out.push_str(&format!("\\text{{{part}}}"));
        }
    }
    (out, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(tex: &str) -> Option<Drawn> {
        draw(tex, false, 32.0, 0xffffff, 0xff0000, &Arc::default())
    }

    #[test]
    fn formulas_stand_on_the_line_of_the_text() {
        let x = of("x").unwrap();
        let deep = of("\\frac{a}{b}").unwrap();
        assert!((x.baseline - x.image.height as f32).abs() < 4.0);
        assert!(deep.image.height as f32 > deep.baseline + 6.0);
        // In the colour asked for, on nothing.
        assert!(x.image.pixels.chunks(4).any(|p| p == [255; 4]));
        assert!(x.image.pixels.chunks(4).any(|p| p == [0; 4]));
        let red = |d: Drawn| {
            let any = |p: &[u8]| p[0] > 200 && p[1] == 0;
            d.image.pixels.chunks(4).any(any)
        };
        assert!(red(of("a + \\yedu{b}").unwrap()));
        assert!(!red(x));
    }

    #[test]
    fn old_spellings_work_and_nonsense_does_not_crash() {
        for tex in [
            "\\root 3 \\of {x+1}",
            "\\mbox{if } x",
            "\\newcommand{\\R}{\\mathbb{R}} \\R",
            "a &= b \\\\ c &= d",
            "\\ce{2H2 + O2 -> 2H2O}",
        ] {
            assert!(of(tex).is_some(), "{tex}");
        }
        for tex in ["\\frac{a}{", "", "\\nosuchthing{x}", "}{"] {
            assert!(of(tex).is_none(), "{tex}");
        }
        assert_eq!(from_latex("$x^2$"), ("x^2".into(), false));
        assert_eq!(from_latex("$$x$$"), ("x".into(), true));
        assert_eq!(
            from_latex("so $x$ is"),
            ("\\text{so }x\\text{ is}".into(), false)
        );
    }
}

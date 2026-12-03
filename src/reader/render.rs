//! A dictionary's glossaries for one word, laid out for the popup with the
//! reader's own engine: their structured content as HTML
//! ([`hanstat::dict::sc`]), styled by the dictionary's `styles.css` over a
//! small popup sheet, laid out at the popup's width as one long page.
//! Results are kept (by content, width, text size and which `<details>` are
//! open), so redrawing or scrolling the popup lays nothing out again.

use super::css::RuleSet;
use super::images::Images;
use super::layout::{self, ChapterLayout, Params};
use super::popup::Look;
use super::tree::{self, Chapter, Source};
use eframe::egui;
use hanstat::dict::lookup::{DictInfo, Gloss};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// The popup's own defaults, after the user-agent sheet and before the
/// dictionary's sheet, in `look`'s colours.
///
/// Gives dictionary entries comfortable vertical rhythm, and harmonises
/// Chinese Yomitan dictionaries' hardcoded dark chips (`#111` background,
/// `#454545` border) with the active theme's palette so they look crisp on
/// light and dark themes alike.
fn popup_sheet(look: &Look) -> String {
    let hex = |c: egui::Color32| format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b());
    let dark = look.dark;
    let bg = look.base;
    let mix = super::theme::mix;
    let on_bg = |c: egui::Color32| super::theme::readable(c, bg, 4.2);

    let subtle = hex(on_bg(look.subtle));
    let faint = hex(look.faint);
    let link = hex(on_bg(look.link));

    let simp_bg_c = mix(look.link, bg, if dark { 0.14 } else { 0.10 });
    let simp_bg = hex(simp_bg_c);
    let simp_bd = hex(mix(look.link, bg, if dark { 0.28 } else { 0.22 }));
    let simp_fg = hex(super::theme::readable(look.link, simp_bg_c, 4.2));

    let trad_bg_c = mix(look.red, bg, if dark { 0.14 } else { 0.10 });
    let trad_bg = hex(trad_bg_c);
    let trad_bd = hex(mix(look.red, bg, if dark { 0.28 } else { 0.22 }));
    let trad_fg = hex(super::theme::readable(look.red, trad_bg_c, 4.2));

    let var_bg_c = mix(look.orange, bg, if dark { 0.14 } else { 0.10 });
    let var_bg = hex(var_bg_c);
    let var_bd = hex(mix(look.orange, bg, if dark { 0.28 } else { 0.22 }));
    let var_fg = hex(super::theme::readable(look.orange, var_bg_c, 4.2));

    let pos_bg_c = mix(look.text, bg, if dark { 0.10 } else { 0.08 });
    let pos_bg = hex(pos_bg_c);
    let pos_bd = hex(mix(look.text, bg, if dark { 0.20 } else { 0.16 }));
    let pos_fg = hex(super::theme::readable(look.subtle, pos_bg_c, 4.2));

    let num_bg_c = mix(look.orange, bg, if dark { 0.20 } else { 0.14 });
    let num_bg = hex(num_bg_c);
    let num_fg = hex(super::theme::readable(look.orange, num_bg_c, 4.2));

    let ex_fg = hex(on_bg(mix(look.teal, look.subtle, 0.42)));
    let ex_badge_bg_c = mix(look.teal, bg, if dark { 0.15 } else { 0.11 });
    let ex_badge_bg = hex(ex_badge_bg_c);
    let ex_badge_bd = hex(mix(look.teal, bg, if dark { 0.28 } else { 0.22 }));
    let ex_badge_fg = hex(super::theme::readable(look.teal, ex_badge_bg_c, 4.2));

    let meta_bg = hex(mix(look.text, bg, if dark { 0.07 } else { 0.055 }));
    let meta_bd = hex(mix(look.text, bg, if dark { 0.16 } else { 0.14 }));
    let yellow_fg = hex(on_bg(look.yellow));
    let rule = hex(mix(look.text, bg, if dark { 0.18 } else { 0.15 }));

    format!(
        r#"
body {{ margin: 0; padding: 0 }}
.entry {{ margin: 0 0 0.45em 0 }}
.tags {{ display: inline-block; font-size: 0.76em; color: {pos_fg}; background: {pos_bg}; border: 1px solid {pos_bd}; border-radius: 0.3em; padding: 0.06em 0.4em; margin: 0 0.45em 0.15em 0; line-height: 1.15 }}
ul, ol, menu, dir {{ margin: 0.2em 0; padding-left: 1.25em }}
ul.glossary {{ list-style-type: disc }}
li {{ margin: 0.16em 0 }}
p, dl, figure {{ margin: 0.25em 0 }}
blockquote {{ margin: 0.25em 0 0.25em 1em }}
h1, h2, h3, h4, h5, h6 {{ margin: 0.28em 0 }}
details {{ margin: 0.28em 0 }}
summary, a[href] {{ color: {link} }}
table {{ margin: 0.2em 0 }}
[data-sc-cccedict="headword"] {{ display: inline-block; font-size: 0.84em; color: {subtle}; padding-right: 0.45em }}
.sep {{ color: {faint} }}

[data-sc-guifan="simp"],
[data-sc-hanyu7="simp"],
[data-sc-moedict="simplified-term"],
[data-sc-content="simplified-term"],
[data-sc-content="place-simplified"] {{
    background: {simp_bg} !important;
    color: {simp_fg} !important;
    border: 1px solid {simp_bd} !important;
    border-radius: 0.36em !important;
    padding: 0.16em 0.5em !important;
    font-size: 0.96em !important;
    font-weight: 600 !important;
    line-height: 1.15 !important;
    margin: 0.04em 0.45em 0.28em 0 !important;
}}

[data-sc-guifan="trad"],
[data-sc-hanyu7="trad"],
[data-sc-moedict="traditional-term"],
[data-sc-content="traditional-term"],
[data-sc-content="place-traditional"] {{
    background: {trad_bg} !important;
    color: {trad_fg} !important;
    border: 1px solid {trad_bd} !important;
    border-radius: 0.36em !important;
    padding: 0.16em 0.5em !important;
    font-size: 0.96em !important;
    font-weight: 600 !important;
    line-height: 1.15 !important;
    margin: 0.04em 0.45em 0.28em 0 !important;
}}

[data-sc-content="variant-term"] {{
    background: {var_bg} !important;
    color: {var_fg} !important;
    border: 1px solid {var_bd} !important;
    border-radius: 0.36em !important;
    padding: 0.16em 0.5em !important;
    font-size: 0.96em !important;
    font-weight: 600 !important;
    line-height: 1.15 !important;
    margin: 0.04em 0.45em 0.28em 0 !important;
}}

[data-sc-guifan="x-gram"],
[data-sc-guifan="x-g"],
[data-sc-guifan="x-m"],
[data-sc-hanyu7="ps"],
[data-sc-moedict="pos-label"] {{
    background: {pos_bg} !important;
    color: {pos_fg} !important;
    border: 1px solid {pos_bd} !important;
    border-radius: 0.32em !important;
    padding: 0.09em 0.42em !important;
    font-size: 0.80em !important;
    line-height: 1.1 !important;
    margin: 0.04em 0.48em 0.04em 0 !important;
}}

[data-sc-content="sense-number"] {{
    background: {num_bg} !important;
    color: {num_fg} !important;
    border: none !important;
    border-radius: 999px !important;
    padding: 0.08em 0.38em !important;
    min-width: 1.45em !important;
    font-size: 0.80em !important;
    font-weight: 600 !important;
    line-height: 1.15 !important;
    margin: 0.04em 0.48em 0.04em 0 !important;
}}

[data-sc-content="sense"],
[data-sc-guifan="dt"],
[data-sc-hanyu7="def"] {{
    margin: 0.30em 0 !important;
}}

[data-sc-guifan="dd"] {{
    color: {ex_fg} !important;
    margin: 0.14em 0 0.24em 0.2em !important;
}}

[data-sc-hanyu7="ex"],
[data-sc-moedict="definition-entry-example-content"] {{
    color: {ex_fg} !important;
}}

[data-sc-moedict="definition-entry-example-label"] {{
    background: {ex_badge_bg} !important;
    color: {ex_badge_fg} !important;
    border: 1px solid {ex_badge_bd} !important;
    border-radius: 0.30em !important;
    padding: 0.08em 0.36em !important;
    font-size: 0.80em !important;
    line-height: 1.1 !important;
    margin: 0.04em 0.42em 0.04em 0.1em !important;
}}

[data-sc-moedict="alt-reading-parent"],
[data-sc-moedict="mainland-reading-parent"],
[data-sc-moedict="word-belong-parent"],
[data-sc-moedict="sound-belong-parent"],
[data-sc-moedict="synonyms-parent"],
[data-sc-moedict="antonyms-parent"],
[data-sc-moedict="other-readings-parent"] {{
    background: {meta_bg} !important;
    border: 1px solid {meta_bd} !important;
    border-radius: 0.36em !important;
    padding: 0.16em 0.48em !important;
    font-size: 0.88em !important;
    margin: 0.12em 0.45em 0.22em 0 !important;
}}

[data-sc-moedict="synonyms-label"] {{ color: {simp_fg} !important; border-right-color: {rule} !important }}
[data-sc-moedict="antonyms-label"] {{ color: {trad_fg} !important; border-right-color: {rule} !important }}
[data-sc-moedict="other-readings-label"],
[data-sc-moedict="alt-reading-content"] {{ color: {yellow_fg} !important; border-right-color: {rule} !important }}
[data-sc-moedict="alt-reading-label"],
[data-sc-moedict="mainland-reading-label"],
[data-sc-moedict="word-belong-label"],
[data-sc-moedict="sound-belong-label"] {{ color: {subtle} !important; border-right-color: {rule} !important }}
[data-sc-content="examples"] > summary {{ color: {num_fg} !important }}
[data-sc-content="subsense"],
[data-sc-content="example"] {{ border-left-color: {rule} !important }}
"#
    )
}

const CACHE: usize = 160;

/// Time spent building entries (µs): HTML, parsing, styling, layout; and
/// how many (for measuring).
#[cfg(test)]
pub static STAGES: [std::sync::atomic::AtomicU64; 5] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 5];

#[cfg(test)]
fn stage(i: usize, since: std::time::Instant) -> std::time::Instant {
    let now = std::time::Instant::now();
    STAGES[i].fetch_add(
        (now - since).as_micros() as u64,
        std::sync::atomic::Ordering::Relaxed,
    );
    now
}

pub struct Entry {
    pub chapter: Chapter,
    pub layout: ChapterLayout,
    pub height: f32,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    content: u64,
    width: u32,
    size: u32,
    ppp: u32,
    fonts: (egui::FontFamily, egui::FontFamily, bool),
    open: Vec<u32>,
}

fn content_hash(dict_id: &str, glossaries: &[Gloss]) -> u64 {
    let mut h = hanstat::dict::xxh64::key(dict_id);
    h = hanstat::dict::xxh64::xxh64(&(glossaries.len() as u64).to_le_bytes(), h);
    for g in glossaries {
        h = hanstat::dict::xxh64::xxh64(g.def_tags.as_bytes(), h ^ 0x1);
        h = hanstat::dict::xxh64::xxh64(g.term_tags.as_bytes(), h ^ 0x2);
        match &g.json {
            Ok(j) => h = hanstat::dict::xxh64::xxh64(j.as_bytes(), h ^ 0x3),
            Err(e) => h = hanstat::dict::xxh64::xxh64(e.as_bytes(), h ^ 0x4),
        }
    }
    h
}

pub struct Renderer {
    ua: Arc<RuleSet>,
    sheets: HashMap<String, Arc<RuleSet>>,
    cache: HashMap<Key, (u64, Arc<Entry>)>,
    /// Font-atlas epoch the cached `Arc<Galley>` UV rectangles belong to.
    atlas_epoch: u64,
    tick: u64,
    pub images: Images,
    /// Each dictionary's folder, for its images.
    dirs: Arc<Mutex<HashMap<String, PathBuf>>>,
    /// The look `ua` and the entries kept are in.
    look: Option<Look>,
    /// Entries built so far (not found kept).
    pub builds: u64,
}

impl Renderer {
    pub fn new() -> Renderer {
        let dirs: Arc<Mutex<HashMap<String, PathBuf>>> = Arc::default();
        let d = dirs.clone();
        let images = Images::with_source(
            "dict",
            Arc::new(move |p: &str| {
                let (id, rest) = p.split_once('/')?;
                let dir = d.lock().unwrap().get(id)?.clone();
                hanstat::dict::store::read_media(&dir, rest)
            }),
        );
        let mut r = Renderer {
            ua: Arc::new(RuleSet::default()),
            sheets: HashMap::new(),
            cache: HashMap::new(),
            atlas_epoch: 0,
            tick: 0,
            images,
            dirs,
            look: None,
            builds: 0,
        };
        r.set_look(&Look::of(&super::theme::THEMES[0]));
        r
    }

    /// Draw in `look`: the popup's sheet in its colours, the entries laid
    /// out again (their colours are in their layout), greyscale images
    /// light on a dark popup.
    pub fn set_look(&mut self, look: &Look) {
        if self.look.as_ref() == Some(look) {
            return;
        }
        self.look = Some(*look);
        self.ua = Arc::new(tree::rules(&format!(
            "{}\n{}",
            super::style::UA_SHEET,
            popup_sheet(look)
        )));
        self.cache.clear();
        self.images.set_invert_grey(look.dark);
    }

    /// The dictionaries changed: their sheets, images and folders are read again.
    pub fn set_dicts(&mut self, dicts: &[DictInfo]) {
        self.sheets.clear();
        self.cache.clear();
        self.images.clear();
        let mut d = self.dirs.lock().unwrap();
        d.clear();
        for x in dicts {
            d.insert(x.id.clone(), x.dir.clone());
        }
    }

    /// `glossaries` of `dict` laid out at `params.content_w`, with the
    /// `<details>` numbered in `open` toggled.
    #[cfg(test)]
    pub fn part(
        &mut self,
        ctx: &egui::Context,
        dict: &DictInfo,
        glossaries: &[Gloss],
        open: &HashSet<u32>,
        params: &Params,
    ) -> Arc<Entry> {
        self.part_if(ctx, dict, glossaries, open, params, true)
            .expect("built when asked to")
    }

    /// [`Renderer::part`], but built only if `build`; otherwise only the
    /// one kept from before, if any (building one costs about a
    /// millisecond, most of it in laying out its text).
    pub fn part_if(
        &mut self,
        ctx: &egui::Context,
        dict: &DictInfo,
        glossaries: &[Gloss],
        open: &HashSet<u32>,
        params: &Params,
        build: bool,
    ) -> Option<Arc<Entry>> {
        #[cfg(test)]
        let t = std::time::Instant::now();
        let epoch = super::fonts::atlas_epoch(ctx);
        if self.atlas_epoch != epoch {
            self.cache.clear();
            self.atlas_epoch = epoch;
        }
        let mut open_v: Vec<u32> = open.iter().copied().collect();
        open_v.sort_unstable();
        let key = Key {
            content: content_hash(&dict.id, glossaries),
            width: params.content_w.to_bits(),
            size: params.base.to_bits(),
            ppp: ctx.pixels_per_point().to_bits(),
            fonts: (
                params.fonts.sans.clone(),
                params.fonts.sans_bold.clone(),
                params.fonts.sans_faux_bold,
            ),
            open: open_v,
        };
        if let Some((used, entry)) = self.cache.get_mut(&key) {
            self.tick += 1;
            *used = self.tick;
            return Some(entry.clone());
        }
        if !build {
            return None;
        }
        #[cfg(test)]
        STAGES[4].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut html = String::from("<html><body><div class=\"entries\">");
        for g in glossaries {
            html.push_str("<div class=\"entry\">");
            let tags: Vec<&str> = g
                .def_tags
                .split_whitespace()
                .chain(g.term_tags.split_whitespace())
                .collect();
            if !tags.is_empty() {
                html.push_str("<span class=\"tags\">");
                hanstat::dict::sc::escape(&tags.join(" · "), &mut html);
                html.push_str("</span>");
            }
            match &g.json {
                Ok(j) => {
                    if hanstat::dict::sc::glossary(j, &mut html).is_err() {
                        html.push_str("(unreadable entry)");
                    }
                }
                Err(e) => hanstat::dict::sc::escape(e, &mut html),
            }
            html.push_str("</div>");
        }
        html.push_str("</div></body></html>");
        #[cfg(test)]
        let t = stage(0, t);
        let sheet = self
            .sheets
            .entry(dict.id.clone())
            .or_insert_with(|| Arc::new(tree::rules(&dict.styles)))
            .clone();
        let doc = scraper::Html::parse_document(&html);
        #[cfg(test)]
        let t = stage(1, t);
        let chapter = tree::build_doc(
            &doc,
            &self.ua,
            &sheet,
            Source::Popup {
                open: open.clone(),
                media: format!("{}/", dict.id),
                ink: params.text,
            },
        );
        #[cfg(test)]
        let t = stage(2, t);
        let images = &mut self.images;
        let layout = ctx.fonts_mut(|f| layout::layout(&chapter, params, f, images));
        #[cfg(test)]
        stage(3, t);
        let height = layout.flow_height();
        let e = Arc::new(Entry {
            chapter,
            layout,
            height,
        });
        if self.cache.len() >= CACHE
            && let Some(oldest) = self
                .cache
                .iter()
                .min_by_key(|(_, (u, _))| *u)
                .map(|(k, _)| k.clone())
        {
            self.cache.remove(&oldest);
        }
        self.tick += 1;
        self.builds += 1;
        self.cache.insert(key, (self.tick, e.clone()));
        Some(e)
    }
}

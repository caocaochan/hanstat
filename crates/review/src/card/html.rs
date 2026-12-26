//! The HTML of a field or a filled template as blocks. Reads what decks use
//! and leaves out everything that would style, run or load something.

use super::*;
use ego_tree::NodeRef;
use scraper::{Html, Node};
use std::borrow::Cow;
use std::collections::HashSet;

/// Deeper markup than that isn't read: it comes from a deck.
const DEEP: usize = 200;

/// Collects what is found on the way.
pub(super) struct Reader<'a> {
    pub files: &'a dyn Files,
    pub to: &'a mut Drawn,
    /// Classes and ids that the deck's CSS hides.
    pub hidden: HashSet<String>,
    pub blurred: bool,
    /// Colours mark the word in a sentence.
    pub marks: bool,
    /// Text of a field with a dictionary's markup becomes [`Block::Gloss`].
    pub glosses: bool,
}

impl<'a> Reader<'a> {
    pub fn new(files: &'a dyn Files, note: &Note, to: &'a mut Drawn) -> Self {
        let blurred = note.tags.iter().any(|t| t.eq_ignore_ascii_case("nsfw"));
        Self {
            files,
            to,
            hidden: HashSet::new(),
            blurred,
            marks: false,
            glosses: true,
        }
    }

    pub fn blocks(&mut self, html: &str, style: Style) -> Vec<Block> {
        let (html, lifted) = lift(html);
        let html = Html::parse_fragment(&shallow(&html));
        let mut flow = Flow {
            r: self,
            lifted: &lifted,
            style,
            blocks: vec![],
            lines: vec![],
            line: Line::default(),
            lists: vec![],
            pre: false,
            center: false,
            marker: String::new(),
        };
        flow.children(*html.root_element(), &Span::default(), 0);
        flow.end_text();
        flow.blocks
    }

    /// Only text, on however many lines.
    pub fn lines(&mut self, html: &str) -> Vec<Line> {
        lines(self.blocks(html, Style::Body))
    }

    /// Only the pictures.
    pub fn pictures(&mut self, html: &str) -> Vec<Picture> {
        let mut out = vec![];
        pictures(self.blocks(html, Style::Body), &mut out);
        out
    }

    /// Only the sounds, as places in the list.
    pub fn sounds(&mut self, html: &str) -> Vec<usize> {
        let blocks = self.blocks(html, Style::Body);
        heard(&blocks)
    }

    fn sound(&mut self, sound: Sound) -> usize {
        if let Some(same) = self.to.sounds.iter().position(|s| *s == sound) {
            return same;
        }
        self.to.sounds.push(sound);
        self.to.sounds.len() - 1
    }

    fn file_sound(&mut self, name: &str) -> usize {
        let found = self.files.file(name);
        let ending = name
            .rsplit_once('.')
            .map_or("", |e| e.1)
            .to_ascii_lowercase();
        let video = ["mp4", "webm", "mkv", "avi", "mov", "m4v", "mpg", "mpeg"];
        self.sound(Sound {
            name: name.into(),
            file: found.map(|f| f.0),
            video: video.contains(&ending.as_str()),
            ..Sound::default()
        })
    }

    fn picture(&self, name: &str) -> Picture {
        let name = name.trim();
        let mut p = Picture {
            name: name.into(),
            blurred: self.blurred,
            ..Picture::default()
        };
        if let Some((file, ending)) = self.files.file(name) {
            (p.width, p.height, p.ending) = picture::size(&file, &ending);
            p.file = Some(file);
        }
        p
    }
}

/// All text of the blocks, in one list of lines.
pub(super) fn lines(blocks: Vec<Block>) -> Vec<Line> {
    let mut out = vec![];
    for b in blocks {
        match b {
            Block::Word { lines, .. } | Block::Text { lines, .. } => out.extend(lines),
            Block::Table { rows } => {
                for row in rows {
                    let mut line = Line::default();
                    for cell in row {
                        for l in cell.lines {
                            if !line.spans.is_empty() {
                                line.spans.push(text("  "));
                            }
                            line.spans.extend(l.spans);
                        }
                    }
                    out.push(line);
                }
            }
            Block::Split { blocks, .. } => out.extend(lines(blocks)),
            Block::Folds { folds } => out.extend(folds.into_iter().flat_map(|f| lines(f.blocks))),
            Block::Pictures { pictures } => {
                out.extend(pictures.into_iter().map(|p| Line {
                    spans: vec![Span {
                        picture: Some(Box::new(p)),
                        ..Span::default()
                    }],
                    ..Line::default()
                }));
            }
            _ => {}
        }
    }
    out
}

fn pictures(blocks: Vec<Block>, out: &mut Vec<Picture>) {
    for b in blocks {
        match b {
            Block::Pictures { pictures } => out.extend(pictures),
            Block::Text { lines, .. } => out.extend(
                lines
                    .into_iter()
                    .flat_map(|l| l.spans)
                    .filter_map(|s| s.picture.map(|p| *p)),
            ),
            Block::Table { rows } => {
                let lines = rows.into_iter().flatten().flat_map(|c| c.lines).collect();
                let style = Style::Body;
                pictures(vec![Block::Text { style, lines }], out);
            }
            Block::Folds { folds } => {
                for f in folds {
                    pictures(f.blocks, out);
                }
            }
            _ => {}
        }
    }
}

pub(super) fn text(s: &str) -> Span {
    Span {
        text: s.into(),
        ..Span::default()
    }
}

/// What stands in the text but isn't markup: sounds and formulas.
#[derive(Debug, PartialEq)]
enum Lifted {
    Sound(String),
    Say { lang: String, text: String },
    Formula(Formula),
}

/// Puts empty elements in the place of formulas and sounds, as `<` and line
/// breaks mean something else inside them.
fn lift(html: &str) -> (String, Vec<Lifted>) {
    const MATH: [(&str, &str, bool); 6] = [
        ("\\(", "\\)", false),
        ("\\[", "\\]", true),
        ("[$]", "[/$]", false),
        ("[$$]", "[/$$]", true),
        ("[latex]", "[/latex]", false),
        ("<anki-mathjax", "</anki-mathjax>", false),
    ];
    let mut out = String::with_capacity(html.len());
    let mut found = vec![];
    let mut rest = html;
    // Whether an end is still to come: looked for once, not at every start.
    let mut ends = [true; MATH.len() + 2];
    let mut upto = |i: usize, s: &str, end: &str| {
        let found = if ends[i] { s.find(end) } else { None };
        ends[i] = found.is_some();
        found
    };
    'text: while let Some(at) = rest.find(['<', '\\', '[']) {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        for (i, (open, close, display)) in MATH.into_iter().enumerate() {
            let Some(inner) = rest.strip_prefix(open) else {
                continue;
            };
            let Some(end) = upto(i, inner, close) else {
                continue;
            };
            let (mut tex, mut display) = (&inner[..end], display);
            if open.starts_with('<') {
                let Some((tag, body)) = tex.split_once('>') else {
                    continue;
                };
                display = tag.contains("block=\"true\"");
                tex = body;
            }
            rest = &inner[end + close.len()..];
            let mut tex = plain(tex);
            if open == "[latex]" {
                (tex, display) = formula::from_latex(&tex);
            }
            if !tex.trim().is_empty() {
                out.push_str(&format!("<yd-x n=\"{}\"></yd-x>", found.len()));
                found.push(Lifted::Formula(Formula { tex, display }));
            }
            continue 'text;
        }
        if let Some(inner) = rest.strip_prefix("[sound:")
            && let Some(end) = upto(MATH.len(), inner, "]")
        {
            out.push_str(&format!("<yd-x n=\"{}\"></yd-x>", found.len()));
            let name = crate::search::unescape(inner[..end].trim());
            found.push(Lifted::Sound(name));
            rest = &inner[end + 1..];
            continue;
        }
        if let Some(inner) = rest.strip_prefix("[anki:tts")
            && let Some((head, body)) = inner.split_once(']')
            && let Some(end) = upto(MATH.len() + 1, body, "[/anki:tts]")
        {
            let lang = head
                .split_whitespace()
                .find_map(|p| p.strip_prefix("lang="))
                .unwrap_or_default();
            out.push_str(&format!("<yd-x n=\"{}\"></yd-x>", found.len()));
            found.push(Lifted::Say {
                lang: lang.replace('_', "-"),
                text: plain(&body[..end]),
            });
            rest = &body[end + "[/anki:tts]".len()..];
            continue;
        }
        let end = if rest.starts_with('<') {
            tag(rest).unwrap_or(rest.len())
        } else {
            1
        };
        out.push_str(&rest[..end]);
        rest = &rest[end..];
    }
    out.push_str(rest);
    (out, found)
}

/// How long the tag, comment, script or style at the start of `s` is. `None`
/// for a tag without an end: nothing after it is shown.
pub(super) fn tag(s: &str) -> Option<usize> {
    let whole = |end: &str| {
        let mut at = s.as_bytes().windows(end.len());
        let found = at.position(|w| w.eq_ignore_ascii_case(end.as_bytes()));
        Some(found.map_or(s.len(), |e| e + end.len()))
    };
    if s.starts_with("<!--") {
        return whole("-->");
    }
    let is = |t: &str| {
        s.get(1..=t.len())
            .is_some_and(|n| n.eq_ignore_ascii_case(t))
            && !s[t.len() + 1..].starts_with(|c: char| c.is_ascii_alphanumeric())
    };
    if is("script") {
        return whole("</script>");
    }
    if is("style") {
        return whole("</style>");
    }
    if !s[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/') {
        return Some(1);
    }
    let mut quote = None;
    for (i, c) in s.char_indices().skip(1) {
        match (quote, c) {
            (None, '>') => return Some(i + 1),
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if q == c => quote = None,
            _ => {}
        }
    }
    None
}

/// Leaves out tags that lie too deep: reading them would take seconds.
fn shallow(html: &str) -> Cow<'_, str> {
    const MOST: usize = 1000;
    if html.matches('<').take(MOST + 1).count() <= MOST {
        return html.into();
    }
    let (mut out, mut rest, mut deep) = (String::with_capacity(html.len()), html, 0usize);
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let Some(end) = tag(rest) else { break };
        let (this, more) = rest.split_at(end);
        rest = more;
        let name = this[1..].split(|c: char| !c.is_ascii_alphanumeric()).next();
        let name = name.unwrap_or_default().to_ascii_lowercase();
        // Those that end by themselves.
        let alone = [
            "", "br", "hr", "img", "li", "p", "td", "th", "tr", "dt", "dd", "wbr",
        ];
        if this.starts_with("</") {
            deep = deep.saturating_sub(1);
        } else if !alone.contains(&name.as_str()) {
            deep += 1;
            if deep > MOST {
                continue;
            }
        }
        out.push_str(this);
    }
    if !rest.starts_with('<') {
        out.push_str(rest);
    }
    out.into()
}

/// Only the text, lines apart.
pub(super) fn plain(html: &str) -> String {
    if !html.contains(['<', '&']) {
        return html.trim().into();
    }
    fn walk(node: NodeRef<Node>, out: &mut String, deep: usize) {
        if deep > DEEP {
            return;
        }
        for n in node.children() {
            match n.value() {
                Node::Text(t) => out.push_str(t),
                Node::Element(e) => match e.name() {
                    "script" | "style" | "rt" | "rp" | "template" => {}
                    "br" => out.push('\n'),
                    name => {
                        let block = is_block(name);
                        if block && !out.is_empty() && !out.ends_with('\n') {
                            out.push('\n');
                        }
                        if matches!(name, "td" | "th") && !out.is_empty() && !out.ends_with('\n') {
                            out.push(' ');
                        }
                        walk(n, out, deep + 1);
                        if block && !out.ends_with('\n') {
                            out.push('\n');
                        }
                    }
                },
                _ => {}
            }
        }
    }
    let mut out = String::new();
    walk(
        *Html::parse_fragment(&shallow(html)).root_element(),
        &mut out,
        0,
    );
    out.replace('\u{a0}', " ").trim().into()
}

fn is_block(name: &str) -> bool {
    matches!(
        name,
        "div"
            | "p"
            | "li"
            | "ul"
            | "ol"
            | "dl"
            | "dt"
            | "dd"
            | "tr"
            | "table"
            | "blockquote"
            | "pre"
            | "center"
            | "section"
            | "article"
            | "header"
            | "footer"
            | "main"
            | "nav"
            | "aside"
            | "figure"
            | "figcaption"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "details"
            | "summary"
    )
}

struct Flow<'r, 'a> {
    r: &'r mut Reader<'a>,
    lifted: &'r [Lifted],
    style: Style,
    blocks: Vec<Block>,
    lines: Vec<Line>,
    line: Line,
    /// The next number, 0 for bullets.
    lists: Vec<u32>,
    pre: bool,
    center: bool,
    /// Of the item that has just begun.
    marker: String,
}

/// `property: value` pairs, small letters.
fn styles(e: &scraper::node::Element) -> Vec<(String, String)> {
    e.attr("style")
        .unwrap_or_default()
        .split(';')
        .filter_map(|d| d.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_ascii_lowercase()))
        .collect()
}

/// Neither black, white nor grey: it is there to mark something.
fn is_colour(v: &str) -> bool {
    let dull = [
        "",
        "black",
        "white",
        "gray",
        "grey",
        "silver",
        "dimgray",
        "dimgrey",
        "darkgray",
        "darkgrey",
        "lightgray",
        "lightgrey",
        "inherit",
        "initial",
        "unset",
        "transparent",
        "currentcolor",
        "canvas",
        "canvastext",
    ];
    if dull.contains(&v) || v.starts_with("var(") {
        return false;
    }
    let parts: Option<Vec<u32>> = if let Some(hex) = v.strip_prefix('#') {
        let wide = if hex.len() >= 6 { 2 } else { 1 };
        (0..3)
            .map(|i| u32::from_str_radix(hex.get(i * wide..(i + 1) * wide)?, 16).ok())
            .map(|p| p.map(|p| if wide == 1 { p * 17 } else { p }))
            .collect()
    } else if let Some((_, inner)) = v.split_once("rgb") {
        let inner = inner.trim_start_matches(['a', '(']);
        inner
            .split([',', ' ', '/', ')'])
            .filter(|p| !p.is_empty())
            .take(3)
            .map(|p| p.parse::<f32>().ok().map(|p| p as u32))
            .collect()
    } else {
        // A name such as `red`.
        return v.chars().all(|c| c.is_ascii_alphabetic());
    };
    let Some(p) = parts.filter(|p| p.len() == 3) else {
        return false;
    };
    p.iter().max().unwrap_or(&0) - p.iter().min().unwrap_or(&0) > 48
}

impl Flow<'_, '_> {
    fn children(&mut self, node: NodeRef<Node>, look: &Span, deep: usize) {
        if deep > DEEP {
            return;
        }
        for n in node.children() {
            match n.value() {
                Node::Text(t) => self.text(t, look),
                Node::Element(e) => self.element(n, e, look, deep),
                _ => {}
            }
        }
    }

    fn text(&mut self, t: &str, look: &Span) {
        if self.pre {
            for (i, part) in t.split('\n').enumerate() {
                if i > 0 {
                    self.break_line();
                }
                self.push(part, look);
            }
            return;
        }
        let mut out = String::with_capacity(t.len());
        for c in t.chars() {
            if matches!(c, ' ' | '\n' | '\t' | '\r') {
                let last = out.chars().last().or_else(|| {
                    let s = self.line.spans.last()?;
                    s.text.chars().last().or(Some('x'))
                });
                if last.is_some_and(|l| l != ' ') {
                    out.push(' ');
                }
            } else {
                out.push(if c == '\u{a0}' { ' ' } else { c });
            }
        }
        self.push(&out, look);
    }

    fn push(&mut self, t: &str, look: &Span) {
        if t.is_empty() {
            return;
        }
        let span = Span {
            text: t.into(),
            ..look.clone()
        };
        match self.line.spans.last_mut() {
            Some(last) if last.alike(&span) => last.text.push_str(t),
            _ => self.object(span),
        }
    }

    fn object(&mut self, span: Span) {
        if self.line.spans.is_empty() {
            self.line.marker = std::mem::take(&mut self.marker);
            self.line.depth = self.lists.len() as u32;
            self.line.center = self.center;
        }
        self.line.spans.push(span);
    }

    /// The line is over if there is something on it.
    fn end_line(&mut self) {
        let mut line = std::mem::take(&mut self.line);
        while let Some(last) = line.spans.last_mut() {
            if !last.is_text() || last.ruby.is_some() {
                break;
            }
            last.text.truncate(last.text.trim_end_matches(' ').len());
            if !last.text.is_empty() {
                break;
            }
            line.spans.pop();
        }
        if !line.spans.is_empty() {
            self.lines.push(line);
        }
    }

    /// A line break in the text: two of them leave one line empty.
    fn break_line(&mut self) {
        let before = self.lines.len();
        self.end_line();
        let empty = self.lines.last().is_none_or(|l| l.spans.is_empty());
        if self.lines.len() == before && !empty {
            self.lines.push(Line::default());
        }
    }

    fn end_text(&mut self) {
        self.end_line();
        while self.lines.last().is_some_and(|l| l.spans.is_empty()) {
            self.lines.pop();
        }
        if !self.lines.is_empty() {
            self.blocks.push(Block::Text {
                style: self.style,
                lines: std::mem::take(&mut self.lines),
            });
        }
    }

    fn block(&mut self, b: Block) {
        self.end_text();
        if let (Some(Block::Pictures { pictures }), Block::Pictures { pictures: more }) =
            (self.blocks.last_mut(), &b)
        {
            pictures.extend(more.iter().cloned());
            return;
        }
        self.blocks.push(b);
    }

    /// The blocks of a part, apart from those so far.
    fn part(&mut self, n: NodeRef<Node>, look: &Span, deep: usize) -> Vec<Block> {
        self.end_line();
        let blocks = std::mem::take(&mut self.blocks);
        let lines = std::mem::take(&mut self.lines);
        let lists = std::mem::take(&mut self.lists);
        self.children(n, look, deep + 1);
        self.end_text();
        self.lists = lists;
        self.lines = lines;
        std::mem::replace(&mut self.blocks, blocks)
    }

    fn element(&mut self, n: NodeRef<Node>, e: &scraper::node::Element, look: &Span, deep: usize) {
        let name = e.name();
        let css = styles(e);
        let style = |k: &str| css.iter().find(|s| s.0 == k).map(|s| s.1.as_str());
        let class = |c: &str| e.classes().any(|o| o.eq_ignore_ascii_case(c));
        let gone = style("display") == Some("none")
            || style("visibility") == Some("hidden")
            || e.attr("hidden").is_some()
            || e.attr("aria-hidden") == Some("true")
            || class("hidden")
            || e.classes()
                .any(|c| self.r.hidden.contains(&format!(".{c}")))
            || e.id()
                .is_some_and(|i| self.r.hidden.contains(&format!("#{i}")));
        if gone {
            return;
        }
        let mut look = look.clone();
        match style("font-weight") {
            Some("normal" | "400") => look.bold = false,
            Some(w) if w.starts_with("bold") || w.parse().is_ok_and(|w: u32| w >= 600) => {
                look.bold = true;
            }
            _ => {}
        }
        if style("font-style") == Some("italic") {
            look.italic = true;
        }
        for d in [style("text-decoration"), style("text-decoration-line")] {
            look.underline |= d.is_some_and(|d| d.contains("underline"));
            look.strike |= d.is_some_and(|d| d.contains("line-through"));
        }
        match style("vertical-align") {
            Some("super") => look.sup = true,
            Some("sub") => look.sub = true,
            _ => {}
        }
        let coloured = [style("color"), style("background-color"), e.attr("color")];
        let marked = coloured
            .iter()
            .flatten()
            .any(|c| is_colour(&c.to_ascii_lowercase()));
        if class("highlight") || class("cloze") || name == "mark" || (self.r.marks && marked) {
            look.accent = true;
        }
        let center = self.center;
        match style("text-align").or(e.attr("align")) {
            Some("center") => self.center = true,
            Some("left" | "start" | "right" | "end") => self.center = false,
            _ => {}
        }
        match name {
            "script" | "style" | "template" | "head" | "title" | "iframe" | "object" | "embed"
            | "svg" | "math" | "canvas" | "input" | "button" | "select" | "textarea" | "rt"
            | "rp" | "noscript" | "link" | "meta" => {}
            "br" => self.break_line(),
            "hr" => self.block(Block::Rule),
            "yd-x" => self.lifted(e),
            "yd-gap" => {
                let hint = plain(e.attr("hint").unwrap_or_default());
                let hint = if hint.is_empty() { "…".into() } else { hint };
                self.object(Span {
                    text: format!("[{hint}]"),
                    accent: true,
                    bold: true,
                    ..look
                });
            }
            "yd-open" => {
                look.accent = true;
                look.bold = true;
                self.children(n, &look, deep + 1);
            }
            "yd-type" => self.block(Block::Type),
            "img" => self.image(e),
            "audio" | "video" | "source" => {
                if let Some(src) = e.attr("src") {
                    let at = self.r.file_sound(src);
                    self.object(Span {
                        sound: Some(at),
                        ..Span::default()
                    });
                }
                self.children(n, &look, deep + 1);
            }
            "ruby" => self.ruby(n, &look, deep),
            "table" => self.table(n, &look, deep),
            "ul" | "ol" => {
                self.end_line();
                if self.r.glosses && gloss::is(n) {
                    return self.gloss(n);
                }
                let from = e.attr("start").and_then(|s| s.parse().ok()).unwrap_or(1);
                self.lists.push(if name == "ol" { from } else { 0 });
                self.children(n, &look, deep + 1);
                self.end_line();
                self.lists.pop();
            }
            "li" => {
                self.end_line();
                let plain = style("list-style-type").or(style("list-style")) == Some("none");
                self.marker = match self.lists.last_mut() {
                    _ if plain => String::new(),
                    Some(0) | None => "•".into(),
                    Some(next) => {
                        *next = next.saturating_add(1);
                        format!("{}.", *next - 1)
                    }
                };
                self.children(n, &look, deep + 1);
                self.end_line();
                self.marker.clear();
            }
            "details" | "yd-hint" => self.fold(n, e, &look, deep),
            _ => {
                if self.r.glosses && gloss::is(n) {
                    return self.gloss(n);
                }
                let block = match style("display") {
                    Some("block" | "flex" | "grid") => true,
                    Some("inline" | "inline-block" | "contents") => false,
                    _ => is_block(name),
                };
                match name {
                    "b" | "strong" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "dt" | "th" => {
                        look.bold = true;
                    }
                    "i" | "em" | "cite" | "dfn" | "var" => look.italic = true,
                    "u" | "ins" => look.underline = true,
                    "s" | "strike" | "del" => look.strike = true,
                    "sup" => look.sup = true,
                    "sub" => look.sub = true,
                    "small" => look.small = true,
                    "code" | "kbd" | "samp" | "tt" => look.mono = true,
                    "center" => self.center = true,
                    "a" => {
                        let url = e.attr("href").unwrap_or_default().trim();
                        let lower = url.to_ascii_lowercase();
                        if lower.starts_with("https://") || lower.starts_with("http://") {
                            look.link = Some(url.into());
                        }
                    }
                    _ => {}
                }
                let pre = self.pre;
                self.pre |= name == "pre";
                if name == "pre" {
                    look.mono = true;
                }
                if block {
                    self.end_line();
                }
                self.children(n, &look, deep + 1);
                if block {
                    self.end_line();
                }
                self.pre = pre;
            }
        }
        self.center = center;
    }

    fn lifted(&mut self, e: &scraper::node::Element) {
        let at = e.attr("n").and_then(|n| n.parse::<usize>().ok());
        let Some(what) = at.and_then(|n| self.lifted.get(n)) else {
            return;
        };
        match what {
            Lifted::Sound(name) => {
                let sound = Some(self.r.file_sound(name));
                self.object(Span {
                    sound,
                    ..Span::default()
                });
            }
            Lifted::Say { lang, text } => {
                let sound = self.r.sound(Sound {
                    say: Some(text.clone()),
                    lang: (!lang.is_empty()).then(|| lang.clone()),
                    ..Sound::default()
                });
                self.object(Span {
                    sound: Some(sound),
                    ..Span::default()
                });
            }
            Lifted::Formula(f) => {
                if f.display {
                    self.end_line();
                }
                self.object(Span {
                    formula: Some(f.clone()),
                    ..Span::default()
                });
                if f.display {
                    self.line.center = true;
                    self.end_line();
                }
            }
        }
    }

    fn image(&mut self, e: &scraper::node::Element) {
        let Some(src) = e.attr("src").map(str::trim).filter(|s| !s.is_empty()) else {
            return;
        };
        if src.len() >= 5 && src[..5].eq_ignore_ascii_case("data:") {
            return;
        }
        let mut p = self.r.picture(src);
        p.blurred |= e.classes().any(|c| c.eq_ignore_ascii_case("nsfw"));
        // A character drawn as a picture stands in the text.
        let small = p.height > 0 && p.height <= 48 && p.width <= 96;
        if small && !self.line.spans.is_empty() {
            self.object(Span {
                picture: Some(Box::new(p)),
                ..Span::default()
            });
        } else {
            self.block(Block::Pictures { pictures: vec![p] });
        }
    }

    fn ruby(&mut self, n: NodeRef<Node>, look: &Span, deep: usize) {
        // Base and reading may alternate: 漢<rt>かん</rt>字<rt>じ</rt>.
        let mut base = String::new();
        let mut accent = look.accent;
        for c in n.children() {
            let rt = c.value().as_element().is_some_and(|e| e.name() == "rt");
            if !rt {
                match c.value() {
                    Node::Text(t) => base.push_str(t.trim()),
                    Node::Element(e) if e.name() == "rp" => {}
                    Node::Element(e) => {
                        accent |= e.name() == "yd-open";
                        base.push_str(&inner_text(c, deep));
                    }
                    _ => {}
                }
                continue;
            }
            let over = inner_text(c, deep);
            let base = std::mem::take(&mut base);
            if over.trim().is_empty() || base.is_empty() {
                self.push(&base, look);
                continue;
            }
            self.object(Span {
                text: base,
                ruby: Some(over.trim().into()),
                accent,
                ..look.clone()
            });
        }
        self.push(&base, look);
    }

    fn table(&mut self, n: NodeRef<Node>, look: &Span, deep: usize) {
        let mut rows: Vec<Vec<Cell>> = vec![];
        let mut left = 2000;
        for tr in n.descendants() {
            let Some("tr") = tr.value().as_element().map(|e| e.name()) else {
                continue;
            };
            // Of this table, not of one inside it.
            let own = tr.ancestors().find_map(|a| {
                let e = a.value().as_element()?;
                (e.name() == "table").then_some(a.id())
            });
            if own != Some(n.id()) {
                continue;
            }
            let mut row = vec![];
            for c in tr.children() {
                let Some(e) = c.value().as_element() else {
                    continue;
                };
                if !matches!(e.name(), "td" | "th") || left == 0 {
                    continue;
                }
                left -= 1;
                let head = e.name() == "th";
                let mut look = look.clone();
                look.bold |= head;
                let blocks = self.part(c, &look, deep + 1);
                let wide = e.attr("colspan").and_then(|w| w.parse().ok()).unwrap_or(1);
                row.push(Cell {
                    lines: lines(blocks),
                    head,
                    wide: u32::clamp(wide, 1, 20),
                });
            }
            if !row.is_empty() {
                rows.push(row);
            }
        }
        rows.retain(|r| r.iter().any(|c| !c.lines.is_empty()));
        if rows.is_empty() {
            return;
        }
        // One column is only layout.
        if rows.iter().all(|r| r.len() == 1) {
            self.end_line();
            let cells = rows.into_iter().flatten();
            self.lines.extend(cells.flat_map(|c| c.lines));
            return;
        }
        self.block(Block::Table { rows });
    }

    fn fold(&mut self, n: NodeRef<Node>, e: &scraper::node::Element, look: &Span, deep: usize) {
        let summary = n.children().find(|c| {
            c.value()
                .as_element()
                .is_some_and(|e| e.name() == "summary")
        });
        let title = match (e.attr("title"), summary) {
            (Some(t), _) if e.name() == "yd-hint" => t.into(),
            (_, Some(s)) => inner_text(s, deep),
            _ => String::new(),
        };
        let mut blocks = self.part(n, look, deep);
        if let (Some(_), Some(Block::Text { lines, .. })) = (summary, blocks.first_mut()) {
            // The summary itself came along.
            if plain_line(&lines[0]).trim() == title.trim() {
                lines.remove(0);
            }
            if lines.is_empty() {
                blocks.remove(0);
            }
        }
        if blocks.is_empty() {
            return;
        }
        let fold = Fold {
            title: match title.trim() {
                "" => "More".into(),
                t => t.into(),
            },
            open: e.attr("open").is_some(),
            blocks,
            note: String::new(),
        };
        self.end_text();
        if let Some(Block::Folds { folds }) = self.blocks.last_mut() {
            folds.push(fold);
        } else {
            self.blocks.push(Block::Folds { folds: vec![fold] });
        }
    }

    fn gloss(&mut self, n: NodeRef<Node>) {
        self.end_text();
        for (title, lines) in gloss::read(n) {
            self.r.to.glosses.push(lines);
            let at = self.r.to.glosses.len() - 1;
            self.blocks.push(Block::Gloss { title, at });
        }
    }
}

fn inner_text(n: NodeRef<Node>, deep: usize) -> String {
    let mut out = String::new();
    for d in n.descendants() {
        if let Node::Text(t) = d.value()
            && deep < DEEP
        {
            out.push_str(t);
        }
    }
    out.trim().into()
}

pub(super) fn plain_line(l: &Line) -> String {
    l.spans.iter().map(|s| s.text.as_str()).collect()
}

/// Classes and ids a deck's CSS hides, such as `.extra{display:none}`.
/// Selectors of more than one part are left alone.
pub(super) fn hidden(css: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    // Strip `/* ... */` CSS comments so commented-out rules never hide content.
    let mut stripped = String::with_capacity(css.len());
    let mut src = css;
    while let Some((before, after)) = src.split_once("/*") {
        stripped.push_str(before);
        match after.split_once("*/") {
            Some((_, tail)) => src = tail,
            None => {
                src = "";
                break;
            }
        }
    }
    stripped.push_str(src);
    let mut rest = stripped.as_str();
    while let Some((selector, after)) = rest.split_once('{') {
        let Some((body, more)) = after.split_once('}') else {
            break;
        };
        rest = more;
        let body: String = body.chars().filter(|c| !c.is_whitespace()).collect();
        if !body.to_ascii_lowercase().contains("display:none") {
            continue;
        }
        let selector = selector.rsplit(['}', '/', ';']).next().unwrap_or_default();
        for s in selector.split(',') {
            let s = s.trim();
            let name = s.strip_prefix(['.', '#']).unwrap_or_default();
            let fine = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_');
            if !name.is_empty() && name.chars().all(fine) {
                out.insert(s.to_owned());
            }
        }
    }
    out
}

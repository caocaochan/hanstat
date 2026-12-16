//! Aozora Bunko notation (青空文庫の注記) in plain-text books: ruby, emphasis
//! dots, headings, indents, page breaks, tate-chu-yoko and gaiji notes. Web
//! novel sites use the same ruby notation (`｜漢字《かんじ》`).
//!
//! The rules follow Aozora Bunko's notation list (注記一覧,
//! <https://www.aozora.gr.jp/annotation/>). Notation that isn't understood is
//! hidden, never shown raw. Analysis reads [`Block::plain`] (the base text,
//! ruby left out); the reader reads [`Block::xhtml`]. Both hold the same
//! characters in the same order, so reader positions and counts agree.

/// A parsed Aozora text.
#[derive(Debug, Default)]
pub struct Doc {
    /// The first line: Aozora files start with the title, then the author.
    pub title: Option<String>,
    pub blocks: Vec<Block>,
    /// The bibliographic notes from `底本：` on: shown, never counted.
    pub colophon: Vec<Block>,
}

/// One line of the text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Block {
    /// 1 大見出し, 2 中見出し, 3 小見出し.
    pub heading: Option<u8>,
    /// 字下げ, in em from the line start.
    pub indent: u16,
    /// The first line's indent relative to [`Block::indent`] (折り返して…).
    pub first: i16,
    /// 地付き / 地からN字上げ: aligned to the line end, this many em short of it.
    pub end: Option<u16>,
    /// 改ページ and the like before this line.
    pub break_before: bool,
    /// Blank lines before this one.
    pub space_before: bool,
    /// N段階大きな/小さな文字.
    pub size: i8,
    pub atoms: Vec<Atom>,
}

/// A character, or a ruby group.
#[derive(Clone, Debug, PartialEq)]
pub struct Atom {
    pub text: String,
    pub ruby: Option<String>,
    pub marks: Marks,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Marks {
    /// A `text-emphasis` value.
    pub emphasis: Option<&'static str>,
    pub line: bool,
    pub bold: bool,
    pub italic: bool,
    pub tcy: bool,
    pub heading: Option<u8>,
}

/// Whether a Japanese text uses Aozora or web-novel notation.
pub fn detect(text: &str) -> bool {
    if text.contains("【テキスト中に現れる記号について】") {
        return true;
    }
    let notes = text.matches("［＃").count();
    let ruby = text.matches('《').count().min(text.matches('》').count());
    notes >= 2 || ruby >= 3 || (notes >= 1 && ruby >= 1)
}

/// Parses a whole text.
pub fn parse(text: &str) -> Doc {
    let lines: Vec<&str> = text.lines().collect();
    let mut doc = Doc::default();
    let mut st = State::default();
    let mut i = 0;
    let mut in_colophon = false;
    while i < lines.len() {
        let line = lines[i].trim_end_matches(['\r', '\n']);
        i += 1;
        // The legend between two dashed lines near the top explains the notation.
        if is_rule(line)
            && lines
                .get(i)
                .is_some_and(|l| l.contains("テキスト中に現れる記号について"))
        {
            while i < lines.len() && !is_rule(lines[i]) {
                i += 1;
            }
            i += 1;
            continue;
        }
        if !in_colophon && line.starts_with("底本：") {
            in_colophon = true;
            st.pending_space = false;
        }
        if line.trim().is_empty() {
            st.pending_space = true;
            continue;
        }
        if doc.title.is_none() && doc.blocks.is_empty() && !in_colophon {
            let t = plain_of(line);
            let t = t.trim();
            if !t.is_empty() {
                doc.title = Some(t.to_owned());
            }
        }
        if let Some(b) = parse_line(line, &mut st) {
            if in_colophon {
                doc.colophon.push(b);
            } else {
                doc.blocks.push(b);
            }
        }
    }
    doc
}

fn is_rule(line: &str) -> bool {
    let t = line.trim();
    t.len() >= 20 && t.chars().all(|c| c == '-' || c == '－' || c == '―')
}

fn plain_of(line: &str) -> String {
    let mut st = State::default();
    parse_line(line, &mut st)
        .map(|b| b.plain())
        .unwrap_or_default()
}

/// Settings that last across lines: `ここから…` blocks and range marks.
#[derive(Default)]
struct State {
    indent: Option<(u16, i16)>,
    end: Option<u16>,
    size: i8,
    marks: Marks,
    pending_break: bool,
    pending_space: bool,
}

/// Character classes for ruby bases written without `｜`.
#[derive(PartialEq, Clone, Copy)]
enum Class {
    Kanji,
    Hiragana,
    Katakana,
    WideAlnum,
    NarrowAlnum,
    Other,
}

fn class(c: char) -> Class {
    match c {
        // ※ stands for a gaiji the note gives no code point for
        // (`※［＃「てへん＋丑」、第4水準2-12-93］《ね》`): it takes ruby like
        // the kanji it stands for.
        '々' | '〆' | '〇' | 'ヶ' | '仝' | '〻' | '※' => Class::Kanji,
        c if crate::chars::is_han(c) => Class::Kanji,
        '\u{3041}'..='\u{309F}' => Class::Hiragana,
        '\u{30A0}'..='\u{30FF}' | '\u{31F0}'..='\u{31FF}' => Class::Katakana,
        '０'..='９' | 'Ａ'..='Ｚ' | 'ａ'..='ｚ' => Class::WideAlnum,
        c if c.is_ascii_alphanumeric() => Class::NarrowAlnum,
        _ => Class::Other,
    }
}

fn parse_line(line: &str, st: &mut State) -> Option<Block> {
    let chars: Vec<char> = line.chars().collect();
    let mut atoms: Vec<Atom> = Vec::new();
    let mut line_indent: Option<(u16, i16)> = None;
    let mut line_end: Option<u16> = None;
    let mut ruby_start: Option<usize> = None;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        // Gaiji: ※ followed by a note describing the character.
        if c == '※'
            && chars.get(i + 1) == Some(&'［')
            && chars.get(i + 2) == Some(&'＃')
            && let Some((note, next)) = note_at(&chars, i + 1)
        {
            let ch = gaiji(&note).unwrap_or('※');
            atoms.push(plain_atom(ch.to_string(), st.marks));
            i = next;
            continue;
        }
        if c == '［'
            && chars.get(i + 1) == Some(&'＃')
            && let Some((note, next)) = note_at(&chars, i)
        {
            apply_note(&note, &mut atoms, st, &mut line_indent, &mut line_end);
            i = next;
            continue;
        }
        if c == '｜' {
            ruby_start = Some(atoms.len());
            i += 1;
            continue;
        }
        if c == '《'
            && let Some(close) = chars[i + 1..].iter().position(|&c| c == '》')
        {
            let reading: String = chars[i + 1..i + 1 + close].iter().collect();
            let start = ruby_start.take().unwrap_or_else(|| run_start(&atoms));
            if start < atoms.len() && !reading.is_empty() {
                let base: String = atoms[start..].iter().map(|a| a.text.as_str()).collect();
                let marks = atoms[start].marks;
                atoms.truncate(start);
                atoms.push(Atom {
                    text: base,
                    ruby: Some(reading),
                    marks,
                });
                i += close + 2;
                continue;
            }
        }
        // くの字点 written with two characters.
        if c == '／' {
            if chars.get(i + 1) == Some(&'＼') {
                atoms.push(plain_atom("〳〵".into(), st.marks));
                i += 2;
                continue;
            }
            if chars.get(i + 1) == Some(&'″') && chars.get(i + 2) == Some(&'＼') {
                atoms.push(plain_atom("〴〵".into(), st.marks));
                i += 3;
                continue;
            }
        }
        atoms.push(plain_atom(c.to_string(), st.marks));
        i += 1;
    }
    let break_before = std::mem::take(&mut st.pending_break);
    if atoms.iter().all(|a| a.text.trim().is_empty()) {
        // A line of notes only: its page break goes to the next line.
        st.pending_break |= break_before;
        return None;
    }
    let space_before = std::mem::take(&mut st.pending_space);
    let (indent, first) = line_indent.or(st.indent).unwrap_or((0, 0));
    let heading = atoms
        .iter()
        .filter(|a| !a.text.trim().is_empty())
        .map(|a| a.marks.heading)
        .reduce(|a, b| if a == b { a } else { None })
        .flatten();
    Some(Block {
        heading,
        indent,
        first,
        end: line_end.or(st.end),
        break_before,
        space_before,
        size: st.size,
        atoms,
    })
}

fn plain_atom(text: String, marks: Marks) -> Atom {
    Atom {
        text,
        ruby: None,
        marks,
    }
}

/// Where the ruby base starts when no `｜` marks it: the run of characters of
/// one class before `《`.
fn run_start(atoms: &[Atom]) -> usize {
    let mut start = atoms.len();
    let mut cls = None;
    while start > 0 {
        let a = &atoms[start - 1];
        if a.ruby.is_some() {
            break;
        }
        let mut cs = a.text.chars();
        let (Some(c), None) = (cs.next(), cs.next()) else {
            break;
        };
        let k = class(c);
        if k == Class::Other || cls.is_some_and(|p| p != k) {
            break;
        }
        cls = Some(k);
        start -= 1;
    }
    start
}

/// The note starting at `［＃` at `at`: its text and the index after `］`.
/// Notes can hold notes (a gaiji inside a quoted target).
fn note_at(chars: &[char], at: usize) -> Option<(String, usize)> {
    let mut depth = 0;
    for (j, &c) in chars.iter().enumerate().skip(at) {
        match c {
            '［' => depth += 1,
            '］' => {
                depth -= 1;
                if depth == 0 {
                    return Some((chars[at + 2..j].iter().collect(), j + 1));
                }
            }
            _ => {}
        }
    }
    None
}

/// A gaiji note's character, when the note gives its code point
/// (`「…」、U+5DE2、123-4`).
fn gaiji(note: &str) -> Option<char> {
    let at = note.find("U+").or_else(|| note.find("u+"))?;
    let hex: String = note[at + 2..]
        .chars()
        .take_while(|c| c.is_ascii_hexdigit())
        .collect();
    char::from_u32(u32::from_str_radix(&hex, 16).ok()?)
}

/// An Arabic number in full- or half-width digits, or in kanji up to 十.
fn number(s: &str) -> Option<u16> {
    let digits: String = s
        .chars()
        .filter_map(|c| match c {
            '0'..='9' => Some(c),
            '０'..='９' => char::from_u32(c as u32 - '０' as u32 + '0' as u32),
            _ => None,
        })
        .collect();
    if !digits.is_empty() {
        return digits.parse().ok();
    }
    let kanji = "〇一二三四五六七八九十";
    let c = s.chars().next()?;
    kanji.chars().position(|k| k == c).map(|n| n as u16)
}

/// The number right before `suffix` at the end of `s` (`３字下げ` → 3).
fn number_before(s: &str, suffix: &str) -> Option<u16> {
    let head = s.strip_suffix(suffix)?;
    let tail: String = head
        .chars()
        .rev()
        .take_while(|c| {
            c.is_ascii_digit() || ('０'..='９').contains(c) || "〇一二三四五六七八九十".contains(*c)
        })
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    number(&tail)
}

/// The emphasis a 傍点 or 傍線 name stands for.
fn emphasis_of(name: &str) -> Option<Mark> {
    let left = name.starts_with("左に");
    let name = name.trim_start_matches("左に");
    let style = match name {
        "傍点" => "filled sesame",
        "白ゴマ傍点" => "open sesame",
        "丸傍点" => "filled circle",
        "白丸傍点" => "open circle",
        "黒三角傍点" => "filled triangle",
        "白三角傍点" => "open triangle",
        "二重丸傍点" => "open double-circle",
        "蛇の目傍点" => "filled double-circle",
        "ばつ傍点" => "'×'",
        "傍線" | "二重傍線" | "鎖線" | "破線" | "波線" => return Some(Mark::Line),
        _ => return None,
    };
    Some(Mark::Emphasis(if left {
        match style {
            "filled sesame" => "filled sesame; text-emphasis-position: under left",
            "open sesame" => "open sesame; text-emphasis-position: under left",
            "filled circle" => "filled circle; text-emphasis-position: under left",
            "open circle" => "open circle; text-emphasis-position: under left",
            "filled triangle" => "filled triangle; text-emphasis-position: under left",
            "open triangle" => "open triangle; text-emphasis-position: under left",
            "open double-circle" => "open double-circle; text-emphasis-position: under left",
            "filled double-circle" => "filled double-circle; text-emphasis-position: under left",
            "'×'" => "'×'; text-emphasis-position: under left",
            _ => style,
        }
    } else {
        style
    }))
}

#[derive(Clone, Copy)]
enum Mark {
    Emphasis(&'static str),
    Line,
    Bold,
    Italic,
    Tcy,
    Heading(u8),
}

fn mark_of(name: &str) -> Option<Mark> {
    if let Some(m) = emphasis_of(name) {
        return Some(m);
    }
    let name = name.trim_start_matches("同行").trim_start_matches("窓");
    Some(match name {
        "太字" => Mark::Bold,
        "斜体" => Mark::Italic,
        "縦中横" => Mark::Tcy,
        "大見出し" => Mark::Heading(1),
        "中見出し" => Mark::Heading(2),
        "小見出し" => Mark::Heading(3),
        _ => return None,
    })
}

fn set(marks: &mut Marks, m: Mark, on: bool) {
    match m {
        Mark::Emphasis(e) => marks.emphasis = on.then_some(e),
        Mark::Line => marks.line = on,
        Mark::Bold => marks.bold = on,
        Mark::Italic => marks.italic = on,
        Mark::Tcy => marks.tcy = on,
        Mark::Heading(h) => marks.heading = on.then_some(h),
    }
}

fn apply_note(
    note: &str,
    atoms: &mut [Atom],
    st: &mut State,
    line_indent: &mut Option<(u16, i16)>,
    line_end: &mut Option<u16>,
) {
    let note = note.trim();
    // 「target」に傍点 / 「target」は大見出し: marks the last occurrence of the
    // target before the note.
    if let Some(rest) = note.strip_prefix('「')
        && let Some(close) = rest.rfind('」')
    {
        let target = &rest[..close];
        let op = rest[close + '」'.len_utf8()..].trim_start_matches(['に', 'は']);
        if let Some(m) = mark_of(op) {
            let target = plain_of(target);
            if let Some(range) = find_back(atoms, &target) {
                for a in &mut atoms[range] {
                    set(&mut a.marks, m, true);
                }
            }
        }
        return;
    }
    match note {
        "改ページ" | "改丁" | "改段" | "改見開き" => {
            st.pending_break = true;
            return;
        }
        "ここで字下げ終わり" | "ここで字下げ終り" => {
            st.indent = None;
            return;
        }
        "ここで地付き終わり" | "ここで字上げ終わり" | "ここで地付き終り" | "ここで字上げ終り" =>
        {
            st.end = None;
            return;
        }
        "地付き" => {
            *line_end = Some(0);
            return;
        }
        "ここから地付き" => {
            st.end = Some(0);
            return;
        }
        _ => {}
    }
    if note.starts_with("ここで") && note.contains("文字終わり") {
        st.size = 0;
        return;
    }
    if let Some(rest) = note.strip_prefix("ここから") {
        if let Some(n) = number_before(rest, "字上げ") {
            st.end = Some(n);
        } else if let Some((a, b)) = rest.split_once("、折り返して") {
            if let Some(m) = number_before(b, "字下げ") {
                let n = if a.contains("天付き") {
                    0
                } else {
                    number_before(a, "字下げ").unwrap_or(0)
                };
                st.indent = Some((m, n as i16 - m as i16));
            }
        } else if let Some(n) = number_before(rest, "字下げ") {
            st.indent = Some((n, 0));
        } else if let Some(n) = number_before(rest, "段階小さな文字") {
            st.size = -(n.min(3) as i8);
        } else if let Some(n) = number_before(rest, "段階大きな文字") {
            st.size = n.min(3) as i8;
        }
        return;
    }
    if let Some(n) = number_before(note, "字上げ") {
        *line_end = Some(n);
        return;
    }
    if let Some(n) = number_before(note, "字下げ") {
        *line_indent = Some((n, 0));
        return;
    }
    // Range marks: 傍点 … 傍点終わり.
    let (name, on) = match note
        .strip_suffix("終わり")
        .or_else(|| note.strip_suffix("終り"))
    {
        Some(n) => (n, false),
        None => (note, true),
    };
    if let Some(m) = mark_of(name) {
        set(&mut st.marks, m, on);
    }
}

/// The atoms that spell `target`, ending as late as possible.
fn find_back(atoms: &[Atom], target: &str) -> Option<std::ops::Range<usize>> {
    if target.is_empty() {
        return None;
    }
    for end in (1..=atoms.len()).rev() {
        let mut s = String::new();
        for start in (0..end).rev() {
            s.insert_str(0, &atoms[start].text);
            if s.len() > target.len() {
                break;
            }
            if s == target {
                return Some(start..end);
            }
        }
    }
    None
}

impl Block {
    /// The text without ruby: what analysis counts.
    pub fn plain(&self) -> String {
        self.atoms.iter().map(|a| a.text.as_str()).collect()
    }

    /// The line as one XHTML element. `uncounted` marks it as not the book's
    /// own text (the colophon).
    pub fn xhtml(&self, uncounted: bool) -> String {
        let tag = match self.heading {
            Some(1) => "h2",
            Some(2) => "h3",
            Some(3) => "h4",
            _ => "p",
        };
        let mut style = String::new();
        // 字下げ and 字上げ count characters of the body text: a heading,
        // whose em is larger, gets them from a div around it, as Aozora
        // Bunko's own XHTML does.
        let mut margins = String::new();
        if self.indent > 0 {
            margins.push_str(&format!("margin-inline-start: {}em; ", self.indent));
        }
        if self.first != 0 {
            style.push_str(&format!("text-indent: {}em; ", self.first));
        }
        if let Some(n) = self.end {
            style.push_str("text-align: end; ");
            if n > 0 {
                margins.push_str(&format!("margin-inline-end: {n}em; "));
            }
        }
        let wrap = tag != "p" && !margins.is_empty();
        if !wrap {
            style.push_str(&margins);
        }
        if self.break_before {
            style.push_str("break-before: page; ");
        }
        if self.space_before {
            style.push_str("margin-block-start: 1em; ");
        }
        if self.size != 0 {
            let pct = match self.size {
                -3 => 70,
                -2 => 80,
                -1 => 90,
                1 => 115,
                2 => 130,
                _ => 150,
            };
            style.push_str(&format!("font-size: {pct}%; "));
        }
        let mut out = String::with_capacity(self.atoms.len() * 4 + 40);
        if wrap {
            out.push_str("<div style=\"");
            out.push_str(margins.trim_end());
            out.push_str("\">");
        }
        out.push('<');
        out.push_str(tag);
        if uncounted {
            out.push(' ');
            out.push_str(crate::tree::UNCOUNTED_ATTR);
            out.push_str("=\"\"");
        }
        if !style.is_empty() {
            out.push_str(" style=\"");
            out.push_str(style.trim_end());
            out.push('"');
        }
        out.push('>');
        let mut i = 0;
        while i < self.atoms.len() {
            // Headings are drawn by the element, not a span.
            let key = |a: &Atom| Marks {
                heading: None,
                ..a.marks
            };
            let marks = key(&self.atoms[i]);
            let mut j = i;
            while j < self.atoms.len() && key(&self.atoms[j]) == marks {
                j += 1;
            }
            let span = span_style(&marks);
            if !span.is_empty() {
                out.push_str("<span style=\"");
                out.push_str(&span);
                out.push_str("\">");
            }
            for a in &self.atoms[i..j] {
                match &a.ruby {
                    Some(r) => {
                        out.push_str("<ruby>");
                        escape(&a.text, &mut out);
                        out.push_str("<rt>");
                        escape(r, &mut out);
                        out.push_str("</rt></ruby>");
                    }
                    None => escape(&a.text, &mut out),
                }
            }
            if !span.is_empty() {
                out.push_str("</span>");
            }
            i = j;
        }
        out.push_str("</");
        out.push_str(tag);
        out.push('>');
        if wrap {
            out.push_str("</div>");
        }
        out
    }
}

fn span_style(m: &Marks) -> String {
    let mut s = String::new();
    if let Some(e) = m.emphasis {
        s.push_str("text-emphasis: ");
        s.push_str(e);
        s.push_str("; ");
    }
    if m.line {
        s.push_str("text-decoration: underline; ");
    }
    if m.bold {
        s.push_str("font-weight: bold; ");
    }
    if m.italic {
        s.push_str("font-style: italic; ");
    }
    if m.tcy {
        s.push_str("text-combine-upright: all; ");
    }
    s.trim_end().to_owned()
}

fn escape(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(line: &str) -> Block {
        parse_line(line, &mut State::default()).unwrap()
    }

    #[test]
    fn ruby_bases() {
        let b = one("　私は東京《とうきょう》へ行く。｜一寸《ちょっと》待て、ダイヤ《だいや》と");
        assert_eq!(b.plain(), "　私は東京へ行く。一寸待て、ダイヤと");
        let rubies: Vec<_> = b
            .atoms
            .iter()
            .filter_map(|a| Some((a.text.as_str(), a.ruby.as_deref()?)))
            .collect();
        assert_eq!(
            rubies,
            [
                ("東京", "とうきょう"),
                ("一寸", "ちょっと"),
                ("ダイヤ", "だいや")
            ]
        );
        assert!(
            b.xhtml(false)
                .contains("<ruby>東京<rt>とうきょう</rt></ruby>")
        );
        // No base: shown as written.
        assert_eq!(one("「《》」").plain(), "「《》」");
    }

    #[test]
    fn emphasis_and_headings() {
        let b = one("彼は確かにそう言った［＃「確かに」に傍点］。");
        assert_eq!(b.plain(), "彼は確かにそう言った。");
        assert!(
            b.xhtml(false)
                .contains("<span style=\"text-emphasis: filled sesame;\">確かに</span>")
        );
        // The target is the base text, even when it carries ruby.
        let b = one("｜嘘《うそ》だ［＃「嘘」に白丸傍点］");
        assert_eq!(b.atoms[0].marks.emphasis, Some("open circle"));
        let h = one("［＃３字下げ］第一章　始まり［＃「第一章　始まり」は中見出し］");
        assert_eq!(h.heading, Some(2));
        assert_eq!(h.indent, 3);
        assert!(
            h.xhtml(false)
                .starts_with("<div style=\"margin-inline-start: 3em;\"><h3>")
        );
        // Range marks.
        let b = one("［＃太字］強く［＃太字終わり］弱く");
        assert!(b.atoms[0].marks.bold && !b.atoms[2].marks.bold);
    }

    #[test]
    fn ruby_on_a_gaiji_without_code_point() {
        let doc = parse("題\n\n　老婆を※［＃「てへん＋丑」、第4水準2-12-93］《ね》じ倒した。\n");
        let b = doc.blocks.last().unwrap();
        assert!(
            b.atoms
                .iter()
                .any(|a| a.text == "※" && a.ruby.as_deref() == Some("ね")),
            "{:?}",
            b.atoms
        );
        assert_eq!(b.plain(), "　老婆を※じ倒した。");
    }

    #[test]
    fn blocks_breaks_and_hidden_notes() {
        let text = "題名\n作者\n\n-------------------------------------------------------\n【テキスト中に現れる記号について】\n\n《》：ルビ\n-------------------------------------------------------\n\n［＃ここから２字下げ］\n引用の一行。\n［＃ここで字下げ終わり］\n本文［＃挿絵（fig1.png）入る］です。\n［＃改ページ］\n［＃地付き］了\n\n底本：「全集」出版社\n入力：誰か\n";
        let doc = parse(text);
        assert_eq!(doc.title.as_deref(), Some("題名"));
        let plain: Vec<String> = doc.blocks.iter().map(Block::plain).collect();
        assert_eq!(plain, ["題名", "作者", "引用の一行。", "本文です。", "了"]);
        assert_eq!(doc.blocks[2].indent, 2);
        assert!(doc.blocks[2].space_before);
        assert_eq!(doc.blocks[3].indent, 0);
        assert!(doc.blocks[4].break_before && doc.blocks[4].end == Some(0));
        assert_eq!(doc.colophon.len(), 2);
        assert!(
            doc.colophon[0]
                .xhtml(true)
                .starts_with("<p data-yedu-uncounted=\"\">")
        );
        assert!(detect(text));
        assert!(!detect("「どこへ行くの」と彼女は言った。"));
    }

    #[test]
    fn gaiji_and_marks() {
        let b = one(
            "※［＃「巢」の「果」に代えて「木」、U+5DE2、12-3］と※［＃「てへん＋劣」、第3水準1-84-77］",
        );
        assert_eq!(b.plain(), "巢と※");
        assert_eq!(one("いよ／＼、しみ／″＼").plain(), "いよ〳〵、しみ〴〵");
    }

    #[test]
    fn hanging_indent() {
        let mut st = State::default();
        assert!(parse_line("［＃ここから改行天付き、折り返して３字下げ］", &mut st).is_none());
        let b = parse_line("一行目", &mut st).unwrap();
        assert_eq!((b.indent, b.first), (3, -3));
        assert!(parse_line("［＃ここから２字下げ、折り返して４字下げ］", &mut st).is_none());
        let b = parse_line("二", &mut st).unwrap();
        assert_eq!((b.indent, b.first), (4, -2));
    }
}

//! A glossary (Yomitan's JSON definitions) as HTML for the popup, the way
//! Yomitan builds its DOM from structured content: elements from a fixed set
//! of tags, `data` entries as `data-sc-<key>` attributes (what dictionaries'
//! `styles.css` select on), `style` objects as inline CSS, `?query=` links.
//! Written from the format's JSON schema (`dictionary-term-bank-v3-schema`).

use crate::gloss::Sheet;
use serde_json::Value;
use std::borrow::Cow;
use std::fmt::Write;

const CONTAINER: &[&str] = &[
    "ruby", "rt", "rp", "table", "thead", "tbody", "tfoot", "tr", "td", "th", "span", "div", "ol",
    "ul", "li", "details", "summary",
];

pub fn escape(s: &str, out: &mut String) {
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

/// `fooBar` as `foo-bar` (what the DOM's `dataset.scFooBar` is called as an attribute).
fn kebab(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 4);
    for c in s.chars() {
        if c.is_ascii_uppercase() {
            o.push('-');
            o.push(c.to_ascii_lowercase());
        } else {
            o.push(c);
        }
    }
    o
}

fn safe_name(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// A structured-content `style` object as CSS declarations. A `span` with a
/// background of its own (a part-of-speech or level badge, as 한국어기초사전
/// writes them) is an inline block, so the reader draws its box as a chip.
fn style(v: &Value, span: bool, out: &mut String) {
    let Some(o) = v.as_object() else { return };
    if span && o.contains_key("backgroundColor") && !o.contains_key("display") {
        out.push_str("display:inline-block;");
    }
    for (k, val) in o {
        let value = match val {
            Value::String(s) => s.clone(),
            // Numbers are ems (Yomitan: `marginTop: 1` is `1em`).
            Value::Number(n) => format!("{n}em"),
            Value::Array(a) => a
                .iter()
                .filter_map(|x| x.as_str())
                .collect::<Vec<_>>()
                .join(" "),
            _ => continue,
        };
        if !safe_name(k) || value.contains([';', '{', '}', '"', '<']) {
            continue;
        }
        let _ = write!(out, "{}:{};", kebab(k), value);
    }
}

fn attrs(o: &serde_json::Map<String, Value>, span: bool, out: &mut String) {
    if let Some(d) = o.get("data").and_then(|d| d.as_object()) {
        for (k, v) in d {
            if let Some(v) = v.as_str()
                && safe_name(k)
            {
                let _ = write!(out, " data-sc-{}=\"", kebab(k));
                escape(v, out);
                out.push('"');
            }
        }
    }
    for k in ["lang", "title"] {
        if let Some(v) = o.get(k).and_then(|v| v.as_str()) {
            let _ = write!(out, " {k}=\"");
            escape(v, out);
            out.push('"');
        }
    }
    if let Some(s) = o.get("style") {
        let mut css = String::new();
        style(s, span, &mut css);
        if !css.is_empty() {
            out.push_str(" style=\"");
            escape(&css, out);
            out.push('"');
        }
    }
}

fn img(o: &serde_json::Map<String, Value>, out: &mut String) {
    let Some(path) = o.get("path").and_then(|p| p.as_str()) else {
        return;
    };
    out.push_str("<img src=\"");
    escape(path, out);
    out.push('"');
    let em = o.get("sizeUnits").and_then(|u| u.as_str()) == Some("em");
    let mut css = String::new();
    for k in ["width", "height"] {
        if let Some(n) = o.get(k).and_then(|v| v.as_f64()) {
            if em {
                let _ = write!(css, "{k}:{n}em;");
            } else {
                let _ = write!(out, " {k}=\"{n}\"");
            }
        }
    }
    if let Some(v) = o.get("verticalAlign").and_then(|v| v.as_str())
        && safe_name(v)
    {
        let _ = write!(css, "vertical-align:{v};");
    }
    if !css.is_empty() {
        let _ = write!(out, " style=\"{css}\"");
    }
    for k in ["title", "alt"] {
        if let Some(v) = o.get(k).and_then(|v| v.as_str()) {
            let _ = write!(out, " {k}=\"");
            escape(v, out);
            out.push('"');
        }
    }
    out.push('>');
}

fn container(t: &str, o: &serde_json::Map<String, Value>, out: &mut String) {
    let _ = write!(out, "<{t} class=\"gloss-sc-{t}\"");
    attrs(o, t == "span", out);
    if t == "details" && o.get("open").and_then(|v| v.as_bool()) == Some(true) {
        out.push_str(" open");
    }
    for k in ["colSpan", "rowSpan"] {
        if let Some(n) = o.get(k).and_then(|v| v.as_u64()) {
            let _ = write!(out, " {}=\"{n}\"", k.to_ascii_lowercase());
        }
    }
    out.push('>');
    if let Some(c) = o.get("content") {
        content(c, out);
    }
    let _ = write!(out, "</{t}>");
}

fn safe_href(raw: &str) -> Option<Cow<'_, str>> {
    let href = raw.trim();
    if href.starts_with('?') {
        return Some(Cow::Borrowed(href));
    }
    let lower = href.to_ascii_lowercase();
    if (lower.starts_with("https://") || lower.starts_with("http://"))
        && !href.chars().any(char::is_control)
    {
        return Some(if href.contains(' ') {
            Cow::Owned(href.replace(' ', "%20"))
        } else {
            Cow::Borrowed(href)
        });
    }
    None
}

/// Structured content (a string, an array, or an element object).
fn content(v: &Value, out: &mut String) {
    match v {
        Value::String(s) => escape(s, out),
        Value::Array(a) => a.iter().for_each(|x| content(x, out)),
        Value::Object(o) => {
            let Some(tag) = o.get("tag").and_then(|t| t.as_str()) else {
                return;
            };
            match tag {
                "br" => out.push_str("<br>"),
                "img" => img(o, out),
                "a" => {
                    let href = o.get("href").and_then(|h| h.as_str()).unwrap_or("");
                    if let Some(href) = safe_href(href) {
                        out.push_str("<a href=\"");
                        escape(&href, out);
                        out.push('"');
                        attrs(o, false, out);
                        out.push('>');
                        if let Some(c) = o.get("content") {
                            content(c, out);
                        }
                        out.push_str("</a>");
                    } else if let Some(c) = o.get("content") {
                        content(c, out);
                    }
                }
                "ul" | "ol" => {
                    if let Some(items) = compact_items(o) {
                        // Short plain items (CC-CEDICT senses) on one line, as
                        // Yomitan's compact glossaries: "to speak; to say; talk".
                        out.push_str("<span class=\"gloss-sc-list\"");
                        attrs(o, false, out);
                        out.push('>');
                        for (i, li) in items.into_iter().enumerate() {
                            // A classifier (CL: 個) starts a line of its own.
                            if i > 0 && classifier(li) {
                                out.push_str("<br>");
                            } else if i > 0 {
                                out.push_str("<span class=\"sep\">; </span>");
                            }
                            if let Some(c) = li.get("content") {
                                content(c, out);
                            }
                        }
                        out.push_str("</span>");
                    } else {
                        container(tag, o, out);
                    }
                }
                t if CONTAINER.contains(&t) => container(t, o, out),
                _ => {
                    if let Some(c) = o.get("content") {
                        content(c, out);
                    }
                }
            }
        }
        _ => {}
    }
}

/// Plain text within an item: inline elements only.
fn inline_only(v: &Value) -> bool {
    match v {
        Value::String(_) => true,
        Value::Array(a) => a.iter().all(inline_only),
        Value::Object(o) => {
            matches!(
                o.get("tag").and_then(|t| t.as_str()),
                Some("span" | "a" | "ruby" | "rt" | "rp" | "img")
            ) && o.get("content").is_none_or(inline_only)
        }
        _ => false,
    }
}

fn text_len(v: &Value) -> usize {
    match v {
        Value::String(s) => s.chars().count(),
        Value::Array(a) => a.iter().map(text_len).sum(),
        Value::Object(o) if o.get("tag").and_then(|t| t.as_str()) == Some("rt") => 0,
        Value::Object(o) => o.get("content").map_or(0, text_len),
        _ => 0,
    }
}

/// A list's items, if it can be one line: `li` of plain inline content, at
/// most 60 characters each.
/// A CC-CEDICT item that begins with its classifier label (`CL:`).
fn classifier(li: &serde_json::Map<String, Value>) -> bool {
    let first = match li.get("content") {
        Some(Value::Array(a)) => a.first(),
        c => c,
    };
    first
        .and_then(|v| v.get("data"))
        .and_then(|d| d.get("cccedict"))
        .and_then(|c| c.as_str())
        == Some("classifier")
}

fn compact_items(
    o: &serde_json::Map<String, Value>,
) -> Option<Vec<&serde_json::Map<String, Value>>> {
    let items: Vec<&Value> = match o.get("content")? {
        Value::Array(a) => a.iter().collect(),
        v => vec![v],
    };
    if items.is_empty() {
        return None;
    }
    items
        .into_iter()
        .map(|it| {
            let li = it.as_object()?;
            if li.get("tag").and_then(|t| t.as_str()) != Some("li") || li.get("style").is_some() {
                return None;
            }
            let c = li.get("content")?;
            (inline_only(c) && text_len(c) <= 60).then_some(li)
        })
        .collect()
}

/// One definition of a glossary array: a string, `{type: text}`,
/// `{type: structured-content}` or `{type: image}`. Deinflection entries
/// (arrays) are not shown.
fn definition(v: &Value, out: &mut String) {
    match v {
        Value::String(s) => escape(s, out),
        Value::Object(o) => match o.get("type").and_then(|t| t.as_str()) {
            Some("text") => escape(o.get("text").and_then(|t| t.as_str()).unwrap_or(""), out),
            Some("structured-content") => {
                out.push_str("<div class=\"structured-content\">");
                if let Some(c) = o.get("content") {
                    content(c, out);
                }
                out.push_str("</div>");
            }
            Some("image") => img(o, out),
            _ => {}
        },
        _ => {}
    }
}

/// A glossary's definitions as HTML: one as it is, several as a list.
pub fn glossary(json: &str, out: &mut String) -> Result<(), String> {
    let v: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    glossary_from_value(&v, out);
    Ok(())
}

fn glossary_from_value(v: &Value, out: &mut String) {
    let items: Vec<&Value> = match v {
        Value::Array(a) => a.iter().filter(|x| !x.is_array()).collect(),
        other => vec![other],
    };
    if items.is_empty() {
        return;
    }
    let short = |v: &Value| match v {
        Value::String(s) => s.chars().count() <= 60,
        Value::Object(o) if o.get("type").and_then(|t| t.as_str()) == Some("text") => o
            .get("text")
            .and_then(|t| t.as_str())
            .is_some_and(|s| s.chars().count() <= 60),
        _ => false,
    };
    if items.len() == 1 {
        out.push_str("<div class=\"glossary\">");
        definition(items[0], out);
        out.push_str("</div>");
    } else if items.iter().all(|v| short(v)) {
        // Short plain definitions on one line.
        out.push_str("<div class=\"glossary\">");
        for (i, it) in items.iter().enumerate() {
            if i > 0 {
                out.push_str("<span class=\"sep\">; </span>");
            }
            definition(it, out);
        }
        out.push_str("</div>");
    } else {
        out.push_str("<ul class=\"glossary\">");
        for it in items {
            out.push_str("<li>");
            definition(it, out);
            out.push_str("</li>");
        }
        out.push_str("</ul>");
    }
}

fn is_card_stripped_data(data: &serde_json::Map<String, Value>) -> bool {
    data.iter().any(|(k, v)| {
        let Some(val) = v.as_str() else {
            return false;
        };
        matches!(
            (k.as_str(), val),
            ("cccedict", "headword")
                | (
                    "moedict",
                    "first-row-parent" | "terms-parent" | "traditional-term" | "simplified-term"
                )
                | (
                    "content",
                    "first-row-parent"
                        | "terms-parent"
                        | "traditional-term"
                        | "simplified-term"
                        | "variant-term"
                        | "homograph-number"
                        | "place-head"
                        | "place-traditional"
                        | "place-simplified"
                )
                | ("guifan", "simp" | "trad")
                | ("hanyu7", "hwg" | "hw" | "simp" | "trad")
                | ("pk", "alt-script")
                | ("cbdb", "identity")
                | ("class", "hw" | "homonym")
        )
    })
}

fn strip_sc_node(v: Value, sheet: Option<&Sheet>) -> Option<Value> {
    match v {
        Value::String(s) => Some(Value::String(s)),
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            let mut any_stripped = false;
            for item in items {
                match strip_sc_node(item, sheet) {
                    Some(Value::String(s))
                        if out.is_empty() && any_stripped && s.trim().is_empty() =>
                    {
                        // Drop dangling whitespace separator left right after a stripped prefix.
                    }
                    Some(kept) => out.push(kept),
                    None => any_stripped = true,
                }
            }
            if out.is_empty()
                || (any_stripped
                    && out
                        .iter()
                        .all(|x| matches!(x, Value::String(s) if s.trim().is_empty())))
            {
                None
            } else {
                Some(Value::Array(out))
            }
        }
        Value::Object(mut o) => {
            let tag = o
                .get("tag")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            if tag == "img" {
                return None;
            }
            if o.get("style")
                .and_then(Value::as_object)
                .and_then(|st| st.get("display"))
                .and_then(Value::as_str)
                .is_some_and(|d| d.trim().eq_ignore_ascii_case("none"))
            {
                return None;
            }
            if let Some(data) = o.get("data").and_then(Value::as_object) {
                if is_card_stripped_data(data) {
                    return None;
                }
                if let Some(sheet) = sheet {
                    let attrs: Vec<(Cow<'_, str>, &str)> = data
                        .iter()
                        .filter_map(|(k, v)| Some((Cow::Owned(kebab(k)), v.as_str()?)))
                        .collect();
                    if sheet.is_hidden_for_card(&tag, &attrs) {
                        return None;
                    }
                }
            }
            if let Some(c) = o.remove("content") {
                let stripped = strip_sc_node(c, sheet)?;
                o.insert("content".into(), stripped);
            }
            Some(Value::Object(o))
        }
        other => Some(other),
    }
}

fn strip_definition_item(v: Value, sheet: Option<&Sheet>) -> Option<Value> {
    match v {
        Value::Array(_) => None,
        Value::String(s) => crate::forms::bracket_forms(&s)
            .is_none()
            .then_some(Value::String(s)),
        Value::Object(mut o) => match o.get("type").and_then(Value::as_str) {
            Some("text") => {
                let text = o.get("text").and_then(Value::as_str).unwrap_or("");
                crate::forms::bracket_forms(text)
                    .is_none()
                    .then_some(Value::Object(o))
            }
            Some("image") => None,
            Some("structured-content") => {
                let c = o.remove("content")?;
                let stripped = strip_sc_node(c, sheet)?;
                o.insert("content".into(), stripped);
                Some(Value::Object(o))
            }
            _ => None,
        },
        _ => None,
    }
}

/// Remove headword / script-form echoes, CSS `display: none` nodes (such as
/// hidden Zhuyin in Pinyin editions), and images from a parsed Yomitan
/// glossary value before placing it on an Anki or 夜读 card.
pub(crate) fn strip_for_card(v: Value, sheet: Option<&Sheet>) -> Option<Value> {
    match v {
        Value::Array(items) => {
            let out: Vec<Value> = items
                .into_iter()
                .filter_map(|it| strip_definition_item(it, sheet))
                .collect();
            (!out.is_empty()).then_some(Value::Array(out))
        }
        other => strip_definition_item(other, sheet),
    }
}

/// Render a Yomitan raw JSON glossary into Anki-safe HTML (headword echoes,
/// CSS-hidden nodes, internal `?query=` links, and `<img>` tags stripped;
/// external `http(s)://` links kept clickable), returning `None` if empty.
pub fn glossary_for_anki_with_sheet(raw_json: &str, sheet: Option<&Sheet>) -> Option<String> {
    let v: Value = serde_json::from_str(raw_json).ok()?;
    let stripped = strip_for_card(v, sheet)?;
    let mut body = String::new();
    glossary_from_value(&stripped, &mut body);
    if body.trim().is_empty() {
        return None;
    }
    Some(hanstat_reading_core::anki_template::strip_anki_glossary_html(&body))
}

/// Convenience wrapper for [`glossary_for_anki_with_sheet`] without a stylesheet.
pub fn glossary_for_anki(raw_json: &str) -> Option<String> {
    glossary_for_anki_with_sheet(raw_json, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn html(json: &str) -> String {
        let mut s = String::new();
        glossary(json, &mut s).unwrap();
        s
    }

    #[test]
    fn strings_and_lists() {
        assert_eq!(
            html(r#"["to speak"]"#),
            r#"<div class="glossary">to speak</div>"#
        );
        assert_eq!(
            html(r#"["a<b", {"type":"text","text":"c&d"}]"#),
            r#"<div class="glossary">a&lt;b<span class="sep">; </span>c&amp;d</div>"#
        );
        let long = "x".repeat(61);
        assert_eq!(
            html(&format!(r#"["a", "{long}"]"#)),
            format!(r#"<ul class="glossary"><li>a</li><li>{long}</li></ul>"#)
        );
        // Deinflection entries are not definitions.
        assert_eq!(
            html(r#"["x", ["y", ["v5"]]]"#),
            r#"<div class="glossary">x</div>"#
        );
    }

    #[test]
    fn structured_content() {
        let j = r#"[{"type":"structured-content","content":[
            {"tag":"span","data":{"hanyu7":"simp","simplifiedTerm":"x"},"style":{"fontWeight":"bold","marginTop":0.5,"textDecorationLine":["underline","line-through"]},"content":"说"},
            {"tag":"br"},
            {"tag":"ruby","content":["話",{"tag":"rt","content":"huà"}]},
            {"tag":"a","href":"?query=%E8%AF%B4&wildcards=off","content":"see"},
            {"tag":"a","href":"https://example.org","content":"site"},
            {"tag":"details","open":true,"content":[{"tag":"summary","content":"例"},"…"]},
            {"tag":"td","colSpan":2,"content":"c"},
            {"tag":"script","content":"<b>"}
        ]}]"#;
        assert_eq!(
            html(j),
            concat!(
                r#"<div class="glossary"><div class="structured-content">"#,
                r#"<span class="gloss-sc-span" data-sc-hanyu7="simp" data-sc-simplified-term="x" style="font-weight:bold;margin-top:0.5em;text-decoration-line:underline line-through;">说</span>"#,
                "<br>",
                r#"<ruby class="gloss-sc-ruby">話<rt class="gloss-sc-rt">huà</rt></ruby>"#,
                r#"<a href="?query=%E8%AF%B4&amp;wildcards=off">see</a>"#,
                r#"<a href="https://example.org">site</a>"#,
                r#"<details class="gloss-sc-details" open><summary class="gloss-sc-summary">例</summary>…</details>"#,
                r#"<td class="gloss-sc-td" colspan="2">c</td>"#,
                "&lt;b&gt;",
                "</div></div>"
            )
        );
    }

    #[test]
    fn hostile_values_stay_inside_their_attributes() {
        let j = r#"[{"type":"structured-content","content":{"tag":"span",
            "data":{"x\" onclick=\"y":"1","ok":"a\"><script>"},"style":{"color":"red;}body{x:1"},"content":"t"}}]"#;
        let h = html(j);
        assert!(
            !h.contains("onclick") && !h.contains("<script") && !h.contains("body{"),
            "{h}"
        );
        assert!(
            h.contains(r#"data-sc-ok="a&quot;&gt;&lt;script&gt;""#),
            "{h}"
        );
    }

    /// CC-CEDICT's senses: one line; a list with a block inside stays a list.
    #[test]
    fn short_lists_are_one_line() {
        let j = r#"[{"type":"structured-content","content":{"tag":"ul","data":{"cccedict":"definition"},"content":[
            {"tag":"li","content":"to speak"},{"tag":"li","content":["to ",{"tag":"a","href":"?query=x","content":"say"}]}]}}]"#;
        assert_eq!(
            html(j),
            concat!(
                r#"<div class="glossary"><div class="structured-content">"#,
                r#"<span class="gloss-sc-list" data-sc-cccedict="definition">to speak<span class="sep">; </span>to <a href="?query=x">say</a></span>"#,
                "</div></div>"
            )
        );
        // A classifier goes on a line of its own (as CC-CEDICT writes it).
        let j = r#"[{"type":"structured-content","content":{"tag":"ul","content":[
            {"tag":"li","content":["nervous"]},{"tag":"li","content":["tense"]},
            {"tag":"li","content":[{"tag":"span","data":{"cccedict":"classifier"},"content":"CL:"},"陣"]}]}}]"#;
        assert!(
            html(j).contains(r#"nervous<span class="sep">; </span>tense<br><span class="gloss-sc-span" data-sc-cccedict="classifier">CL:</span>陣"#),
            "{}",
            html(j)
        );
        let j = r#"[{"type":"structured-content","content":{"tag":"ul","content":[
            {"tag":"li","content":"a"},{"tag":"li","content":{"tag":"div","content":"b"}}]}}]"#;
        assert!(html(j).contains("<ul class=\"gloss-sc-ul\">"));
    }

    #[test]
    fn images() {
        assert_eq!(
            html(
                r#"[{"type":"image","path":"img/a.png","width":2,"height":1,"sizeUnits":"em","title":"T"}]"#
            ),
            r#"<div class="glossary"><img src="img/a.png" style="width:2em;height:1em;" title="T"></div>"#
        );
    }

    #[test]
    fn card_stripping_removes_headwords_and_hidden_css_but_keeps_links_and_forms() {
        // 1. CC-CEDICT: strips 【尖】 headword, keeps definition.
        let cedict = r#"[{"type":"structured-content","content":[{"tag":"div","lang":"en","content":[
            {"tag":"div","data":{"cccedict":"headword"},"content":["【",[{"tag":"span","content":"尖","lang":"zh-Hans","data":{"cccedict":"headword-simp"}}],"】"]},
            {"tag":"ul","data":{"cccedict":"definition"},"content":[{"tag":"li","content":["pointed"]},{"tag":"li","content":["sharp"]}]}
        ]}]}]"#;
        let out = glossary_for_anki(cedict).unwrap();
        assert!(!out.contains("尖"), "{out}");
        assert!(out.contains("pointed") && out.contains("sharp"), "{out}");
        assert_eq!(
            crate::gloss::card_plain_lines(cedict.as_bytes(), None),
            vec!["pointed; sharp"]
        );

        // 2. Guifan Pinyin edition: strips simp/trad + non-zhuyin CSS display:none,
        //    but retains zhuyin whenever pinyin is retained.
        let sheet = Sheet::parse(
            r#"[data-sc-reading-tag="zhuyin"] { display: none; }
               [data-sc-extra="hidden"] { display: none; }"#,
        );
        let guifan = r#"[{"type":"structured-content","content":{"tag":"span","content":[
            {"tag":"span","content":"創口","data":{"guifan":"trad"}},
            {"tag":"span","content":["创口"],"data":{"guifan":"simp"}},
            {"tag":"span","content":"secret","data":{"extra":"hidden"}},
            {"tag":"span","content":[
                {"tag":"span","content":"chuāngkǒu","data":{"guifan":"reading-pinyin","readingTag":"pinyin"}},
                {"tag":"span","content":"ㄔㄨㄤㄎㄡˇ","data":{"guifan":"reading-zhuyin","readingTag":"zhuyin"}}
            ],"data":{"guifan":"x-pr"}},
            {"tag":"span","content":["伤口。"],"data":{"guifan":"dt"}}
        ],"data":{"guifan":"definitions-parent"}}}]"#;
        let out = glossary_for_anki_with_sheet(guifan, Some(&sheet)).unwrap();
        assert!(!out.contains("創口") && !out.contains("创口"), "{out}");
        assert!(!out.contains("secret"), "{out}");
        assert!(
            out.contains("chuāngkǒu") && out.contains("ㄔㄨㄤㄎㄡˇ") && out.contains("伤口。"),
            "{out}"
        );
        let plain = crate::gloss::card_plain_lines(guifan.as_bytes(), Some(&sheet));
        assert!(
            plain
                .iter()
                .all(|l| !l.contains("创口") && !l.contains("secret")),
            "{plain:?}"
        );
        assert!(plain.iter().any(|l| l.contains("ㄔㄨㄤㄎㄡˇ")), "{plain:?}");

        // 3. MoeDict / HYDCD / Wikipedia / 宝可梦 / 中文地名 / CBDB headword echoes stripped; external links clickable.
        let wiki = r#"[{"type":"structured-content","content":{"tag":"span","content":[
            {"tag":"span","content":[{"tag":"span","content":[
                {"tag":"span","content":"惡靈騎士","data":{"content":"traditional-term"}},
                {"tag":"span","content":"恶灵骑士","data":{"content":"simplified-term"}}
            ],"data":{"content":"terms-parent"}}],"data":{"content":"first-row-parent"}},
            {"tag":"ol","content":[{"tag":"li","content":["漫威反英雄。 ",{"tag":"a","href":"https://zh.wikipedia.org/zh-hans/恶灵骑士","content":"维基百科"}]}]}
        ],"data":{"content":"wikipedia-entry"}}}]"#;
        let out = glossary_for_anki(wiki).unwrap();
        assert!(!out.contains("惡靈騎士"), "{out}");
        assert!(
            out.contains(r#"<a href="https://zh.wikipedia.org/zh-hans/恶灵骑士">维基百科</a>"#),
            "{out}"
        );

        // 4. STDICT / KRDICT: strips hw + homonym, keeps origin (hanja) and pron.
        let stdict = r#"[{"type":"structured-content","content":{"tag":"div","data":{"class":"entry"},"content":[
            {"tag":"div","data":{"class":"head"},"content":[
                {"tag":"span","data":{"class":"hw"},"content":"개청"},
                {"tag":"span","data":{"class":"homonym"},"content":"3"},
                " ",
                {"tag":"span","data":{"class":"origin"},"content":"開廳"}
            ]},
            {"tag":"div","data":{"class":"sense"},"content":"관청을 새로 설치함."}
        ]}}]"#;
        let out = glossary_for_anki(stdict).unwrap();
        assert!(!out.contains("개청"), "{out}");
        assert!(
            out.contains("開廳") && out.contains("관청을 새로 설치함."),
            "{out}"
        );
        assert!(
            !out.contains(r#"data-sc-class="head"> <span"#),
            "no leading dangling space: {out}"
        );

        // 5. Jitendex: keeps `forms` and makes `JMdict` external link clickable; internal ?query links become <span>.
        let jit = r#"[{"type":"structured-content","content":[
            {"tag":"div","data":{"content":"sense-group"},"content":[
                {"tag":"ul","data":{"content":"glossary"},"content":[{"tag":"li","content":"ride ticket"}]},
                {"tag":"a","href":"?query=%E4%B9%97%E3%82%8A%E7%89%A9","content":"乗り物"}
            ]},
            {"tag":"div","data":{"content":"forms"},"content":[{"tag":"span","data":{"content":"forms-label"},"content":"forms"},{"tag":"ul","content":[{"tag":"li","content":"乗り物券"}]}]},
            {"tag":"div","data":{"content":"attribution"},"content":{"tag":"a","href":"https://www.edrdg.org/jmwsgi/entr.py?svc=jmdict&q=1","content":"JMdict"}}
        ]}]"#;
        let out = glossary_for_anki(jit).unwrap();
        assert!(out.contains("乗り物券"), "forms kept: {out}");
        assert!(
            out.contains("<span>乗り物</span>"),
            "internal link stripped: {out}"
        );
        assert!(
            out.contains(
                r#"<a href="https://www.edrdg.org/jmwsgi/entr.py?svc=jmdict&amp;q=1">JMdict</a>"#
            ),
            "external link kept clickable: {out}"
        );

        // 6. wty-*: keeps preamble (Grammar/Etymology) and encodes spaces in Kaikki external links.
        let wty = r#"[{"type":"structured-content","content":[
            {"tag":"div","data":{"content":"preamble"},"content":[{"tag":"details","content":[{"tag":"summary","content":"Grammar"},"futurité f"]}]},
            {"tag":"ol","data":{"content":"glosses"},"content":[{"tag":"li","content":"futurity"}]},
            {"tag":"div","data":{"content":"backlink"},"content":[{"tag":"a","href":"https://kaikki.org/French/dans l'ensemble.html","content":"Kaikki"}]}
        ]}]"#;
        let out = glossary_for_anki(wty).unwrap();
        assert!(out.contains("futurité f"), "preamble kept: {out}");
        assert!(
            out.contains(
                r#"<a href="https://kaikki.org/French/dans%20l'ensemble.html">Kaikki</a>"#
            ),
            "Kaikki link preserved and space-encoded: {out}"
        );

        // 7. PokéAPI: strips alt-script, keeps en/ja names and definitions; CBDB: strips identity, keeps clickable source.
        let poke = r#"[{"type":"structured-content","content":[
            {"tag":"div","data":{"pk":"names"},"content":[
                {"tag":"span","data":{"pk":"en-name"},"content":"Skill Link"},
                {"tag":"span","data":{"pk":"alt-script"},"content":"繁 連續攻擊"}
            ]},
            {"tag":"div","data":{"pk":"en"},"content":"Maximizes multistrike hits."}
        ]}]"#;
        let out = glossary_for_anki(poke).unwrap();
        assert!(!out.contains("連續攻擊"), "{out}");
        assert!(
            out.contains("Skill Link") && out.contains("Maximizes multistrike hits."),
            "{out}"
        );

        let cbdb = r#"[{"type":"structured-content","content":{"tag":"div","data":{"cbdb":"profile"},"content":[
            {"tag":"div","data":{"cbdb":"identity"},"content":[{"tag":"span","data":{"cbdb":"name"},"content":"劉朝用"}]},
            {"tag":"div","data":{"cbdb":"facts"},"content":[{"tag":"span","data":{"cbdb":"dynasty"},"content":"明"}]},
            {"tag":"div","data":{"cbdb":"source"},"content":[{"tag":"a","href":"https://cbdb.fas.harvard.edu/cbdbapi/person.php?id=1","content":"CBDB #1"}]}
        ]}}]"#;
        let out = glossary_for_anki(cbdb).unwrap();
        assert!(!out.contains("劉朝用"), "{out}");
        assert!(
            out.contains("明")
                && out.contains(
                    r#"<a href="https://cbdb.fas.harvard.edu/cbdbapi/person.php?id=1">CBDB #1</a>"#
                ),
            "{out}"
        );
    }
}

//! The headword's written forms a glossary opens with, which the popup shows
//! under the headword instead: CC-CEDICT's `【繁・简】` line, and the
//! Simplified / Traditional term spans of the guifan, hanyu7, moedict,
//! xhdcd and hydcd families. Only the glossary's start is searched: the
//! first other text ends the search, so a form named in a definition stays.
//! The Android reader does the same on its styled lines
//! (`crates/android-reader/src/gloss.rs`, `take_forms`).

use serde_json::{Map, Value};

/// The forms in a `【繁・简】` headword line, if `text` is one.
pub fn bracket_forms(text: &str) -> Option<Vec<String>> {
    let inner = text.trim().strip_prefix('【')?.strip_suffix('】')?;
    if inner.is_empty() || inner.contains(['【', '】']) {
        return None;
    }
    let forms: Vec<String> = inner
        .split(['・', '·', '•', '･', '‧', '|', '｜'])
        .map(str::trim)
        .filter(|f| !f.is_empty())
        .map(str::to_owned)
        .collect();
    (!forms.is_empty()).then_some(forms)
}

/// The headword's Simplified and Traditional forms, as a dictionary names
/// them (for Anki's `{expression-simplified}` / `{expression-traditional}`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scripts {
    pub simplified: Option<String>,
    pub traditional: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Script {
    Simplified,
    Traditional,
}

/// Takes the forms out of a glossary (the dictionary's JSON array) for
/// `term`. None: it names none, and stays as it is.
pub fn take_forms(json: &str, term: &str) -> Option<(String, Vec<String>)> {
    take_forms_scripts(json, term).map(|(j, f, _)| (j, f))
}

/// [`take_forms`], also saying which form is Simplified and which
/// Traditional.
pub fn take_forms_scripts(json: &str, term: &str) -> Option<(String, Vec<String>, Scripts)> {
    if !may_have_forms(json) {
        return None;
    }
    let mut items: Value = serde_json::from_str(json).ok()?;
    let first = items.as_array_mut()?.first_mut()?;
    let mut t = Taker {
        term_chars: term.chars().count(),
        forms: Vec::new(),
        scripts: Scripts::default(),
    };
    let (_, empty) = t.walk(first);
    if t.forms.is_empty() {
        return None;
    }
    if empty {
        items.as_array_mut()?.remove(0);
    }
    let mut forms = t.forms;
    let mut seen = std::collections::HashSet::new();
    forms.retain(|f| seen.insert(f.clone()));
    Some((serde_json::to_string(&items).ok()?, forms, t.scripts))
}

/// Cheap test before parsing: a bracket or one of the form span markers.
fn may_have_forms(json: &str) -> bool {
    json.contains('【')
        || ["simplified", "traditional", "\"simp\"", "\"trad\""]
            .iter()
            .any(|m| json.contains(m))
}

/// A span the dictionary marks as the headword's Simplified or Traditional
/// form (the values `src/reader/render.rs` styles as form pills): which.
fn form_span(o: &Map<String, Value>) -> Option<Script> {
    let Some(Value::Object(data)) = o.get("data") else {
        return None;
    };
    let family = |k: &str| matches!(k, "guifan" | "hanyu7");
    data.iter().find_map(|(k, v)| match v.as_str() {
        Some("simplified-term" | "place-simplified") => Some(Script::Simplified),
        Some("traditional-term" | "place-traditional") => Some(Script::Traditional),
        Some("simp") if family(k) => Some(Script::Simplified),
        Some("trad") if family(k) => Some(Script::Traditional),
        _ => None,
    })
}

/// A homograph number (乎²): `sup`, or a span the dictionary calls `sup`.
fn superscript(o: &Map<String, Value>) -> bool {
    o.get("tag").and_then(Value::as_str) == Some("sup")
        || matches!(o.get("data"), Some(Value::Object(d)) if d.values().any(|v| v == "sup"))
}

/// The text of `v`, homograph numbers left out.
fn text_of(v: &Value, out: &mut String) {
    match v {
        Value::String(s) => out.push_str(s),
        Value::Array(a) => a.iter().for_each(|c| text_of(c, out)),
        Value::Object(o) if superscript(o) => {}
        Value::Object(o) => {
            if let Some(c) = o.get("content") {
                text_of(c, out);
            } else if let Some(Value::String(s)) = o.get("text") {
                out.push_str(s);
            }
        }
        _ => {}
    }
}

struct Taker {
    term_chars: usize,
    forms: Vec<String>,
    scripts: Scripts,
}

impl Taker {
    /// The first form named for a script is the one kept.
    fn label(&mut self, script: Script, form: &str) {
        let slot = match script {
            Script::Simplified => &mut self.scripts.simplified,
            Script::Traditional => &mut self.scripts.traditional,
        };
        if slot.is_none() {
            *slot = Some(form.to_owned());
        }
    }

    /// A bracket line's forms: `【繁・简】` (CC-CEDICT's order), or one form
    /// for both. Turned round when the characters say it is `【简・繁】`.
    fn take_bracket(&mut self, forms: Vec<String>) {
        match forms.as_slice() {
            [one] => {
                self.label(Script::Simplified, one);
                self.label(Script::Traditional, one);
            }
            [a, b] => {
                let t = &*hanstat_reading_core::script::TABLES;
                let trad = |s: &str| s.chars().any(|c| t.trad_only.contains(&c));
                let simp = |s: &str| s.chars().any(|c| t.simp_only.contains(&c));
                let (tr, si) = if (simp(a) || trad(b)) && !(trad(a) || simp(b)) {
                    (b, a)
                } else {
                    (a, b)
                };
                self.label(Script::Traditional, tr);
                self.label(Script::Simplified, si);
            }
            _ => {}
        }
        self.forms.extend(forms);
    }

    /// A bracket line's forms, if they can be the term's: as many
    /// characters each (a `【书】` register label is not a form of 书面).
    fn bracket(&self, text: &str) -> Option<Vec<String>> {
        let forms = bracket_forms(text)?;
        forms
            .iter()
            .all(|f| self.term_chars == 0 || f.chars().count() == self.term_chars)
            .then_some(forms)
    }

    /// Walks `v` in reading order, taking forms out. Returns whether to
    /// stop (other text met) and whether `v` is now empty (it held forms
    /// and nothing else shown).
    fn walk(&mut self, v: &mut Value) -> (bool, bool) {
        match v {
            Value::String(s) => {
                let line = s.split('\n').next().unwrap_or("");
                if let Some(forms) = self.bracket(line) {
                    self.take_bracket(forms);
                    let rest = s.split_once('\n').map_or("", |(_, r)| r).to_owned();
                    let empty = rest.trim().is_empty();
                    *s = rest;
                    return (!empty, empty);
                }
                (!s.trim().is_empty(), false)
            }
            Value::Array(a) => self.walk_list(a),
            Value::Object(o) => {
                match o.get("type").and_then(Value::as_str) {
                    Some("image") => return (false, false),
                    Some("text") => {
                        return match o.get_mut("text") {
                            Some(t) => self.walk(t),
                            None => (false, false),
                        };
                    }
                    _ => {}
                }
                match o.get("tag").and_then(Value::as_str) {
                    Some("img" | "br") => return (false, false),
                    None if o.get("type").and_then(Value::as_str) != Some("structured-content") => {
                        return (true, false);
                    }
                    _ => {}
                }
                if o.contains_key("tag") {
                    let mut text = String::new();
                    text_of(v, &mut text);
                    let Value::Object(o) = v else { unreachable!() };
                    if let Some(script) = form_span(o) {
                        let f = text.trim();
                        if !f.is_empty() {
                            self.label(script, f);
                            self.forms.push(f.to_owned());
                        }
                        return (false, true);
                    }
                    if let Some(forms) = self.bracket(&text) {
                        self.take_bracket(forms);
                        return (false, true);
                    }
                }
                let Value::Object(o) = v else { unreachable!() };
                let had = self.forms.len();
                let Some(c) = o.get_mut("content") else {
                    return (false, false);
                };
                let (stop, empty) = self.walk(c);
                // A wrapper left with nothing goes too (a terms row).
                (stop, empty && self.forms.len() > had)
            }
            _ => (false, false),
        }
    }

    fn walk_list(&mut self, a: &mut Vec<Value>) -> (bool, bool) {
        let had = self.forms.len();
        let mut i = 0;
        let mut stop = false;
        while i < a.len() {
            let (s, empty) = self.walk(&mut a[i]);
            if empty {
                a.remove(i);
            } else {
                i += 1;
            }
            if s {
                stop = true;
                break;
            }
        }
        let blank = a
            .iter()
            .all(|c| matches!(c, Value::String(s) if s.trim().is_empty()));
        (stop, blank && self.forms.len() > had)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn take(json: &str, term: &str) -> Option<(Value, Vec<String>)> {
        take_forms(json, term).map(|(j, f)| (serde_json::from_str(&j).unwrap(), f))
    }

    #[test]
    fn cedict_bracket_line_leaves() {
        let json = r#"[{"type":"structured-content","content":[{"tag":"div","lang":"en","content":[{"tag":"div","data":{"cccedict":"headword"},"content":["【",[{"tag":"span","content":"以牙還牙","data":{"cccedict":"headword-trad"}},"・",{"tag":"span","content":"以牙还牙","data":{"cccedict":"headword-simp"}}],"】"]},{"tag":"ul","data":{"cccedict":"definition"},"content":[{"tag":"li","content":["a tooth for a tooth"]}]}]}]}]"#;
        let (v, forms) = take(json, "以牙还牙").unwrap();
        assert_eq!(forms, ["以牙還牙", "以牙还牙"]);
        let s = v.to_string();
        assert!(
            !s.contains('【') && s.contains("a tooth for a tooth"),
            "{s}"
        );
        // One form only (的): still taken, so the line goes.
        let json = r#"[{"type":"structured-content","content":[{"tag":"div","content":[{"tag":"div","content":["【",{"tag":"span","content":"的"},"】"]},{"tag":"ul","content":"of"}]}]}]"#;
        assert_eq!(take(json, "的").unwrap().1, ["的"]);
        // A plain-text glossary that opens with the line.
        let (v, forms) = take(r#"["【與•与】\nto give","and"]"#, "与").unwrap();
        assert_eq!(forms, ["與", "与"]);
        assert_eq!(v, serde_json::json!(["to give", "and"]));
        let (v, _) = take(r#"["【與・与】","and"]"#, "与").unwrap();
        assert_eq!(v, serde_json::json!(["and"]));
    }

    /// Which form is Simplified and which Traditional: CC-CEDICT's
    /// `【繁・简】` order (turned round when the characters say so), the
    /// form spans' own labels, one form for both.
    #[test]
    fn scripts_are_labelled() {
        let scripts = |json: &str, term: &str| {
            let s = take_forms_scripts(json, term).unwrap().2;
            (
                s.simplified.unwrap_or_default(),
                s.traditional.unwrap_or_default(),
            )
        };
        let pair = |s: &str, t: &str| (s.to_owned(), t.to_owned());
        let cedict = r#"[{"type":"structured-content","content":[{"tag":"div","content":[{"tag":"div","data":{"cccedict":"headword"},"content":["【",[{"tag":"span","content":"以牙還牙"},"・",{"tag":"span","content":"以牙还牙"}],"】"]},{"tag":"ul","content":"x"}]}]}]"#;
        assert_eq!(scripts(cedict, "以牙还牙"), pair("以牙还牙", "以牙還牙"));
        assert_eq!(scripts(r#"["【與•与】\nto give"]"#, "与"), pair("与", "與"));
        assert_eq!(scripts(r#"["【与•與】\nto give"]"#, "与"), pair("与", "與"));
        assert_eq!(scripts(r#"["【乾・乾】\nheaven"]"#, "乾"), pair("乾", "乾"));
        assert_eq!(scripts(r#"["【的】\nof"]"#, "的"), pair("的", "的"));
        let moedict = r#"[{"type":"structured-content","content":{"tag":"span","content":[{"tag":"span","content":[{"tag":"span","content":"富強康樂","data":{"moedict":"traditional-term"}},{"tag":"span","content":"富强康乐","data":{"moedict":"simplified-term"}}],"data":{"moedict":"terms-parent"}},{"tag":"div","content":"x"}]}}]"#;
        assert_eq!(scripts(moedict, "富强康乐"), pair("富强康乐", "富強康樂"));
        let guifan = r#"[{"type":"structured-content","content":{"tag":"span","content":[{"tag":"span","content":["创建"],"data":{"guifan":"simp"}},{"tag":"span","content":["首次建立"],"data":{"guifan":"dt"}}]}}]"#;
        let s = take_forms_scripts(guifan, "创建").unwrap().2;
        assert_eq!(
            (s.simplified.as_deref(), s.traditional),
            (Some("创建"), None)
        );
    }

    #[test]
    fn form_spans_leave_and_other_text_stays() {
        // moedict family: the terms row goes, the definition stays.
        let json = r#"[{"type":"structured-content","content":{"tag":"span","content":[{"tag":"span","content":[{"tag":"span","content":[{"tag":"span","content":"富強康樂","data":{"moedict":"traditional-term"}},{"tag":"span","content":"富强康乐","data":{"moedict":"simplified-term"}}],"data":{"moedict":"terms-parent"}},""],"data":{"moedict":"first-row-parent"}},"",{"tag":"div","content":"富足強盛，安康和樂。"}]}}]"#;
        let (v, forms) = take(json, "富强康乐").unwrap();
        assert_eq!(forms, ["富強康樂", "富强康乐"]);
        let s = v.to_string();
        assert!(
            !s.contains("terms-parent") && !s.contains("first-row-parent"),
            "{s}"
        );
        assert!(s.contains("富足強盛"), "{s}");
        // A reading label beside the terms keeps its row.
        let json = r#"[{"type":"structured-content","content":{"tag":"span","content":[{"tag":"span","content":[{"tag":"span","content":[{"tag":"span","content":"粥","data":{"moedict":"traditional-term"}}],"data":{"moedict":"terms-parent"}},{"tag":"span","content":"語音","data":{"moedict":"alt-reading-label"}}],"data":{"moedict":"first-row-parent"}}]}}]"#;
        let (v, forms) = take(json, "粥").unwrap();
        assert_eq!(forms, ["粥"]);
        assert!(v.to_string().contains("first-row-parent"));
        // guifan: keyed by the dictionary; a homograph number is no form.
        let json = r#"[{"type":"structured-content","content":{"tag":"span","content":[{"tag":"span","content":["乎",{"tag":"span","content":["2"],"data":{"guifan":"sup"}}],"data":{"guifan":"simp"}},"用在动词之后"]}}]"#;
        assert_eq!(take(json, "乎").unwrap().1, ["乎"]);
        let json = r#"[{"type":"structured-content","content":{"tag":"span","content":[{"tag":"span","content":["创建"],"data":{"guifan":"simp"}},{"tag":"span","content":["首次建立"],"data":{"guifan":"dt"}}]}}]"#;
        let (v, forms) = take(json, "创建").unwrap();
        assert_eq!(forms, ["创建"]);
        assert!(v.to_string().contains("首次建立"));
        // A form named after other text stays where it is.
        let json = r#"[{"type":"structured-content","content":{"tag":"span","content":["又作",{"tag":"span","content":"親疏","data":{"content":"traditional-term"}}]}}]"#;
        assert!(take(json, "亲疏").is_none());
        // A register label is not a form.
        assert!(take(r#"["【书】 written"]"#, "书面").is_none());
        assert!(take(r#"["to give"]"#, "与").is_none());
    }

    /// The Android sampler's raw glossaries (`forms-raw-*.jsonl` from
    /// `gloss::sample::forms_across_dictionaries` in the android-reader
    /// crate) through this version: `forms-desktop-*.txt` beside them.
    #[test]
    #[ignore]
    fn forms_across_dictionaries() {
        use std::fmt::Write as _;
        let dir = std::path::PathBuf::from(std::env::var("HANSTAT_GLOSS_OUT").unwrap());
        for e in std::fs::read_dir(&dir).unwrap().flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let Some(stem) = name
                .strip_prefix("forms-raw-")
                .and_then(|n| n.strip_suffix(".jsonl"))
            else {
                continue;
            };
            let (mut text, mut with, mut all) = (String::new(), 0, 0);
            for line in std::fs::read_to_string(e.path()).unwrap().lines() {
                let v: Value = serde_json::from_str(line).unwrap();
                let (term, raw) = (v[0].as_str().unwrap(), v[1].as_str().unwrap());
                all += 1;
                let (rest, forms) = take_forms(raw, term).unwrap_or((raw.to_owned(), Vec::new()));
                with += !forms.is_empty() as usize;
                let mut t = String::new();
                text_of(&serde_json::from_str(&rest).unwrap(), &mut t);
                let t: String = t.chars().take(60).collect();
                let _ = writeln!(text, "## {term} {forms:?}\n  after: {t}");
            }
            eprintln!("DESKTOP FORMS {stem}: {with}/{all}");
            std::fs::write(dir.join(format!("forms-desktop-{stem}.txt")), text).unwrap();
        }
    }
}

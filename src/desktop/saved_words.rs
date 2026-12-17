//! Local reader vocabulary. Snapshot the popup at save time so changing or
//! uninstalling a dictionary cannot change an earlier book's CSV.
use crate::app::{WordKnownState, YeduApp};
use crate::dict_popup::PopupGroup;
use rusqlite::{Connection, params};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::PathBuf;

type Fields = BTreeMap<String, String>;

fn path() -> PathBuf {
    hanstat::models::app_dir().join("saved-words.sqlite3")
}

fn open(path: &std::path::Path) -> rusqlite::Result<Connection> {
    let db = Connection::open(path)?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS saved_words (
            id INTEGER PRIMARY KEY,
            book_id TEXT NOT NULL,
            word TEXT NOT NULL UNIQUE,
            fields TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS saved_words_book ON saved_words(book_id)",
    )?;
    Ok(db)
}

/// The master list owns each spelling once. Only its keys need to stay in memory.
pub fn words() -> Result<HashSet<String>, String> {
    let path = path();
    if !path.try_exists().map_err(|e| e.to_string())? {
        return Ok(HashSet::new());
    }
    open(&path)
        .and_then(|db| keys(&db))
        .map_err(|e| e.to_string())
}

fn keys(db: &Connection) -> rusqlite::Result<HashSet<String>> {
    db.prepare("SELECT word FROM saved_words")?
        .query_map([], |r| r.get(0))?
        .collect()
}

fn insert(db: &Connection, book_id: &str, word: &str, fields: &Fields) -> Result<bool, String> {
    let json = serde_json::to_string(fields).map_err(|e| e.to_string())?;
    db.execute(
        "INSERT INTO saved_words (book_id, word, fields) VALUES (?1, ?2, ?3)
         ON CONFLICT(word) DO NOTHING",
        params![book_id, word, json],
    )
    .map(|n| n == 1)
    .map_err(|e| e.to_string())
}

/// Anchor on the root lookup, even for nested dictionary popups. Searching
/// for the spelling instead would pick the wrong sentence for repeated words
/// and miss separable verbs such as 帮了我一个忙.
fn sentence_at(text: &str, pos: usize, lang: hanstat_reading_core::lang::Lang) -> String {
    if pos >= text.len() || !text.is_char_boundary(pos) {
        return String::new();
    }
    hanstat_reading_core::anki_template::extract_surrounding_cloze_for_lang(
        text,
        Some(pos),
        "",
        lang,
        &[],
    )
    .full()
}

/// Capture the location and reader-specific data on click. Glossary parsing
/// and SQLite writes run on the background executor.
pub fn capture(app: &YeduApp, group: &PopupGroup) -> Option<Fields> {
    let book = app.store.open_book.as_ref()?;
    let root = app.active_lookup.as_ref()?;
    let chapter = book.chapters.get(root.chapter_idx)?;
    // The book's own text (the 简/繁 switch may show it converted).
    let paragraph = chapter.original_paragraph(root.para_idx)?;
    let word = &group.book_word;
    let headword = &group.headword;
    let mut fields = Fields::new();
    fields.insert(
        "sentence".into(),
        sentence_at(paragraph, root.byte_start, book.lang),
    );
    fields.insert("book".into(), book.title.clone());
    fields.insert(
        "chapter".into(),
        chapter
            .original
            .as_ref()
            .map_or(&chapter.label, |o| &o.label)
            .clone(),
    );
    fields.insert("chapter_number".into(), (root.chapter_idx + 1).to_string());
    fields.insert("paragraph".into(), (root.para_idx + 1).to_string());
    fields.insert("language".into(), book.lang.tag().into());
    fields.insert("saved_at".into(), jiff::Timestamp::now().to_string());
    fields.insert("headword".into(), headword.clone());
    fields.insert("pronunciation".into(), group.pron.join(" "));
    fields.insert("deinflection".into(), group.trace.join(" ← "));
    let reading = if group.unlisted {
        let (reading, definition) = app
            .popup_unlisted_typed
            .get(word)
            .cloned()
            .unwrap_or_default();
        fields.insert("custom_definition".into(), definition);
        reading
    } else {
        group
            .reading_tones
            .iter()
            .map(|(s, _)| s.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    };
    fields.insert(
        if book.lang.is_zh() {
            "pinyin"
        } else {
            "reading"
        }
        .into(),
        reading,
    );
    let library = if !book.lang.is_zh() {
        if book.lang.is_ko()
            && let Some(level) = hanstat::korean::curriculum_level(headword)
        {
            fields.insert("level_NIKL".into(), level.to_string());
        }
        if book.lang.is_ja()
            && let Some(level) = hanstat::japanese::curriculum_level(headword)
        {
            fields.insert("level_JLPT".into(), hanstat::japanese::level_name(level));
        }
        &app.lib_word_counts[book.lang]
    } else {
        fields.insert("simplified".into(), hanstat::script::fold_t2s(word));
        fields.insert("traditional".into(), hanstat::script::fold_s2t(word));
        for list in app.store.known.level_lists() {
            if let Some(n) = list.level(headword) {
                let (name, level) = list.parts(n);
                fields.insert(format!("level_{name}"), level);
            }
        }
        &app.lib_word_counts[book.lang]
    };
    if let Some((count, _)) = app.book_word_counts.as_ref().and_then(|c| c.get(headword)) {
        fields.insert("book_count".into(), count.to_string());
    }
    if let Some((count, books)) = library.as_ref().and_then(|c| c.get(headword)) {
        fields.insert("library_count".into(), count.to_string());
        fields.insert("library_books".into(), books.to_string());
    }
    if let Some(stats) = hanstat::reading_stats::lookup_of(word, book.lang) {
        fields.insert("lookups".into(), stats.count.to_string());
        fields.insert("first_lookup_unix".into(), stats.first.to_string());
        fields.insert("last_lookup_unix".into(), stats.last.to_string());
    }
    let status = match app.word_known_state(word, book.lang) {
        WordKnownState::Unknown => "Unknown",
        WordKnownState::RemovableKnown => "Known",
        WordKnownState::FromAnki(s) => s.label(),
    };
    fields.insert("status".into(), status.into());
    Some(fields)
}

fn add_sources(fields: &mut Fields, group: &PopupGroup) {
    let mut forms = group.forms.clone();
    let mut append = |key, value: String| {
        let cell = fields.entry(key).or_default();
        if !cell.is_empty() {
            cell.push('\n');
        }
        cell.push_str(&value);
    };
    for entry in group.entries.iter().filter(|e| !e.kanji) {
        append(
            format!("definition_{}", entry.dict_title),
            entry.export_text(&group.headword, &mut forms),
        );
    }
    for entry in &group.freqs_full {
        if let Some((display, _)) = entry.values.first() {
            append(format!("frequency_{}", entry.dict_title), display.clone());
        }
    }
    if !forms.is_empty() {
        fields.insert("forms".into(), forms.join(" · "));
    }
}

pub fn save(book_id: &str, group: PopupGroup, mut fields: Fields) -> Result<bool, String> {
    add_sources(&mut fields, &group);
    let db = open(&path()).map_err(|e| e.to_string())?;
    insert(&db, book_id, &group.book_word, &fields)
}

pub fn export(book_id: Option<&str>) -> Result<Option<String>, String> {
    let path = path();
    if !path.try_exists().map_err(|e| e.to_string())? {
        return Ok(None);
    }
    csv(&open(&path).map_err(|e| e.to_string())?, book_id)
}

fn csv(db: &Connection, book_id: Option<&str>) -> Result<Option<String>, String> {
    let sql = match book_id {
        Some(_) => "SELECT word, fields FROM saved_words WHERE book_id = ?1 ORDER BY id",
        None => "SELECT word, fields FROM saved_words ORDER BY id",
    };
    let mut stmt = db.prepare(sql).map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(book_id), |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })
        .map_err(|e| e.to_string())?;
    let mut records = Vec::new();
    let mut columns = BTreeSet::new();
    for row in rows {
        let (word, json) = row.map_err(|e| e.to_string())?;
        let mut fields: Fields = serde_json::from_str(&json).map_err(|e| e.to_string())?;
        fields.insert("word".into(), word);
        columns.extend(fields.keys().cloned());
        records.push(fields);
    }
    if records.is_empty() {
        return Ok(None);
    }
    let mut headers = Vec::new();
    for key in [
        "word", "pinyin", "reading", "sentence", "headword", "book", "chapter",
    ] {
        if columns.remove(key) {
            headers.push(key.to_owned());
        }
    }
    headers.extend(columns);
    let mut out = String::from("\u{feff}");
    write_row(&mut out, headers.iter().map(String::as_str));
    for fields in &records {
        write_row(
            &mut out,
            headers
                .iter()
                .map(|h| fields.get(h).map_or("", String::as_str)),
        );
    }
    Ok(Some(out))
}

fn write_row<'a>(out: &mut String, cells: impl Iterator<Item = &'a str>) {
    for (i, cell) in cells.enumerate() {
        if i > 0 {
            out.push(',');
        }
        if cell.contains([',', '"', '\r', '\n']) {
            out.push('"');
            out.push_str(&cell.replace('"', "\"\""));
            out.push('"');
        } else {
            out.push_str(cell);
        }
    }
    out.push_str("\r\n");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dict_popup::{AnkiCardSettings, DictEntry, check_anki_duplicates_blocking};

    #[test]
    fn setup_is_per_language_and_requires_deck_and_mapped_field() {
        let mut settings = AnkiCardSettings::default();
        use hanstat_reading_core::lang::Lang;
        assert!(!settings.profile(Lang::Zh).configured());
        settings.chinese.deck = "Reading".into();
        assert!(!settings.profile(Lang::Zh).configured());
        settings.chinese.fields = vec![("Word".into(), " ".into())];
        assert!(!settings.profile(Lang::Zh).configured());
        settings.chinese.fields[0].1 = "{expression}".into();
        assert!(settings.profile(Lang::Zh).configured());
        settings.korean.fields = settings.chinese.fields.clone();
        assert!(!settings.profile(Lang::Ko).configured());
        settings.url = "invalid".into();
        assert!(
            check_anki_duplicates_blocking(
                &settings,
                &[crate::dict_popup::AnkiCardData {
                    headword: "책".into(),
                    lang: Lang::Ko,
                    ..Default::default()
                }],
                Lang::Ko
            )
            .unwrap()
            .is_empty()
        );
        settings.enabled = false;
        assert!(settings.profile(Lang::Zh).configured());
    }

    #[test]
    fn sentence_uses_full_paragraph_offset_and_keeps_closing_quotes() {
        use hanstat_reading_core::lang::Lang;
        let text = "“谁能帮忙？”他说：“她帮了我一个忙！”后来呢？";
        let page_start = text.find("她").unwrap();
        assert_eq!(
            sentence_at(text, page_start + "她".len(), Lang::Zh),
            "他说：“她帮了我一个忙！”"
        );
        let repeated = "读书。每天都读书。";
        assert_eq!(
            sentence_at(repeated, repeated.rfind("读书").unwrap(), Lang::Zh),
            "每天都读书。"
        );
        assert_eq!(
            sentence_at("가요. 또 가요.", "가요. 또 ".len(), Lang::Ko),
            "또 가요."
        );
        assert_eq!(
            sentence_at(
                "First sentence. Second sentence here. Third.",
                "First sentence. Second ".len(),
                Lang::En
            ),
            "Second sentence here."
        );
    }

    #[test]
    fn first_save_survives_reopen_and_is_unique_across_books() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.sqlite3");
        let db = open(&path).unwrap();
        let mut fields = Fields::from([("sentence".into(), "这本书。".into())]);
        assert!(insert(&db, "a", "书", &fields).unwrap());
        drop(db);
        let db = open(&path).unwrap();
        assert!(keys(&db).unwrap().contains("书"));
        fields.insert("sentence".into(), "那本书。".into());
        assert!(!insert(&db, "a", "书", &fields).unwrap());
        assert!(!insert(&db, "b", "书", &fields).unwrap());
        assert!(csv(&db, Some("b")).unwrap().is_none());
        fields.insert("sentence".into(), "喝茶。".into());
        assert!(insert(&db, "b", "茶", &fields).unwrap());
        assert_eq!(
            csv(&db, Some("a")).unwrap().unwrap(),
            "\u{feff}word,sentence\r\n书,这本书。\r\n"
        );
        assert_eq!(
            csv(&db, Some("b")).unwrap().unwrap(),
            "\u{feff}word,sentence\r\n茶,喝茶。\r\n"
        );
        assert_eq!(
            csv(&db, None).unwrap().unwrap(),
            "\u{feff}word,sentence\r\n书,这本书。\r\n茶,喝茶。\r\n"
        );
    }

    #[test]
    fn csv_preserves_each_dictionary_even_if_collapsed_and_aligns_sparse_rows() {
        let entry = |name: &str, glosses: &[&str]| DictEntry {
            dict_idx: 0,
            dict_title: name.into(),
            collapsed: true,
            definitions: Vec::new(),
            raw_glossaries: glosses
                .iter()
                .map(|g| serde_json::to_string(&[g]).unwrap())
                .collect(),
            gloss_tags: vec![String::new(); glosses.len()],
            lines_loaded: false,
            lines: Vec::new(),
            kanji: false,
        };
        let group = PopupGroup {
            written: "书".into(),
            book_word: "书".into(),
            headword: "书".into(),
            raw_reading: "shū".into(),
            scripts_simp: None,
            scripts_trad: None,
            unlisted: false,
            forms: Vec::new(),
            pron: Vec::new(),
            pitch: Vec::new(),
            gender: None,
            trace: Vec::new(),
            reading_tones: vec![("shū".into(), 1)],
            freqs_full: vec![crate::dict_popup::AnkiFreqEntry {
                dict_title: "Rank".into(),
                values: vec![("1,002".into(), 1002)],
            }],
            entries: vec![
                entry("A, B", &["book", "letter", "to write"]),
                entry("C", &["書"]),
            ],
        };
        let mut fields = Fields::from([
            ("sentence".into(), "看\"书\",好吗？".into()),
            ("pinyin".into(), group.reading_tones[0].0.clone()),
        ]);
        add_sources(&mut fields, &group);
        let db = open(std::path::Path::new(":memory:")).unwrap();
        insert(&db, "a", &group.book_word, &fields).unwrap();
        insert(
            &db,
            "a",
            "茶",
            &Fields::from([("definition_C".into(), "tea".into())]),
        )
        .unwrap();
        assert_eq!(
            csv(&db, Some("a")).unwrap().unwrap(),
            concat!(
                "\u{feff}word,pinyin,sentence,\"definition_A, B\",definition_C,frequency_Rank\r\n",
                "书,shū,\"看\"\"书\"\",好吗？\",\"book\nletter\nto write\",書,\"1,002\"\r\n",
                "茶,,,,tea,\r\n"
            )
        );
    }
}

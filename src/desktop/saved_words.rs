//! Local reader vocabulary. Snapshot the popup at save time so changing or
//! uninstalling a dictionary cannot change an earlier book's CSV.
use crate::app::{WordKnownState, YeduApp};
use crate::dict_popup::PopupGroup;
use rusqlite::{Connection, OptionalExtension, params};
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
            fields TEXT NOT NULL,
            updated_at INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS saved_words_book ON saved_words(book_id);
        CREATE TABLE IF NOT EXISTS deleted_saved_words (
            word TEXT PRIMARY KEY,
            deleted_at INTEGER NOT NULL
        );",
    )?;
    let has_updated = db
        .prepare("SELECT 1 FROM pragma_table_info('saved_words') WHERE name = 'updated_at'")?
        .exists([])?;
    if !has_updated {
        db.execute(
            "ALTER TABLE saved_words ADD COLUMN updated_at INTEGER NOT NULL DEFAULT 0",
            [],
        )?;
    }
    Ok(db)
}

fn now_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// The master list owns each spelling once. Only its keys need to stay in memory.
pub fn list() -> Result<Vec<hanstat_reading_core::saved_words::Entry>, String> {
    export_sync()?
        .items
        .into_iter()
        .map(|e| {
            Ok(hanstat_reading_core::saved_words::Entry {
                word: e.word,
                book_id: e.book_id,
                updated_at: e.updated_at,
                fields: serde_json::from_str(&e.fields_json).map_err(|e| e.to_string())?,
            })
        })
        .collect()
}

fn evidence_scope(db: &Connection, word: &str) -> (String, String) {
    db.query_row("SELECT COALESCE(json_extract(fields,'$.language'),'und'),book_id FROM saved_words WHERE word=?",[word],|row|Ok((row.get(0)?,row.get(1)?)))
        .unwrap_or_else(|_|("und".into(), String::new()))
}

/// Where a word's example comes from.
pub struct Example {
    pub book: String,
    pub title: String,
    pub lang: hanstat_reading_core::lang::Lang,
    pub chapter: usize,
    pub label: String,
    pub paragraph: usize,
    pub sentence: String,
}
/// Use this sentence for `word`, saving the word first if it is new. Notes and
/// everything else about a saved word stay.
pub fn use_example(word: &str, x: Example, group: Option<PopupGroup>) -> Result<bool, String> {
    let db = open(&path()).map_err(|e| e.to_string())?;
    let new = use_example_in(&db, word, &x, group)?;
    hanstat::progress_history::event(
        if new { "save" } else { "edit" },
        x.lang.tag(),
        word,
        &x.book,
        "",
        serde_json::json!({}),
    );
    Ok(new)
}

fn use_example_in(
    db: &Connection,
    word: &str,
    x: &Example,
    group: Option<PopupGroup>,
) -> Result<bool, String> {
    let old: Option<(String, i64)> = db
        .query_row(
            "SELECT fields, updated_at FROM saved_words WHERE word=?1",
            [word],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let mut fields: Fields = match &old {
        Some((json, _)) => serde_json::from_str(json).map_err(|e| e.to_string())?,
        None => Fields::from([
            ("saved_at".into(), jiff::Timestamp::now().to_string()),
            ("headword".into(), word.to_owned()),
        ]),
    };
    if old.is_none()
        && let Some(g) = &group
    {
        fields.insert("headword".into(), g.headword.clone());
        fields.insert("pronunciation".into(), g.pron.join(" "));
        let reading = g.reading_tones.iter().map(|(s, _)| s.as_str());
        fields.insert(
            if x.lang.is_zh() { "pinyin" } else { "reading" }.into(),
            reading.collect::<Vec<_>>().join(" "),
        );
        add_sources(&mut fields, g)
    }
    for (k, v) in [
        ("sentence", x.sentence.clone()),
        ("book", x.title.clone()),
        ("chapter", x.label.clone()),
        ("chapter_number", (x.chapter + 1).to_string()),
        ("paragraph", (x.paragraph + 1).to_string()),
        ("language", x.lang.tag().to_owned()),
    ] {
        fields.insert(k.into(), v);
    }
    let Some((_, at)) = old else {
        return insert(db, &x.book, word, &fields);
    };
    db.execute(
        "UPDATE saved_words SET fields=?1, updated_at=?2, book_id=?3 WHERE word=?4",
        params![
            serde_json::to_string(&fields).map_err(|e| e.to_string())?,
            (now_unix_ms() as i64).max(at.saturating_add(1)),
            x.book,
            word
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(false)
}

pub fn edit_note(word: &str, note: &str) -> Result<(), String> {
    let mut db = open(&path()).map_err(|e| e.to_string())?;
    edit_note_into(&mut db, word, note)?;
    let (lang, book) = evidence_scope(&db, word);
    hanstat::progress_history::event("edit", &lang, word, &book, "", serde_json::json!({}));
    Ok(())
}

fn edit_note_into(db: &mut Connection, word: &str, note: &str) -> Result<(), String> {
    let tx = db.transaction().map_err(|e| e.to_string())?;
    let (json, previous): (String, i64) = tx
        .query_row(
            "SELECT fields, updated_at FROM saved_words WHERE word=?1",
            [word],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|e| e.to_string())?;
    let mut fields: Fields = serde_json::from_str(&json).map_err(|e| e.to_string())?;
    fields.insert("custom_definition".into(), note.to_owned());
    let json = serde_json::to_string(&fields).map_err(|e| e.to_string())?;
    tx.execute(
        "UPDATE saved_words SET fields=?1, updated_at=?2 WHERE word=?3",
        params![
            json,
            (now_unix_ms() as i64).max(previous.saturating_add(1)),
            word
        ],
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

pub fn words() -> Result<HashSet<String>, String> {
    let path = path();
    if !path.try_exists().map_err(|e| e.to_string())? {
        return Ok(HashSet::new());
    }
    open(&path)
        .and_then(|db| keys(&db))
        .map_err(|e| e.to_string())
}

pub fn has_for_lang(word: &str, lang: &str) -> Result<bool, String> {
    let path = path();
    if !path.try_exists().map_err(|e| e.to_string())? {
        return Ok(false);
    }
    let db = open(&path).map_err(|e| e.to_string())?;
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM saved_words WHERE word=?1 AND (json_extract(fields,'$.language') IS NULL OR json_extract(fields,'$.language')='' OR json_extract(fields,'$.language')=?2))",
        params![word, lang],
        |r| r.get::<_, i64>(0),
    )
    .map(|n| n != 0)
    .map_err(|e| e.to_string())
}

fn keys(db: &Connection) -> rusqlite::Result<HashSet<String>> {
    db.prepare("SELECT word FROM saved_words")?
        .query_map([], |r| r.get(0))?
        .collect()
}

fn insert(db: &Connection, book_id: &str, word: &str, fields: &Fields) -> Result<bool, String> {
    let json = serde_json::to_string(fields).map_err(|e| e.to_string())?;
    let ts = now_unix_ms().max(1) as i64;
    let _ = db.execute(
        "DELETE FROM deleted_saved_words WHERE word = ?1",
        params![word],
    );
    db.execute(
        "INSERT INTO saved_words (book_id, word, fields, updated_at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(word) DO NOTHING",
        params![book_id, word, json, ts],
    )
    .map(|n| n == 1)
    .map_err(|e| e.to_string())
}

/// Delete a saved word and record a cross-device deletion tombstone.
pub fn delete_word(word: &str) -> Result<bool, String> {
    let p = path();
    if !p.try_exists().map_err(|e| e.to_string())? {
        return Ok(false);
    }
    let db = open(&p).map_err(|e| e.to_string())?;
    let previous: i64 = db
        .query_row(
            "SELECT updated_at FROM saved_words WHERE word=?1",
            [word],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let ts = (now_unix_ms().max(1) as i64).max(previous.saturating_add(1));
    let (lang, book) = evidence_scope(&db, word);
    let removed = db
        .execute("DELETE FROM saved_words WHERE word = ?1", params![word])
        .map_err(|e| e.to_string())?;
    db.execute(
        "INSERT INTO deleted_saved_words (word, deleted_at) VALUES (?1, ?2)
         ON CONFLICT(word) DO UPDATE SET deleted_at = MAX(deleted_at, excluded.deleted_at)",
        params![word, ts],
    )
    .map_err(|e| e.to_string())?;
    if removed > 0 {
        hanstat::progress_history::event("remove", &lang, word, &book, "", serde_json::json!({}));
    }
    Ok(removed > 0)
}

/// Remove all local saved words and tombstones prior to a full Replace restore.
pub fn clear_all() -> Result<(), String> {
    let p = path();
    if !p.try_exists().map_err(|e| e.to_string())? {
        return Ok(());
    }
    let db = open(&p).map_err(|e| e.to_string())?;
    db.execute("DELETE FROM saved_words", [])
        .map_err(|e| e.to_string())?;
    db.execute("DELETE FROM deleted_saved_words", [])
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Migrate `book_id` for saved words when a book is rebuilt/rekeyed.
pub fn rekey_book(old_id: &str, new_id: &str) -> Result<usize, String> {
    let p = path();
    if old_id.is_empty() || new_id.is_empty() || old_id == new_id || !p.is_file() {
        return Ok(0);
    }
    let db = open(&p).map_err(|e| e.to_string())?;
    let ts = now_unix_ms().max(1) as i64;
    db.execute(
        "UPDATE saved_words SET book_id = ?1, updated_at = MAX(updated_at, ?2) WHERE book_id = ?3",
        params![new_id, ts, old_id],
    )
    .map_err(|e| e.to_string())
}

/// Export all saved words and deletion tombstones for cross-device sync.
pub fn export_sync() -> Result<hanstat_sync::lan::SavedWordsSync, String> {
    let p = path();
    if !p.is_file() {
        return Ok(hanstat_sync::lan::SavedWordsSync::default());
    }
    let db = open(&p).map_err(|e| e.to_string())?;
    export_sync_from(&db)
}

fn export_sync_from(db: &Connection) -> Result<hanstat_sync::lan::SavedWordsSync, String> {
    let mut items = Vec::new();
    {
        let mut stmt = db
            .prepare("SELECT word, book_id, fields, updated_at FROM saved_words ORDER BY id")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(hanstat_sync::lan::SavedWordSync {
                    word: r.get(0)?,
                    book_id: r.get(1)?,
                    fields_json: r.get(2)?,
                    updated_at: r.get::<_, i64>(3)?.max(0) as u64,
                })
            })
            .map_err(|e| e.to_string())?;
        for row in rows {
            items.push(row.map_err(|e| e.to_string())?);
        }
    }
    let mut deleted = BTreeMap::new();
    {
        let mut stmt = db
            .prepare("SELECT word, deleted_at FROM deleted_saved_words")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?.max(0) as u64))
            })
            .map_err(|e| e.to_string())?;
        for row in rows {
            let (w, ts) = row.map_err(|e| e.to_string())?;
            if ts > 0 {
                deleted.insert(w, ts);
            }
        }
    }
    Ok(hanstat_sync::lan::SavedWordsSync { items, deleted })
}

/// Merge incoming saved words and deletion tombstones into `saved-words.sqlite3`.
pub fn merge_sync(incoming: &hanstat_sync::lan::SavedWordsSync) -> Result<bool, String> {
    if !incoming.any() {
        return Ok(false);
    }
    let p = path();
    if let Some(parent) = p.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut db = open(&p).map_err(|e| e.to_string())?;
    merge_sync_into(&mut db, incoming)
}

fn merge_sync_into(
    db: &mut Connection,
    incoming: &hanstat_sync::lan::SavedWordsSync,
) -> Result<bool, String> {
    let mut local = export_sync_from(db)?;
    if !local.merge(incoming) {
        return Ok(false);
    }
    let tx = db.transaction().map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM saved_words", [])
        .map_err(|e| e.to_string())?;
    for it in &local.items {
        tx.execute(
            "INSERT OR REPLACE INTO saved_words (book_id, word, fields, updated_at) VALUES (?1, ?2, ?3, ?4)",
            params![it.book_id, it.word, it.fields_json, it.updated_at as i64],
        )
        .map_err(|e| e.to_string())?;
    }
    tx.execute("DELETE FROM deleted_saved_words", [])
        .map_err(|e| e.to_string())?;
    for (w, &ts) in &local.deleted {
        tx.execute(
            "INSERT OR REPLACE INTO deleted_saved_words (word, deleted_at) VALUES (?1, ?2)",
            params![w, ts as i64],
        )
        .map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(true)
}

/// Anchor on the root lookup, even for nested dictionary popups. Searching
/// for the spelling instead would pick the wrong sentence for repeated words
/// and miss separable verbs such as 帮了我一个忙.
pub fn sentence_at(text: &str, pos: usize, lang: hanstat_reading_core::lang::Lang) -> String {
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
    let book = app.popup_source()?;
    let root = app.active_lookup.as_ref()?;
    // The book's own text (the 简/繁 switch may show it converted).
    let paragraph = app.popup_source_text(root.chapter_idx, root.para_idx)?;
    let comic = app.no_book_shown();
    // A note counts to the chapter it is shown over.
    let mut chapter_idx = root.chapter_idx;
    let label = if let Some(page) = app.web_shown() {
        page.chapter().map_or_else(
            || hanstat_comics::web::site(&page.url).unwrap_or_default(),
            |c| c.place(),
        )
    } else if app.bili_text_shown() {
        "Bilibili Manga".to_owned()
    } else if app.card_text_shown() {
        "Review".to_owned()
    } else if comic {
        format!("Page {}", root.chapter_idx + 1)
    } else {
        let open = app.store.open_book.as_ref()?;
        if root.chapter_idx == crate::app::NOTE_CHAPTER {
            chapter_idx = open.current_chapter;
        }
        let chapter = open.chapters.get(chapter_idx)?;
        let original = chapter.original.as_ref();
        original.map_or(&chapter.label, |o| &o.label).clone()
    };
    let word = &group.book_word;
    let headword = &group.headword;
    let mut fields = Fields::new();
    fields.insert(
        "sentence".into(),
        sentence_at(&paragraph, root.byte_start, book.lang),
    );
    fields.insert("book".into(), book.title.clone());
    fields.insert("chapter".into(), label);
    fields.insert("chapter_number".into(), (chapter_idx + 1).to_string());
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
    let counts = app.book_word_counts.as_ref().filter(|_| !comic);
    if let Some((count, _)) = counts.and_then(|c| c.get(headword)) {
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
    let saved = insert(&db, book_id, &group.book_word, &fields)?;
    if saved {
        hanstat::progress_history::event(
            "save",
            fields.get("language").map(String::as_str).unwrap_or("und"),
            &group.book_word,
            book_id,
            "",
            serde_json::json!({}),
        );
    }
    Ok(saved)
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
    fn progress_example_keeps_the_note() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = open(&dir.path().join("a.db")).unwrap();
        let mut x = Example {
            book: "b1".into(),
            title: "One".into(),
            lang: hanstat_reading_core::lang::Lang::Zh,
            chapter: 2,
            label: "Three".into(),
            paragraph: 4,
            sentence: "他喝茶。".into(),
        };
        assert!(use_example_in(&db, "茶", &x, None).unwrap());
        edit_note_into(&mut db, "茶", "mine").unwrap();
        x.book = "b2".into();
        x.sentence = "茶很好。".into();
        assert!(!use_example_in(&db, "茶", &x, None).unwrap());
        let saved = export_sync_from(&db).unwrap().items.remove(0);
        let f: Fields = serde_json::from_str(&saved.fields_json).unwrap();
        assert_eq!(saved.book_id, "b2");
        assert_eq!(f["sentence"], "茶很好。");
        assert_eq!(f["custom_definition"], "mine");
        assert_eq!(f["chapter_number"], "3");
    }
    #[test]
    fn notebook_note_edits_and_deletions_merge_to_other_device() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = open(&dir.path().join("a.db")).unwrap();
        let mut b = open(&dir.path().join("b.db")).unwrap();
        let fields = [(
            "sentence".to_owned(),
            "Captured original context".to_owned(),
        )]
        .into_iter()
        .collect();
        insert(&a, "book-id", "word", &fields).unwrap();
        merge_sync_into(&mut b, &export_sync_from(&a).unwrap()).unwrap();
        edit_note_into(&mut a, "word", "Personal note").unwrap();
        merge_sync_into(&mut b, &export_sync_from(&a).unwrap()).unwrap();
        let received = export_sync_from(&b).unwrap();
        let fields: Fields = serde_json::from_str(&received.items[0].fields_json).unwrap();
        assert_eq!(fields["custom_definition"], "Personal note");
        assert_eq!(fields["sentence"], "Captured original context");
        assert!(received.items[0].updated_at > 0);
        let mut removal = received.clone();
        let deleted_at = removal.items[0].updated_at + 1;
        removal.items.clear();
        removal.deleted.insert("word".into(), deleted_at);
        merge_sync_into(&mut b, &removal).unwrap();
        merge_sync_into(&mut b, &received).unwrap();
        assert!(export_sync_from(&b).unwrap().items.is_empty());
    }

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
            sheet_store: None,
        };
        let group = PopupGroup {
            written: "书".into(),
            book_word: "书".into(),
            form: "书".into(),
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

    #[test]
    fn saved_words_sync_merge_and_tombstone_delete() {
        let db_a = open(std::path::Path::new(":memory:")).unwrap();
        let mut db_b = open(std::path::Path::new(":memory:")).unwrap();
        let book = "a".repeat(64);
        insert(
            &db_a,
            &book,
            "书",
            &Fields::from([("sentence".into(), "看书。".into())]),
        )
        .unwrap();
        insert(
            &db_a,
            &book,
            "茶",
            &Fields::from([("sentence".into(), "喝茶。".into())]),
        )
        .unwrap();

        let snap1 = export_sync_from(&db_a).unwrap();
        assert_eq!(snap1.items.len(), 2);
        assert!(merge_sync_into(&mut db_b, &snap1).unwrap());
        assert_eq!(export_sync_from(&db_b).unwrap().items.len(), 2);

        // Delete "茶" on Device A with a timestamp newer than insert.
        let future_ts = snap1.items.iter().map(|i| i.updated_at).max().unwrap_or(0) + 5_000;
        db_a.execute("DELETE FROM saved_words WHERE word = ?1", params!["茶"])
            .unwrap();
        db_a.execute(
            "INSERT OR REPLACE INTO deleted_saved_words (word, deleted_at) VALUES (?1, ?2)",
            params!["茶", future_ts as i64],
        )
        .unwrap();

        let snap2 = export_sync_from(&db_a).unwrap();
        assert!(merge_sync_into(&mut db_b, &snap2).unwrap());
        let after = export_sync_from(&db_b).unwrap();
        assert_eq!(after.items.len(), 1);
        assert_eq!(after.items[0].word, "书");

        // Re-applying stale snap1 must not resurrect "茶".
        assert!(!merge_sync_into(&mut db_b, &snap1).unwrap());
        assert_eq!(export_sync_from(&db_b).unwrap().items.len(), 1);
    }
}

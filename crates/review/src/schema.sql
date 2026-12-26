-- Every id is `milliseconds << 20 | n`: n is 0 for what came from Anki (whose
-- ids are milliseconds) and random for our own. So ids sort by time and two
-- devices never make the same one.
CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT;
CREATE TABLE decks(
 id INTEGER PRIMARY KEY, parent INTEGER REFERENCES decks(id), name TEXT NOT NULL,
 lang TEXT, options TEXT NOT NULL, place INTEGER NOT NULL, paused INTEGER NOT NULL,
 times TEXT NOT NULL, changed INTEGER NOT NULL) STRICT;
-- Templates, CSS and settings of an imported note type are kept as they were,
-- for export. They are never run.
CREATE TABLE kinds(
 id INTEGER PRIMARY KEY, name TEXT NOT NULL, cloze INTEGER NOT NULL, fields TEXT NOT NULL,
 roles TEXT NOT NULL, templates TEXT NOT NULL, css TEXT NOT NULL, look TEXT NOT NULL,
 original TEXT NOT NULL, changed INTEGER NOT NULL) STRICT;
-- `media`: name in the fields -> file. `times`: when each part changed last,
-- for joining two devices. `imported`: the last change in Anki that is known
-- here, of the note or its cards (seconds). `taken`: when that was. What
-- changed here since then has a later time.
CREATE TABLE notes(
 id INTEGER PRIMARY KEY, guid TEXT NOT NULL, kind INTEGER NOT NULL REFERENCES kinds(id),
 lang TEXT, fields TEXT NOT NULL, tags TEXT NOT NULL, media TEXT NOT NULL, source TEXT,
 imported INTEGER, taken INTEGER, times TEXT NOT NULL, changed INTEGER NOT NULL) STRICT;
CREATE UNIQUE INDEX note_guid ON notes(guid);
CREATE INDEX note_kind ON notes(kind);
-- Notes are long: this finds the languages of many without reading them.
CREATE INDEX note_lang ON notes(id, lang);
-- due_day: local day number (NULL: new). due_at: later the same day. place:
-- order of new cards. hidden: not before this day ("Pause until tomorrow").
CREATE TABLE cards(
 id INTEGER PRIMARY KEY, note INTEGER NOT NULL REFERENCES notes(id), ord INTEGER NOT NULL,
 deck INTEGER NOT NULL REFERENCES decks(id), place INTEGER NOT NULL,
 due_day INTEGER, due_at INTEGER, last_at INTEGER, days REAL NOT NULL,
 stability REAL, difficulty REAL, stability_fast REAL,
 reps INTEGER NOT NULL, lapses INTEGER NOT NULL, paused INTEGER NOT NULL,
 hidden INTEGER, flag INTEGER NOT NULL, changed INTEGER NOT NULL) STRICT;
CREATE UNIQUE INDEX card_of_note ON cards(note, ord);
CREATE INDEX card_due ON cards(paused, due_day, deck, due_at, hidden, note);
CREATE INDEX card_deck ON cards(deck, paused, due_day, place);
-- How far each deck is, for the start page.
CREATE INDEX card_known ON cards(deck, due_day, due_at, days);
-- No reference to cards: the reviews of deleted cards still count.
CREATE TABLE reviews(
 id INTEGER PRIMARY KEY, card INTEGER NOT NULL, day INTEGER NOT NULL, how INTEGER NOT NULL,
 rating INTEGER NOT NULL, took INTEGER NOT NULL, days_before REAL NOT NULL,
 days_after REAL NOT NULL, due_day INTEGER) STRICT;
CREATE INDEX review_card ON reviews(card, id);
CREATE INDEX review_day ON reviews(day, how, rating, took);
CREATE TABLE media(
 hash TEXT PRIMARY KEY, ending TEXT NOT NULL, size INTEGER NOT NULL, added INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
CREATE TABLE params(
 lang TEXT PRIMARY KEY, weights TEXT NOT NULL, fitted INTEGER NOT NULL, reviews INTEGER NOT NULL,
 before REAL NOT NULL, after REAL NOT NULL) STRICT;
-- What was deleted, so that another device deletes it too. Of a card also the
-- language, which its reviews are counted for. `note undone` and
-- `card undone` beside it: not the user's wish, so an import may bring it back.
-- (A note and a card can have the same id.)
CREATE TABLE gone(
 id INTEGER NOT NULL, what TEXT NOT NULL, at INTEGER NOT NULL, lang TEXT,
 PRIMARY KEY(id, what)) STRICT, WITHOUT ROWID;

CREATE TRIGGER deck_gone AFTER DELETE ON decks BEGIN
 INSERT OR REPLACE INTO gone VALUES(old.id, 'deck', CAST(unixepoch('subsec')*1000 AS INTEGER), NULL); END;
CREATE TRIGGER deck_back AFTER INSERT ON decks BEGIN
 DELETE FROM gone WHERE id=new.id AND what='deck'; END;
CREATE TRIGGER kind_gone AFTER DELETE ON kinds BEGIN
 INSERT OR REPLACE INTO gone VALUES(old.id, 'kind', CAST(unixepoch('subsec')*1000 AS INTEGER), NULL); END;
CREATE TRIGGER kind_back AFTER INSERT ON kinds BEGIN
 DELETE FROM gone WHERE id=new.id AND what='kind'; END;
CREATE TRIGGER note_gone AFTER DELETE ON notes BEGIN
 INSERT OR REPLACE INTO gone VALUES(old.id, 'note', CAST(unixepoch('subsec')*1000 AS INTEGER), old.lang); END;
CREATE TRIGGER note_back AFTER INSERT ON notes BEGIN
 DELETE FROM gone WHERE id=new.id AND what IN ('note','note undone'); END;
CREATE TRIGGER card_gone AFTER DELETE ON cards BEGIN
 INSERT OR REPLACE INTO gone VALUES(old.id, 'card', CAST(unixepoch('subsec')*1000 AS INTEGER),
  (SELECT lang FROM notes WHERE id=old.note)); END;
CREATE TRIGGER card_back AFTER INSERT ON cards BEGIN
 DELETE FROM gone WHERE id=new.id AND what IN ('card','card undone'); END;
CREATE TRIGGER review_gone AFTER DELETE ON reviews BEGIN
 INSERT OR REPLACE INTO gone VALUES(old.id, 'review', CAST(unixepoch('subsec')*1000 AS INTEGER), NULL); END;
CREATE TRIGGER review_back AFTER INSERT ON reviews BEGIN
 DELETE FROM gone WHERE id=new.id AND what='review'; END;

-- Plain text of the notes, each Chinese, Japanese and Korean character as a
-- word of its own (`search.rs`). The text itself is not kept twice.
CREATE VIRTUAL TABLE words USING fts5(
 word, reading, meaning, sentence, other, tags, content='', contentless_delete=1,
 tokenize='unicode61 remove_diacritics 2', prefix='2 3');

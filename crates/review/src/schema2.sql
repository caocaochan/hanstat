-- What lists and statistics need of a note: its other fields are long, and
-- reading 50,000 of them takes seconds. `search.rs` keeps it up to date.
-- `real`: `word` is a word, and not a sentence that stands in for one.
CREATE TABLE heads(
 note INTEGER PRIMARY KEY, word TEXT NOT NULL, real INTEGER NOT NULL, kind INTEGER NOT NULL,
 lang TEXT, book TEXT, tags TEXT NOT NULL) STRICT;
-- 0: past the learning steps or new. 1 and up: the step while it is learned,
-- -1 and down: after it was forgotten.
ALTER TABLE cards ADD COLUMN phase INTEGER NOT NULL DEFAULT 0;
UPDATE cards SET phase=iif(lapses=0,1,-1) WHERE due_at IS NOT NULL;
CREATE INDEX head_book ON heads(book) WHERE book IS NOT NULL;

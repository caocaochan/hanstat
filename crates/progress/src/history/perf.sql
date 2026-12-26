-- Composite indexes to eliminate SQLite temp B-tree sorts on events.payload
-- and speed up date-scoped native reading queries.
CREATE INDEX IF NOT EXISTS by_lang_kind_day_at ON events(lang, kind, day, at_ms, origin, id);
CREATE INDEX IF NOT EXISTS by_native_lang_day ON native(lang, day, book, session);

-- Local materialized daily summaries (derived cache, never synced).
-- Lets Overview, Calendar, Explore, and Goals read daily totals without
-- replaying full vocabulary or Anki review histories into RAM.
CREATE TABLE IF NOT EXISTS vocab_daily(
 lang TEXT NOT NULL, day INTEGER NOT NULL,
 mature INTEGER NOT NULL, net INTEGER NOT NULL,
 fresh INTEGER NOT NULL, matured INTEGER NOT NULL,
 bulk INTEGER NOT NULL,
 PRIMARY KEY(lang, day)
) STRICT;

CREATE TABLE IF NOT EXISTS review_days(
 lang TEXT NOT NULL, day INTEGER NOT NULL,
 n INTEGER NOT NULL,
 PRIMARY KEY(lang, day)
) STRICT;

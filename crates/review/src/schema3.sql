-- Tracks closed review packs exchanged with Dropbox so a day's work sends
-- kilobytes instead of the whole history.
CREATE TABLE IF NOT EXISTS sync_packs(
 name TEXT PRIMARY KEY, device TEXT NOT NULL, count INTEGER NOT NULL, at INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
-- Review ids written locally (or via LAN/import) that have not yet been closed
-- into a Dropbox review pack. Emptied after each upload.
CREATE TABLE IF NOT EXISTS sync_unpacked(id INTEGER PRIMARY KEY) STRICT;
INSERT OR IGNORE INTO sync_unpacked SELECT id FROM reviews;

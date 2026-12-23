-- The native tracker owns the totals. A day row is never added to its sessions.
CREATE TABLE meta(key TEXT PRIMARY KEY,value TEXT NOT NULL) STRICT;
INSERT INTO meta VALUES('device',lower(hex(randomblob(16))));
CREATE TABLE native(
 book TEXT NOT NULL,lang TEXT NOT NULL,day INTEGER NOT NULL CHECK(abs(day)<=4000000),
 session TEXT NOT NULL,started INTEGER NOT NULL CHECK(started>=0),ended INTEGER NOT NULL CHECK(ended>=started),
 ms INTEGER NOT NULL CHECK(ms>=0),listening INTEGER NOT NULL CHECK(listening>=0),
 units INTEGER NOT NULL CHECK(units>=0),heard INTEGER NOT NULL CHECK(heard>=0),
 PRIMARY KEY(book,day,session)
) STRICT;
CREATE INDEX session_ref ON native(session,day);
CREATE TABLE aliases(old TEXT PRIMARY KEY,book TEXT NOT NULL) STRICT;
CREATE VIEW native_days AS SELECT n.*,
 EXISTS(SELECT 1 FROM native s WHERE s.book=n.book AND s.day=n.day AND s.session!='') covered
 FROM native n WHERE session='';
CREATE TABLE sources(
 origin TEXT NOT NULL,lang TEXT NOT NULL,source TEXT NOT NULL,
 PRIMARY KEY(origin,lang,source)
) STRICT;
CREATE TABLE events(
 seq INTEGER PRIMARY KEY AUTOINCREMENT,origin TEXT NOT NULL,id INTEGER NOT NULL,
 category INTEGER NOT NULL CHECK(category IN(1,2,4,8)),
 lang TEXT NOT NULL,source TEXT NOT NULL,kind TEXT NOT NULL,
 at_ms INTEGER NOT NULL CHECK(at_ms BETWEEN 0 AND 253402300799999),
 observed INTEGER NOT NULL CHECK(observed BETWEEN 0 AND 253402300799999),
 day INTEGER NOT NULL CHECK(abs(day)<=4000000),book TEXT NOT NULL,session TEXT NOT NULL,
 word TEXT NOT NULL, payload TEXT NOT NULL CHECK(length(payload)<=65536),
 FOREIGN KEY(origin,lang,source) REFERENCES sources, UNIQUE(origin,id)
) STRICT;
CREATE INDEX by_day ON events(lang,day,kind);
CREATE INDEX by_book ON events(book,session);
CREATE INDEX by_word ON events(lang,word,at_ms);
CREATE INDEX by_category ON events(category,seq);
CREATE TABLE postings(event INTEGER NOT NULL REFERENCES events(seq) ON DELETE CASCADE,
 word TEXT NOT NULL,offsets TEXT NOT NULL,PRIMARY KEY(event,word)) STRICT;
CREATE INDEX posting_word ON postings(word,event);
CREATE VIEW encounters AS SELECT e.origin,e.id,e.session,e.lang,e.day,e.at_ms,
 coalesce(a.book,e.book) book,p.word,p.offsets FROM postings p JOIN events e ON p.event=e.seq
 LEFT JOIN aliases a ON a.old=e.book
 WHERE EXISTS(SELECT 1 FROM native n WHERE n.session=e.session);
CREATE TABLE membership(
 lang TEXT NOT NULL,source TEXT NOT NULL,word TEXT NOT NULL,status TEXT NOT NULL,display TEXT NOT NULL,
 PRIMARY KEY(lang,source,word)
) STRICT;
CREATE TABLE scans(lang TEXT NOT NULL,source TEXT NOT NULL,revision TEXT NOT NULL,day INTEGER NOT NULL,
 PRIMARY KEY(lang,source)) STRICT;
CREATE TABLE receipts(checksum TEXT PRIMARY KEY,cursor INTEGER NOT NULL,origin TEXT NOT NULL) STRICT;
CREATE TABLE erasures(
 category INTEGER NOT NULL,lang TEXT NOT NULL,scope TEXT NOT NULL,origin TEXT NOT NULL,through INTEGER NOT NULL,
 PRIMARY KEY(category,lang,scope,origin)
) STRICT;
CREATE TABLE feed(seq INTEGER PRIMARY KEY AUTOINCREMENT,category INTEGER NOT NULL,lang TEXT NOT NULL,
 event INTEGER UNIQUE REFERENCES events(seq) ON DELETE CASCADE, deletion TEXT UNIQUE) STRICT;
CREATE INDEX feed_category ON feed(category,seq);
CREATE TRIGGER publish AFTER INSERT ON events BEGIN
 INSERT INTO feed(category,lang,event) VALUES(new.category,new.lang,new.seq);
END;
CREATE TABLE goals(id TEXT NOT NULL,revision INTEGER NOT NULL,definition TEXT NOT NULL,day INTEGER NOT NULL,
 outcome TEXT, PRIMARY KEY(id,revision)) STRICT;

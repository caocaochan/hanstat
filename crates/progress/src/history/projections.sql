CREATE TABLE daily(lang TEXT NOT NULL,day INTEGER NOT NULL,kind TEXT NOT NULL,n INTEGER NOT NULL,
 PRIMARY KEY(lang,day,kind)) STRICT;
CREATE TABLE words(lang TEXT NOT NULL,word TEXT NOT NULL,kind TEXT NOT NULL,n INTEGER NOT NULL,
 PRIMARY KEY(lang,word,kind)) STRICT;
CREATE TABLE checkpoints(lang TEXT NOT NULL,source TEXT NOT NULL,day INTEGER NOT NULL,seq INTEGER NOT NULL,n INTEGER NOT NULL,
 PRIMARY KEY(lang,source,day)) STRICT;
CREATE TABLE staging_days AS SELECT * FROM daily WHERE 0;
CREATE UNIQUE INDEX staged_d ON staging_days(lang,day,kind);
CREATE TABLE staging_words AS SELECT * FROM words WHERE 0;
CREATE UNIQUE INDEX staged_w ON staging_words(lang,word,kind);
CREATE TRIGGER invalidate_repair AFTER DELETE ON events BEGIN
 DELETE FROM meta WHERE key='repair';
END;
CREATE TRIGGER project AFTER INSERT ON events BEGIN
 INSERT INTO daily VALUES(new.lang,new.day,new.kind,1) ON CONFLICT DO UPDATE SET n=n+1;
 INSERT INTO words SELECT new.lang,new.word,new.kind,1 WHERE new.word!='' ON CONFLICT DO UPDATE SET n=n+1;
END;
CREATE TRIGGER retract AFTER DELETE ON events BEGIN
 UPDATE daily SET n=n-1 WHERE lang=old.lang AND day=old.day AND kind=old.kind;
 DELETE FROM daily WHERE lang=old.lang AND day=old.day AND kind=old.kind AND n=0;
 UPDATE words SET n=n-1 WHERE lang=old.lang AND word=old.word AND kind=old.kind AND old.word!='';
 DELETE FROM words WHERE lang=old.lang AND word=old.word AND kind=old.kind AND n=0;
END;
INSERT INTO daily SELECT lang,day,kind,count(*) FROM events GROUP BY lang,day,kind;
INSERT INTO words SELECT lang,word,kind,count(*) FROM events WHERE word!='' GROUP BY lang,word,kind;

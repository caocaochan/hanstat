-- Ranked word lists you chose, and frozen counts of your Library. They stay on
-- this device. An id that starts with "staged/" is a preview.
CREATE TABLE ranks(id TEXT PRIMARY KEY,lang TEXT NOT NULL,name TEXT NOT NULL,kind TEXT NOT NULL,
 version TEXT NOT NULL,day INTEGER NOT NULL,entries INTEGER NOT NULL,note TEXT NOT NULL,body BLOB NOT NULL) STRICT;

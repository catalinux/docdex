-- Frozen 0.2.103 schema from 3fecffd. Keep independent of current initialization.
PRAGMA foreign_keys = ON;
CREATE TABLE IF NOT EXISTS memories(
   id TEXT PRIMARY KEY,
   content TEXT NOT NULL,
   embedding BLOB NOT NULL,
   created_at INTEGER NOT NULL,
   metadata TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS memory_meta(
   key TEXT PRIMARY KEY,
   value TEXT NOT NULL
);
INSERT INTO memory_meta VALUES ('schema_version','1'),('embedding_dim','2');
INSERT INTO memories(rowid,id,content,embedding,created_at,metadata)
    SELECT 42,'id',body,X'0000803F00000000',100,'{"evidence":"source"}' FROM facts;

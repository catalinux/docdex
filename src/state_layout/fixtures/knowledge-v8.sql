-- Frozen 0.2.103 schema from 3fecffd. Keep independent of current initialization.

CREATE TABLE IF NOT EXISTS session_events(
 observed INTEGER PRIMARY KEY AUTOINCREMENT,
 cursor TEXT UNIQUE NOT NULL,
 root TEXT NOT NULL, thread TEXT NOT NULL, parent TEXT,
 source TEXT NOT NULL, generation TEXT NOT NULL, position INTEGER NOT NULL,
 part INTEGER NOT NULL, event_id TEXT NOT NULL, archive_id TEXT, payload TEXT,
 unavailable TEXT,
 UNIQUE(root, event_id), UNIQUE(root, source, generation, position, part)
);
CREATE INDEX IF NOT EXISTS session_by_root ON session_events(root, observed);
CREATE INDEX IF NOT EXISTS session_by_thread ON session_events(root, thread);
CREATE INDEX IF NOT EXISTS session_by_archive ON session_events(archive_id);
CREATE TABLE IF NOT EXISTS session_erased(
 observed INTEGER PRIMARY KEY REFERENCES session_events(observed) ON DELETE CASCADE,
 effective_ms INTEGER, scope_key TEXT NOT NULL, replacement_rule TEXT
);
CREATE TABLE IF NOT EXISTS session_positions(
 root TEXT NOT NULL, source TEXT NOT NULL, generation TEXT NOT NULL,
 position INTEGER NOT NULL, part INTEGER NOT NULL, event_id TEXT NOT NULL,
 PRIMARY KEY(root,source,generation,position,part)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS session_checkpoints(
 root TEXT PRIMARY KEY, observed INTEGER NOT NULL, state TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS session_links(
 root TEXT NOT NULL, event_id TEXT NOT NULL, target TEXT NOT NULL, replacement INTEGER NOT NULL,
 PRIMARY KEY(root,event_id,replacement)
) WITHOUT ROWID;
PRAGMA foreign_keys = ON;
CREATE TABLE IF NOT EXISTS knowledge_meta (
   key TEXT PRIMARY KEY,
   value TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS knowledge_entities (
   id TEXT PRIMARY KEY,
   canonical_name TEXT NOT NULL,
   normalized_name TEXT NOT NULL UNIQUE,
   entity_type TEXT NOT NULL,
   aliases_json TEXT NOT NULL,
   aliases_text TEXT NOT NULL,
   metadata TEXT NOT NULL,
   created_at_ms INTEGER NOT NULL,
   updated_at_ms INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS knowledge_aliases (
   normalized_alias TEXT NOT NULL,
   alias TEXT NOT NULL,
   entity_id TEXT NOT NULL,
   created_at_ms INTEGER NOT NULL,
   PRIMARY KEY(normalized_alias, entity_id)
);
CREATE INDEX IF NOT EXISTS knowledge_aliases_entity_idx
    ON knowledge_aliases(entity_id, normalized_alias);
CREATE TABLE IF NOT EXISTS knowledge_facts (
   id TEXT PRIMARY KEY,
   fact_key TEXT NOT NULL UNIQUE,
   session_id TEXT,
   subject_entity_id TEXT,
   subject_name TEXT NOT NULL,
   subject_aliases_json TEXT NOT NULL,
   subject_aliases_text TEXT NOT NULL,
   relation TEXT NOT NULL,
   object_entity_id TEXT,
   object_name TEXT,
   object_aliases_json TEXT NOT NULL,
   object_aliases_text TEXT NOT NULL,
   object_text TEXT NOT NULL,
   summary TEXT NOT NULL,
   category TEXT NOT NULL,
   confidence TEXT NOT NULL,
   provenance_json TEXT NOT NULL,
   entity_hints_json TEXT NOT NULL,
   entity_hints_text TEXT NOT NULL,
   valid_from_ms INTEGER,
   valid_to_ms INTEGER,
   invalidated_at_ms INTEGER,
   created_at_ms INTEGER NOT NULL,
   updated_at_ms INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS knowledge_facts_session_idx
    ON knowledge_facts(session_id, updated_at_ms DESC, id);
CREATE INDEX IF NOT EXISTS knowledge_facts_subject_idx
    ON knowledge_facts(subject_name, updated_at_ms DESC, id);
CREATE INDEX IF NOT EXISTS knowledge_facts_object_idx
    ON knowledge_facts(object_name, updated_at_ms DESC, id);
CREATE INDEX IF NOT EXISTS knowledge_facts_relation_idx
    ON knowledge_facts(relation, updated_at_ms DESC, id);
CREATE TABLE IF NOT EXISTS knowledge_episodes (
   id TEXT PRIMARY KEY,
   session_id TEXT,
   source_type TEXT NOT NULL,
   source_id TEXT NOT NULL,
   summary TEXT NOT NULL,
   happened_at_ms INTEGER NOT NULL,
   metadata TEXT NOT NULL,
   created_at_ms INTEGER NOT NULL,
   updated_at_ms INTEGER NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS knowledge_episodes_source_idx
    ON knowledge_episodes(source_type, source_id);
CREATE INDEX IF NOT EXISTS knowledge_episodes_session_idx
    ON knowledge_episodes(session_id, happened_at_ms DESC, id);
CREATE TABLE IF NOT EXISTS knowledge_edges (
   id TEXT PRIMARY KEY,
   edge_key TEXT NOT NULL UNIQUE,
   fact_id TEXT,
   episode_id TEXT,
   session_id TEXT,
   subject_entity_id TEXT,
   subject_name TEXT NOT NULL,
   relation TEXT NOT NULL,
   object_entity_id TEXT,
   object_name TEXT,
   object_text TEXT NOT NULL,
   summary TEXT NOT NULL,
   category TEXT NOT NULL,
   confidence TEXT NOT NULL,
   valid_from_ms INTEGER,
   valid_to_ms INTEGER,
   invalidated_at_ms INTEGER,
   metadata TEXT NOT NULL,
   created_at_ms INTEGER NOT NULL,
   updated_at_ms INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS knowledge_edges_subject_idx
    ON knowledge_edges(subject_entity_id, updated_at_ms DESC, id);
CREATE INDEX IF NOT EXISTS knowledge_edges_object_idx
    ON knowledge_edges(object_entity_id, updated_at_ms DESC, id);
CREATE INDEX IF NOT EXISTS knowledge_edges_relation_idx
    ON knowledge_edges(relation, updated_at_ms DESC, id);
CREATE INDEX IF NOT EXISTS knowledge_edges_episode_idx
    ON knowledge_edges(episode_id, updated_at_ms DESC, id);
CREATE INDEX IF NOT EXISTS knowledge_edges_session_idx
    ON knowledge_edges(session_id, updated_at_ms DESC, id);
CREATE TABLE IF NOT EXISTS knowledge_edge_evidence (
   id TEXT PRIMARY KEY,
   edge_id TEXT NOT NULL,
   episode_id TEXT NOT NULL,
   session_id TEXT,
   source_role TEXT,
   source_ordinal INTEGER,
   snippet TEXT NOT NULL,
   metadata TEXT NOT NULL,
   created_at_ms INTEGER NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS knowledge_edge_evidence_dedupe_idx
    ON knowledge_edge_evidence(edge_id, episode_id, session_id, source_role, source_ordinal);
CREATE INDEX IF NOT EXISTS knowledge_edge_evidence_edge_idx
    ON knowledge_edge_evidence(edge_id, created_at_ms DESC, id);
CREATE TABLE IF NOT EXISTS knowledge_edge_invalidations (
   id TEXT PRIMARY KEY,
   edge_id TEXT NOT NULL,
   invalidated_at_ms INTEGER NOT NULL,
   reason TEXT NOT NULL,
   replacement_edge_id TEXT,
   metadata TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS knowledge_edge_invalidations_edge_idx
    ON knowledge_edge_invalidations(edge_id, invalidated_at_ms DESC, id);
CREATE TABLE IF NOT EXISTS knowledge_entity_links (
   id TEXT PRIMARY KEY,
   entity_id TEXT NOT NULL,
   link_type TEXT NOT NULL,
   target TEXT NOT NULL,
   metadata TEXT NOT NULL,
   created_at_ms INTEGER NOT NULL,
   updated_at_ms INTEGER NOT NULL,
   UNIQUE(entity_id, link_type, target)
);
CREATE INDEX IF NOT EXISTS knowledge_entity_links_entity_idx
    ON knowledge_entity_links(entity_id, updated_at_ms DESC, id);
INSERT INTO knowledge_meta VALUES('schema_version','8');
INSERT INTO knowledge_entities VALUES('e','Endpoint','endpoint','symbol','["API"]','API','{}',1,12);
INSERT INTO knowledge_aliases VALUES('api','API','e',1);
INSERT INTO knowledge_facts SELECT 'f','key','session','e','Endpoint','["API"]','API','located_in',
    NULL,NULL,'[]','','src/ș.rs',body,'repo_fact','high','{}','[]','',10,NULL,NULL,12,12 FROM facts;
INSERT INTO knowledge_episodes VALUES('episode','session','conversation','s','東京',10,'{}',12,12);
INSERT INTO knowledge_edges VALUES('edge','edge-key','f','episode','session','e','Endpoint',
    'located_in',NULL,NULL,'src/ș.rs','東京','repo_fact','high',10,NULL,NULL,'{}',12,12);
INSERT INTO knowledge_edges VALUES('old','prior',NULL,'episode','session','e','Endpoint',
    'located_in',NULL,NULL,'src/old.rs','replaced','repo_fact','high',5,10,12,'{}',5,12);
INSERT INTO knowledge_edge_invalidations VALUES('i','old',12,'subject_unique','edge','{}');
INSERT INTO knowledge_edge_evidence VALUES('ev','edge','episode','session','user',1,'東京', '[]',12);
INSERT INTO knowledge_entity_links VALUES('el','e','file','src/ș.rs','{}',1,12);
INSERT INTO session_events VALUES(1,'cursor','root','thread',NULL,'source','g',1,0,'a',NULL,NULL,'erased');
INSERT INTO session_erased VALUES(1,10,'scope','rule');
INSERT INTO session_positions VALUES('root','source','g',1,0,'a');
INSERT INTO session_checkpoints VALUES('root',1,'{}');
INSERT INTO session_links VALUES('root','a','b',1);

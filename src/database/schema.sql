CREATE TABLE accounts (
 id INTEGER PRIMARY KEY CHECK(id > 0), source TEXT NOT NULL UNIQUE,
 title TEXT NOT NULL, username TEXT NOT NULL, avatar TEXT NOT NULL DEFAULT '',
 ready INTEGER NOT NULL DEFAULT 1
);
CREATE TABLE groups (
 id INTEGER PRIMARY KEY, input TEXT NOT NULL UNIQUE, peer INTEGER UNIQUE,
 title TEXT NOT NULL, membership TEXT NOT NULL, enabled INTEGER NOT NULL DEFAULT 1,
 avatar TEXT NOT NULL DEFAULT ''
);
CREATE TABLE group_permissions (
 id INTEGER PRIMARY KEY AUTOINCREMENT, group_id INTEGER NOT NULL REFERENCES groups,
 account INTEGER NOT NULL REFERENCES accounts, scope TEXT NOT NULL,
 approved_at TEXT NOT NULL, active INTEGER NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX active_permission ON group_permissions(group_id) WHERE active=1;
CREATE TABLE presets (id TEXT PRIMARY KEY, title TEXT NOT NULL, body TEXT NOT NULL);
CREATE TABLE posts (id INTEGER PRIMARY KEY, title TEXT NOT NULL, preset TEXT NOT NULL REFERENCES presets);
CREATE TABLE post_versions (
 id INTEGER PRIMARY KEY, post INTEGER NOT NULL REFERENCES posts,
 data TEXT NOT NULL
);
CREATE TABLE schedules (
 id INTEGER PRIMARY KEY, spec TEXT NOT NULL, scope TEXT NOT NULL,
 active INTEGER NOT NULL DEFAULT 1, last_slot TEXT
);
CREATE TABLE cycles (id INTEGER PRIMARY KEY, created TEXT NOT NULL);
CREATE TABLE runs (
 id INTEGER PRIMARY KEY, cycle INTEGER NOT NULL REFERENCES cycles, plan TEXT NOT NULL,
 state TEXT NOT NULL, control TEXT NOT NULL DEFAULT 'go', created TEXT NOT NULL
);
CREATE TABLE publish_intents (
 id INTEGER PRIMARY KEY, run INTEGER NOT NULL REFERENCES runs, cycle INTEGER NOT NULL REFERENCES cycles,
 peer INTEGER NOT NULL, version INTEGER NOT NULL REFERENCES post_versions,
 state TEXT NOT NULL, UNIQUE(cycle,peer)
);
CREATE INDEX by_version ON publish_intents(version,state);
CREATE TABLE publish_results (
 intent INTEGER PRIMARY KEY REFERENCES publish_intents, message INTEGER NOT NULL,
 sent TEXT NOT NULL, link TEXT NOT NULL
);
CREATE TABLE captures (
 intent INTEGER PRIMARY KEY REFERENCES publish_results,
 status TEXT NOT NULL, path TEXT NOT NULL, detail TEXT NOT NULL
);
INSERT INTO presets VALUES
 ('announcement','Thông báo','{{title}}'||char(10)||char(10)||'{{content}}'||char(10)||char(10)||'{{kenh_chinh}}'),
 ('resources','Tài nguyên','{{title}}'||char(10)||char(10)||'{{content}}'||char(10)||'{{kenh_chinh}}'||char(10)||'{{kenh_gif}}');
INSERT INTO cycles(created) VALUES (strftime('%Y-%m-%dT%H:%M:%SZ','now'));
PRAGMA user_version=1;
INSERT INTO presets VALUES ('plain','Văn bản','{{content}}');

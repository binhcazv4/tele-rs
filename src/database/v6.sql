CREATE TABLE group_aliases (
 input TEXT PRIMARY KEY,
 group_id INTEGER NOT NULL REFERENCES groups(id) ON DELETE CASCADE
);
INSERT INTO group_aliases SELECT input,id FROM groups;
CREATE TRIGGER group_alias_after_insert AFTER INSERT ON groups
BEGIN INSERT OR IGNORE INTO group_aliases(input, group_id) VALUES (NEW.input, NEW.id); END;

CREATE TABLE group_memberships (
 account INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
 group_id INTEGER NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
 state TEXT NOT NULL,
 checked INTEGER NOT NULL,
 PRIMARY KEY(account,group_id)
);
CREATE TABLE group_join_permissions (
 account INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
 input TEXT NOT NULL REFERENCES group_aliases(input) ON DELETE CASCADE,
 approved INTEGER NOT NULL,
 PRIMARY KEY(account,input)
);
CREATE TABLE membership_jobs (
 id INTEGER PRIMARY KEY,
 state TEXT NOT NULL,
 blocked_until INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE membership_pairs (
 job INTEGER NOT NULL REFERENCES membership_jobs(id) ON DELETE CASCADE,
 account INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
 input TEXT NOT NULL REFERENCES group_aliases(input) ON DELETE CASCADE,
 state TEXT NOT NULL DEFAULT 'queued',
 authorized INTEGER NOT NULL,
 PRIMARY KEY(job,account,input)
);
PRAGMA user_version=6;

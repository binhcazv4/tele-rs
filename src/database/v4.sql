ALTER TABLE accounts ADD COLUMN enabled INTEGER NOT NULL DEFAULT 1;
UPDATE accounts SET enabled=ready;
ALTER TABLE accounts ADD COLUMN sort_order INTEGER;
ALTER TABLE groups ADD COLUMN sort_order INTEGER;
CREATE TABLE daily_approvals (
    preset TEXT PRIMARY KEY,
    permissions TEXT NOT NULL,
    max_groups INTEGER NOT NULL CHECK(max_groups > 0)
);
PRAGMA user_version=4;

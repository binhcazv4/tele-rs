INSERT INTO runtime(key,value)
SELECT 'flood_until',MAX(blocked_until) FROM membership_jobs
HAVING MAX(blocked_until)>0
ON CONFLICT(key) DO UPDATE SET value=MAX(value,excluded.value);
UPDATE membership_jobs SET state='legacy_closed' WHERE state IN ('running','paused','rate_limited');
ALTER TABLE publish_results ADD COLUMN messages TEXT NOT NULL DEFAULT '[]';
CREATE TABLE publish_stage (
 run INTEGER NOT NULL REFERENCES runs(id),
 permission INTEGER NOT NULL,
 attempts INTEGER NOT NULL DEFAULT 1,
 detail TEXT NOT NULL,
 PRIMARY KEY(run,permission)
);
PRAGMA user_version=7;

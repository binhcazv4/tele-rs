CREATE TABLE run_options (
  run INTEGER PRIMARY KEY REFERENCES runs(id),
  options TEXT NOT NULL
);
CREATE TABLE run_steps (
  run INTEGER NOT NULL REFERENCES runs(id),
  step TEXT NOT NULL,
  state TEXT NOT NULL,
  detail TEXT NOT NULL,
  updated TEXT NOT NULL,
  PRIMARY KEY (run, step)
);
CREATE TABLE run_artifacts (
  id INTEGER PRIMARY KEY,
  run INTEGER NOT NULL REFERENCES runs(id),
  kind TEXT NOT NULL,
  path TEXT NOT NULL,
  created TEXT NOT NULL
);
ALTER TABLE publish_results ADD COLUMN topic INTEGER;
CREATE TABLE capture_versions (
  id INTEGER PRIMARY KEY,
  intent INTEGER NOT NULL REFERENCES publish_results(intent),
  path TEXT NOT NULL,
  previous_status TEXT NOT NULL,
  created TEXT NOT NULL
);
PRAGMA user_version=5;
CREATE TABLE desktop_managed (
  account INTEGER PRIMARY KEY REFERENCES accounts(id),
  pid INTEGER NOT NULL,
  birth TEXT NOT NULL,
  opened_by INTEGER REFERENCES runs(id)
);

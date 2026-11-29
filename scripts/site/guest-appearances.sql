CREATE TABLE IF NOT EXISTS guest_appearances (
  id TEXT PRIMARY KEY,
  show_handle TEXT NOT NULL,
  name TEXT NOT NULL,
  email TEXT NOT NULL,
  topic TEXT NOT NULL,
  sender_hash TEXT NOT NULL,
  review_key TEXT NOT NULL UNIQUE,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
  host_notified INTEGER NOT NULL DEFAULT 0,
  decision TEXT NOT NULL DEFAULT 'pending' CHECK (decision IN ('pending','approved','declined'))
);
CREATE INDEX IF NOT EXISTS guest_appearances_rate ON guest_appearances(sender_hash, created_at);

-- Site leads: availability and footer sign-ups, plus the mobile
-- "email me the Mac download link" requests. email+source is unique so a
-- repeat submit updates the row instead of inserting another.

CREATE TABLE IF NOT EXISTS leads (
  id TEXT PRIMARY KEY,
  email TEXT NOT NULL,
  name TEXT,
  source TEXT NOT NULL,
  platform TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  UNIQUE (email, source)
);

CREATE INDEX IF NOT EXISTS idx_leads_email ON leads (email);

-- Buckets are hashes of the client IP and the submitted email.
CREATE TABLE IF NOT EXISTS lead_rate_limits (
  bucket TEXT PRIMARY KEY,
  window_start INTEGER NOT NULL,
  hit_count INTEGER NOT NULL
);

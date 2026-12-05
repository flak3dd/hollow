-- Rate limit for "email me a billing portal link".
-- Buckets are hashes of the client IP and the submitted email, not the raw values.

CREATE TABLE IF NOT EXISTS billing_portal_rate_limits (
  bucket TEXT PRIMARY KEY,
  window_start INTEGER NOT NULL,
  hit_count INTEGER NOT NULL
);

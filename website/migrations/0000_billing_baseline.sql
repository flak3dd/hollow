-- Baseline for the hollow-billing D1 database.
--
-- These tables were created by hand before migrations were tracked. The
-- definitions below match the live schema (read from sqlite_master on
-- 2026-12-02) and use IF NOT EXISTS, so applying this file to the live
-- database changes nothing. It exists so a fresh local or preview database
-- gets the same tables before 0001 runs.

CREATE TABLE IF NOT EXISTS processed_stripe_events (
  event_id TEXT PRIMARY KEY,
  event_type TEXT NOT NULL,
  created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS billing_subscriptions (
  id TEXT PRIMARY KEY,
  stripe_checkout_session_id TEXT UNIQUE NOT NULL,
  stripe_customer_id TEXT,
  stripe_subscription_id TEXT UNIQUE,
  customer_email TEXT NOT NULL,
  customer_name TEXT,
  price_id TEXT NOT NULL,
  product_key TEXT NOT NULL,
  status TEXT NOT NULL,
  amount_total INTEGER,
  tax_amount INTEGER,
  currency TEXT,
  current_period_end INTEGER,
  cancel_at_period_end INTEGER NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_billing_sub_customer ON billing_subscriptions(stripe_customer_id);
CREATE INDEX IF NOT EXISTS idx_billing_sub_email ON billing_subscriptions(customer_email);

CREATE TABLE IF NOT EXISTS access_keys (
  id TEXT PRIMARY KEY,
  subscription_id TEXT NOT NULL,
  stripe_checkout_session_id TEXT UNIQUE NOT NULL,
  customer_email TEXT NOT NULL,
  key_prefix TEXT NOT NULL,
  key_hash TEXT UNIQUE NOT NULL,
  reveal_plaintext TEXT,
  reveal_expires_at INTEGER,
  status TEXT NOT NULL DEFAULT 'active',
  created_at TEXT NOT NULL,
  revoked_at TEXT,
  email_sent_at TEXT,
  email_message_id TEXT,
  FOREIGN KEY(subscription_id) REFERENCES billing_subscriptions(id)
);

CREATE INDEX IF NOT EXISTS idx_access_keys_sub ON access_keys(subscription_id);
CREATE INDEX IF NOT EXISTS idx_access_keys_email ON access_keys(customer_email);

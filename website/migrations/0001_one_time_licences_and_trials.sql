-- One-off US$19.99 licences and the 2-day free trial.
--
-- One-off purchases reuse billing_subscriptions (status 'paid', no
-- stripe_subscription_id, no current_period_end) so existing Access Key
-- lookups keep working. The payment intent is stored so a refund or dispute
-- can find the licence and revoke its key.

ALTER TABLE billing_subscriptions ADD COLUMN stripe_payment_intent_id TEXT;

CREATE INDEX IF NOT EXISTS idx_billing_sub_payment_intent
  ON billing_subscriptions(stripe_payment_intent_id);

-- One row per Mac. device_hash is SHA-256 of an app-side hash of the Mac's
-- hardware UUID, so the raw identifier never reaches the server. started_at is
-- written once and never moved forward, which is what stops a reinstall from
-- restarting the trial.
CREATE TABLE IF NOT EXISTS trials (
  device_hash TEXT PRIMARY KEY,
  started_at TEXT NOT NULL,
  last_seen_at TEXT NOT NULL,
  check_count INTEGER NOT NULL DEFAULT 1
);

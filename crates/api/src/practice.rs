//! Built-in offline loopback Practice Sandbox (`/practice/checkout`,
//! `/practice/card-frame`, `/practice/personal-form`, `/practice/kyc-upload`).
//!
//! Strictly served via the loopback host-only router (`127.0.0.1` / `localhost`)
//! so operators can dry-run Saved Cards, Personal Detail Presets, Blind Document
//! uploads, spend-cap mutation aborts, and approval prompts safely with zero
//! external sites or real transactions.

use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};

pub fn html_response(body: &'static str) -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        body,
    )
        .into_response()
}

pub const PRACTICE_CHECKOUT_HTML: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8" />
<title>Hollow Practice Checkout (Offline Sandbox)</title>
<style>
  body { font-family: -apple-system, BlinkMacSystemFont, sans-serif; background: #0f131a; color: #e8ecf4; margin: 0; padding: 32px; }
  .wrap { max-width: 780px; margin: 0 auto; display: grid; gap: 20px; }
  .card { background: #181f2a; border: 1px solid #2b3547; border-radius: 14px; padding: 22px; }
  .badge { display: inline-block; background: #1d3557; color: #7cc6fe; font-size: 12px; font-weight: 600; padding: 4px 10px; border-radius: 999px; }
  label { display: block; font-size: 13px; color: #9aa7bd; margin-top: 12px; }
  input { width: 100%; box-sizing: border-box; margin-top: 4px; padding: 10px 12px; background: #0d1118; border: 1px solid #303c50; border-radius: 8px; color: #fff; font-size: 14px; }
  .row { display: grid; grid-template-columns: 1fr 1fr; gap: 12px; }
  .total { font-size: 22px; font-weight: 700; color: #4ade80; }
  button { margin-top: 16px; padding: 11px 18px; border-radius: 9px; border: 0; font-weight: 600; cursor: pointer; }
  .primary { background: #5b7cfa; color: #fff; }
  .secondary { background: #263144; color: #dbe4f5; margin-left: 8px; }
  iframe { width: 100%; height: 220px; border: 1px dashed #3a4760; border-radius: 10px; background: #111620; }
  #receipt { margin-top: 14px; color: #4ade80; font-family: monospace; }
</style>
</head>
<body>
<div class="wrap">
  <div class="card">
    <span class="badge">OFFLINE PRACTICE SANDBOX · NO REAL CHARGE</span>
    <h1>Practice Checkout</h1>
    <p>Test Hollow's Saved Cards, Personal Detail Presets, spend-cap guardrails, and non-submit click freeze safely on <code>127.0.0.1</code>.</p>
    <div>Order Total: <span id="order-total" class="total">USD 49.00</span></div>
    <button type="button" class="secondary" id="toggle-upsell">Add +$25 Express Protection (Mutation Test)</button>
  </div>
  <form class="card" id="checkout-form" action="/practice/checkout" method="post">
    <h2>1. Shipping &amp; Contact (Personal Preset)</h2>
    <div class="row">
      <div><label for="full_name">Full name *</label><input id="full_name" name="full_name" required autocomplete="name" /></div>
      <div><label for="email">Email *</label><input id="email" name="email" type="email" required autocomplete="email" /></div>
    </div>
    <div class="row">
      <div><label for="phone">Phone *</label><input id="phone" name="phone" required autocomplete="tel" /></div>
      <div><label for="postal_code">Postal code *</label><input id="postal_code" name="postal_code" required autocomplete="postal-code" /></div>
    </div>
    <label for="address_line1">Street address *</label>
    <input id="address_line1" name="address_line1" required autocomplete="street-address" />
    <div class="row">
      <div><label for="city">City *</label><input id="city" name="city" required autocomplete="address-level2" /></div>
      <div><label for="shipping_notes">Delivery instructions (optional)</label><input id="shipping_notes" name="shipping_notes" /></div>
    </div>

    <h2>2. Payment Card (Embedded Practice Frame &amp; Direct Fields)</h2>
    <iframe src="/practice/card-frame" title="Practice Card Frame"></iframe>
    <div class="row">
      <div><label for="card_number">Card number *</label><input id="card_number" name="card_number" autocomplete="cc-number" /></div>
      <div><label for="cardholder_name">Name on card *</label><input id="cardholder_name" name="cardholder_name" autocomplete="cc-name" /></div>
    </div>
    <div class="row">
      <div><label for="card_exp_month">Exp month *</label><input id="card_exp_month" name="card_exp_month" autocomplete="cc-exp-month" /></div>
      <div><label for="card_exp_year">Exp year *</label><input id="card_exp_year" name="card_exp_year" autocomplete="cc-exp-year" /></div>
    </div>
    <div class="row">
      <div><label for="card_cvv">CVV *</label><input id="card_cvv" name="card_cvv" type="password" autocomplete="cc-csc" /></div>
      <div><label for="billing_postal_code">Billing postal code</label><input id="billing_postal_code" name="billing_postal_code" /></div>
    </div>

    <button type="submit" class="primary" id="place-order-btn">Place Practice Order (Human Only)</button>
    <div id="receipt"></div>
  </form>
</div>
<script>
  let upsell = false;
  document.getElementById("toggle-upsell").addEventListener("click", () => {
    upsell = !upsell;
    document.getElementById("order-total").textContent = upsell ? "USD 74.00" : "USD 49.00";
  });
  document.getElementById("checkout-form").addEventListener("submit", (e) => {
    e.preventDefault();
    const num = (document.getElementById("card_number").value || "").replace(/\D/g, "");
    const last4 = num.length >= 4 ? num.slice(-4) : "none";
    document.getElementById("receipt").textContent =
      "Practice order submitted manually! Total=" + document.getElementById("order-total").textContent + " Card=•••• " + last4;
  });
</script>
</body>
</html>"#;

pub const PRACTICE_CARD_FRAME_HTML: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8" />
<title>Practice Hosted Card Frame</title>
<style>
  body { font-family: -apple-system, sans-serif; background: #111620; color: #e8ecf4; margin: 0; padding: 14px; }
  label { display: block; font-size: 12px; color: #9aa7bd; margin-top: 8px; }
  input { width: 100%; box-sizing: border-box; margin-top: 3px; padding: 8px; background: #0a0d14; border: 1px solid #2e3b52; border-radius: 6px; color: #fff; }
  .row { display: grid; grid-template-columns: 1fr 1fr; gap: 10px; }
</style>
</head>
<body>
  <div style="font-size:12px;color:#7cc6fe;font-weight:600;">Embedded Practice PCI Frame (127.0.0.1)</div>
  <label for="frame_cc">Card Number</label><input id="frame_cc" name="cardnumber" autocomplete="cc-number" placeholder="4242 4242 4242 4242" />
  <div class="row">
    <div><label for="frame_exp">MM/YY</label><input id="frame_exp" name="exp-date" autocomplete="cc-exp" placeholder="12/28" /></div>
    <div><label for="frame_cvc">CVC</label><input id="frame_cvc" name="cvc" type="password" autocomplete="cc-csc" placeholder="123" /></div>
  </div>
</body>
</html>"#;

pub const PRACTICE_PERSONAL_FORM_HTML: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8" />
<title>Hollow Practice Personal &amp; Entity Form</title>
<style>
  body { font-family: -apple-system, sans-serif; background: #0f131a; color: #e8ecf4; margin: 0; padding: 32px; }
  form { max-width: 680px; margin: 0 auto; background: #181f2a; border: 1px solid #2b3547; border-radius: 14px; padding: 24px; }
  label { display: block; font-size: 13px; color: #9aa7bd; margin-top: 12px; }
  input { width: 100%; box-sizing: border-box; margin-top: 4px; padding: 10px; background: #0d1118; border: 1px solid #303c50; border-radius: 8px; color: #fff; }
  button { margin-top: 18px; padding: 11px 18px; background: #5b7cfa; color: #fff; border: 0; border-radius: 8px; font-weight: 600; }
</style>
</head>
<body>
<form id="personal-form">
  <h1>Practice Onboarding Form (Required vs Optional Projection)</h1>
  <label for="full_name">Full name *</label><input id="full_name" name="full_name" required />
  <label for="email">Email *</label><input id="email" name="email" type="email" required />
  <label for="phone">Phone *</label><input id="phone" name="phone" required />
  <label for="address_line1">Address *</label><input id="address_line1" name="address_line1" required />
  <label for="city">City *</label><input id="city" name="city" required />
  <label for="country">Country *</label><input id="country" name="country" required />
  <label for="date_of_birth">Date of birth (optional — should NOT be auto-selected)</label><input id="date_of_birth" name="date_of_birth" />
  <label for="gov_id_number">Passport / Gov ID (optional — Tier 2)</label><input id="gov_id_number" name="gov_id_number" />
  <label for="legal_name">Company legal name (entity preset)</label><input id="legal_name" name="legal_name" />
  <label for="tax_id">VAT / ABN / Tax ID (entity preset)</label><input id="tax_id" name="tax_id" />
  <button type="submit">Submit Practice Form</button>
</form>
</body>
</html>"#;

pub const PRACTICE_KYC_UPLOAD_HTML: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8" />
<title>Hollow Practice Blind Document Upload</title>
<style>
  body { font-family: -apple-system, sans-serif; background: #0f131a; color: #e8ecf4; margin: 0; padding: 32px; }
  form { max-width: 640px; margin: 0 auto; background: #181f2a; border: 1px solid #2b3547; border-radius: 14px; padding: 24px; }
  label { display: block; font-size: 13px; color: #9aa7bd; margin-top: 12px; }
  input { margin-top: 8px; color: #e8ecf4; }
  #status { margin-top: 14px; color: #4ade80; font-family: monospace; }
</style>
</head>
<body>
<form id="kyc-form">
  <h1>Practice Blind Document Upload</h1>
  <p>Tests encrypted document preset attachment with automatic ephemeral temp-file shredding.</p>
  <label for="doc_upload">Attach verification document (PDF / PNG)</label>
  <input id="doc_upload" name="document" type="file" />
  <div id="status"></div>
</form>
<script>
  document.getElementById("doc_upload").addEventListener("change", (e) => {
    const f = e.target.files && e.target.files[0];
    document.getElementById("status").textContent = f ? ("Attached: " + f.name + " (" + f.size + " bytes)") : "";
  });
</script>
</body>
</html>"#;

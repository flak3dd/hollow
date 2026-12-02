//! End-to-end wallet fills against a real (headless) Chrome and a local
//! checkout page served over loopback HTTP.
//!
//! `#[ignore]`d like the other browser tests. Run with:
//!
//! ```text
//! HOLLOW_NO_KEYCHAIN=1 cargo test -p hollow-e2e --test wallet_fill -- --ignored --test-threads=1
//! ```
//!
//! Only test card numbers appear here.

use hollow_api::wallet::{frame_permitted, plan_card, plan_details, FillKind};
use hollow_cdp::{attach_first_page, CdpClient, ObserveOptions};
use hollow_core::BrowserSettings;
use hollow_e2e::{free_port, Sandbox, STARTUP_GRACE};
use hollow_profile::{Engine, LaunchOptions};
use hollow_store::{CardSecret, CustomField, DetailsSecret, PostalAddress};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const PAN: &str = "4242424242424242";
const CVC: &str = "737";

const CHECKOUT: &str = r##"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><title>Checkout</title></head>
<body>
<form id="checkout" action="/submitted" method="post">
  <fieldset id="contact"><legend>Contact</legend>
    <label>First name <input name="first_name"></label>
    <label>Last name <input name="last_name"></label>
    <label>Email <input type="email" name="email"></label>
    <label>Phone <input type="tel" name="phone"></label>
    <label>Company <input name="company"></label>
    <label>Loyalty ID <input name="loyalty_id"></label>
    <label>Date of birth <input name="dob" placeholder="DD/MM/YYYY"></label>
  </fieldset>
  <fieldset id="shipping"><legend>Delivery</legend>
    <label>Street <input name="ship_line1" autocomplete="shipping address-line1"></label>
    <label>City <input name="ship_city" autocomplete="shipping address-level2"></label>
    <label>Postcode <input name="ship_zip" autocomplete="shipping postal-code"></label>
    <label>Country <select name="ship_country" autocomplete="shipping country">
      <option value="">Choose</option><option value="AU">Australia</option><option value="NZ">New Zealand</option>
    </select></label>
  </fieldset>
  <fieldset id="payment"><legend>Payment</legend>
    <label>Name on card <input name="ccname" autocomplete="cc-name"></label>
    <label>Card number <input name="cardnumber" autocomplete="cc-number" inputmode="numeric"></label>
    <label>Expiry month <select name="exp_month" autocomplete="cc-exp-month">
      <option value="">MM</option>
      <option value="01">01</option><option value="02">02</option><option value="03">03</option>
      <option value="04">04</option><option value="05">05</option><option value="06">06</option>
      <option value="07">07</option><option value="08">08</option><option value="09">09</option>
      <option value="10">10</option><option value="11">11</option><option value="12">12</option>
    </select></label>
    <label>Expiry year <select name="exp_year" autocomplete="cc-exp-year">
      <option value="">YYYY</option><option>2029</option><option>2030</option><option>2031</option>
    </select></label>
    <label>Billing street <input name="bill_line1" autocomplete="billing address-line1"></label>
    <label>Billing postcode <input name="bill_zip" autocomplete="billing postal-code"></label>
    <iframe id="cvcframe" src="/cvc" style="height:60px"></iframe>
  </fieldset>
  <button type="submit">Pay now</button>
</form>
<script>
  window.__submitted = false;
  document.getElementById('checkout').addEventListener('submit', () => { window.__submitted = true; });
</script>
</body></html>
"##;

const CVC_FRAME: &str = r##"<!doctype html><html><body>
<label>Security code <input name="cvc" autocomplete="cc-csc" maxlength="4"></label>
</body></html>"##;

/// A checkout whose card fields live in cross-origin iframes, the way Stripe
/// Elements, Braintree Hosted Fields and Adyen secured fields do. Served from
/// `localhost`; the fields come from `127.0.0.1` on another port, a
/// different site, so Chrome runs them out of process.
const OOPIF_CHECKOUT: &str = r##"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><title>Pay</title></head>
<body>
<form id="pay" action="/submitted" method="post">
  <label>Email <input type="email" name="email"></label>
  <label>Name on card <input name="ccname" autocomplete="cc-name"></label>
  <div>Card number <iframe name="__privateStripeFrame1" src="__PROVIDER__/number" style="width:320px;height:44px"></iframe></div>
  <div>Expiry <iframe src="__PROVIDER__/expiry" style="width:160px;height:44px"></iframe></div>
  <div>CVC <iframe src="__PROVIDER__/cvc" style="width:160px;height:44px"></iframe></div>
  <button type="submit">Pay</button>
</form>
<p id="echo">Card on file: 4242 4242 4242 4242</p>
<script>
  window.__submitted = false;
  window.__got = {};
  document.getElementById('pay').addEventListener('submit', () => { window.__submitted = true; });
  window.addEventListener('message', (e) => { if (e.data && e.data.field) window.__got[e.data.field] = e.data.value; });
</script>
</body></html>
"##;

/// A provider field that, like real hosted fields, throws away anything that
/// is not trusted input and formats what is.
const PROVIDER_FIELD: &str = r##"<!doctype html><html><body style="margin:0">
<input id="f" name="__NAME__" autocomplete="__AC__" placeholder="__PH__" __EXTRA__ style="width:140px;height:30px">
<script>
  const el = document.getElementById('f');
  const field = '__NAME__';
  const report = () => parent.postMessage({ field, value: el.value }, '*');
  const keysOnly = __KEYS_ONLY__;
  let typed = '';
  el.addEventListener('beforeinput', (e) => { if (!e.isTrusted || keysOnly) e.preventDefault(); });
  el.addEventListener('input', (e) => {
    if (!e.isTrusted) { el.value = ''; report(); return; }
    const d = el.value.replace(/\D/g, '');
    el.value = field === 'cardnumber' ? d.slice(0, 16).replace(/(\d{4})(?=\d)/g, '$1 ')
      : field === 'exp-date' ? (d.length > 2 ? d.slice(0, 2) + ' / ' + d.slice(2, 4) : d)
      : d.slice(0, 4);
    report();
  });
  // The code field only listens to keystrokes, so an insert alone leaves it empty.
  el.addEventListener('keydown', (e) => {
    if (!keysOnly) return;
    e.preventDefault();
    if (!e.isTrusted) return;
    if (e.key === 'Backspace') typed = typed.slice(0, -1);
    else if (/^\d$/.test(e.key)) typed = (typed + e.key).slice(0, 4);
    el.value = typed;
    report();
  });
</script></body></html>"##;

fn permit_on<'a>(
    top: &'a str,
    allowed: &'a [String],
) -> impl Fn(&hollow_cdp::ScannedFrame) -> bool + 'a {
    move |f| frame_permitted(FillKind::Card, top, f, allowed)
}

fn provider_page(path: &str) -> String {
    let (name, ac, ph, extra, keys_only) = match path {
        "/number" => (
            "cardnumber",
            "cc-number",
            "1234 1234 1234 1234",
            "inputmode=\"numeric\"",
            "false",
        ),
        "/expiry" => ("exp-date", "cc-exp", "MM / YY", "maxlength=\"7\"", "false"),
        _ => ("cvc", "cc-csc", "CVC", "maxlength=\"4\"", "true"),
    };
    PROVIDER_FIELD
        .replace("__NAME__", name)
        .replace("__AC__", ac)
        .replace("__PH__", ph)
        .replace("__EXTRA__", extra)
        .replace("__KEYS_ONLY__", keys_only)
}

/// Serves the provider's field documents.
async fn serve_provider() -> u16 {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let body = provider_page(req.split_whitespace().nth(1).unwrap_or("/"));
                let resp = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            });
        }
    });
    port
}

fn shared_rt() -> &'static tokio::runtime::Runtime {
    static RT: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("build runtime")
    })
}

/// Serves the checkout and its card-code frame; records any form submission.
async fn serve(submitted: Arc<AtomicBool>, provider_origin: String) -> u16 {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            let submitted = submitted.clone();
            let oopif = OOPIF_CHECKOUT.replace("__PROVIDER__", &provider_origin);
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req.split_whitespace().nth(1).unwrap_or("/");
                let body = match path {
                    "/oopif" => oopif.as_str(),
                    "/cvc" => CVC_FRAME,
                    "/submitted" => {
                        submitted.store(true, Ordering::SeqCst);
                        "submitted"
                    }
                    _ => CHECKOUT,
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            });
        }
    });
    port
}

struct Harness {
    client: CdpClient,
    url: String,
    oopif_url: String,
    provider_origin: String,
    submitted: Arc<AtomicBool>,
    _sandbox: Sandbox,
    chrome: std::process::Child,
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = self.chrome.kill();
        let _ = self.chrome.wait();
    }
}

fn harness() -> Harness {
    let sandbox = Sandbox::new().expect("sandbox");
    let engine = Engine::discover_system().expect("a system Chrome");
    let udd = sandbox.path().join("udd");
    std::fs::create_dir_all(&udd).unwrap();
    let port = free_port();
    let settings = BrowserSettings {
        headless: true,
        ..Default::default()
    };
    let args = engine.launch_args(
        &LaunchOptions::new(&udd, port)
            .initial_url("about:blank")
            .window(1280, 1400)
            .settings(&settings),
    );
    let chrome = std::process::Command::new(&engine.binary)
        .args(&args)
        // Deterministic out-of-process iframes for cross-site frames.
        .arg("--site-per-process")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("spawn Chrome");
    let submitted = Arc::new(AtomicBool::new(false));
    let (client, url, oopif_url, provider_origin) = shared_rt().block_on(async {
        let provider_origin = format!("http://127.0.0.1:{}", serve_provider().await);
        let http = serve(submitted.clone(), provider_origin.clone()).await;
        let url = format!("http://127.0.0.1:{http}/checkout");
        let oopif_url = format!("http://localhost:{http}/oopif");
        let page = attach_first_page(port, STARTUP_GRACE)
            .await
            .expect("attach");
        let c = CdpClient::connect(&page.ws_url).await.expect("connect");
        c.setup().await.expect("setup");
        c.navigate(&url, Duration::from_secs(20))
            .await
            .expect("navigate");
        // Let the frame load.
        tokio::time::sleep(Duration::from_millis(500)).await;
        (c, url, oopif_url, provider_origin)
    });
    Harness {
        client,
        url,
        oopif_url,
        provider_origin,
        submitted,
        _sandbox: sandbox,
        chrome,
    }
}

async fn value(c: &CdpClient, expr: &str) -> String {
    c.evaluate(expr)
        .await
        .expect("evaluate")
        .value
        .and_then(|v| v.as_str().map(str::to_string).or(Some(v.to_string())))
        .unwrap_or_default()
}

async fn field(c: &CdpClient, name: &str) -> String {
    value(c, &format!("document.querySelector('[name={name}]').value")).await
}

#[allow(clippy::field_reassign_with_default)]
fn card() -> CardSecret {
    let mut c = CardSecret::default();
    c.number = PAN.into();
    c.exp_month = 4;
    c.exp_year = 2031;
    c.cvc = Some(CVC.into());
    c.holder_name = Some("Jane Q Tester".into());
    let mut a = PostalAddress::default();
    a.line1 = Some("1 Card St".into());
    a.postcode = Some("3000".into());
    c.billing = Some(a);
    c
}

#[allow(clippy::field_reassign_with_default)]
fn preset() -> DetailsSecret {
    let mut d = DetailsSecret::default();
    d.given_name = Some("Jane".into());
    d.family_name = Some("Tester".into());
    d.email = Some("jane@example.test".into());
    d.phone = Some("+61 400 000 000".into());
    d.company = Some("Example Pty Ltd".into());
    d.birth_date = Some("1990-07-14".into());
    d.address.line1 = Some("2 Home Rd".into());
    d.address.city = Some("Melbourne".into());
    d.address.postcode = Some("3121".into());
    d.address.country = Some("AU".into());
    d.custom = vec![CustomField {
        key: "loyalty_id".into(),
        value: "LOY-42".into(),
    }];
    d
}

#[test]
#[ignore = "launches a real Chrome; run with --ignored --test-threads=1"]
fn a_card_and_a_preset_fill_a_checkout_without_submitting_it() {
    let h = harness();
    shared_rt().block_on(async {
        let c = &h.client;
        let custom = vec!["loyalty_id".to_string()];
        let scan = c.autofill_scan(&custom).await.expect("scan");
        let top = scan.top_origin.clone();
        assert!(top.starts_with("http://127.0.0.1:"), "{top}");
        assert_eq!(scan.frames.len(), 2, "top page and the same-origin card-code frame");
        let kinds: Vec<&str> = scan
            .frames
            .iter()
            .flat_map(|f| f.fields.iter().map(|x| x.kind.as_str()))
            .collect();
        for k in [
            "cc-number",
            "cc-exp-month",
            "cc-exp-year",
            "cc-csc",
            "cc-name",
            "given-name",
            "family-name",
            "email",
            "tel",
            "custom:loyalty_id",
            "bday",
        ] {
            assert!(kinds.contains(&k), "{k} not found in {kinds:?}");
        }

        // The details preset first: contact and delivery, never the card or
        // the billing section.
        let d = preset();
        let permit = |f: &hollow_cdp::ScannedFrame| frame_permitted(FillKind::Details, &top, f, &[]);
        let plan = plan_details(&scan, &permit, &d);
        let report = c.autofill_fill(&scan, &plan.writes).await;
        assert!(report.failed.is_empty(), "{:?}", report.failed);
        assert_eq!(field(c, "first_name").await, "Jane");
        assert_eq!(field(c, "last_name").await, "Tester");
        assert_eq!(field(c, "email").await, "jane@example.test");
        assert_eq!(field(c, "phone").await, "+61 400 000 000");
        assert_eq!(field(c, "company").await, "Example Pty Ltd");
        assert_eq!(field(c, "loyalty_id").await, "LOY-42");
        assert_eq!(field(c, "dob").await, "14/07/1990");
        assert_eq!(field(c, "ship_line1").await, "2 Home Rd");
        assert_eq!(field(c, "ship_city").await, "Melbourne");
        assert_eq!(field(c, "ship_zip").await, "3121");
        assert_eq!(field(c, "ship_country").await, "AU");
        assert_eq!(field(c, "cardnumber").await, "");
        assert_eq!(field(c, "bill_line1").await, "", "billing belongs to the card");

        // Then the card: card fields, the frame's code, and the billing section.
        let scan = c.autofill_scan(&[]).await.expect("rescan");
        let cs = card();
        let permit = |f: &hollow_cdp::ScannedFrame| frame_permitted(FillKind::Card, &top, f, &[]);
        let plan = plan_card(&scan, &permit, &cs, None);
        let report = c.autofill_fill(&scan, &plan.writes).await;
        assert!(report.failed.is_empty(), "{:?}", report.failed);
        assert_eq!(field(c, "cardnumber").await, PAN);
        assert_eq!(field(c, "ccname").await, "Jane Q Tester");
        assert_eq!(field(c, "exp_month").await, "04");
        assert_eq!(field(c, "exp_year").await, "2031");
        assert_eq!(field(c, "bill_line1").await, "1 Card St");
        assert_eq!(field(c, "bill_zip").await, "3000");
        assert_eq!(field(c, "ship_line1").await, "2 Home Rd", "delivery untouched");
        assert_eq!(
            value(
                c,
                "document.getElementById('cvcframe').contentDocument.querySelector('[name=cvc]').value"
            )
            .await,
            CVC
        );

        // What a model would read: card values are hidden in the snapshot.
        let (snap, _) = c.observe(&ObserveOptions::default()).await.expect("observe");
        let json = serde_json::to_string(&snap).unwrap();
        assert!(!json.contains(PAN), "snapshot leaked the card number");
        let card_ref = snap
            .elements
            .iter()
            .find(|r| r.name.contains("Card number"))
            .expect("card number field in snapshot");
        assert_eq!(card_ref.sensitive.as_deref(), Some("card"));
        assert_eq!(card_ref.value.as_deref(), Some(hollow_cdp::HIDDEN_VALUE));

        // Nothing was submitted.
        assert_eq!(value(c, "String(window.__submitted)").await, "false");
        assert_eq!(value(c, "location.href").await, h.url);
        assert!(!h.submitted.load(Ordering::SeqCst));
    });
}

#[test]
#[ignore = "launches a real Chrome; run with --ignored --test-threads=1"]
fn a_card_fills_cross_origin_provider_frames_only_when_permitted() {
    let h = harness();
    shared_rt().block_on(async {
        let c = &h.client;
        c.navigate(&h.oopif_url, Duration::from_secs(20))
            .await
            .expect("navigate");
        tokio::time::sleep(Duration::from_millis(800)).await;

        let scan = c.autofill_scan(&[]).await.expect("scan");
        let top = scan.top_origin.clone();
        assert!(top.starts_with("http://localhost:"), "{top}");
        let provider: Vec<&hollow_cdp::ScannedFrame> = scan
            .frames
            .iter()
            .filter(|f| f.origin == h.provider_origin)
            .collect();
        assert_eq!(
            provider.len(),
            3,
            "three provider frames: {:?}",
            scan.frames
        );
        assert!(provider.iter().all(|f| f.out_of_process), "{provider:?}");
        let kinds: Vec<&str> = provider
            .iter()
            .flat_map(|f| f.fields.iter().map(|x| x.kind.as_str()))
            .collect();
        for k in ["cc-number", "cc-exp", "cc-csc"] {
            assert!(kinds.contains(&k), "{k} missing from {kinds:?}");
        }
        assert!(
            scan.unreachable_frames.is_empty(),
            "{:?}",
            scan.unreachable_frames
        );

        // Not a payment host and not on the card's sites: nothing goes in.
        let cs = card();
        let deny = |f: &hollow_cdp::ScannedFrame| frame_permitted(FillKind::Card, &top, f, &[]);
        let plan = plan_card(&scan, &deny, &cs, None);
        assert!(
            plan.writes
                .iter()
                .all(|w| !provider.iter().any(|f| f.frame_id == w.frame_id)),
            "a frame outside the allowlist was planned: {:?}",
            plan.writes
        );

        // On the card's allowed sites: number, expiry and code go in as
        // trusted input; the code field only takes keystrokes.
        let allowed = vec!["127.0.0.1".to_string()];
        let permit =
            |f: &hollow_cdp::ScannedFrame| frame_permitted(FillKind::Card, &top, f, &allowed);
        let plan = plan_card(&scan, &permit, &cs, None);
        let report = c.autofill_fill(&scan, &plan.writes).await;
        c.autofill_release(&scan).await;
        assert!(report.failed.is_empty(), "{:?}", report.failed);
        eprintln!("fill methods: {:?}", report.methods);
        assert!(
            report
                .methods
                .iter()
                .any(|m| m.starts_with("cc-csc:") && m.contains("keystrokes")),
            "the keystroke-only code field needed typing: {:?}",
            report.methods
        );
        for k in ["cc-number", "cc-exp", "cc-csc", "cc-name"] {
            assert!(
                report.filled.iter().any(|f| f == k),
                "{k} not filled: {report:?}"
            );
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        let got = |field: &str| format!("String(window.__got['{field}'] || '')");
        assert_eq!(value(c, &got("cardnumber")).await, "4242 4242 4242 4242");
        assert_eq!(value(c, &got("exp-date")).await, "04 / 31");
        assert_eq!(value(c, &got("cvc")).await, CVC);
        assert_eq!(field(c, "ccname").await, "Jane Q Tester");

        // What a model would read holds no card values from any frame, once
        // the page's own echo is scrubbed the way every snapshot is.
        let (mut snap, _) = c
            .observe(&ObserveOptions::default())
            .await
            .expect("observe");
        let mut redactor = hollow_api::wallet::Redactor::default();
        redactor.add_pan(PAN);
        redactor.add_code(CVC);
        redactor.scrub_snapshot(&mut snap);
        let json = serde_json::to_string(&snap).unwrap();
        assert!(
            !json.contains(PAN) && !json.contains("4242 4242 4242 4242"),
            "{json}"
        );
        assert!(
            json.contains("[card number hidden]"),
            "the page echo was scrubbed"
        );

        // A rescan after release attaches afresh and sees the filled values.
        let again = c.autofill_scan(&[]).await.expect("rescan");
        assert!(again
            .frames
            .iter()
            .filter(|f| f.out_of_process)
            .flat_map(|f| &f.fields)
            .all(|f| f.has_value));
        c.autofill_release(&again).await;

        // The trusted-click path: reload, and focus every provider field with
        // a real pointer click into its frame.
        c.navigate(&h.oopif_url, Duration::from_secs(20))
            .await
            .expect("reload");
        tokio::time::sleep(Duration::from_millis(800)).await;
        let scan = c.autofill_scan(&[]).await.expect("scan");
        let plan = plan_card(&scan, &permit_on(&scan.top_origin, &allowed), &cs, None);
        let report = c
            .autofill_fill_with(
                &scan,
                &plan.writes,
                hollow_cdp::FillOptions {
                    force_trusted_click: true,
                },
            )
            .await;
        c.autofill_release(&scan).await;
        assert!(report.failed.is_empty(), "{:?}", report.failed);
        eprintln!("fill methods (clicks): {:?}", report.methods);
        for k in ["cc-number", "cc-exp", "cc-csc"] {
            assert!(
                report
                    .methods
                    .iter()
                    .any(|m| m.starts_with(&format!("{k}:")) && m.contains("trusted click")),
                "{k} was not clicked into: {:?}",
                report.methods
            );
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(value(c, &got("cardnumber")).await, "4242 4242 4242 4242");
        assert_eq!(value(c, &got("cvc")).await, CVC);

        assert_eq!(value(c, "String(window.__submitted)").await, "false");
        assert_eq!(value(c, "location.href").await, h.oopif_url);
        assert!(!h.submitted.load(Ordering::SeqCst));
    });
}

/// The whole app-side path against provider frames: prepare (which names the
/// provider frame), approve, fill; and the fill refused when a frame from
/// another origin appears, or the page moves, after approval.
#[test]
#[ignore = "launches a real Chrome; run with --ignored --test-threads=1"]
fn an_approved_fill_into_provider_frames_is_pinned_to_the_approved_origins() {
    use hollow_api::wallet::{execute_fill, prepare_fill, CardInput};
    let h = harness();
    shared_rt().block_on(async {
        let c = &h.client;
        let secrets = Arc::new(hollow_store::SecretBox::new(
            &hollow_store::MasterKey::from_bytes([5u8; 32]),
        ));
        let conn = hollow_store::open_in_memory(&secrets).expect("store");
        let svc = hollow_api::service::Service::new(
            conn,
            secrets,
            Arc::new(hollow_api::appearance::Appearance::load(h._sandbox.path())),
        );
        let card = svc
            .create_wallet_card(CardInput {
                label: "Test Visa".into(),
                number: Some(PAN.into()),
                exp_month: 4,
                exp_year: 2031,
                cvc: Some(CVC.into()),
                holder_name: Some("Jane Q Tester".into()),
                // The checkout's site and its (stand-in) provider's.
                allowed_domains: vec!["localhost".into(), "127.0.0.1".into()],
                ..Default::default()
            })
            .await
            .expect("card");
        let other_provider = format!("http://localhost:{}", serve_provider().await);

        let load = || async {
            c.navigate(&h.oopif_url, Duration::from_secs(20))
                .await
                .expect("navigate");
            tokio::time::sleep(Duration::from_millis(800)).await;
        };
        let approve = |p: &hollow_api::wallet::PreparedFill| {
            let p = p.clone();
            let svc = &svc;
            async move {
                let a = svc
                    .request_fill_approval(&p, None, "test", None, 60)
                    .await
                    .expect("approval");
                svc.resolve_fill_approval(&a.id, true)
                    .await
                    .expect("approve");
                a.id
            }
        };

        // 1. Approved and filled; the approval names the provider frame.
        load().await;
        let prepared = prepare_fill(c, &svc, FillKind::Card, &card.meta.id, None)
            .await
            .expect("prepare");
        assert_eq!(prepared.frame_origins, vec![h.provider_origin.clone()]);
        let summary = prepared.approval_summary();
        assert!(
            summary.contains("Test Visa") && summary.contains("4242"),
            "{summary}"
        );
        assert!(summary.contains("fields hosted by 127.0.0.1"), "{summary}");
        assert!(!summary.contains(PAN));
        let id = approve(&prepared).await;
        let (outcome, redactor) = execute_fill(c, &svc, &prepared, Some(&id))
            .await
            .expect("fill");
        assert_eq!(outcome.status, "filled", "{outcome:?}");
        let json = serde_json::to_string(&outcome).unwrap();
        assert!(!json.contains(PAN) && !json.contains("4242 4242"), "{json}");
        assert!(outcome.message.contains("Nothing was submitted"));
        assert_eq!(
            redactor.scrub(&format!("x {PAN} y")),
            "x [card number hidden] y"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(
            value(c, "String(window.__got['cardnumber'] || '')").await,
            "4242 4242 4242 4242"
        );
        // Spent: the same approval cannot fill again.
        assert!(execute_fill(c, &svc, &prepared, Some(&id)).await.is_err());

        // 2. After approval the card-number frame is swapped for one from
        //    another origin: nothing is filled and the approval is withdrawn.
        load().await;
        let prepared = prepare_fill(c, &svc, FillKind::Card, &card.meta.id, None)
            .await
            .expect("prepare");
        let id = approve(&prepared).await;
        value(
            c,
            &format!("document.querySelector('iframe').src = '{other_provider}/number'; 'ok'"),
        )
        .await;
        tokio::time::sleep(Duration::from_millis(800)).await;
        let err = execute_fill(c, &svc, &prepared, Some(&id))
            .await
            .expect_err("a new frame origin must stop the fill");
        assert!(err.contains("moved into frames from localhost"), "{err}");
        let after = svc.get_fill_approval(&id).await.expect("approval");
        assert_ne!(format!("{:?}", after.status), "Approved");
        assert_eq!(
            value(c, "String(window.__got['cardnumber'] || '')").await,
            ""
        );

        // 3. After approval the page itself moves to another site.
        load().await;
        let prepared = prepare_fill(c, &svc, FillKind::Card, &card.meta.id, None)
            .await
            .expect("prepare");
        let id = approve(&prepared).await;
        c.navigate(
            &h.oopif_url.replace("localhost", "127.0.0.1"),
            Duration::from_secs(20),
        )
        .await
        .expect("navigate");
        tokio::time::sleep(Duration::from_millis(500)).await;
        let err = execute_fill(c, &svc, &prepared, Some(&id))
            .await
            .expect_err("a moved page must stop the fill");
        assert!(err.contains("the page moved"), "{err}");

        assert_eq!(value(c, "String(window.__submitted)").await, "false");
        assert!(!h.submitted.load(Ordering::SeqCst));
    });
}

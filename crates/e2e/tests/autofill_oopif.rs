//! End-to-end cross-origin OOPIF payment-frame autofill tests against a real
//! (headless) Chrome and local synthetic loopback HTTP servers.
//!
//! `#[ignore]`d like the other browser tests. Run with:
//!
//! ```text
//! HOLLOW_NO_KEYCHAIN=1 cargo test -p hollow-e2e --test autofill_oopif -- --ignored --test-threads=1
//! ```

use hollow_api::autofill::{build_fill_writes, fill_frame_origins, frame_permitted};
use hollow_cdp::{attach_first_page, CdpClient, FillOptions, ObserveOptions};
use hollow_core::BrowserSettings;
use hollow_e2e::{free_port, Sandbox, STARTUP_GRACE};
use hollow_profile::{Engine, LaunchOptions};
use hollow_store::{
    AutofillPresetKind, AutofillPresetMetadata, AutofillPresetRecord, SealedAutofillPayload,
};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const PAN: &str = "4242424242424242";
const CVC: &str = "737";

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

async fn serve_checkout(submitted: Arc<AtomicBool>, provider_origin: String) -> u16 {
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
                    "/submitted" => {
                        submitted.store(true, Ordering::SeqCst);
                        "submitted"
                    }
                    _ => oopif.as_str(),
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

fn shared_rt() -> &'static tokio::runtime::Runtime {
    static RT: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("build runtime")
    })
}

struct Harness {
    client: CdpClient,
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
        .arg("--site-per-process")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("spawn Chrome");
    let submitted = Arc::new(AtomicBool::new(false));
    let (client, oopif_url, provider_origin) = shared_rt().block_on(async {
        let provider_origin = format!("http://127.0.0.1:{}", serve_provider().await);
        let http = serve_checkout(submitted.clone(), provider_origin.clone()).await;
        let oopif_url = format!("http://localhost:{http}/oopif");
        let page = attach_first_page(port, STARTUP_GRACE)
            .await
            .expect("attach");
        let c = CdpClient::connect(&page.ws_url).await.expect("connect");
        c.setup().await.expect("setup");
        c.navigate(&oopif_url, Duration::from_secs(20))
            .await
            .expect("navigate");
        tokio::time::sleep(Duration::from_millis(800)).await;
        (c, oopif_url, provider_origin)
    });
    Harness {
        client,
        oopif_url,
        provider_origin,
        submitted,
        _sandbox: sandbox,
        chrome,
    }
}

async fn eval_str(c: &CdpClient, expr: &str) -> String {
    c.evaluate(expr)
        .await
        .expect("evaluate")
        .value
        .and_then(|v| v.as_str().map(str::to_string).or(Some(v.to_string())))
        .unwrap_or_default()
}

fn card_preset_with_origins(
    allowed_origins: Vec<String>,
) -> (AutofillPresetRecord, SealedAutofillPayload) {
    let rec = AutofillPresetRecord {
        id: "preset_card_1".into(),
        kind: AutofillPresetKind::Card,
        alias: "test_visa".into(),
        label: "Test Visa".into(),
        tier: 2,
        profile_id: None,
        country_code: Some("AU".into()),
        metadata: AutofillPresetMetadata {
            card_brand: Some("Visa".into()),
            last4: Some("4242".into()),
            exp_month: Some(4),
            exp_year: Some(2031),
            require_known_psp_iframe: true,
            allowed_origins,
            masked_summary: Some("Visa •••• 4242 (04/2031)".into()),
            ..Default::default()
        },
        created_at: "2026-01-01T00:00:00Z".into(),
        updated_at: "2026-01-01T00:00:00Z".into(),
    };
    let payload = SealedAutofillPayload::Card {
        number: PAN.into(),
        cvv: Some(CVC.into()),
        exp_month: 4,
        exp_year: 2031,
        cardholder_name: "Jane Q Tester".into(),
        billing_postal_code: Some("3000".into()),
        billing_address_line1: Some("1 Test Street".into()),
        billing_city: Some("Melbourne".into()),
        billing_region: Some("VIC".into()),
        billing_country: Some("AU".into()),
    };
    (rec, payload)
}

#[test]
#[ignore = "launches a real Chrome; run with --ignored --test-threads=1"]
fn card_preset_fills_cross_origin_oopif_frames_without_submitting() {
    let h = harness();
    shared_rt().block_on(async {
        let c = &h.client;
        let scan = c.autofill_scan(&[]).await.expect("scan");
        let top = scan.top_origin.clone();
        assert!(top.starts_with("http://localhost:"), "{top}");

        let provider_frames: Vec<_> = scan
            .frames
            .iter()
            .filter(|f| f.origin == h.provider_origin)
            .collect();
        assert_eq!(provider_frames.len(), 3, "expected 3 OOPIF provider frames");
        assert!(provider_frames.iter().all(|f| f.out_of_process));

        let allowed_keys: HashSet<String> = [
            "card_number",
            "card_cvv",
            "card_exp_month",
            "card_exp_year",
            "cardholder_name",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();

        // 1. Restricted to `localhost` only: `127.0.0.1` cross-origin provider frames are blocked.
        let (denied_preset, payload) = card_preset_with_origins(vec!["localhost".into()]);
        assert!(provider_frames
            .iter()
            .all(|f| !frame_permitted(&denied_preset, &top, f)));
        let denied_writes = build_fill_writes(&denied_preset, &payload, &scan, &allowed_keys);
        assert!(denied_writes
            .iter()
            .all(|w| !provider_frames.iter().any(|f| f.frame_id == w.frame_id)));

        // 2. Permitted (`localhost` + `127.0.0.1`): fills OOPIF number, expiry, keystroke-only CVC, and cc-name.
        let (allowed_preset, _) =
            card_preset_with_origins(vec!["localhost".into(), "127.0.0.1".into()]);
        assert_eq!(
            fill_frame_origins(&allowed_preset, &scan),
            vec![h.provider_origin.clone()]
        );
        let writes = build_fill_writes(&allowed_preset, &payload, &scan, &allowed_keys);
        let report = c.autofill_fill(&scan, &writes).await;
        c.autofill_release(&scan).await;
        assert!(
            report.failed.is_empty(),
            "failed writes: {:?}",
            report.failed
        );
        assert!(
            report
                .methods
                .iter()
                .any(|m| m.starts_with("cc-csc:") && m.contains("keystrokes")),
            "keystroke-only CVC field must fall back to keystrokes: {:?}",
            report.methods
        );

        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(
            eval_str(c, "String(window.__got['cardnumber'] || '')").await,
            "4242 4242 4242 4242"
        );
        assert_eq!(
            eval_str(c, "String(window.__got['exp-date'] || '')").await,
            "04 / 31"
        );
        assert_eq!(eval_str(c, "String(window.__got['cvc'] || '')").await, CVC);
        assert_eq!(
            eval_str(c, "document.querySelector('[name=ccname]').value").await,
            "Jane Q Tester"
        );

        // Snapshot redaction shield scrubs the echoed PAN and never leaks card inputs.
        let (mut snap, _) = c
            .observe(&ObserveOptions::default())
            .await
            .expect("observe");
        let shield = hollow_api::autofill::RedactionShield::new();
        let pid = hollow_core::ProfileId::new();
        shield.record_fill(
            Some(pid),
            &h.oopif_url,
            "test_visa",
            AutofillPresetKind::Card,
            &[
                ("card_number".into(), PAN.into()),
                ("card_cvv".into(), CVC.into()),
            ],
        );
        shield.scrub_snapshot(&pid, &mut snap);
        let snap_json = serde_json::to_string(&snap).unwrap();
        assert!(
            !snap_json.contains(PAN) && !snap_json.contains("4242 4242"),
            "{snap_json}"
        );

        // 3. Reload and exercise `force_trusted_click: true` across cross-origin OOPIFs.
        c.navigate(&h.oopif_url, Duration::from_secs(20))
            .await
            .expect("reload");
        tokio::time::sleep(Duration::from_millis(800)).await;
        let scan2 = c.autofill_scan(&[]).await.expect("rescan");
        let writes2 = build_fill_writes(&allowed_preset, &payload, &scan2, &allowed_keys);
        let report2 = c
            .autofill_fill_with(
                &scan2,
                &writes2,
                FillOptions {
                    force_trusted_click: true,
                },
            )
            .await;
        c.autofill_release(&scan2).await;
        assert!(report2.failed.is_empty(), "{:?}", report2.failed);
        for k in ["cc-number", "cc-exp", "cc-csc"] {
            assert!(
                report2
                    .methods
                    .iter()
                    .any(|m| m.starts_with(&format!("{k}:")) && m.contains("trusted click")),
                "{k} did not use trusted click: {:?}",
                report2.methods
            );
        }

        // Form was NEVER submitted.
        assert_eq!(eval_str(c, "String(window.__submitted)").await, "false");
        assert!(!h.submitted.load(Ordering::SeqCst));
    });
}

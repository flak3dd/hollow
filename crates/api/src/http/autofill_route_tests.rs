use super::tests::{boot, get};
use super::*;

async fn send_json(
    method: reqwest::Method,
    addr: SocketAddr,
    headers: &[(&str, &str)],
    path: &str,
    body: Option<&str>,
) -> (u16, String) {
    let client = reqwest::Client::new();
    let mut req = client.request(method, format!("http://{addr}{path}"));
    if let Some(b) = body {
        req = req
            .header("Content-Type", "application/json")
            .body(b.to_string());
    }
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let res = req.send().await.unwrap();
    let status = res.status().as_u16();
    let text = res.text().await.unwrap_or_default();
    (status, text)
}

#[tokio::test]
async fn autofill_vault_never_leaks_raw_pan_cvv_or_pii_and_enforces_guardrails() {
    let (handle, root_token, _dir) = boot().await;
    let addr = handle.local_addr();
    let auth_val = format!("Bearer {root_token}");
    let hdrs = [("Authorization", auth_val.as_str())];

    // 1. Create a Saved Card with spend cap $100 and allowed merchant practice.local.
    let card_body = serde_json::json!({
        "kind": "card",
        "alias": "work_visa",
        "label": "Work Visa",
        "card_number": "4242 4242 4242 4242",
        "card_cvv": "739",
        "card_exp_month": 12,
        "card_exp_year": 2030,
        "cardholder_name": "Alex Mercer",
        "billing_postal_code": "94107",
        "max_amount_cents": 10000,
        "allowed_currencies": ["USD"],
        "allowed_merchants": ["127.0.0.1", "practice.local"]
    })
    .to_string();
    let (st, created) = send_json(
        reqwest::Method::POST,
        addr,
        &hdrs,
        "/autofill/presets",
        Some(&card_body),
    )
    .await;
    assert_eq!(st, 201, "create card: {created}");
    assert!(!created.contains("4242424242424242"));
    assert!(!created.contains("4242 4242"));
    assert!(!created.contains("739"));
    assert!(created.contains("4242"));
    assert!(created.contains("{{card:work_visa}}"));

    // 2. Create a Personal Detail Preset.
    let personal_body = serde_json::json!({
        "kind": "personal",
        "alias": "home_profile",
        "label": "Home Shipping",
        "full_name": "Alex Mercer",
        "email": "alex.mercer@example.com",
        "phone": "+1 415 555 0199",
        "address_line1": "742 Evergreen Terrace",
        "city": "San Francisco",
        "state": "CA",
        "postal_code": "94107",
        "country": "US"
    })
    .to_string();
    let (st, personal_created) = send_json(
        reqwest::Method::POST,
        addr,
        &hdrs,
        "/autofill/presets",
        Some(&personal_body),
    )
    .await;
    assert_eq!(st, 201, "create personal: {personal_created}");
    assert!(!personal_created.contains("742 Evergreen Terrace"));
    assert!(!personal_created.contains("alex.mercer@example.com"));
    assert!(personal_created.contains("{{preset:home_profile}}"));

    // 3. List presets must NEVER expose raw PAN, CVV, email, or street address.
    let (st, list_body) = get(addr, &hdrs, "/autofill/presets").await;
    assert_eq!(st, 200);
    assert!(!list_body.contains("4242424242424242"));
    assert!(!list_body.contains("739"));
    assert!(!list_body.contains("742 Evergreen Terrace"));
    assert!(!list_body.contains("alex.mercer@example.com"));

    // 4. Request card approval over spend cap ($249.00 > $100.00) -> hard_blocked = true.
    let over_cap_req = serde_json::json!({
        "preset_alias": "work_visa",
        "origin": "http://127.0.0.1:8787",
        "visible_total": "$249.00",
        "currency": "USD"
    })
    .to_string();
    let (st, over_cap_body) = send_json(
        reqwest::Method::POST,
        addr,
        &hdrs,
        "/autofill/approvals/request",
        Some(&over_cap_req),
    )
    .await;
    assert_eq!(st, 201, "over cap request: {over_cap_body}");
    let over_cap_json: serde_json::Value = serde_json::from_str(&over_cap_body).unwrap();
    assert_eq!(over_cap_json["hard_blocked"], true);
    let blocked_id = over_cap_json["id"].as_str().unwrap();
    let blocked_nonce = over_cap_json["nonce"].as_str().unwrap();

    // Attempting to approve a hard-blocked request returns 409 Conflict.
    let approve_blocked = serde_json::json!({
        "nonce": blocked_nonce,
        "approval_source": "desktop"
    })
    .to_string();
    let (st, _) = send_json(
        reqwest::Method::POST,
        addr,
        &hdrs,
        &format!("/autofill/approvals/{blocked_id}/approve"),
        Some(&approve_blocked),
    )
    .await;
    assert_eq!(st, 409);

    // 5. Request valid card approval ($49.00), then simulate dynamic upsell mutation ($57.00) -> 409 + aborted_mutated receipt.
    let ok_req = serde_json::json!({
        "preset_alias": "work_visa",
        "origin": "http://127.0.0.1:8787",
        "visible_total": "$49.00",
        "currency": "USD"
    })
    .to_string();
    let (st, mut_body) = send_json(
        reqwest::Method::POST,
        addr,
        &hdrs,
        "/autofill/approvals/request",
        Some(&ok_req),
    )
    .await;
    assert_eq!(st, 201);
    let mut_json: serde_json::Value = serde_json::from_str(&mut_body).unwrap();
    assert_eq!(mut_json["hard_blocked"], false);
    let mut_id = mut_json["id"].as_str().unwrap();
    let mut_nonce = mut_json["nonce"].as_str().unwrap();

    let mutated_approve = serde_json::json!({
        "nonce": mut_nonce,
        "current_origin": "http://127.0.0.1:8787",
        "current_visible_total": "$57.00",
        "approval_source": "desktop"
    })
    .to_string();
    let (st, _) = send_json(
        reqwest::Method::POST,
        addr,
        &hdrs,
        &format!("/autofill/approvals/{mut_id}/approve"),
        Some(&mutated_approve),
    )
    .await;
    assert_eq!(st, 409);

    // 6. Fresh valid card approval -> succeeds, activates non-submit freeze, and rejects replay!
    let (st, valid_body) = send_json(
        reqwest::Method::POST,
        addr,
        &hdrs,
        "/autofill/approvals/request",
        Some(&ok_req),
    )
    .await;
    assert_eq!(st, 201);
    let valid_json: serde_json::Value = serde_json::from_str(&valid_body).unwrap();
    let valid_id = valid_json["id"].as_str().unwrap();
    let valid_nonce = valid_json["nonce"].as_str().unwrap();

    let approve_ok = serde_json::json!({
        "nonce": valid_nonce,
        "current_origin": "http://127.0.0.1:8787",
        "current_visible_total": "$49.00",
        "selected_fields": ["card_number", "card_exp", "card_cvv"],
        "approval_source": "desktop"
    })
    .to_string();
    let (st, fill_res) = send_json(
        reqwest::Method::POST,
        addr,
        &hdrs,
        &format!("/autofill/approvals/{valid_id}/approve"),
        Some(&approve_ok),
    )
    .await;
    assert_eq!(st, 200, "approve valid fill: {fill_res}");
    let fill_json: serde_json::Value = serde_json::from_str(&fill_res).unwrap();
    assert_eq!(fill_json["status"], "filled");
    assert_eq!(fill_json["post_card_click_frozen"], true);
    assert_eq!(fill_json["redaction_shield_active"], true);
    assert_eq!(fill_json["receipt"]["submitted_by_human"], false);
    assert!(!fill_res.contains("4242424242424242"));
    assert!(!fill_res.contains("739"));

    // Replay of the exact same nonce MUST return 409 Conflict!
    let (st, _) = send_json(
        reqwest::Method::POST,
        addr,
        &hdrs,
        &format!("/autofill/approvals/{valid_id}/approve"),
        Some(&approve_ok),
    )
    .await;
    assert_eq!(st, 409);

    // 7. Fill receipts list contains both aborted_mutated and filled with ZERO raw secrets.
    let (st, receipts_body) = get(addr, &hdrs, "/autofill/receipts").await;
    assert_eq!(st, 200);
    assert!(receipts_body.contains("aborted_mutated"));
    assert!(receipts_body.contains("filled"));
    assert!(!receipts_body.contains("4242424242424242"));
    assert!(!receipts_body.contains("739"));

    handle.shutdown().await;
}

#[tokio::test]
async fn paired_iphone_can_approve_fill_remotely_but_cannot_mutate_presets_or_open_practice_over_tunnel(
) {
    let (handle, root_token, _dir) = boot().await;
    let addr = handle.local_addr();
    let root_auth = format!("Bearer {root_token}");
    let root_hdrs = [("Authorization", root_auth.as_str())];

    // Pair an iPhone companion token.
    let (st, pair_body) = send_json(
        reqwest::Method::POST,
        addr,
        &root_hdrs,
        "/companion/pair",
        Some(r#"{"device_name":"Hayden iPhone","base_url":"https://tunnel.example.com"}"#),
    )
    .await;
    assert_eq!(st, 201, "pair: {pair_body}");
    let iphone_tok = serde_json::from_str::<serde_json::Value>(&pair_body).unwrap()["token"]
        .as_str()
        .unwrap()
        .to_string();
    let iphone_auth = format!("Bearer {iphone_tok}");
    let iphone_hdrs = [("Authorization", iphone_auth.as_str())];

    // Desktop creates a personal preset and stages a fill approval.
    let (st, _) = send_json(
        reqwest::Method::POST,
        addr,
        &root_hdrs,
        "/autofill/presets",
        Some(
            r#"{"kind":"personal","alias":"work_contact","label":"Work Contact","full_name":"Taylor Reed","email":"taylor@acme.co","phone":"+14155550101"}"#,
        ),
    )
    .await;
    assert_eq!(st, 201);

    let (st, req_body) = send_json(
        reqwest::Method::POST,
        addr,
        &root_hdrs,
        "/autofill/approvals/request",
        Some(r#"{"preset_alias":"work_contact","origin":"https://forms.acme.co"}"#),
    )
    .await;
    assert_eq!(st, 201);
    let req_json: serde_json::Value = serde_json::from_str(&req_body).unwrap();
    let app_id = req_json["id"].as_str().unwrap();
    let nonce = req_json["nonce"].as_str().unwrap();

    // iPhone can read blind presets & pending approvals, and approve with Face ID!
    assert_eq!(get(addr, &iphone_hdrs, "/autofill/presets").await.0, 200);
    assert_eq!(get(addr, &iphone_hdrs, "/autofill/approvals").await.0, 200);

    let (st, approved_body) = send_json(
        reqwest::Method::POST,
        addr,
        &iphone_hdrs,
        &format!("/autofill/approvals/{app_id}/approve"),
        Some(
            &serde_json::json!({
                "nonce": nonce,
                "selected_fields": ["full_name", "email"],
                "approval_source": "ios_face_id"
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(st, 200, "ios approve: {approved_body}");
    assert!(approved_body.contains("ios_face_id"));
    assert!(!approved_body.contains("taylor@acme.co"));

    // iPhone is strictly blocked (403) from creating presets or forging approval requests.
    let (st, _) = send_json(
        reqwest::Method::POST,
        addr,
        &iphone_hdrs,
        "/autofill/presets",
        Some(r#"{"kind":"personal","alias":"rogue","label":"Rogue","email":"x@y.com"}"#),
    )
    .await;
    assert_eq!(st, 403);

    let (st, _) = send_json(
        reqwest::Method::POST,
        addr,
        &iphone_hdrs,
        "/autofill/approvals/request",
        Some(r#"{"preset_alias":"work_contact","origin":"https://evil.test"}"#),
    )
    .await;
    assert_eq!(st, 403);

    // Practice sandbox routes serve 200 OK on loopback without requiring an API token.
    for path in [
        "/practice/checkout",
        "/practice/card-frame",
        "/practice/personal-form",
        "/practice/kyc-upload",
    ] {
        let (st, body) = get(addr, &[], path).await;
        assert_eq!(st, 200, "loopback practice route {path}");
        assert!(body.contains("<!doctype html>"));
    }

    // Practice sandbox MUST reject non-loopback Host headers even if forged.
    let (st, _) = get(
        addr,
        &[("Host", "demo-tunnel.trycloudflare.com")],
        "/practice/checkout",
    )
    .await;
    assert_eq!(st, 403);

    handle.shutdown().await;
}

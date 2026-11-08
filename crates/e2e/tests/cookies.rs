//! End-to-end cookie jar tests against a real Chrome, over the HTTP API.
//!
//! These are `#[ignore]`d by default for the same reasons as `sessions.rs` /
//! `browser.rs`: Chrome is slow, needs a display, and the tests write to a
//! temp directory. Enable with:
//!
//! ```text
//! cargo test -p hollow-e2e --test cookies -- --ignored --test-threads=1
//! ```
//!
//! `--test-threads=1` is required: every test here launches a real browser
//! through a real `hollow-api` server, and concurrent instances fight over
//! ports and profile rows.
//!
//! # What this proves
//!
//! `#[ignore]`d unit tests in `hollow-api` cover staging without a browser.
//! `browser.rs` can set cookies over CDP. What nothing else covers
//! is the full product path: HTTP import → CDP jar → list / delete / clear
//! against a running profile — and the staged path: import while stopped →
//! `staged: true` → launch → the jar already has the cookie.

use hollow_api::appearance::Appearance;
use hollow_api::auth::token_path;
use hollow_api::launch::Launcher;
use hollow_api::{serve, AgentRunner, Service};
use hollow_store::{MasterKey, SecretBox};
use serde_json::Value;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// Process-wide runtime — same rationale as `sessions.rs` / `browser.rs`.
fn shared_rt() -> &'static tokio::runtime::Runtime {
    static RT: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("build runtime")
    })
}

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "hollow-e2e-cookies-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&p).expect("create temp data root");
        Self(p)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Fixture {
    addr: SocketAddr,
    auth: String,
    profile_id: String,
    handle: hollow_api::ServerHandle,
    _dir: TempDir,
}

impl Fixture {
    async fn boot() -> Self {
        let dir = TempDir::new();
        let secrets = Arc::new(SecretBox::new(&MasterKey::from_bytes([7u8; 32])));
        let conn = hollow_store::open_in_memory(&secrets).expect("store");
        let appearance = Arc::new(Appearance::load(dir.path()));
        let service = Arc::new(Service::new(conn, secrets, appearance));
        let launcher = Arc::new(Launcher::new(dir.path()));
        let agents = Arc::new(AgentRunner::new(
            launcher.clone(),
            service.clone(),
            dir.path(),
        ));
        let handle = serve(service.clone(), dir.path(), 0, launcher, agents)
            .await
            .expect("serve");
        let token = std::fs::read_to_string(token_path(dir.path()))
            .expect("read token")
            .trim()
            .to_string();

        let profile = service
            .create_profile("cookie-e2e".into())
            .await
            .expect("create profile");

        Self {
            addr: handle.local_addr(),
            auth: format!("Bearer {token}"),
            profile_id: profile.id.to_string(),
            handle,
            _dir: dir,
        }
    }

    async fn shutdown(self) {
        // Best-effort stop so Chrome does not linger if a test aborts mid-way.
        let _ = self
            .request(
                "POST",
                &format!("/profiles/{}/stop", self.profile_id),
                None,
                None,
            )
            .await;
        self.handle.shutdown().await;
    }

    async fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<&str>,
        content_type: Option<&str>,
    ) -> (u16, String) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut stream = tokio::net::TcpStream::connect(self.addr)
            .await
            .expect("connect");
        let payload = body.unwrap_or("");
        let mut req = format!(
            "{method} {path} HTTP/1.1\r\nHost: {}\r\nAuthorization: {}\r\nConnection: close\r\n",
            self.addr, self.auth
        );
        if body.is_some() {
            let ct = content_type.unwrap_or("application/json");
            req.push_str(&format!("Content-Type: {ct}\r\n"));
            req.push_str(&format!("Content-Length: {}\r\n", payload.len()));
        }
        req.push_str("\r\n");
        req.push_str(payload);
        stream.write_all(req.as_bytes()).await.expect("write");
        let mut buf = Vec::new();
        stream.read_to_end(&mut buf).await.expect("read");
        let text = String::from_utf8_lossy(&buf).to_string();
        let (head, body) = text.split_once("\r\n\r\n").unwrap_or((text.as_str(), ""));
        let status = head
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        (status, body.to_string())
    }

    async fn launch(&self) {
        let (status, body) = self
            .request(
                "POST",
                &format!("/profiles/{}/launch", self.profile_id),
                Some(r#"{"themed":false}"#),
                Some("application/json"),
            )
            .await;
        assert_eq!(
            status, 200,
            "launch must succeed against system Chrome; got {status}: {body}"
        );
        let v: Value = serde_json::from_str(&body).expect("launch json");
        assert!(
            v["debug_port"].as_u64().unwrap_or(0) > 0,
            "launch response missing debug_port: {body}"
        );
        // Give Chrome a beat to finish opening its first page target so the
        // cookie attach path does not race startup.
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

/// Netscape host-only line: bare domain + FALSE include-subdomains flag.
///
/// Persistent expiry (not session) so the jar entry is unambiguous across
/// CDP get/set/delete within the same browser process.
fn host_only_netscape() -> &'static str {
    "example.com\tFALSE\t/\tFALSE\t4102444800\thollow_e2e\tjar-probe\n"
}

#[test]
#[ignore = "launches a real Chrome"]
fn cookie_jar_import_list_delete_clear_via_http() {
    shared_rt().block_on(async {
        let f = Fixture::boot().await;
        f.launch().await;

        // Import one host-only cookie.
        let (status, body) = f
            .request(
                "POST",
                &format!("/profiles/{}/cookies/import", f.profile_id),
                Some(host_only_netscape()),
                Some("text/plain"),
            )
            .await;
        assert_eq!(status, 200, "import: {body}");
        let imported: Value = serde_json::from_str(&body).expect("import json");
        let accepted = imported["cookies"].as_array().expect("cookies array");
        assert_eq!(accepted.len(), 1, "expected one accepted cookie: {body}");
        assert_eq!(accepted[0]["name"], "hollow_e2e");
        assert_eq!(accepted[0]["domain"], "example.com");
        assert_eq!(
            accepted[0]["hostOnly"], true,
            "import must preserve host-only: {body}"
        );
        assert!(
            imported["skipped"]
                .as_array()
                .map(|a| a.is_empty())
                .unwrap_or(false),
            "unexpected skips: {body}"
        );

        // List contains it.
        let (status, body) = f
            .request(
                "GET",
                &format!("/profiles/{}/cookies", f.profile_id),
                None,
                None,
            )
            .await;
        assert_eq!(status, 200, "list after import: {body}");
        let listed: Value = serde_json::from_str(&body).expect("list json");
        let jar = listed.as_array().expect("list is an array");
        assert!(
            jar.iter().any(|c| {
                c["name"] == "hollow_e2e"
                    && c["domain"] == "example.com"
                    && c["value"] == "jar-probe"
                    && c["hostOnly"] == true
            }),
            "imported host-only cookie missing from list: {body}"
        );

        // Delete it.
        let (status, body) = f
            .request(
                "POST",
                &format!("/profiles/{}/cookies/delete", f.profile_id),
                Some(r#"{"name":"hollow_e2e","domain":"example.com"}"#),
                Some("application/json"),
            )
            .await;
        assert_eq!(status, 204, "delete: {body}");

        let (status, body) = f
            .request(
                "GET",
                &format!("/profiles/{}/cookies", f.profile_id),
                None,
                None,
            )
            .await;
        assert_eq!(status, 200, "list after delete: {body}");
        let listed: Value = serde_json::from_str(&body).expect("list json");
        let jar = listed.as_array().expect("list is an array");
        assert!(
            !jar.iter().any(|c| c["name"] == "hollow_e2e"),
            "cookie still present after delete: {body}"
        );

        // Clear is idempotent on an already-empty (of our cookie) jar.
        let (status, body) = f
            .request(
                "DELETE",
                &format!("/profiles/{}/cookies", f.profile_id),
                None,
                None,
            )
            .await;
        assert_eq!(status, 204, "clear: {body}");
        let (status, body) = f
            .request(
                "DELETE",
                &format!("/profiles/{}/cookies", f.profile_id),
                None,
                None,
            )
            .await;
        assert_eq!(status, 204, "clear again (idempotent): {body}");

        let (status, body) = f
            .request(
                "GET",
                &format!("/profiles/{}/cookies", f.profile_id),
                None,
                None,
            )
            .await;
        assert_eq!(status, 200, "list after clear: {body}");
        let listed: Value = serde_json::from_str(&body).expect("list json");
        assert!(
            listed.as_array().map(|a| a.is_empty()).unwrap_or(false),
            "jar should be empty after clear: {body}"
        );

        f.shutdown().await;
    });
}

/// Import while the profile is stopped, then launch: the staged cookie is in
/// the jar without a second import, and the launch answer is ordinary.
#[test]
#[ignore = "launches a real Chrome"]
fn staged_import_applies_on_next_launch_via_http() {
    shared_rt().block_on(async {
        let f = Fixture::boot().await;

        // The profile is stopped: the import parks instead of refusing.
        let (status, body) = f
            .request(
                "POST",
                &format!("/profiles/{}/cookies/import", f.profile_id),
                Some(host_only_netscape()),
                Some("text/plain"),
            )
            .await;
        assert_eq!(status, 200, "staged import: {body}");
        let imported: Value = serde_json::from_str(&body).expect("import json");
        assert_eq!(imported["staged"], true, "import must stage: {body}");
        assert_eq!(imported["cookies"].as_array().unwrap().len(), 0, "{body}");

        // Launch drains the staging table; the jar already has the cookie.
        f.launch().await;
        let (status, body) = f
            .request(
                "GET",
                &format!("/profiles/{}/cookies", f.profile_id),
                None,
                None,
            )
            .await;
        assert_eq!(status, 200, "list after staged launch: {body}");
        let listed: Value = serde_json::from_str(&body).expect("list json");
        assert!(
            listed
                .as_array()
                .expect("list is an array")
                .iter()
                .any(|c| {
                    c["name"] == "hollow_e2e"
                        && c["domain"] == "example.com"
                        && c["value"] == "jar-probe"
                }),
            "staged cookie missing from the jar after launch: {body}"
        );

        f.shutdown().await;
    });
}

//! End-to-end test: real Chrome, real proxy chain, real sockets.
//!
//! The unit tests in `hollow-proxy` prove the wire protocol against fake
//! upstreams. They cannot prove the thing that actually matters: that Chrome
//! routes through the local endpoint at all, and that it hands the hostname to
//! the proxy instead of resolving it itself. A wrong `--proxy-server` flag, or a
//! missing `--host-resolver-rules`, passes every proxy unit test and still leaks
//! every hostname the profile visits to the local network.
//!
//! So this test drives a real browser over the real chain:
//!
//! ```text
//! Chrome --(socks5, name unresolved)--> local endpoint --> recording upstream
//!   --> http origin
//! ```
//!
//! The destination is `fixture.test`, which resolves nowhere. The only way the
//! page can load is if Chrome passed the name through to the proxy and the proxy
//! mapped it. That makes a DNS leak fail the test rather than merely go unnoticed.
//!
//! Run with:
//!
//! ```text
//! cargo test -p hollow-e2e --test proxy -- --ignored --test-threads=1
//! ```

use hollow_cdp::{attach_first_page, CdpClient};
use hollow_core::ProxyConfig;
use hollow_e2e::{free_port, STARTUP_GRACE};
use hollow_profile::{Engine, LaunchOptions};
use hollow_proxy::local;
use hollow_proxy::socks5::{self, TargetAddr};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

/// A hostname that resolves nowhere.
const FIXTURE_HOST: &str = "fixture.test";

/// A page that can only arrive over HTTP through a socket, so a `file://` load
/// cannot accidentally satisfy the test.
const PAGE: &str = r##"<!doctype html>
<html><head><meta charset="utf-8"><title>Proxied</title></head>
<body><h1 data-testid="proxied">Reached through the proxy</h1></body></html>
"##;

/// The process-wide runtime, shared for the reason given in `browser.rs`: a
/// second runtime would kill the first one's reader task.
fn shared_rt() -> &'static tokio::runtime::Runtime {
    static RT: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("build runtime")
    })
}

/// A minimal HTTP/1.1 origin server.
///
/// Hand-rolled rather than pulled from a crate: it answers one request shape and
/// that is all the test needs.
fn start_origin() -> u16 {
    let l = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
    let port = l.local_addr().unwrap().port();
    thread::spawn(move || {
        for c in l.incoming() {
            let Ok(mut c) = c else { continue };
            thread::spawn(move || {
                let mut buf = [0u8; 4096];
                let _ = c.read(&mut buf);
                let _ = c.write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\
                         Content-Length: {}\r\nConnection: close\r\n\r\n{PAGE}",
                        PAGE.len()
                    )
                    .as_bytes(),
                );
                let _ = c.flush();
                let _ = c.shutdown(std::net::Shutdown::Both);
            });
        }
    });
    port
}

/// A SOCKS5 upstream that records what it was asked for, then maps
/// [`FIXTURE_HOST`] onto a real local origin.
struct RecordingUpstream {
    port: u16,
    /// Every `(target, port)` the local listener asked to reach.
    seen: Arc<Mutex<Vec<(TargetAddr, u16)>>>,
    shutdown: Arc<AtomicBool>,
}

impl RecordingUpstream {
    fn start() -> Self {
        let l = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
        let port = l.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let shutdown = Arc::new(AtomicBool::new(false));

        let thread_seen = seen.clone();
        let thread_shutdown = shutdown.clone();
        thread::spawn(move || {
            while !thread_shutdown.load(Ordering::SeqCst) {
                let Ok((c, _)) = l.accept() else { continue };
                let seen = thread_seen.clone();
                thread::spawn(move || {
                    let _ = serve_one(c, seen);
                });
            }
        });

        Self {
            port,
            seen,
            shutdown,
        }
    }

    fn config(&self) -> ProxyConfig {
        let mut c = ProxyConfig::new(
            "recording",
            hollow_core::ProxyKind::Socks5,
            "127.0.0.1",
            self.port,
        );
        // Remote DNS on: the whole point is that the name reaches us intact.
        c.socks_remote_dns = true;
        c
    }

    fn requested(&self) -> Vec<(TargetAddr, u16)> {
        self.seen.lock().unwrap().clone()
    }
}

impl Drop for RecordingUpstream {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
    }
}

fn serve_one(
    mut c: TcpStream,
    seen: Arc<Mutex<Vec<(TargetAddr, u16)>>>,
) -> Result<(), Box<dyn std::error::Error>> {
    let _ = socks5::read_greeting(&mut c)?;
    socks5::write_method(&mut c, socks5::METHOD_NONE)?;
    let (target, port) = socks5::read_connect(&mut c)?;
    seen.lock().unwrap().push((target.clone(), port));

    // Only the fixture name is mappable. Anything else is refused rather than
    // sent somewhere unexpected.
    let ip: IpAddr = match &target {
        TargetAddr::Domain(d) if d == FIXTURE_HOST => IpAddr::V4(Ipv4Addr::LOCALHOST),
        _ => {
            let _ = socks5::write_reply(
                &mut c,
                socks5::rep::HOST_UNREACHABLE,
                SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)),
            );
            return Ok(());
        }
    };

    let mut up = TcpStream::connect(SocketAddr::new(ip, port))?;
    socks5::write_reply(&mut c, socks5::REP_SUCCEEDED, SocketAddr::new(ip, port))?;

    // Relay both ways until either side closes. Each direction needs its own
    // handle to each socket: one thread moves origin -> browser, this one moves
    // browser -> origin.
    let mut up_read = up.try_clone()?;
    let mut c_write = c.try_clone()?;
    let t = thread::spawn(move || {
        let mut buf = [0u8; 8192];
        loop {
            match up_read.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if c_write.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
            }
        }
    });

    let mut buf = [0u8; 8192];
    loop {
        match c.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if up.write_all(&buf[..n]).is_err() {
                    break;
                }
            }
        }
    }
    let _ = t.join();
    Ok(())
}

/// A launched browser plus the pieces that must outlive the test.
struct ProxyHarness {
    client: CdpClient,
    _endpoint: local::LocalEndpoint,
    _upstream: RecordingUpstream,
    dir: PathBuf,
    _chrome: std::process::Child,
}

impl ProxyHarness {
    /// Launches Chrome pointed at a fresh local endpoint.
    fn launch(initial_url: &str) -> Self {
        let upstream = RecordingUpstream::start();
        let endpoint = local::start(&upstream.config()).expect("start local endpoint");
        let proxy_arg = endpoint.proxy_server_arg();

        let engine = Engine::discover_system().expect("a system Chrome is required");

        let dir = std::env::temp_dir().join(format!("hollow-proxy-e2e-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let debug_port = free_port();

        let args = engine.launch_args(
            &LaunchOptions::new(&dir, debug_port)
                .initial_url(initial_url)
                .window(1024, 768)
                .proxy_server(&proxy_arg),
        );

        // Assert on the flags before spawning: a missing one would make the
        // rest of the test pass or fail for the wrong reason.
        assert!(
            args.iter()
                .any(|a| a == &format!("--proxy-server={proxy_arg}")),
            "proxy flag missing from {args:?}"
        );
        assert!(
            args.iter().any(|a| a.starts_with("--host-resolver-rules=")),
            "resolver rules missing from {args:?}"
        );

        let chrome = std::process::Command::new(&engine.binary)
            .args(&args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn chrome");

        let client = shared_rt().block_on(async {
            let page = attach_first_page(debug_port, STARTUP_GRACE)
                .await
                .expect("attach to a page target");
            let c = CdpClient::connect(&page.ws_url).await.expect("connect");
            c.setup().await.expect("setup");
            c
        });

        Self {
            client,
            _endpoint: endpoint,
            _upstream: upstream,
            dir,
            _chrome: chrome,
        }
    }

    /// Every destination the proxy was asked to reach.
    fn proxied_requests(&self) -> Vec<(TargetAddr, u16)> {
        self._upstream.requested()
    }
}

impl Drop for ProxyHarness {
    fn drop(&mut self) {
        let _ = self._chrome.kill();
        let _ = self._chrome.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
#[ignore = "launches a real Chrome; run with --ignored --test-threads=1"]
fn traffic_reaches_the_page_through_the_local_proxy() {
    let origin_port = start_origin();
    let url = format!("http://{FIXTURE_HOST}:{origin_port}/");
    let h = ProxyHarness::launch("about:blank");
    let r = shared_rt();

    r.block_on(async {
        h.client
            .navigate(&url, Duration::from_secs(20))
            .await
            .expect("navigate through the proxy");

        // The title comes from the page that travelled through the proxy, so it
        // can only be right if the response really did come back over the chain.
        let title = h
            .client
            .current_title()
            .await
            .expect("the proxied page should have rendered");
        assert_eq!(title, "Proxied", "the proxy returned the wrong page");

        let url = h.client.current_url().await.expect("current url");
        assert!(
            url.contains(FIXTURE_HOST),
            "expected to still be on the proxied host, got {url}"
        );
    });

    let requests = h.proxied_requests();
    assert!(
        !requests.is_empty(),
        "the page rendered but never went through the proxy, so this test proved nothing"
    );
    assert!(
        requests.iter().any(|(t, p)| {
            matches!(t, TargetAddr::Domain(d) if d == FIXTURE_HOST) && *p == origin_port
        }),
        "the proxy saw {requests:?}; expected a CONNECT to {FIXTURE_HOST}:{origin_port}"
    );
}

/// The name must arrive unresolved. If Chrome resolved it locally, the request
/// would have come through as an address, and the local network's resolver would
/// have seen the hostname - a DNS leak that still renders the page.
#[test]
#[ignore = "launches a real Chrome; run with --ignored --test-threads=1"]
fn the_hostname_reaches_the_proxy_unresolved() {
    let origin_port = start_origin();
    let url = format!("http://{FIXTURE_HOST}:{origin_port}/");
    let h = ProxyHarness::launch("about:blank");
    let r = shared_rt();

    r.block_on(async {
        h.client
            .navigate(&url, Duration::from_secs(20))
            .await
            .expect("navigate");
    });

    let requests = h.proxied_requests();
    assert!(
        requests
            .iter()
            .any(|(t, _)| matches!(t, TargetAddr::Domain(d) if d == FIXTURE_HOST)),
        "expected an unresolved name at the proxy, got {requests:?}. A resolved \
         address here means Chrome is doing its own DNS and the hostname is \
         leaking to the local network."
    );
}

/// The core safety property, against a real browser: a destination the proxy
/// refuses must fail to load. If it loaded, Chrome bypassed the proxy and the
/// profile is on the host's real address.
#[test]
#[ignore = "launches a real Chrome; run with --ignored --test-threads=1"]
fn a_refused_destination_fails_rather_than_going_direct() {
    // The upstream maps only `fixture.test`, and only to a real origin. Pointing
    // at a port nothing serves means the proxy cannot satisfy it.
    let h = ProxyHarness::launch("about:blank");
    let r = shared_rt();

    r.block_on(async {
        let err = h
            .client
            .navigate(
                &format!("http://{FIXTURE_HOST}:1/"),
                Duration::from_secs(20),
            )
            .await
            .expect_err("a proxied destination that cannot be reached must not render");
        assert!(
            err.to_string().contains("Page.navigate"),
            "expected a navigation failure, got {err}"
        );
    });

    // It got as far as asking the proxy, which is the point: the attempt was made
    // through the proxy and refused there, not resolved locally.
    let requests = h.proxied_requests();
    assert!(
        !requests.is_empty(),
        "the request never reached the proxy, so the failure came from somewhere \
         other than the proxy - likely a direct connection"
    );
}

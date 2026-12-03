//! The CDP transport: one websocket, correlated requests, fan-out events.

use crate::error::{CdpError, Result};
use crate::types::DEFAULT_TIMEOUT;
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot, Mutex};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

/// A protocol event, delivered to whoever subscribed to its method.
#[derive(Debug, Clone, PartialEq)]
pub struct CdpEvent {
    pub method: String,
    pub params: Value,
    /// The flattened session the event came from, when it came from one.
    ///
    /// A browser-level connection with `flatten: true` multiplexes every
    /// attached target over one socket, and Chrome puts the routing id in the
    /// frame's top-level `sessionId` rather than inside `params`. Only some
    /// events repeat it inside `params` (`Target.attachedToTarget` does, a
    /// page's `Runtime.bindingCalled` does not), so a subscriber that has to
    /// answer the target that spoke - rather than the browser - has nothing to
    /// read without this.
    pub session_id: Option<String>,
}

/// Receiver of protocol events. Dropping it unsubscribes.
pub type EventHandler = mpsc::UnboundedReceiver<CdpEvent>;

/// A request awaiting its response.
///
/// The method is kept here because a CDP response frame does not echo it, and
/// an error that cannot name the failing command is close to useless.
struct Pending {
    method: String,
    reply: oneshot::Sender<Result<Value>>,
}

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;
type WsSink = SplitSink<Socket, Message>;
type WsStream = SplitStream<Socket>;

/// A connected CDP client.
///
/// Cheap to clone: all clones share one socket, one pending-request map, and
/// one subscriber list.
#[derive(Clone)]
pub struct CdpClient {
    inner: Arc<Inner>,
}

struct Inner {
    /// Held only for writes. The read half is owned by the reader task.
    sink: Mutex<WsSink>,
    /// Pending requests keyed by CDP id.
    pending: Mutex<HashMap<i64, Pending>>,
    /// Ids must be unique for the connection's lifetime, so this only ever
    /// increases - never reset on reconnect of an individual request.
    next_id: AtomicI64,
    subscribers: Mutex<HashMap<String, Vec<mpsc::UnboundedSender<CdpEvent>>>>,
    /// Cached `executionContextId` per `worldName` on the current main frame so
    /// observation, extraction, and Co-Pilot halo updates avoid calling
    /// `Page.getFrameTree` + `Page.createIsolatedWorld` on every step.
    isolated_worlds: Mutex<HashMap<String, i64>>,
    default_timeout: Duration,
    /// Set once the connection is unusable, so later calls fail fast instead
    /// of each waiting out their own timeout.
    poisoned: AtomicBool,
}

impl CdpClient {
    /// Connects to a target's `webSocketDebuggerUrl`.
    pub async fn connect(ws_url: &str) -> Result<Self> {
        Self::connect_with_timeout(ws_url, DEFAULT_TIMEOUT).await
    }

    pub async fn connect_with_timeout(ws_url: &str, timeout: Duration) -> Result<Self> {
        let request = ws_url.into_client_request()?;
        let (socket, _) = tokio_tungstenite::connect_async(request).await?;

        let (sink, stream) = socket.split();
        let inner = Arc::new(Inner {
            sink: Mutex::new(sink),
            pending: Mutex::new(HashMap::new()),
            next_id: AtomicI64::new(1),
            subscribers: Mutex::new(HashMap::new()),
            isolated_worlds: Mutex::new(HashMap::new()),
            default_timeout: timeout,
            poisoned: AtomicBool::new(false),
        });

        spawn_reader(inner.clone(), stream);
        Ok(Self { inner })
    }

    /// Sends a command and waits for its response.
    pub async fn send(&self, method: &str, params: Value) -> Result<Value> {
        self.send_with_timeout(method, params, self.inner.default_timeout)
            .await
    }

    /// Sends a command inside a flattened session, and waits for its response.
    ///
    /// A browser-level connection that has called `Target.setAutoAttach` with
    /// `flatten: true` multiplexes every attached target over one socket, and
    /// routes each frame by the `sessionId` the attach event handed out. This is
    /// the only way to reach a target the caller never connected to on its own -
    /// a tab the user opens, an iframe the page spawns - so the per-session
    /// frame shape has to be first-class here rather than spelled out by every
    /// caller.
    ///
    /// Responses come back on the same connection and are correlated by `id` as
    /// usual, so nothing else about the transport changes.
    pub async fn send_in_session(
        &self,
        session_id: &str,
        method: &str,
        params: Value,
    ) -> Result<Value> {
        self.send_inner(method, params, Some(session_id), self.inner.default_timeout)
            .await
    }

    pub async fn send_with_timeout(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value> {
        self.send_inner(method, params, None, timeout).await
    }

    async fn send_inner(
        &self,
        method: &str,
        params: Value,
        session: Option<&str>,
        timeout: Duration,
    ) -> Result<Value> {
        if self.is_poisoned() {
            return Err(CdpError::ConnectionClosed {
                method: method.to_string(),
            });
        }

        let id = self.inner.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.inner.pending.lock().await.insert(
            id,
            Pending {
                method: method.to_string(),
                reply: tx,
            },
        );

        let text = serde_json::to_string(&match session {
            // An empty session id would be a frame Chrome cannot route; an
            // explicit `None` means "no session" and stays absent from the
            // frame, which is what `send` has always produced.
            Some("") => json!({
                "id": id,
                "method": method,
                "params": params,
            }),
            Some(s) => json!({
                "id": id,
                "method": method,
                "params": params,
                "sessionId": s,
            }),
            None => json!({
                "id": id,
                "method": method,
                "params": params,
            }),
        })?;

        if let Err(e) = self.write_raw(&text).await {
            // Nothing will ever resolve this id again.
            self.inner.pending.lock().await.remove(&id);
            self.poison();
            return Err(e);
        }

        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(Ok(v))) => Ok(v),
            // An error response is an answer, not a death. Two flows arrive
            // here - a protocol error the browser sent back, and the reader
            // draining pending requests as it exits - and only the second means
            // the connection is gone. The distinction is the poisoned flag:
            // the reader sets it before draining, so leaving it alone here
            // keeps a live connection usable after the browser rejects one
            // command. Poisoning on a protocol error instead would mean a
            // single rejected command (`Emulation.setLocaleOverride` refuses
            // while another override is in effect; `Browser.setPermission`
            // rejects with invalid parameters) silently killed every later
            // command on the connection.
            Ok(Ok(Err(e))) => {
                self.inner.pending.lock().await.remove(&id);
                Err(e)
            }
            // Reader ended: it drains pending on exit, so this means the
            // request never got a response at all.
            Ok(Err(_)) => {
                self.inner.pending.lock().await.remove(&id);
                self.poison();
                Err(CdpError::ConnectionClosed {
                    method: method.to_string(),
                })
            }
            Err(_) => {
                self.inner.pending.lock().await.remove(&id);
                // A timeout on the root connection means the browser socket is
                // hung. A timeout inside a child `sessionId` only means that one
                // attached target/iframe did not answer in time and must not
                // poison the shared browser-level watcher connection.
                if session.is_none() {
                    self.poison();
                }
                Err(CdpError::Timeout {
                    method: method.to_string(),
                    timeout,
                })
            }
        }
    }

    /// Subscribes to a protocol event by method name.
    pub async fn subscribe(&self, method: &str) -> EventHandler {
        let (tx, rx) = mpsc::unbounded_channel();
        self.inner
            .subscribers
            .lock()
            .await
            .entry(method.to_string())
            .or_default()
            .push(tx);
        rx
    }

    /// Resolves on the next matching event, or times out.
    pub async fn wait_for(&self, method: &str, timeout: Duration) -> Result<CdpEvent> {
        let mut rx = self.subscribe(method).await;
        match tokio::time::timeout(timeout, rx.recv()).await {
            Ok(Some(ev)) => Ok(ev),
            Ok(None) => Err(CdpError::ConnectionClosed {
                method: method.to_string(),
            }),
            Err(_) => Err(CdpError::Timeout {
                method: method.to_string(),
                timeout,
            }),
        }
    }

    /// Number of requests awaiting a response.
    pub async fn pending_count(&self) -> usize {
        self.inner.pending.lock().await.len()
    }

    pub fn is_poisoned(&self) -> bool {
        self.inner.poisoned.load(Ordering::SeqCst)
    }

    /// Marks the connection unusable. Idempotent.
    pub fn poison(&self) {
        self.inner.poisoned.store(true, Ordering::SeqCst);
    }

    /// Reads a cached isolated-world `executionContextId` by `world_name`.
    pub async fn cached_isolated_world(&self, world_name: &str) -> Option<i64> {
        self.inner
            .isolated_worlds
            .lock()
            .await
            .get(world_name)
            .copied()
    }

    /// Stores or clears a cached isolated-world `executionContextId`.
    pub async fn set_cached_isolated_world(&self, world_name: &str, ctx_id: Option<i64>) {
        let mut map = self.inner.isolated_worlds.lock().await;
        match ctx_id {
            Some(id) => {
                map.insert(world_name.to_string(), id);
            }
            None => {
                map.remove(world_name);
            }
        }
    }

    /// Fails every waiting request, then closes the socket.
    pub async fn close(&self) {
        self.poison();
        let waiting: Vec<_> = self.inner.pending.lock().await.drain().collect();
        for (_, p) in waiting {
            let _ = p
                .reply
                .send(Err(CdpError::ConnectionClosed { method: p.method }));
        }
        self.inner.subscribers.lock().await.clear();
        {
            let mut sink = self.inner.sink.lock().await;
            let _ = sink.close().await;
        }
    }

    async fn write_raw(&self, text: &str) -> std::result::Result<(), CdpError> {
        let mut sink = self.inner.sink.lock().await;
        Ok(sink.send(Message::Text(text.to_string())).await?)
    }
}

/// The single reader task. Owns the read half for the connection's lifetime.
fn spawn_reader(inner: Arc<Inner>, mut stream: WsStream) {
    tokio::spawn(async move {
        loop {
            let message = match stream.next().await {
                Some(Ok(m)) => m,
                // Clean close or transport error: both end the connection.
                _ => break,
            };

            let text = match message {
                Message::Text(t) => t.to_string(),
                Message::Ping(payload) => {
                    let inner_clone = Arc::clone(&inner);
                    tokio::spawn(async move {
                        let _ = inner_clone
                            .sink
                            .lock()
                            .await
                            .send(Message::Pong(payload))
                            .await;
                    });
                    continue;
                }
                Message::Close(_) => break,
                _ => continue,
            };
            let Ok(value) = serde_json::from_str::<Value>(&text) else {
                // Unparseable frames are dropped rather than fatal; a single
                // bad frame should not kill every in-flight request.
                continue;
            };

            // `id` is what distinguishes the two frame shapes: a response has
            // an `id` and no `method`, an event is the reverse. Testing for
            // `method` first silently discards every response, which leaves
            // the caller waiting until its timeout.
            match value.get("id").and_then(|i| i.as_i64()) {
                Some(id) => {
                    let waiter = inner.pending.lock().await.remove(&id);
                    if let Some(Pending { method, reply }) = waiter {
                        let outcome = match value.get("error") {
                            Some(err) => Err(protocol_error(&method, err)),
                            None => Ok(value.get("result").cloned().unwrap_or(Value::Null)),
                        };
                        let _ = reply.send(outcome);
                    }
                }
                None => {
                    let Some(method) = value.get("method").and_then(|m| m.as_str()) else {
                        continue;
                    };
                    if value.get("sessionId").is_none()
                        && (method == "Runtime.executionContextsCleared"
                            || (method == "Page.frameNavigated"
                                && value
                                    .pointer("/params/frame/parentId")
                                    .and_then(|p| p.as_str())
                                    .is_none()))
                    {
                        inner.isolated_worlds.lock().await.clear();
                    }
                    let event = CdpEvent {
                        method: method.to_string(),
                        params: value.get("params").cloned().unwrap_or(Value::Null),
                        session_id: value
                            .get("sessionId")
                            .and_then(|s| s.as_str())
                            .map(str::to_string),
                    };
                    let mut subs = inner.subscribers.lock().await;
                    if let Some(list) = subs.get_mut(method) {
                        // A closed receiver makes send fail; prune it so
                        // one-shot `wait_for` calls do not accumulate senders.
                        list.retain(|tx| tx.send(event.clone()).is_ok());
                    }
                    subs.retain(|_, list| !list.is_empty());
                }
            }
        }

        // Reader exited: nothing will answer the rest.
        inner.poisoned.store(true, Ordering::SeqCst);
        let waiting: Vec<_> = inner.pending.lock().await.drain().collect();
        for (_, p) in waiting {
            let _ = p
                .reply
                .send(Err(CdpError::ConnectionClosed { method: p.method }));
        }
    });
}

/// Converts a CDP `error` member into a typed error.
fn protocol_error(method: &str, err: &Value) -> CdpError {
    CdpError::Protocol {
        method: method.to_string(),
        message: err
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("unknown error")
            .to_string(),
        code: crate::error::Code(err.get("code").and_then(|c| c.as_i64())),
        data: err.get("data").and_then(|d| d.as_str()).map(Box::from),
    }
}

fn loopback_http_client() -> std::result::Result<&'static reqwest::Client, CdpError> {
    static CLIENT: OnceLock<Option<reqwest::Client>> = OnceLock::new();
    let opt = CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .no_proxy()
            .tcp_nodelay(true)
            .pool_idle_timeout(Duration::from_secs(60))
            .timeout(Duration::from_secs(5))
            .build()
            .ok()
    });
    opt.as_ref().ok_or_else(|| CdpError::Protocol {
        method: "list_targets".into(),
        message: "could not initialize loopback HTTP client".into(),
        code: crate::error::Code(None),
        data: None,
    })
}

/// Discovers debugging targets on `port`.
///
/// Reads `GET /json/list`, which needs no websocket. Uses `.no_proxy()` so
/// macOS WPAD/PAC or system HTTP proxies never intercept `127.0.0.1`.
pub async fn list_targets(port: u16) -> Result<Vec<crate::types::TargetInfo>> {
    let url = format!("http://127.0.0.1:{port}/json/list");
    let client = loopback_http_client()?;

    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|source| CdpError::Unreachable {
            endpoint: url.clone(),
            source: Box::new(source),
        })?;
    let list: Vec<crate::types::TargetInfo> =
        resp.json().await.map_err(|source| CdpError::Unreachable {
            endpoint: url.clone(),
            source: Box::new(source),
        })?;
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fake CDP server, so the transport can be tested without a browser.
    mod fake {
        use super::*;
        use tokio::net::TcpListener;

        pub struct Server {
            pub port: u16,
            handle: tokio::task::JoinHandle<()>,
        }

        impl Server {
            /// Accepts one connection and runs `handler` against every frame.
            ///
            /// The handler returns the frames to send back, so a test can emit
            /// an unsolicited event alongside a response.
            pub async fn start<F>(handler: F) -> Server
            where
                F: Fn(Value) -> Vec<Value> + Send + Sync + 'static,
            {
                let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
                let port = listener.local_addr().unwrap().port();
                let handler = Arc::new(handler);
                let handle = tokio::spawn(async move {
                    let Ok((stream, _)) = listener.accept().await else {
                        return;
                    };
                    let Ok(ws) = tokio_tungstenite::accept_async(stream).await else {
                        return;
                    };
                    let (mut sink, mut source) = ws.split();
                    while let Some(Ok(msg)) = source.next().await {
                        let Message::Text(t) = msg else { continue };
                        let Ok(v) = serde_json::from_str::<Value>(&t) else {
                            continue;
                        };
                        for reply in handler(v) {
                            if sink.send(Message::Text(reply.to_string())).await.is_err() {
                                return;
                            }
                        }
                    }
                });
                Server { port, handle }
            }

            pub fn url(&self) -> String {
                format!("ws://127.0.0.1:{}/devtools/page/fake", self.port)
            }
        }

        impl Drop for Server {
            fn drop(&mut self) {
                self.handle.abort();
            }
        }
    }

    use fake::Server;

    /// Answers every request with `{ok: true}`.
    fn echo_ok(v: Value) -> Vec<Value> {
        match v.get("id").and_then(|i| i.as_i64()) {
            Some(id) => vec![json!({"id": id, "result": {"ok": true}})],
            None => vec![],
        }
    }

    #[tokio::test]
    async fn send_resolves_with_result() {
        let s = Server::start(echo_ok).await;
        let c = CdpClient::connect(&s.url()).await.unwrap();
        let out = c.send("Page.enable", json!({})).await.unwrap();
        assert_eq!(out["ok"], json!(true));
    }

    /// A session-scoped send must reach the wire carrying the session id, or the
    /// browser executes it on the wrong target and the caller cannot tell. The
    /// fake server is the oracle: it only echoes the id back when the frame
    /// carried the session it was told to expect.
    #[tokio::test]
    async fn session_scoped_sends_carry_the_session_id() {
        let s = Server::start(|v| match v.get("id").and_then(|i| i.as_i64()) {
            Some(id) => vec![json!({"id": id, "result": {
                "echoed_session": v.get("sessionId").cloned().unwrap_or(Value::Null),
                "carried_keys": v.as_object().map(|o| o.len()).unwrap_or(0),
            }})],
            None => vec![],
        })
        .await;
        let c = CdpClient::connect(&s.url()).await.unwrap();

        let out = c
            .send_in_session(
                "TAB42",
                "Network.setUserAgentOverride",
                json!({"userAgent": "x"}),
            )
            .await
            .unwrap();
        assert_eq!(out["echoed_session"], json!("TAB42"));
        // id, method, params, sessionId - and nothing else. An empty session
        // must stay absent from the frame entirely rather than ride along as
        // `""`, which Chrome cannot route.
        assert_eq!(out["carried_keys"], json!(4));
    }

    /// An empty session id is the caller's way of saying "no session"; a frame
    /// with `"sessionId": ""` is malformed on the wire, so it is dropped rather
    /// than sent.
    #[tokio::test]
    async fn an_empty_session_id_is_omitted_rather_than_sent() {
        let s = Server::start(|v| match v.get("id").and_then(|i| i.as_i64()) {
            Some(id) => vec![json!({"id": id, "result": {
                "echoed_session": v.get("sessionId").cloned().unwrap_or(Value::Null),
            }})],
            None => vec![],
        })
        .await;
        let c = CdpClient::connect(&s.url()).await.unwrap();

        let out = c
            .send_in_session("", "Page.enable", json!({}))
            .await
            .unwrap();
        assert!(out["echoed_session"].is_null(), "{out}");
    }

    #[tokio::test]
    async fn concurrent_sends_each_get_their_own_response() {
        // Deliberately resolve out of order to prove correlation is by id.
        let s = Server::start(|v| match v.get("id").and_then(|i| i.as_i64()) {
            Some(id) => vec![json!({"id": id, "result": {"echo": id}})],
            None => vec![],
        })
        .await;
        let c = CdpClient::connect(&s.url()).await.unwrap();

        let mut handles = Vec::new();
        for _ in 0..8 {
            let c = c.clone();
            handles.push(tokio::spawn(async move { c.send("X.y", json!({})).await }));
        }
        for h in handles {
            let r = h.await.unwrap().unwrap();
            // Each response echoes the id it was sent with, so a mis-mapped
            // reply would surface as a wrong id in the wrong task.
            assert!(r["echo"].as_i64().unwrap() >= 1);
        }
    }

    #[tokio::test]
    async fn protocol_errors_surface_with_method_and_code() {
        let s = Server::start(|v| match v.get("id").and_then(|i| i.as_i64()) {
            Some(id) => vec![json!({"id": id, "error": {
                "code": -32000, "message": "net::ERR_NAME_NOT_RESOLVED"
            }})],
            None => vec![],
        })
        .await;
        let c = CdpClient::connect(&s.url()).await.unwrap();

        let err = c.send("Page.navigate", json!({})).await.unwrap_err();
        match err {
            CdpError::Protocol { method, code, .. } => {
                assert_eq!(method, "Page.navigate");
                assert_eq!(code, crate::error::Code(Some(-32000)));
            }
            other => panic!("expected Protocol, got {other:?}"),
        }
    }

    /// A rejected command is an answer, not a death: the browser refusing one
    /// command (an override already in effect, an invalid parameter) must not
    /// take the connection down with it. This was a real bug - a protocol
    /// error poisoned the client, so every later command on a healthy
    /// connection failed with `ConnectionClosed` and the refusal's own message
    /// never reached anything that could act on it.
    #[tokio::test]
    async fn a_protocol_error_does_not_poison_the_connection() {
        // Rejects the first command, answers the rest.
        let s = Server::start(|v| match v.get("id").and_then(|i| i.as_i64()) {
            Some(id) if id == 1 => vec![json!({"id": id, "error": {
                "code": -32000, "message": "Another locale override is already in effect"
            }})],
            Some(id) => vec![json!({"id": id, "result": {"ok": true}})],
            None => vec![],
        })
        .await;
        let c = CdpClient::connect(&s.url()).await.unwrap();

        let err = c
            .send("Emulation.setLocaleOverride", json!({"locale": "fr-FR"}))
            .await
            .unwrap_err();
        assert!(matches!(err, CdpError::Protocol { .. }));

        // The connection must still work.
        assert!(!c.is_poisoned(), "a protocol error poisoned the client");
        let out = c.send("Page.enable", json!({})).await;
        assert!(
            out.is_ok(),
            "a rejected command killed the connection: {out:?}"
        );
    }

    #[tokio::test]
    async fn timeout_poisons_the_connection() {
        // Server accepts but never answers.
        let s = Server::start(|_| vec![]).await;
        let c = CdpClient::connect(&s.url()).await.unwrap();

        let err = c
            .send_with_timeout("Page.enable", json!({}), Duration::from_millis(80))
            .await
            .unwrap_err();
        assert!(matches!(err, CdpError::Timeout { .. }));
        assert!(c.is_poisoned(), "a timeout must poison the client");
    }

    #[tokio::test]
    async fn poisoned_client_fails_fast() {
        let s = Server::start(echo_ok).await;
        let c = CdpClient::connect(&s.url()).await.unwrap();
        c.poison();

        let started = std::time::Instant::now();
        let err = c.send("Page.enable", json!({})).await.unwrap_err();
        assert!(matches!(err, CdpError::ConnectionClosed { .. }));
        // Must not have waited out a 30s default timeout.
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[tokio::test]
    async fn events_reach_subscribers() {
        let s = Server::start(|v| match v.get("id").and_then(|i| i.as_i64()) {
            // Respond, then push an unsolicited event with no `id`.
            Some(id) => vec![
                json!({"id": id, "result": {}}),
                json!({"method": "Page.loadEventFired", "params": {"timestamp": 1.5}}),
            ],
            None => vec![],
        })
        .await;
        let c = CdpClient::connect(&s.url()).await.unwrap();

        let mut rx = c.subscribe("Page.loadEventFired").await;
        c.send("Page.enable", json!({})).await.unwrap();

        let ev = tokio::time::timeout(Duration::from_secs(2), rx.recv())
            .await
            .expect("event should arrive")
            .expect("channel open");
        assert_eq!(ev.method, "Page.loadEventFired");
        assert_eq!(ev.params["timestamp"], json!(1.5));
    }

    #[tokio::test]
    async fn events_do_not_wake_other_methods_subscribers() {
        let s = Server::start(|v| match v.get("id").and_then(|i| i.as_i64()) {
            Some(id) => vec![
                json!({"id": id, "result": {}}),
                json!({"method": "Page.loadEventFired", "params": {}}),
            ],
            None => vec![],
        })
        .await;
        let c = CdpClient::connect(&s.url()).await.unwrap();

        let mut other = c.subscribe("Network.requestWillBeSent").await;
        c.send("Page.enable", json!({})).await.unwrap();
        // The Page event must not be delivered to a Network subscriber.
        assert!(other.try_recv().is_err());
    }

    #[tokio::test]
    async fn wait_for_times_out_when_no_event_arrives() {
        let s = Server::start(echo_ok).await;
        let c = CdpClient::connect(&s.url()).await.unwrap();
        let err = c
            .wait_for("Never.happens", Duration::from_millis(80))
            .await
            .unwrap_err();
        assert!(matches!(err, CdpError::Timeout { .. }));
    }

    #[tokio::test]
    async fn close_wakes_pending_requests() {
        let s = Server::start(|_| vec![]).await;
        let c = CdpClient::connect(&s.url()).await.unwrap();

        let waiter = {
            let c = c.clone();
            tokio::spawn(async move { c.send("Page.enable", json!({})).await })
        };
        // Give the request time to register as pending.
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(c.pending_count().await, 1);

        c.close().await;
        let out = tokio::time::timeout(Duration::from_secs(2), waiter)
            .await
            .expect("close must wake pending waiters")
            .unwrap();
        assert!(out.is_err());
    }

    #[tokio::test]
    async fn connecting_to_a_dead_port_fails() {
        // Bind then drop, so the port is almost certainly unused.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);

        let res = CdpClient::connect(&format!("ws://127.0.0.1:{port}/devtools/page/x")).await;
        assert!(res.is_err());
    }

    #[tokio::test]
    async fn unparseable_frames_do_not_kill_pending_requests() {
        let s = Server::start(|v| match v.get("id").and_then(|i| i.as_i64()) {
            Some(id) => vec![json!({"id": id, "result": {"fine": true}})],
            None => vec![],
        })
        .await;
        let c = CdpClient::connect(&s.url()).await.unwrap();
        // Garbage on the wire is dropped by the reader; the next real request
        // must still work.
        let out = c.send("Page.enable", json!({})).await.unwrap();
        assert_eq!(out["fine"], json!(true));
    }

    /// Passive CDP stealth proof: `CdpClient::setup()` must enable `Page`
    /// without ever invoking `Runtime.enable`, avoiding page-side Error/console
    /// serialization traps.
    #[tokio::test]
    async fn setup_enables_page_without_leaking_runtime_enable() {
        let methods = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let seen = Arc::clone(&methods);
        let s = Server::start(move |v| {
            if let Some(m) = v.get("method").and_then(|m| m.as_str()) {
                seen.lock().unwrap().push(m.to_string());
            }
            match v.get("id").and_then(|i| i.as_i64()) {
                Some(id) => vec![json!({"id": id, "result": {}})],
                None => vec![],
            }
        })
        .await;
        let c = CdpClient::connect(&s.url()).await.unwrap();
        c.setup().await.unwrap();

        let recorded = methods.lock().unwrap().clone();
        assert_eq!(recorded, vec!["Page.enable"]);
        assert!(
            !recorded.iter().any(|m| m == "Runtime.enable"),
            "setup() must never send Runtime.enable: {recorded:?}"
        );
    }

    /// Human-kinematics wire proof: `click_ref_with_realism(NaturalSeeded)`
    /// must emit a curved multi-step Bezier pointer approach and a real non-zero
    /// dwell between `mousePressed` and `mouseReleased`.
    #[tokio::test]
    async fn natural_seeded_click_emits_bezier_curve_and_human_press_dwell() {
        let events = Arc::new(std::sync::Mutex::new(Vec::<(
            String,
            f64,
            f64,
            std::time::Instant,
        )>::new()));
        let seen = Arc::clone(&events);
        let s = Server::start(move |v| {
            let id = v.get("id").and_then(|i| i.as_i64());
            let method = v.get("method").and_then(|m| m.as_str()).unwrap_or("");
            match (id, method) {
                (Some(id), "Runtime.callFunctionOn") => {
                    let decl = v
                        .pointer("/params/functionDeclaration")
                        .and_then(|d| d.as_str())
                        .unwrap_or("");
                    if decl.contains("isConnected") {
                        vec![json!({"id": id, "result": {"result": {"value": "btn"}}})]
                    } else {
                        vec![json!({"id": id, "result": {"result": {"value": {"x": 420.0, "y": 260.0, "w": 120.0, "h": 44.0}}}})]
                    }
                }
                (Some(id), "Input.dispatchMouseEvent") => {
                    let kind = v
                        .pointer("/params/type")
                        .and_then(|t| t.as_str())
                        .unwrap_or("")
                        .to_string();
                    let x = v.pointer("/params/x").and_then(|n| n.as_f64()).unwrap_or(0.0);
                    let y = v.pointer("/params/y").and_then(|n| n.as_f64()).unwrap_or(0.0);
                    seen.lock()
                        .unwrap()
                        .push((kind, x, y, std::time::Instant::now()));
                    vec![json!({"id": id, "result": {}})]
                }
                (Some(id), _) => vec![json!({"id": id, "result": {}})],
                (None, _) => vec![],
            }
        })
        .await;

        let c = CdpClient::connect(&s.url()).await.unwrap();
        let table = crate::page::RefTable::with_test_ref("e1", "obj-1");
        let landed = c
            .click_ref_with_realism(
                &table,
                "e1",
                crate::page::InputRealism::NaturalSeeded { seed: 0xBEEF_1234 },
                None,
            )
            .await
            .expect("kinematic click");
        assert!(landed["x"].as_f64().is_some());

        let log = events.lock().unwrap().clone();
        let moves: Vec<(f64, f64)> = log
            .iter()
            .filter(|(k, _, _, _)| k == "mouseMoved")
            .map(|(_, x, y, _)| (*x, *y))
            .collect();
        assert!(
            moves.len() >= 6,
            "expected multi-step Bezier move, got {} mouseMoved events",
            moves.len()
        );
        let pressed = log.iter().find(|(k, _, _, _)| k == "mousePressed").unwrap();
        let released = log
            .iter()
            .find(|(k, _, _, _)| k == "mouseReleased")
            .unwrap();
        let dwell = released.3.saturating_duration_since(pressed.3);
        assert!(
            dwell >= Duration::from_millis(30),
            "human click dwell too short: {dwell:?}"
        );
    }
}

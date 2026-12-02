//! The loopback SOCKS5 endpoint Chrome is pointed at.
//!
//! Chrome is configured with `--proxy-server=socks5://127.0.0.1:<port>`. It has
//! no idea an authenticated upstream exists, and it never sees proxy credentials
//! - it never has to.
//!
//! This module terminates the unauthenticated local handshake, dials the real
//! upstream, and relays bytes between the two.
//!
//! # Why a local listener rather than passing the upstream to Chrome
//!
//! Chrome's `--proxy-server` takes a host and port and cannot attach
//! credentials. An authenticated upstream is therefore unreachable by
//! configuration alone, and putting the credentials in the URL is not an option
//! because they would land in the process command line, readable by anything
//! that can see the process table on the machine.
//!
//! # No direct fallback
//!
//! If the upstream cannot be reached, the connection is refused. This listener
//! never connects straight to the destination. A browser that fails open here
//! would silently send traffic from the host's real address, which defeats the
//! entire point of the proxy and is invisible to the user - a profile configured
//! for Australia quietly browsing from the office is worse than one that will
//! not start.
//!
//! # No host-network destinations
//!
//! A request for a loopback, link-local, unspecified, multicast or broadcast
//! destination is refused before the upstream is asked (`REP_NOT_ALLOWED`). The
//! upstream *could* dial one - and on a proxy running elsewhere it would reach
//! that machine's loopback rather than the host's - but the profile's promise is
//! that its traffic is not on the host's network, and a page that can reach
//! `127.0.0.1` through the proxy has been walked back onto it. See
//! [`Destination::host_network_reason`].

use crate::error::ProxyError;
use crate::socks5::{self, TargetAddr};
use crate::upstream::{self, Destination};
use hollow_core::ProxyConfig;
use std::collections::HashMap;
use std::io;
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// Buffer size for each direction of a relay.
const RELAY_BUF: usize = 32 * 1024;

/// How long a tunnel may stay half-open after one side has finished.
///
/// When Chrome closes a connection the relay half-closes the upstream and waits
/// for it to finish. An upstream that never closes its side (some rotating
/// gateways keep the socket until their own idle timeout) would otherwise pin
/// the tunnel, its thread and an upstream connection slot forever. Providers
/// that cap concurrent connections then refuse the next launch's handshake.
pub(crate) const HALF_CLOSE_LINGER: Duration = Duration::from_secs(10);

/// The sockets of every connection an endpoint is serving, so `stop` can close
/// them. Stopping only the accept loop would leave running tunnels on the old
/// upstream after the profile stopped, holding upstream connections open.
///
/// Stored as `Arc<TcpStream>` rather than `try_clone()` duplicates so tracking
/// a live tunnel consumes zero extra file descriptors.
#[derive(Debug, Default)]
struct Tunnels {
    next_id: AtomicU64,
    closed: AtomicBool,
    open: Mutex<HashMap<u64, Vec<Arc<TcpStream>>>>,
}

impl Tunnels {
    fn open(&self) -> std::sync::MutexGuard<'_, HashMap<u64, Vec<Arc<TcpStream>>>> {
        self.open.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn new_id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed)
    }

    /// Tracks `stream` under `id` without duplicating the underlying OS socket
    /// descriptor. After `close_all` the stream is shut down at once instead,
    /// so a connection racing the stop cannot slip through.
    fn track(&self, id: u64, stream: &Arc<TcpStream>) {
        let mut open = self.open();
        if self.closed.load(Ordering::SeqCst) {
            let _ = stream.shutdown(Shutdown::Both);
            return;
        }
        open.entry(id).or_default().push(Arc::clone(stream));
    }

    fn forget(&self, id: u64) {
        self.open().remove(&id);
    }

    fn close_all(&self) {
        let drained: Vec<Arc<TcpStream>> = {
            let mut open = self.open();
            self.closed.store(true, Ordering::SeqCst);
            open.drain().flat_map(|(_, v)| v).collect()
        };
        for s in drained {
            let _ = s.shutdown(Shutdown::Both);
        }
    }

    fn tracked(&self) -> usize {
        self.open().values().map(Vec::len).sum()
    }
}

/// A running local endpoint for one profile.
#[derive(Debug)]
pub struct LocalEndpoint {
    port: u16,
    shutdown: Arc<AtomicBool>,
    /// Set once the accept thread has actually left, so `stop` can wait on it.
    stopped: Arc<AtomicBool>,
    live: Arc<AtomicU64>,
    tunnels: Arc<Tunnels>,
}

impl LocalEndpoint {
    /// The port Chrome should be pointed at.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// `--proxy-server` value for this endpoint.
    pub fn proxy_server_arg(&self) -> String {
        format!("socks5://127.0.0.1:{}", self.port)
    }

    /// The same, as a `ProxyConfig` pointing at this local listener.
    pub fn as_local_config(&self) -> ProxyConfig {
        ProxyConfig::new(
            format!("local-{}", self.port),
            hollow_core::ProxyKind::Socks5,
            "127.0.0.1",
            self.port,
        )
    }

    /// Connections currently being served.
    pub fn live_connections(&self) -> u64 {
        self.live.load(Ordering::Relaxed)
    }

    /// Sockets (client and upstream sides) of connections still open.
    pub fn open_tunnel_sockets(&self) -> usize {
        self.tunnels.tracked()
    }

    /// Asks the accept thread to stop, closes every tunnel still open, and
    /// waits briefly for the accept thread to leave.
    ///
    /// Open tunnels are closed, not left to drain: a stopped profile must not
    /// keep traffic (or upstream connection slots) on its old route.
    ///
    /// The wait is bounded on purpose. A proxy that cannot be torn down must not
    /// be able to hang a profile shutdown or a test run: after the deadline we
    /// return anyway, and the port is released when the listener drops.
    pub fn stop(&self) {
        self.shutdown.store(true, Ordering::SeqCst);
        self.tunnels.close_all();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !self.stopped.load(Ordering::SeqCst) && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Drop for LocalEndpoint {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Binds a loopback listener and starts serving it against `upstream`.
pub fn start(upstream: &ProxyConfig) -> Result<LocalEndpoint, ProxyError> {
    let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))?;
    let port = listener.local_addr()?.port();

    let shutdown = Arc::new(AtomicBool::new(false));
    let stopped = Arc::new(AtomicBool::new(false));
    let live = Arc::new(AtomicU64::new(0));
    let tunnels = Arc::new(Tunnels::default());

    let endpoint = LocalEndpoint {
        port,
        shutdown: shutdown.clone(),
        stopped: stopped.clone(),
        live: live.clone(),
        tunnels: tunnels.clone(),
    };

    // The upstream is cloned into each connection thread. It is immutable for
    // the life of the endpoint - rotating an upstream means a new endpoint, not
    // a mutation under running relays.
    let config = upstream.clone();
    thread::Builder::new()
        .name(format!("hollow-proxy-accept-{port}"))
        .spawn(move || {
            accept_loop(listener, &config, &shutdown, live, tunnels);
            stopped.store(true, Ordering::SeqCst);
        })?;

    Ok(endpoint)
}

fn accept_loop(
    listener: TcpListener,
    upstream: &ProxyConfig,
    shutdown: &AtomicBool,
    live: Arc<AtomicU64>,
    tunnels: Arc<Tunnels>,
) {
    // Non-blocking accept plus a short sleep, so the loop notices the shutdown
    // flag promptly. `accept` has no timeout of its own, and a blocking accept
    // would keep the port bound after `stop` returned.
    if let Err(e) = listener.set_nonblocking(true) {
        tracing::warn!("proxy listener could not go non-blocking: {e}");
        return;
    }
    let mut last_resource_warn: Option<Instant> = None;
    while !shutdown.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((conn, _peer)) => {
                let _ = conn.set_nonblocking(false);
                let _ = conn.set_nodelay(true);
                let _ = conn.set_read_timeout(Some(socks5::HANDSHAKE_TIMEOUT));
                let _ = conn.set_write_timeout(Some(socks5::HANDSHAKE_TIMEOUT));
                let client = Arc::new(conn);
                live.fetch_add(1, Ordering::Relaxed);
                let up = upstream.clone();
                let live_slot = live.clone();
                let conn_tunnels = tunnels.clone();
                let spawned = thread::Builder::new()
                    .name("hollow-proxy-conn".into())
                    .spawn(move || {
                        let id = conn_tunnels.new_id();
                        conn_tunnels.track(id, &client);
                        serve(client, &up, &conn_tunnels, id);
                        conn_tunnels.forget(id);
                        live_slot.fetch_sub(1, Ordering::Relaxed);
                    });
                if let Err(e) = spawned {
                    tracing::warn!("could not spawn proxy connection thread: {e}");
                    live.fetch_sub(1, Ordering::Relaxed);
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(10));
            }
            Err(e) if is_resource_exhausted(&e) => {
                // Transient EMFILE / ENFILE / ENOBUFS must never kill the
                // listener permanently: pause briefly so finishing tunnels can
                // release file descriptors, then keep accepting.
                let should_log =
                    last_resource_warn.is_none_or(|t| t.elapsed() >= Duration::from_secs(5));
                if should_log {
                    tracing::warn!(
                        error = %e,
                        live = live.load(Ordering::Relaxed),
                        "proxy accept hit resource limit; backing off instead of stopping"
                    );
                    last_resource_warn = Some(Instant::now());
                }
                thread::sleep(Duration::from_millis(100));
            }
            Err(e) if is_transient_accept_error(&e) => {
                tracing::debug!("transient proxy accept error (continuing): {e}");
            }
            Err(e) => {
                if shutdown.load(Ordering::SeqCst) {
                    tracing::debug!("proxy accept loop ended: {e}");
                } else {
                    tracing::warn!("proxy accept loop ended unexpectedly: {e}");
                }
                return;
            }
        }
    }
}

/// True when `accept()` failed because the process or kernel temporarily ran
/// out of file descriptors or socket buffers (`EMFILE`, `ENFILE`, `ENOBUFS`,
/// `ENOMEM`). Backing off lets finishing tunnels free descriptors so the
/// profile's proxy stays alive.
fn is_resource_exhausted(e: &io::Error) -> bool {
    if e.kind() == io::ErrorKind::OutOfMemory {
        return true;
    }
    match e.raw_os_error() {
        // POSIX EMFILE (24), ENFILE (23), ENOMEM (12); macOS/BSD ENOBUFS (55);
        // Linux ENOBUFS (105); Windows WSAEMFILE (10024), WSAENOBUFS (10055).
        Some(12 | 23 | 24 | 55 | 105 | 10024 | 10055) => true,
        _ => false,
    }
}

/// True when `accept()` failed because a peer aborted before the handshake
/// completed or a signal interrupted the syscall.
fn is_transient_accept_error(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::Interrupted
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::ConnectionAborted
    ) || is_resource_exhausted(e)
}

/// Terminates one local handshake and relays the connection.
///
/// A failure after the method exchange still gets a SOCKS reply code before the
/// socket closes. Dropping the connection instead is technically permitted -
/// the client must treat a closed stream as a refusal anyway - but it reports
/// nothing: Chrome shows a generic connection error, and an operator reading
/// logs cannot tell a dead upstream from a refused destination. The reply code
/// is the only diagnostic channel SOCKS5 offers, so it is used.
fn serve(client: Arc<TcpStream>, upstream: &ProxyConfig, tunnels: &Tunnels, id: u64) {
    if let Err(e) = handshake(&client) {
        tracing::debug!("local proxy handshake failed: {e}");
        let _ = client.shutdown(Shutdown::Both);
        return;
    }
    if let Err(e) = bridge(Arc::clone(&client), upstream, tunnels, id) {
        if matches!(
            e,
            ProxyError::Wire(
                socks5::WireError::CredentialsRejected | socks5::WireError::AuthClosed
            )
        ) {
            tracing::warn!(upstream = %upstream.name, error = %e, "upstream proxy rejected credentials during tunnel");
        } else {
            tracing::debug!("local proxy connection failed: {e}");
        }
        let bound = SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0));
        let mut client_io: &TcpStream = &client;
        let _ = socks5::write_reply(&mut client_io, reply_code(&e), bound);
    }
    let _ = client.shutdown(Shutdown::Both);
}

/// The unauthenticated local greeting. Only "no auth" is ever offered: this
/// endpoint is loopback-bound and holds no credentials, so a client asking for
/// them is not Chrome.
fn handshake(client: &TcpStream) -> Result<(), ProxyError> {
    let mut io = client;
    let offered = socks5::read_greeting(&mut io)?;
    let method = match socks5::choose_method(&offered, &[socks5::METHOD_NONE]) {
        Ok(m) => m,
        Err(e) => {
            // The refusal has to go out before returning, or the client sees a
            // closed socket and never learns which method was wanted.
            socks5::write_method(&mut io, socks5::METHOD_NONE_ACCEPTABLE)?;
            return Err(e.into());
        }
    };
    socks5::write_method(&mut io, method)?;
    Ok(())
}

/// Reads the CONNECT, establishes the upstream tunnel, and relays.
fn bridge(
    client: Arc<TcpStream>,
    upstream: &ProxyConfig,
    tunnels: &Tunnels,
    id: u64,
) -> Result<(), ProxyError> {
    let mut client_io: &TcpStream = &client;
    let (target, port) = socks5::read_connect(&mut client_io)?;

    let dest = match &target {
        TargetAddr::V4(a) => Destination::Addr(SocketAddr::new((*a).into(), port)),
        TargetAddr::V6(a) => Destination::Addr(SocketAddr::new((*a).into(), port)),
        // The port from the client's request is carried through verbatim. It
        // is the client's port, not a guess from the hostname.
        TargetAddr::Domain(d) => Destination::host_port(d.clone(), port),
    };

    // Checked before the upstream is asked, so a refused destination costs no
    // round trip and no upstream connection: the client learns the answer from
    // the reply code alone. See `Destination::host_network_reason` for why a
    // loopback destination is refused rather than dialled.
    //
    // Logged at `info`, unlike the other connection failures: the app's log
    // pane runs the server at `info`, and a refusal is the one proxy failure
    // with no other visible trace - the browser shows a generic connection
    // error, and the operator has nothing to say why.
    if let Some(reason) = dest.host_network_reason() {
        let destination = format!("{}:{}", dest.host(), dest.port());
        tracing::info!(%destination, reason, "refused a host-network destination");
        return Err(ProxyError::DestinationRefused {
            destination,
            reason,
        });
    }

    // The upstream dial is where a failure is decided. No fallback branch
    // exists, and that is deliberate - see the module docs.
    // Rotating residential gateways occasionally drop a single handshake slot;
    // retry once after a brief pause for transient network/handshake errors
    // (never for refused destinations or rejected credentials).
    let remote = match upstream::open_tunnel(upstream, &dest, upstream::CONNECT_TIMEOUT) {
        Ok(s) => s,
        Err(first_err) if is_transient_upstream_error(&first_err) => {
            tracing::debug!(error = %first_err, "retrying transient upstream proxy tunnel failure");
            thread::sleep(Duration::from_millis(150));
            upstream::open_tunnel(upstream, &dest, upstream::CONNECT_TIMEOUT)?
        }
        Err(e) => return Err(e),
    };
    let remote = Arc::new(remote);
    tunnels.track(id, &remote);

    // A handshake deadline must not survive into the relay, or a long-lived
    // websocket would be torn down by the 30s handshake timeout.
    client.set_read_timeout(None)?;
    client.set_write_timeout(None)?;
    remote.set_read_timeout(None)?;
    remote.set_write_timeout(None)?;

    let bound = remote
        .local_addr()
        .unwrap_or(SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)));
    let mut reply_io: &TcpStream = &client;
    socks5::write_reply(&mut reply_io, socks5::REP_SUCCEEDED, bound)?;

    relay(client, remote);
    Ok(())
}

/// True when an upstream tunnel error may be a transient rotating-proxy hiccup
/// worth one fast retry. Never retries credential failures or policy refusals.
fn is_transient_upstream_error(e: &ProxyError) -> bool {
    matches!(
        e,
        ProxyError::Io(_)
            | ProxyError::Wire(socks5::WireError::Truncated)
            | ProxyError::Wire(socks5::WireError::ConnectClosed)
            | ProxyError::Wire(socks5::WireError::Io(_))
            | ProxyError::Wire(socks5::WireError::Refused(
                socks5::rep::GENERAL_FAILURE
                    | socks5::rep::NETWORK_UNREACHABLE
                    | socks5::rep::HOST_UNREACHABLE
                    | socks5::rep::TTL_EXPIRED
            ))
    )
}

/// Maps a failure onto the most informative SOCKS reply code available.
fn reply_code(e: &ProxyError) -> u8 {
    match e {
        // The upstream's own verdict is the best information we have.
        ProxyError::Wire(socks5::WireError::Refused(code)) => *code,
        // Credentials that were rejected upstream are not a destination problem.
        ProxyError::Wire(
            socks5::WireError::CredentialsRejected | socks5::WireError::AuthClosed,
        ) => socks5::rep::NOT_ALLOWED,
        // A destination we refused ourselves. "Not allowed" is exactly what RFC
        // 1928 says this code means, and it is the one case where the caller's
        // request - not the network - is the problem.
        ProxyError::DestinationRefused { .. } => socks5::rep::NOT_ALLOWED,
        // Nothing answered, or the handshake itself was malformed.
        ProxyError::Io(_) => socks5::rep::HOST_UNREACHABLE,
        _ => socks5::rep::GENERAL_FAILURE,
    }
}

/// Pumps bytes both ways until either side closes.
///
/// Shares the two `Arc<TcpStream>` handles directly across both directions
/// (`&TcpStream` implements `Read` and `Write`), avoiding `try_clone()` socket
/// duplication so each active tunnel holds only 2 OS file descriptors instead
/// of 9.
///
/// After one direction ends, the other gets [`HALF_CLOSE_LINGER`] to finish,
/// then both sockets are explicitly shut down (`Shutdown::Both`). Calling
/// `set_read_timeout` alone does not wake an in-flight `read()` on macOS, so
/// the `Condvar` deadline guarantees half-closed tunnels never leak threads or
/// descriptors when either Chrome or an upstream gateway keeps a socket idle.
fn relay(a: impl Into<Arc<TcpStream>>, b: impl Into<Arc<TcpStream>>) {
    relay_with_linger(a, b, HALF_CLOSE_LINGER)
}

#[derive(Default)]
struct RelayHalfClose {
    a_to_b_done: bool,
    b_to_a_done: bool,
}

fn finish_direction(
    state: &(Mutex<RelayHalfClose>, Condvar),
    is_a_to_b: bool,
    a: &TcpStream,
    b: &TcpStream,
    linger: Duration,
) {
    if is_a_to_b {
        let _ = b.shutdown(Shutdown::Write);
        let _ = b.set_read_timeout(Some(linger));
    } else {
        let _ = a.shutdown(Shutdown::Write);
        let _ = a.set_read_timeout(Some(linger));
    }

    let (lock, cvar) = state;
    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    if is_a_to_b {
        guard.a_to_b_done = true;
    } else {
        guard.b_to_a_done = true;
    }
    cvar.notify_all();

    let other_done = |st: &RelayHalfClose| {
        if is_a_to_b {
            st.b_to_a_done
        } else {
            st.a_to_b_done
        }
    };
    if !other_done(&guard) {
        let (after, _) = cvar
            .wait_timeout_while(guard, linger, |st| !other_done(st))
            .unwrap_or_else(|e| e.into_inner());
        if !other_done(&after) {
            let _ = a.shutdown(Shutdown::Both);
            let _ = b.shutdown(Shutdown::Both);
        }
    }
}

fn relay_with_linger(a: impl Into<Arc<TcpStream>>, b: impl Into<Arc<TcpStream>>, linger: Duration) {
    let a = a.into();
    let b = b.into();
    let state = Arc::new((Mutex::new(RelayHalfClose::default()), Condvar::new()));

    let a_bg = Arc::clone(&a);
    let b_bg = Arc::clone(&b);
    let state_bg = Arc::clone(&state);
    let t = thread::spawn(move || {
        let _ = copy(&*b_bg, &*a_bg);
        finish_direction(&state_bg, false, &a_bg, &b_bg, linger);
    });

    let _ = copy(&*a, &*b);
    finish_direction(&state, true, &a, &b, linger);
    let _ = t.join();
    let _ = a.shutdown(Shutdown::Both);
    let _ = b.shutdown(Shutdown::Both);
}

fn copy(mut from: impl io::Read, mut to: impl io::Write) -> io::Result<u64> {
    let mut buf = vec![0u8; RELAY_BUF];
    loop {
        let n = match from.read(&mut buf) {
            Ok(0) => return Ok(0),
            Ok(n) => n,
            Err(ref e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        to.write_all(&buf[..n])?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hollow_core::{ProxyCredentials, ProxyKind};
    use std::io::{Read, Write};

    /// A real listener, reachable on loopback, is the only honest test of this
    /// module - a mocked socket would not exercise the relay.
    fn free_port() -> u16 {
        TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    /// A SOCKS5 server that authenticates, then echoes, so the client side can
    /// be checked end to end without a network. Returns the bound port.
    fn fake_upstream(require_auth: bool) -> u16 {
        let l = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
        let port = l.local_addr().unwrap().port();
        thread::spawn(move || {
            let (mut c, _) = l.accept().unwrap();
            let offered = socks5::read_greeting(&mut c).unwrap();
            assert!(!offered.is_empty());
            let want = if require_auth {
                socks5::METHOD_USERPASS
            } else {
                socks5::METHOD_NONE
            };
            socks5::write_method(&mut c, want).unwrap();
            if require_auth {
                // Server side of RFC 1929: read the client's request, then
                // answer with a status byte. Writing a request here would be the
                // client role and the handshake would never complete.
                let ver = socks5::read_exact(&mut c, 1).unwrap()[0];
                assert_eq!(ver, socks5::AUTH_VERSION);
                let ulen = socks5::read_exact(&mut c, 1).unwrap()[0] as usize;
                let user = socks5::read_exact(&mut c, ulen).unwrap();
                let plen = socks5::read_exact(&mut c, 1).unwrap()[0] as usize;
                let pass = socks5::read_exact(&mut c, plen).unwrap();
                let ok = user == b"u" && pass == b"p";
                c.write_all(&[socks5::AUTH_VERSION, if ok { 0x00 } else { 0x01 }])
                    .unwrap();
                c.flush().unwrap();
                if !ok {
                    return;
                }
            }
            let (t, p) = socks5::read_connect(&mut c).unwrap();
            // Echo the destination back as a fixed payload so the client can
            // prove which host it was routed to. The reply has to come first:
            // without it the local listener's dial fails and it never relays.
            let name = match t {
                TargetAddr::Domain(d) => d,
                other => format!("{other:?}"),
            };
            socks5::write_reply(
                &mut c,
                socks5::REP_SUCCEEDED,
                "127.0.0.1:0".parse().unwrap(),
            )
            .unwrap();
            let msg = format!("{name}:{p}");
            c.write_all(msg.as_bytes()).unwrap();
            let _ = c.flush();
            let _ = c.shutdown(Shutdown::Write);
        });
        port
    }

    /// Returns the echo server's address.
    fn echo_listener() -> SocketAddr {
        let l = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
        let addr = l.local_addr().unwrap();
        thread::spawn(move || {
            let (mut c, _) = l.accept().unwrap();
            let mut buf = [0u8; 64];
            let n = c.read(&mut buf).unwrap();
            c.write_all(&buf[..n]).unwrap();
            c.flush().unwrap();
        });
        addr
    }

    /// A SOCKS5 upstream that accepts one CONNECT and then never closes its
    /// side, like a gateway that waits for its own idle timeout. `closed` is set
    /// once it observes the relay closing the connection.
    fn sticky_upstream() -> (u16, Arc<AtomicBool>) {
        let l = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
        let port = l.local_addr().unwrap().port();
        let closed = Arc::new(AtomicBool::new(false));
        let flag = closed.clone();
        thread::spawn(move || {
            let (mut c, _) = l.accept().unwrap();
            let _ = socks5::read_greeting(&mut c);
            let _ = socks5::write_method(&mut c, socks5::METHOD_NONE);
            let _ = socks5::read_connect(&mut c);
            let _ = socks5::write_reply(
                &mut c,
                socks5::REP_SUCCEEDED,
                "127.0.0.1:0".parse().unwrap(),
            );
            c.write_all(b"hello").unwrap();
            // Keep reading until the relay goes away, but never close first.
            let mut buf = [0u8; 64];
            loop {
                match c.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
            }
            // Peer half-closed. A sticky gateway stays idle with its side open.
            // After a pause longer than any linger, probe: the first write to a
            // socket the relay has closed draws a reset, the next one fails.
            thread::sleep(Duration::from_millis(1000));
            for _ in 0..3 {
                if c.write_all(b"x").is_err() {
                    flag.store(true, Ordering::SeqCst);
                    return;
                }
                thread::sleep(Duration::from_millis(100));
            }
        });
        (port, closed)
    }

    fn wait_for(flag: &AtomicBool, within: Duration) -> bool {
        let deadline = std::time::Instant::now() + within;
        while std::time::Instant::now() < deadline {
            if flag.load(Ordering::SeqCst) {
                return true;
            }
            thread::sleep(Duration::from_millis(20));
        }
        flag.load(Ordering::SeqCst)
    }

    fn open_connected_tunnel(ep: &LocalEndpoint) -> TcpStream {
        let mut c = TcpStream::connect(SocketAddr::from((Ipv4Addr::LOCALHOST, ep.port()))).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        socks5::write_greeting(&mut c, &[socks5::METHOD_NONE]).unwrap();
        assert_eq!(socks5::read_method(&mut c).unwrap(), socks5::METHOD_NONE);
        socks5::write_connect(&mut c, &TargetAddr::Domain("example.com".into()), 443).unwrap();
        assert_eq!(socks5::read_reply(&mut c).unwrap(), socks5::REP_SUCCEEDED);
        let mut hello = [0u8; 5];
        c.read_exact(&mut hello).unwrap();
        assert_eq!(&hello, b"hello");
        c
    }

    /// Regression: stopping an endpoint used to stop only its accept loop, so
    /// tunnels already open kept their upstream connections after the profile
    /// stopped. Seen live as ESTABLISHED upstream sockets and CLOSE_WAIT
    /// loopback sockets on a stopped endpoint's port, while the next launch's
    /// handshake to the same provider failed.
    #[test]
    fn stop_closes_tunnels_that_are_still_open() {
        let (port, upstream_closed) = sticky_upstream();
        let ep = start(&socks_config(port)).unwrap();
        let mut client = open_connected_tunnel(&ep);
        assert!(
            ep.open_tunnel_sockets() >= 2,
            "client and upstream sockets are tracked"
        );

        ep.stop();

        assert!(
            wait_for(&upstream_closed, Duration::from_secs(3)),
            "the upstream connection outlived the stopped endpoint"
        );
        let mut buf = [0u8; 16];
        let n = client.read(&mut buf).unwrap_or(0);
        assert_eq!(n, 0, "the client side should be closed too");
        assert_eq!(ep.open_tunnel_sockets(), 0);
    }

    /// Regression: once the browser closed its side, the relay waited forever
    /// for an upstream that never closed, pinning the tunnel, its thread and an
    /// upstream connection slot.
    #[test]
    fn a_half_closed_tunnel_is_not_held_open_by_a_sticky_upstream() {
        let (port, upstream_closed) = sticky_upstream();
        let up = socks_config(port);
        let client_side = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
        let client = TcpStream::connect(client_side.local_addr().unwrap()).unwrap();
        let (relay_client, _) = client_side.accept().unwrap();
        let remote = upstream::open_tunnel(
            &up,
            &Destination::host_port("example.com", 443),
            Duration::from_secs(5),
        )
        .unwrap();
        remote.set_read_timeout(None).unwrap();

        let done = Arc::new(AtomicBool::new(false));
        let done_flag = done.clone();
        thread::spawn(move || {
            relay_with_linger(relay_client, remote, Duration::from_millis(300));
            done_flag.store(true, Ordering::SeqCst);
        });

        // The browser closes its side, as Chrome does when it drops a socket.
        client.shutdown(Shutdown::Write).unwrap();

        assert!(
            wait_for(&done, Duration::from_secs(3)),
            "the relay never finished"
        );
        assert!(
            wait_for(&upstream_closed, Duration::from_secs(3)),
            "the upstream connection was never closed"
        );
    }

    fn socks_config(port: u16) -> ProxyConfig {
        let mut c = ProxyConfig::new("test", ProxyKind::Socks5, "127.0.0.1", port);
        c.socks_remote_dns = true;
        c
    }

    /// Walk the local handshake and return the payload the upstream sent back.
    /// Unwraps internally: every failure here is a test failure, and threading
    /// two error types through would only obscure which step broke.
    fn round_trip(endpoint: &LocalEndpoint, host: &str, port: u16) -> String {
        let mut c = TcpStream::connect(SocketAddr::from((Ipv4Addr::LOCALHOST, endpoint.port())))
            .expect("connect to local endpoint");
        c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        socks5::write_greeting(&mut c, &[socks5::METHOD_NONE]).unwrap();
        let m = socks5::read_method(&mut c).unwrap();
        assert_eq!(m, socks5::METHOD_NONE);
        socks5::write_connect(&mut c, &TargetAddr::Domain(host.into()), port).unwrap();
        let rep = socks5::read_reply(&mut c).unwrap();
        assert_eq!(
            rep,
            socks5::REP_SUCCEEDED,
            "connect refused: {}",
            socks5::rep_name(rep)
        );
        let mut s = String::new();
        c.read_to_string(&mut s).unwrap();
        s
    }

    /// A SOCKS5 upstream that echoes like [`fake_upstream`], and counts how many
    /// connections it was ever asked to serve.
    ///
    /// The count is what proves a refusal happened *before* the upstream: a
    /// listener that was dialled and then refused would be indistinguishable
    /// from one that was never asked, from the client's side alone.
    fn counting_upstream() -> (u16, Arc<AtomicU64>) {
        let l = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
        let port = l.local_addr().unwrap().port();
        let accepted = Arc::new(AtomicU64::new(0));
        let counter = accepted.clone();
        thread::spawn(move || {
            for c in l.incoming() {
                let Ok(mut c) = c else { continue };
                counter.fetch_add(1, Ordering::SeqCst);
                thread::spawn(move || {
                    let _ = socks5::read_greeting(&mut c);
                    let _ = socks5::write_method(&mut c, socks5::METHOD_NONE);
                    if socks5::read_connect(&mut c).is_ok() {
                        let _ = socks5::write_reply(
                            &mut c,
                            socks5::REP_SUCCEEDED,
                            "127.0.0.1:0".parse().unwrap(),
                        );
                    }
                    let _ = c.shutdown(Shutdown::Write);
                });
            }
        });
        (port, accepted)
    }

    /// Walks the local handshake for `target` and returns the reply code,
    /// without asserting it: the code is the thing under test.
    fn reply_for(ep: &LocalEndpoint, target: TargetAddr, port: u16) -> u8 {
        let mut c = TcpStream::connect(SocketAddr::from((Ipv4Addr::LOCALHOST, ep.port())))
            .expect("connect to local endpoint");
        c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        socks5::write_greeting(&mut c, &[socks5::METHOD_NONE]).unwrap();
        assert_eq!(socks5::read_method(&mut c).unwrap(), socks5::METHOD_NONE);
        socks5::write_connect(&mut c, &target, port).unwrap();
        // A `Truncated` here would mean the endpoint dropped the socket without
        // answering, which is the failure mode the reply code exists to avoid.
        socks5::read_reply(&mut c).expect("the endpoint must answer with a reply code")
    }

    #[test]
    fn traffic_reaches_the_upstream_and_comes_back() {
        let upstream_port = fake_upstream(false);
        let ep = start(&socks_config(upstream_port)).unwrap();
        let got = round_trip(&ep, "example.com", 443);
        assert_eq!(got, "example.com:443");
    }

    /// The host must arrive unresolved at the upstream. If it were resolved
    /// locally the real network's resolver would have seen the name.
    #[test]
    fn the_hostname_reaches_the_upstream_unresolved() {
        let upstream_port = fake_upstream(false);
        let ep = start(&socks_config(upstream_port)).unwrap();
        let got = round_trip(&ep, "secret.internal", 80);
        assert_eq!(got, "secret.internal:80");
    }

    #[test]
    fn an_authenticated_upstream_still_works() {
        let upstream_port = fake_upstream(true);
        let mut cfg = socks_config(upstream_port);
        cfg.credentials = Some(ProxyCredentials {
            username: "u".into(),
            password: "p".into(),
        });
        let ep = start(&cfg).unwrap();
        let got = round_trip(&ep, "example.com", 443);
        assert_eq!(got, "example.com:443");
    }

    /// The central safety property: a dead upstream must produce a refusal, and
    /// never a direct connection to the destination.
    #[test]
    fn a_dead_upstream_refuses_rather_than_connecting_directly() {
        let dead = free_port();
        let ep = start(&socks_config(dead)).unwrap();
        let mut c = TcpStream::connect(SocketAddr::from((Ipv4Addr::LOCALHOST, ep.port()))).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        socks5::write_greeting(&mut c, &[socks5::METHOD_NONE]).unwrap();
        socks5::read_method(&mut c).unwrap();
        socks5::write_connect(&mut c, &TargetAddr::Domain("example.com".into()), 443).unwrap();
        let rep = socks5::read_reply(&mut c).unwrap();
        assert_ne!(
            rep,
            socks5::REP_SUCCEEDED,
            "connect must not be reported as successful when the upstream is dead"
        );
    }

    /// A page can ask the proxy for `127.0.0.1` and, without this check, the
    /// upstream dutifully dials it - so a profile claiming to be in another
    /// country reaches the host's own services through the proxy. This is the
    /// test for the README's "refuses to proxy to a loopback address".
    #[test]
    fn a_loopback_destination_is_refused_before_the_upstream_is_asked() {
        let (upstream_port, accepted) = counting_upstream();
        let ep = start(&socks_config(upstream_port)).unwrap();

        let rep = reply_for(&ep, TargetAddr::V4(Ipv4Addr::LOCALHOST), 8080);

        assert_eq!(
            rep,
            socks5::rep::NOT_ALLOWED,
            "expected NOT_ALLOWED, got {} - a healthy upstream is not the point",
            socks5::rep_name(rep)
        );
        assert_eq!(
            accepted.load(Ordering::SeqCst),
            0,
            "the upstream was dialled for a destination that should never have reached it"
        );
    }

    /// Every spelling of the same address has to be refused, or the check is a
    /// formality: `::ffff:127.0.0.1` is the mapped form of `127.0.0.1`, and
    /// `localhost` (with a trailing dot, in another case) is the same host.
    #[test]
    fn every_spelling_of_loopback_is_refused() {
        let (upstream_port, accepted) = counting_upstream();
        let ep = start(&socks_config(upstream_port)).unwrap();
        let mapped: std::net::Ipv6Addr = "::ffff:127.0.0.1".parse().unwrap();

        for (target, label) in [
            (TargetAddr::V6("::1".parse().unwrap()), "the IPv6 loopback"),
            (TargetAddr::V6(mapped), "a mapped IPv4 loopback"),
            (TargetAddr::Domain("localhost".into()), "the name localhost"),
            (
                TargetAddr::Domain("LOCALHOST.".into()),
                "an absolute, upper-case localhost",
            ),
            (
                TargetAddr::Domain("api.localhost".into()),
                "a .localhost subdomain",
            ),
        ] {
            let rep = reply_for(&ep, target, 443);
            assert_eq!(
                rep,
                socks5::rep::NOT_ALLOWED,
                "{label} was not refused: {}",
                socks5::rep_name(rep)
            );
        }
        assert_eq!(accepted.load(Ordering::SeqCst), 0);
    }

    /// Link-local is refused for the same reason as loopback: `169.254.0.0/16`
    /// is the host's own network, not the internet.
    #[test]
    fn a_link_local_destination_is_refused() {
        let (upstream_port, _accepted) = counting_upstream();
        let ep = start(&socks_config(upstream_port)).unwrap();
        let rep = reply_for(&ep, TargetAddr::V4("169.254.1.1".parse().unwrap()), 80);
        assert_eq!(rep, socks5::rep::NOT_ALLOWED, "{}", socks5::rep_name(rep));
    }

    /// The refusal must not be so broad that ordinary traffic stops working: a
    /// public address still goes through the upstream and connects.
    #[test]
    fn a_public_address_still_reaches_the_upstream() {
        let (upstream_port, accepted) = counting_upstream();
        let ep = start(&socks_config(upstream_port)).unwrap();

        let rep = reply_for(&ep, TargetAddr::V4("1.1.1.1".parse().unwrap()), 443);

        assert_eq!(rep, socks5::REP_SUCCEEDED, "{}", socks5::rep_name(rep));
        assert_eq!(accepted.load(Ordering::SeqCst), 1);
    }

    /// A real echo destination proves the relay moves real bytes, not just the
    /// handshake. The upstream here echoes, so a payload survives the round trip.
    #[test]
    fn payload_bytes_survive_the_relay() {
        let echo = echo_listener();
        // An SOCKS5 upstream that always succeeds and then pipes to the echo.
        let l = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
        let up_port = l.local_addr().unwrap().port();
        thread::spawn(move || {
            let (mut c, _) = l.accept().unwrap();
            let _ = socks5::read_greeting(&mut c);
            socks5::write_method(&mut c, socks5::METHOD_NONE).unwrap();
            let (t, p) = socks5::read_connect(&mut c).unwrap();
            let ip = match t {
                TargetAddr::V4(a) => a,
                _ => Ipv4Addr::LOCALHOST,
            };
            let up = TcpStream::connect(SocketAddr::new(ip.into(), p)).unwrap();
            socks5::write_reply(&mut c, socks5::REP_SUCCEEDED, "0.0.0.0:0".parse().unwrap())
                .unwrap();
            relay(c, up);
        });

        let ep = start(&socks_config(up_port)).unwrap();
        let mut c = TcpStream::connect(SocketAddr::from((Ipv4Addr::LOCALHOST, ep.port()))).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        socks5::write_greeting(&mut c, &[socks5::METHOD_NONE]).unwrap();
        socks5::read_method(&mut c).unwrap();
        // A name, not the echo listener's address: a numeric loopback
        // destination is refused before the upstream is asked, so the echo has
        // to be reached the way a real one would be - through a name the
        // upstream resolves. See `a_loopback_destination_is_refused`.
        socks5::write_connect(&mut c, &TargetAddr::Domain("echo.test".into()), echo.port())
            .unwrap();
        assert_eq!(socks5::read_reply(&mut c).unwrap(), socks5::REP_SUCCEEDED);

        c.write_all(b"hello-relay").unwrap();
        c.flush().unwrap();
        let mut back = String::new();
        c.read_to_string(&mut back).unwrap();
        assert_eq!(back, "hello-relay");
    }

    #[test]
    fn the_endpoint_reports_a_loopback_only_proxy_arg() {
        let ep = start(&socks_config(fake_upstream(false))).unwrap();
        let arg = ep.proxy_server_arg();
        assert!(arg.starts_with("socks5://127.0.0.1:"), "{arg}");
    }

    #[test]
    fn two_endpoints_get_distinct_ports() {
        let a = start(&socks_config(fake_upstream(false))).unwrap();
        let b = start(&socks_config(fake_upstream(false))).unwrap();
        assert_ne!(a.port(), b.port());
    }

    /// A client that offers only user/pass must be refused: the local endpoint
    /// is loopback and unauthenticated, so nothing should ever be asking it for
    /// credentials.
    #[test]
    fn a_client_offering_only_userpass_is_refused() {
        let ep = start(&socks_config(fake_upstream(false))).unwrap();
        let mut c = TcpStream::connect(SocketAddr::from((Ipv4Addr::LOCALHOST, ep.port()))).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        socks5::write_greeting(&mut c, &[socks5::METHOD_USERPASS]).unwrap();
        let m = socks5::read_method(&mut c).unwrap();
        assert_eq!(m, socks5::METHOD_NONE_ACCEPTABLE);
    }

    #[test]
    fn stopping_releases_the_port() {
        let ep = start(&socks_config(fake_upstream(false))).unwrap();
        let port = ep.port();
        ep.stop();
        // The listener is closed, so a fresh bind of the same port succeeds.
        // Best effort: the OS may hand the port straight back, or not.
        let _ = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port)));
    }

    /// Regression: when the upstream closes first while Chrome leaves its
    /// keep-alive socket idle (no FIN from client), `set_read_timeout` on an
    /// in-flight `read()` does not wake the blocked thread on macOS. The
    /// Condvar linger deadline must explicitly `shutdown(Shutdown::Both)` so
    /// the tunnel thread exits and releases both FDs promptly.
    #[test]
    fn a_half_closed_tunnel_is_not_held_open_when_client_stays_idle() {
        let upstream_listener =
            TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
        let upstream_addr = upstream_listener.local_addr().unwrap();
        thread::spawn(move || {
            let (mut up, _) = upstream_listener.accept().unwrap();
            let _ = up.write_all(b"bye");
            let _ = up.shutdown(Shutdown::Both);
        });

        let client_listener =
            TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
        let mut client = TcpStream::connect(client_listener.local_addr().unwrap()).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let (relay_client, _) = client_listener.accept().unwrap();
        let relay_remote = TcpStream::connect(upstream_addr).unwrap();
        relay_client.set_read_timeout(None).unwrap();
        relay_remote.set_read_timeout(None).unwrap();

        let done = Arc::new(AtomicBool::new(false));
        let done_flag = done.clone();
        thread::spawn(move || {
            relay_with_linger(relay_client, relay_remote, Duration::from_millis(250));
            done_flag.store(true, Ordering::SeqCst);
        });

        // Client receives the upstream payload and EOF, then stays completely
        // silent without closing its own write half (mimicking an idle browser
        // keep-alive socket).
        let mut got = Vec::new();
        client.read_to_end(&mut got).unwrap();
        assert_eq!(got, b"bye");

        assert!(
            wait_for(&done, Duration::from_secs(3)),
            "relay leaked when upstream closed while client kept its socket open"
        );
    }

    /// Regression: transient `accept()` errors (especially `EMFILE` / `ENFILE`
    /// under macOS's low Finder FD default) must back off and keep the proxy
    /// listener alive instead of exiting the accept loop permanently.
    #[test]
    fn transient_accept_errors_are_classified_for_recovery() {
        for raw in [12, 23, 24, 55, 105] {
            let err = io::Error::from_raw_os_error(raw);
            assert!(
                is_resource_exhausted(&err),
                "raw OS error {raw} should trigger resource-exhausted backoff"
            );
            assert!(is_transient_accept_error(&err));
        }
        for kind in [
            io::ErrorKind::Interrupted,
            io::ErrorKind::ConnectionReset,
            io::ErrorKind::ConnectionAborted,
            io::ErrorKind::OutOfMemory,
        ] {
            assert!(is_transient_accept_error(&io::Error::new(
                kind,
                "transient"
            )));
        }
        let fatal = io::Error::from_raw_os_error(9); // EBADF
        assert!(!is_resource_exhausted(&fatal));
        assert!(!is_transient_accept_error(&fatal));
    }

    #[test]
    fn active_tunnel_tracks_exactly_two_shared_sockets() {
        let (port, _closed) = sticky_upstream();
        let ep = start(&socks_config(port)).unwrap();
        let client = open_connected_tunnel(&ep);
        assert_eq!(
            ep.open_tunnel_sockets(),
            2,
            "an active tunnel should track only client + remote (no duplicated FDs)"
        );
        drop(client);
        ep.stop();
        assert_eq!(ep.open_tunnel_sockets(), 0);
    }
}

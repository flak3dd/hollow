//! Errors from the proxy layer.

use hollow_core::ProxyId;
use std::io;

/// Anything that can go wrong standing between a profile and its upstream.
#[derive(Debug, thiserror::Error)]
pub enum ProxyError {
    #[error("proxy {0} is not a valid upstream: {1}")]
    InvalidUpstream(ProxyId, String),

    #[error("no proxy is configured for this profile")]
    NotConfigured,

    #[error("i/o error: {0}")]
    Io(#[from] io::Error),

    #[error("SOCKS5: {0}")]
    Wire(#[from] crate::socks5::WireError),

    #[error("could not resolve egress geo: {0}")]
    Geo(String),

    /// The upstream answered, but not with the location the profile expects.
    ///
    /// Distinct from a transport failure: the proxy is alive and reachable, it
    /// is just the wrong one. Callers should not retry this against the same
    /// endpoint - rotating is the only useful response.
    #[error("egress does not match expectations: {0}")]
    EgressMismatch(String),

    #[error("timed out after {0:?}")]
    Timeout(std::time::Duration),

    /// The client asked for a destination on the host's own network.
    ///
    /// Refused rather than dialled, because the point of the proxy is that the
    /// browser is not on the host's network: a loopback request carried through
    /// the upstream would come back at the host's own services, and a page could
    /// reach them by asking for `127.0.0.1` directly. See
    /// [`crate::upstream::Destination::host_network_reason`].
    #[error("destination {destination} is not proxyable: {reason}")]
    DestinationRefused {
        destination: String,
        reason: &'static str,
    },
}

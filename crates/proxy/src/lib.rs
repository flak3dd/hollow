//! Per-profile proxying.
//!
//! A profile that must appear to come from a particular place cannot be given
//! a raw authenticated upstream: Chrome's `--proxy-server` takes a host and
//! port and no credentials, and putting credentials in a URL would put them in
//! the process command line where anything able to read the process table can
//! see them.
//!
//! So each profile gets a loopback SOCKS5 endpoint with no authentication, and
//! that endpoint forwards to the real upstream - injecting credentials where
//! they belong, off the command line, in process memory only. Chrome is told
//! nothing about any of it.
//!
//! The governing rule is that **there is no direct fallback anywhere in this
//! crate**. If the upstream is unreachable, or the connection is refused, or
//! geo verification fails, the profile does not come up. A browser that fails
//! open here does not look broken - it looks fine, and quietly browses from the
//! host's real address. That failure is invisible to the user and defeats the
//! purpose of the proxy, which makes it the most dangerous bug this crate
//! could have. Refusing is loud, inconvenient, and correct.
//!
//! # Shape of the code
//!
//! * [`socks5`] - the RFC 1928/1929 wire format. Total, bounded, no panics: it
//!   parses bytes from a remote peer, where a short buffer is a normal event.
//! * [`upstream`] - dials a real upstream (HTTP CONNECT or SOCKS5) and
//!   establishes a tunnel.
//! * [`local`] - the loopback endpoint Chrome is pointed at, and the byte relay.
//! * [`geo`] - asks "where does this exit emerge from here" and compares the
//!   answer to what the profile expects.
//! * [`manager`] - owns endpoints for many profiles at once.
//!
//! [`ProxyManager`]: manager::ProxyManager

pub mod error;
pub mod fetch;
pub mod geo;
pub mod ip_class;
pub mod local;
pub mod manager;
pub mod probe;
pub mod socks5;
pub mod upstream;

pub use error::ProxyError;
pub use fetch::{get_https_direct, get_https_through, HttpResponse};
pub use geo::{check, resolve, verify, Egress, Expectations, WireTelemetry};
pub use ip_class::{
    classify_builtin, classify_egress, classify_with_override_file, IpClass, IpClassification,
};
pub use local::{start, LocalEndpoint};
pub use manager::{ProxyHandle, ProxyManager, StartOptions};
pub use probe::{test_proxy, test_proxy_with_geo_url, ProxyTestReport};
pub use upstream::{Destination, CONNECT_TIMEOUT};

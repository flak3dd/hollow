//! One HTTPS GET through an upstream tunnel, or directly when the profile has no proxy.
//!
//! Proxied profiles must use [`get_https_through`]. A direct dial would send the
//! operator's address to the destination, which is the leak the proxy exists
//! to prevent. Callers choose the route; this module does not fall back.

use crate::error::ProxyError;
use crate::geo::{
    decode_chunked_bytes, is_chunked_transfer_encoding, require_plain, split_host_port,
    split_http_response, split_url, tls_config,
};
use crate::upstream::{open_tunnel, Destination};
use hollow_core::ProxyConfig;
use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

/// Largest response accepted. A hostile endpoint must not be able to grow
/// without bound through a tunnel we already trust with the profile's traffic.
const MAX_BODY: u64 = 256 * 1024;

/// Status and decoded body of one HTTP response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub body: String,
}

/// `GET url` through `upstream`. The hostname is forwarded to the proxy; this
/// function does not resolve it on the host.
pub fn get_https_through(
    upstream: &ProxyConfig,
    url: &str,
    extra_headers: &[(&str, &str)],
    timeout: Duration,
) -> Result<HttpResponse, ProxyError> {
    let target = https_target(url)?;
    let stream = open_tunnel(
        upstream,
        &Destination::host_port(target.host.clone(), target.port),
        timeout,
    )?;
    exchange(stream, &target, extra_headers)
}

/// `GET url` from this process. Only correct when the profile's exit *is*
/// this machine. Proxied profiles must use [`get_https_through`] instead.
pub fn get_https_direct(
    url: &str,
    extra_headers: &[(&str, &str)],
    timeout: Duration,
) -> Result<HttpResponse, ProxyError> {
    let target = https_target(url)?;
    let stream = connect_direct(&target.host, target.port, timeout)?;
    exchange(stream, &target, extra_headers)
}

struct HttpsTarget {
    host: String,
    port: u16,
    host_header: String,
    path: String,
}

fn https_target(url: &str) -> Result<HttpsTarget, ProxyError> {
    let (is_https, hostport, path) =
        split_url(url).ok_or_else(|| ProxyError::Geo(format!("{url} is not an http(s) URL")))?;
    if !is_https {
        return Err(ProxyError::Geo(
            "only https endpoints are fetched here".into(),
        ));
    }
    let (host, port) = split_host_port(&hostport, 443);
    if host.is_empty() || host.contains(['\r', '\n', ' ']) {
        return Err(ProxyError::Geo("invalid host".into()));
    }
    let path = path.unwrap_or_else(|| "/".into());
    if path.contains(['\r', '\n']) {
        return Err(ProxyError::Geo("invalid path".into()));
    }
    Ok(HttpsTarget {
        host,
        port,
        host_header: hostport,
        path,
    })
}

fn connect_direct(host: &str, port: u16, timeout: Duration) -> Result<TcpStream, ProxyError> {
    use std::net::ToSocketAddrs;
    let addrs = (host, port)
        .to_socket_addrs()
        .map_err(|e| ProxyError::Io(std::io::Error::new(std::io::ErrorKind::NotFound, e)))?;
    let mut last = None;
    for addr in addrs {
        match TcpStream::connect_timeout(&addr, timeout) {
            Ok(stream) => {
                let _ = stream.set_nodelay(true);
                stream.set_read_timeout(Some(timeout))?;
                stream.set_write_timeout(Some(timeout))?;
                return Ok(stream);
            }
            Err(err) => last = Some(err),
        }
    }
    Err(ProxyError::Io(last.unwrap_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::NotFound, "no addresses for host")
    })))
}

fn exchange(
    stream: TcpStream,
    target: &HttpsTarget,
    extra_headers: &[(&str, &str)],
) -> Result<HttpResponse, ProxyError> {
    let req = format_get(&target.path, &target.host_header, extra_headers)?;
    let server_name = rustls::pki_types::ServerName::try_from(target.host.clone())
        .map_err(|e| ProxyError::Geo(format!("invalid TLS server name: {e}")))?;
    let conn = rustls::ClientConnection::new(tls_config(), server_name)
        .map_err(|e| ProxyError::Geo(format!("TLS init failed: {e}")))?;
    let mut tls = rustls::StreamOwned::new(conn, stream);
    tls.write_all(req.as_bytes())
        .map_err(|e| ProxyError::Geo(format!("request failed: {e}")))?;
    tls.flush()
        .map_err(|e| ProxyError::Geo(format!("request failed: {e}")))?;
    let mut raw = Vec::new();
    let mut limited = (&mut tls).take(MAX_BODY);
    if let Err(e) = limited.read_to_end(&mut raw) {
        if raw.is_empty() || e.kind() != ErrorKind::UnexpectedEof {
            return Err(ProxyError::Geo(format!("response failed: {e}")));
        }
    }
    parse_http_response(&raw)
}

pub(crate) fn format_get(
    path: &str,
    host_header: &str,
    extra_headers: &[(&str, &str)],
) -> Result<String, ProxyError> {
    if path.contains(['\r', '\n']) || host_header.contains(['\r', '\n']) {
        return Err(ProxyError::Geo("header injection in request target".into()));
    }
    let mut req = format!(
        "GET {path} HTTP/1.1\r\nHost: {host_header}\r\nAccept: application/json\r\n\
         User-Agent: hollow/0.1\r\nConnection: close\r\n"
    );
    for (name, value) in extra_headers {
        if !header_name_ok(name) || value_has_ctl(value) {
            return Err(ProxyError::Geo(
                "refusing a header that is not a single line".into(),
            ));
        }
        req.push_str(name);
        req.push_str(": ");
        req.push_str(value.trim());
        req.push_str("\r\n");
    }
    req.push_str("\r\n");
    Ok(req)
}

fn header_name_ok(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn value_has_ctl(value: &str) -> bool {
    value.bytes().any(|b| b == b'\r' || b == b'\n' || b == 0)
}

pub(crate) fn parse_http_response(raw: &[u8]) -> Result<HttpResponse, ProxyError> {
    let (head_bytes, raw_body) = split_http_response(raw);
    let head = String::from_utf8_lossy(head_bytes);
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| ProxyError::Geo("malformed HTTP status line".into()))?;
    require_plain(&head)?;
    let body_bytes: std::borrow::Cow<'_, [u8]> = if is_chunked_transfer_encoding(&head) {
        std::borrow::Cow::Owned(
            decode_chunked_bytes(raw_body)
                .ok_or_else(|| ProxyError::Geo("malformed chunked response".into()))?,
        )
    } else {
        std::borrow::Cow::Borrowed(raw_body)
    };
    let body = std::str::from_utf8(&body_bytes)
        .map_err(|e| ProxyError::Geo(format!("response body is not valid UTF-8: {e}")))?
        .trim()
        .to_string();
    Ok(HttpResponse { status, body })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_carries_the_api_key_header_and_rejects_line_breaks() {
        let req = format_get(
            "/api/v2/8.8.8.8?detail=full&lang=en",
            "api.cleanip.io",
            &[("X-API-Key", "cip_example")],
        )
        .unwrap();
        assert!(req.starts_with("GET /api/v2/8.8.8.8?detail=full&lang=en HTTP/1.1\r\n"));
        assert!(req.contains("Host: api.cleanip.io\r\n"));
        assert!(req.contains("X-API-Key: cip_example\r\n"));
        assert!(req.contains("Connection: close\r\n"));
        assert!(req.ends_with("\r\n\r\n"));
        assert!(format_get(
            "/ok",
            "api.cleanip.io",
            &[("X-API-Key", "bad\r\nHost: evil")]
        )
        .is_err());
    }

    #[test]
    fn parses_status_and_chunked_json_including_an_error_status() {
        let raw = b"HTTP/1.1 429 Too Many Requests\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n17\r\n{\"ok\":false,\"code\":\"x\"}\r\n0\r\n\r\n";
        let parsed = parse_http_response(raw).unwrap();
        assert_eq!(parsed.status, 429);
        assert_eq!(parsed.body, "{\"ok\":false,\"code\":\"x\"}");
    }

    #[test]
    fn https_target_keeps_the_query_on_the_path() {
        let target =
            https_target("https://api.cleanip.io/api/v2/8.8.8.8?detail=full&lang=en").unwrap();
        assert_eq!(target.host, "api.cleanip.io");
        assert_eq!(target.port, 443);
        assert_eq!(target.path, "/api/v2/8.8.8.8?detail=full&lang=en");
    }
}

use std::time::Duration;

pub type Result<T> = std::result::Result<T, CdpError>;

/// An optional CDP error code that renders inline in an error message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Code(pub Option<i64>);

impl std::fmt::Display for Code {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0 {
            Some(c) => write!(f, " (code {c})"),
            None => Ok(()),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum CdpError {
    #[error("could not reach the browser at {endpoint}: {source}")]
    Unreachable {
        endpoint: String,
        #[source]
        source: Box<reqwest::Error>,
    },

    /// Boxed: `tungstenite::Error` is 136 bytes on its own, and this variant
    /// alone would set the size of every future that carries a `CdpError`.
    #[error("websocket error: {0}")]
    WebSocket(Box<tokio_tungstenite::tungstenite::Error>),

    #[error("browser returned an error for {method}: {message}{code}")]
    Protocol {
        method: String,
        message: String,
        /// Rendered with its own `Display`, which appends `" (code N)"` when
        /// present and nothing when absent.
        code: Code,
        /// Extra context from the browser. Boxed: it is almost always absent,
        /// and keeping the enum small matters because it sits in every future.
        data: Option<Box<str>>,
    },

    #[error("{method} timed out after {timeout:?}")]
    Timeout { method: String, timeout: Duration },

    #[error("connection closed before {method} was answered")]
    ConnectionClosed { method: String },

    #[error("no page target available")]
    NoPageTarget,

    /// The browser-level endpoint is missing from `/json/version`.
    ///
    /// Its own variant rather than reusing a page-target error, because the two
    /// have different causes: no page target means nothing is open yet, while
    /// this means the debug port is answering but is not a browser we can send
    /// `Browser.*` commands to.
    #[error("the browser on port {port} reported no browser-level debugging endpoint")]
    NoBrowserEndpoint { port: u16 },

    #[error("the element matched by {selector} is not {expected}")]
    NotInteractable {
        selector: String,
        expected: &'static str,
        reason: String,
    },

    #[error("locator {selector:?} matched {count} elements, wanted exactly one")]
    LocatorAmbiguous { selector: String, count: usize },

    #[error("locator {selector:?} matched nothing")]
    LocatorNotFound { selector: String },

    #[error("locator is not resolvable: {0}")]
    UnsupportedLocator(String),

    #[error("extract failed: {0}")]
    Extract(String),

    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

impl From<tokio_tungstenite::tungstenite::Error> for CdpError {
    fn from(e: tokio_tungstenite::tungstenite::Error) -> Self {
        CdpError::WebSocket(Box::new(e))
    }
}

impl CdpError {
    /// True when the error means the browser is gone, so a retry is pointless
    /// without relaunching the profile.
    pub fn is_fatal(&self) -> bool {
        matches!(
            self,
            CdpError::ConnectionClosed { .. }
                | CdpError::WebSocket(_)
                | CdpError::Unreachable { .. }
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absent_code_renders_nothing() {
        assert_eq!(Code(None).to_string(), "");
        assert_eq!(Code(Some(-1)).to_string(), " (code -1)");
    }

    #[test]
    fn protocol_errors_carry_the_method() {
        let e = CdpError::Protocol {
            method: "Page.navigate".into(),
            message: "net::ERR_NAME_NOT_RESOLVED".into(),
            code: Code(Some(-32000)),
            data: None,
        };
        let s = e.to_string();
        assert!(s.contains("Page.navigate"));
        assert!(s.contains("ERR_NAME_NOT_RESOLVED"));
        assert!(s.contains("-32000"));
    }

    #[test]
    fn fatal_errors_are_distinguished() {
        assert!(CdpError::ConnectionClosed { method: "x".into() }.is_fatal());
        assert!(!CdpError::LocatorNotFound {
            selector: "x".into()
        }
        .is_fatal());
        assert!(!CdpError::Protocol {
            method: "x".into(),
            message: "y".into(),
            code: Code(None),
            data: None,
        }
        .is_fatal());
    }
}

#[cfg(test)]
mod size_tests {
    use super::*;
    use std::mem::size_of;

    /// `result_large_err` fires above 128 bytes. Every CDP future carries this
    /// error, so the width is a real (if small) cost on every `.await`.
    /// `clippy::result_large_err` fires above 128 bytes. Every CDP future
    /// carries this error, so its width is a real cost on every `.await`.
    #[test]
    fn error_stays_under_the_large_err_threshold() {
        assert!(
            size_of::<CdpError>() <= 128,
            "error grew to {} bytes",
            size_of::<CdpError>()
        );
    }

    /// Guards the reason the websocket variant is boxed: a large variant
    /// silently inflates the whole enum.
    #[test]
    fn boxing_the_websocket_variant_pays_off() {
        assert!(
            size_of::<tokio_tungstenite::tungstenite::Error>() > 128,
            "tungstenite::Error shrank; unbox it and drop the allocation"
        );
    }
}

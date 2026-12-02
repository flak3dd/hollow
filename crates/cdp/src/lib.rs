//! Chrome DevTools Protocol client.
//!
//! # Why the transport is shaped this way
//!
//! CDP is a single websocket carrying both requests and unsolicited events.
//! Two consequences drive the design:
//!
//! 1. **Correlation.** Responses must be matched to the request that asked for
//!    them, by monotonically increasing id. Events have no id and are
//!    dispatched to subscribers by method name.
//! 2. **Concurrency.** Several callers share one socket. A single mutex around
//!    the socket plus a map of pending oneshots is enough - the browser
//!    serialises commands internally anyway, so there is nothing to gain from
//!    pipelining beyond what the map already gives.
//!
//! # Failure modes
//!
//! A command that is never answered is indistinguishable from a hung browser.
//! Every request therefore carries a timeout, and a timeout tears down the
//! connection: leaving a half-dead socket in place would let later commands
//! hang forever behind it.

pub mod autofill;
mod client;
mod cookies;
mod dialog;
mod error;
mod history;
mod input;
mod locate;
pub mod network;
mod page;
mod tabs;
mod target;
mod types;
mod verbs;
mod wait;

pub use autofill::{
    AutofillReport, AutofillScan, FillOptions, FillWrite, ScannedField, ScannedFrame,
};
pub use client::{list_targets, CdpClient, CdpEvent, EventHandler};
pub use cookies::{clear_cookies, delete_cookie, enable_network, get_all_cookies, set_cookie};
pub use dialog::{Dialog, DialogPolicy, DialogRecord, DialogWatcher};
pub use error::{CdpError, Code, Result};
pub use history::{Direction, HistoryEntry};
pub use input::{
    click_dwell_ms, cubic_bezier_trajectory, key_hold_ms, keystroke_cadence_ms, minimum_jerk,
    target_inner_point, Key, KinematicPoint, Modifiers, ScrollTarget,
};
pub use locate::{Locator, LocatorError, Resolution, Strategy};
pub use network::{NetworkCapturedEntry, NetworkTap, NetworkWatchSpec};
pub use page::{
    InputRealism, ObserveOptions, PageSnapshot, Ref, RefError, RefInputMeta, RefTable,
    DEFAULT_ELEMENT_LIMIT, DEFAULT_TEXT_LIMIT, HIDDEN_VALUE, MIN_SCRUB_LEN,
};
pub use tabs::{attach_tab, list_tabs_on_port, snapshot_tab_excerpt, Tab};
pub use target::{
    attach_active_page, attach_first_page, browser_endpoint, preferred_page, BrowserInfo,
    PageTarget,
};
pub use types::TargetInfo;
pub use types::*;
pub use types::{ScreenshotFormat, Viewport};
pub use verbs::{ClickOptions, ElementBox, Extracted, ScreenshotClip, TypeOptions};
pub use wait::{WaitFor, WaitOutcome, POLL_INTERVAL};

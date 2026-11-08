//! Answering "is this profile's browser coherent?" against a live instance.
//!
//! # Why this is local and not am-i-unique.com
//!
//! The obvious way to verify a fingerprint is to load a public fingerprint
//! test and read the verdict. That is the wrong tool here, for three reasons
//! that are practical rather than ideological.
//!
//! First, the request would come from *this* machine, not from the profile's
//! proxy. AmIUnique's answer is therefore a statement about the host's IP and
//! the host's network, mixed with a statement about the browser. A profile
//! launched through a German residential proxy, verified from an unproxied
//! office connection, produces a report that is confidently wrong.
//!
//! Second, the verdict is a population statistic - "your browser is one of
//! 18,000" - which is not the question a person configuring a profile is
//! asking. The question is narrower and more actionable: *do the signals this
//! browser reports contradict each other?* A contradiction is a bug, and it
//! has a specific fix. A uniqueness percentage does not.
//!
//! Third, scraping a third party's site to automate it is a dependency on
//! their layout, their rate limits, and their tolerance for it, in exchange for
//! less information than [`hollow_validator`] already produces offline.
//!
//! # What this actually does
//!
//! It attaches to a running profile's debugging port, evaluates the validator's
//! probe in the page, and runs the pure check. The result is a list of
//! specific findings, each with what was observed, what was expected, and what
//! to change. It reports; it does not patch. That boundary is the validator's
//! own, documented in `hollow-validator`, and this module does not quietly
//! cross it: a report that also silently fixed what it found would be
//! impossible to trust.
//!
//! The probe is read-only. It evaluates two expressions and changes nothing,
//! so it is safe to run against a page the user is in the middle of using.

use hollow_core::ProfileId;
use hollow_validator::{collect::collect, Expectation, Report, Severity};

use crate::launch::Launcher;

/// Why a fingerprint report could not be produced.
///
/// Every variant means something different about what the user must do, and
/// collapsing them would make the most common one - a profile that is not
/// running - look like a failure of the browser rather than of the request.
#[derive(Debug, thiserror::Error)]
pub enum FingerprintError {
    /// The profile is not running, so there is nothing to inspect.
    ///
    /// A conflict rather than a fault: the user's remedy is to launch it, and
    /// the front end can say so without parsing a message.
    #[error("this profile is not running; launch it first")]
    NotRunning,

    #[error("could not attach to the browser: {0}")]
    Attach(String),

    #[error("could not read the profile's environment: {0}")]
    Collect(String),
}

/// A report plus the small amount of shape a front end needs to render it.
///
/// [`Report`] alone is almost what is needed, but a caller has to recompute
/// the same three numbers every time otherwise, and the worst severity is the
/// one that decides whether a panel shows a red or a green badge.
#[derive(Debug, Clone, serde::Serialize, schemars::JsonSchema)]
pub struct FingerprintReport {
    #[serde(flatten)]
    pub report: Report,
    /// The worst severity present, or `None` when nothing was found.
    pub worst_severity: Option<Severity>,
    pub fatal_count: usize,
    pub warning_count: usize,
    pub info_count: usize,
    /// Whether the probe actually inspected the browser.
    ///
    /// Distinct from `findings` being empty, and deliberately so: a report with
    /// no findings means "checked, nothing wrong", while this being `false`
    /// means "could not check", which is a very different thing to show a user
    /// as a clean bill of health.
    pub verified: bool,
}

impl FingerprintReport {
    /// True when the profile was inspected and nothing was found.
    ///
    /// Not merely "no fatal findings": a warning is still a signal that this
    /// browser is distinguishable, which is the thing the user is asking about.
    pub fn is_coherent(&self) -> bool {
        self.verified && self.report.is_clean()
    }
}

/// Probes a running profile and checks what it reports.
///
/// Needs the [`Launcher`] rather than a raw port so that "is it running" is
/// answered by the same reaping logic that `stop` and `launch` use. A stale
/// entry would otherwise hand back a port nothing is listening on and turn
/// every such call into a 20-second attach timeout.
///
/// The expectation is the host's own values, because Hollow launches a real
/// window on the host: a headless marker or a software renderer is wrong here
/// regardless of what the profile nominally claims to be.
pub async fn inspect(
    launcher: &Launcher,
    id: &ProfileId,
) -> Result<FingerprintReport, FingerprintError> {
    let port = launcher
        .debug_port(id)
        .await
        .ok_or(FingerprintError::NotRunning)?;

    let target = hollow_cdp::attach_first_page(port, std::time::Duration::from_secs(20))
        .await
        .map_err(|e| FingerprintError::Attach(e.to_string()))?;
    let client = hollow_cdp::CdpClient::connect(&target.ws_url)
        .await
        .map_err(|e| FingerprintError::Attach(e.to_string()))?;

    let snapshot = collect(&client).await;
    client.close().await;
    let snapshot = snapshot.map_err(|e| FingerprintError::Collect(e.to_string()))?;

    let mut expectation = Expectation::default();
    if let Some((expected_os, headless_expected)) = launcher.expected_environment(id).await {
        expectation.host_os = expected_os;
        expectation.headless_expected = headless_expected;
    }
    let report = hollow_validator::check(&snapshot, &expectation);

    Ok(FingerprintReport {
        fatal_count: report.count_at(Severity::Fatal),
        warning_count: report.count_at(Severity::Warning),
        info_count: report.count_at(Severity::Info),
        worst_severity: report.worst(),
        verified: true,
        report,
    })
}

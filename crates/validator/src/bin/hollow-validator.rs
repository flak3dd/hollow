//! `hollow-validator` — attach to a live CDP port and report environment coherence.
//!
//! Usage:
//!
//! ```text
//! hollow-validator --port <cdp> --expect expectation.json
//! ```
//!
//! Attaches to the first page on the debug port, runs
//! [`hollow_validator::collect`] then [`hollow_validator::check`], prints the
//! [`Report`] as JSON on stdout, and exits `0` when the report is clean
//! (coherent) or `1` otherwise. Attach, collect, or argument failures also exit
//! `1` with a message on stderr.
//!
//! The expectation file is JSON matching [`hollow_validator::Expectation`]:
//! `host_os`, `headless_expected`, `software_gpu_expected`.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use hollow_cdp::{attach_first_page, CdpClient};
use hollow_validator::collect::collect;
use hollow_validator::{check, Expectation};

const STARTUP_GRACE: Duration = Duration::from_secs(20);

fn usage() {
    eprintln!(
        "Usage: hollow-validator --port <cdp> --expect <expectation.json>\n\
         \n\
         Attach to a Chrome DevTools debug port, collect an environment\n\
         snapshot, check it against the expectation file, print the Report\n\
         JSON on stdout, and exit 0 if coherent (no findings) else 1.\n\
         \n\
         Options:\n\
           --port <u16>              CDP debug port of a running profile\n\
           --expect <path>           expectation JSON (host_os, headless_expected,\n\
                                     software_gpu_expected)\n\
           -h, --help                show this help"
    );
}

struct Args {
    port: u16,
    expect: PathBuf,
}

fn parse_args(argv: &[String]) -> Result<Args, String> {
    let mut port: Option<u16> = None;
    let mut expect: Option<PathBuf> = None;
    let mut i = 1;
    while i < argv.len() {
        match argv[i].as_str() {
            "-h" | "--help" => {
                usage();
                // Distinct from incoherent (1): help is not a validation failure.
                std::process::exit(0);
            }
            "--port" => {
                let v = argv
                    .get(i + 1)
                    .ok_or_else(|| "missing value for --port".to_string())?;
                port = Some(
                    v.parse()
                        .map_err(|_| format!("invalid --port value: {v}"))?,
                );
                i += 2;
            }
            "--expect" => {
                let v = argv
                    .get(i + 1)
                    .ok_or_else(|| "missing value for --expect".to_string())?;
                expect = Some(PathBuf::from(v));
                i += 2;
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown option: {other}"));
            }
            other => {
                return Err(format!("unexpected argument: {other}"));
            }
        }
    }
    let port = port.ok_or_else(|| "missing required --port".to_string())?;
    let expect = expect.ok_or_else(|| "missing required --expect".to_string())?;
    Ok(Args { port, expect })
}

fn load_expectation(path: &PathBuf) -> Result<Expectation, String> {
    let raw = std::fs::read_to_string(path)
        .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    serde_json::from_str(&raw).map_err(|e| format!("failed to parse {}: {e}", path.display()))
}

#[tokio::main]
async fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().collect();
    let args = match parse_args(&argv) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("error: {e}");
            usage();
            return ExitCode::from(1);
        }
    };

    let expect = match load_expectation(&args.expect) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(1);
        }
    };

    let target = match attach_first_page(args.port, STARTUP_GRACE).await {
        Ok(t) => t,
        Err(e) => {
            eprintln!("error: failed to attach to CDP port {}: {e}", args.port);
            return ExitCode::from(1);
        }
    };

    let client = match CdpClient::connect(&target.ws_url).await {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: failed to connect to {}: {e}", target.ws_url);
            return ExitCode::from(1);
        }
    };

    let snapshot = collect(&client).await;
    client.close().await;
    let snapshot = match snapshot {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: collect failed: {e}");
            return ExitCode::from(1);
        }
    };

    let report = check(&snapshot, &expect);
    match serde_json::to_string_pretty(&report) {
        Ok(json) => println!("{json}"),
        Err(e) => {
            eprintln!("error: failed to serialize report: {e}");
            return ExitCode::from(1);
        }
    }

    if report.is_clean() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

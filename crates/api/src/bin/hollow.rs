//! `hollow` — thin HTTP client for the local Hollow API.
//!
//! Reads `HOLLOW_DATA_DIR` and the bearer token from `api.token`, then talks to
//! the loopback HTTP API. It does not re-implement service rules: every command
//! is one authenticated request.
//!
//! ```text
//! hollow health
//! hollow profiles list
//! hollow profiles launch <id> [--themed]
//! hollow profiles stop <id>
//! hollow cookies list <profile-id>
//! ```

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use hollow_api::auth;

fn usage() {
    eprintln!(
        "Usage: hollow <command> [args]\n\
         \n\
         Thin HTTP client for a running hollow-api. Needs HOLLOW_DATA_DIR and a\n\
         readable <data_root>/api.token. Port defaults to 8787 (HOLLOW_API_PORT).\n\
         \n\
         Commands:\n\
           health                              GET /healthz\n\
           profiles list                       GET /profiles\n\
           profiles launch <id> [--themed]     POST /profiles/{{id}}/launch\n\
           profiles stop <id>                  POST /profiles/{{id}}/stop\n\
           cookies list <profile-id>           GET /profiles/{{id}}/cookies\n\
           -h, --help                          show this help"
    );
}

#[derive(Debug, PartialEq, Eq)]
enum Command {
    Health,
    ProfilesList,
    ProfilesLaunch { id: String, themed: bool },
    ProfilesStop { id: String },
    CookiesList { id: String },
}

fn parse_args(argv: &[String]) -> Result<Command, String> {
    let mut args = argv.iter().skip(1);
    let Some(cmd) = args.next() else {
        return Err("missing command".into());
    };
    match cmd.as_str() {
        "-h" | "--help" | "help" => {
            usage();
            std::process::exit(0);
        }
        "health" => {
            if args.next().is_some() {
                return Err("health takes no arguments".into());
            }
            Ok(Command::Health)
        }
        "profiles" => {
            let Some(sub) = args.next() else {
                return Err("profiles needs a subcommand: list | launch | stop".into());
            };
            match sub.as_str() {
                "list" => {
                    if args.next().is_some() {
                        return Err("profiles list takes no arguments".into());
                    }
                    Ok(Command::ProfilesList)
                }
                "launch" => {
                    let Some(id) = args.next() else {
                        return Err("profiles launch needs a profile id".into());
                    };
                    let mut themed = false;
                    for extra in args {
                        match extra.as_str() {
                            "--themed" => themed = true,
                            other => {
                                return Err(format!("unknown profiles launch option: {other}"));
                            }
                        }
                    }
                    Ok(Command::ProfilesLaunch {
                        id: id.clone(),
                        themed,
                    })
                }
                "stop" => {
                    let Some(id) = args.next() else {
                        return Err("profiles stop needs a profile id".into());
                    };
                    if args.next().is_some() {
                        return Err("profiles stop takes only a profile id".into());
                    }
                    Ok(Command::ProfilesStop { id: id.clone() })
                }
                other => Err(format!(
                    "unknown profiles subcommand: {other} (list | launch | stop)"
                )),
            }
        }
        "cookies" => {
            let Some(sub) = args.next() else {
                return Err("cookies needs a subcommand: list".into());
            };
            match sub.as_str() {
                "list" => {
                    let Some(id) = args.next() else {
                        return Err("cookies list needs a profile id".into());
                    };
                    if args.next().is_some() {
                        return Err("cookies list takes only a profile id".into());
                    }
                    Ok(Command::CookiesList { id: id.clone() })
                }
                other => Err(format!("unknown cookies subcommand: {other} (list)")),
            }
        }
        other => Err(format!("unknown command: {other}")),
    }
}

struct Client {
    base: String,
    token: String,
    http: reqwest::Client,
}

impl Client {
    fn from_env() -> Result<Self, String> {
        let data_root = std::env::var_os("HOLLOW_DATA_DIR")
            .map(PathBuf::from)
            .ok_or("HOLLOW_DATA_DIR must point at the Hollow data directory")?;
        Self::from_data_root(&data_root)
    }

    fn from_data_root(data_root: &Path) -> Result<Self, String> {
        let token = std::fs::read_to_string(auth::token_path(data_root))
            .map_err(|e| format!("reading {}: {e}", auth::token_path(data_root).display()))?
            .trim()
            .to_string();
        if token.is_empty() {
            return Err(format!(
                "{} is empty",
                auth::token_path(data_root).display()
            ));
        }
        let port: u16 = std::env::var("HOLLOW_API_PORT")
            .ok()
            .map(|p| {
                p.parse()
                    .map_err(|_| format!("invalid HOLLOW_API_PORT: {p}"))
            })
            .transpose()?
            .unwrap_or(8787);
        let host = format!("127.0.0.1:{port}");
        Ok(Self {
            base: format!("http://{host}"),
            token,
            http: reqwest::Client::builder()
                .no_proxy()
                .build()
                .map_err(|e| format!("http client: {e}"))?,
        })
    }

    async fn request(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<serde_json::Value>,
    ) -> Result<(u16, String), String> {
        let url = format!("{}{path}", self.base);
        let mut req = self
            .http
            .request(method, &url)
            .header(
                reqwest::header::AUTHORIZATION,
                format!("Bearer {}", self.token),
            )
            .header(
                reqwest::header::HOST,
                self.base.trim_start_matches("http://"),
            );
        if let Some(body) = body {
            req = req.json(&body);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| format!("request failed: {e}"))?;
        let status = resp.status().as_u16();
        let text = resp
            .text()
            .await
            .map_err(|e| format!("reading response: {e}"))?;
        Ok((status, text))
    }
}

fn print_json_or_raw(body: &str) {
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(body) {
        match serde_json::to_string_pretty(&v) {
            Ok(pretty) => println!("{pretty}"),
            Err(_) => println!("{body}"),
        }
    } else if !body.is_empty() {
        println!("{body}");
    }
}

fn exit_for_status(status: u16, body: &str) -> ExitCode {
    if (200..300).contains(&status) {
        print_json_or_raw(body);
        ExitCode::SUCCESS
    } else {
        eprint!("HTTP {status}");
        if body.trim().is_empty() {
            eprintln!();
        } else {
            eprintln!(": {body}");
        }
        ExitCode::from(1)
    }
}

async fn run(cmd: Command) -> Result<ExitCode, String> {
    let client = Client::from_env()?;
    match cmd {
        Command::Health => {
            let (status, body) = client
                .request(reqwest::Method::GET, "/healthz", None)
                .await?;
            Ok(exit_for_status(status, &body))
        }
        Command::ProfilesList => {
            let (status, body) = client
                .request(reqwest::Method::GET, "/profiles", None)
                .await?;
            Ok(exit_for_status(status, &body))
        }
        Command::ProfilesLaunch { id, themed } => {
            let path = format!("/profiles/{id}/launch");
            let (status, body) = client
                .request(
                    reqwest::Method::POST,
                    &path,
                    Some(serde_json::json!({ "themed": themed })),
                )
                .await?;
            Ok(exit_for_status(status, &body))
        }
        Command::ProfilesStop { id } => {
            let path = format!("/profiles/{id}/stop");
            let (status, body) = client.request(reqwest::Method::POST, &path, None).await?;
            Ok(exit_for_status(status, &body))
        }
        Command::CookiesList { id } => {
            let path = format!("/profiles/{id}/cookies");
            let (status, body) = client.request(reqwest::Method::GET, &path, None).await?;
            Ok(exit_for_status(status, &body))
        }
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().collect();
    let cmd = match parse_args(&argv) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: {e}");
            usage();
            return ExitCode::from(2);
        }
    };
    match run(cmd).await {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(args: &[&str]) -> Vec<String> {
        std::iter::once("hollow".to_string())
            .chain(args.iter().map(|s| (*s).to_string()))
            .collect()
    }

    #[test]
    fn parses_health() {
        assert_eq!(parse_args(&argv(&["health"])).unwrap(), Command::Health);
    }

    #[test]
    fn parses_profiles_list() {
        assert_eq!(
            parse_args(&argv(&["profiles", "list"])).unwrap(),
            Command::ProfilesList
        );
    }

    #[test]
    fn parses_profiles_launch_plain_and_themed() {
        assert_eq!(
            parse_args(&argv(&["profiles", "launch", "abc"])).unwrap(),
            Command::ProfilesLaunch {
                id: "abc".into(),
                themed: false,
            }
        );
        assert_eq!(
            parse_args(&argv(&["profiles", "launch", "abc", "--themed"])).unwrap(),
            Command::ProfilesLaunch {
                id: "abc".into(),
                themed: true,
            }
        );
    }

    #[test]
    fn parses_profiles_stop_and_cookies_list() {
        assert_eq!(
            parse_args(&argv(&["profiles", "stop", "abc"])).unwrap(),
            Command::ProfilesStop { id: "abc".into() }
        );
        assert_eq!(
            parse_args(&argv(&["cookies", "list", "abc"])).unwrap(),
            Command::CookiesList { id: "abc".into() }
        );
    }

    #[test]
    fn rejects_unknown_and_missing() {
        assert!(parse_args(&argv(&[])).is_err());
        assert!(parse_args(&argv(&["nope"])).is_err());
        assert!(parse_args(&argv(&["profiles"])).is_err());
        assert!(parse_args(&argv(&["profiles", "launch"])).is_err());
        assert!(parse_args(&argv(&["cookies", "list"])).is_err());
        assert!(parse_args(&argv(&["health", "extra"])).is_err());
    }
}

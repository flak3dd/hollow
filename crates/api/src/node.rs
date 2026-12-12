//! Hollow Node metadata, per-node capability scope helpers, and pure-Rust
//! terminal QR code rendering for headless `hollow-node` deployments.

use std::path::Path;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::vault::ScopedTokenCapabilitiesInput;

/// Execution role advertised by a Hollow node.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum NodeRole {
    #[default]
    Desktop,
    Headless,
}

impl NodeRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Desktop => "desktop",
            Self::Headless => "headless",
        }
    }
}

/// Wake-on-LAN target stored in `<data_root>/node.json` (`docs/hollow-server-spec.md` §3.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct NodeWakeTarget {
    pub mac: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub broadcast: Option<String>,
}

fn default_node_v() -> u32 {
    1
}

/// Persistent node identity stored at `<data_root>/node.json` (`docs/hollow-server-spec.md` §3.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct NodeMetadata {
    #[serde(default = "default_node_v")]
    pub v: u32,
    pub node_id: String,
    pub node_name: String,
    #[serde(default)]
    pub role: NodeRole,
    #[serde(default)]
    pub always_on: bool,
    #[serde(default)]
    pub wake_relay: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wake: Option<NodeWakeTarget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wake_mac_address: Option<String>,
}

impl NodeMetadata {
    pub fn load_or_init(data_root: &Path, default_role: NodeRole) -> Self {
        let path = data_root.join("node.json");
        let env_name = std::env::var("HOLLOW_NODE_NAME")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let env_wake = std::env::var("HOLLOW_WAKE_MAC")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let env_wake_bcast = std::env::var("HOLLOW_WAKE_BROADCAST")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let env_wake_relay = std::env::var("HOLLOW_WAKE_RELAY").ok().and_then(|raw| {
            match raw.trim().to_ascii_lowercase().as_str() {
                "1" | "true" | "on" | "yes" => Some(true),
                "0" | "false" | "off" | "no" => Some(false),
                _ => None,
            }
        });

        if let Ok(bytes) = std::fs::read(&path) {
            if let Ok(mut meta) = serde_json::from_slice::<Self>(&bytes) {
                let mut changed = false;
                if meta.v == 0 {
                    meta.v = 1;
                    changed = true;
                }
                if meta.node_id.trim().is_empty() {
                    meta.node_id = adopt_or_generate_node_id(data_root);
                    changed = true;
                }
                if let Some(ref override_name) = env_name {
                    if &meta.node_name != override_name {
                        meta.node_name = override_name.clone();
                        changed = true;
                    }
                }
                if default_role == NodeRole::Headless && meta.role != NodeRole::Headless {
                    meta.role = NodeRole::Headless;
                    meta.always_on = true;
                    changed = true;
                }
                if let Some(relay) = env_wake_relay {
                    if meta.wake_relay != relay {
                        meta.wake_relay = relay;
                        changed = true;
                    }
                }
                if let Some(ref mac) = env_wake {
                    let target = NodeWakeTarget {
                        mac: mac.clone(),
                        broadcast: env_wake_bcast.clone(),
                    };
                    if meta.wake.as_ref() != Some(&target) {
                        meta.wake = Some(target);
                        meta.wake_mac_address = Some(mac.clone());
                        changed = true;
                    }
                } else if meta.wake.is_none() {
                    if let Some(ref legacy_mac) = meta.wake_mac_address {
                        meta.wake = Some(NodeWakeTarget {
                            mac: legacy_mac.clone(),
                            broadcast: env_wake_bcast.clone(),
                        });
                        changed = true;
                    }
                }
                if changed {
                    let _ = meta.save(data_root);
                }
                return meta;
            }
        }

        let wake = env_wake.as_ref().map(|mac| NodeWakeTarget {
            mac: mac.clone(),
            broadcast: env_wake_bcast,
        });
        let default_relay = env_wake_relay.unwrap_or_else(default_wake_relay_enabled);
        let meta = Self {
            v: 1,
            node_id: adopt_or_generate_node_id(data_root),
            node_name: env_name.unwrap_or_else(|| default_host_label(default_role)),
            role: default_role,
            always_on: default_role == NodeRole::Headless,
            wake_relay: default_relay,
            wake,
            wake_mac_address: env_wake,
        };
        let _ = meta.save(data_root);
        meta
    }

    pub fn save(&self, data_root: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(data_root)?;
        let path = data_root.join("node.json");
        let tmp = data_root.join(format!("node.json.tmp-{}", Uuid::new_v4()));
        let bytes = serde_json::to_vec_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        std::fs::write(&tmp, bytes)?;
        std::fs::rename(&tmp, &path)
    }
}

/// Public node status returned by `GET /node/info` for paired companions and CLI tools.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct NodeInfoView {
    pub node_id: String,
    pub node_name: String,
    pub role: NodeRole,
    pub os: String,
    pub arch: String,
    pub version: String,
    pub running_profiles: usize,
    pub active_tasks: usize,
    pub cloud_mailbox_enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wake_mac_address: Option<String>,
    pub granted_scopes: Vec<String>,
}

fn adopt_or_generate_node_id(data_root: &Path) -> String {
    let cloud_path = data_root.join("cloud-sync.json");
    if let Ok(raw) = std::fs::read_to_string(&cloud_path) {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
            if let Some(existing) = val
                .get("device_id")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| is_valid_node_segment(s) && !s.starts_with("n-"))
            {
                return existing.to_string();
            }
        }
    }
    Uuid::new_v4().to_string()
}

pub fn is_valid_node_segment(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

fn default_wake_relay_enabled() -> bool {
    // Inside a bridge-networked container (`/.dockerenv`), LAN broadcasts do not
    // reach physical hosts unless explicitly enabled with `HOLLOW_WAKE_RELAY=on`.
    !Path::new("/.dockerenv").exists()
}

fn default_host_label(role: NodeRole) -> String {
    for var in ["HOSTNAME", "COMPUTERNAME"] {
        if let Ok(val) = std::env::var(var) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }
    match role {
        NodeRole::Desktop => "Hollow Mac".to_string(),
        NodeRole::Headless => "Hollow Node".to_string(),
    }
}

/// Default companion capabilities when no explicit `scopes` override is passed.
pub fn default_companion_capabilities() -> ScopedTokenCapabilitiesInput {
    ScopedTokenCapabilitiesInput {
        observe: true,
        session_act: true,
        run_tasks: true,
        run_playbooks: true,
        run_batches: true,
        manage_profiles: true,
        delete_profiles: false,
        manage_proxies: true,
        manage_cookies: false,
        manage_vault: false,
        fingerprint: true,
        appearance: false,
    }
}

/// Parses a list of scope tokens or preset names (`full`, `tasks`, `readonly`,
/// or individual capability flags) into [`ScopedTokenCapabilitiesInput`].
pub fn parse_companion_scopes(raw_scopes: Option<&[String]>) -> ScopedTokenCapabilitiesInput {
    let Some(items) = raw_scopes else {
        return default_companion_capabilities();
    };
    let tokens: Vec<String> = items
        .iter()
        .flat_map(|s| s.split(','))
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    if tokens.is_empty() {
        return default_companion_capabilities();
    }

    let mut caps = ScopedTokenCapabilitiesInput {
        observe: false,
        session_act: false,
        run_tasks: false,
        run_playbooks: false,
        run_batches: false,
        manage_profiles: false,
        delete_profiles: false,
        manage_proxies: false,
        manage_cookies: false,
        manage_vault: false,
        fingerprint: false,
        appearance: false,
    };

    for tok in tokens {
        match tok.as_str() {
            "full" | "full_operator" | "operator" | "default" => {
                let d = default_companion_capabilities();
                caps.observe |= d.observe;
                caps.session_act |= d.session_act;
                caps.run_tasks |= d.run_tasks;
                caps.run_playbooks |= d.run_playbooks;
                caps.run_batches |= d.run_batches;
                caps.manage_profiles |= d.manage_profiles;
                caps.manage_proxies |= d.manage_proxies;
                caps.fingerprint |= d.fingerprint;
            }
            "admin" | "all" => {
                caps.observe = true;
                caps.session_act = true;
                caps.run_tasks = true;
                caps.run_playbooks = true;
                caps.run_batches = true;
                caps.manage_profiles = true;
                caps.delete_profiles = true;
                caps.manage_proxies = true;
                caps.manage_cookies = true;
                caps.fingerprint = true;
                caps.appearance = true;
            }
            "tasks" | "tasks_only" | "runner" => {
                caps.observe = true;
                caps.run_tasks = true;
                caps.run_playbooks = true;
                caps.run_batches = true;
            }
            "readonly" | "read_only" | "monitor" => {
                caps.observe = true;
                caps.fingerprint = true;
            }
            "observe" | "read" => caps.observe = true,
            "session_act" | "sessions" => {
                caps.observe = true;
                caps.session_act = true;
            }
            "run_tasks" => {
                caps.observe = true;
                caps.run_tasks = true;
            }
            "run_playbooks" | "playbooks" => {
                caps.observe = true;
                caps.run_playbooks = true;
            }
            "run_batches" | "batches" => {
                caps.observe = true;
                caps.run_batches = true;
            }
            "manage_profiles" | "profiles" => {
                caps.observe = true;
                caps.manage_profiles = true;
            }
            "delete_profiles" => caps.delete_profiles = true,
            "manage_proxies" | "proxies" => {
                caps.observe = true;
                caps.manage_proxies = true;
            }
            "manage_cookies" | "cookies" => caps.manage_cookies = true,
            "manage_vault" | "vault" => caps.manage_vault = true,
            "fingerprint" | "checks" => {
                caps.observe = true;
                caps.fingerprint = true;
            }
            "appearance" => caps.appearance = true,
            _ => {}
        }
    }

    // Every companion token needs `observe` to read `/profiles` and `/node/info`.
    if !caps.observe {
        caps.observe = true;
    }
    caps
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScopeParseError {
    Empty,
    Unknown(String),
}

/// Strict §3.1 scope parser for `POST /companion/pair`:
/// - `None` -> `default_companion_capabilities()`
/// - `Some([])` -> `Err(ScopeParseError::Empty)`
/// - `Some(list)` -> strict 12 `snake_case` capability names (`observe` always included).
pub fn parse_strict_companion_scopes(
    raw_scopes: Option<&[String]>,
) -> Result<ScopedTokenCapabilitiesInput, ScopeParseError> {
    let Some(items) = raw_scopes else {
        return Ok(default_companion_capabilities());
    };
    if items.is_empty() {
        return Err(ScopeParseError::Empty);
    }
    let mut caps = ScopedTokenCapabilitiesInput {
        observe: true,
        session_act: false,
        run_tasks: false,
        run_playbooks: false,
        run_batches: false,
        manage_profiles: false,
        delete_profiles: false,
        manage_proxies: false,
        manage_cookies: false,
        manage_vault: false,
        fingerprint: false,
        appearance: false,
    };
    let mut count = 0usize;
    for raw in items {
        let name = raw.trim();
        if name.is_empty() {
            continue;
        }
        count += 1;
        match name {
            "observe" => caps.observe = true,
            "session_act" => caps.session_act = true,
            "run_tasks" => caps.run_tasks = true,
            "run_playbooks" => caps.run_playbooks = true,
            "run_batches" => caps.run_batches = true,
            "manage_profiles" => caps.manage_profiles = true,
            "delete_profiles" => caps.delete_profiles = true,
            "manage_proxies" => caps.manage_proxies = true,
            "manage_cookies" => caps.manage_cookies = true,
            "manage_vault" => caps.manage_vault = true,
            "fingerprint" => caps.fingerprint = true,
            "appearance" => caps.appearance = true,
            other => return Err(ScopeParseError::Unknown(other.to_string())),
        }
    }
    if count == 0 {
        return Err(ScopeParseError::Empty);
    }
    Ok(caps)
}

/// Parses a 6-byte hardware MAC address (`a4:83:e7:12:34:56` or `a4-83-e7-12-34-56`).
pub fn parse_mac_bytes(raw: &str) -> Result<[u8; 6], String> {
    let trimmed = raw.trim();
    let parts: Vec<&str> = if trimmed.contains(':') {
        trimmed.split(':').collect()
    } else if trimmed.contains('-') {
        trimmed.split('-').collect()
    } else {
        return Err("MAC address must be 6 hex octets separated by ':' or '-'".into());
    };
    if parts.len() != 6 {
        return Err("MAC address must contain exactly 6 octets".into());
    }
    let mut mac = [0u8; 6];
    for (i, part) in parts.iter().enumerate() {
        if part.len() != 2 {
            return Err(format!("invalid MAC octet `{part}`"));
        }
        mac[i] = u8::from_str_radix(part, 16)
            .map_err(|_| format!("invalid hex in MAC octet `{part}`"))?;
    }
    Ok(mac)
}

/// Builds a standard 102-byte Wake-on-LAN magic packet (`6 × 0xFF` + `16 × MAC`).
pub fn build_wol_magic_packet(mac: &[u8; 6]) -> [u8; 102] {
    let mut pkt = [0xFFu8; 102];
    for i in 0..16 {
        let start = 6 + i * 6;
        pkt[start..start + 6].copy_from_slice(mac);
    }
    pkt
}

/// Broadcasts a 102-byte Wake-on-LAN magic packet over UDP to ports 9 and 7 (`§2.6`).
pub fn send_wol_magic_packet(mac_str: &str, broadcast: Option<&str>) -> Result<[u8; 102], String> {
    let mac = parse_mac_bytes(mac_str)?;
    let packet = build_wol_magic_packet(&mac);
    let bcast_ip: std::net::Ipv4Addr = broadcast
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("255.255.255.255")
        .parse()
        .map_err(|_| "broadcast must be a valid IPv4 address".to_string())?;

    let sock = std::net::UdpSocket::bind("0.0.0.0:0")
        .map_err(|e| format!("could not bind UDP socket: {e}"))?;
    sock.set_broadcast(true)
        .map_err(|e| format!("could not enable UDP broadcast: {e}"))?;
    for port in [9u16, 7u16] {
        let _ = sock.send_to(&packet, std::net::SocketAddrV4::new(bcast_ip, port));
    }
    Ok(packet)
}

/// Converts [`ScopedTokenCapabilitiesInput`] into canonical scope strings.
pub fn capabilities_to_scope_list(caps: &ScopedTokenCapabilitiesInput) -> Vec<String> {
    let mut out = Vec::new();
    if caps.observe {
        out.push("observe".into());
    }
    if caps.session_act {
        out.push("session_act".into());
    }
    if caps.run_tasks {
        out.push("run_tasks".into());
    }
    if caps.run_playbooks {
        out.push("run_playbooks".into());
    }
    if caps.run_batches {
        out.push("run_batches".into());
    }
    if caps.manage_profiles {
        out.push("manage_profiles".into());
    }
    if caps.delete_profiles {
        out.push("delete_profiles".into());
    }
    if caps.manage_proxies {
        out.push("manage_proxies".into());
    }
    if caps.manage_cookies {
        out.push("manage_cookies".into());
    }
    if caps.manage_vault {
        out.push("manage_vault".into());
    }
    if caps.fingerprint {
        out.push("fingerprint".into());
    }
    if caps.appearance {
        out.push("appearance".into());
    }
    out
}

/// Full scope list granted to root loopback sessions.
pub fn all_root_scopes() -> Vec<String> {
    vec![
        "observe".into(),
        "session_act".into(),
        "run_tasks".into(),
        "run_playbooks".into(),
        "run_batches".into(),
        "manage_profiles".into(),
        "delete_profiles".into(),
        "manage_proxies".into(),
        "manage_cookies".into(),
        "manage_vault".into(),
        "fingerprint".into(),
        "appearance".into(),
    ]
}

// ---------------------------------------------------------------------------
// Pure-Rust ISO/IEC 18004 QR Code Encoder (Byte Mode, EC Level L, v1..=v20)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct QrVersionSpec {
    version: usize,
    total_data_cw: usize,
    ec_cw_per_block: usize,
    g1_blocks: usize,
    g1_data_cw: usize,
    g2_blocks: usize,
    g2_data_cw: usize,
    align_centers: &'static [usize],
}

const QR_LEVEL_L_SPECS: &[QrVersionSpec] = &[
    QrVersionSpec {
        version: 1,
        total_data_cw: 19,
        ec_cw_per_block: 7,
        g1_blocks: 1,
        g1_data_cw: 19,
        g2_blocks: 0,
        g2_data_cw: 0,
        align_centers: &[],
    },
    QrVersionSpec {
        version: 2,
        total_data_cw: 34,
        ec_cw_per_block: 10,
        g1_blocks: 1,
        g1_data_cw: 34,
        g2_blocks: 0,
        g2_data_cw: 0,
        align_centers: &[6, 18],
    },
    QrVersionSpec {
        version: 3,
        total_data_cw: 55,
        ec_cw_per_block: 15,
        g1_blocks: 1,
        g1_data_cw: 55,
        g2_blocks: 0,
        g2_data_cw: 0,
        align_centers: &[6, 22],
    },
    QrVersionSpec {
        version: 4,
        total_data_cw: 80,
        ec_cw_per_block: 20,
        g1_blocks: 1,
        g1_data_cw: 80,
        g2_blocks: 0,
        g2_data_cw: 0,
        align_centers: &[6, 26],
    },
    QrVersionSpec {
        version: 5,
        total_data_cw: 108,
        ec_cw_per_block: 26,
        g1_blocks: 1,
        g1_data_cw: 108,
        g2_blocks: 0,
        g2_data_cw: 0,
        align_centers: &[6, 30],
    },
    QrVersionSpec {
        version: 6,
        total_data_cw: 136,
        ec_cw_per_block: 18,
        g1_blocks: 2,
        g1_data_cw: 68,
        g2_blocks: 0,
        g2_data_cw: 0,
        align_centers: &[6, 34],
    },
    QrVersionSpec {
        version: 7,
        total_data_cw: 156,
        ec_cw_per_block: 20,
        g1_blocks: 2,
        g1_data_cw: 78,
        g2_blocks: 0,
        g2_data_cw: 0,
        align_centers: &[6, 22, 38],
    },
    QrVersionSpec {
        version: 8,
        total_data_cw: 194,
        ec_cw_per_block: 24,
        g1_blocks: 2,
        g1_data_cw: 97,
        g2_blocks: 0,
        g2_data_cw: 0,
        align_centers: &[6, 24, 42],
    },
    QrVersionSpec {
        version: 9,
        total_data_cw: 232,
        ec_cw_per_block: 30,
        g1_blocks: 2,
        g1_data_cw: 116,
        g2_blocks: 0,
        g2_data_cw: 0,
        align_centers: &[6, 26, 46],
    },
    QrVersionSpec {
        version: 10,
        total_data_cw: 274,
        ec_cw_per_block: 18,
        g1_blocks: 2,
        g1_data_cw: 68,
        g2_blocks: 2,
        g2_data_cw: 69,
        align_centers: &[6, 28, 50],
    },
    QrVersionSpec {
        version: 11,
        total_data_cw: 324,
        ec_cw_per_block: 20,
        g1_blocks: 4,
        g1_data_cw: 81,
        g2_blocks: 0,
        g2_data_cw: 0,
        align_centers: &[6, 30, 54],
    },
    QrVersionSpec {
        version: 12,
        total_data_cw: 370,
        ec_cw_per_block: 24,
        g1_blocks: 2,
        g1_data_cw: 92,
        g2_blocks: 2,
        g2_data_cw: 93,
        align_centers: &[6, 32, 58],
    },
    QrVersionSpec {
        version: 13,
        total_data_cw: 428,
        ec_cw_per_block: 26,
        g1_blocks: 4,
        g1_data_cw: 107,
        g2_blocks: 0,
        g2_data_cw: 0,
        align_centers: &[6, 34, 62],
    },
    QrVersionSpec {
        version: 14,
        total_data_cw: 461,
        ec_cw_per_block: 30,
        g1_blocks: 3,
        g1_data_cw: 115,
        g2_blocks: 1,
        g2_data_cw: 116,
        align_centers: &[6, 26, 46, 66],
    },
    QrVersionSpec {
        version: 15,
        total_data_cw: 523,
        ec_cw_per_block: 22,
        g1_blocks: 5,
        g1_data_cw: 87,
        g2_blocks: 1,
        g2_data_cw: 88,
        align_centers: &[6, 26, 48, 70],
    },
    QrVersionSpec {
        version: 16,
        total_data_cw: 589,
        ec_cw_per_block: 24,
        g1_blocks: 5,
        g1_data_cw: 98,
        g2_blocks: 1,
        g2_data_cw: 99,
        align_centers: &[6, 26, 50, 74],
    },
    QrVersionSpec {
        version: 17,
        total_data_cw: 647,
        ec_cw_per_block: 28,
        g1_blocks: 1,
        g1_data_cw: 107,
        g2_blocks: 5,
        g2_data_cw: 108,
        align_centers: &[6, 30, 54, 78],
    },
    QrVersionSpec {
        version: 18,
        total_data_cw: 721,
        ec_cw_per_block: 30,
        g1_blocks: 5,
        g1_data_cw: 120,
        g2_blocks: 1,
        g2_data_cw: 121,
        align_centers: &[6, 30, 56, 82],
    },
    QrVersionSpec {
        version: 19,
        total_data_cw: 795,
        ec_cw_per_block: 28,
        g1_blocks: 3,
        g1_data_cw: 113,
        g2_blocks: 4,
        g2_data_cw: 114,
        align_centers: &[6, 30, 58, 86],
    },
    QrVersionSpec {
        version: 20,
        total_data_cw: 861,
        ec_cw_per_block: 28,
        g1_blocks: 3,
        g1_data_cw: 107,
        g2_blocks: 5,
        g2_data_cw: 108,
        align_centers: &[6, 34, 62, 90],
    },
];

/// Renders `text` into a scannable terminal QR code using compact Unicode
/// half-block glyphs (`█`, `▀`, `▄`, ` `) with a 2-module white quiet zone.
pub fn render_terminal_qr(text: &str) -> Result<String, String> {
    let matrix = encode_qr_matrix(text.as_bytes())?;
    let n = matrix.len();
    let quiet = 2usize;
    let total = n + quiet * 2;

    // Sample module with quiet zone (false = white, true = dark).
    let is_dark = |r: usize, c: usize| -> bool {
        if r < quiet || c < quiet || r >= quiet + n || c >= quiet + n {
            false
        } else {
            matrix[r - quiet][c - quiet]
        }
    };

    // Render with white quiet-zone plate (`█` = light, ` ` = dark) so QR
    // scanners reliably read the code on both dark and light terminal themes!
    let mut out = String::new();
    let mut r = 0;
    while r < total {
        out.push_str("  ");
        for c in 0..total {
            let top_light = !is_dark(r, c);
            let bot_light = if r + 1 < total {
                !is_dark(r + 1, c)
            } else {
                false
            };
            let ch = match (top_light, bot_light) {
                (true, true) => '█',
                (true, false) => '▀',
                (false, true) => '▄',
                (false, false) => ' ',
            };
            out.push(ch);
        }
        out.push('\n');
        r += 2;
    }
    Ok(out)
}

/// Encodes `data` into an `N×N` boolean QR matrix (`true` = dark module).
pub fn encode_qr_matrix(data: &[u8]) -> Result<Vec<Vec<bool>>, String> {
    let spec = QR_LEVEL_L_SPECS
        .iter()
        .find(|s| {
            let count_bits = if s.version <= 9 { 8 } else { 16 };
            let needed_bits = 4 + count_bits + data.len() * 8;
            needed_bits <= s.total_data_cw * 8
        })
        .ok_or_else(|| format!("QR payload too long ({} bytes; max 858 bytes)", data.len()))?;

    let data_codewords = build_byte_mode_codewords(data, spec);
    let interleaved = interleave_with_reed_solomon(&data_codewords, spec);

    let size = 17 + spec.version * 4;
    let mut modules = vec![vec![false; size]; size];
    let mut is_func = vec![vec![false; size]; size];

    place_function_patterns(&mut modules, &mut is_func, spec);
    place_codewords(&mut modules, &is_func, &interleaved);

    // Choose best mask (0..8) minimizing ISO penalty score.
    let mut best_mask = 0u8;
    let mut best_score = u32::MAX;
    let mut best_grid = modules.clone();

    for mask in 0..8u8 {
        let mut candidate = modules.clone();
        apply_mask(&mut candidate, &is_func, mask);
        write_format_bits(&mut candidate, mask);
        let score = penalty_score(&candidate);
        if score < best_score {
            best_score = score;
            best_mask = mask;
            best_grid = candidate;
        }
    }
    let _ = best_mask;
    Ok(best_grid)
}

fn build_byte_mode_codewords(data: &[u8], spec: &QrVersionSpec) -> Vec<u8> {
    let mut bits = Vec::with_capacity(spec.total_data_cw * 8);
    let push_bits = |buf: &mut Vec<bool>, val: usize, len: usize| {
        for i in (0..len).rev() {
            buf.push(((val >> i) & 1) != 0);
        }
    };
    // Byte mode indicator = 0100
    push_bits(&mut bits, 0b0100, 4);
    let count_bits = if spec.version <= 9 { 8 } else { 16 };
    push_bits(&mut bits, data.len(), count_bits);
    for &b in data {
        push_bits(&mut bits, usize::from(b), 8);
    }

    let capacity_bits = spec.total_data_cw * 8;
    let terminator = (capacity_bits - bits.len()).min(4);
    bits.extend(std::iter::repeat_n(false, terminator));
    while !bits.len().is_multiple_of(8) {
        bits.push(false);
    }

    let mut cw = Vec::with_capacity(spec.total_data_cw);
    for chunk in bits.as_chunks::<8>().0 {
        let mut byte = 0u8;
        for &bit in chunk {
            byte = (byte << 1) | u8::from(bit);
        }
        cw.push(byte);
    }
    const PAD: [u8; 2] = [0xEC, 0x11];
    let mut pad_idx = 0;
    while cw.len() < spec.total_data_cw {
        cw.push(PAD[pad_idx & 1]);
        pad_idx += 1;
    }
    cw
}

fn gf_mul(mut a: u8, mut b: u8) -> u8 {
    let mut p = 0u8;
    for _ in 0..8 {
        if (b & 1) != 0 {
            p ^= a;
        }
        let hi = (a & 0x80) != 0;
        a <<= 1;
        if hi {
            a ^= 0x1D; // x^8 + x^4 + x^3 + x^2 + 1 (0x11D)
        }
        b >>= 1;
    }
    p
}

fn rs_generator_poly(degree: usize) -> Vec<u8> {
    let mut poly = vec![1u8];
    let mut root = 1u8;
    for _ in 0..degree {
        let mut next = vec![0u8; poly.len() + 1];
        for (i, &c) in poly.iter().enumerate() {
            next[i] ^= c;
            next[i + 1] ^= gf_mul(c, root);
        }
        poly = next;
        root = gf_mul(root, 0x02);
    }
    poly
}

fn rs_compute_remainder(data: &[u8], degree: usize) -> Vec<u8> {
    let gen = rs_generator_poly(degree);
    let mut rem = vec![0u8; degree];
    for &b in data {
        let factor = b ^ rem[0];
        rem.remove(0);
        rem.push(0);
        for (r, &g) in rem.iter_mut().zip(gen.iter().skip(1)) {
            *r ^= gf_mul(g, factor);
        }
    }
    rem
}

fn interleave_with_reed_solomon(data: &[u8], spec: &QrVersionSpec) -> Vec<u8> {
    let total_blocks = spec.g1_blocks + spec.g2_blocks;
    let mut data_blocks = Vec::with_capacity(total_blocks);
    let mut ec_blocks = Vec::with_capacity(total_blocks);
    let mut offset = 0usize;

    for _ in 0..spec.g1_blocks {
        let slice = &data[offset..offset + spec.g1_data_cw];
        offset += spec.g1_data_cw;
        ec_blocks.push(rs_compute_remainder(slice, spec.ec_cw_per_block));
        data_blocks.push(slice.to_vec());
    }
    for _ in 0..spec.g2_blocks {
        let slice = &data[offset..offset + spec.g2_data_cw];
        offset += spec.g2_data_cw;
        ec_blocks.push(rs_compute_remainder(slice, spec.ec_cw_per_block));
        data_blocks.push(slice.to_vec());
    }

    let max_data_len = spec.g1_data_cw.max(spec.g2_data_cw);
    let mut out = Vec::with_capacity(spec.total_data_cw + total_blocks * spec.ec_cw_per_block);
    for col in 0..max_data_len {
        for blk in &data_blocks {
            if col < blk.len() {
                out.push(blk[col]);
            }
        }
    }
    for col in 0..spec.ec_cw_per_block {
        for ec in &ec_blocks {
            out.push(ec[col]);
        }
    }
    out
}

fn place_function_patterns(
    modules: &mut [Vec<bool>],
    is_func: &mut [Vec<bool>],
    spec: &QrVersionSpec,
) {
    #[allow(clippy::needless_range_loop)]
    fn place_function_patterns_inner(
        modules: &mut [Vec<bool>],
        is_func: &mut [Vec<bool>],
        spec: &QrVersionSpec,
    ) {
        let size = modules.len();
        let mut set_fn = |r: usize, c: usize, dark: bool| {
            modules[r][c] = dark;
            is_func[r][c] = true;
        };

        // Timing patterns
        for i in 0..size {
            set_fn(6, i, i % 2 == 0);
            set_fn(i, 6, i % 2 == 0);
        }

        // 3 Finder patterns + white separators
        let draw_finder =
            |top_r: isize, left_c: isize, modules: &mut [Vec<bool>], is_func: &mut [Vec<bool>]| {
                for dy in -1..=7isize {
                    for dx in -1..=7isize {
                        let r = top_r + dy;
                        let c = left_c + dx;
                        if r >= 0 && c >= 0 && (r as usize) < size && (c as usize) < size {
                            let dist = (dx - 3).abs().max((dy - 3).abs());
                            let dark =
                                (0..=6).contains(&dx) && (0..=6).contains(&dy) && (dist != 2);
                            modules[r as usize][c as usize] = dark;
                            is_func[r as usize][c as usize] = true;
                        }
                    }
                }
            };
        draw_finder(0, 0, modules, is_func);
        draw_finder(0, (size - 7) as isize, modules, is_func);
        draw_finder((size - 7) as isize, 0, modules, is_func);

        // Alignment patterns (skipping the 3 finder corners)
        let centers = spec.align_centers;
        for (ri, &cr) in centers.iter().enumerate() {
            for (ci, &cc) in centers.iter().enumerate() {
                let top_finder_corner = ri == 0 && (ci == 0 || ci + 1 == centers.len());
                let bottom_left_corner = ri + 1 == centers.len() && ci == 0;
                if top_finder_corner || bottom_left_corner {
                    continue;
                }
                for dy in -2..=2isize {
                    for dx in -2..=2isize {
                        let r = (cr as isize + dy) as usize;
                        let c = (cc as isize + dx) as usize;
                        let dist = dx.abs().max(dy.abs());
                        modules[r][c] = dist != 1;
                        is_func[r][c] = true;
                    }
                }
            }
        }

        // Reserve format info slots + fixed dark module
        for i in 0..=8 {
            if i != 6 {
                is_func[8][i] = true;
                is_func[i][8] = true;
            }
        }
        for i in 0..8 {
            is_func[8][size - 1 - i] = true;
            is_func[size - 1 - i][8] = true;
        }
        modules[size - 8][8] = true;
        is_func[size - 8][8] = true;

        // Version information blocks (v7+)
        if spec.version >= 7 {
            let mut rem = spec.version as u32;
            for _ in 0..12 {
                rem = (rem << 1) ^ ((rem >> 11) * 0x1F25);
            }
            let bits = ((spec.version as u32) << 12) | rem;
            for i in 0..18usize {
                let dark = ((bits >> i) & 1) != 0;
                let a = size - 11 + (i % 3);
                let b = i / 3;
                modules[a][b] = dark;
                is_func[a][b] = true;
                modules[b][a] = dark;
                is_func[b][a] = true;
            }
        }
    }
    place_function_patterns_inner(modules, is_func, spec);
}

fn place_codewords(modules: &mut [Vec<bool>], is_func: &[Vec<bool>], codewords: &[u8]) {
    let size = modules.len();
    let mut bit_idx = 0usize;
    let total_bits = codewords.len() * 8;

    let mut right = (size - 1) as isize;
    let mut upward = true;
    while right >= 1 {
        if right == 6 {
            right -= 1;
        }
        for step in 0..size {
            let r = if upward { size - 1 - step } else { step };
            for dc in 0..2isize {
                let c = (right - dc) as usize;
                if !is_func[r][c] {
                    let dark = if bit_idx < total_bits {
                        ((codewords[bit_idx / 8] >> (7 - (bit_idx % 8))) & 1) != 0
                    } else {
                        false
                    };
                    modules[r][c] = dark;
                    bit_idx += 1;
                }
            }
        }
        upward = !upward;
        right -= 2;
    }
}

fn apply_mask(modules: &mut [Vec<bool>], is_func: &[Vec<bool>], mask: u8) {
    let size = modules.len();
    for r in 0..size {
        for c in 0..size {
            if is_func[r][c] {
                continue;
            }
            let invert = match mask {
                0 => (r + c) % 2 == 0,
                1 => r % 2 == 0,
                2 => c % 3 == 0,
                3 => (r + c) % 3 == 0,
                4 => (r / 2 + c / 3) % 2 == 0,
                5 => (r * c) % 2 + (r * c) % 3 == 0,
                6 => ((r * c) % 2 + (r * c) % 3) % 2 == 0,
                _ => ((r + c) % 2 + (r * c) % 3) % 2 == 0,
            };
            if invert {
                modules[r][c] = !modules[r][c];
            }
        }
    }
}

#[allow(clippy::needless_range_loop)]
fn write_format_bits(modules: &mut [Vec<bool>], mask: u8) {
    let size = modules.len();
    // EC Level L = 01
    let data = (0b01u32 << 3) | u32::from(mask);
    let mut rem = data;
    for _ in 0..10 {
        rem = (rem << 1) ^ ((rem >> 9) * 0x537);
    }
    let bits = ((data << 10) | rem) ^ 0x5412;
    let bit = |i: usize| ((bits >> i) & 1) != 0;

    // Top-left copy
    for i in 0..=5 {
        modules[8][i] = bit(i);
    }
    modules[8][7] = bit(6);
    modules[8][8] = bit(7);
    modules[7][8] = bit(8);
    for i in 9..15 {
        modules[14 - i][8] = bit(i);
    }

    // Split top-right & bottom-left copy
    for i in 0..8 {
        modules[8][size - 1 - i] = bit(i);
    }
    for i in 8..15 {
        modules[size - 15 + i][8] = bit(i);
    }
    modules[size - 8][8] = true;
}

#[allow(clippy::needless_range_loop)]
fn penalty_score(modules: &[Vec<bool>]) -> u32 {
    let n = modules.len();
    let mut score = 0u32;

    // Rule 1: runs of >= 5 identical modules in rows and columns
    for r in 0..n {
        let mut run_len = 1usize;
        for c in 1..n {
            if modules[r][c] == modules[r][c - 1] {
                run_len += 1;
            } else {
                if run_len >= 5 {
                    score += 3 + (run_len - 5) as u32;
                }
                run_len = 1;
            }
        }
        if run_len >= 5 {
            score += 3 + (run_len - 5) as u32;
        }
    }
    for c in 0..n {
        let mut run_len = 1usize;
        for r in 1..n {
            if modules[r][c] == modules[r - 1][c] {
                run_len += 1;
            } else {
                if run_len >= 5 {
                    score += 3 + (run_len - 5) as u32;
                }
                run_len = 1;
            }
        }
        if run_len >= 5 {
            score += 3 + (run_len - 5) as u32;
        }
    }

    // Rule 2: 2×2 blocks
    for r in 0..n - 1 {
        for c in 0..n - 1 {
            let v = modules[r][c];
            if modules[r][c + 1] == v && modules[r + 1][c] == v && modules[r + 1][c + 1] == v {
                score += 3;
            }
        }
    }

    // Rule 4: dark ratio balance
    let dark_count: usize = modules
        .iter()
        .flat_map(|row| row.iter())
        .filter(|&&m| m)
        .count();
    let total = n * n;
    let k = ((dark_count * 20).abs_diff(total * 10)) / total;
    score += (k as u32) * 10;

    score
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_qr_version_table_entry_matches_exact_iso_module_capacity() {
        for spec in QR_LEVEL_L_SPECS {
            let size = 17 + spec.version * 4;
            let mut modules = vec![vec![false; size]; size];
            let mut is_func = vec![vec![false; size]; size];
            place_function_patterns(&mut modules, &mut is_func, spec);

            let free_modules: usize = is_func
                .iter()
                .flat_map(|row| row.iter())
                .filter(|&&f| !f)
                .count();
            let total_blocks = spec.g1_blocks + spec.g2_blocks;
            let expected_cw = spec.total_data_cw + total_blocks * spec.ec_cw_per_block;
            assert_eq!(
                free_modules / 8,
                expected_cw,
                "QR version {} capacity mismatch (free_modules={free_modules}, expected_cw={expected_cw})",
                spec.version
            );
            assert_eq!(
                spec.g1_blocks * spec.g1_data_cw + spec.g2_blocks * spec.g2_data_cw,
                spec.total_data_cw,
                "QR version {} block sum mismatch",
                spec.version
            );
        }
    }

    #[test]
    fn renders_terminal_qr_for_v2_pairing_uri() {
        let uri = "hollow://pair?v=2&url=https%3A%2F%2Fnode1.hollow.example&token=hlw_tok_0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef&host=Home+Mini-PC&node_id=node_a1b2c3d4e5f6&role=headless&scopes=observe,run_tasks,run_playbooks,run_batches";
        let rendered = render_terminal_qr(uri).expect("QR should encode");
        assert!(rendered.contains('█'));
        assert!(rendered.lines().count() >= 20);
    }

    #[test]
    fn parses_companion_scope_presets_and_csv() {
        let tasks_only = parse_companion_scopes(Some(&["tasks_only".into()]));
        assert!(tasks_only.observe && tasks_only.run_tasks && tasks_only.run_playbooks);
        assert!(!tasks_only.manage_profiles && !tasks_only.manage_proxies);

        let ro = parse_companion_scopes(Some(&["readonly".into()]));
        assert_eq!(
            capabilities_to_scope_list(&ro),
            vec!["observe", "fingerprint"]
        );
    }
}

//! Stage-0 offline IP-class & ASN classifier (Tor, VPN/Proxy, Hosting/Cloud,
//! CGNAT, Mobile, Residential/ISP).
//!
//! Runs locally with zero paid API calls on every resolved [`crate::geo::Egress`]
//! so proxy probes and the 4-Pillar Coherence Matrix (`L1` & `G2` / `G6`)
//! immediately distinguish residential/mobile exits from datacenter, VPN, CGNAT,
//! and Tor exits. An optional operator TSV override file (`HOLLOW_IP_INTEL_FILE`)
//! can layer custom CIDR/ASN classifications on top of the embedded catalogue.

use serde::{Deserialize, Serialize};
use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;

/// Coarse network class of an observed egress IP + ASN.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IpClass {
    #[default]
    Unknown,
    ResidentialOrIsp,
    Mobile,
    Cgnat,
    Hosting,
    VpnOrProxy,
    Tor,
    BogonOrPrivate,
}

impl IpClass {
    /// True when the exit belongs to a datacenter, VPN/proxy backbone, or Tor.
    pub fn is_high_risk_anonymizer_or_hosting(self) -> bool {
        matches!(self, Self::Hosting | Self::VpnOrProxy | Self::Tor)
    }

    /// True when multiple unrelated subscribers routinely share the same exit IP.
    pub fn is_shared_carrier_nat(self) -> bool {
        matches!(self, Self::Cgnat | Self::Mobile)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Unknown => "Unknown",
            Self::ResidentialOrIsp => "Residential / ISP",
            Self::Mobile => "Mobile carrier",
            Self::Cgnat => "Carrier-grade NAT",
            Self::Hosting => "Hosting / Datacenter",
            Self::VpnOrProxy => "VPN / Proxy backbone",
            Self::Tor => "Tor exit",
            Self::BogonOrPrivate => "Private / Bogon",
        }
    }
}

/// Structured Stage-0 classification verdict for an egress observation.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct IpClassification {
    pub ip_class: IpClass,
    pub is_hosting: bool,
    pub is_cgnat: bool,
    pub is_anonymizer: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matched_rule: Option<String>,
}

const TOR_ASN_OR_KEYWORDS: &[&str] = &[
    "tor-exit",
    "tor exit",
    "torproject",
    "zwiebelfreunde",
    "emerald onion",
    "calyx institute",
    "artikel10",
    "f3 netze",
    "brass horn",
];

const VPN_PROXY_ASNS: &[u32] = &[
    9009,   // M247 (commercial VPN/proxy backbone)
    39351,  // 31173 Services AB / Mullvad
    147049, // PacketHub (NordVPN)
    209103, // Proton AG
    212238, // Datacamp Limited (CDN77 / commercial VPN exits)
    60068,  // Datacamp / CDN77
    206092, // IPXO / proxy leasing
    62639,  // Strong Technology / commercial VPN
];

const VPN_PROXY_KEYWORDS: &[&str] = &[
    "mullvad",
    "nordvpn",
    "packethub",
    "proton ag",
    "protonvpn",
    "surfshark",
    "expressvpn",
    "private internet access",
    "datacamp",
    "m247",
    "bright data",
    "luminati",
    "oxylabs",
    "smartproxy",
    "iproyal",
    "cloudflare warp",
];

const HOSTING_ASNS: &[u32] = &[
    13335,  // Cloudflare
    14061,  // DigitalOcean
    14618,  // Amazon AWS (US-East)
    15169,  // Google Cloud / LLC
    16276,  // OVHcloud
    16509,  // Amazon AWS
    20473,  // The Constant Company / Vultr / Choopa
    24940,  // Hetzner Online
    28753,  // Leaseweb Deutschland
    31898,  // Oracle Cloud
    36352,  // ColoCrossing
    396982, // Google Cloud
    45102,  // Alibaba Cloud
    46606,  // Unified Layer
    51167,  // Contabo
    54113,  // Fastly
    54825,  // Packet / Equinix Metal
    60781,  // Leaseweb Netherlands
    63949,  // Akamai Connected Cloud / Linode
    8075,   // Microsoft Azure
    12876,  // Scaleway / Online S.A.S.
    132203, // Tencent Cloud
    209242, // Cloudflare
];

const HOSTING_KEYWORDS: &[&str] = &[
    "amazon.com",
    "amazonaws",
    "aws",
    "google cloud",
    "microsoft corporation",
    "azure",
    "digitalocean",
    "hetzner",
    "ovh",
    "vultr",
    "choopa",
    "linode",
    "contabo",
    "scaleway",
    "leaseweb",
    "oracle corporation",
    "equinix",
    "colocrossing",
    "hostinger",
    "datacenter",
    "data center",
    "hosting",
    "colocation",
    "cloud computing",
    "vps",
    "dedibox",
];

const MOBILE_KEYWORDS: &[&str] = &[
    "t-mobile",
    "verizon wireless",
    "at&t mobility",
    "vodafone",
    "telstra mobile",
    "ee limited",
    "telefonica o2",
    "orange mobile",
    "jio",
    "airtel",
    "cellular",
    "wireless",
    "mobility",
];

/// Classifies an observed egress IP and optional ASN/org label offline.
///
/// Honors `HOLLOW_IP_INTEL_FILE` when set to a TSV override file of
/// `<asn_or_cidr>\t<ip_class>\t<label>` lines.
pub fn classify_egress(ip: &str, asn: Option<&str>) -> IpClassification {
    if let Ok(path) = std::env::var("HOLLOW_IP_INTEL_FILE") {
        let p = Path::new(path.trim());
        if !path.trim().is_empty() && p.is_file() {
            if let Some(custom) = classify_from_override_file(p, ip, asn) {
                return custom;
            }
        }
    }
    classify_builtin(ip, asn)
}

/// Evaluates an optional TSV override file before falling back to [`classify_builtin`].
pub fn classify_with_override_file(
    override_path: &Path,
    ip: &str,
    asn: Option<&str>,
) -> IpClassification {
    classify_from_override_file(override_path, ip, asn).unwrap_or_else(|| classify_builtin(ip, asn))
}

fn classify_from_override_file(
    path: &Path,
    ip: &str,
    asn: Option<&str>,
) -> Option<IpClassification> {
    let raw = std::fs::read_to_string(path).ok()?;
    let parsed_ip: Option<IpAddr> = ip.trim().parse().ok();
    let asn_num = asn.and_then(extract_asn_number);

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut cols = trimmed.split('\t');
        let selector = cols.next()?.trim();
        let class_raw = cols.next()?.trim();
        let note = cols.next().map(str::trim).unwrap_or(selector);
        let Some(ip_class) = parse_ip_class(class_raw) else {
            continue;
        };

        let matched = if let Some(sel_asn) = selector
            .strip_prefix("AS")
            .or_else(|| selector.strip_prefix("as"))
            .and_then(|n| n.parse::<u32>().ok())
        {
            asn_num == Some(sel_asn)
        } else if selector.contains('/') {
            parsed_ip.is_some_and(|addr| cidr_contains(selector, addr))
        } else {
            ip.trim() == selector
        };

        if matched {
            return Some(build_verdict(ip_class, Some(format!("override:{note}"))));
        }
    }
    None
}

fn parse_ip_class(raw: &str) -> Option<IpClass> {
    match raw.to_ascii_lowercase().as_str() {
        "tor" => Some(IpClass::Tor),
        "vpn" | "proxy" | "vpn_or_proxy" => Some(IpClass::VpnOrProxy),
        "hosting" | "datacenter" | "cloud" => Some(IpClass::Hosting),
        "cgnat" => Some(IpClass::Cgnat),
        "mobile" => Some(IpClass::Mobile),
        "residential" | "isp" | "residential_or_isp" => Some(IpClass::ResidentialOrIsp),
        "bogon" | "private" | "bogon_or_private" => Some(IpClass::BogonOrPrivate),
        _ => None,
    }
}

/// Pure embedded Stage-0 classifier.
pub fn classify_builtin(ip: &str, asn: Option<&str>) -> IpClassification {
    if let Ok(addr) = ip.trim().parse::<IpAddr>() {
        let v4 = match addr {
            IpAddr::V4(v4) => Some(v4),
            IpAddr::V6(v6) => v6.to_ipv4_mapped(),
        };
        if let Some(v4) = v4 {
            if is_cgnat_ipv4(v4) {
                return build_verdict(IpClass::Cgnat, Some("rfc6598:100.64.0.0/10".into()));
            }
            if v4.is_private() || v4.is_loopback() || v4.is_link_local() || v4.is_unspecified() {
                return build_verdict(
                    IpClass::BogonOrPrivate,
                    Some("ipv4:private_or_loopback".into()),
                );
            }
        } else if let IpAddr::V6(v6) = addr {
            if v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_unicast_link_local()
                || (v6.segments()[0] & 0xfe00) == 0xfc00
            {
                return build_verdict(
                    IpClass::BogonOrPrivate,
                    Some("ipv6:private_or_loopback".into()),
                );
            }
        }
    }

    let Some(asn_raw) = asn.map(str::trim).filter(|s| !s.is_empty()) else {
        return build_verdict(IpClass::Unknown, None);
    };
    let lower = asn_raw.to_ascii_lowercase();
    let asn_num = extract_asn_number(asn_raw);

    if let Some(kw) = TOR_ASN_OR_KEYWORDS.iter().find(|&&k| lower.contains(k)) {
        return build_verdict(IpClass::Tor, Some(format!("tor:{kw}")));
    }

    if let Some(n) = asn_num {
        if VPN_PROXY_ASNS.contains(&n) {
            return build_verdict(IpClass::VpnOrProxy, Some(format!("asn:AS{n}")));
        }
    }
    if let Some(kw) = VPN_PROXY_KEYWORDS.iter().find(|&&k| lower.contains(k)) {
        return build_verdict(IpClass::VpnOrProxy, Some(format!("vpn_kw:{kw}")));
    }

    if let Some(n) = asn_num {
        if HOSTING_ASNS.contains(&n) {
            return build_verdict(IpClass::Hosting, Some(format!("asn:AS{n}")));
        }
    }
    if let Some(kw) = HOSTING_KEYWORDS.iter().find(|&&k| lower.contains(k)) {
        return build_verdict(IpClass::Hosting, Some(format!("hosting_kw:{kw}")));
    }

    if let Some(kw) = MOBILE_KEYWORDS.iter().find(|&&k| lower.contains(k)) {
        return build_verdict(IpClass::Mobile, Some(format!("mobile_kw:{kw}")));
    }

    if asn_num.is_some() || !lower.is_empty() {
        return build_verdict(IpClass::ResidentialOrIsp, Some("isp:default_clean".into()));
    }

    build_verdict(IpClass::Unknown, None)
}

fn build_verdict(ip_class: IpClass, matched_rule: Option<String>) -> IpClassification {
    IpClassification {
        ip_class,
        is_hosting: ip_class == IpClass::Hosting,
        is_cgnat: ip_class.is_shared_carrier_nat(),
        is_anonymizer: matches!(ip_class, IpClass::VpnOrProxy | IpClass::Tor),
        matched_rule,
    }
}

fn is_cgnat_ipv4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 100 && (64..=127).contains(&o[1])
}

fn extract_asn_number(s: &str) -> Option<u32> {
    for tok in s.split(|c: char| !c.is_ascii_alphanumeric()) {
        if let Some(digits) = tok.strip_prefix("AS").or_else(|| tok.strip_prefix("as")) {
            if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
                if let Ok(n) = digits.parse::<u32>() {
                    return Some(n);
                }
            }
        }
    }
    if s.bytes().all(|b| b.is_ascii_digit()) {
        return s.parse::<u32>().ok();
    }
    None
}

fn cidr_contains(cidr: &str, addr: IpAddr) -> bool {
    let Some((net_str, prefix_str)) = cidr.split_once('/') else {
        return false;
    };
    let Ok(prefix) = prefix_str.parse::<u32>() else {
        return false;
    };
    match (net_str.parse::<IpAddr>(), addr) {
        (Ok(IpAddr::V4(net)), IpAddr::V4(ip)) if prefix <= 32 => {
            let mask = if prefix == 0 {
                0
            } else {
                u32::MAX << (32 - prefix)
            };
            (u32::from(net) & mask) == (u32::from(ip) & mask)
        }
        (Ok(IpAddr::V6(net)), IpAddr::V6(ip)) if prefix <= 128 => {
            let mask = if prefix == 0 {
                0
            } else {
                u128::MAX << (128 - prefix)
            };
            (u128::from(net) & mask) == (u128::from(ip) & mask)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_cloud_vpn_tor_cgnat_mobile_and_residential() {
        let aws = classify_builtin("54.239.28.85", Some("AS16509 Amazon.com, Inc."));
        assert_eq!(aws.ip_class, IpClass::Hosting);
        assert!(aws.is_hosting);

        let hetzner = classify_builtin("88.198.1.2", Some("AS24940 Hetzner Online GmbH"));
        assert_eq!(hetzner.ip_class, IpClass::Hosting);

        let mullvad = classify_builtin("185.213.154.1", Some("AS39351 31173 Services AB"));
        assert_eq!(mullvad.ip_class, IpClass::VpnOrProxy);
        assert!(mullvad.is_anonymizer);

        let tor = classify_builtin("185.220.101.1", Some("AS205100 F3 Netze e.V. Tor-Exit"));
        assert_eq!(tor.ip_class, IpClass::Tor);
        assert!(tor.is_anonymizer);

        let cgnat = classify_builtin("100.67.13.78", Some("AS7922 Comcast"));
        assert_eq!(cgnat.ip_class, IpClass::Cgnat);
        assert!(cgnat.is_cgnat);

        let mobile = classify_builtin("172.56.21.9", Some("AS21928 T-Mobile USA, Inc."));
        assert_eq!(mobile.ip_class, IpClass::Mobile);
        assert!(mobile.is_cgnat);

        let isp = classify_builtin("203.0.113.7", Some("AS4804 Microplex Pty Ltd / Optus"));
        assert_eq!(isp.ip_class, IpClass::ResidentialOrIsp);
        assert!(!isp.is_hosting);
        assert!(!isp.is_anonymizer);
    }

    #[test]
    fn custom_tsv_override_file_takes_precedence() {
        let dir = std::env::temp_dir().join(format!("hollow-ip-intel-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("overrides.tsv");
        std::fs::write(
            &file,
            "# custom intel\n198.51.100.0/24\ttor\ttest-tor-net\nAS64512\tvpn\tcustom-vpn\n",
        )
        .unwrap();

        let by_cidr = classify_with_override_file(&file, "198.51.100.42", Some("AS4804 Optus"));
        assert_eq!(by_cidr.ip_class, IpClass::Tor);
        assert_eq!(
            by_cidr.matched_rule.as_deref(),
            Some("override:test-tor-net")
        );

        let by_asn = classify_with_override_file(&file, "203.0.113.9", Some("AS64512 Example"));
        assert_eq!(by_asn.ip_class, IpClass::VpnOrProxy);

        let _ = std::fs::remove_dir_all(&dir);
    }
}

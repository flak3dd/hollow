//! Persistence for Hollow's expanded automation plane (Schema v8):
//!
//! 1. [`VaultStore`] — `SecretBox`-sealed site credentials & RFC 6238 TOTP seeds
//!    with strict `scheme://host[:port]` origin pinning (`A2`).
//! 2. [`ScopedTokenStore`] — SHA-256 hashed revocable bearer tokens (`hlw_tok_...`)
//!    with profile ACLs, capability flags, rate limits, and optional expiry.
//! 3. [`TaskJournalStore`] — SQLite-durable task records + two-phase step journals
//!    (`intent_logged` → `completed` | `failed`) + Cold-Wake crash reconciliation.
//! 4. [`PlaybookStore`] — Hybrid deterministic + `agent_step` workflows with
//!    quarantined selector self-healing (`pending_heals_json`, `A4`).
//! 5. [`BatchStore`] — Multi-profile fleet batch runs with idempotency keys and
//!    partition status persistence.

use hollow_core::ProfileId;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::crypto::SecretBox;
use crate::StoreError;

// ---------------------------------------------------------------------------
// Pure-Rust FIPS 180-4 SHA-256 & RFC 6238 TOTP (zero external dependencies)
// ---------------------------------------------------------------------------

/// Computes lowercase hex SHA-256 of `data` (FIPS 180-4).
pub fn sha256_hex(data: &[u8]) -> String {
    let digest = sha256_bytes(data);
    let mut out = String::with_capacity(64);
    const HEX: &[u8; 16] = b"0123456789abcdef";
    for b in digest {
        out.push(char::from(HEX[usize::from(b >> 4)]));
        out.push(char::from(HEX[usize::from(b & 0x0f)]));
    }
    out
}

pub fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(data.len() + 72);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (i, word) in chunk.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..(i + 1) * 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

fn sha1_bytes(data: &[u8]) -> [u8; 20] {
    let mut h0: u32 = 0x67452301;
    let mut h1: u32 = 0xefcdab89;
    let mut h2: u32 = 0x98badcfe;
    let mut h3: u32 = 0x10325476;
    let mut h4: u32 = 0xc3d2e1f0;

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(data.len() + 72);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.chunks_exact(64) {
        let mut w = [0u32; 80];
        for (i, word) in chunk.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }

        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5a827999u32),
                20..=39 => (b ^ c ^ d, 0x6ed9eba1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8f1bbcdcu32),
                _ => (b ^ c ^ d, 0xca62c1d6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }

    let mut out = [0u8; 20];
    for (idx, word) in [h0, h1, h2, h3, h4].into_iter().enumerate() {
        out[idx * 4..(idx + 1) * 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

fn hmac_sha1(key: &[u8], message: &[u8]) -> [u8; 20] {
    let mut k_block = [0u8; 64];
    if key.len() > 64 {
        let hashed = sha1_bytes(key);
        k_block[..20].copy_from_slice(&hashed);
    } else {
        k_block[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for i in 0..64 {
        ipad[i] ^= k_block[i];
        opad[i] ^= k_block[i];
    }
    let mut inner = Vec::with_capacity(64 + message.len());
    inner.extend_from_slice(&ipad);
    inner.extend_from_slice(message);
    let inner_hash = sha1_bytes(&inner);

    let mut outer = Vec::with_capacity(84);
    outer.extend_from_slice(&opad);
    outer.extend_from_slice(&inner_hash);
    sha1_bytes(&outer)
}

/// Decodes a Base32 secret (or `otpauth://totp/...?secret=BASE32` URI).
pub fn decode_totp_secret(raw: &str) -> Result<Vec<u8>, String> {
    let trimmed = raw.trim();
    let candidate = if trimmed.to_ascii_lowercase().starts_with("otpauth://") {
        let query = trimmed
            .split_once('?')
            .map(|(_, q)| q)
            .ok_or_else(|| "otpauth URI has no query string".to_string())?;
        query
            .split('&')
            .find_map(|kv| {
                let (k, v) = kv.split_once('=')?;
                k.eq_ignore_ascii_case("secret").then_some(v)
            })
            .ok_or_else(|| "otpauth URI has no secret= parameter".to_string())?
    } else {
        trimmed
    };

    let mut out = Vec::new();
    let mut buf: u32 = 0;
    let mut bits: u8 = 0;
    for ch in candidate.chars() {
        if ch == '=' || ch == ' ' || ch == '-' {
            continue;
        }
        let val: u32 = match ch.to_ascii_uppercase() {
            'A'..='Z' => (ch.to_ascii_uppercase() as u8 - b'A') as u32,
            '2'..='7' => (ch as u8 - b'2' + 26) as u32,
            _ => return Err(format!("invalid Base32 character {ch:?} in TOTP secret")),
        };
        buf = (buf << 5) | val;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xff) as u8);
        }
    }
    if out.is_empty() {
        return Err("TOTP secret decoded to 0 bytes".into());
    }
    Ok(out)
}

/// Generates a 6-digit RFC 6238 TOTP code for `unix_secs` (30-second step).
pub fn generate_totp_at(raw_secret: &str, unix_secs: u64) -> Result<String, String> {
    let key = decode_totp_secret(raw_secret)?;
    Ok(totp_from_key_bytes(&key, unix_secs, 30, 6))
}

pub fn totp_from_key_bytes(key: &[u8], unix_secs: u64, period: u64, digits: u32) -> String {
    let counter = unix_secs / period.max(1);
    let mac = hmac_sha1(key, &counter.to_be_bytes());
    let offset = (mac[19] & 0x0f) as usize;
    let binary = ((u32::from(mac[offset] & 0x7f)) << 24)
        | (u32::from(mac[offset + 1]) << 16)
        | (u32::from(mac[offset + 2]) << 8)
        | u32::from(mac[offset + 3]);
    let modulo = 10u32.pow(digits.clamp(6, 8));
    let code = binary % modulo;
    format!("{code:0width$}", width = digits.clamp(6, 8) as usize)
}

// ---------------------------------------------------------------------------
// Origin normalization & strict origin pinning (Decision A2)
// ---------------------------------------------------------------------------

/// Normalizes an origin to strict `scheme://host[:port]` (default ports `:443`
/// for `https` and `:80` for `http` are stripped so `https://example.com:443`
/// and `https://example.com` canonicalize identically).
///
/// Non-HTTPS origins are rejected unless they target loopback (`127.0.0.1`,
/// `localhost`, `[::1]`) for local test harnesses.
pub fn normalize_strict_origin(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    let Some((scheme_raw, rest)) = trimmed.split_once("://") else {
        return Err(format!("origin {raw:?} must include scheme://host"));
    };
    let scheme = scheme_raw.to_ascii_lowercase();
    if scheme != "https" && scheme != "http" {
        return Err(format!(
            "origin {raw:?} must use https:// (or loopback http://)"
        ));
    }
    let authority = rest.split(&['/', '?', '#'][..]).next().unwrap_or("").trim();
    if authority.is_empty() || authority.contains('@') {
        return Err(format!(
            "origin {raw:?} must have a bare host[:port] authority"
        ));
    }

    let (host, port_opt): (String, Option<u16>) =
        if let Some(after_bracket) = authority.strip_prefix('[') {
            let Some((ipv6, tail)) = after_bracket.split_once(']') else {
                return Err(format!("malformed IPv6 origin {raw:?}"));
            };
            let port = if let Some(p_str) = tail.strip_prefix(':') {
                Some(
                    p_str
                        .parse::<u16>()
                        .map_err(|_| format!("invalid port in origin {raw:?}"))?,
                )
            } else if tail.is_empty() {
                None
            } else {
                return Err(format!("unexpected trailing characters in origin {raw:?}"));
            };
            (format!("[{}]", ipv6.to_ascii_lowercase()), port)
        } else if let Some((h, p_str)) = authority.rsplit_once(':') {
            let p = p_str
                .parse::<u16>()
                .map_err(|_| format!("invalid port in origin {raw:?}"))?;
            (h.trim_end_matches('.').to_ascii_lowercase(), Some(p))
        } else {
            (authority.trim_end_matches('.').to_ascii_lowercase(), None)
        };

    if host.is_empty() {
        return Err(format!("empty host in origin {raw:?}"));
    }

    let is_loopback = matches!(host.as_str(), "127.0.0.1" | "localhost" | "[::1]");
    if scheme == "http" && !is_loopback {
        return Err(format!(
            "vault origin {raw:?} must use https:// (http:// is permitted only on loopback)"
        ));
    }

    let default_port = match scheme.as_str() {
        "https" => Some(443),
        "http" => Some(80),
        _ => None,
    };
    match port_opt {
        Some(p) if Some(p) != default_port => Ok(format!("{scheme}://{host}:{p}")),
        _ => Ok(format!("{scheme}://{host}")),
    }
}

// ---------------------------------------------------------------------------
// 1. SecretBox Vault Store
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SealedVaultMaterial {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub totp_secret: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_token: Option<String>,
}

impl Drop for SealedVaultMaterial {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        if let Some(ref mut s) = self.username {
            s.zeroize();
        }
        if let Some(ref mut s) = self.password {
            s.zeroize();
        }
        if let Some(ref mut s) = self.totp_secret {
            s.zeroize();
        }
        if let Some(ref mut s) = self.api_token {
            s.zeroize();
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultSecretRecord {
    pub id: String,
    pub alias: String,
    pub primary_origin: String,
    pub allowed_origins: Vec<String>,
    pub profile_id: Option<ProfileId>,
    pub allow_non_password_input: bool,
    pub has_username: bool,
    pub has_password: bool,
    pub has_totp: bool,
    pub has_token: bool,
    pub created_at: String,
    pub updated_at: String,
}

impl VaultSecretRecord {
    /// Checks whether `candidate_url_or_origin` matches `primary_origin` or an
    /// explicit `allowed_origins` entry under strict `scheme://host[:port]` rules.
    pub fn permits_origin(&self, candidate_url_or_origin: &str) -> bool {
        let Ok(candidate) = normalize_strict_origin(candidate_url_or_origin) else {
            return false;
        };
        if candidate == self.primary_origin {
            return true;
        }
        self.allowed_origins.iter().any(|o| o == &candidate)
    }
}

pub struct VaultStore<'a> {
    conn: &'a Connection,
    secrets: &'a SecretBox,
}

impl<'a> VaultStore<'a> {
    pub fn new(conn: &'a Connection, secrets: &'a SecretBox) -> Self {
        Self { conn, secrets }
    }

    fn aad(id: &str) -> String {
        format!("vault:{id}")
    }

    #[allow(clippy::too_many_arguments)]
    pub fn upsert(
        &self,
        id: &str,
        alias: &str,
        primary_origin: &str,
        allowed_origins: &[String],
        profile_id: Option<ProfileId>,
        allow_non_password_input: bool,
        material: &SealedVaultMaterial,
    ) -> Result<VaultSecretRecord, StoreError> {
        let alias = validate_vault_alias(alias).map_err(StoreError::Validation)?;
        let primary_origin =
            normalize_strict_origin(primary_origin).map_err(StoreError::Validation)?;
        let mut normalized_allowed = Vec::with_capacity(allowed_origins.len());
        for orig in allowed_origins {
            let norm = normalize_strict_origin(orig).map_err(StoreError::Validation)?;
            if norm != primary_origin && !normalized_allowed.contains(&norm) {
                normalized_allowed.push(norm);
            }
        }
        if let Some(ref totp) = material.totp_secret {
            decode_totp_secret(totp).map_err(StoreError::Validation)?;
        }

        let payload_json = serde_json::to_string(material).map_err(|e| StoreError::CorruptRow {
            id: id.into(),
            message: e.to_string(),
        })?;
        let sealed = self.secrets.seal(&Self::aad(id), &payload_json)?;
        let allowed_json =
            serde_json::to_string(&normalized_allowed).unwrap_or_else(|_| "[]".into());
        let now = now_rfc3339();
        let pid_str = profile_id.map(|p| p.to_string());

        let existing_created: Option<String> = self
            .conn
            .query_row(
                "SELECT created_at FROM vault_secrets WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()?;
        let created_at = existing_created.unwrap_or_else(|| now.clone());

        self.conn.execute(
            "INSERT INTO vault_secrets (
                id, alias, primary_origin, allowed_origins, profile_id,
                allow_non_password_input, sealed_payload, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET
                alias = excluded.alias,
                primary_origin = excluded.primary_origin,
                allowed_origins = excluded.allowed_origins,
                profile_id = excluded.profile_id,
                allow_non_password_input = excluded.allow_non_password_input,
                sealed_payload = excluded.sealed_payload,
                updated_at = excluded.updated_at",
            params![
                id,
                alias,
                primary_origin,
                allowed_json,
                pid_str,
                i32::from(allow_non_password_input),
                sealed,
                created_at,
                now,
            ],
        )?;

        Ok(VaultSecretRecord {
            id: id.to_string(),
            alias,
            primary_origin,
            allowed_origins: normalized_allowed,
            profile_id,
            allow_non_password_input,
            has_username: material.username.as_deref().is_some_and(|s| !s.is_empty()),
            has_password: material.password.as_deref().is_some_and(|s| !s.is_empty()),
            has_totp: material
                .totp_secret
                .as_deref()
                .is_some_and(|s| !s.is_empty()),
            has_token: material.api_token.as_deref().is_some_and(|s| !s.is_empty()),
            created_at,
            updated_at: now,
        })
    }

    pub fn list(&self) -> Result<Vec<VaultSecretRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, alias, primary_origin, allowed_origins, profile_id,
                    allow_non_password_input, sealed_payload, created_at, updated_at
             FROM vault_secrets ORDER BY alias ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, i32>(5)? != 0,
                r.get::<_, String>(6)?,
                r.get::<_, String>(7)?,
                r.get::<_, String>(8)?,
            ))
        })?;

        let mut out = Vec::new();
        for row in rows {
            let (
                id,
                alias,
                primary,
                allowed_raw,
                pid_raw,
                allow_non_pw,
                sealed,
                created_at,
                updated_at,
            ) = row?;
            let material = self.open_material(&id, &sealed)?;
            let allowed_origins: Vec<String> =
                serde_json::from_str(&allowed_raw).unwrap_or_default();
            let profile_id = pid_raw
                .and_then(|s| Uuid::parse_str(&s).ok())
                .map(ProfileId::from_uuid);
            out.push(VaultSecretRecord {
                id,
                alias,
                primary_origin: primary,
                allowed_origins,
                profile_id,
                allow_non_password_input: allow_non_pw,
                has_username: material.username.as_deref().is_some_and(|s| !s.is_empty()),
                has_password: material.password.as_deref().is_some_and(|s| !s.is_empty()),
                has_totp: material
                    .totp_secret
                    .as_deref()
                    .is_some_and(|s| !s.is_empty()),
                has_token: material.api_token.as_deref().is_some_and(|s| !s.is_empty()),
                created_at,
                updated_at,
            });
        }
        Ok(out)
    }

    pub fn get_by_id(
        &self,
        id: &str,
    ) -> Result<(VaultSecretRecord, SealedVaultMaterial), StoreError> {
        let row = self
            .conn
            .query_row(
                "SELECT id, alias, primary_origin, allowed_origins, profile_id,
                        allow_non_password_input, sealed_payload, created_at, updated_at
                 FROM vault_secrets WHERE id = ?1",
                [id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, Option<String>>(4)?,
                        r.get::<_, i32>(5)? != 0,
                        r.get::<_, String>(6)?,
                        r.get::<_, String>(7)?,
                        r.get::<_, String>(8)?,
                    ))
                },
            )
            .optional()?
            .ok_or_else(|| StoreError::RowNotFound(id.to_string()))?;

        self.decode_row(row)
    }

    pub fn get_by_alias(
        &self,
        alias: &str,
    ) -> Result<(VaultSecretRecord, SealedVaultMaterial), StoreError> {
        let row = self
            .conn
            .query_row(
                "SELECT id, alias, primary_origin, allowed_origins, profile_id,
                        allow_non_password_input, sealed_payload, created_at, updated_at
                 FROM vault_secrets WHERE alias = ?1",
                [alias.trim()],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, Option<String>>(4)?,
                        r.get::<_, i32>(5)? != 0,
                        r.get::<_, String>(6)?,
                        r.get::<_, String>(7)?,
                        r.get::<_, String>(8)?,
                    ))
                },
            )
            .optional()?
            .ok_or_else(|| StoreError::RowNotFound(alias.to_string()))?;

        self.decode_row(row)
    }

    pub fn delete(&self, id: &str) -> Result<(), StoreError> {
        let changed = self
            .conn
            .execute("DELETE FROM vault_secrets WHERE id = ?1", [id])?;
        if changed == 0 {
            return Err(StoreError::RowNotFound(id.to_string()));
        }
        Ok(())
    }

    fn open_material(&self, id: &str, sealed: &str) -> Result<SealedVaultMaterial, StoreError> {
        let plain = self.secrets.open(&Self::aad(id), sealed)?;
        serde_json::from_str(&plain).map_err(|e| StoreError::CorruptRow {
            id: id.to_string(),
            message: e.to_string(),
        })
    }

    #[allow(clippy::type_complexity)]
    fn decode_row(
        &self,
        row: (
            String,
            String,
            String,
            String,
            Option<String>,
            bool,
            String,
            String,
            String,
        ),
    ) -> Result<(VaultSecretRecord, SealedVaultMaterial), StoreError> {
        let (
            id,
            alias,
            primary,
            allowed_raw,
            pid_raw,
            allow_non_pw,
            sealed,
            created_at,
            updated_at,
        ) = row;
        let material = self.open_material(&id, &sealed)?;
        let allowed_origins: Vec<String> = serde_json::from_str(&allowed_raw).unwrap_or_default();
        let profile_id = pid_raw
            .and_then(|s| Uuid::parse_str(&s).ok())
            .map(ProfileId::from_uuid);
        let rec = VaultSecretRecord {
            id,
            alias,
            primary_origin: primary,
            allowed_origins,
            profile_id,
            allow_non_password_input: allow_non_pw,
            has_username: material.username.as_deref().is_some_and(|s| !s.is_empty()),
            has_password: material.password.as_deref().is_some_and(|s| !s.is_empty()),
            has_totp: material
                .totp_secret
                .as_deref()
                .is_some_and(|s| !s.is_empty()),
            has_token: material.api_token.as_deref().is_some_and(|s| !s.is_empty()),
            created_at,
            updated_at,
        };
        Ok((rec, material))
    }
}

pub fn validate_vault_alias(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return Err("vault alias must be 1..=64 characters".into());
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        return Err("vault alias may contain only ASCII letters, digits, '-' and '_'".into());
    }
    Ok(trimmed.to_string())
}

// ---------------------------------------------------------------------------
// 2. Scoped Automation Tokens
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenCapabilities {
    #[serde(default = "default_true")]
    pub observe: bool,
    #[serde(default = "default_true")]
    pub session_act: bool,
    #[serde(default = "default_true")]
    pub run_tasks: bool,
    #[serde(default = "default_true")]
    pub run_playbooks: bool,
    #[serde(default)]
    pub run_batches: bool,
    #[serde(default)]
    pub manage_profiles: bool,
    #[serde(default)]
    pub delete_profiles: bool,
    #[serde(default)]
    pub manage_proxies: bool,
    #[serde(default = "default_true")]
    pub manage_cookies: bool,
    #[serde(default)]
    pub manage_vault: bool,
    #[serde(default = "default_true")]
    pub fingerprint: bool,
    #[serde(default)]
    pub appearance: bool,
}

fn default_true() -> bool {
    true
}

impl Default for TokenCapabilities {
    fn default() -> Self {
        Self {
            observe: true,
            session_act: true,
            run_tasks: true,
            run_playbooks: true,
            run_batches: false,
            manage_profiles: false,
            delete_profiles: false,
            manage_proxies: false,
            manage_cookies: true,
            manage_vault: false,
            fingerprint: true,
            appearance: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScopedTokenRecord {
    pub id: String,
    pub name: String,
    pub token_prefix: String,
    pub allowed_profiles: Vec<ProfileId>,
    pub capabilities: TokenCapabilities,
    pub rate_limit_per_min: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<String>,
}

pub struct ScopedTokenStore<'a> {
    conn: &'a Connection,
}

impl<'a> ScopedTokenStore<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn insert(
        &self,
        id: &str,
        name: &str,
        raw_token: &str,
        allowed_profiles: &[ProfileId],
        capabilities: &TokenCapabilities,
        rate_limit_per_min: u32,
        expires_at: Option<&str>,
    ) -> Result<ScopedTokenRecord, StoreError> {
        let trimmed_name = name.trim();
        if trimmed_name.is_empty() || trimmed_name.len() > 128 {
            return Err(StoreError::Validation(
                "token name must be 1..=128 characters".into(),
            ));
        }
        let token_prefix: String = raw_token.chars().take(16).collect();
        let token_hash = sha256_hex(raw_token.as_bytes());
        let profiles_json = serde_json::to_string(
            &allowed_profiles
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
        )
        .unwrap_or_else(|_| "[]".into());
        let caps_json = serde_json::to_string(capabilities).unwrap_or_else(|_| "{}".into());
        let rate = rate_limit_per_min.clamp(1, 10_000);
        let now = now_rfc3339();

        self.conn.execute(
            "INSERT INTO scoped_tokens (
                id, name, token_prefix, token_sha256, allowed_profiles,
                capabilities, rate_limit_per_min, expires_at, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                id,
                trimmed_name,
                token_prefix,
                token_hash,
                profiles_json,
                caps_json,
                i64::from(rate),
                expires_at,
                now,
            ],
        )?;

        Ok(ScopedTokenRecord {
            id: id.to_string(),
            name: trimmed_name.to_string(),
            token_prefix,
            allowed_profiles: allowed_profiles.to_vec(),
            capabilities: capabilities.clone(),
            rate_limit_per_min: rate,
            expires_at: expires_at.map(str::to_string),
            created_at: now,
            last_used_at: None,
        })
    }

    pub fn list(&self) -> Result<Vec<ScopedTokenRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, token_prefix, allowed_profiles, capabilities,
                    rate_limit_per_min, expires_at, created_at, last_used_at
             FROM scoped_tokens ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map([], Self::map_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn verify_and_touch(
        &self,
        raw_token: &str,
    ) -> Result<Option<ScopedTokenRecord>, StoreError> {
        let hash = sha256_hex(raw_token.as_bytes());
        let rec = self
            .conn
            .query_row(
                "SELECT id, name, token_prefix, allowed_profiles, capabilities,
                        rate_limit_per_min, expires_at, created_at, last_used_at
                 FROM scoped_tokens WHERE token_sha256 = ?1",
                [hash],
                Self::map_row,
            )
            .optional()?;
        let Some(mut rec) = rec else {
            return Ok(None);
        };
        if let Some(ref exp_str) = rec.expires_at {
            if let Ok(exp) =
                OffsetDateTime::parse(exp_str, &time::format_description::well_known::Rfc3339)
            {
                if exp <= OffsetDateTime::now_utc() {
                    return Ok(None);
                }
            }
        }
        let now = now_rfc3339();
        let _ = self.conn.execute(
            "UPDATE scoped_tokens SET last_used_at = ?1 WHERE id = ?2",
            params![now, rec.id],
        );
        rec.last_used_at = Some(now);
        Ok(Some(rec))
    }

    pub fn get_active_by_id(&self, id: &str) -> Result<Option<ScopedTokenRecord>, StoreError> {
        let rec = self
            .conn
            .query_row(
                "SELECT id, name, token_prefix, allowed_profiles, capabilities,
                        rate_limit_per_min, expires_at, created_at, last_used_at
                 FROM scoped_tokens WHERE id = ?1",
                [id],
                Self::map_row,
            )
            .optional()?;
        let Some(rec) = rec else {
            return Ok(None);
        };
        if let Some(ref exp_str) = rec.expires_at {
            if let Ok(exp) =
                OffsetDateTime::parse(exp_str, &time::format_description::well_known::Rfc3339)
            {
                if exp <= OffsetDateTime::now_utc() {
                    return Ok(None);
                }
            }
        }
        Ok(Some(rec))
    }

    pub fn revoke(&self, id: &str) -> Result<(), StoreError> {
        let _ = self.conn.execute(
            "UPDATE companion_devices SET revoked = 1 WHERE token_id = ?1",
            [id],
        );
        let n = self
            .conn
            .execute("DELETE FROM scoped_tokens WHERE id = ?1", [id])?;
        if n == 0 {
            return Err(StoreError::RowNotFound(id.to_string()));
        }
        Ok(())
    }

    fn map_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ScopedTokenRecord> {
        let profiles_raw: String = r.get(3)?;
        let caps_raw: String = r.get(4)?;
        let allowed_profiles = serde_json::from_str::<Vec<String>>(&profiles_raw)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|s| Uuid::parse_str(&s).ok().map(ProfileId::from_uuid))
            .collect();
        let capabilities = serde_json::from_str(&caps_raw).unwrap_or_default();
        Ok(ScopedTokenRecord {
            id: r.get(0)?,
            name: r.get(1)?,
            token_prefix: r.get(2)?,
            allowed_profiles,
            capabilities,
            rate_limit_per_min: r.get::<_, i64>(5)?.max(1) as u32,
            expires_at: r.get(6)?,
            created_at: r.get(7)?,
            last_used_at: r.get(8)?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompanionDeviceRow {
    pub device_id: String,
    pub token_id: String,
    pub name: String,
    pub created_at: String,
    pub revoked: bool,
}

pub struct CompanionMailboxStore<'a> {
    conn: &'a Connection,
}

impl<'a> CompanionMailboxStore<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    pub fn register_device(
        &self,
        device_id: &str,
        token_id: &str,
        name: &str,
    ) -> Result<CompanionDeviceRow, StoreError> {
        let now = now_rfc3339();
        self.conn.execute(
            "INSERT INTO companion_devices (device_id, token_id, name, created_at, revoked)
             VALUES (?1, ?2, ?3, ?4, 0)
             ON CONFLICT(device_id) DO UPDATE SET
                 token_id = excluded.token_id,
                 name = excluded.name,
                 revoked = 0",
            params![device_id, token_id, name.trim(), now],
        )?;
        Ok(CompanionDeviceRow {
            device_id: device_id.to_string(),
            token_id: token_id.to_string(),
            name: name.trim().to_string(),
            created_at: now,
            revoked: false,
        })
    }

    pub fn list_devices(&self) -> Result<Vec<CompanionDeviceRow>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT device_id, token_id, name, created_at, revoked
             FROM companion_devices ORDER BY created_at ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(CompanionDeviceRow {
                device_id: r.get(0)?,
                token_id: r.get(1)?,
                name: r.get(2)?,
                created_at: r.get(3)?,
                revoked: r.get::<_, i64>(4)? != 0,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn get_cursor(&self, device_id: &str) -> Result<Option<i64>, StoreError> {
        self.conn
            .query_row(
                "SELECT cursor FROM mailbox_cursors WHERE device_id = ?1",
                [device_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(StoreError::from)
    }

    pub fn set_cursor(&self, device_id: &str, cursor: i64) -> Result<(), StoreError> {
        let now = now_rfc3339();
        self.conn.execute(
            "INSERT INTO mailbox_cursors (device_id, cursor, updated_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(device_id) DO UPDATE SET
                 cursor = excluded.cursor,
                 updated_at = excluded.updated_at",
            params![device_id, cursor, now],
        )?;
        Ok(())
    }

    pub fn lookup_done(&self, action_id: &str) -> Result<Option<u16>, StoreError> {
        let status: Option<i64> = self
            .conn
            .query_row(
                "SELECT http_status FROM mailbox_done WHERE action_id = ?1",
                [action_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(status.map(|v| v.clamp(100, 599) as u16))
    }

    pub fn record_done(
        &self,
        action_id: &str,
        device_id: &str,
        http_status: u16,
    ) -> Result<(), StoreError> {
        let now = now_rfc3339();
        self.conn.execute(
            "INSERT INTO mailbox_done (action_id, device_id, http_status, done_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(action_id) DO UPDATE SET
                 http_status = excluded.http_status,
                 done_at = excluded.done_at",
            params![action_id, device_id, i64::from(http_status), now],
        )?;
        Ok(())
    }

    pub fn prune_done_older_than(&self, cutoff_rfc3339: &str) -> Result<(), StoreError> {
        self.conn.execute(
            "DELETE FROM mailbox_done WHERE done_at < ?1",
            [cutoff_rfc3339],
        )?;
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// 3. Durable Task & Two-Phase Step Journal Store
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredTaskRow {
    pub id: String,
    pub profile_id: ProfileId,
    pub batch_id: Option<String>,
    pub playbook_id: Option<String>,
    pub idempotency_key: Option<String>,
    pub state: String,
    pub task: String,
    pub spec_json: String,
    pub closure_tier: String,
    pub human_gate_json: Option<String>,
    pub proof_results_json: String,
    pub result: Option<String>,
    pub error: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredStepRow {
    pub task_id: String,
    pub step_index: u32,
    /// `intent_logged` | `completed` | `failed`
    pub phase: String,
    pub action_json: String,
    pub outcome: String,
    pub url_before: Option<String>,
    pub url_after: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    /// Plain-language label for the UI (optional, v16+).
    #[serde(default)]
    pub label: Option<String>,
    /// Screenshot filename under the task artifact directory (optional, v16+).
    #[serde(default)]
    pub screenshot: Option<String>,
    #[serde(default)]
    pub elapsed_ms: Option<i64>,
}

/// What [`TaskJournalStore::scrub_history`] found (and, unless a dry run, fixed).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryScrubReport {
    pub dry_run: bool,
    pub secrets_checked: usize,
    pub task_rows_scanned: usize,
    pub task_rows_changed: usize,
    pub step_rows_scanned: usize,
    pub step_rows_changed: usize,
}

pub struct TaskJournalStore<'a> {
    conn: &'a Connection,
}

impl<'a> TaskJournalStore<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    /// Replaces every occurrence of each of `values` with `marker` in stored
    /// task history: `automation_tasks` (task, spec_json, result, error) and
    /// `automation_steps` (action_json, outcome, url_before, url_after).
    pub fn scrub_history(
        &self,
        values: &[String],
        marker: &str,
        min_len: usize,
        dry_run: bool,
    ) -> Result<HistoryScrubReport, StoreError> {
        let mut vals: Vec<&String> = values
            .iter()
            .filter(|v| v.chars().count() >= min_len)
            .collect();
        vals.sort_by_key(|v| std::cmp::Reverse(v.len()));
        vals.dedup();
        let scrub = |t: &str| -> String {
            let mut out = t.to_string();
            for v in &vals {
                if out.contains(v.as_str()) {
                    out = out.replace(v.as_str(), marker);
                }
            }
            out
        };
        let mut report = HistoryScrubReport {
            dry_run,
            secrets_checked: vals.len(),
            ..Default::default()
        };
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut stmt =
                tx.prepare("SELECT id, task, spec_json, result, error FROM automation_tasks")?;
            #[allow(clippy::type_complexity)]
            let rows: Vec<(String, String, String, Option<String>, Option<String>)> = stmt
                .query_map([], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
                })?
                .collect::<Result<_, _>>()?;
            report.task_rows_scanned = rows.len();
            for (id, task, spec, result, error) in rows {
                let (t2, s2) = (scrub(&task), scrub(&spec));
                let r2 = result.as_deref().map(&scrub);
                let e2 = error.as_deref().map(&scrub);
                if t2 != task || s2 != spec || r2 != result || e2 != error {
                    report.task_rows_changed += 1;
                    if !dry_run {
                        tx.execute(
                            "UPDATE automation_tasks SET task = ?1, spec_json = ?2, result = ?3, error = ?4 WHERE id = ?5",
                            params![t2, s2, r2, e2, id],
                        )?;
                    }
                }
            }
        }
        {
            let mut stmt = tx.prepare(
                "SELECT task_id, step_index, action_json, outcome, url_before, url_after FROM automation_steps",
            )?;
            #[allow(clippy::type_complexity)]
            let rows: Vec<(
                String,
                i64,
                String,
                String,
                Option<String>,
                Option<String>,
            )> = stmt
                .query_map([], |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                    ))
                })?
                .collect::<Result<_, _>>()?;
            report.step_rows_scanned = rows.len();
            for (tid, idx, action, outcome, ub, ua) in rows {
                let (a2, o2) = (scrub(&action), scrub(&outcome));
                let ub2 = ub.as_deref().map(&scrub);
                let ua2 = ua.as_deref().map(&scrub);
                if a2 != action || o2 != outcome || ub2 != ub || ua2 != ua {
                    report.step_rows_changed += 1;
                    if !dry_run {
                        tx.execute(
                            "UPDATE automation_steps SET action_json = ?1, outcome = ?2, url_before = ?3, url_after = ?4 WHERE task_id = ?5 AND step_index = ?6",
                            params![a2, o2, ub2, ua2, tid, idx],
                        )?;
                    }
                }
            }
        }
        if dry_run {
            tx.rollback()?;
        } else {
            tx.commit()?;
        }
        Ok(report)
    }

    pub fn get_by_idempotency_key(&self, key: &str) -> Result<Option<StoredTaskRow>, StoreError> {
        self.conn
            .query_row(
                "SELECT id, profile_id, batch_id, playbook_id, idempotency_key, state, task,
                        spec_json, closure_tier, human_gate_json, proof_results_json,
                        result, error, created_at, updated_at
                 FROM automation_tasks WHERE idempotency_key = ?1",
                [key],
                Self::map_task,
            )
            .optional()
            .map_err(StoreError::from)
    }

    pub fn upsert_task(&self, row: &StoredTaskRow) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO automation_tasks (
                id, profile_id, batch_id, playbook_id, idempotency_key, state, task,
                spec_json, closure_tier, human_gate_json, proof_results_json,
                result, error, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
             ON CONFLICT(id) DO UPDATE SET
                state = excluded.state,
                human_gate_json = excluded.human_gate_json,
                proof_results_json = excluded.proof_results_json,
                result = excluded.result,
                error = excluded.error,
                updated_at = excluded.updated_at",
            params![
                row.id,
                row.profile_id.to_string(),
                row.batch_id,
                row.playbook_id,
                row.idempotency_key,
                row.state,
                row.task,
                row.spec_json,
                row.closure_tier,
                row.human_gate_json,
                row.proof_results_json,
                row.result,
                row.error,
                row.created_at,
                row.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn get_task(&self, id: &str) -> Result<Option<StoredTaskRow>, StoreError> {
        self.conn
            .query_row(
                "SELECT id, profile_id, batch_id, playbook_id, idempotency_key, state, task,
                        spec_json, closure_tier, human_gate_json, proof_results_json,
                        result, error, created_at, updated_at
                 FROM automation_tasks WHERE id = ?1",
                [id],
                Self::map_task,
            )
            .optional()
            .map_err(StoreError::from)
    }

    pub fn list_tasks(&self, limit: usize) -> Result<Vec<StoredTaskRow>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, profile_id, batch_id, playbook_id, idempotency_key, state, task,
                    spec_json, closure_tier, human_gate_json, proof_results_json,
                    result, error, created_at, updated_at
             FROM automation_tasks ORDER BY created_at DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit as i64], Self::map_task)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn log_step_intent(
        &self,
        task_id: &str,
        step_index: u32,
        action_json: &str,
        url_before: Option<&str>,
    ) -> Result<(), StoreError> {
        let now = now_rfc3339();
        self.conn.execute(
            "INSERT INTO automation_steps (
                task_id, step_index, phase, action_json, outcome, url_before, created_at, updated_at
             ) VALUES (?1, ?2, 'intent_logged', ?3, '', ?4, ?5, ?6)
             ON CONFLICT(task_id, step_index) DO UPDATE SET
                phase = 'intent_logged',
                action_json = excluded.action_json,
                url_before = excluded.url_before,
                updated_at = excluded.updated_at",
            params![task_id, step_index, action_json, url_before, now, now],
        )?;
        Ok(())
    }

    pub fn complete_step(
        &self,
        task_id: &str,
        step_index: u32,
        phase: &str,
        outcome: &str,
        url_after: Option<&str>,
    ) -> Result<(), StoreError> {
        let now = now_rfc3339();
        self.conn.execute(
            "UPDATE automation_steps
             SET phase = ?1, outcome = ?2, url_after = ?3, updated_at = ?4
             WHERE task_id = ?5 AND step_index = ?6",
            params![phase, outcome, url_after, now, task_id, step_index],
        )?;
        Ok(())
    }

    /// Attaches presentation metadata to a step (plain label, screenshot file, timing).
    pub fn complete_step_meta(
        &self,
        task_id: &str,
        step_index: u32,
        label: Option<&str>,
        screenshot: Option<&str>,
        elapsed_ms: Option<i64>,
    ) -> Result<(), StoreError> {
        let now = now_rfc3339();
        self.conn.execute(
            "UPDATE automation_steps
             SET label = COALESCE(?1, label),
                 screenshot = COALESCE(?2, screenshot),
                 elapsed_ms = COALESCE(?3, elapsed_ms),
                 updated_at = ?4
             WHERE task_id = ?5 AND step_index = ?6",
            params![label, screenshot, elapsed_ms, now, task_id, step_index],
        )?;
        Ok(())
    }

    pub fn list_steps(&self, task_id: &str) -> Result<Vec<StoredStepRow>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT task_id, step_index, phase, action_json, outcome, url_before, url_after, created_at, updated_at,
                    label, screenshot, elapsed_ms
             FROM automation_steps WHERE task_id = ?1 ORDER BY step_index ASC",
        )?;
        let rows = stmt.query_map([task_id], |r| {
            Ok(StoredStepRow {
                task_id: r.get(0)?,
                step_index: r.get::<_, i64>(1)?.max(0) as u32,
                phase: r.get(2)?,
                action_json: r.get(3)?,
                outcome: r.get(4)?,
                url_before: r.get(5)?,
                url_after: r.get(6)?,
                created_at: r.get(7)?,
                updated_at: r.get(8)?,
                label: r.get(9)?,
                screenshot: r.get(10)?,
                elapsed_ms: r.get(11)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Bumps `updated_at` on the named tasks that are still live.
    pub fn heartbeat_tasks(&self, ids: &[String]) -> Result<usize, StoreError> {
        let now = now_rfc3339();
        let mut n = 0;
        for id in ids {
            n += self.conn.execute(
                "UPDATE automation_tasks SET updated_at = ?1
                 WHERE id = ?2 AND state IN ('queued', 'launching', 'running', 'verifying', 'awaiting_human')",
                params![now, id],
            )?;
        }
        Ok(n)
    }

    /// Cold-Wake reconciliation (`reliable-autonomy` invariant + Decision A3).
    pub fn reconcile_cold_wake(&self) -> Result<usize, StoreError> {
        self.reconcile_cold_wake_after(std::time::Duration::ZERO)
    }

    /// Marks orphaned in-flight tasks failed when untouched for `stale_after`.
    pub fn reconcile_cold_wake_after(
        &self,
        stale_after: std::time::Duration,
    ) -> Result<usize, StoreError> {
        let live = self.list_tasks(500)?;
        let now = OffsetDateTime::now_utc();
        let now_str = now_rfc3339();
        let mut updated = 0usize;
        let cutoff = now - stale_after;
        let is_stale = |updated_at: &str| {
            stale_after.is_zero()
                || OffsetDateTime::parse(updated_at, &time::format_description::well_known::Rfc3339)
                    .map(|t| t <= cutoff)
                    .unwrap_or(true)
        };

        for t in live {
            match t.state.as_str() {
                "queued" | "launching" | "running" | "verifying" if is_stale(&t.updated_at) => {
                    let steps = self.list_steps(&t.id)?;
                    let diag = if let Some(last) =
                        steps.last().filter(|s| s.phase == "intent_logged")
                    {
                        format!(
                            "daemon restarted while step #{} was intent_logged; halted to prevent double-execution of mutating browser action",
                            last.step_index
                        )
                    } else {
                        "daemon restarted before live task completed; verify browser state before retrying".to_string()
                    };
                    self.conn.execute(
                        "UPDATE automation_tasks SET state = 'failed', error = ?1, updated_at = ?2 WHERE id = ?3",
                        params![diag, now_str, t.id],
                    )?;
                    updated += 1;
                }
                "awaiting_human" => {
                    let expired = t
                        .human_gate_json
                        .as_deref()
                        .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
                        .and_then(|v| {
                            v.get("lease_expires_at")
                                .and_then(|s| s.as_str())
                                .map(str::to_string)
                        })
                        .and_then(|s| {
                            OffsetDateTime::parse(
                                &s,
                                &time::format_description::well_known::Rfc3339,
                            )
                            .ok()
                        })
                        .is_some_and(|exp| exp <= now);
                    if expired {
                        self.conn.execute(
                            "UPDATE automation_tasks SET state = 'detached', error = ?1, updated_at = ?2 WHERE id = ?3",
                            params![
                                "human gate lease expired; detached while keeping browser session open",
                                now_str,
                                t.id
                            ],
                        )?;
                        updated += 1;
                    }
                }
                _ => {}
            }
        }
        Ok(updated)
    }

    fn map_task(r: &rusqlite::Row<'_>) -> rusqlite::Result<StoredTaskRow> {
        let pid_str: String = r.get(1)?;
        let pid = Uuid::parse_str(&pid_str)
            .map(ProfileId::from_uuid)
            .unwrap_or_default();
        Ok(StoredTaskRow {
            id: r.get(0)?,
            profile_id: pid,
            batch_id: r.get(2)?,
            playbook_id: r.get(3)?,
            idempotency_key: r.get(4)?,
            state: r.get(5)?,
            task: r.get(6)?,
            spec_json: r.get(7)?,
            closure_tier: r.get(8)?,
            human_gate_json: r.get(9)?,
            proof_results_json: r.get(10)?,
            result: r.get(11)?,
            error: r.get(12)?,
            created_at: r.get(13)?,
            updated_at: r.get(14)?,
        })
    }
}

// ---------------------------------------------------------------------------
// 4. Hybrid Playbooks + Quarantined Selector Heals (Decision A4)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingSelectorHeal {
    pub heal_id: String,
    pub step_index: usize,
    pub original_locator: String,
    pub proposed_locator: String,
    pub matched_role: String,
    pub matched_name: String,
    pub observed_url: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredPlaybookRow {
    pub id: String,
    pub name: String,
    pub description: String,
    pub version: u32,
    pub parameters_json: String,
    pub steps_json: String,
    pub proofs_json: String,
    pub on_locator_miss: String,
    pub pending_heals_json: String,
    pub created_at: String,
    pub updated_at: String,
}

pub struct PlaybookStore<'a> {
    conn: &'a Connection,
}

impl<'a> PlaybookStore<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    pub fn upsert(&self, row: &StoredPlaybookRow) -> Result<StoredPlaybookRow, StoreError> {
        let now = now_rfc3339();
        let existing: Option<(u32, String, String)> = self
            .conn
            .query_row(
                "SELECT version, pending_heals_json, created_at FROM automation_playbooks WHERE id = ?1",
                [&row.id],
                |r| Ok((r.get::<_, i64>(0)? as u32, r.get(1)?, r.get(2)?)),
            )
            .optional()?;

        let (version, pending_heals_json, created_at) = match existing {
            Some((v, heals, created)) => (v.saturating_add(1), heals, created),
            None => (1, row.pending_heals_json.clone(), now.clone()),
        };

        self.conn.execute(
            "INSERT INTO automation_playbooks (
                id, name, description, version, parameters_json, steps_json,
                proofs_json, on_locator_miss, pending_heals_json, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                description = excluded.description,
                version = excluded.version,
                parameters_json = excluded.parameters_json,
                steps_json = excluded.steps_json,
                proofs_json = excluded.proofs_json,
                on_locator_miss = excluded.on_locator_miss,
                updated_at = excluded.updated_at",
            params![
                row.id,
                row.name,
                row.description,
                i64::from(version),
                row.parameters_json,
                row.steps_json,
                row.proofs_json,
                row.on_locator_miss,
                pending_heals_json,
                created_at,
                now,
            ],
        )?;

        self.get(&row.id)?
            .ok_or_else(|| StoreError::RowNotFound(row.id.clone()))
    }

    /// Upserts a synced playbook preserving its exact version and quarantined heals.
    pub fn upsert_exact(&self, row: &StoredPlaybookRow) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO automation_playbooks (
                id, name, description, version, parameters_json, steps_json,
                proofs_json, on_locator_miss, pending_heals_json, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                description = excluded.description,
                version = excluded.version,
                parameters_json = excluded.parameters_json,
                steps_json = excluded.steps_json,
                proofs_json = excluded.proofs_json,
                on_locator_miss = excluded.on_locator_miss,
                pending_heals_json = excluded.pending_heals_json,
                updated_at = excluded.updated_at",
            params![
                row.id,
                row.name,
                row.description,
                i64::from(row.version),
                row.parameters_json,
                row.steps_json,
                row.proofs_json,
                row.on_locator_miss,
                row.pending_heals_json,
                row.created_at,
                row.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn get(&self, id: &str) -> Result<Option<StoredPlaybookRow>, StoreError> {
        self.conn
            .query_row(
                "SELECT id, name, description, version, parameters_json, steps_json,
                        proofs_json, on_locator_miss, pending_heals_json, created_at, updated_at
                 FROM automation_playbooks WHERE id = ?1",
                [id],
                Self::map_row,
            )
            .optional()
            .map_err(StoreError::from)
    }

    pub fn list(&self) -> Result<Vec<StoredPlaybookRow>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, description, version, parameters_json, steps_json,
                    proofs_json, on_locator_miss, pending_heals_json, created_at, updated_at
             FROM automation_playbooks ORDER BY updated_at DESC",
        )?;
        let rows = stmt.query_map([], Self::map_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn delete(&self, id: &str) -> Result<(), StoreError> {
        let n = self
            .conn
            .execute("DELETE FROM automation_playbooks WHERE id = ?1", [id])?;
        if n == 0 {
            return Err(StoreError::RowNotFound(id.to_string()));
        }
        Ok(())
    }

    /// Quarantines a healed selector candidate without mutating `steps_json` (Decision A4).
    pub fn record_pending_heal(
        &self,
        id: &str,
        heal: PendingSelectorHeal,
    ) -> Result<Vec<PendingSelectorHeal>, StoreError> {
        let row = self
            .get(id)?
            .ok_or_else(|| StoreError::RowNotFound(id.to_string()))?;
        let mut heals: Vec<PendingSelectorHeal> =
            serde_json::from_str(&row.pending_heals_json).unwrap_or_default();
        heals.retain(|h| {
            !(h.step_index == heal.step_index && h.proposed_locator == heal.proposed_locator)
        });
        if heals.len() >= 64 {
            heals.remove(0);
        }
        heals.push(heal);
        let serialized = serde_json::to_string(&heals).unwrap_or_else(|_| "[]".into());
        self.conn.execute(
            "UPDATE automation_playbooks SET pending_heals_json = ?1, updated_at = ?2 WHERE id = ?3",
            params![serialized, now_rfc3339(), id],
        )?;
        Ok(heals)
    }

    pub fn update_steps_and_heals(
        &self,
        id: &str,
        steps_json: &str,
        remaining_heals: &[PendingSelectorHeal],
    ) -> Result<StoredPlaybookRow, StoreError> {
        let row = self
            .get(id)?
            .ok_or_else(|| StoreError::RowNotFound(id.to_string()))?;
        let heals_json = serde_json::to_string(remaining_heals).unwrap_or_else(|_| "[]".into());
        self.conn.execute(
            "UPDATE automation_playbooks
             SET steps_json = ?1, pending_heals_json = ?2, version = ?3, updated_at = ?4
             WHERE id = ?5",
            params![
                steps_json,
                heals_json,
                i64::from(row.version.saturating_add(1)),
                now_rfc3339(),
                id
            ],
        )?;
        self.get(id)?
            .ok_or_else(|| StoreError::RowNotFound(id.to_string()))
    }

    fn map_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<StoredPlaybookRow> {
        Ok(StoredPlaybookRow {
            id: r.get(0)?,
            name: r.get(1)?,
            description: r.get(2)?,
            version: r.get::<_, i64>(3)?.max(1) as u32,
            parameters_json: r.get(4)?,
            steps_json: r.get(5)?,
            proofs_json: r.get(6)?,
            on_locator_miss: r.get(7)?,
            pending_heals_json: r.get(8)?,
            created_at: r.get(9)?,
            updated_at: r.get(10)?,
        })
    }
}

// ---------------------------------------------------------------------------
// 5. Multi-Profile Fleet Batch Store
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredBatchRow {
    pub id: String,
    pub name: String,
    pub idempotency_key: Option<String>,
    pub state: String,
    pub spec_json: String,
    pub partitions_json: String,
    pub created_at: String,
    pub updated_at: String,
}

pub struct BatchStore<'a> {
    conn: &'a Connection,
}

impl<'a> BatchStore<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    pub fn get_by_idempotency_key(&self, key: &str) -> Result<Option<StoredBatchRow>, StoreError> {
        self.conn
            .query_row(
                "SELECT id, name, idempotency_key, state, spec_json, partitions_json, created_at, updated_at
                 FROM automation_batches WHERE idempotency_key = ?1",
                [key],
                Self::map_row,
            )
            .optional()
            .map_err(StoreError::from)
    }

    pub fn upsert(&self, row: &StoredBatchRow) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO automation_batches (
                id, name, idempotency_key, state, spec_json, partitions_json, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET
                state = excluded.state,
                partitions_json = excluded.partitions_json,
                updated_at = excluded.updated_at",
            params![
                row.id,
                row.name,
                row.idempotency_key,
                row.state,
                row.spec_json,
                row.partitions_json,
                row.created_at,
                row.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn get(&self, id: &str) -> Result<Option<StoredBatchRow>, StoreError> {
        self.conn
            .query_row(
                "SELECT id, name, idempotency_key, state, spec_json, partitions_json, created_at, updated_at
                 FROM automation_batches WHERE id = ?1",
                [id],
                Self::map_row,
            )
            .optional()
            .map_err(StoreError::from)
    }

    pub fn list(&self, limit: usize) -> Result<Vec<StoredBatchRow>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, idempotency_key, state, spec_json, partitions_json, created_at, updated_at
             FROM automation_batches ORDER BY created_at DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit as i64], Self::map_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    fn map_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<StoredBatchRow> {
        Ok(StoredBatchRow {
            id: r.get(0)?,
            name: r.get(1)?,
            idempotency_key: r.get(2)?,
            state: r.get(3)?,
            spec_json: r.get(4)?,
            partitions_json: r.get(5)?,
            created_at: r.get(6)?,
            updated_at: r.get(7)?,
        })
    }
}

pub fn now_rfc3339() -> String {
    OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".into())
}

// ---------------------------------------------------------------------------
// Typed Task Workspaces & Graduated Per-Origin Trust (Schema v11)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceMilestone {
    pub label: String,
    #[serde(default)]
    pub done: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceEntityFact {
    pub key: String,
    pub value: String,
    #[serde(default)]
    pub source_url: String,
    #[serde(default)]
    pub raw_quote: String,
    #[serde(default)]
    pub verified: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredTaskWorkspaceRow {
    pub task_id: String,
    pub profile_id: ProfileId,
    pub goal: String,
    #[serde(default)]
    pub milestones: Vec<WorkspaceMilestone>,
    #[serde(default)]
    pub entities: Vec<WorkspaceEntityFact>,
    pub updated_at: String,
}

pub struct TaskWorkspaceStore<'a> {
    conn: &'a Connection,
}

impl<'a> TaskWorkspaceStore<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    pub fn upsert(
        &self,
        row: &StoredTaskWorkspaceRow,
    ) -> Result<StoredTaskWorkspaceRow, StoreError> {
        let milestones_json =
            serde_json::to_string(&row.milestones).unwrap_or_else(|_| "[]".into());
        let entities_json = serde_json::to_string(&row.entities).unwrap_or_else(|_| "[]".into());
        self.conn.execute(
            "INSERT INTO task_workspaces (
                task_id, profile_id, goal, milestones_json, entities_json, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(task_id) DO UPDATE SET
                goal = excluded.goal,
                milestones_json = excluded.milestones_json,
                entities_json = excluded.entities_json,
                updated_at = excluded.updated_at",
            params![
                row.task_id,
                row.profile_id.to_string(),
                row.goal,
                milestones_json,
                entities_json,
                row.updated_at,
            ],
        )?;
        self.get(&row.task_id)?
            .ok_or_else(|| StoreError::CorruptRow {
                id: row.task_id.clone(),
                message: "task workspace vanished after upsert".into(),
            })
    }

    pub fn get(&self, task_id: &str) -> Result<Option<StoredTaskWorkspaceRow>, StoreError> {
        self.conn
            .query_row(
                "SELECT task_id, profile_id, goal, milestones_json, entities_json, updated_at
                 FROM task_workspaces WHERE task_id = ?1",
                [task_id],
                Self::map_row,
            )
            .optional()
            .map_err(StoreError::from)
    }

    pub fn latest_for_profile(
        &self,
        profile_id: &ProfileId,
    ) -> Result<Option<StoredTaskWorkspaceRow>, StoreError> {
        self.conn
            .query_row(
                "SELECT task_id, profile_id, goal, milestones_json, entities_json, updated_at
                 FROM task_workspaces WHERE profile_id = ?1
                 ORDER BY updated_at DESC LIMIT 1",
                [profile_id.to_string()],
                Self::map_row,
            )
            .optional()
            .map_err(StoreError::from)
    }

    fn map_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<StoredTaskWorkspaceRow> {
        let pid_raw: String = r.get(1)?;
        let milestones_raw: String = r.get(3)?;
        let entities_raw: String = r.get(4)?;
        Ok(StoredTaskWorkspaceRow {
            task_id: r.get(0)?,
            profile_id: ProfileId::parse(&pid_raw).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    1,
                    rusqlite::types::Type::Text,
                    format!("bad profile id: {e}").into(),
                )
            })?,
            goal: r.get(2)?,
            milestones: serde_json::from_str(&milestones_raw).unwrap_or_default(),
            entities: serde_json::from_str(&entities_raw).unwrap_or_default(),
            updated_at: r.get(5)?,
        })
    }

    pub fn list_all(&self, limit: usize) -> Result<Vec<StoredTaskWorkspaceRow>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT task_id, profile_id, goal, milestones_json, entities_json, updated_at
             FROM task_workspaces ORDER BY updated_at DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit as i64], Self::map_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }
}

/// Learned autonomy level for a `(profile_id, origin)` pair (`#10`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OriginAutonomyTier {
    /// Decayed after an operator Undo, Take Over, or Cancel — pauses before mutating steps.
    Confirm,
    /// Default balanced tier — reads run silent, reversible fills stage or run with undo, high-stakes commits confirm.
    #[default]
    Stage,
    /// Earned after `>= 3` clean runs on a non-UGC origin — reversible local writes auto-apply with `⌘Z` Undo toast; high-stakes commits still confirm.
    AutoReversible,
}

impl OriginAutonomyTier {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Confirm => "confirm",
            Self::Stage => "stage",
            Self::AutoReversible => "auto_reversible",
        }
    }

    pub fn from_str_lossy(raw: &str) -> Self {
        match raw.trim() {
            "confirm" => Self::Confirm,
            "auto_reversible" => Self::AutoReversible,
            _ => Self::Stage,
        }
    }
}

/// Origins hosting untrusted third-party messages/issues/docs where learned
/// site trust must NEVER promote above [`OriginAutonomyTier::Stage`] (preventing
/// confused-deputy prompt injections inside trusted multi-tenant apps).
pub fn is_ugc_or_multitenant_origin(origin_or_url: &str) -> bool {
    let lower = origin_or_url.trim().to_ascii_lowercase();
    const UGC_HOSTS: &[&str] = &[
        "mail.google.com",
        "outlook.live.com",
        "outlook.office.com",
        "github.com",
        "gitlab.com",
        "slack.com",
        "discord.com",
        "notion.so",
        "linear.app",
        "reddit.com",
        "x.com",
        "twitter.com",
    ];
    UGC_HOSTS
        .iter()
        .any(|h| lower.contains(&format!("://{h}")) || lower.contains(&format!(".{h}")))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileOriginTrustRow {
    pub profile_id: ProfileId,
    pub origin: String,
    pub clean_runs: u32,
    pub undo_or_yield_count: u32,
    pub trust_tier: OriginAutonomyTier,
    #[serde(default)]
    pub muted_triggers: Vec<String>,
    pub updated_at: String,
}

pub struct OriginTrustStore<'a> {
    conn: &'a Connection,
}

impl<'a> OriginTrustStore<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    pub fn get(
        &self,
        profile_id: &ProfileId,
        origin: &str,
    ) -> Result<Option<ProfileOriginTrustRow>, StoreError> {
        let Ok(norm) = normalize_strict_origin(origin) else {
            return Ok(None);
        };
        self.conn
            .query_row(
                "SELECT profile_id, origin, clean_runs, undo_or_yield_count, trust_tier, muted_triggers_json, updated_at
                 FROM profile_origin_trust WHERE profile_id = ?1 AND origin = ?2",
                params![profile_id.to_string(), norm],
                Self::map_row,
            )
            .optional()
            .map_err(StoreError::from)
    }

    pub fn list_for_profile(
        &self,
        profile_id: &ProfileId,
    ) -> Result<Vec<ProfileOriginTrustRow>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT profile_id, origin, clean_runs, undo_or_yield_count, trust_tier, muted_triggers_json, updated_at
             FROM profile_origin_trust WHERE profile_id = ?1 ORDER BY updated_at DESC",
        )?;
        let rows = stmt.query_map([profile_id.to_string()], Self::map_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Increments clean completions on `origin`, promoting to `AutoReversible`
    /// at `>= 3` clean runs unless `origin` is a multi-tenant UGC host (capped at `Stage`).
    pub fn record_clean_run(
        &self,
        profile_id: &ProfileId,
        origin_or_url: &str,
    ) -> Result<Option<ProfileOriginTrustRow>, StoreError> {
        let Ok(norm) = normalize_strict_origin(origin_or_url) else {
            return Ok(None);
        };
        let prev = self.get(profile_id, &norm)?;
        let clean_runs = prev.as_ref().map_or(1, |p| p.clean_runs.saturating_add(1));
        let undo_count = prev.as_ref().map_or(0, |p| p.undo_or_yield_count);
        let muted = prev.map(|p| p.muted_triggers).unwrap_or_default();
        let next_tier = if is_ugc_or_multitenant_origin(&norm) {
            OriginAutonomyTier::Stage
        } else if clean_runs >= 3 {
            OriginAutonomyTier::AutoReversible
        } else {
            OriginAutonomyTier::Stage
        };
        let now = now_rfc3339();
        self.conn.execute(
            "INSERT INTO profile_origin_trust (
                profile_id, origin, clean_runs, undo_or_yield_count, trust_tier, muted_triggers_json, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(profile_id, origin) DO UPDATE SET
                clean_runs = excluded.clean_runs,
                trust_tier = excluded.trust_tier,
                updated_at = excluded.updated_at",
            params![
                profile_id.to_string(),
                norm,
                clean_runs as i64,
                undo_count as i64,
                next_tier.as_str(),
                serde_json::to_string(&muted).unwrap_or_else(|_| "[]".into()),
                now,
            ],
        )?;
        self.get(profile_id, &norm)
    }

    /// Asymmetric decay: any operator Undo, Take Over, or Cancel on `origin`
    /// immediately resets `clean_runs` to `0` and drops `trust_tier` to `Confirm`.
    pub fn record_friction_decay(
        &self,
        profile_id: &ProfileId,
        origin_or_url: &str,
    ) -> Result<Option<ProfileOriginTrustRow>, StoreError> {
        let Ok(norm) = normalize_strict_origin(origin_or_url) else {
            return Ok(None);
        };
        let prev = self.get(profile_id, &norm)?;
        let undo_count = prev
            .as_ref()
            .map_or(1, |p| p.undo_or_yield_count.saturating_add(1));
        let muted = prev.map(|p| p.muted_triggers).unwrap_or_default();
        let now = now_rfc3339();
        self.conn.execute(
            "INSERT INTO profile_origin_trust (
                profile_id, origin, clean_runs, undo_or_yield_count, trust_tier, muted_triggers_json, updated_at
             ) VALUES (?1, ?2, 0, ?3, 'confirm', ?4, ?5)
             ON CONFLICT(profile_id, origin) DO UPDATE SET
                clean_runs = 0,
                undo_or_yield_count = excluded.undo_or_yield_count,
                trust_tier = 'confirm',
                updated_at = excluded.updated_at",
            params![
                profile_id.to_string(),
                norm,
                undo_count as i64,
                serde_json::to_string(&muted).unwrap_or_else(|_| "[]".into()),
                now,
            ],
        )?;
        self.get(profile_id, &norm)
    }

    pub fn mute_trigger(
        &self,
        profile_id: &ProfileId,
        origin_or_url: &str,
        trigger_kind: &str,
    ) -> Result<Option<ProfileOriginTrustRow>, StoreError> {
        let Ok(norm) = normalize_strict_origin(origin_or_url) else {
            return Ok(None);
        };
        let prev = self.get(profile_id, &norm)?;
        let clean_runs = prev.as_ref().map_or(0, |p| p.clean_runs);
        let undo_count = prev.as_ref().map_or(0, |p| p.undo_or_yield_count);
        let tier = prev
            .as_ref()
            .map_or(OriginAutonomyTier::Stage, |p| p.trust_tier);
        let mut muted = prev.map(|p| p.muted_triggers).unwrap_or_default();
        let tk = trigger_kind.trim().to_string();
        if !tk.is_empty() && !muted.contains(&tk) {
            muted.push(tk);
        }
        let now = now_rfc3339();
        self.conn.execute(
            "INSERT INTO profile_origin_trust (
                profile_id, origin, clean_runs, undo_or_yield_count, trust_tier, muted_triggers_json, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(profile_id, origin) DO UPDATE SET
                muted_triggers_json = excluded.muted_triggers_json,
                updated_at = excluded.updated_at",
            params![
                profile_id.to_string(),
                norm,
                clean_runs as i64,
                undo_count as i64,
                tier.as_str(),
                serde_json::to_string(&muted).unwrap_or_else(|_| "[]".into()),
                now,
            ],
        )?;
        self.get(profile_id, &norm)
    }

    pub fn delete_origin(
        &self,
        profile_id: &ProfileId,
        origin_or_url: &str,
    ) -> Result<usize, StoreError> {
        let key = normalize_strict_origin(origin_or_url)
            .unwrap_or_else(|_| origin_or_url.trim().to_ascii_lowercase());
        let n = self.conn.execute(
            "DELETE FROM profile_origin_trust WHERE profile_id = ?1 AND origin = ?2",
            params![profile_id.to_string(), key],
        )?;
        Ok(n)
    }

    pub fn reset_for_profile(&self, profile_id: &ProfileId) -> Result<usize, StoreError> {
        let n = self.conn.execute(
            "DELETE FROM profile_origin_trust WHERE profile_id = ?1",
            [profile_id.to_string()],
        )?;
        Ok(n)
    }

    pub fn list_all(&self) -> Result<Vec<ProfileOriginTrustRow>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT profile_id, origin, clean_runs, undo_or_yield_count, trust_tier, muted_triggers_json, updated_at
             FROM profile_origin_trust ORDER BY updated_at DESC",
        )?;
        let rows = stmt.query_map([], Self::map_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn upsert_row(&self, row: &ProfileOriginTrustRow) -> Result<(), StoreError> {
        let Ok(norm) = normalize_strict_origin(&row.origin) else {
            return Ok(());
        };
        let tier = if is_ugc_or_multitenant_origin(&norm)
            && row.trust_tier == OriginAutonomyTier::AutoReversible
        {
            OriginAutonomyTier::Stage
        } else {
            row.trust_tier
        };
        self.conn.execute(
            "INSERT INTO profile_origin_trust (
                profile_id, origin, clean_runs, undo_or_yield_count, trust_tier, muted_triggers_json, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(profile_id, origin) DO UPDATE SET
                clean_runs = excluded.clean_runs,
                undo_or_yield_count = excluded.undo_or_yield_count,
                trust_tier = excluded.trust_tier,
                muted_triggers_json = excluded.muted_triggers_json,
                updated_at = excluded.updated_at",
            params![
                row.profile_id.to_string(),
                norm,
                row.clean_runs as i64,
                row.undo_or_yield_count as i64,
                tier.as_str(),
                serde_json::to_string(&row.muted_triggers).unwrap_or_else(|_| "[]".into()),
                row.updated_at,
            ],
        )?;
        Ok(())
    }

    fn map_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ProfileOriginTrustRow> {
        let pid_raw: String = r.get(0)?;
        let tier_raw: String = r.get(4)?;
        let muted_raw: String = r.get(5)?;
        Ok(ProfileOriginTrustRow {
            profile_id: ProfileId::parse(&pid_raw).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    0,
                    rusqlite::types::Type::Text,
                    format!("bad profile id: {e}").into(),
                )
            })?,
            origin: r.get(1)?,
            clean_runs: r.get::<_, i64>(2)?.max(0) as u32,
            undo_or_yield_count: r.get::<_, i64>(3)?.max(0) as u32,
            trust_tier: OriginAutonomyTier::from_str_lossy(&tier_raw),
            muted_triggers: serde_json::from_str(&muted_raw).unwrap_or_default(),
            updated_at: r.get(6)?,
        })
    }
}

// ---------------------------------------------------------------------------
// Recurring schedules (Schema v9)
// ---------------------------------------------------------------------------

/// A stored schedule row. `spec_json` holds the whole
/// [`crate::automation::ScheduleSpec`] so the row survives schema growth in
/// that document without a migration; everything the store itself filters or
/// toggles is a real column.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredScheduleRow {
    pub id: String,
    pub name: String,
    pub profile_id: ProfileId,
    pub active: bool,
    pub idempotency_key: Option<String>,
    pub spec_json: String,
    pub created_at: String,
    pub updated_at: String,
}

pub struct ScheduleStore<'a> {
    conn: &'a Connection,
}

impl<'a> ScheduleStore<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    /// Inserts or replaces a schedule by id. The caller owns id allocation
    /// (a client-supplied id or a fresh uuid) so a re-`POST` of the same body
    /// with the same id is an update, not a duplicate.
    pub fn upsert(&self, row: &StoredScheduleRow) -> Result<StoredScheduleRow, StoreError> {
        let created_at = match self
            .conn
            .query_row(
                "SELECT created_at FROM automation_schedules WHERE id = ?1",
                [&row.id],
                |r| r.get::<_, String>(0),
            )
            .optional()?
        {
            Some(existing) => existing,
            None => row.created_at.clone(),
        };
        self.conn.execute(
            "INSERT INTO automation_schedules (
                id, name, profile_id, active, idempotency_key, spec_json, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                profile_id = excluded.profile_id,
                active = excluded.active,
                idempotency_key = excluded.idempotency_key,
                spec_json = excluded.spec_json,
                updated_at = excluded.updated_at",
            params![
                row.id,
                row.name,
                row.profile_id.to_string(),
                row.active as i64,
                row.idempotency_key,
                row.spec_json,
                created_at,
                row.updated_at,
            ],
        )?;
        self.get(&row.id)?.ok_or_else(|| StoreError::CorruptRow {
            id: row.id.clone(),
            message: "schedule row vanished after upsert".into(),
        })
    }

    pub fn get(&self, id: &str) -> Result<Option<StoredScheduleRow>, StoreError> {
        self.conn
            .query_row(
                "SELECT id, name, profile_id, active, idempotency_key, spec_json, created_at, updated_at
                 FROM automation_schedules WHERE id = ?1",
                [id],
                Self::map_row,
            )
            .optional()
            .map_err(StoreError::from)
    }

    pub fn get_by_idempotency_key(
        &self,
        key: &str,
    ) -> Result<Option<StoredScheduleRow>, StoreError> {
        self.conn
            .query_row(
                "SELECT id, name, profile_id, active, idempotency_key, spec_json, created_at, updated_at
                 FROM automation_schedules WHERE idempotency_key = ?1",
                [key],
                Self::map_row,
            )
            .optional()
            .map_err(StoreError::from)
    }

    /// Newest first; `active_only` selects what the scheduler would run.
    pub fn list(
        &self,
        limit: usize,
        active_only: bool,
    ) -> Result<Vec<StoredScheduleRow>, StoreError> {
        let sql = if active_only {
            "SELECT id, name, profile_id, active, idempotency_key, spec_json, created_at, updated_at
             FROM automation_schedules WHERE active = 1 ORDER BY created_at DESC, id DESC LIMIT ?1"
        } else {
            "SELECT id, name, profile_id, active, idempotency_key, spec_json, created_at, updated_at
             FROM automation_schedules ORDER BY created_at DESC, id DESC LIMIT ?1"
        };
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map([limit as i64], Self::map_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn set_active(&self, id: &str, active: bool) -> Result<(), StoreError> {
        let n = self.conn.execute(
            "UPDATE automation_schedules SET active = ?1, updated_at = ?2 WHERE id = ?3",
            params![active as i64, now_rfc3339(), id],
        )?;
        if n == 0 {
            return Err(StoreError::RowNotFound(id.to_string()));
        }
        Ok(())
    }

    pub fn delete(&self, id: &str) -> Result<(), StoreError> {
        let n = self
            .conn
            .execute("DELETE FROM automation_schedules WHERE id = ?1", [id])?;
        if n == 0 {
            return Err(StoreError::RowNotFound(id.to_string()));
        }
        Ok(())
    }

    fn map_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<StoredScheduleRow> {
        let profile_raw: String = r.get(2)?;
        Ok(StoredScheduleRow {
            id: r.get(0)?,
            name: r.get(1)?,
            profile_id: ProfileId::parse(&profile_raw).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    2,
                    rusqlite::types::Type::Text,
                    format!("bad profile id: {e}").into(),
                )
            })?,
            active: r.get::<_, i64>(3)? != 0,
            idempotency_key: r.get(4)?,
            spec_json: r.get(5)?,
            created_at: r.get(6)?,
            updated_at: r.get(7)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::MasterKey;

    #[test]
    fn sha256_matches_nist_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn totp_matches_rfc_6238_test_vectors() {
        // RFC 6238 Appendix B: ASCII seed "12345678901234567890" (Base32: GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ)
        let seed_b32 = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
        let key = decode_totp_secret(seed_b32).unwrap();
        assert_eq!(key, b"12345678901234567890");
        // t = 59s -> 8-digit = 94287082 -> 6-digit = 287082
        assert_eq!(totp_from_key_bytes(&key, 59, 30, 8), "94287082");
        assert_eq!(generate_totp_at(seed_b32, 59).unwrap(), "287082");
        // otpauth URI form
        let uri =
            "otpauth://totp/GitHub:alice?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&issuer=GitHub";
        assert_eq!(generate_totp_at(uri, 1_111_111_109).unwrap(), "081804");
    }

    #[test]
    fn strict_origin_pinning_normalizes_and_rejects_insecure_non_loopback() {
        assert_eq!(
            normalize_strict_origin("https://Login.GitHub.com:443/session?x=1").unwrap(),
            "https://login.github.com"
        );
        assert_eq!(
            normalize_strict_origin("https://sso.example.com:8443/auth").unwrap(),
            "https://sso.example.com:8443"
        );
        assert_eq!(
            normalize_strict_origin("http://127.0.0.1:8787/login").unwrap(),
            "http://127.0.0.1:8787"
        );
        assert!(normalize_strict_origin("http://login.github.com").is_err());
    }

    #[test]
    fn vault_store_seals_secrets_and_enforces_allowed_origins() {
        let secrets = SecretBox::new(&MasterKey::from_bytes([7u8; 32]));
        let conn = crate::open_in_memory(&secrets).unwrap();
        let store = VaultStore::new(&conn, &secrets);

        let rec = store
            .upsert(
                "v1",
                "corp-sso",
                "https://app.corp.example:443/home",
                &["https://id.corp.example/oauth".into()],
                None,
                false,
                &SealedVaultMaterial {
                    username: Some("alice@corp.example".into()),
                    password: Some("S3cret!Pass".into()),
                    totp_secret: Some("JBSWY3DPEHPK3PXP".into()),
                    api_token: None,
                },
            )
            .unwrap();

        assert!(rec.has_username && rec.has_password && rec.has_totp && !rec.has_token);
        assert!(rec.permits_origin("https://app.corp.example/dashboard"));
        assert!(rec.permits_origin("https://id.corp.example/login"));
        assert!(!rec.permits_origin("https://evil.corp.example/login"));
        assert!(!rec.permits_origin("https://app.corp.example:8443/"));

        // Verify raw SQLite ciphertext does not contain plaintext password
        let raw_cipher: String = conn
            .query_row(
                "SELECT sealed_payload FROM vault_secrets WHERE id = 'v1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(!raw_cipher.contains("S3cret!Pass"));
        assert!(raw_cipher.starts_with("v1:"));
    }

    #[test]
    fn origin_trust_promotes_clean_sites_caps_ugc_hosts_and_decays_instantly_on_undo() {
        let secrets = SecretBox::new(&MasterKey::from_bytes([9u8; 32]));
        let conn = crate::open_in_memory(&secrets).unwrap();
        let profile = hollow_core::Profile::new("TrustTest".into()).unwrap();
        crate::upsert_profile(&conn, &profile).unwrap();

        let store = OriginTrustStore::new(&conn);
        // 3 clean runs on a single-tenant merchant promotes to AutoReversible
        let _ = store
            .record_clean_run(&profile.id, "https://shop.example.com/cart")
            .unwrap();
        let _ = store
            .record_clean_run(&profile.id, "https://shop.example.com/checkout")
            .unwrap();
        let promoted = store
            .record_clean_run(&profile.id, "https://shop.example.com/orders")
            .unwrap()
            .unwrap();
        assert_eq!(promoted.clean_runs, 3);
        assert_eq!(promoted.trust_tier, OriginAutonomyTier::AutoReversible);

        // Single Undo / Yield decays immediately to Confirm and resets clean_runs to 0
        let decayed = store
            .record_friction_decay(&profile.id, "https://shop.example.com/orders")
            .unwrap()
            .unwrap();
        assert_eq!(decayed.clean_runs, 0);
        assert_eq!(decayed.undo_or_yield_count, 1);
        assert_eq!(decayed.trust_tier, OriginAutonomyTier::Confirm);

        // Multi-tenant UGC host (github.com) never promotes above Stage even after 5 clean runs
        for _ in 0..5 {
            let _ = store
                .record_clean_run(&profile.id, "https://github.com/org/repo/issues/1")
                .unwrap();
        }
        let ugc = store
            .get(&profile.id, "https://github.com")
            .unwrap()
            .unwrap();
        assert_eq!(ugc.clean_runs, 5);
        assert_eq!(ugc.trust_tier, OriginAutonomyTier::Stage);
    }
}

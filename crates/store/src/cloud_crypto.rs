//! Zero-knowledge client-side key derivation and authenticating primitives for
//! Hollow Cloud Vault (`XChaCha20-Poly1305` + `PBKDF2-HMAC-SHA256` + `HKDF-SHA256`).
//!
//! Server operators and S3/R2 storage providers only ever see opaque ciphertext
//! envelopes and HMAC lease tags; neither the Vault Secret Key (`hlw-vk-...`)
//! nor the user's passphrase ever leaves the local process.

use zeroize::Zeroize;

use crate::automation::sha256_bytes;
use crate::crypto::{CryptoError, MasterKey};

/// Default OWASP-recommended PBKDF2-HMAC-SHA256 iteration count (210,000).
pub const DEFAULT_KDF_ITERATIONS: u32 = 210_000;

const CROCKFORD: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// Computes RFC 2104 `HMAC-SHA256(key, message)`.
pub fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    let mut k_block = [0u8; 64];
    if key.len() > 64 {
        let hashed = sha256_bytes(key);
        k_block[..32].copy_from_slice(&hashed);
    } else {
        k_block[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for i in 0..64 {
        ipad[i] ^= k_block[i];
        opad[i] ^= k_block[i];
    }

    let mut inner_input = Vec::with_capacity(64 + message.len());
    inner_input.extend_from_slice(&ipad);
    inner_input.extend_from_slice(message);
    let inner_hash = sha256_bytes(&inner_input);

    let mut outer_input = [0u8; 96];
    outer_input[..64].copy_from_slice(&opad);
    outer_input[64..].copy_from_slice(&inner_hash);
    let out = sha256_bytes(&outer_input);

    k_block.zeroize();
    ipad.zeroize();
    opad.zeroize();
    inner_input.zeroize();
    outer_input.zeroize();
    out
}

/// Computes lowercase hex `HMAC-SHA256(key, message)`.
pub fn hmac_sha256_hex(key: &[u8], message: &[u8]) -> String {
    let tag = hmac_sha256(key, message);
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for b in tag {
        out.push(char::from(HEX[usize::from(b >> 4)]));
        out.push(char::from(HEX[usize::from(b & 0x0f)]));
    }
    out
}

/// Computes RFC 8018 `PBKDF2-HMAC-SHA256` producing a 256-bit derived key.
pub fn pbkdf2_hmac_sha256(password: &[u8], salt: &[u8], iterations: u32) -> [u8; 32] {
    let rounds = iterations.max(1);
    let mut salt_block = Vec::with_capacity(salt.len() + 4);
    salt_block.extend_from_slice(salt);
    salt_block.extend_from_slice(&1u32.to_be_bytes());

    let mut u = hmac_sha256(password, &salt_block);
    let mut out = u;
    for _ in 1..rounds {
        u = hmac_sha256(password, &u);
        for j in 0..32 {
            out[j] ^= u[j];
        }
    }
    u.zeroize();
    salt_block.zeroize();
    out
}

/// Computes RFC 5869 `HKDF-SHA256` producing a 256-bit subkey.
pub fn hkdf_sha256(salt: &[u8], ikm: &[u8], info: &[u8]) -> [u8; 32] {
    let actual_salt = if salt.is_empty() {
        &[0u8; 32][..]
    } else {
        salt
    };
    let mut prk = hmac_sha256(actual_salt, ikm);
    let mut expand_in = Vec::with_capacity(info.len() + 1);
    expand_in.extend_from_slice(info);
    expand_in.push(0x01);
    let okm = hmac_sha256(&prk, &expand_in);
    prk.zeroize();
    expand_in.zeroize();
    okm
}

/// Generates a fresh 1Password-style high-entropy Vault Secret Key:
/// `hlw-vk-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX` (24 unambiguous characters, 120 bits).
pub fn generate_vault_secret_key() -> String {
    let seed = MasterKey::generate();
    let bytes = seed.as_bytes();
    let mut out = String::with_capacity(36);
    out.push_str("hlw-vk");
    for group in 0..6 {
        out.push('-');
        for pos in 0..4 {
            let idx = usize::from(bytes[group * 4 + pos] & 0x1f);
            out.push(char::from(CROCKFORD[idx]));
        }
    }
    out
}

/// Normalizes a user-supplied `hlw-vk-...` Vault Secret Key for deterministic KDF input.
pub fn normalize_vault_secret_key(raw: &str) -> Result<String, CryptoError> {
    let mut cleaned: String = raw
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if let Some(stripped) = cleaned.strip_prefix("HLWVK") {
        cleaned = stripped.to_string();
    }
    if cleaned.len() < 16 {
        return Err(CryptoError::KeyStore(
            "Vault Secret Key must contain at least 16 characters (e.g. hlw-vk-XXXX-...)".into(),
        ));
    }
    if !cleaned.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(CryptoError::KeyStore(
            "Vault Secret Key contains invalid characters".into(),
        ));
    }
    Ok(cleaned)
}

/// Derives domain-separated `(encryption_master_key, lease_hmac_key)` from the
/// tenant ID, user Vault Secret Key (`hlw-vk-...`), and user passphrase.
pub fn derive_cloud_vault_keys(
    tenant_id: &str,
    secret_key: &str,
    passphrase: &str,
    iterations: u32,
) -> Result<(MasterKey, [u8; 32]), CryptoError> {
    let tenant = tenant_id.trim().to_ascii_lowercase();
    if tenant.is_empty() {
        return Err(CryptoError::KeyStore(
            "tenant / account ID must not be empty".into(),
        ));
    }
    if passphrase.chars().count() < 8 {
        return Err(CryptoError::KeyStore(
            "Cloud Vault passphrase must be at least 8 characters".into(),
        ));
    }
    let mut norm_sk = normalize_vault_secret_key(secret_key)?;
    let mut combined = Vec::with_capacity(norm_sk.len() + 1 + passphrase.len());
    combined.extend_from_slice(norm_sk.as_bytes());
    combined.push(0x00);
    combined.extend_from_slice(passphrase.as_bytes());
    norm_sk.zeroize();

    let ikm_salt = format!("hollow-zk-ikm-v1:{tenant}");
    let mut prk = hmac_sha256(ikm_salt.as_bytes(), &combined);
    combined.zeroize();

    let pbkdf_salt = format!("hollow-zk-pbkdf2-v1:{tenant}");
    let mut stretched = pbkdf2_hmac_sha256(&prk, pbkdf_salt.as_bytes(), iterations);
    prk.zeroize();

    let mut enc_bytes = hkdf_sha256(
        b"hollow-zk-subkey-v1",
        &stretched,
        b"aead-xchacha20poly1305",
    );
    let lease_mac = hkdf_sha256(b"hollow-zk-subkey-v1", &stretched, b"lease-hmac-sha256");
    stretched.zeroize();

    let master = MasterKey::from_bytes(enc_bytes);
    enc_bytes.zeroize();
    Ok((master, lease_mac))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::SecretBox;

    #[test]
    fn hmac_sha256_matches_rfc_4231_case_2() {
        let mac = hmac_sha256_hex(b"Jefe", b"what do ya want for nothing?");
        assert_eq!(
            mac,
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn pbkdf2_hmac_sha256_matches_rfc_7914_vectors() {
        let dk1 = pbkdf2_hmac_sha256(b"password", b"salt", 1);
        let hex1: String = dk1.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            hex1,
            "120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b"
        );

        let dk2 = pbkdf2_hmac_sha256(b"password", b"salt", 2);
        let hex2: String = dk2.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            hex2,
            "ae4d0c95af6b46d32d0adff928f06dd02a303f8ef3c251dfd6e2d85a95474c43"
        );
    }

    #[test]
    fn vault_key_derivation_binds_tenant_secret_key_and_passphrase() {
        let sk = generate_vault_secret_key();
        assert!(sk.starts_with("hlw-vk-"));
        let (k1, mac1) = derive_cloud_vault_keys("user-alice", &sk, "correct-horse-battery", 1000)
            .expect("derive 1");
        // Formatting variations in hyphens/case produce the exact same key.
        let spaced = sk.replace('-', " ").to_lowercase();
        let (k1_same, mac1_same) =
            derive_cloud_vault_keys("USER-ALICE", &spaced, "correct-horse-battery", 1000)
                .expect("derive same");
        assert_eq!(k1.as_bytes(), k1_same.as_bytes());
        assert_eq!(mac1, mac1_same);

        // Different tenant -> completely different key (prevents cross-tenant replay).
        let (k_bob, _) = derive_cloud_vault_keys("user-bob", &sk, "correct-horse-battery", 1000)
            .expect("derive bob");
        assert_ne!(k1.as_bytes(), k_bob.as_bytes());

        // Encryption + AAD binding check.
        let sbox = SecretBox::new(&k1);
        let aad = "hollow-cloud-v1|user-alice|snapshot|v1";
        let sealed = sbox.seal(aad, r#"{"playbooks":[]}"#).unwrap();
        assert_eq!(sbox.open(aad, &sealed).unwrap(), r#"{"playbooks":[]}"#);
        assert!(sbox
            .open("hollow-cloud-v1|user-bob|snapshot|v1", &sealed)
            .is_err());
    }
}

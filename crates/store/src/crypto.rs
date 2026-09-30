//! Encryption for secrets at rest, and the keys that make it possible.
//!
//! # Why XChaCha20-Poly1305
//!
//! The database is opened and closed many times over a profile's life, and each
//! open may seal a different number of rows. That makes nonce management a
//! real concern rather than a theoretical one: with a 96-bit nonce, a counter
//! that resets on every process start will eventually repeat a
//! (key, nonce) pair, and under a single key that leaks plaintext XOR.
//!
//! XChaCha20-Poly1305 takes a 192-bit nonce. Random nonces are safe at that
//! width: the birthday bound does not arrive until roughly 2^96 messages, so
//! "generate a random nonce, every time, no counter to persist" is correct
//! rather than merely convenient. That is the whole reason this algorithm is
//! chosen over AES-GCM here.
//!
//! # Sealed format
//!
//! ```text
//! v1:<hex>
//! ```
//!
//! `<hex>` is the 24-byte nonce, the ciphertext, and the 16-byte Poly1305 tag,
//! in that order. The version prefix is not decoration: this store is
//! forward-only, so a future algorithm change has to be able to recognise an
//! old blob and re-seal it rather than fail on it.
//!
//! # Binding
//!
//! Every seal takes associated data - in practice the proxy id the secret
//! belongs to. AEAD associated data is authenticated but not encrypted, so
//! this costs nothing, and it means a sealed password cannot be lifted out of
//! one row and pasted into another: the copy fails to open. Without it, a
//! database editor could swap a good proxy's password for a bad one's and the
//! only symptom would be a confusing authentication failure later.

use chacha20poly1305::aead::{Aead, Generate, Key, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use zeroize::Zeroize;

/// A 256-bit master key.
///
/// `Debug` prints nothing usable and `Drop` zeroes the bytes, so a key does not
/// survive into a log line or linger in freed heap.
pub struct MasterKey([u8; 32]);

impl MasterKey {
    /// A fresh random key.
    pub fn generate() -> Self {
        let mut bytes = [0u8; 32];
        // Key::generate uses the same OS CSPRNG the nonce path uses, so there
        // is no second randomness dependency to reason about.
        bytes.copy_from_slice(Key::<XChaCha20Poly1305>::generate().as_slice());
        Self(bytes)
    }

    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// Parses a 64-character hex string, as stored in a key file.
    pub fn from_hex(s: &str) -> Result<Self, CryptoError> {
        let s = s.trim();
        if s.len() != 64 {
            return Err(CryptoError::BadKeyLength { got: s.len() });
        }
        let mut bytes = [0u8; 32];
        for (i, chunk) in s.as_bytes().chunks(2).enumerate() {
            let hi = hex_val(chunk[0])?;
            let lo = hex_val(chunk[1])?;
            bytes[i] = (hi << 4) | lo;
        }
        Ok(Self(bytes))
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Lowercase hex, for writing to a key file.
    pub fn to_hex(&self) -> String {
        let mut s = String::with_capacity(64);
        for b in self.0 {
            s.push(char::from(HEX[usize::from(b >> 4)]));
            s.push(char::from(HEX[usize::from(b & 0x0f)]));
        }
        s
    }
}

// The bytes are the whole point of the type, so derived formatting would be
// exactly the leak this is guarding against.
impl std::fmt::Debug for MasterKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MasterKey(<redacted>)")
    }
}

impl Drop for MasterKey {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl Clone for MasterKey {
    fn clone(&self) -> Self {
        // Explicit, so that the fact a clone leaves two live copies in memory is
        // a decision on the record rather than an accident of derive.
        Self(*self.as_bytes())
    }
}

/// Seals and opens short secrets under one key.
pub struct SecretBox {
    cipher: XChaCha20Poly1305,
}

impl SecretBox {
    pub fn new(key: &MasterKey) -> Self {
        Self {
            cipher: XChaCha20Poly1305::new(&Key::<XChaCha20Poly1305>::from(*key.as_bytes())),
        }
    }

    /// Encrypts `plaintext`, binding it to `aad`.
    pub fn seal(&self, aad: &str, plaintext: &str) -> Result<String, CryptoError> {
        let nonce = XNonce::generate();
        let payload = Payload {
            msg: plaintext.as_bytes(),
            aad: aad.as_bytes(),
        };
        let ciphertext = self
            .cipher
            .encrypt(&nonce, payload)
            .map_err(|_| CryptoError::Seal)?;
        let mut blob = Vec::with_capacity(nonce.len() + ciphertext.len());
        blob.extend_from_slice(nonce.as_slice());
        blob.extend_from_slice(&ciphertext);
        Ok(format!("v1:{}", hex_encode(&blob)))
    }

    /// Decrypts a value produced by [`Self::seal`] under the same `aad`.
    ///
    /// A failure here is deliberately not diagnosed. Wrong key, wrong proxy id,
    /// and a flipped bit in the database are indistinguishable to an AEAD, and
    /// guessing between them would mean either leaking which was true or
    /// claiming a precision the construction does not have.
    pub fn open(&self, aad: &str, sealed: &str) -> Result<String, CryptoError> {
        let body = sealed
            .strip_prefix("v1:")
            .ok_or(CryptoError::UnknownFormat)?;
        let blob = hex_decode(body)?;
        if blob.len() < NONCE_LEN + TAG_LEN {
            return Err(CryptoError::Malformed);
        }
        let (nonce_bytes, rest) = blob.split_at(NONCE_LEN);
        let nonce: [u8; NONCE_LEN] = nonce_bytes.try_into().map_err(|_| CryptoError::Malformed)?;
        let payload = Payload {
            msg: rest,
            aad: aad.as_bytes(),
        };
        let plaintext = self
            .cipher
            .decrypt(&XNonce::from(nonce), payload)
            .map_err(|_| CryptoError::Open)?;
        // A sealed field is always a password, which is valid UTF-8 by
        // construction. Bytes that are not UTF-8 mean the blob decrypted under
        // the right key but is not a secret we wrote.
        String::from_utf8(plaintext).map_err(|_| CryptoError::Malformed)
    }
}

const NONCE_LEN: usize = 24;
const TAG_LEN: usize = 16;
const HEX: &[u8; 16] = b"0123456789abcdef";

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CryptoError {
    #[error("key must be 64 hex characters, got {got}")]
    BadKeyLength { got: usize },

    #[error("not a hex character: {0:?}")]
    BadHex(char),

    #[error("sealed value is not in a recognised format")]
    UnknownFormat,

    #[error("sealed value is truncated or not valid hex")]
    Malformed,

    #[error("could not encrypt")]
    Seal,

    #[error("could not decrypt: the key is wrong, the value belongs to a different row, or the data is damaged")]
    Open,

    #[error("key store: {0}")]
    KeyStore(String),
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(char::from(HEX[usize::from(b >> 4)]));
        s.push(char::from(HEX[usize::from(b & 0x0f)]));
    }
    s
}

fn hex_val(b: u8) -> Result<u8, CryptoError> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        other => Err(CryptoError::BadHex(other as char)),
    }
}

fn hex_decode(s: &str) -> Result<Vec<u8>, CryptoError> {
    // `% 2` rather than `is_multiple_of`, which is stable only from 1.87 and
    // this crate's MSRV is 1.85.
    if s.len() % 2 != 0 {
        return Err(CryptoError::Malformed);
    }
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len() / 2);
    for pair in b.chunks(2) {
        out.push((hex_val(pair[0])? << 4) | hex_val(pair[1])?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> MasterKey {
        MasterKey::from_bytes([7u8; 32])
    }

    #[test]
    fn round_trips() {
        let b = SecretBox::new(&key());
        let sealed = b.seal("proxy-1", "hunter2").unwrap();
        assert_eq!(b.open("proxy-1", &sealed).unwrap(), "hunter2");
    }

    #[test]
    fn ciphertext_hides_the_plaintext() {
        let b = SecretBox::new(&key());
        let sealed = b.seal("proxy-1", "hunter2").unwrap();
        assert!(!sealed.contains("hunter2"));
        // And it must not even be a hex encoding of it, which is a mistake
        // worth pinning because it is the obvious way to write this.
        assert!(!sealed.to_lowercase().contains(&hex_encode(b"hunter2")));
    }

    #[test]
    fn two_seals_of_the_same_secret_differ() {
        let b = SecretBox::new(&key());
        // Random nonces mean the same password encrypted twice is not
        // recognisably the same password. If this ever starts failing, the
        // nonce has become deterministic and the (key, nonce) reuse bound is
        // no longer theoretical.
        assert_ne!(
            b.seal("proxy-1", "hunter2").unwrap(),
            b.seal("proxy-1", "hunter2").unwrap()
        );
    }

    #[test]
    fn a_sealed_value_is_pinned_to_its_aad() {
        let b = SecretBox::new(&key());
        let sealed = b.seal("proxy-1", "hunter2").unwrap();
        // The realistic attack is not breaking the cipher, it is copying a
        // working password onto a proxy the attacker controls.
        let err = b.open("proxy-2", &sealed).unwrap_err();
        assert_eq!(err, CryptoError::Open);
    }

    #[test]
    fn the_wrong_key_does_not_open_it() {
        let sealed = SecretBox::new(&key()).seal("proxy-1", "hunter2").unwrap();
        let other = SecretBox::new(&MasterKey::from_bytes([8u8; 32]));
        assert_eq!(
            other.open("proxy-1", &sealed).unwrap_err(),
            CryptoError::Open
        );
    }

    #[test]
    fn tampering_is_detected() {
        let b = SecretBox::new(&key());
        let sealed = b.seal("proxy-1", "hunter2").unwrap();

        // Flip one hex digit in the ciphertext body.
        let mut chars: Vec<char> = sealed.chars().collect();
        let last = chars.len() - 2;
        chars[last] = if chars[last] == 'a' { 'b' } else { 'a' };
        let flipped: String = chars.into_iter().collect();
        assert_eq!(b.open("proxy-1", &flipped).unwrap_err(), CryptoError::Open);
    }

    #[test]
    fn truncating_the_ciphertext_is_detected() {
        let b = SecretBox::new(&key());
        let sealed = b.seal("proxy-1", "hunter2").unwrap();

        // Chopping a single byte leaves the blob above the length floor, so
        // this is caught by the tag rather than by the length check. The
        // shifted tag is the only thing giving it away, which is the point.
        let short = &sealed[..sealed.len() - 2];
        assert_eq!(b.open("proxy-1", short).unwrap_err(), CryptoError::Open);
    }

    #[test]
    fn a_blob_shorter_than_a_nonce_and_a_tag_is_rejected_on_length() {
        let b = SecretBox::new(&key());
        let sealed = b.seal("proxy-1", "hunter2").unwrap();
        // Keep only the nonce: not enough bytes to carry a tag, so this must
        // be refused before the cipher is ever handed the buffer.
        let body = sealed.strip_prefix("v1:").unwrap();
        let nonce_only = format!("v1:{}", &body[..NONCE_LEN * 2]);
        assert_eq!(
            b.open("proxy-1", &nonce_only).unwrap_err(),
            CryptoError::Malformed
        );
    }

    #[test]
    fn a_blob_without_the_version_prefix_is_rejected() {
        let b = SecretBox::new(&key());
        let sealed = b.seal("proxy-1", "hunter2").unwrap();
        let unversioned = sealed.split_once(':').unwrap().1.to_string();
        assert_eq!(
            b.open("proxy-1", &unversioned).unwrap_err(),
            CryptoError::UnknownFormat
        );
    }

    #[test]
    fn keys_round_trip_through_hex() {
        let k = MasterKey::generate();
        assert_eq!(
            MasterKey::from_hex(&k.to_hex()).unwrap().as_bytes(),
            k.as_bytes()
        );
    }

    #[test]
    fn a_malformed_key_is_rejected() {
        assert!(matches!(
            MasterKey::from_hex("abc"),
            Err(CryptoError::BadKeyLength { got: 3 })
        ));
        assert!(matches!(
            MasterKey::from_hex(&"z".repeat(64)),
            Err(CryptoError::BadHex(_))
        ));
    }

    #[test]
    fn generated_keys_differ() {
        assert_ne!(
            MasterKey::generate().as_bytes(),
            MasterKey::generate().as_bytes()
        );
    }

    #[test]
    fn a_key_never_prints_itself() {
        // A panic message or a `tracing` field would otherwise carry the key.
        assert_eq!(format!("{:?}", key()), "MasterKey(<redacted>)");
    }
}

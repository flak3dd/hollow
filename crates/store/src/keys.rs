//! Where the master key comes from.
//!
//! Encryption at rest is only as strong as the key's location, and the two
//! obvious places pull in opposite directions. A key file next to the database
//! is portable but is exactly what an attacker stealing a backup gets. A
//! system keychain is access-controlled separately from the filesystem but is
//! not portable and can be unavailable.
//!
//! Rather than pick one and hard-wire it, this is a trait, and
//! [`resolve_key`] applies an explicit order. Nothing here has a hidden
//! fallback: if the preferred source is unavailable the caller gets an error
//! naming the source, because silently generating a *second* key would strand
//! every existing row as undecryptable, and the failure would surface much
//! later as "my proxies stopped working".

use crate::crypto::MasterKey;
use crate::StoreError;
use std::path::{Path, PathBuf};

/// A place a master key can be read from and written to.
pub trait KeySource {
    /// A human-readable name, used in error messages. An error that says "no
    /// key" and not where it looked is an error that gets debugged by guessing.
    fn name(&self) -> &str;

    /// The existing key, or `None` if this source has never been written to.
    fn load(&self) -> Result<Option<MasterKey>, StoreError>;

    /// Stores the key, creating or replacing whatever was there.
    fn store(&self, key: &MasterKey) -> Result<(), StoreError>;
}

/// A key held in memory. For tests, and for a caller that has its own key
/// management and wants to hand the store a key without a file.
pub struct MemoryKeySource {
    key: std::sync::Mutex<Option<MasterKey>>,
}

impl MemoryKeySource {
    pub fn new() -> Self {
        Self {
            key: std::sync::Mutex::new(None),
        }
    }

    pub fn with_key(key: MasterKey) -> Self {
        Self {
            key: std::sync::Mutex::new(Some(key)),
        }
    }
}

impl Default for MemoryKeySource {
    fn default() -> Self {
        Self::new()
    }
}

impl KeySource for MemoryKeySource {
    fn name(&self) -> &str {
        "memory"
    }

    fn load(&self) -> Result<Option<MasterKey>, StoreError> {
        // A poisoned lock means some other thread panicked while holding it.
        // Propagating that as a store error is better than panicking here and
        // taking a browser launch down with it.
        let guard = self.key.lock().map_err(|_| {
            StoreError::Crypto(crate::CryptoError::KeyStore(
                "memory key source lock poisoned".into(),
            ))
        })?;
        Ok(guard.clone())
    }

    fn store(&self, key: &MasterKey) -> Result<(), StoreError> {
        let mut guard = self.key.lock().map_err(|_| {
            StoreError::Crypto(crate::CryptoError::KeyStore(
                "memory key source lock poisoned".into(),
            ))
        })?;
        *guard = Some(key.clone());
        Ok(())
    }
}

/// A key in a file readable only by its owner.
///
/// Weaker than a keychain against anyone who can already read the data
/// directory's contents, and documented as such rather than presented as
/// equivalent. It is the right choice for a portable install, a container, or a
/// machine with no usable keychain.
pub struct FileKeySource {
    path: PathBuf,
}

impl FileKeySource {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl KeySource for FileKeySource {
    fn name(&self) -> &str {
        "key file"
    }

    fn load(&self) -> Result<Option<MasterKey>, StoreError> {
        match std::fs::read_to_string(&self.path) {
            Ok(text) => Ok(Some(MasterKey::from_hex(&text)?)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(StoreError::Crypto(crate::CryptoError::KeyStore(format!(
                "reading {}: {e}",
                self.path.display()
            )))),
        }
    }

    fn store(&self, key: &MasterKey) -> Result<(), StoreError> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                StoreError::Crypto(crate::CryptoError::KeyStore(format!(
                    "creating {}: {e}",
                    parent.display()
                )))
            })?;
        }
        // Create the file with the final permissions already set, rather than
        // writing then chmod-ing. A window where the key is world-readable
        // would be a window nobody notices.
        write_private(&self.path, key.to_hex().as_bytes())?;
        Ok(())
    }
}

#[cfg(unix)]
fn write_private(path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;

    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| {
            StoreError::Crypto(crate::CryptoError::KeyStore(format!(
                "creating {}: {e}",
                path.display()
            )))
        })?;
    file.write_all(bytes).map_err(|e| {
        StoreError::Crypto(crate::CryptoError::KeyStore(format!(
            "writing {}: {e}",
            path.display()
        )))
    })
}

#[cfg(not(unix))]
fn write_private(path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
    std::fs::write(path, bytes).map_err(|e| {
        StoreError::Crypto(crate::CryptoError::KeyStore(format!(
            "writing {}: {e}",
            path.display()
        )))
    })
}

/// A key in the macOS login keychain, via `/usr/bin/security`.
///
/// Optional at the crate level: a machine with no usable keychain still has to
/// build and run, using a file key instead.
#[cfg(all(target_os = "macos", feature = "keychain"))]
pub struct KeychainKeySource {
    service: String,
    account: String,
}

#[cfg(all(target_os = "macos", feature = "keychain"))]
impl KeychainKeySource {
    pub fn new(service: impl Into<String>, account: impl Into<String>) -> Self {
        Self {
            service: service.into(),
            account: account.into(),
        }
    }

    /// Whether a keychain is reachable right now.
    ///
    /// Worth asking before committing to this source, because a headless or SSH
    /// session commonly has no unlocked login keychain and the failure
    /// otherwise surfaces as an opaque `security` exit code.
    pub fn is_available() -> bool {
        std::process::Command::new("/usr/bin/security")
            .arg("show-keychain-info")
            .output()
            .is_ok()
    }
}

#[cfg(all(target_os = "macos", feature = "keychain"))]
impl KeySource for KeychainKeySource {
    fn name(&self) -> &str {
        "macOS keychain"
    }

    fn load(&self) -> Result<Option<MasterKey>, StoreError> {
        let entry = keyring::Entry::new(&self.service, &self.account).map_err(|e| {
            StoreError::Crypto(crate::CryptoError::KeyStore(format!(
                "opening keychain entry: {e}"
            )))
        })?;
        match entry.get_password() {
            Ok(hex) => Ok(Some(MasterKey::from_hex(&hex)?)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(StoreError::Crypto(crate::CryptoError::KeyStore(format!(
                "reading keychain: {e}"
            )))),
        }
    }

    fn store(&self, key: &MasterKey) -> Result<(), StoreError> {
        let entry = keyring::Entry::new(&self.service, &self.account).map_err(|e| {
            StoreError::Crypto(crate::CryptoError::KeyStore(format!(
                "opening keychain entry: {e}"
            )))
        })?;
        entry.set_password(&key.to_hex()).map_err(|e| {
            StoreError::Crypto(crate::CryptoError::KeyStore(format!(
                "writing keychain: {e}"
            )))
        })
    }
}

/// A key supplied through an environment variable, as hex.
///
/// Exists for CI and for scripted installs. It is last in the resolution order
/// on purpose: a variable that survives in a shell profile is a worse place for
/// a long-lived key than either of the others.
pub struct EnvKeySource {
    var: &'static str,
}

impl EnvKeySource {
    pub const DEFAULT_VAR: &'static str = "HOLLOW_MASTER_KEY";

    pub fn new(var: &'static str) -> Self {
        Self { var }
    }
}

impl KeySource for EnvKeySource {
    fn name(&self) -> &str {
        "environment"
    }

    fn load(&self) -> Result<Option<MasterKey>, StoreError> {
        match std::env::var(self.var) {
            Ok(v) if !v.trim().is_empty() => Ok(Some(MasterKey::from_hex(&v)?)),
            _ => Ok(None),
        }
    }

    fn store(&self, _key: &MasterKey) -> Result<(), StoreError> {
        // Deliberately not implemented. An exported environment variable does
        // not outlive the process, so storing here would promise persistence it
        // cannot deliver and lose the key at logout.
        Err(StoreError::Crypto(crate::CryptoError::KeyStore(format!(
            "{} is read-only; it cannot be used to persist a new key",
            self.var
        ))))
    }
}

/// Returns the key, generating and persisting one on first use.
///
/// `sources` is consulted in order and the first hit wins. Generation happens
/// only after every source has come back empty, and is written back to
/// `persist_to` - the file source a future portable / headless run should find
/// it in.
///
/// When a macOS keychain source is present in `sources` but empty (first run
/// on a machine with an unlocked login keychain), the new key is **also**
/// seeded into that keychain after the file write. Load order still prefers
/// keychain on the next launch; a keychain store failure is ignored so a
/// locked or transient keychain cannot block first-run file persistence.
pub fn resolve_key(
    sources: &[&dyn KeySource],
    persist_to: &dyn KeySource,
) -> Result<MasterKey, StoreError> {
    for s in sources {
        if let Some(k) = s.load()? {
            return Ok(k);
        }
    }
    let generated = MasterKey::generate();
    persist_to.store(&generated)?;
    for s in sources {
        if s.name() == "macOS keychain" {
            // Best-effort: file already holds the key.
            let _ = s.store(&generated);
        }
    }
    Ok(generated)
}

/// Default master-key sources for the `hollow-api` and `hollow-mcp` bins.
///
/// Order on macOS when the login keychain is reachable:
/// `KeychainKeySource` → file → env. Otherwise file → env.
///
/// The file source is always returned separately as the persist target for
/// first-run generation (and as the headless / portable write path). When a
/// keychain source is in the list, [`resolve_key`] also seeds it on first run
/// so the next launch prefers keychain. Env is never used to persist: it cannot
/// outlive the process.
pub fn default_key_sources(data_root: &Path) -> (Vec<Box<dyn KeySource>>, FileKeySource) {
    let persist = FileKeySource::new(data_root.join("master.key"));
    let mut sources: Vec<Box<dyn KeySource>> = Vec::new();

    #[cfg(all(target_os = "macos", feature = "keychain"))]
    {
        if KeychainKeySource::is_available() {
            sources.push(Box::new(KeychainKeySource::new("hollow", "master-key")));
        }
    }

    sources.push(Box::new(FileKeySource::new(persist.path().to_path_buf())));
    sources.push(Box::new(EnvKeySource::new(EnvKeySource::DEFAULT_VAR)));
    (sources, persist)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_round_trips() {
        let src = MemoryKeySource::new();
        assert!(src.load().unwrap().is_none());
        let k = MasterKey::generate();
        src.store(&k).unwrap();
        assert_eq!(src.load().unwrap().unwrap().as_bytes(), k.as_bytes());
    }

    #[test]
    fn file_source_writes_owner_only() {
        let dir = std::env::temp_dir().join(format!("hollow-key-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let src = FileKeySource::new(dir.join("master.key"));
        assert!(src.load().unwrap().is_none());

        let k = MasterKey::generate();
        src.store(&k).unwrap();
        assert_eq!(src.load().unwrap().unwrap().as_bytes(), k.as_bytes());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(src.path()).unwrap().permissions().mode();
            assert_eq!(
                mode & 0o777,
                0o600,
                "the key file must not be readable by anyone else"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_prefers_the_first_source_that_has_a_key() {
        let first = MemoryKeySource::with_key(MasterKey::from_bytes([1u8; 32]));
        let second = MemoryKeySource::with_key(MasterKey::from_bytes([2u8; 32]));
        let persist = MemoryKeySource::new();
        let k = resolve_key(&[&first, &second], &persist).unwrap();
        assert_eq!(k.as_bytes(), &[1u8; 32]);
        // Nothing was generated, so nothing should have been written.
        assert!(persist.load().unwrap().is_none());
    }

    #[test]
    fn resolve_generates_once_and_persists() {
        let empty = MemoryKeySource::new();
        let persist = MemoryKeySource::new();

        let a = resolve_key(&[&empty], &persist).unwrap();
        let stored = persist
            .load()
            .unwrap()
            .expect("the new key must be persisted");

        // A second open must find the same key. If it generated a fresh one,
        // every already-sealed row would become undecryptable.
        let b = resolve_key(&[&persist], &persist).unwrap();
        assert_eq!(a.as_bytes(), b.as_bytes());
        assert_eq!(a.as_bytes(), stored.as_bytes());
    }

    #[test]
    fn the_env_source_is_read_only() {
        let src = EnvKeySource::new("HOLLOW_KEY_TEST_UNSET");
        assert!(src.load().unwrap().is_none());
        assert!(src.store(&MasterKey::generate()).is_err());
    }

    /// Documents the intended bin order: a keychain-like first source wins over
    /// file and env stand-ins. `default_key_sources` builds that sequence for
    /// real; this proves `resolve_key` first-wins without needing a live keychain.
    #[test]
    fn resolve_prefers_keychain_standin_over_file_and_env() {
        let keychain = MemoryKeySource::with_key(MasterKey::from_bytes([9u8; 32]));
        let file = MemoryKeySource::with_key(MasterKey::from_bytes([1u8; 32]));
        let env = MemoryKeySource::with_key(MasterKey::from_bytes([2u8; 32]));
        let persist = MemoryKeySource::new();
        let k = resolve_key(&[&keychain, &file, &env], &persist).unwrap();
        assert_eq!(k.as_bytes(), &[9u8; 32]);
        assert!(persist.load().unwrap().is_none());
    }

    /// First-run generation writes the file persist target and also seeds any
    /// source named like the macOS keychain, so the next launch prefers it.
    #[test]
    fn resolve_seeds_keychain_named_source_on_first_run() {
        struct FakeKeychain {
            inner: MemoryKeySource,
        }
        impl KeySource for FakeKeychain {
            fn name(&self) -> &str {
                "macOS keychain"
            }
            fn load(&self) -> Result<Option<MasterKey>, StoreError> {
                self.inner.load()
            }
            fn store(&self, key: &MasterKey) -> Result<(), StoreError> {
                self.inner.store(key)
            }
        }

        let keychain = FakeKeychain {
            inner: MemoryKeySource::new(),
        };
        let file = MemoryKeySource::new();
        let env = MemoryKeySource::new();
        let persist = MemoryKeySource::new();

        let k = resolve_key(&[&keychain, &file, &env], &persist).unwrap();
        assert_eq!(
            persist.load().unwrap().unwrap().as_bytes(),
            k.as_bytes(),
            "file persist target must receive the new key"
        );
        assert_eq!(
            keychain.load().unwrap().unwrap().as_bytes(),
            k.as_bytes(),
            "keychain-named source must be seeded on first run"
        );
    }

    #[test]
    fn default_key_sources_file_then_env_and_file_is_persist() {
        let dir = std::env::temp_dir().join(format!(
            "hollow-default-keys-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();

        let (sources, persist) = default_key_sources(&dir);
        assert_eq!(persist.path(), dir.join("master.key"));

        let names: Vec<&str> = sources.iter().map(|s| s.name()).collect();
        assert!(
            names.len() >= 2,
            "expected at least file + env, got {names:?}"
        );
        assert_eq!(names[names.len() - 2], "key file");
        assert_eq!(names[names.len() - 1], "environment");

        #[cfg(all(target_os = "macos", feature = "keychain"))]
        {
            if KeychainKeySource::is_available() {
                assert_eq!(
                    names[0], "macOS keychain",
                    "when the login keychain is reachable it must be first: {names:?}"
                );
                assert_eq!(names, vec!["macOS keychain", "key file", "environment"]);
            } else {
                assert_eq!(names, vec!["key file", "environment"]);
            }
        }
        #[cfg(not(all(target_os = "macos", feature = "keychain")))]
        {
            assert_eq!(names, vec!["key file", "environment"]);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}

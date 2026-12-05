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

// Only the keychain source needs a clock, and only it (and the tests of the
// deadline it uses) should pull one into a build that has no keychain.
#[cfg(any(all(target_os = "macos", feature = "keychain"), test))]
use std::time::Duration;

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

/// How long a keychain call may take before startup stops waiting for it.
///
/// The keychain is reached through synchronous IPC into securityd, which stops
/// answering while it is waiting for a prompt the caller can never show. On the
/// machine this was diagnosed on, `security show-keychain-info` took 5.8s and
/// the key read never returned at all, so *both* keychain calls need a bound.
///
/// One second, because a healthy keychain answers in tens of milliseconds and
/// this budget is paid before the server writes its token file: the app gives a
/// starting server twelve seconds for that file and for `/healthz`, and giving
/// up here has to leave the file key - which is the same key, seeded alongside
/// the keychain on first run - enough room to answer inside it.
#[cfg(all(target_os = "macos", feature = "keychain"))]
const KEYCHAIN_DEADLINE: Duration = Duration::from_secs(1);

/// Set to switch the keychain off even when `HOLLOW_USE_KEYCHAIN` is enabled.
#[allow(dead_code)]
pub const NO_KEYCHAIN: &str = "HOLLOW_NO_KEYCHAIN";

/// Opt-in switch to enable macOS Legacy Keychain master-key lookup/seeding.
///
/// Off by default because `hollow-api`, `hollow-mcp`, and `hollow-node` are
/// unprovisioned helper binaries: probing `login.keychain-db` by default pops
/// repeated modal `securityd` dialogs across rebuilds and MCP spawns while
/// `<data_root>/master.key` (`0600`) already holds the authoritative key.
#[allow(dead_code)]
pub const USE_KEYCHAIN: &str = "HOLLOW_USE_KEYCHAIN";

/// Whether an on/off environment variable is set to something like "yes".
///
/// Absent means off. `1`, `true`, `yes` and `on` (any case) mean on, so an
/// operator does not have to remember that this one variable wants a literal
/// "1" - the reason the opt-in switch existed was exactly that guessing game.
#[cfg(any(all(target_os = "macos", feature = "keychain"), test))]
fn env_flag(name: &str) -> bool {
    match std::env::var(name) {
        Ok(v) => matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
        Err(_) => false,
    }
}

/// Runs `work` on a helper thread and waits at most `deadline` for the result.
///
/// The call this wraps cannot be cancelled, so giving up abandons the thread
/// rather than interrupting it. That is the point: the alternative is holding
/// the whole process hostage to a prompt that may never be answered, which is
/// how `hollow-api` came to bind no port and answer no `/healthz` while the app
/// that launched it counted down to "the server timed out".
#[cfg(any(all(target_os = "macos", feature = "keychain"), test))]
fn bounded<T: Send + 'static>(
    deadline: Duration,
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("hollow-keychain".into())
        .spawn(move || {
            // A send failure only means the caller stopped waiting; the value
            // is dropped and the thread ends.
            let _ = tx.send(work());
        })
        .ok()?;
    rx.recv_timeout(deadline).ok()
}

/// A key in the macOS login keychain, via `/usr/bin/security`.
///
/// Optional at the crate level: a machine with no usable keychain still has to
/// build and run, using a file key instead.
#[cfg(all(target_os = "macos", feature = "keychain"))]
pub struct KeychainKeySource {
    service: String,
    account: String,
    /// Set once a call in this process has already run out its deadline.
    ///
    /// A first run generates a key and also seeds the keychain. Without this,
    /// a keychain that never answers would spend the deadline twice on that
    /// first start - once to find nothing, once to try to write - and the
    /// second two seconds is enough to push the token file past the wait the
    /// app gives it before deciding the server is never coming up.
    wedged: std::sync::atomic::AtomicBool,
}

#[cfg(all(target_os = "macos", feature = "keychain"))]
impl KeychainKeySource {
    pub fn new(service: impl Into<String>, account: impl Into<String>) -> Self {
        Self {
            service: service.into(),
            account: account.into(),
            wedged: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// Whether a keychain is reachable right now.
    ///
    /// Worth asking before committing to this source, because a headless or SSH
    /// session commonly has no unlocked login keychain and the failure
    /// otherwise surfaces as an opaque `security` exit code.
    ///
    /// Bounded and judged on the exit status. It shells out to `security`,
    /// which talks to the same securityd the key read does, so the question
    /// can hang exactly like the read it is meant to gate; and `security`
    /// exiting non-zero has answered "no keychain", which is not available.
    ///
    /// Asking is opt-*out*: the keychain is preferred whenever it answers,
    /// which is what the documentation promises and what a GUI launch on a
    /// logged-in Mac looks like. The old opt-in switch (`HOLLOW_USE_KEYCHAIN`)
    /// was set by nothing in the tree, so this source was reachable only in
    /// tests - the file key always answered in practice. [`NO_KEYCHAIN`] is
    /// the escape hatch, for CI, containers, and an SSH session where the
    /// probe is pure latency.
    pub fn is_available() -> bool {
        if !env_flag(USE_KEYCHAIN) || env_flag(NO_KEYCHAIN) {
            return false;
        }
        let answered = bounded(KEYCHAIN_DEADLINE, || {
            std::process::Command::new("/usr/bin/security")
                .arg("show-keychain-info")
                .output()
                .map(|out| out.status.success())
                .unwrap_or(false)
        });
        match answered {
            Some(true) => true,
            // Answered "no keychain": the headless / SSH case. Worth one line,
            // because the source of the key is otherwise invisible until a
            // credential fails to unseal.
            Some(false) => {
                tracing::info!("no reachable login keychain; the key file answers instead");
                false
            }
            None => {
                tracing::warn!(
                    deadline = ?KEYCHAIN_DEADLINE,
                    "the keychain did not answer; the key file answers instead"
                );
                false
            }
        }
    }

    /// True once this process has already given up on the keychain.
    fn already_wedged(&self) -> bool {
        self.wedged.load(std::sync::atomic::Ordering::Relaxed)
    }
}

#[cfg(all(target_os = "macos", feature = "keychain"))]
impl KeySource for KeychainKeySource {
    fn name(&self) -> &str {
        "macOS keychain"
    }

    fn load(&self) -> Result<Option<MasterKey>, StoreError> {
        if self.already_wedged() {
            return Ok(None);
        }
        let service = self.service.clone();
        let account = self.account.clone();
        match bounded(KEYCHAIN_DEADLINE, move || read_password(&service, &account)) {
            Some(Ok(Some(hex))) => Ok(Some(MasterKey::from_hex(&hex)?)),
            Some(Ok(None)) => Ok(None),
            Some(Err(e)) => Err(key_error(e)),
            None => {
                // Reported as "this source has nothing", which is what lets the
                // file key behind it answer and the server bind. Saying so
                // matters: the key in use is then not the one this source
                // would have given, and this line is the only thing that says
                // why. Sticky, so the seeding write on first run does not
                // spend the deadline a second time.
                self.wedged
                    .store(true, std::sync::atomic::Ordering::Relaxed);
                tracing::warn!(
                    deadline = ?KEYCHAIN_DEADLINE,
                    "the keychain did not answer; falling through to the next key source"
                );
                Ok(None)
            }
        }
    }

    fn store(&self, key: &MasterKey) -> Result<(), StoreError> {
        if self.already_wedged() {
            return Err(key_error(format!(
                "the keychain did not answer within {KEYCHAIN_DEADLINE:?}; not written to it"
            )));
        }
        let service = self.service.clone();
        let account = self.account.clone();
        let hex = key.to_hex();
        match bounded(KEYCHAIN_DEADLINE, move || {
            write_password(&service, &account, &hex)
        }) {
            Some(Ok(())) => Ok(()),
            Some(Err(e)) => Err(key_error(e)),
            None => {
                self.wedged
                    .store(true, std::sync::atomic::Ordering::Relaxed);
                tracing::warn!(
                    deadline = ?KEYCHAIN_DEADLINE,
                    "the keychain did not answer; the key was not written to it"
                );
                Err(key_error(format!(
                    "the keychain did not answer within {KEYCHAIN_DEADLINE:?}"
                )))
            }
        }
    }
}

/// A key-store error naming the source, so a failure says where it came from.
#[cfg(all(target_os = "macos", feature = "keychain"))]
fn key_error(message: impl Into<String>) -> StoreError {
    StoreError::Crypto(crate::CryptoError::KeyStore(message.into()))
}

/// Reads the stored key, or `None` when the entry does not exist.
///
/// The error is flattened to a `String` so the result can cross the helper
/// thread in [`bounded`] without pulling `keyring`'s error type into its bounds.
#[cfg(all(target_os = "macos", feature = "keychain"))]
fn read_password(service: &str, account: &str) -> Result<Option<String>, String> {
    let entry = keyring::Entry::new(service, account)
        .map_err(|e| format!("opening keychain entry: {e}"))?;
    match entry.get_password() {
        Ok(hex) => Ok(Some(hex)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(format!("reading keychain: {e}")),
    }
}

#[cfg(all(target_os = "macos", feature = "keychain"))]
fn write_password(service: &str, account: &str, hex: &str) -> Result<(), String> {
    let entry = keyring::Entry::new(service, account)
        .map_err(|e| format!("opening keychain entry: {e}"))?;
    entry
        .set_password(hex)
        .map_err(|e| format!("writing keychain: {e}"))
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
    pub const DEFAULT_FILE_VAR: &'static str = "HOLLOW_MASTER_KEY_FILE";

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
            Ok(v) if !v.trim().is_empty() => return Ok(Some(MasterKey::from_hex(&v)?)),
            _ => {}
        }
        if self.var == Self::DEFAULT_VAR {
            if let Ok(path_str) = std::env::var(Self::DEFAULT_FILE_VAR) {
                let trimmed = path_str.trim();
                if !trimmed.is_empty() {
                    let text = std::fs::read_to_string(trimmed).map_err(|e| {
                        StoreError::Crypto(crate::CryptoError::KeyStore(format!(
                            "reading {} ({}): {e}",
                            Self::DEFAULT_FILE_VAR,
                            trimmed
                        )))
                    })?;
                    return Ok(Some(MasterKey::from_hex(text.trim())?));
                }
            }
        }
        Ok(None)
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
    Ok(resolve_key_with_source(sources, persist_to)?.key)
}

/// The key, plus where it came from.
///
/// The source matters because the two obvious failures have opposite fixes: a
/// key that stopped coming from the keychain (a locked login keychain, a prompt
/// nobody answered, a `HOLLOW_NO_KEYCHAIN` in the environment) means the file
/// key is in use, and a key that changed means every sealed value written
/// before the change is unopenable. Both used to be invisible - the only
/// symptom was a proxy credential failing to unseal much later. Naming the
/// source lets a caller say which of the two it is looking at.
#[derive(Debug, Clone)]
pub struct ResolvedKey {
    pub key: MasterKey,
    /// The [`KeySource::name`] that answered, or a description of the
    /// first-run generation.
    pub source: String,
}

/// As [`resolve_key`], keeping the name of the source that answered.
pub fn resolve_key_with_source(
    sources: &[&dyn KeySource],
    persist_to: &dyn KeySource,
) -> Result<ResolvedKey, StoreError> {
    for s in sources {
        if let Some(key) = s.load()? {
            return Ok(ResolvedKey {
                key,
                source: s.name().to_string(),
            });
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
    Ok(ResolvedKey {
        key: generated,
        source: format!("newly generated (persisted to {})", persist_to.name()),
    })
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

    // The keychain leads when one is compiled in and actually answers. It is
    // the only source that survives the data root being copied or moved, so it
    // should win when it can; when it cannot, the file is asked next and the
    // result is identical to a build without the feature.
    #[cfg(all(target_os = "macos", feature = "keychain"))]
    let keychain: Option<Box<dyn KeySource>> = if KeychainKeySource::is_available() {
        Some(Box::new(KeychainKeySource::new("hollow", "master-key")))
    } else {
        None
    };
    #[cfg(not(all(target_os = "macos", feature = "keychain")))]
    let keychain: Option<Box<dyn KeySource>> = None;

    let file: Box<dyn KeySource> = Box::new(FileKeySource::new(persist.path().to_path_buf()));
    let env: Box<dyn KeySource> = Box::new(EnvKeySource::new(EnvKeySource::DEFAULT_VAR));
    let sources: Vec<Box<dyn KeySource>> = keychain.into_iter().chain([file, env]).collect();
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

    /// The switch that turns the keychain off has to read the spellings people
    /// actually export, not just a literal "1": the old opt-*in* switch was one
    /// of the reasons nothing ever used the keychain.
    #[test]
    fn an_on_off_variable_reads_the_usual_spellings() {
        let name = "HOLLOW_ENV_FLAG_TEST";
        assert!(!env_flag(name), "absent means off");
        for on in ["1", "true", "TRUE", " yes ", "on"] {
            std::env::set_var(name, on);
            assert!(env_flag(name), "{on:?} must mean on");
        }
        for off in ["0", "false", "no", "", "2"] {
            std::env::set_var(name, off);
            assert!(!env_flag(name), "{off:?} must mean off");
        }
        std::env::remove_var(name);
    }

    /// A caller that logs where the key came from must get the source that
    /// actually answered - this is the line that distinguishes "the keychain
    /// stopped answering" from "the key changed".
    #[test]
    fn the_source_that_answered_is_named() {
        let hit = MemoryKeySource::with_key(MasterKey::from_bytes([3u8; 32]));
        let empty = MemoryKeySource::new();
        let persist = MemoryKeySource::new();

        let r = resolve_key_with_source(&[&empty, &hit], &persist).unwrap();
        assert_eq!(r.source, "memory");
        assert_eq!(r.key.as_bytes(), &[3u8; 32]);
    }

    /// First run names the *persist* target, because that is what the next
    /// launch will read from.
    #[test]
    fn a_generated_key_names_where_it_was_persisted() {
        let empty = MemoryKeySource::new();
        let persist = MemoryKeySource::new();
        let r = resolve_key_with_source(&[&empty], &persist).unwrap();
        assert!(
            r.source.starts_with("newly generated"),
            "got {:?}",
            r.source
        );
        assert!(r.source.contains("memory"), "got {:?}", r.source);
        assert_eq!(
            persist.load().unwrap().unwrap().as_bytes(),
            r.key.as_bytes()
        );
    }

    /// The deadline is the whole fix: a call that never returns must not be
    /// waited on for longer than it is worth.
    #[test]
    fn a_bounded_call_returns_a_result_that_arrives_in_time() {
        assert_eq!(bounded(Duration::from_secs(5), || 7u8), Some(7));
    }

    /// A keychain that never answers costs the deadline, not the startup.
    #[test]
    fn a_bounded_call_gives_up_on_a_call_that_never_returns() {
        let start = std::time::Instant::now();
        let got = bounded(Duration::from_millis(50), || {
            std::thread::sleep(Duration::from_secs(30));
            7u8
        });
        assert_eq!(got, None, "a call that never returns must not produce one");
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the wait must end at the deadline, not with the call: {:?}",
            start.elapsed()
        );
    }

    /// The fault this deadline exists for, at the level the bins see it: a
    /// keychain that stops answering is treated as an empty source, so the file
    /// key behind it is what the server starts with.
    #[test]
    fn a_wedged_keychain_falls_through_to_the_file_key() {
        struct Wedged;
        impl KeySource for Wedged {
            fn name(&self) -> &str {
                "macOS keychain"
            }
            fn load(&self) -> Result<Option<MasterKey>, StoreError> {
                Ok(bounded(Duration::from_millis(50), || {
                    std::thread::sleep(Duration::from_secs(30));
                    MasterKey::from_bytes([9u8; 32])
                }))
            }
            fn store(&self, _key: &MasterKey) -> Result<(), StoreError> {
                Ok(())
            }
        }

        let wedged = Wedged;
        let file = MemoryKeySource::with_key(MasterKey::from_bytes([4u8; 32]));
        let persist = MemoryKeySource::new();
        let k = resolve_key(&[&wedged, &file], &persist).unwrap();
        assert_eq!(
            k.as_bytes(),
            &[4u8; 32],
            "the file key must answer when the keychain does not"
        );
        assert!(
            persist.load().unwrap().is_none(),
            "falling through is not a reason to generate and persist a second key"
        );
    }
}

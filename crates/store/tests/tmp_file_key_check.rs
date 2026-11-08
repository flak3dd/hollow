//! Throwaway check: does the on-disk `master.key` file decrypt the live database?
//!
//! Run with `HOLLOW_DATA_DIR=... cargo test -p hollow-store --test tmp_file_key_check -- --ignored`.
//!
//! `#[ignore]` because it is the only test here that reads a *real* data
//! directory: without the variable set it panics, which would make the default
//! `cargo test --workspace` red for everyone who has not exported it.

use std::path::PathBuf;

#[test]
#[ignore = "reads a live data directory; set HOLLOW_DATA_DIR and pass --ignored"]
fn file_key_opens_live_database() {
    let root =
        PathBuf::from(std::env::var("HOLLOW_DATA_DIR").expect("HOLLOW_DATA_DIR must be set"));
    let hex = std::fs::read_to_string(root.join("master.key")).expect("read master.key");
    let key = hollow_store::MasterKey::from_hex(&hex).expect("master.key is valid hex");
    let secrets = hollow_store::SecretBox::new(&key);

    let conn = hollow_store::open(&root.join("hollow.db"), &secrets).expect("open with file key");
    let profiles = hollow_store::list_profiles(&conn).expect("decrypt profiles");
    let proxies = hollow_store::ProxyStore::new(&conn, &secrets)
        .list()
        .expect("decrypt proxies");

    println!(
        "file key OK: {} profiles, {} proxies",
        profiles.len(),
        proxies.len()
    );
    assert!(
        !profiles.is_empty(),
        "expected the live profiles to decrypt"
    );
}

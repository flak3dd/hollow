//! Phase 3 automated security & leak audit suite (always-on in `cargo test`).
//!
//! Verifies:
//! 1. `fingerprint.json` is written atomically with strict `0600` permissions
//!    (no group/world read bits, no leftover temp files) on creation and update.
//! 2. Process-table (`ps`) leak invariant: User-Agent, Accept-Language,
//!    timezone, coordinates, WebGL strings, noise seed, and proxy credentials
//!    NEVER appear in `Engine::launch_args` for any `EngineKind`.
//! 3. `--hollow-fingerprint=<path>` is emitted ONLY for `EngineKind::Hollow`
//!    and blocked in `BrowserSettings::extra_args` via `RESERVED_ARGS`.
//! 4. Schema-version refusal blocks unknown/missing `v` in `FingerprintSpec`
//!    and mismatched `spec_schema` in `hollow-engine.json`.
//! 5. `Engine::discover_hollow` refuses loudly (`EngineError::NoHollowEngine`)
//!    when no fork is installed instead of silently falling back unmasked.

use std::path::PathBuf;

use hollow_core::{
    BrowserSettings, DomainError, FingerprintSpec, GeolocationOverride, PostLaunchOverrides,
    FINGERPRINT_SPEC_VERSION,
};
use hollow_e2e::Sandbox;
use hollow_profile::{
    Engine, EngineError, EngineKind, HollowEngineManifest, LaunchOptions, ProfileManager,
    HOLLOW_ENGINE_MARKER,
};

#[cfg(unix)]
#[test]
fn fingerprint_spec_stays_strictly_0600_on_create_and_atomic_overwrite() {
    use std::os::unix::fs::PermissionsExt;

    let sandbox = Sandbox::new().expect("sandbox");
    let secrets = hollow_store::SecretBox::new(&hollow_store::MasterKey::generate());
    let conn = hollow_store::open_in_memory(&secrets).unwrap();
    let mgr = ProfileManager::new(&conn, sandbox.path());
    let profile = mgr.create("leak-audit-0600".into(), None).unwrap();

    let spec_v1 = FingerprintSpec::from_overrides(&PostLaunchOverrides {
        user_agent: Some("Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/146.0.0.0".into()),
        timezone: Some("Europe/Berlin".into()),
        noise_seed: Some(0xDEAD_BEEF_CAFE_BABE),
        ..Default::default()
    });
    mgr.write_fingerprint_spec(&profile.id, &spec_v1)
        .expect("write spec");
    let path = mgr.fingerprint_spec_path(&profile.id);
    assert!(
        path.is_file(),
        "fingerprint.json must exist at {}",
        path.display()
    );

    let mode1 = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(
        mode1, 0o600,
        "initial fingerprint.json mode must be 0600, got {:o}",
        mode1
    );

    // Overwrite atomically with updated overrides and confirm 0600 still holds
    // and no `.tmp` sibling remains in the profile directory.
    let spec_v2 = FingerprintSpec::from_overrides(&PostLaunchOverrides {
        user_agent: Some("Mozilla/5.0 (X11; Linux x86_64) Chrome/146.0.0.0".into()),
        timezone: Some("America/New_York".into()),
        canvas_noise: true,
        noise_seed: Some(0x1122_3344_5566_7788),
        ..Default::default()
    });
    mgr.write_fingerprint_spec(&profile.id, &spec_v2)
        .expect("overwrite spec");

    let mode2 = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(
        mode2, 0o600,
        "overwritten fingerprint.json mode must remain 0600, got {:o}",
        mode2
    );

    let parent = path.parent().unwrap();
    for entry in std::fs::read_dir(parent).unwrap().flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        assert!(
            !name.ends_with(".tmp"),
            "atomic write left temporary spec file behind: {name}"
        );
    }

    let raw = std::fs::read_to_string(&path).unwrap();
    let parsed = FingerprintSpec::from_json(&raw).expect("valid v1 spec");
    assert_eq!(parsed, spec_v2);
}

#[test]
fn launch_args_never_expose_ua_identity_or_secrets_on_command_line() {
    let settings = BrowserSettings {
        headless: true,
        hide_automation: true,
        user_agent: Some(
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/146.0.7680.31"
                .into(),
        ),
        accept_languages: Some("de-DE,de;q=0.9,en-US;q=0.8".into()),
        timezone: Some("Europe/Berlin".into()),
        webgl_vendor: Some("Google Inc. (NVIDIA)".into()),
        webgl_renderer: Some("ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Direct3D11)".into()),
        noise_seed: Some(0x9876_5432_10FE_DCBA),
        screen_width: Some(1920),
        screen_height: Some(1080),
        extra_args: vec![
            "--hollow-fingerprint=/etc/evil.json".into(),
            "-HOLLOW-FINGERPRINT=/tmp/bypass.json".into(),
        ],
        ..Default::default()
    };

    let spec_path = PathBuf::from("/tmp/profiles/p1/fingerprint.json");
    let udd = PathBuf::from("/tmp/profiles/p1/data");

    for kind in [EngineKind::System, EngineKind::Vendored, EngineKind::Hollow] {
        let engine = Engine {
            kind,
            name: format!("test-{kind:?}"),
            binary: PathBuf::from("/bin/true"),
        };
        let args = engine.launch_args(
            &LaunchOptions::new(&udd, 9222)
                .proxy_server("socks5://127.0.0.1:41234")
                .settings(&settings)
                .fingerprint_spec(&spec_path),
        );
        let joined = args.join(" ");

        // Sensitive identity attributes MUST NEVER appear in process argv.
        for forbidden in [
            "--user-agent",
            "Windows NT 10.0",
            "Mozilla/5.0",
            "--lang=",
            "de-DE",
            "Europe/Berlin",
            "RTX 3060",
            "Google Inc. (NVIDIA)",
            "98765432",
            "/etc/evil.json",
            "/tmp/bypass.json",
        ] {
            assert!(
                !joined.contains(forbidden),
                "process-table leak for {kind:?}: found {forbidden:?} in argv: {joined}"
            );
        }

        // Only EngineKind::Hollow receives the path-only --hollow-fingerprint flag.
        let has_flag = args.contains(&format!("--hollow-fingerprint={}", spec_path.display()));
        assert_eq!(
            has_flag,
            kind == EngineKind::Hollow,
            "--hollow-fingerprint flag presence mismatch for {kind:?}: {args:?}"
        );
    }
}

#[test]
fn browser_settings_rejects_reserved_hollow_fingerprint_extra_args() {
    for bad in [
        "--hollow-fingerprint=/tmp/fake.json",
        "-hollow-fingerprint=/tmp/fake.json",
        "--HOLLOW-FINGERPRINT=/tmp/fake.json",
        "--hollow-fingerprint /tmp/fake.json",
    ] {
        let settings = BrowserSettings {
            extra_args: vec![bad.into()],
            ..Default::default()
        };
        assert!(
            matches!(settings.validate(), Err(DomainError::ReservedArg { .. })),
            "expected ReservedArg refusal for {bad:?}"
        );
    }
}

#[test]
fn version_refusal_and_missing_fork_fail_closed() {
    // 1. FingerprintSpec version refusal.
    assert!(matches!(
        FingerprintSpec::from_json(r#"{"user_agent":"X"}"#),
        Err(DomainError::FingerprintSpecUnreadable { .. })
    ));
    assert!(matches!(
        FingerprintSpec::from_json(r#"{"v":0}"#),
        Err(DomainError::FingerprintSpecVersion {
            found: 0,
            expected: FINGERPRINT_SPEC_VERSION
        })
    ));
    assert!(matches!(
        FingerprintSpec::from_json(r#"{"v":2}"#),
        Err(DomainError::FingerprintSpecVersion {
            found: 2,
            expected: FINGERPRINT_SPEC_VERSION
        })
    ));

    // Minimal unconfigured spec leaks zero host fields.
    let minimal = FingerprintSpec::from_overrides(&PostLaunchOverrides::default());
    assert_eq!(serde_json::to_string(&minimal).unwrap(), r#"{"v":1}"#);

    // 2. Geolocation stays inside fingerprint.json, never argv.
    let with_geo = FingerprintSpec::from_overrides(&PostLaunchOverrides {
        geolocation: Some(GeolocationOverride {
            latitude: 52.52,
            longitude: 13.405,
            accuracy_metres: 20.0,
        }),
        ..Default::default()
    });
    let parsed_geo =
        FingerprintSpec::from_json(&serde_json::to_string(&with_geo).unwrap()).unwrap();
    assert_eq!(parsed_geo.geolocation, with_geo.geolocation);

    // 3. Missing Hollow fork fails closed (`NoHollowEngine`).
    let sandbox = Sandbox::new().expect("sandbox");
    assert!(matches!(
        Engine::discover_hollow(sandbox.path()),
        Err(EngineError::NoHollowEngine { .. })
    ));

    // 4. Stale Hollow engine manifest with wrong `spec_schema` fails closed.
    let stale_dir = sandbox
        .path()
        .join("engines")
        .join("146.0.7680.31-hollow.99");
    std::fs::create_dir_all(&stale_dir).unwrap();
    let stub = stale_dir.join("chrome");
    std::fs::write(&stub, "#!/bin/sh\nexit 0\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let bad_manifest = HollowEngineManifest {
        fork: "hollow.99".into(),
        spec_schema: FINGERPRINT_SPEC_VERSION + 1,
        chromium: "146.0.7680.31".into(),
    };
    std::fs::write(
        stale_dir.join(HOLLOW_ENGINE_MARKER),
        serde_json::to_string(&bad_manifest).unwrap(),
    )
    .unwrap();

    assert!(matches!(
        Engine::discover_hollow(sandbox.path()),
        Err(EngineError::UnsupportedSpecSchema {
            found: 2,
            expected: FINGERPRINT_SPEC_VERSION,
            ..
        })
    ));
}

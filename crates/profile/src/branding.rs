//! Branding a browser bundle so a profile's window is identifiable.
//!
//! # Why the name comes from the bundle
//!
//! The name macOS shows for a running application - the app menu beside the
//! Apple menu, Dock, ⌘-Tab and Force Quit - is not the window title and is not
//! settable from inside the page. It is read from the bundle: `CFBundleName`
//! supplies the menu bar title and `NSRunningApplication.localizedName`
//! follows it. A browser started from `Google Chrome.app` therefore says
//! "Chrome" however many profiles it is running, and ten open profiles are ten
//! identical entries in the menu bar.
//!
//! Renaming the installed bundle in place would be cheaper, but
//! `/Applications/Google Chrome.app` is the user's own browser and must keep
//! the name it shipped with. So a profile gets its own copy under the data
//! root, named after the profile.
//!
//! # What each step is for
//!
//! * The `.app` directory is renamed to the profile name, because that is
//!   what Launch Services reads for a binary started directly.
//! * `CFBundleName` and `CFBundleDisplayName` are set to the same name, so
//!   the menu bar and the Dock agree with the directory.
//! * `CFBundleIconName` is *removed*. While it is present, macOS reads the
//!   compiled asset catalogue (`Assets.car`) in preference to `app.icns`, so
//!   replacing `app.icns` alone changes nothing - an icon swap that silently
//!   does not happen.
//! * `Contents/Resources/app.icns` is replaced with Hollow's icon.
//! * The copy is re-signed ad-hoc, keeping the browser's bundle identifier.
//!   Every edit above breaks the seal the browser shipped with, and a bundle
//!   with a broken seal is one macOS refuses to start. The signature carries no
//!   hardened runtime and no entitlements, and [`sign`] records why: both were
//!   tried against a real Chrome and both got the copy killed rather than
//!   launched.
//!
//! The inner binary keeps Chrome's own file name. Chrome resolves its
//! frameworks and resources relative to the bundle, and the helper processes
//! are addressed by framework path, so renaming the executable buys nothing
//! and risks the browser failing to find itself.
//!
//! # Cost
//!
//! A branded copy is a whole browser, so the copy is a clone (`cp -Rc`) where
//! the filesystem supports one - a couple of hundred milliseconds and no
//! space until the two diverge - and it is built once per profile, then reused
//! until Chrome or the icon changes underneath it. See [`BrandStamp`].

use crate::engine::{Engine, EngineError};
use std::path::{Path, PathBuf};
#[cfg(target_os = "macos")]
use std::process::Command;

#[cfg(target_os = "macos")]
const PLUTIL: &str = "/usr/bin/plutil";
#[cfg(target_os = "macos")]
const CODESIGN: &str = "/usr/bin/codesign";
#[cfg(target_os = "macos")]
const XATTR: &str = "/usr/bin/xattr";
#[cfg(target_os = "macos")]
const CP: &str = "/bin/cp";
#[cfg(target_os = "macos")]
const DITTO: &str = "/usr/bin/ditto";

/// The file in a profile's branding directory recording what the copy was
/// built from.
///
/// Beside the bundle rather than inside it: a file added to `Contents/` has to
/// be sealed by a signature that is written last, which makes the stamp valid
/// only for one ordering. Outside, it can be written whenever it is known and
/// read before anything else is touched.
pub const STAMP_FILE: &str = "branded.json";

/// Longest bundle name, in characters.
///
/// Not a filesystem limit - it is what keeps the name readable in the menu bar
/// and in a directory listing, and leaves room for the `.app` suffix and the
/// path around it.
const MAX_NAME: usize = 64;

/// What a branded copy was built from.
///
/// Compared field by field on the next launch. A copy is only reused when
/// every one of these still matches, so a Chrome update (new `Info.plist`) or
/// a new icon rebuilds rather than leaving a profile wearing last month's
/// browser. The profile name is part of it because renaming a profile has to
/// rename the bundle the menu bar reads.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BrandStamp {
    /// The bundle that was copied.
    pub source_bundle: PathBuf,
    /// Modification time of the source `Info.plist`, in seconds since the
    /// epoch. A browser update replaces that file and nothing else here.
    pub source_modified: u64,
    /// The name the copy was given, without `.app`.
    pub profile_name: String,
    /// The icon that was installed, when one was.
    pub icon: Option<PathBuf>,
    /// The icon's modification time, for the same reason as
    /// `source_modified`: a changed icon should not need a cache cleared.
    pub icon_modified: u64,
}

/// A browser bundle named after a profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Branded {
    /// The engine to launch: the copy's binary, still named as the browser
    /// named it.
    pub engine: Engine,
    /// The copy's bundle, i.e. `<dir>/<Profile Name>.app`.
    pub bundle: PathBuf,
    /// True when an existing copy was reused rather than rebuilt.
    pub reused: bool,
    /// True when Hollow's icon was installed.
    ///
    /// False when no icon was found, in which case the copy carries the
    /// profile's name but the browser's own icon. The name is what makes a
    /// window identifiable in the menu bar, so a missing icon is reported
    /// rather than treated as a failure.
    pub iconed: bool,
}

/// The `.app` bundle a browser binary lives in.
///
/// Found by walking up from the binary rather than by string surgery on the
/// path: a vendored engine can be extracted one directory deeper than the
/// fetch step normalises (`chrome-mac-arm64/Google Chrome.app/...`), and the
/// bundle several levels above the binary is still the thing to copy.
pub fn bundle_of(binary: &Path) -> Result<PathBuf, EngineError> {
    binary
        .ancestors()
        .find(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("app")))
        .map(Path::to_path_buf)
        .ok_or_else(|| EngineError::NotABundle {
            path: binary.to_path_buf(),
        })
}

/// The name a profile's bundle gets, without the `.app` suffix.
///
/// Sanitised because this is a profile name - free text a user typed - being
/// turned into a path component and into the string the menu bar displays.
/// `/` and `:` are the two that break it, being the path separator and the
/// separator Finder renders as one; control characters are replaced so a name
/// pasted from a spreadsheet cannot inject one. Anything left blank becomes a
/// constant rather than an app bundle named `.app`.
pub fn display_name(profile_name: &str) -> String {
    let cleaned: String = profile_name
        .chars()
        .map(|c| match c {
            '/' | ':' | '\0' => '-',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_start_matches('.');
    let out: String = trimmed.chars().take(MAX_NAME).collect();
    let out = out.trim_end().to_string();
    if out.is_empty() {
        "Hollow Profile".to_string()
    } else {
        out
    }
}

/// Builds (or reuses) a browser bundle named after `profile_name`.
///
/// `dir` is the profile's own branding directory, which owns everything under
/// it; `icon` is Hollow's `.icns`, and `None` means name the copy but leave
/// the browser's icon alone.
///
/// # Reuse
///
/// Rebuilding costs a browser copy, so an existing copy is reused when the
/// stamp beside it still describes this name, this source bundle and this
/// icon. That is also what makes a rename work: the stamp names the bundle, so
/// a new name misses it and rebuilds.
///
/// # Failure
///
/// Every step reports what the failing command said, because "branding failed"
/// is not actionable and the two interesting causes - a copy that ran out of
/// space, a signature macOS refused - read very differently.
#[cfg(not(target_os = "macos"))]
pub fn brand(
    engine: &Engine,
    _profile_name: &str,
    _dir: &Path,
    _icon: Option<&Path>,
) -> Result<Branded, EngineError> {
    Err(EngineError::NotABundle {
        path: engine.binary.clone(),
    })
}

#[cfg(target_os = "macos")]
pub fn brand(
    engine: &Engine,
    profile_name: &str,
    dir: &Path,
    icon: Option<&Path>,
) -> Result<Branded, EngineError> {
    let source = bundle_of(&engine.binary)?;
    let display = display_name(profile_name);
    let bundle = dir.join(format!("{display}.app"));
    let icon = icon.filter(|p| p.is_file());

    let stamp = BrandStamp {
        source_bundle: source.clone(),
        source_modified: mtime(&source.join("Contents").join("Info.plist")),
        profile_name: display.clone(),
        icon: icon.map(Path::to_path_buf),
        icon_modified: icon.map(mtime).unwrap_or(0),
    };
    let stamp_path = dir.join(STAMP_FILE);
    let iconed = stamp.icon.is_some();

    if read_stamp(&stamp_path).as_ref() == Some(&stamp) {
        if let Some(binary) = inner_binary(&bundle) {
            return Ok(Branded {
                engine: renamed(engine, &display, binary),
                bundle,
                reused: true,
                iconed,
            });
        }
    }

    std::fs::create_dir_all(dir).map_err(|e| EngineError::Branding {
        path: dir.to_path_buf(),
        message: format!("could not create the branding directory: {e}"),
    })?;

    // A stamp that no longer describes the copy means the copy is wrong in a
    // way that cannot be measured - a name that changed, a source that moved -
    // so it is rebuilt rather than patched. None of these edits is idempotent
    // (`plutil -remove` fails on a key that is already gone), and a half-
    // patched bundle is one that starts with the wrong name.
    if bundle.exists() {
        std::fs::remove_dir_all(&bundle).map_err(|e| EngineError::Branding {
            path: bundle.clone(),
            message: format!("could not remove the previous copy: {e}"),
        })?;
    }

    copy_bundle(&source, &bundle).map_err(|message| EngineError::Branding {
        path: bundle.clone(),
        message,
    })?;

    let plist = bundle.join("Contents").join("Info.plist");
    set_plist_string(&plist, "CFBundleName", &display)?;
    set_plist_string(&plist, "CFBundleDisplayName", &display)?;
    // Best effort: the key is Chrome's, and a browser that does not set it has
    // nothing to remove. Failure here is not a failure to brand.
    let _ = run(
        Command::new(PLUTIL)
            .args(["-remove", "CFBundleIconName"])
            .arg(&plist),
        &plist,
    );

    let iconed = match icon {
        Some(icon) => install_icon(&bundle, &plist, icon)?,
        None => false,
    };

    // The clone carries the source's extended attributes, quarantine among
    // them; a quarantined copy stops at a Gatekeeper prompt on first launch
    // instead of starting.
    let _ = run(Command::new(XATTR).arg("-cr").arg(&bundle), &bundle);

    sign(&bundle, &plist)?;

    // Only once the new copy is signed: a rename must never leave a profile
    // with no bundle to launch.
    forget_other_bundles(dir, &bundle);

    if let Err(e) = write_stamp(&stamp_path, &stamp) {
        // Not fatal - the copy is correct, it will just be rebuilt next time -
        // but it means every launch pays for a copy, so it is worth saying.
        tracing::warn!(error = %e, "could not record what the branded copy was built from");
    }

    let binary = inner_binary(&bundle).ok_or_else(|| EngineError::Branding {
        path: bundle.clone(),
        message: "the copy has no executable at Contents/MacOS/; the source bundle is \
                  not laid out as a macOS application"
            .to_string(),
    })?;

    Ok(Branded {
        engine: renamed(engine, &display, binary),
        bundle,
        reused: false,
        iconed,
    })
}

/// The engine that launches the copy.
///
/// The display name leads and the browser's own name follows in parentheses,
/// so a launch log still says which browser ran - the point of the rename is
/// that the *user* sees the profile name, not that the log forgets the engine.
#[cfg(target_os = "macos")]
fn renamed(engine: &Engine, display: &str, binary: PathBuf) -> Engine {
    Engine {
        kind: engine.kind,
        name: format!("{display} ({})", engine.name),
        binary,
    }
}

/// The browser binary inside a bundle, read from its own `Info.plist`.
///
/// Reading `CFBundleExecutable` rather than guessing at the bundle's name is
/// what lets the bundle be renamed without renaming the binary inside it. The
/// scan of `Contents/MacOS/` is the fallback for a bundle with no declared
/// executable: one file there is unambiguous, several are not.
#[cfg(target_os = "macos")]
fn inner_binary(bundle: &Path) -> Option<PathBuf> {
    let plist = bundle.join("Contents").join("Info.plist");
    if let Some(exe) = plutil_extract(&plist, "CFBundleExecutable") {
        let path = bundle.join("Contents").join("MacOS").join(exe);
        if path.is_file() {
            return Some(path);
        }
    }
    let dir = bundle.join("Contents").join("MacOS");
    let mut found = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path());
    let first = found.find(|p| p.is_file())?;
    found.next().is_none().then_some(first)
}

/// Copies a bundle, preferring an APFS clone.
///
/// `-c` asks for a clone, which is what makes a per-profile copy of a 2GB
/// browser affordable: a few hundred milliseconds and no space until the two
/// diverge. Filesystems that cannot clone say so rather than failing the copy,
/// so `ditto` is the fallback - and `ditto` is the better of the two for a
/// bundle anyway, since it preserves resource forks and symlinks.
#[cfg(target_os = "macos")]
fn copy_bundle(source: &Path, dest: &Path) -> Result<(), String> {
    if let Ok(out) = Command::new(CP).arg("-Rc").arg(source).arg(dest).output() {
        if out.status.success() {
            return Ok(());
        }
    }
    match Command::new(DITTO).arg(source).arg(dest).output() {
        Ok(out) if out.status.success() => Ok(()),
        Ok(out) => Err(format!(
            "copying {} to {} failed: {}",
            source.display(),
            dest.display(),
            said(&out)
        )),
        Err(e) => Err(format!(
            "copying {} to {} failed: {e}",
            source.display(),
            dest.display()
        )),
    }
}

/// Replaces the bundle's icon file with `icon`.
///
/// Writes to whatever `CFBundleIconFile` names rather than assuming
/// `app.icns`, and returns whether the icon was installed. `CFBundleIconName`
/// has already been removed by the caller; without that, this file is
/// secondary to the compiled asset catalogue and changes nothing on screen.
#[cfg(target_os = "macos")]
fn install_icon(bundle: &Path, plist: &Path, icon: &Path) -> Result<bool, EngineError> {
    let file = plutil_extract(plist, "CFBundleIconFile").unwrap_or_else(|| "app.icns".into());
    let dest = bundle.join("Contents").join("Resources").join(file);
    let fail = |message: String| EngineError::Branding {
        path: bundle.to_path_buf(),
        message,
    };
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| fail(format!("could not create {}: {e}", parent.display())))?;
    }
    std::fs::copy(icon, &dest).map_err(|e| {
        fail(format!(
            "could not install the icon {} as {}: {e}",
            icon.display(),
            dest.display()
        ))
    })?;
    Ok(true)
}

/// Re-signs a modified copy.
///
/// Every edit above invalidates the seal the browser shipped with, and macOS
/// will not start a bundle whose seal is broken. The signature is ad-hoc, which
/// is all a locally built copy needs, and it keeps the browser's own bundle
/// identifier so the copy stays recognisably the same application.
///
/// # Why no hardened runtime, and no entitlements
///
/// Both were tried against a real Chrome and both got the copy *killed*
/// instead of launched - a process that never prints anything and exits on
/// signal 9 or 5 reads like a mystery from the outside, so the reasons are
/// recorded here:
///
/// * `--options runtime` turns on library validation, while the frameworks
///   inside the copy are still signed by Google and the bundle around them is
///   ad-hoc. The main binary then cannot load its own framework - `dlopen` of
///   `Google Chrome Framework` fails - and Chrome aborts.
/// * Google's entitlements include team-scoped ones
///   (`com.apple.application-identifier`, `keychain-access-groups`,
///   `com.apple.developer.*`) that an ad-hoc signature cannot satisfy, and
///   macOS kills the process at launch.
/// * `--deep` does not rescue either case: it re-signs every nested bundle
///   with this one identifier, which the helper apps then fail to launch from.
///
/// Plain ad-hoc, keeping only the identifier, is what actually starts - see
/// `a_real_browser_brands_and_starts`.
#[cfg(target_os = "macos")]
fn sign(bundle: &Path, plist: &Path) -> Result<(), EngineError> {
    let identifier =
        plutil_extract(plist, "CFBundleIdentifier").unwrap_or_else(|| "com.google.Chrome".into());
    run(
        Command::new(CODESIGN)
            .args([
                "--force",
                "--sign",
                "-",
                "--identifier",
                identifier.as_str(),
            ])
            .arg(bundle),
        bundle,
    )
    .map(|_| ())
}

/// Removes copies carrying an earlier name, leaving `keep` alone.
///
/// A profile that was renamed would otherwise keep a second whole browser on
/// disk. Only `.app` directories are considered, and only after the new copy
/// exists, so this can never be the step that leaves a profile with nothing to
/// launch.
#[cfg(target_os = "macos")]
fn forget_other_bundles(dir: &Path, keep: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let is_app = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("app"));
        if path == keep || !is_app {
            continue;
        }
        if let Err(e) = std::fs::remove_dir_all(&path) {
            tracing::warn!(
                path = %path.display(),
                error = %e,
                "could not remove a branded copy from an earlier name"
            );
        }
    }
}

/// Runs a command, returning its stdout or what it said on stderr.
#[cfg(target_os = "macos")]
fn run(cmd: &mut Command, at: &Path) -> Result<String, EngineError> {
    let out = cmd.output().map_err(|e| EngineError::Branding {
        path: at.to_path_buf(),
        message: format!("could not run {}: {e}", cmd.get_program().to_string_lossy()),
    })?;
    if !out.status.success() {
        return Err(EngineError::Branding {
            path: at.to_path_buf(),
            message: format!(
                "{} failed: {}",
                cmd.get_program().to_string_lossy(),
                said(&out)
            ),
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

/// What a failed command said, for an error message.
///
/// stderr first, because that is where these tools explain themselves, then
/// stdout, then the exit status - a tool that fails silently still has to
/// produce something an operator can act on.
#[cfg(target_os = "macos")]
fn said(out: &std::process::Output) -> String {
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if !stderr.is_empty() {
        return stderr;
    }
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if !stdout.is_empty() {
        return stdout;
    }
    format!("exited {}", out.status)
}

/// Sets a string value in a property list, in place.
#[cfg(target_os = "macos")]
fn set_plist_string(plist: &Path, key: &str, value: &str) -> Result<(), EngineError> {
    run(
        Command::new(PLUTIL)
            .args(["-replace", key, "-string", value])
            .arg(plist),
        plist,
    )
    .map(|_| ())
}

/// Reads one top-level key from a property list.
#[cfg(target_os = "macos")]
fn plutil_extract(plist: &Path, key: &str) -> Option<String> {
    let out = Command::new(PLUTIL)
        .args(["-extract", key, "raw", "-o", "-"])
        .arg(plist)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let value = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!value.is_empty()).then_some(value)
}

/// A file's modification time in seconds since the epoch, or 0 when unknown.
///
/// 0 rather than an error because it is only ever compared for equality with a
/// recorded stamp: an unreadable file then simply never matches, which
/// rebuilds - the safe direction.
#[cfg(target_os = "macos")]
fn mtime(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(target_os = "macos")]
fn read_stamp(path: &Path) -> Option<BrandStamp> {
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

#[cfg(target_os = "macos")]
fn write_stamp(path: &Path, stamp: &BrandStamp) -> std::io::Result<()> {
    let json = serde_json::to_vec_pretty(stamp)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    std::fs::write(path, json)
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// A scratch directory under the temp dir, cleaned so a failed run does not
    /// make the next one pass for the wrong reason.
    fn root(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("hollow-brand-test-{tag}"));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    /// An `Info.plist` shaped like a browser's, including the icon-catalogue
    /// key whose presence is what makes an `app.icns` swap invisible.
    fn info_plist(exe: &str, icon_file: &str) -> String {
        format!(
            concat!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
                "<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" ",
                "\"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n",
                "<plist version=\"1.0\">\n<dict>\n",
                "<key>CFBundleExecutable</key><string>{}</string>\n",
                "<key>CFBundleIdentifier</key><string>com.example.browser</string>\n",
                "<key>CFBundleName</key><string>{}</string>\n",
                "<key>CFBundleDisplayName</key><string>{}</string>\n",
                "<key>CFBundleIconFile</key><string>{}</string>\n",
                "<key>CFBundleIconName</key><string>AppIcon</string>\n",
                "</dict>\n</plist>\n"
            ),
            exe, exe, exe, icon_file
        )
    }

    /// A minimal but complete `.app`: a real executable, a plist and an icon.
    ///
    /// The executable is a copy of `/bin/echo` rather than a script, because a
    /// bundle's signature can only carry entitlements when the main executable
    /// is Mach-O - and whether entitlements survive a re-sign is one of the
    /// things these tests have to be able to see.
    fn fake_bundle(dir: &Path, name: &str, icon_file: &str) -> PathBuf {
        let bundle = dir.join(format!("{name}.app"));
        let macos = bundle.join("Contents").join("MacOS");
        let resources = bundle.join("Contents").join("Resources");
        std::fs::create_dir_all(&macos).unwrap();
        std::fs::create_dir_all(&resources).unwrap();
        let exe = macos.join(name);
        std::fs::copy("/bin/echo", &exe).unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(resources.join(icon_file), b"the-browser-icon").unwrap();
        std::fs::write(
            bundle.join("Contents").join("Info.plist"),
            info_plist(name, icon_file),
        )
        .unwrap();
        bundle
    }

    fn engine_for(bundle: &Path, exe: &str) -> Engine {
        Engine {
            kind: crate::engine::EngineKind::System,
            name: "Test Browser".into(),
            binary: bundle.join("Contents").join("MacOS").join(exe),
        }
    }

    fn hollow_icon(dir: &Path) -> PathBuf {
        let p = dir.join("Hollow.icns");
        std::fs::write(&p, b"the-hollow-icon").unwrap();
        p
    }

    fn plist_value(bundle: &Path, key: &str) -> Option<String> {
        plutil_extract(&bundle.join("Contents").join("Info.plist"), key)
    }

    #[test]
    fn a_profile_name_is_the_bundle_name() {
        assert_eq!(display_name("Alice"), "Alice");
        assert_eq!(display_name("  Alice  "), "Alice");
    }

    /// A name with a path separator in it must still be one path component,
    /// or the copy lands somewhere other than where the caller looks for it.
    #[test]
    fn an_awkward_profile_name_stays_one_path_component() {
        assert_eq!(display_name("work/personal"), "work-personal");
        assert_eq!(display_name("2026: Q3"), "2026- Q3");
        assert_eq!(display_name("..hidden"), "hidden");
        assert!(!display_name("a/b").contains('/'));
        assert!(!display_name("a:b").contains(':'));
    }

    /// An empty name would otherwise become an app bundle called `.app`, which
    /// is hidden from Finder and reads as a bug.
    #[test]
    fn a_blank_name_gets_a_usable_default() {
        assert_eq!(display_name(""), "Hollow Profile");
        assert_eq!(display_name("   "), "Hollow Profile");
        assert_eq!(display_name("..."), "Hollow Profile");
    }

    #[test]
    fn a_long_name_is_capped() {
        let name = "x".repeat(200);
        assert_eq!(display_name(&name).chars().count(), MAX_NAME);
    }

    #[test]
    fn a_bare_binary_is_not_a_bundle() {
        let dir = root("bare");
        let binary = dir.join("chromium");
        std::fs::write(&binary, b"#!/bin/sh\n").unwrap();
        assert!(matches!(
            bundle_of(&binary),
            Err(EngineError::NotABundle { .. })
        ));
    }

    /// The point of the whole exercise: the copy carries the profile's name,
    /// Hollow's icon, and no icon-catalogue key to override either.
    #[test]
    fn branding_names_the_copy_and_swaps_the_icon() {
        let dir = root("names");
        let source = fake_bundle(&dir, "Test Browser", "app.icns");
        let engine = engine_for(&source, "Test Browser");
        let icon = hollow_icon(&dir);
        let cache = dir.join("branded");

        let branded = brand(&engine, "Alice", &cache, Some(&icon)).unwrap();

        assert_eq!(
            branded.bundle.file_name().unwrap().to_string_lossy(),
            "Alice.app"
        );
        assert_eq!(
            plist_value(&branded.bundle, "CFBundleName").unwrap(),
            "Alice"
        );
        assert_eq!(
            plist_value(&branded.bundle, "CFBundleDisplayName").unwrap(),
            "Alice"
        );
        // Without this removal the asset catalogue wins and the swap below
        // changes nothing on screen.
        assert!(plist_value(&branded.bundle, "CFBundleIconName").is_none());
        let written = std::fs::read(branded.bundle.join("Contents/Resources/app.icns")).unwrap();
        assert_eq!(written, b"the-hollow-icon");
        assert!(branded.iconed);
        assert!(!branded.reused);

        // The copy is re-signed, because the edits above broke the source's
        // seal and macOS will not start a bundle with a broken one.
        let verified = Command::new(CODESIGN)
            .args(["--verify", "--no-strict"])
            .arg(&branded.bundle)
            .output()
            .unwrap();
        assert!(
            verified.status.success(),
            "the branded copy is not validly signed: {}",
            said(&verified)
        );

        // The copy is what launches, and the source is left as it was found.
        assert!(branded.engine.binary.is_file());
        assert!(branded.engine.binary.starts_with(&branded.bundle));
        assert!(branded.engine.name.starts_with("Alice"));
        assert_eq!(
            plist_value(&source, "CFBundleName").unwrap(),
            "Test Browser"
        );
    }

    /// A second launch must not pay for a second browser copy.
    #[test]
    fn a_second_launch_reuses_the_copy() {
        use std::os::unix::fs::MetadataExt;

        let dir = root("reuse");
        let source = fake_bundle(&dir, "Test Browser", "app.icns");
        let engine = engine_for(&source, "Test Browser");
        let icon = hollow_icon(&dir);
        let cache = dir.join("branded");

        let first = brand(&engine, "Alice", &cache, Some(&icon)).unwrap();
        let before = std::fs::metadata(&first.bundle).unwrap().ino();
        let second = brand(&engine, "Alice", &cache, Some(&icon)).unwrap();

        assert!(second.reused, "the copy was rebuilt rather than reused");
        assert_eq!(second.bundle, first.bundle);
        assert_eq!(std::fs::metadata(&second.bundle).unwrap().ino(), before);
        assert!(second.engine.binary.is_file());
    }

    /// A vendored engine can be extracted one directory below the `.app`, and
    /// the bundle is still the thing to copy.
    #[test]
    fn the_bundle_is_found_from_a_binary_inside_it() {
        let dir = root("found");
        let bundle = fake_bundle(&dir, "Test Browser", "app.icns");
        let binary = bundle.join("Contents").join("MacOS").join("Test Browser");
        assert_eq!(bundle_of(&binary).unwrap(), bundle);
    }

    /// A rename has to rename the bundle, or the menu bar keeps saying
    /// "Alice" for a profile the user now calls "Bob".
    #[test]
    fn a_renamed_profile_rebuilds_and_forgets_the_old_copy() {
        let dir = root("rename");
        let source = fake_bundle(&dir, "Test Browser", "app.icns");
        let engine = engine_for(&source, "Test Browser");
        let icon = hollow_icon(&dir);
        let cache = dir.join("branded");

        let alice = brand(&engine, "Alice", &cache, Some(&icon)).unwrap();
        let bob = brand(&engine, "Bob", &cache, Some(&icon)).unwrap();

        assert!(!bob.reused);
        assert_eq!(bob.bundle.file_name().unwrap().to_string_lossy(), "Bob.app");
        assert_eq!(plist_value(&bob.bundle, "CFBundleName").unwrap(), "Bob");
        // A renamed profile must not leave a second whole browser on disk.
        assert!(!alice.bundle.exists(), "the old name's copy is still there");
    }

    /// A browser update replaces the source's `Info.plist`; the copy has to
    /// follow it rather than pin an old version under a new name.
    #[test]
    fn a_changed_source_rebuilds_the_copy() {
        let dir = root("changed");
        let source = fake_bundle(&dir, "Test Browser", "app.icns");
        let engine = engine_for(&source, "Test Browser");
        let cache = dir.join("branded");

        let first = brand(&engine, "Alice", &cache, None).unwrap();
        let plist = source.join("Contents").join("Info.plist");
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
        std::fs::File::options()
            .write(true)
            .open(&plist)
            .unwrap()
            .set_modified(later)
            .unwrap();

        let second = brand(&engine, "Alice", &cache, None).unwrap();
        assert!(!second.reused, "a changed source must rebuild the copy");
        assert_eq!(second.bundle, first.bundle);
    }

    /// Naming the copy is the requirement; the icon is the polish. With no
    /// icon to install, the browser's own is kept and the name is still set.
    #[test]
    fn a_copy_without_an_icon_keeps_the_browsers_icon() {
        let dir = root("noicon");
        let source = fake_bundle(&dir, "Test Browser", "app.icns");
        let engine = engine_for(&source, "Test Browser");
        let cache = dir.join("branded");

        let branded = brand(&engine, "Alice", &cache, None).unwrap();

        assert!(!branded.iconed);
        assert_eq!(
            plist_value(&branded.bundle, "CFBundleName").unwrap(),
            "Alice"
        );
        let kept = std::fs::read(branded.bundle.join("Contents/Resources/app.icns")).unwrap();
        assert_eq!(kept, b"the-browser-icon");
    }

    /// The icon goes where the bundle says its icon is, not where Chrome puts
    /// it; a browser that names a different file would otherwise get a Hollow
    /// icon nobody loads.
    #[test]
    fn the_icon_goes_where_the_bundle_says_it_is() {
        let dir = root("iconwhere");
        let source = fake_bundle(&dir, "Test Browser", "browser.icns");
        let engine = engine_for(&source, "Test Browser");
        let icon = hollow_icon(&dir);
        let cache = dir.join("branded");

        let branded = brand(&engine, "Alice", &cache, Some(&icon)).unwrap();

        let placed = branded.bundle.join("Contents/Resources/browser.icns");
        assert_eq!(std::fs::read(&placed).unwrap(), b"the-hollow-icon");
    }

    /// The real thing, end to end against an installed browser: brand it, then
    /// start it.
    ///
    /// Starting it is the part that matters. Signing is asymmetric in the
    /// wrong direction: a copy signed *too carefully* - hardened runtime,
    /// Google's own entitlements - verifies as validly signed and is then
    /// killed on launch. So "codesign --verify passed" is not evidence that a
    /// browser runs, and this test runs one. Costs a browser clone and a few
    /// seconds of Chrome, and skips when there is no browser to copy.
    #[test]
    fn a_real_browser_brands_and_starts() {
        let source = std::env::var("HOLLOW_TEST_BRAND_SOURCE")
            .unwrap_or_else(|_| "/Applications/Google Chrome.app".to_string());
        let source = Path::new(&source);
        if !source.is_dir() {
            eprintln!("skipping: no browser bundle at {}", source.display());
            return;
        }
        let plist = source.join("Contents").join("Info.plist");
        let Some(exe) = plutil_extract(&plist, "CFBundleExecutable") else {
            eprintln!("skipping: {} declares no executable", source.display());
            return;
        };
        let engine = Engine {
            kind: crate::engine::EngineKind::System,
            name: "Chrome".into(),
            binary: source.join("Contents").join("MacOS").join(exe),
        };
        let icon = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../apps/HollowApp/Resources/AppIcon.icns");

        let dir = root("real");
        let branded = brand(&engine, "Alice Bank", &dir, Some(&icon)).unwrap();

        assert_eq!(
            plist_value(&branded.bundle, "CFBundleName").unwrap(),
            "Alice Bank"
        );
        assert!(plist_value(&branded.bundle, "CFBundleIconName").is_none());
        assert!(branded.iconed);
        let verified = Command::new(CODESIGN)
            .args(["--verify", "--no-strict"])
            .arg(&branded.bundle)
            .output()
            .unwrap();
        assert!(
            verified.status.success(),
            "the branded browser is not validly signed: {}",
            said(&verified)
        );

        // `--dump-dom` makes the browser do real work - a process tree, a
        // renderer, a page - and print it, so a copy that loads but cannot
        // start its helpers fails here rather than in front of a user.
        let data_dir = format!("--user-data-dir={}", dir.join("data").display());
        let started = Command::new(&branded.engine.binary)
            .arg("--headless=new")
            .arg("--no-first-run")
            .arg("--no-default-browser-check")
            .arg(&data_dir)
            .arg("--dump-dom")
            .arg("about:blank")
            .output()
            .unwrap();
        let dom = String::from_utf8_lossy(&started.stdout);
        assert!(
            dom.contains("<html"),
            "the branded browser did not start: status {}, stderr {}",
            started.status,
            String::from_utf8_lossy(&started.stderr)
                .chars()
                .take(600)
                .collect::<String>()
        );

        // Clones are cheap but not free to leave lying around.
        let _ = std::fs::remove_dir_all(&dir);
    }
}

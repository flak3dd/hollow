//! End-to-end test harness for driving a real browser.
//!
//! The tests themselves live in `tests/browser.rs` and are `#[ignore]`d, since
//! they need a system Chrome. This library exists so the fixture page and the
//! launch helpers can be shared and inspected independently of the test list.

use std::path::{Path, PathBuf};
use std::time::Duration;

/// The fixture page used by most tests.
///
/// Deliberately includes the awkward cases the locator ladder has to survive: a
/// `data-testid` element, a button with only visible text, a link, a labelled
/// input, a list for row extraction, and two elements sharing a class so the
/// ambiguity path has something to find.
pub const FIXTURE_HTML: &str = r##"<!doctype html>
<html lang="en">
<head><meta charset="utf-8"><title>Hollow Fixture</title></head>
<body>
  <h1 data-testid="heading">Fixture</h1>
  <button data-testid="save" type="button"
          onclick="document.getElementById('out').textContent='saved'">Save changes</button>
  <a href="https://example.com/destination" id="link">Go somewhere</a>
  <div role="alert" id="banner">Status banner</div>
  <label for="name">Name</label>
  <input id="name" name="name" type="text">
  <div id="out"></div>
  <ul id="items"><li>alpha</li><li>beta</li><li>gamma</li></ul>
  <button class="dup">Duplicate me</button>
  <button class="dup">Duplicate me</button>
</body>
</html>
"##;

/// A fixture built to break observation in the ways real pages do.
///
/// The main fixture is deliberately plain, which is exactly why it cannot test
/// the observation layer: a document-level walk finds everything there. This
/// one puts controls behind a shadow root, replaces them after a tick, and puts
/// a dialog up, so each of the cases that has bitten real automation gets a
/// deterministic reproduction.
pub const OBSERVE_FIXTURE_HTML: &str = r##"<!doctype html>
<html lang="en">
<head><meta charset="utf-8"><title>Observe Fixture</title></head>
<body>
  <h1>Observe</h1>
  <div id="host"></div>
  <input id="email" name="email" type="text" aria-label="Email address">
  <input id="agree" name="agree" type="checkbox">
  <select id="colour"><option>Red</option><option>Blue</option></select>
  <textarea id="notes" aria-label="Notes"></textarea>
  <button id="plain" type="button">Plain button</button>
  <button id="vanish" type="button">Vanishing button</button>
  <button id="alertish" type="button">Raise dialog</button>
  <button id="reveal" type="button" hidden>Hidden button</button>
  <a href="https://example.com/next" id="linky">A link</a>
  <div id="swap"></div>
  <div id="log"></div>
  <script>
    // A control inside an open shadow root. A document-level querySelectorAll
    // reports this page as having no buttons at all; the observation script is
    // required to find it, so this is the assertion that matters.
    const host = document.getElementById('host');
    const root = host.attachShadow({mode: 'open'});
    root.innerHTML =
      '<button part="go">Shadow button</button>' +
      '<input aria-label="Shadow field" type="text">';

    document.getElementById('vanish').addEventListener('click', () => {
      // Replace the node entirely. Any ref taken before this click now points
      // at a detached node, which is the staleness case.
      const b = document.getElementById('vanish');
      const fresh = document.createElement('button');
      fresh.id = 'vanish';
      fresh.textContent = 'Vanishing button (replaced)';
      b.replaceWith(fresh);
      document.getElementById('log').textContent = 'replaced';
    });

    document.getElementById('plain').addEventListener('click', () => {
      document.getElementById('log').textContent = 'plain-clicked';
    });

    document.getElementById('alertish').addEventListener('click', () => {
      document.getElementById('log').textContent = 'dialog-opened';
      // Blocks the renderer until answered - the deadlock the watcher prevents.
      window.alert('A dialog for the watcher');
    });

    // A one-time async replacement, so a test can observe, wait, and observe
    // again to prove a re-observation picks up new state.
    setTimeout(() => {
      const d = document.createElement('button');
      d.id = 'late';
      d.textContent = 'Late button';
      document.getElementById('swap').append(d);
    }, 150);
  </script>
</body>
</html>
"##;

/// A temporary directory that removes itself on drop.
pub struct Sandbox {
    path: PathBuf,
}
impl Sandbox {
    pub fn new() -> std::io::Result<Self> {
        let p = std::env::temp_dir().join(format!("hollow-e2e-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&p)?;
        Ok(Self { path: p })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Writes the fixture and returns a `file://` URL for it.
    pub fn write_fixture(&self) -> std::io::Result<String> {
        let f = self.path.join("fixture.html");
        std::fs::write(&f, FIXTURE_HTML)?;
        Ok(format!("file://{}", f.display()))
    }

    /// Writes the observation fixture and returns a `file://` URL for it.
    pub fn write_observe_fixture(&self) -> std::io::Result<String> {
        let f = self.path.join("observe.html");
        std::fs::write(&f, OBSERVE_FIXTURE_HTML)?;
        Ok(format!("file://{}", f.display()))
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Binds an ephemeral port and immediately releases it.
///
/// Racy in principle; in practice the window is microseconds and these tests
/// run one at a time. It is still better than hardcoding, which would collide
/// with anything else on the machine.
pub fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .expect("bind ephemeral port")
        .local_addr()
        .expect("local addr")
        .port()
}

/// How long to wait for a freshly spawned browser to expose its debug port.
pub const STARTUP_GRACE: Duration = Duration::from_secs(30);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sandbox_writes_a_readable_fixture() {
        let s = Sandbox::new().unwrap();
        let url = s.write_fixture().unwrap();
        assert!(url.starts_with("file://"));
        let body = std::fs::read_to_string(s.path().join("fixture.html")).unwrap();
        assert!(body.contains("data-testid=\"save\""));
    }

    #[test]
    fn sandbox_is_removed_on_drop() {
        let path = {
            let s = Sandbox::new().unwrap();
            s.write_fixture().unwrap();
            s.path().to_path_buf()
        };
        assert!(!path.exists());
    }

    #[test]
    fn free_ports_are_distinct() {
        let a = free_port();
        let b = free_port();
        assert_ne!(a, b);
    }

    #[test]
    fn fixture_covers_the_locator_ladder() {
        // Every strategy needs a case in the fixture or the e2e tests would
        // silently stop covering it.
        // One case per locator strategy, so the e2e suite cannot silently
        // stop covering one of them.
        for needle in [
            "data-testid",   // TestId
            "Save changes",  // Text
            "role=",         // Role, explicit branch
            "<button",       // Role, implicit branch
            "href=",         // Role, implicit link
            "type=\"text\"", // Css / typing
            "class=\"dup\"", // ambiguity case
            "<ul",           // row extraction
        ] {
            assert!(FIXTURE_HTML.contains(needle), "fixture lacks {needle}");
        }
    }

    #[test]
    fn the_observe_fixture_covers_the_hard_cases() {
        // Each of these is a case where a naive observation layer silently
        // reports the wrong thing rather than failing loudly, so each needs a
        // case in the fixture or the e2e suite would stop covering it without
        // anything going red.
        for needle in [
            "attachShadow", // controls a document walk cannot see
            "replaceWith",  // makes an already-taken ref stale
            "window.alert", // blocks the renderer until answered
            "hidden",       // must not be reported as present
            "setTimeout",   // a re-observation must see later state
            "type=\"checkbox\"",
            "<select",
            "<textarea",
        ] {
            assert!(
                OBSERVE_FIXTURE_HTML.contains(needle),
                "fixture lacks {needle}"
            );
        }
    }
}

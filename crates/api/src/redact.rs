//! Secret redaction for everything an agent, a session or a task journal emits.
//!
//! # Why a scrubber and not only "don't read the value"
//!
//! The snapshot script already refuses to read credential fields (see
//! `hollow_cdp::page`), but a model also has `extract`, which evaluates any
//! JavaScript it likes: `new FormData(form)`, a page that echoes the password
//! into a hidden field, a site that puts a token in a URL. The only boundary
//! that holds against all of those is on the way *out*: every plaintext the
//! vault resolved for this task or session, plus every credential-field value
//! currently on the page, is replaced before a string reaches the model, the
//! step history, the database, an SSE event or a log line.
//!
//! The replacement is a fixed marker rather than the handle, so a scrubbed
//! string never tells the reader which secret was there.

use std::sync::Mutex;

/// What a scrubbed secret becomes.
pub const REDACTED: &str = "[redacted]";

/// Plaintext values that must never leave the process. Longest first, so a
/// secret that contains another is replaced whole.
#[derive(Debug, Default)]
pub struct SecretScrubber {
    values: Mutex<Vec<String>>,
}

impl SecretScrubber {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers values to scrub. Values shorter than
    /// [`hollow_cdp::MIN_SCRUB_LEN`] are ignored (see that constant).
    pub fn add<I, S>(&self, vals: I)
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut guard = self.values.lock().unwrap_or_else(|e| e.into_inner());
        for v in vals {
            let v: String = v.into();
            if v.chars().count() >= hollow_cdp::MIN_SCRUB_LEN && !guard.contains(&v) {
                guard.push(v);
            }
        }
        guard.sort_by_key(|v| std::cmp::Reverse(v.len()));
    }

    pub fn is_empty(&self) -> bool {
        self.values
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty()
    }

    /// Scrubs the registered values, plus `extra` (e.g. the credential-field
    /// values currently on the page), from `text`.
    pub fn scrub_with(&self, text: &str, extra: &[String]) -> String {
        let guard = self.values.lock().unwrap_or_else(|e| e.into_inner());
        scrub_values(text, guard.iter().chain(extra.iter()))
    }

    pub fn scrub(&self, text: &str) -> String {
        self.scrub_with(text, &[])
    }

    /// Scrubs every string inside a JSON value, in place.
    pub fn scrub_json_with(&self, value: &mut serde_json::Value, extra: &[String]) {
        let guard = self.values.lock().unwrap_or_else(|e| e.into_inner());
        let all: Vec<&String> = guard.iter().chain(extra.iter()).collect();
        scrub_json_values(value, &all);
    }

    pub fn scrub_json(&self, value: &mut serde_json::Value) {
        self.scrub_json_with(value, &[])
    }

    /// Scrubs a serialisable value by round-tripping it through JSON. Returns
    /// the input unchanged if it does not round-trip.
    pub fn scrub_serde<T>(&self, item: &T) -> T
    where
        T: serde::Serialize + serde::de::DeserializeOwned + Clone,
    {
        if self.is_empty() {
            return item.clone();
        }
        let Ok(mut v) = serde_json::to_value(item) else {
            return item.clone();
        };
        self.scrub_json(&mut v);
        serde_json::from_value(v).unwrap_or_else(|_| item.clone())
    }
}

/// Replaces every occurrence of each value with [`REDACTED`].
pub fn scrub_values<'a, I>(text: &str, values: I) -> String
where
    I: IntoIterator<Item = &'a String>,
{
    let mut vals: Vec<&String> = values
        .into_iter()
        .filter(|v| v.chars().count() >= hollow_cdp::MIN_SCRUB_LEN)
        .collect();
    vals.sort_by_key(|v| std::cmp::Reverse(v.len()));
    let mut out = text.to_string();
    for v in vals {
        if out.contains(v.as_str()) {
            out = out.replace(v.as_str(), REDACTED);
        }
    }
    out
}

/// Scrubs every string (keys untouched) inside `value`.
pub fn scrub_json_values(value: &mut serde_json::Value, values: &[&String]) {
    use serde_json::Value;
    match value {
        Value::String(s) => {
            let scrubbed = scrub_values(s, values.iter().copied());
            if scrubbed != *s {
                *s = scrubbed;
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|v| scrub_json_values(v, values)),
        Value::Object(m) => m.values_mut().for_each(|v| scrub_json_values(v, values)),
        _ => {}
    }
}

/// Scrubs a page snapshot: url, title, text, and every element's name and value.
pub fn scrub_snapshot(
    snap: &mut hollow_cdp::PageSnapshot,
    scrubber: &SecretScrubber,
    extra: &[String],
) {
    snap.url = scrubber.scrub_with(&snap.url, extra);
    snap.title = scrubber.scrub_with(&snap.title, extra);
    snap.text = scrubber.scrub_with(&snap.text, extra);
    for e in &mut snap.elements {
        e.name = scrubber.scrub_with(&e.name, extra);
        if let Some(v) = &e.value {
            e.value = Some(scrubber.scrub_with(v, extra));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrubs_registered_values_longest_first() {
        let s = SecretScrubber::new();
        s.add(["Hunter22", "Hunter22-extended", "ab"]);
        assert_eq!(
            s.scrub("pw=Hunter22-extended and Hunter22, ab"),
            "pw=[redacted] and [redacted], ab"
        );
    }

    #[test]
    fn scrubs_extra_and_json() {
        let s = SecretScrubber::new();
        let extra = vec!["TypedByUser1".to_string()];
        let mut v = serde_json::json!({"a": ["x TypedByUser1 y"], "TypedByUser1": 1});
        s.scrub_json_with(&mut v, &extra);
        assert_eq!(v["a"][0], "x [redacted] y");
        // Keys are not data a model reads as values; they are left alone.
        assert!(v.get("TypedByUser1").is_some());
    }

    #[test]
    fn short_values_are_not_scrubbed() {
        let s = SecretScrubber::new();
        s.add(["abc"]);
        assert!(s.is_empty());
        assert_eq!(s.scrub("abcabc"), "abcabc");
    }
}

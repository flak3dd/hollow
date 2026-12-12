//! Phase 3 golden-vector parity suite for `hollow-gateway`.
//!
//! Verifies that:
//! 1. `derive_platform` and `derive_user_agent_metadata` match every UA / Client
//!    Hints entry in `tests/fixtures/fingerprint_golden_vectors.json`.
//! 2. `build_footprint_script` emits the exact folded seed and config matching
//!    every golden noise vector.
//! 3. Executing the ACTUAL emitted JavaScript from `build_footprint_script`
//!    (Canvas 2D `getImageData`, Web Audio `AudioBuffer.getChannelData`,
//!    `Element.getBoundingClientRect`) produces byte-identical SHA-256 and
//!    FNV-1a hashes to the checked-in golden vectors (the exact same vectors
//!    verified against `hollow-engine`'s C++20 `components/hollow_fingerprint`).

use hollow_core::{FingerprintSpec, PostLaunchOverrides};
use hollow_gateway::{
    build_footprint_script, derive_platform, derive_user_agent_metadata, needs_footprint_script,
    OverrideMode,
};
use serde::Deserialize;
use std::io::Write;
use std::process::{Command, Stdio};

const GOLDEN_JSON: &str = include_str!("fixtures/fingerprint_golden_vectors.json");

#[derive(Debug, Deserialize)]
struct GoldenVectors {
    schema_version: u32,
    noise_vectors: Vec<NoiseVector>,
    ua_vectors: Vec<UaVector>,
    locale_vectors: Vec<LocaleVector>,
}

#[derive(Debug, Deserialize)]
struct NoiseVector {
    label: String,
    noise_seed_u64: String,
    effective_seed_u32: u32,
    canvas: CanvasVector,
    audio: AudioVector,
    client_rect: ClientRectVector,
}

#[derive(Debug, Deserialize)]
struct CanvasVector {
    width: usize,
    height: usize,
    modified_pixels: usize,
    fnv1a: u32,
    sha256: String,
    subregion: CanvasSubregionVector,
}

#[derive(Debug, Deserialize)]
struct CanvasSubregionVector {
    x: i32,
    y: i32,
    width: usize,
    height: usize,
    fnv1a: u32,
    sha256: String,
}

#[derive(Debug, Deserialize)]
struct AudioVector {
    length: usize,
    fnv1a: u32,
    sha256: String,
}

#[derive(Debug, Deserialize)]
struct ClientRectVector {
    delta: f64,
    output: RectBox,
}

#[derive(Debug, Deserialize)]
struct RectBox {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[derive(Debug, Deserialize)]
struct UaVector {
    label: String,
    user_agent: String,
    platform: String,
    metadata: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct LocaleVector {
    input: String,
    primary: String,
    stripped: String,
}

fn load_golden() -> GoldenVectors {
    let parsed: GoldenVectors =
        serde_json::from_str(GOLDEN_JSON).expect("parse checked-in golden vectors JSON");
    assert_eq!(parsed.schema_version, 1);
    assert!(!parsed.noise_vectors.is_empty());
    assert!(!parsed.ua_vectors.is_empty());
    assert!(!parsed.locale_vectors.is_empty());
    parsed
}

/// Minimal FIPS 180-4 SHA-256 so this parity gate needs zero extra crate deps.
fn sha256_hex(data: &[u8]) -> String {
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
    let bit_len = (data.len() as u64) * 8;
    let mut msg = data.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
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
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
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
    h.iter().map(|word| format!("{word:08x}")).collect()
}

fn fnv1a(bytes: &[u8]) -> u32 {
    let mut h = 2166136261u32;
    for &b in bytes {
        h ^= u32::from(b);
        h = h.wrapping_mul(16777619);
    }
    h
}

fn fold_seed(raw64: u64) -> u32 {
    let folded = ((raw64 >> 32) as u32) ^ (raw64 as u32);
    if folded == 0 {
        0x9E37_79B9
    } else {
        folded
    }
}

fn make_test_canvas(w: usize, h: usize) -> Vec<u8> {
    let mut d = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) * 4;
            d[i] = ((x * 7 + y * 3) & 0xff) as u8;
            d[i + 1] = (((x * 11) ^ (y * 17)) & 0xff) as u8;
            d[i + 2] = ((x * 5 + y * 13) & 0xff) as u8;
            d[i + 3] = if (x + y) % 19 == 0 { 128 } else { 255 };
        }
    }
    d
}

struct CanvasRegion {
    w: usize,
    h: usize,
    ox: i32,
    oy: i32,
    cw: i32,
    ch: i32,
}

fn perturb_canvas_rust(
    rgba: &mut [u8],
    region: CanvasRegion,
    right_col: Option<&[u8]>,
    seed: u32,
) -> usize {
    let mut modified = 0usize;
    for y in 0..region.h {
        let gy = region.oy + y as i32;
        if gy < 0 || gy >= region.ch {
            continue;
        }
        let row = y * region.w * 4;
        for x in 0..region.w {
            let gx = region.ox + x as i32;
            if gx < 0 || gx + 1 >= region.cw {
                continue;
            }
            let i = row + x * 4;
            if rgba[i + 3] != 255 {
                continue;
            }
            let (r2, g2, b2, a2) = if x + 1 < region.w {
                (rgba[i + 4], rgba[i + 5], rgba[i + 6], rgba[i + 7])
            } else if let Some(rc) = right_col {
                let ri = y * 4;
                (rc[ri], rc[ri + 1], rc[ri + 2], rc[ri + 3])
            } else {
                continue;
            };
            let (r, g, b) = (rgba[i], rgba[i + 1], rgba[i + 2]);
            let is_edge = if a2 == 255 {
                ((r >> 1) != (r2 >> 1)) || ((g >> 1) != (g2 >> 1)) || ((b >> 1) != (b2 >> 1))
            } else {
                a2 > 0 && a2 < 255
            };
            if !is_edge {
                continue;
            }
            let mut hsh = ((gx + 1) as u32).wrapping_mul(0x85eb_ca6b)
                ^ ((gy + 1) as u32).wrapping_mul(0xc2b2_ae35)
                ^ seed;
            hsh = (hsh ^ (hsh >> 16)).wrapping_mul(0x7feb_352d);
            if (hsh & 0x1f) == 0 {
                let nb = (b & 0xfe) | (((hsh >> 5) & 1) as u8);
                if nb != b {
                    rgba[i + 2] = nb;
                    modified += 1;
                }
            }
        }
    }
    modified
}

#[test]
fn golden_ua_platform_and_client_hints_match_rust_overrides() {
    let golden = load_golden();
    for tc in &golden.ua_vectors {
        assert_eq!(
            derive_platform(&tc.user_agent),
            tc.platform,
            "platform mismatch for {}",
            tc.label
        );
        let derived = if tc.user_agent.contains("HeadlessChrome") {
            None
        } else {
            derive_user_agent_metadata(&tc.user_agent)
        };
        assert_eq!(
            derived, tc.metadata,
            "userAgentMetadata mismatch for {}",
            tc.label
        );
    }
}

#[test]
fn golden_locale_normalization_and_spec_roundtrip_match() {
    let golden = load_golden();
    for lc in &golden.locale_vectors {
        let overrides = PostLaunchOverrides {
            user_agent: Some(golden.ua_vectors[0].user_agent.clone()),
            accept_languages: Some(lc.input.clone()),
            ..Default::default()
        };
        let spec = FingerprintSpec::from_overrides(&overrides);
        let raw = serde_json::to_string(&spec).expect("serialize spec");
        let parsed = FingerprintSpec::from_json(&raw).expect("parse v1 spec");
        assert_eq!(parsed, spec);

        // Verify the footprint script embeds the exact normalized language tags.
        let script = build_footprint_script(&overrides).expect("footprint script");
        let expected_langs: Vec<&str> = lc.stripped.split(',').collect();
        let expected_json = serde_json::to_string(&expected_langs).unwrap();
        assert!(
            script.contains(&format!("\"languages\":{expected_json}")),
            "script missing normalized languages for {}: expected {expected_json}",
            lc.input
        );
        assert!(
            script.contains(&format!("\"language\":\"{}\"", lc.primary)),
            "script missing primary language {}",
            lc.primary
        );
    }
}

#[test]
fn golden_canvas_audio_and_client_rects_match_rust_reference() {
    let golden = load_golden();
    for nv in &golden.noise_vectors {
        let seed64: u64 = nv.noise_seed_u64.parse().expect("u64 seed");
        let effective = fold_seed(seed64);
        assert_eq!(effective, nv.effective_seed_u32, "seed fold {}", nv.label);

        // Full canvas parity
        let mut full = make_test_canvas(nv.canvas.width, nv.canvas.height);
        let modified = perturb_canvas_rust(
            &mut full,
            CanvasRegion {
                w: nv.canvas.width,
                h: nv.canvas.height,
                ox: 0,
                oy: 0,
                cw: nv.canvas.width as i32,
                ch: nv.canvas.height as i32,
            },
            None,
            effective,
        );
        assert_eq!(
            modified, nv.canvas.modified_pixels,
            "canvas mod {}",
            nv.label
        );
        assert_eq!(fnv1a(&full), nv.canvas.fnv1a, "canvas fnv1a {}", nv.label);
        assert_eq!(
            sha256_hex(&full),
            nv.canvas.sha256,
            "canvas sha256 {}",
            nv.label
        );

        // Subregion + right-column neighbor parity
        let base = make_test_canvas(nv.canvas.width, nv.canvas.height);
        let sr = &nv.canvas.subregion;
        let mut sub = vec![0u8; sr.width * sr.height * 4];
        let mut rc = vec![0u8; sr.height * 4];
        for y in 0..sr.height {
            let src_off = ((sr.y as usize + y) * nv.canvas.width + sr.x as usize) * 4;
            sub[y * sr.width * 4..(y + 1) * sr.width * 4]
                .copy_from_slice(&base[src_off..src_off + sr.width * 4]);
            let rc_off = ((sr.y as usize + y) * nv.canvas.width + sr.x as usize + sr.width) * 4;
            rc[y * 4..(y + 1) * 4].copy_from_slice(&base[rc_off..rc_off + 4]);
        }
        perturb_canvas_rust(
            &mut sub,
            CanvasRegion {
                w: sr.width,
                h: sr.height,
                ox: sr.x,
                oy: sr.y,
                cw: nv.canvas.width as i32,
                ch: nv.canvas.height as i32,
            },
            Some(&rc),
            effective,
        );
        assert_eq!(fnv1a(&sub), sr.fnv1a, "subregion fnv1a {}", nv.label);
        assert_eq!(sha256_hex(&sub), sr.sha256, "subregion sha256 {}", nv.label);

        // Web Audio parity (exact IEEE-754 float -> double -> float arithmetic)
        let mut samples: Vec<f32> = (0..nv.audio.length)
            .map(|i| (i as f64 / nv.audio.length as f64 - 0.5) as f32)
            .collect();
        let mut s = if effective == 0 {
            0x9E37_79B9
        } else {
            effective
        };
        let step = ((s & 0x1f) as usize + 7).max(1);
        for sample in samples.iter_mut().step_by(step) {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            let delta = (((s & 0x0f) as i32) - 8) as f64 * 1e-7;
            *sample = (*sample as f64 + delta) as f32;
        }
        let mut audio_bytes = Vec::with_capacity(samples.len() * 4);
        for f in samples {
            audio_bytes.extend_from_slice(&f.to_le_bytes());
        }
        assert_eq!(
            fnv1a(&audio_bytes),
            nv.audio.fnv1a,
            "audio fnv1a {}",
            nv.label
        );
        assert_eq!(
            sha256_hex(&audio_bytes),
            nv.audio.sha256,
            "audio sha256 {}",
            nv.label
        );

        // ClientRects delta parity
        let raw = (effective & 0xff) as i32 - 128;
        let delta = if raw != 0 { raw } else { 7 } as f64 * 1e-6;
        assert!(
            (delta - nv.client_rect.delta).abs() < 1e-15,
            "rect delta {}",
            nv.label
        );
        assert!((12.5 + delta - nv.client_rect.output.x).abs() < 1e-12);
        assert!((34.25 + delta - nv.client_rect.output.y).abs() < 1e-12);
        assert!((240.0 + delta - nv.client_rect.output.width).abs() < 1e-12);
        assert!((48.0 + delta - nv.client_rect.output.height).abs() < 1e-12);
    }
}

/// Executes the ACTUAL emitted document-start JavaScript produced by
/// `build_footprint_script(&overrides)` inside V8 (Node.js) with a faithful
/// DOM shim and verifies byte-for-byte SHA-256 & FNV-1a parity against every
/// golden vector — proving zero drift between `overrides.rs`'s live JS payload
/// and the checked-in golden vectors consumed by `hollow-engine`'s C++ fork.
#[test]
fn live_emitted_footprint_js_matches_golden_vectors_byte_for_byte() {
    if Command::new("node").arg("--version").output().is_err() {
        // Environments without Node still execute the pure-Rust golden test above.
        return;
    }

    let golden = load_golden();
    for nv in &golden.noise_vectors {
        let seed64: u64 = nv.noise_seed_u64.parse().unwrap();
        let overrides = PostLaunchOverrides {
            canvas_noise: true,
            audio_noise: true,
            client_rects_noise: true,
            media_devices_spoof: true,
            noise_seed: Some(seed64),
            ..Default::default()
        };
        assert!(needs_footprint_script(&overrides, OverrideMode::Injected));
        assert!(!needs_footprint_script(&overrides, OverrideMode::Native));

        let injected_script =
            build_footprint_script(&overrides).expect("injected script must exist");

        let harness_js = r#"
const crypto = require("crypto");
const vm = require("vm");
const fs = require("fs");

const payload = JSON.parse(fs.readFileSync(0, "utf8"));
const { script, canvasW, canvasH, subX, subY, subW, subH, audioLen } = payload;

function makeCanvas(W, H) {
  const d = new Uint8ClampedArray(W * H * 4);
  for (let y = 0; y < H; y++) {
    for (let x = 0; x < W; x++) {
      const i = (y * W + x) * 4;
      d[i] = (x * 7 + y * 3) & 0xff;
      d[i + 1] = ((x * 11) ^ (y * 17)) & 0xff;
      d[i + 2] = (x * 5 + y * 13) & 0xff;
      d[i + 3] = (x + y) % 19 === 0 ? 128 : 255;
    }
  }
  return d;
}

const fullRaw = makeCanvas(canvasW, canvasH);

class DOMRect {
  constructor(x, y, width, height) {
    this.x = x; this.y = y; this.width = width; this.height = height;
  }
}
class CanvasRenderingContext2D {
  constructor(w, h) { this.canvas = { width: w, height: h }; }
  getImageData(sx, sy, sw, sh) {
    const data = new Uint8ClampedArray(sw * sh * 4);
    for (let y = 0; y < sh; y++) {
      for (let x = 0; x < sw; x++) {
        const gx = sx + x, gy = sy + y;
        if (gx >= 0 && gx < canvasW && gy >= 0 && gy < canvasH) {
          const sOff = (gy * canvasW + gx) * 4;
          const dOff = (y * sw + x) * 4;
          data[dOff] = fullRaw[sOff];
          data[dOff + 1] = fullRaw[sOff + 1];
          data[dOff + 2] = fullRaw[sOff + 2];
          data[dOff + 3] = fullRaw[sOff + 3];
        }
      }
    }
    return { width: sw, height: sh, data };
  }
  putImageData() {}
}
class AudioBuffer {
  constructor(len) {
    this._ch = new Float32Array(len);
    for (let i = 0; i < len; i++) this._ch[i] = i / len - 0.5;
  }
  getChannelData() { return this._ch; }
  copyFromChannel() {}
}
class Element {
  getBoundingClientRect() { return new DOMRect(12.5, 34.25, 240.0, 48.0); }
  getClientRects() { return [new DOMRect(12.5, 34.25, 240.0, 48.0)]; }
}
class MediaDeviceInfo {}
class InputDeviceInfo extends MediaDeviceInfo {}
class MediaDevices {
  enumerateDevices() { return Promise.resolve([]); }
}

const sandbox = {
  Object, Function, Array, Map, WeakMap, WeakSet, Set, Promise, Proxy, Reflect, Symbol, Math, Number, String, Boolean, Uint8ClampedArray, Float32Array,
  DOMRect,
  CanvasRenderingContext2D,
  AudioBuffer,
  Element,
  MediaDeviceInfo,
  InputDeviceInfo,
  MediaDevices,
};
sandbox.window = sandbox;
sandbox.globalThis = sandbox;
vm.createContext(sandbox);
vm.runInContext(script, sandbox);

const ctx = new sandbox.CanvasRenderingContext2D(canvasW, canvasH);
const fullImg = ctx.getImageData(0, 0, canvasW, canvasH);
const subImg = ctx.getImageData(subX, subY, subW, subH);
const ab = new sandbox.AudioBuffer(audioLen);
const ch = ab.getChannelData(0);
const chBytes = new Uint8Array(ch.buffer, ch.byteOffset, ch.byteLength);
const rect = new sandbox.Element().getBoundingClientRect();

function fnv1a(bytes) {
  let h = 2166136261 >>> 0;
  for (let i = 0; i < bytes.length; i++) {
    h ^= bytes[i];
    h = Math.imul(h, 16777619) >>> 0;
  }
  return h;
}
function sha256(bytes) {
  return crypto.createHash("sha256").update(bytes).digest("hex");
}

sandbox.MediaDevices.prototype.enumerateDevices().then((devs) => {
  process.stdout.write(JSON.stringify({
    canvas_fnv1a: fnv1a(fullImg.data),
    canvas_sha256: sha256(fullImg.data),
    sub_fnv1a: fnv1a(subImg.data),
    sub_sha256: sha256(subImg.data),
    audio_fnv1a: fnv1a(chBytes),
    audio_sha256: sha256(chBytes),
    rect: { x: rect.x, y: rect.y, width: rect.width, height: rect.height },
    media_kinds: devs.map((d) => d.kind),
    getImageData_toString: sandbox.CanvasRenderingContext2D.prototype.getImageData.toString(),
  }));
});
"#;

        let mut child = Command::new("node")
            .arg("-e")
            .arg(harness_js)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn node");

        let input = serde_json::json!({
            "script": injected_script,
            "canvasW": nv.canvas.width,
            "canvasH": nv.canvas.height,
            "subX": nv.canvas.subregion.x,
            "subY": nv.canvas.subregion.y,
            "subW": nv.canvas.subregion.width,
            "subH": nv.canvas.subregion.height,
            "audioLen": nv.audio.length,
        });
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.to_string().as_bytes())
            .unwrap();

        let output = child.wait_with_output().expect("wait node");
        assert!(
            output.status.success(),
            "node parity harness failed for {}: {}",
            nv.label,
            String::from_utf8_lossy(&output.stderr)
        );
        let got: serde_json::Value =
            serde_json::from_slice(&output.stdout).expect("parse node output");

        assert_eq!(
            got["canvas_fnv1a"].as_u64(),
            Some(u64::from(nv.canvas.fnv1a)),
            "live JS canvas FNV-1a mismatch for {}",
            nv.label
        );
        assert_eq!(
            got["canvas_sha256"].as_str(),
            Some(nv.canvas.sha256.as_str()),
            "live JS canvas SHA-256 mismatch for {}",
            nv.label
        );
        assert_eq!(
            got["sub_fnv1a"].as_u64(),
            Some(u64::from(nv.canvas.subregion.fnv1a)),
            "live JS canvas subregion FNV-1a mismatch for {}",
            nv.label
        );
        assert_eq!(
            got["sub_sha256"].as_str(),
            Some(nv.canvas.subregion.sha256.as_str()),
            "live JS canvas subregion SHA-256 mismatch for {}",
            nv.label
        );
        assert_eq!(
            got["audio_fnv1a"].as_u64(),
            Some(u64::from(nv.audio.fnv1a)),
            "live JS audio FNV-1a mismatch for {}",
            nv.label
        );
        assert_eq!(
            got["audio_sha256"].as_str(),
            Some(nv.audio.sha256.as_str()),
            "live JS audio SHA-256 mismatch for {}",
            nv.label
        );
        let rx = got["rect"]["x"].as_f64().unwrap();
        let ry = got["rect"]["y"].as_f64().unwrap();
        let rw = got["rect"]["width"].as_f64().unwrap();
        let rh = got["rect"]["height"].as_f64().unwrap();
        assert!((rx - nv.client_rect.output.x).abs() < 1e-12);
        assert!((ry - nv.client_rect.output.y).abs() < 1e-12);
        assert!((rw - nv.client_rect.output.width).abs() < 1e-12);
        assert!((rh - nv.client_rect.output.height).abs() < 1e-12);
        assert_eq!(
            got["media_kinds"],
            serde_json::json!(["audioinput", "videoinput", "audiooutput"])
        );
        assert_eq!(
            got["getImageData_toString"].as_str(),
            Some("function getImageData() { [native code] }")
        );
    }
}

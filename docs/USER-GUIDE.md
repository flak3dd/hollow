# Hollow Browser — Simplified User Guide

Hollow lets you run **completely separate browser profiles** on your Mac — each with its own cookies, proxy connection, location settings, hardware blueprint, and optional AI assistant — stored **100% locally on your computer**.

---

## 1. Quick Start (First 60 Seconds)

1. **Open `Hollow.app`**
   - Look at the top-left status dot: when it turns green (**online**), Hollow's private local server is ready.
   - *(First launch on macOS: if macOS warns about an unsigned preview, Control-click `Hollow.app` → **Open**.)*
2. **Create a Profile (`⌘N` or `+` in the Sidebar)**
   - Give it a name (for example, `Storefront UK` or `QA Test 01`).
   - Pick a **Hardware Blueprint** (macOS or Windows Chrome preset) so your screen, GPU, CPU, and User-Agent match naturally.
   - *(Optional)* Attach a **Proxy** and a **Geo Identity** (timezone + language), then click **Create**.
3. **Check Your Setup Before Opening a Window**
   - Select your profile → open the **Fingerprint** tab → click **Run Check**.
   - If Hollow spots any mismatch (for example, US timezone with a UK proxy), click **Quick Fix Config** to align everything automatically, then press **`⌘S`** to save.
4. **Launch Your Browser**
   - Click **Launch** in the top-right corner of the profile.
   - A dedicated browser window named after your profile opens with its own isolated storage, cookies, and network route.

---

## 2. Where Everything Lives

### Left Sidebar (Workspace)
| Section | What You Use It For |
| --- | --- |
| **Profiles & Filter** | All your isolated browser profiles, live name/folder/tag filter (`Esc` clears), `↑` / `↓` keyboard switching, and `⌘N` to add |
| **All Profiles (`⌘0`)** | At-a-glance grid of running browsers, profiles, coherence badges, and multi-profile batch actions |
| **Proxies** | Unified hub for **Proxies** (`host:port:user:pass` / `socks5://`), **Identities** (timezone, locale, GPS), and **Archives** (portable `.zip` backups) |
| **Agents** | Unified **Activity** feed (live Grok Build tasks, Plan Mode reviews & approvals), **Routines** (zero-token Hybrid Playbooks & Schedules), and **Setup** (Grok Build + 4-Tier Fallback, BYOM providers & 76 operator MCP tools) |
| **Vault** | Encrypted local **Logins**, **Cards & Personal** presets (blind autofill), and **Cloud Backup** |
| **Settings** | Consolidated hub for **Preferences**, **Appearance**, **Server**, **Logs**, and **Help** (`⌘?`) |

### Inside Any Profile (`⌘I` Inspector Drawer · 5 Lenses)
| Lens | What It Controls |
| --- | --- |
| **Route (`⌘1`)** | Profile name, color badge, attached Proxy (`Require Proxy` lock), Geo Identity, and Launch / Stop controls |
| **Device (`⌘2`)** | Hardware blueprint, User-Agent, screen size, WebGL GPU, CPU/RAM, noise toggles, and homepage |
| **Health (`⌘3`)** | 10-Gate Coherence Check score, one-click **Quick Fix Config**, and live **Cookies** import/export/WAF purge (`⌘4`) |
| **Custom AI (`⌘5`)** | Per-profile agent instructions, origin trust level, and saved task rules |

---

## 3. Common Everyday Tasks

### A. Add & Verify a Proxy (Zero IP Leaks)
1. Click **Proxies** in the sidebar → **New proxy**.
2. Quick-paste any proxy string (`socks5://user:pass@host:port` or `host:port:user:pass`) — Hollow fills the fields automatically and seals your password in macOS Keychain.
3. Click **Test proxy** to confirm the real exit IP and country.
4. Open your profile → select that proxy → turn on **Require proxy** (this blocks the profile from ever opening on your home Wi-Fi IP by mistake) → press **`⌘S`**.

### B. Import Cookies Before Launching
1. Select your profile (keep it **Stopped**) → open the **Cookies** tab.
2. Paste or choose your `.txt` (Netscape) or `.json` cookie file and click **Import**.
3. Hollow stages the cookies safely; the moment you click **Launch**, they load into the browser before any webpage opens.
4. *Getting blocked after switching proxies?* Click **Purge WAF Cookies** in the **Cookies** tab to clear stale Cloudflare/Akamai challenge tokens without logging out of your accounts.

### C. Launch With a Custom Browser Theme ("Launch themed")
Regular Google Chrome (`137+`) ignores custom theme extensions. To launch themed windows:
1. Open **Appearance** in the sidebar.
2. Under **Themed browser engine**, click **Pin installed Chrome for Testing** (instant if already in `/Applications`) or **Download Chrome for Testing**.
3. Pick your **Theme** and **Accent** → click **Apply skin**.
4. On any stopped profile, open the **Launch** menu and choose **Launch themed**.

### D. Run Grok Build & the 4-Tier Fallback Automation Engine
1. Open **Agents → Setup** (or **Preferences**) in the sidebar:
   - **Automation Engine:** Hollow bundles and verifies **Grok Build** (`grok agent stdio`) inside a per-profile macOS Seatbelt sandbox with a lease-fenced 12-tool worker MCP server, backed by External ACP CLIs (`claude`, `codex`, `opencode`, or custom) and Hollow's zero-binary Built-in Micro-Loop.
   - **Model Provider (BYOM):** Choose **xAI / Grok**, **OpenRouter**, **OpenAI**, or **Local Ollama** (`http://127.0.0.1:11434/v1`). API keys remain sealed in Keychain and are injected strictly in-memory (`HOLLOW_MODEL_API_KEY`).
2. Go to any profile → type what you want done (using `@tab` or `@vault:<alias>` chips) → click **Run**. Review or edit proposed steps in **Grok Plan-Mode Review**, approve high-stakes commits or OOPIF autofill fills, and inspect the final structured verdict and `ActionJournal` trail.

### E. Connect Claude Desktop, Claude Code, or Cursor (76 MCP Tools)
Hollow ships a native MCP server (`hollow-mcp`) exposing **76 native browser & automation tools** so external coding agents can list profiles, launch browsers, click, type, and audit fingerprints:
1. Open **Agents → Setup** in the sidebar.
2. Click **Add to Claude Desktop** / **Add to Cursor**, or copy the manual JSON snippet.

### F. Create a fleet from a spreadsheet

**File → Import Spreadsheet…**, or `POST /profiles/import-sheet` with `{ "csv": "..." }`. The header row is `name,proxy,country,blueprint`. Proxy may be `socks5://user:pass@host:port`, `host:port:user:pass`, or the name of a proxy you already saved. Country is an ISO code such as `GB`. Blueprint is `macos`, `windows`, or `linux`. Up to 100 rows. Hollow attaches a matching geo identity and a hardware blueprint, and refuses to launch later if that country disagrees with the timezone or language unless **Allow country mismatch** is on (`allow_geo_mismatch`).

### G. Copy a coherence receipt

On a profile’s Health lens, **Copy receipt** puts a short report on the clipboard. It includes the score, the band, and the findings. It leaves out cookies and full IP addresses. The same text is `GET /profiles/{id}/coherence/receipt` with `Accept: text/plain`. **What a page can read** lists the saved user agent, timezone, language, graphics chip, and exit country in plain language. That panel is the saved profile, not a live browser. The same data is `GET /profiles/{id}/fingerprint-lab`.

### H. Hand a profile to another machine

Stop the profile, then `POST /profiles/{id}/handoff` with a passphrase of at least 8 characters. Hollow writes an encrypted `.hollow` file under `archives/` and deletes the plaintext zip. On the other machine, `POST /archives/import` with the same path and passphrase. Without the passphrase the file does not open.

### I. See who launched a profile

`PUT /team` with `{ "operators": [ { "name": "Ada", "role": "owner" }, { "name": "Bea", "role": "operator" } ] }`. Launch requests may send `X-Hollow-Operator`. Operators can launch. They cannot delete a profile or export an archive. `GET /team/audit` lists recent launches. With no `team.json`, Hollow stays a single-operator install.

### J. Back Up or Move a Profile to Another Mac
1. Stop the profile first.
2. Click **Archives** in the sidebar → select the profile → **Export archive**.
3. Copy the `.zip` file to your backup drive or second Mac and use **Import archive**. *(Keep archives private — they contain your profile's session cookies.)*

---

## 4. Quick Troubleshooting

| Message / Symptom | 10-Second Fix |
| --- | --- |
| **"Browser theming needs a vendored engine…"** | Either click regular **Launch** (unthemed), or go to **Appearance → Themed browser engine** and click **Pin / Download Chrome for Testing**. |
| **"This profile requires a proxy before launching"** | You turned on **Require proxy** for safety, so Hollow blocked a direct connection. Attach a working proxy in the profile's **Overview** tab. |
| **Proxy says `407` or credentials rejected** | Open **Proxies**, select that proxy, re-enter its username & password, and click **Test proxy**. |
| **Profile says "Already running"** | Click **Stop** on the profile first (a browser window is already open, or relaunching will clean up a closed window). |
| **Low Coherence Score on Fingerprint tab** | Click **Quick Fix Config** on the **Fingerprint** tab, then press **`⌘S`** to align timezone, language, and OS headers with your proxy's country. |

---

## 5. Keyboard Shortcuts

- **`⌘N`** — Create a new profile
- **`⌘K`** — Open the **Quick Jump** Command Palette (`⌘K` inside a launched Chrome window summons Co-Pilot Spotlight)
- **`⌘0`** — Switch to the **All Profiles** overview grid
- **`⌘I`** — Toggle the right Profile Settings inspector drawer (`⌘1`–`⌘5` jump between Route, Device, Coherence, Cookies, and AI Rules)
- **`⌘S`** — Save active Profile, Proxy, or Identity draft
- **`⌘R`** — Refresh workspace state from the local server
- **`⌘?`** — Open Help & Shortcuts
- **`↑` / `↓`** — Switch between profiles in the sidebar
- **`Esc`** — Clear the sidebar profile filter or dismiss open overlays

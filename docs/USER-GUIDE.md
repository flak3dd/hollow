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
| **Overview** | At-a-glance dashboard of running browsers, profiles, proxies, and active AI tasks |
| **Profiles** | All your isolated browser profiles (`↑` / `↓` to move, `⌘N` to add) |
| **Proxies** | Add, paste (`host:port:user:pass` or `socks5://...`), and test HTTP / SOCKS5 proxies |
| **Identities** | Reusable location presets (country, city, timezone, language, GPS coordinates) |
| **Archives** | Export or import profiles as portable `.zip` backups |
| **Agents** | Configure your AI model (Ollama, LM Studio, OpenAI, OpenRouter) & run multi-profile tasks |
| **Appearance** | Pick web-panel colors, browser themes, and pin `Chrome for Testing` for themed windows |
| **Preferences** | Light/dark workspace toggle, default themed launch toggle, and onboarding tour |
| **Server / Logs** | Local server status (`127.0.0.1`), data folder button, and live diagnostic logs |

### Inside Any Profile (5 Tabs)
| Tab | What It Controls |
| --- | --- |
| **Overview** | Profile name, color badge, attached Proxy (`Require Proxy` lock), Geo Identity, and Launch / Stop controls |
| **Agent** | Type a plain-English task (e.g., *"Sign in and check order status"*) for an AI agent to run inside this profile |
| **Browser** | Device blueprint, User-Agent, screen size, WebGL GPU, CPU/RAM, noise toggles, and homepage |
| **Cookies** | Import Netscape/JSON cookies (even while the browser is closed!), export cookies, or clear stale bot-check cookies |
| **Fingerprint** | Run the 10-Gate Coherence Check, view your score, and click **Quick Fix Config** |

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

### D. Run a Built-In AI Agent
1. Open **Agents** in the sidebar → choose your AI provider:
   - **Local & free:** Ollama (`http://127.0.0.1:11434/v1`) or LM Studio (`http://127.0.0.1:1234/v1`)
   - **Cloud:** OpenRouter or OpenAI (`https://api.openai.com/v1` + API key)
2. Click **Test endpoint** to confirm the model responds.
3. Go to any profile → **Agent** tab → type what you want done → click **Run**. You can pause, take over manually (e.g., for 2FA), and resume anytime.

### E. Connect Claude Desktop, Claude Code, or Cursor (MCP)
Hollow ships a native MCP server (`hollow-mcp`) so external coding agents can list profiles, launch browsers, click, type, and audit fingerprints:
1. Open **Agents** in the sidebar and scroll to the **MCP configuration** card.
2. Copy the pre-filled JSON snippet (it already points to your `hollow-mcp` binary and `HOLLOW_DATA_DIR`) into Claude Desktop, Claude Code, or Cursor's MCP settings.

### F. Back Up or Move a Profile to Another Mac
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
- **`⌘S`** — Save changes to the current profile
- **`⌘R`** — Refresh workspace state from the local server
- **`↑` / `↓`** — Switch between profiles in the sidebar
- **`Esc`** — Clear the sidebar profile search filter

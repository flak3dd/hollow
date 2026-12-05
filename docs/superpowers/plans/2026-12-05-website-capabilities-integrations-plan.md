# Hollow website — capabilities and integrations update

**Date:** 2026-12-05 (Melbourne)
**Status:** Implemented in the website copy pass on 5 December 2026. Screenshots of the old Profile Agent chrome are still in place; captions no longer name a built-in Profile Agent. New captures of the plan card and harness settings are still outstanding.
**Scope:** `website/` marketing surfaces (homepage, Mac page, SEO/JSON-LD, Privacy, Terms, homepage tests, `website/README.md`).
**Product source of truth:** ADR [`2026-12-05-grok-build-harness-consolidation.md`](../../adr/2026-12-05-grok-build-harness-consolidation.md) (status: Shipped) and the harness now in `crates/api/src/harness/`.

The site still sells the automation stack that ADR deleted. This plan moves the public story onto what the app actually runs, without new anonymity claims, new pricing, or a new checkout flow.

---

## 1. What the site says today

The homepage, Mac landing page, and SEO strings tell one story:

- A **built-in Profile Agent** watches, steers, pauses, and re-runs tasks inside a profile.
- **70 MCP tools** (`hollow-mcp`) are how Claude Desktop, Cursor, and Codex connect.
- Models are **Ollama, LM Studio, vLLM, OpenRouter, and OpenAI**.
- The hero headline is **“Undetectable Autonomous AI Browser”** (`website/client/src/pages/Home.tsx`).

That story is repeated in `website/shared/seo.ts`, `website/shared/macCopy.ts`, `website/client/src/pages/Mac.tsx`, the homepage signal strip (“PROFILE AGENTS · 70 MCP TOOLS”), and `website/server/homepage.test.ts`, which locks several of those phrases in place.

The same homepage also says, in Straight Talk, that changing browser signals does not guarantee anonymity or bypass detection. The H1 and that paragraph cannot both be the product claim.

Privacy and Terms still describe a “built-in Profile Agent” and list **Browser Use Cloud** as an optional AI provider (`website/client/src/pages/Terms.tsx`). The Swift Browser Use client is gone from `apps/HollowApp`. The only remaining reference is the unused config crate `crates/spark`.

Screenshots and demo videos under `/manus-storage/` are labelled as the old Profile Agent, model hub, and agent drawer. The Mac app UI that ships now is `HarnessSettingsCard`, `GrokPlanApprovalCard`, and `ProfileAgentDrawer` (`apps/HollowApp`). Those captures are the wrong chrome for the new section headings.

Numbers that are still accurate and should stay:

| Claim on the site | Still true? |
| --- | --- |
| 70 operator MCP tools | Yes. `crates/api/src/mcp/tests.rs` asserts the catalog length is 70. |
| 48 Chrome 146 device presets | Leave unchanged in this pass. Not part of the harness cut. |
| Local API `127.0.0.1:8787` | Yes. |
| Apple silicon, macOS 14+, Windows later, Intel unsupported | Yes. |
| US$9.99/month subscription copy | Leave billing copy alone. `website/worker/billing.ts` defaults to subscription mode at 999 cents. Sales still require `HOLLOW_SALES_ENABLED=true`. |
| Vault / autofill never sends plaintext secrets to the model | Yes, and stricter now: worker tools return opaque `{{secret:alias.field}}` handles only. |
| iPhone Face ID before a card fill | Still implemented in `apps/HollowiOS`. Keep it. |

---

## 2. What the product does now

Automation above the browser is a four-step ladder. The browser, proxy, vault, and coherence checks stay inside Hollow. External agents never receive a raw CDP port, `hollow.db`, or the 70-tool operator catalog.

| Tier | What runs | What to tell a visitor |
| --- | --- | --- |
| 0 | Saved playbook replay in Rust (`playbooks.rs`). No model call when selectors match. | “Replay a saved run without spending tokens. If a selector misses, Hollow asks the agent to propose a fix and waits for you to keep it.” |
| 1 | Bundled or pinned **Grok Build** (`grok agent stdio`), verified before use. Default profile policy is `Vendored`. | “Grok Build is the default agent. It plans, you approve, then it drives that one profile.” |
| 2 | Any ACP command you pick: **Claude, Codex, OpenCode, or a custom CLI** (`ExternalAcpPreset`). | “Use Claude, Codex, or OpenCode on the same profile, with the same limits.” |
| 3 | Small built-in tool-calling loop, no extra binary (`MinimalBuiltinDriver`). | “If no agent app is installed, Hollow can still run the task on an OpenAI-compatible model you already configured.” |

Two different MCP doors. The site currently describes only the first.

1. **Operator `hollow-mcp`** (no `--mode=worker`): the existing 70 tools. This is the snippet already on the homepage for Claude Desktop, Cursor, and Codex. It can manage profiles, proxies, tasks, and health checks. Keep this snippet. Say it is the operator connection, not “what the in-app agent sees.”
2. **Worker `hollow-mcp --mode=worker`**: 12 tools, pinned to one profile and one lease (`crates/api/src/mcp/worker.rs`). This is what Grok Build and external ACP agents mount. They can observe and act in the browser, list secret *aliases*, request an autofill, replay a trace, propose a heal, and run a coherence check. They cannot delete profiles, export cookies, or open another profile.

Models, all still bring-your-own:

- **xAI / Grok** via Grok Build sign-in (`use_grok_login`, default model id `grok-4.6` in `crates/api/src/harness/config.rs`).
- **OpenRouter, OpenAI**, and local **Ollama** (LM Studio and vLLM remain valid OpenAI-compatible endpoints).
- Keys stay in the Mac keychain. The worker config file is mode `0600` and is not a place the site should claim visitors edit by hand.

Limits worth one sentence in Specs or FAQ, not in the hero:

- One profile has one writer at a time. Parallel work is across profiles (batches), not two agents typing in the same window.
- Host shell, arbitrary files, and direct network tools are denied for the worker. Traffic goes through that profile’s proxy.
- If the agent process dies after a high-stakes step (payment, submit, post), Hollow stops and asks a person before continuing.
- A proposed selector repair lands in quarantine. It does not rewrite the saved playbook until you accept it.

Do not market: guaranteed undetectability, “one-click” MCP install (the UI is a JSON snippet), Browser Use Cloud, a cloud team workspace, Intel or Windows builds, or Grok receiving all 70 tools.

---

## 3. The story the site should tell

One sentence, used as the homepage subhead and the Mac lead:

> Each Mac profile keeps its own device settings, proxy, and cookies. Grok Build — or Claude, Codex, or OpenCode — works inside that profile. Saved steps replay with no model call, and passwords stay on your Mac.

Hero headline replacement (the current H1 is the first change):

> Separate profiles. Agents that stay inside them.

Eyebrow stays “SEPARATE BROWSER PROFILES FOR MAC”. Do not restore the retired line “COMPLETE ANTI-DETECT BROWSER…” (`homepage.test.ts` already forbids it).

Signal strip replacement:

> 48 PRESETS · HOLLOW ENGINE · GROK BUILD · 70 MCP TOOLS

“70 MCP TOOLS” stays, because the operator server is still 70 tools. Add “GROK BUILD” in place of “PROFILE AGENTS”.

---

## 4. Page-by-page edits

### Homepage — `website/client/src/pages/Home.tsx`

**Hero.** Replace the H1 and the paragraph under it (section 3). Download buttons, Apple silicon note, and “Windows coming later” stay.

**Gallery and profile-settings tour.** Soften “built-in AI assistant” to “agent”. The Agent & Memory card currently promises “notes saved for each site” and “saved workflows” as if the old cognitive memory and workflow DSL were still the product. Replace that card’s body with: approval rules, which harness runs (Grok Build by default), model choice, and saved playbooks you can replay. Chips: `Grok Build`, `Approve the plan`, `Your model`, `Saved playbooks`. Do not claim a per-site memory notebook unless a current screen still shows one.

**Automation studio intro** (`#automation`). Replace “built-in assistant or Claude, Cursor, and Codex” with the four-tier idea in plain language: watch a run, connect your own agent over MCP, or replay a saved playbook.

**MCP tab.** Keep the operator JSON snippet and the path `/Applications/Hollow.app/Contents/Resources/hollow-mcp`. Change the heading from “70 built-in tools for Claude Desktop, Cursor, or Codex” to two short blocks:

- Operator: 70 tools for Claude Desktop, Cursor, or Codex. Same snippet as today.
- Inside a run: Grok Build, Claude, Codex, or OpenCode only get the 12 worker tools for that profile. They never see the password.

Do not publish worker CLI flags as a copy-paste config. Visitors do not start worker mode themselves; Hollow starts it per run.

**`automationLayers` (six cards).** Retitle and rewrite:

| # | New title | New text, in substance |
| --- | --- | --- |
| 01 | Grok Build, on by default | Plans the task, shows you the plan, then drives one profile. Switch a profile to Claude, Codex, OpenCode, or the built-in fallback. |
| 02 | Your model | xAI sign-in, or your own Ollama, LM Studio, vLLM, OpenRouter, or OpenAI key. Spend caps still apply. |
| 03 | 70 MCP tools for your agents | Operator connection for Claude Desktop, Cursor, and Codex. Unchanged snippet. |
| 04 | Browser, not a screenshot | The agent reads the page structure and acts in the tab. Auth headers stay hidden in the network view. |
| 05 | Saved playbooks and batches | Replay without a model call. A missed selector is proposed, not applied, until you accept it. Batches run across profiles. |
| 06 | Local API | `http://127.0.0.1:8787` stays on the Mac. |

**Spotlights.** Three beats, same layout:

1. **Plan, then act.** Grok Build proposes steps; you approve, edit, steer, or take over. Image: new capture of `GrokPlanApprovalCard` when one exists. Until then, keep the current live-agent capture and caption it as “watch, steer, pause” without the words “Built-In Profile Agent”.
2. **Grok, local, or your API key.** Add xAI / Grok beside Ollama, OpenRouter, and OpenAI. Keep the connection-test and spend-cap claims only if the settings card still shows them (the harness settings card does).
3. **Vault and wallet.** Keep. This did not change, and iPhone Face ID approval is still real.

**Capability group “Agents & secrets” and “70 MCP tools & Batches”.** Same facts as the six cards, shorter. Mention OpenCode next to Claude and Codex.

**FAQ.** Add one question and amend one answer.

- Amend “Which AI models can I use?” so the first option is Grok Build with an xAI sign-in, then the existing local and OpenAI-compatible list. Say Claude, Codex, and OpenCode can be the agent for a profile, and that Claude Desktop, Cursor, and Codex can also connect as operator MCP clients. Those are different hooks; the FAQ should not collapse them into “70 tools.”
- Add “What can an agent see?” Answer: the open profile’s page, not other profiles, not your shell, and not the password. Fills use a handle and wait for your approval.

Straight Talk stays. It is the correct limit on fingerprint claims. The new H1 has to agree with it.

**Footer line.** “Separate browser profiles and AI tools for your Mac.” can become “Separate browser profiles on your Mac, driven by Grok Build or your own agent.”

### Mac page — `website/client/src/pages/Mac.tsx` and `website/shared/macCopy.ts`

The comparison table cell “Built-in AI agent / MCP” is the line competitors will be judged against. Replace the Hollow cell with:

> Grok Build by default (or Claude, Codex, OpenCode, or a built-in fallback), plus 70 MCP tools (`hollow-mcp`) for Claude Desktop, Cursor, or Codex, and a local API at `127.0.0.1:8787`. Models: xAI, Ollama, LM Studio, vLLM, OpenRouter, OpenAI.

Update the lead, the agents section, and the FAQ “Can I use Hollow with Claude, Cursor or Codex, or with a local model?” to the same split (operator MCP vs in-profile harness). Add OpenCode to that question’s answer. Bump the “checked on” date only when someone re-reads the competitor pages; do not invent new competitor facts in the copy pass.

JSON-LD on the Mac page repeats `MAC_FAQS`. One edit in `macCopy.ts` updates both.

### SEO — `website/shared/seo.ts`

Homepage description and Mac description both say “built-in AI assistant, and 70 MCP tools.” Replace with Grok Build plus the 70-tool operator MCP, and keep “does not guarantee anonymity” wherever that disclaimer already exists. Title tags should not say “Undetectable”.

### Privacy and Terms

- Name **xAI / Grok Build** next to OpenRouter and OpenAI as an optional provider: if you sign in or set an API key, the task prompt and page text the agent reads are sent to that provider.
- Say worker transcripts stay in that profile’s folder on the Mac (`profiles/<id>/grok_workspace/`), and that other profiles are not in that folder.
- Remove **Browser Use Cloud** from Terms unless the app exposes it again. `crates/spark` alone is not a customer feature.
- Keep the existing “local API and stdio MCP stay on the Mac” sentence. It is still true for operator MCP. Add that a cloud model only receives the prompt and page content when you configure one.

### Tests and README

`website/server/homepage.test.ts` asserts “70 Native MCP Tools”, “Built-In Profile Agent you can watch and guide live”, and forbids the old “COMPLETE ANTI-DETECT” line. Update expected strings in the same commit as the copy. Add assertions that the homepage contains “Grok Build” and “OpenCode”, and that it does not contain “Undetectable” or “Browser Use”.

`website/README.md` “Numbers on the page” should add: operator MCP is 70 tools; in-profile agents use the 12-tool worker. The 48-preset line stays.

### Screenshots

Ship the copy against the current images only where the caption no longer names a control the picture does not show. Schedule new macOS captures before calling the automation section visually finished:

1. Harness settings with Grok Build verified and the model list (xAI, local, OpenRouter, OpenAI).
2. Plan approval card (proposed steps, approve / edit).
3. A run that is waiting for a person after a sensitive step.
4. Optional: autofill approval, if the current wallet shot is still accurate.

Label every capture “macOS app screenshot using sample data”, as today.

---

## 5. Order of work

1. Add `website/shared/automationCopy.ts` with the hero lines, six layer cards, FAQ answers, MCP operator blurb, and the Mac comparison cell. Homepage, Mac page, and `seo.ts` read from it so the 70-vs-12 distinction cannot drift.
2. Edit Privacy and Terms (xAI in, Browser Use Cloud out).
3. Update `homepage.test.ts` and run `pnpm test` and `pnpm check` in `website/`.
4. Update `website/README.md` counts.
5. Screenshot pass when new captures exist. Do not block the copy on them, and do not draw fake product UI.

Out of scope for this update: Stripe, Access Key format, Windows download, blueprint counts, and any claim that detection can be bypassed.

---

## 6. Acceptance

A reader who only sees the homepage and the Mac page can answer yes to all of these:

- Grok Build is the default agent, and Claude, Codex, and OpenCode are alternatives.
- Claude Desktop, Cursor, and Codex can also connect through the 70-tool operator MCP, which is a different door from the agent that types in the profile.
- Passwords are not sent to the model. Card fills wait for approval, including on iPhone.
- Saved runs can replay without a model call.
- Nothing on the page says the browser is undetectable, or that an agent can see every profile.

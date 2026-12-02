import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { Router } from "wouter";
import Home from "../client/src/pages/Home";
import Terms from "../client/src/pages/Terms";
import Privacy from "../client/src/pages/Privacy";

describe("homepage release information", () => {
  const markup = renderToStaticMarkup(
    createElement(Router, { ssrPath: "/" }, createElement(Home))
  );

  it("offers only the macOS download and labels Windows as coming later", () => {
    // Only macOS has a build, so there is no platform toggle to pick Windows.
    expect(markup).not.toContain('aria-label="Choose a platform"');
    expect(markup).toContain("Hollow for macOS");
    expect(markup).toContain('href="/downloads/Hollow-macOS.dmg"');
    expect(markup).not.toContain("Hollow-Windows-x64.zip");
    expect(markup).not.toContain("Download for Windows");
    expect(markup).toContain("Download for macOS");
    expect(markup).not.toContain("Download macOS preview");
    expect(markup).toContain("Apple silicon (M1 or later)");
    expect(markup).toContain("How to open an unsigned app on macOS");
    expect(markup).toContain("Windows coming later");
    expect(markup).not.toContain("Direct download");
  });

  it("keeps live subscription details and Stripe checkout CTA visible", () => {
    expect(markup).toContain("Subscription");
    expect(markup).toContain("US$9.99 / month");
    expect(markup).toContain("Access key");
    expect(markup).toContain("Subscribe — US$9.99 / mo");
  });

  it("includes simplified browser-profile settings and automation showcases without Task Recipes or noisy meta strips", () => {
    expect(markup).toContain('id="profile-settings"');
    expect(markup).toContain('id="automation"');
    expect(markup).toContain("/manus-storage/screen-workspace-light.webp");
    expect(markup).toContain("/manus-storage/screen-profile-browser.webp");
    expect(markup).toContain("/manus-storage/hollow-agent-demo.mp4");
    expect(markup).toContain("E-Commerce Checkout Guard");
    expect(markup).toContain("Client Portal Login &amp; 2FA");
    expect(markup).toContain("Monthly Invoice Collection");
    expect(markup).toContain("Multi-Region Storefront QA");
    expect(markup).toContain("70 Native MCP Tools");
    expect(markup).toContain("Contents/Resources/hollow-mcp");
    expect(markup).toContain("Hardware &amp; WebGL Footprint Studio");
    expect(markup).toContain("Hollow Fork (Native)");
    expect(markup).toContain("48 Chrome 146 Blueprints");
    expect(markup).toContain("Local &amp; Hosted Model Hub");
    expect(markup).toContain("GET /agent/config/health");
    expect(markup).toContain("step_started");
    expect(markup).toContain("4-Pillar, 10-Gate Coherence Audit");
    expect(markup).toContain("Selective WAF Purge");
    expect(markup).toContain("Portable archives.");
    expect(markup).toContain("Origin-pinned Vault.");
    expect(markup).toContain("Filtered Network Tap");
    expect(markup).toContain("Self-Healing Hybrid Playbooks");
    expect(markup).not.toContain("COMPLETE ANTI-DETECT BROWSER");
    expect(markup).not.toContain("68 Native MCP Tools");
    expect(markup).not.toContain("Chrome 157");
    expect(markup).not.toContain("7-Gate");
    expect(markup).not.toContain('id="recipes"');
    expect(markup).not.toContain("Task Recipes");
    expect(markup).not.toContain("40 RECIPES");
    expect(markup).not.toContain("HEALTH PROBE · CAPABILITY CACHE");
    expect(markup).not.toContain("70 STDIO MCP TOOLS");
    expect(markup).not.toContain("14 TYPED VERBS · DOM REFS");
    expect(markup).not.toContain("HYBRID PLAYBOOKS · QUARANTINED HEALS");
    expect(markup).not.toContain("127.0.0.1:8787 · SCOPED TOKENS");
  });

  it("combines Your controls and Under the hood into one navigable info container", () => {
    const section = markup.slice(
      markup.indexOf('id="capabilities"'),
      markup.indexOf('class="cap-foot"')
    );
    expect(section).toContain("Your profile.");
    expect(section).toContain("Your controls.");
    expect(section).toContain("UNDER THE HOOD OF EVERY BROWSER PROFILE");
    expect(section).toContain('id="info-mode-controls"');
    expect(section).toContain('id="info-mode-specs"');
    expect(section.match(/<article class="cap-card/g)).toHaveLength(6);
    expect(section.match(/<article class="spec-card/g)).toHaveLength(10);
    expect(section.match(/<li>/g)).toHaveLength(12);
    for (const n of ["01", "02", "03", "04", "05", "06"]) {
      expect(section).toContain(`aria-labelledby="cap-group-${n}"`);
      expect(section).toContain(`id="cap-group-${n}"`);
    }
    for (const title of [
      "Profiles",
      "Browser signals",
      "Network &amp; location",
      "Cookies &amp; checks",
      "Agents &amp; secrets",
      "Automation",
      "Separate profiles.",
      "48 Chrome 146 blueprints.",
      "Hollow Engine &amp; signals.",
      "Cookie Studio.",
      "Coherence &amp; WAF purge.",
      "Geo identities.",
      "Proxy route locks.",
      "Portable archives.",
      "Origin-pinned Vault.",
      "Adaptive agent &amp; guardrails.",
      "Sessions &amp; Playbooks.",
      "70 MCP tools &amp; Fleets.",
      "DEVICE BLUEPRINTS",
      "HOLLOW ENGINE FORK",
      "DETERMINISTIC ENTROPY",
      "SECRET VAULT, MEMORY &amp; GUARDRAILS",
    ]) {
      expect(section).toContain(title);
    }
    // No separate bottom specs section remains outside the unified container.
    expect(markup).not.toContain("specs-bottom-section");
    // The cards are not links, so they must not look like links.
    expect(section).not.toContain("↗");
    expect(section).not.toContain("/ 12");
  });

  it("renders dedicated spotlight header and 3 staggered example screenshots (Profile Agent, Model Hub, Encrypted Autofill Wallet)", () => {
    const automationSection = markup.slice(
      markup.indexOf('id="automation"'),
      markup.indexOf('id="download"')
    );
    expect(automationSection).toContain('id="agent-spotlights"');
    expect(automationSection).toContain("AGENT WORKSPACE, MODELS &amp; WALLET");
    expect(automationSection).toContain("Live agent control, model hub");
    expect(automationSection).toContain("auto-spotlight-stack");
    expect(automationSection).toContain("Saved Cards &amp; Presets");
    expect(automationSection).toContain("Per-Fill Approval");
    expect(automationSection).toContain("Post-Card Freeze");
    expect(automationSection).toContain(
      "Built-In Local Profile Agent &amp; Live SSE"
    );
    expect(automationSection).toContain(
      "/manus-storage/screen-profile-agent.webp"
    );
    expect(automationSection).toContain(
      "Multi-Provider Model Hub &amp; Health Probe"
    );
    expect(automationSection).toContain(
      "/manus-storage/screen-model-hub.webp"
    );
    expect(automationSection).toContain(
      "Saved Cards, Personal Details &amp; Per-Fill Approval"
    );
    expect(automationSection).toContain(
      "/manus-storage/screen-autofill-vault.webp"
    );
    expect(automationSection).toContain("XChaCha20-Poly1305");
    expect(automationSection).toContain("auto-spotlight-row--reversed");
    expect(
      automationSection.match(/class="auto-spotlight-row/g)
    ).toHaveLength(3);

    const automationIdx = markup.indexOf("Built-in AI agents,");
    const signalStripIdx = markup.indexOf(
      "PROFILE ISOLATION, SIGNAL ALIGNMENT &amp; AI AUTOMATION"
    );
    const liveAgentIdx = markup.indexOf(
      "Built-In Local Profile Agent &amp; Live SSE"
    );
    expect(automationIdx).toBeGreaterThan(-1);
    expect(signalStripIdx).toBeGreaterThan(automationIdx);
    expect(liveAgentIdx).toBeGreaterThan(signalStripIdx);
  });

  it("alternates light and dark section shading bands across the homepage", () => {
    expect(markup).toContain('class="tour-section band-light"');
    expect(markup).toContain(
      'class="studio-section auto-spotlight-section band-light"'
    );
    expect(markup).toContain('class="availability band-light"');
    expect(markup).toContain('class="faq-band"');
  });

  it("links to Terms of Service and Privacy Policy in the footer and renders both pages", () => {
    expect(markup).toContain('href="/terms"');
    expect(markup).toContain('href="/privacy"');
    expect(markup).toContain('href="/antidetect-browser-for-mac"');

    const termsMarkup = renderToStaticMarkup(
      createElement(Router, { ssrPath: "/terms" }, createElement(Terms))
    );
    expect(termsMarkup).toContain("Terms of Service");
    expect(termsMarkup).toContain("Acceptable Use");
    expect(termsMarkup).toContain("support@hollowbrowser.com");

    const privacyMarkup = renderToStaticMarkup(
      createElement(Router, { ssrPath: "/privacy" }, createElement(Privacy))
    );
    expect(privacyMarkup).toContain("Privacy Policy");
    expect(privacyMarkup).toContain("Zero cloud profile harvesting");
    expect(privacyMarkup).toContain("privacy@hollowbrowser.com");
  });
});

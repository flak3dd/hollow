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

  it("includes browser-profile settings and automation showcases with screenshots", () => {
    expect(markup).toContain('id="profile-settings"');
    expect(markup).toContain('id="automation"');
    expect(markup).toContain("/manus-storage/screen-workspace-light.webp");
    expect(markup).toContain("/manus-storage/screen-profile-browser.webp");
    expect(markup).toContain("/manus-storage/hollow-agent-demo.mp4");
    expect(markup).toContain("Website Login &amp; 2FA");
    expect(markup).toContain("68 Native MCP Tools");
    expect(markup).toContain("Contents/Resources/hollow-mcp");
    expect(markup).toContain("Hardware &amp; WebGL Footprint Studio");
    expect(markup).toContain("Multi-Provider Model Hub &amp; Health Probe");
    expect(markup).toContain("GET /agent/config/health");
    expect(markup).toContain("step_started");
    expect(markup).toContain("30 Crowd Presets");
    expect(markup).toContain("4-Pillar, 10-Gate Coherence Audit");
    expect(markup).toContain("Selective WAF Purge");
    expect(markup).toContain("Portable archives.");
    expect(markup).toContain("Origin-pinned Vault.");
    expect(markup).toContain("Filtered Network Tap");
    expect(markup).toContain("Self-Healing Hybrid Playbooks");
    expect(markup).not.toContain("COMPLETE ANTI-DETECT BROWSER");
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
    expect(section.match(/<article class="spec-card/g)).toHaveLength(9);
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
      "30 crowd presets.",
      "Signal alignment.",
      "Cookie Studio.",
      "Coherence &amp; WAF purge.",
      "Geo identities.",
      "Proxy route locks.",
      "Portable archives.",
      "Origin-pinned Vault.",
      "Agent &amp; health probe.",
      "Sessions &amp; Playbooks.",
      "68 MCP tools &amp; Fleets.",
      "DEVICE BLUEPRINTS",
      "DETERMINISTIC ENTROPY",
      "SECRET VAULT &amp; NETWORK TAP",
    ]) {
      expect(section).toContain(title);
    }
    // No separate bottom specs section remains outside the unified container.
    expect(markup).not.toContain("specs-bottom-section");
    // The cards are not links, so they must not look like links.
    expect(section).not.toContain("↗");
    expect(section).not.toContain("/ 12");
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

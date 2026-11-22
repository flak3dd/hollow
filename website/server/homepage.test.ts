import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { Router } from "wouter";
import Home from "../client/src/pages/Home";

describe("homepage release information", () => {
  const markup = renderToStaticMarkup(createElement(Router, { ssrPath: "/" }, createElement(Home)));

  it("offers macOS and Windows while qualifying Windows availability", () => {
    expect(markup).toContain('aria-label="Choose a platform"');
    expect(markup).toMatch(/aria-pressed="true">macOS<\/button>/);
    expect(markup).toMatch(/aria-pressed="false">Windows<\/button>/);
    expect(markup).toContain("Windows feature availability has not yet been verified.");
    expect(markup).toContain("macOS interface · captured offline");
  });

  it("shows intended subscription and access while keeping purchase unavailable", () => {
    expect(markup).toContain("Planned subscription");
    expect(markup).toContain("US$9.99 / month");
    expect(markup).toContain("An access key is intended after purchase.");
    expect(markup).toMatch(/<button[^>]*disabled=""[^>]*>Purchase unavailable/);
  });
});

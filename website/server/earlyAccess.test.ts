import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import {
  EarlyAccessForm,
  validateEarlyAccess,
} from "../client/src/components/EarlyAccessForm";

describe("early-access form", () => {
  it("asks for a labelled name, email, and optional platform", () => {
    const markup = renderToStaticMarkup(
      createElement(EarlyAccessForm, {
        source: "availability",
        onSubmit: async () => {},
      })
    );
    expect(markup).toMatch(/<label for="[^"]+-name">Name<\/label>/);
    expect(markup).toMatch(/<label for="[^"]+-email">Email<\/label>/);
    expect(markup).toContain('type="email"');
    expect(markup).toContain("Platform interest");
    expect(markup).toContain('name="company"');
    expect(markup).toContain('tabindex="-1"');
    expect(markup).toContain('aria-live="polite"');
    expect(markup).toContain("Email me updates");
  });

  it("validates name and email in plain words", () => {
    expect(validateEarlyAccess({ name: "", email: "a@b.co" })).toBe(
      "Please enter your name."
    );
    expect(validateEarlyAccess({ name: "Sam", email: "nope" })).toBe(
      "Please enter a valid email address."
    );
    expect(
      validateEarlyAccess({ name: "Sam", email: "sam@example.com" })
    ).toBeNull();
  });
});

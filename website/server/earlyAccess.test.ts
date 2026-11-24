import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import {
  EarlyAccessForm,
  validateEarlyAccess,
} from "../client/src/components/EarlyAccessForm";

describe("early-access form", () => {
  it("asks only for a labelled name and email", () => {
    const markup = renderToStaticMarkup(
      createElement(EarlyAccessForm, { onSubmit: async () => {} })
    );
    expect(markup.match(/<input/g)?.length).toBe(2);
    expect(markup).toMatch(/<label for="[^"]+-name">Name<\/label>/);
    expect(markup).toMatch(/<label for="[^"]+-email">Email<\/label>/);
    expect(markup).toContain('type="email"');
    expect(markup).toContain('aria-live="polite"');
    expect(markup).toContain("Join early access");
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

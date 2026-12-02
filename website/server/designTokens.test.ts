import { readFileSync } from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";

const root = path.resolve(import.meta.dirname, "..");
const read = (file: string) => readFileSync(path.resolve(root, file), "utf8");
const tokens = JSON.parse(read("../design/tokens.json")) as {
  color: Record<string, { dark: string; light: string }>;
};
const pageNavy = tokens.color["bg.deep"].dark.toLowerCase();

describe("website colours come from design/tokens.json", () => {
  it("uses the shared navies instead of its own", () => {
    const css = read("client/src/index.css");
    expect(css).toContain("--night: var(--hollow-dark-bg-deep);");
    expect(css).toContain("--night-raised: var(--hollow-dark-bg-deep-raised);");
    expect(css).toContain("--navy: var(--hollow-dark-bg-base);");
    expect(css).toContain("--navy-inset: var(--hollow-dark-bg-inset);");
    // No hand-written copies of the page navy are left in the stylesheet
    // or the homepage's inline gradients.
    expect(css.toLowerCase()).not.toContain(pageNavy);
    expect(read("client/src/pages/Home.tsx").toLowerCase()).not.toContain(
      pageNavy
    );
  });

  it("keeps the generated website tokens in step with tokens.json", () => {
    const generated = read("client/src/design-tokens.css");
    expect(generated).toContain(`--hollow-dark-bg-deep: ${pageNavy};`);
  });

  it("paints the browser chrome and the pre-render shell in the page navy", () => {
    // These files cannot use CSS variables, so they repeat the token value.
    const manifest = JSON.parse(read("client/public/manifest.json"));
    expect(manifest.background_color.toLowerCase()).toBe(pageNavy);
    expect(manifest.theme_color.toLowerCase()).toBe(pageNavy);
    const shell = read("client/index.html").toLowerCase();
    expect(shell).toContain(
      `<meta name="theme-color" content="${pageNavy}" />`
    );
    expect(shell).toContain(`background: ${pageNavy};`);
  });

  it("renders former white bands as 50% translucent glassmorphism over dark holo backgrounds", () => {
    const css = read("client/src/index.css");
    expect(css).toContain("color-mix(in srgb, var(--navy) 50%, transparent)");
    expect(css).toContain("backdrop-filter: blur(24px) saturate(165%)");
    expect(css).toContain('url("/hollow-midpage-orbit.webp")');
    expect(css).toContain('url("/manus-storage/hollow-emblem-bg.webp")');
    expect(css).not.toMatch(/^\s*background:\s*#fff(fff)?;/m);
    expect(css).not.toMatch(
      /\.band-light[\s\S]*?background:\s*#(f|e)[0-9a-f]{5}/i
    );
  });
});

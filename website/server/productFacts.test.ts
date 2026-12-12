import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { PRODUCT_FACTS } from "../shared/productFacts";
import { SUBSCRIPTION_UNIT_AMOUNT, TRIAL_DAYS } from "../worker/billing";

const websiteRoot = path.resolve(import.meta.dirname, "..");
const repoRoot = path.resolve(websiteRoot, "..");
const read = (rel: string) => fs.readFileSync(path.join(repoRoot, rel), "utf8");
const hasRepo = fs.existsSync(path.join(repoRoot, "crates/validator/src"));

function walk(dir: string): string[] {
  return fs.readdirSync(dir, { withFileTypes: true }).flatMap(entry => {
    const full = path.join(dir, entry.name);
    return entry.isDirectory() ? walk(full) : [full];
  });
}

describe.skipIf(!hasRepo)("product facts match the Hollow sources", () => {
  it("validator check count is the number of distinct Finding ids", () => {
    const ids = new Set<string>();
    for (const file of walk(path.join(repoRoot, "crates/validator/src"))) {
      if (!file.endsWith(".rs")) continue;
      const src = fs.readFileSync(file, "utf8");
      for (const m of src.matchAll(/Finding::new\(\s*"([^"]+)"/g))
        ids.add(m[1]);
    }
    expect(ids.size).toBe(PRODUCT_FACTS.validatorChecks);
  });

  it("trial length is one value in the worker and the macOS app", () => {
    expect(TRIAL_DAYS).toBe(PRODUCT_FACTS.trialDays);
    const swift = read("apps/HollowApp/Sources/HollowApp/TrialManager.swift");
    const m = /static let trialDays = (\d+)/.exec(swift);
    expect(Number(m?.[1])).toBe(PRODUCT_FACTS.trialDays);
  });
});

describe("product facts are quoted consistently on the site", () => {
  it("price matches the worker", () => {
    expect(SUBSCRIPTION_UNIT_AMOUNT).toBe(PRODUCT_FACTS.priceCents);
  });

  it("no stale counts, trial lengths, or 'undetectable' claims remain in site copy", () => {
    const files = [
      ...walk(path.join(websiteRoot, "client/src/pages")),
      ...walk(path.join(websiteRoot, "shared")),
      path.join(websiteRoot, "client/index.html"),
      path.join(websiteRoot, "README.md"),
    ].filter(f => /\.(tsx?|html|md)$/.test(f));
    const stale = [
      /\b(70|82|90) (native |Native |stdio )?MCP/,
      /MCP &amp; API \((70|82)\)/,
      /\b27[- ](point|Live Browser|check)/i,
      /\b2-day\b/i,
      /Undetectable Autonomous/,
      /How to open an unsigned app/,
      /ad-hoc signed, so macOS/,
      /Purchase is intentionally \*\*unavailable\*\*/,
    ];
    for (const file of files) {
      const text = fs.readFileSync(file, "utf8");
      for (const re of stale) {
        expect(
          re.test(text),
          `${path.relative(websiteRoot, file)} matches ${re}`
        ).toBe(false);
      }
    }
  });
});

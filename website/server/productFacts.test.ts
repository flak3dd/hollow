import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { PRODUCT_FACTS } from "../shared/productFacts";
import { SUBSCRIPTION_UNIT_AMOUNT, TRIAL_DAYS } from "../worker/billing";

const websiteRoot = path.resolve(import.meta.dirname, "..");
const repoRoot = path.resolve(websiteRoot, "..");
const read = (rel: string) => fs.readFileSync(path.join(repoRoot, rel), "utf8");
const hasRepo = fs.existsSync(path.join(repoRoot, "crates/api/src/mcp/mod.rs"));

/** Counts `#[tool]` / `#[tool(...)]` attributes, the way rmcp registers tools. */
function toolNames(source: string): string[] {
  const names: string[] = [];
  const lines = source.split("\n");
  let pending = false;
  for (const line of lines) {
    if (/^\s*#\[tool\b/.test(line) && !/#\[tool_router/.test(line)) {
      pending = true;
      continue;
    }
    if (pending) {
      const m = /fn\s+([a-z0-9_]+)/.exec(line);
      if (m) {
        names.push(m[1]);
        pending = false;
      }
    }
  }
  return names;
}

function walk(dir: string): string[] {
  return fs.readdirSync(dir, { withFileTypes: true }).flatMap(entry => {
    const full = path.join(dir, entry.name);
    return entry.isDirectory() ? walk(full) : [full];
  });
}

describe.skipIf(!hasRepo)("product facts match the Hollow sources", () => {
  it("MCP tool counts come from the operator and worker servers", () => {
    const operator = toolNames(read("crates/api/src/mcp/mod.rs"));
    const worker = toolNames(read("crates/api/src/mcp/worker.rs"));
    expect(new Set(operator).size).toBe(operator.length);
    expect(operator.length).toBe(PRODUCT_FACTS.mcpTools);
    expect(worker.length).toBe(PRODUCT_FACTS.mcpWorkerTools);
  });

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

  it("the customer guide quotes the operator tool count", () => {
    const guide = read("docs/CUSTOMER-GUIDE.md");
    expect(guide).toContain(`${PRODUCT_FACTS.mcpTools} tools`);
    expect(guide).not.toContain("70 tools");
  });

  it("the app's MCP catalogue lists every operator tool", () => {
    const swift = read("apps/HollowApp/Sources/HollowApp/AgentsView.swift");
    const operator = toolNames(read("crates/api/src/mcp/mod.rs"));
    for (const name of operator) expect(swift).toContain(`("${name}", "`);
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

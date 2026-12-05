/**
 * Public automation claims. Homepage, Mac page, SEO fallback, and JSON-LD
 * should read these strings so the operator MCP (70 tools) and the in-profile
 * worker (12 tools) are not collapsed into one sentence.
 */

export const HERO_H1 = "Separate profiles. Agents that stay inside them.";

/** Second line of the visual hero. Unique to the homepage; prerender uses it as a leak check. */
export const HERO_H1_EMPHASIS = "Agents that stay inside them.";

export const HERO_SUBHEAD =
  "Each Mac profile keeps its own device settings, proxy, and cookies. Grok Build — or Claude, Codex, or OpenCode — works inside that profile. Saved steps replay with no model call, and passwords stay on your Mac.";

export const HOME_META_DESCRIPTION =
  "Run separate browser profiles on your Mac with Chrome 146 presets, proxies, cookies, Grok Build, and 70 MCP tools.";

export const MAC_META_DESCRIPTION =
  "Hollow is a Mac anti-detect browser for Apple silicon (macOS 14+): unlimited separate profiles on your disk, device and proxy controls, Grok Build, and 70 MCP tools, for US$9.99 a month.";

export const MAC_PRICE_CLAUSE =
  "Hollow is US$9.99 a month for Apple silicon Macs (macOS 14+), with an optional Hollow Engine build and 70 operator MCP tools.";

export const OPERATOR_MCP_SNIPPET = `{
  "mcpServers": {
    "hollow": {
      "command": "/Applications/Hollow.app/Contents/Resources/hollow-mcp",
      "env": { "HOLLOW_API_URL": "http://127.0.0.1:8787" }
    }
  }
}`;

export const OPERATOR_MCP_TITLE =
  "Operator connection for Claude Desktop, Cursor, or Codex.";

export const OPERATOR_MCP_BODY =
  "Add hollow-mcp for 70 tools that manage profiles, proxies, cookies, health checks, and tasks. The local API stays at 127.0.0.1:8787 with per-profile tokens (hlw_tok_…).";

export const WORKER_MCP_TITLE =
  "Inside a run, the agent only sees that profile.";

export const WORKER_MCP_BODY =
  "Grok Build, Claude, Codex, and OpenCode get 12 tools locked to the open profile. They see the page and secret aliases, never the password, and they cannot open another profile or export cookies.";

export const MAC_AI_COMPARE_CELL =
  "Grok Build by default (or Claude, Codex, OpenCode, or a built-in fallback), plus 70 MCP tools (`hollow-mcp`) for Claude Desktop, Cursor, or Codex, and a local API at `127.0.0.1:8787`. Models: xAI, Ollama, LM Studio, vLLM, OpenRouter, OpenAI.";

export const FAQ_MODELS_ANSWER =
  "Grok Build is the default, with an xAI sign-in. You can also run a local model on your Mac (Ollama, LM Studio, or vLLM) or connect OpenRouter or OpenAI with an encrypted key and optional spend limits. Claude, Codex, or OpenCode can be the agent for a profile. Claude Desktop, Cursor, and Codex can also connect separately as operator MCP clients with 70 tools. Those are different connections.";

export const FAQ_AGENT_SEES_QUESTION = "What can an agent see?";

export const FAQ_AGENT_SEES_ANSWER =
  "The open profile’s page. Not your other profiles, not your shell, and not your passwords. Card and login fills use a masked handle and wait for your approval on your Mac or iPhone. If the agent stops after a payment, submit, or post, Hollow asks you before it continues.";

export const AUTOMATION_LAYER_COPY = [
  {
    n: "01",
    title: "Grok Build, on by default",
    text: "Plans the task, shows you the plan, then drives one profile. Switch that profile to Claude, Codex, OpenCode, or the built-in fallback.",
  },
  {
    n: "02",
    title: "Your model",
    text: "Sign in with xAI, or use Ollama, LM Studio, or vLLM on your Mac. OpenRouter and OpenAI work too, with encrypted keys and per-task spend limits.",
  },
  {
    n: "03",
    title: "70 MCP tools for your agents",
    text: "Operator connection for Claude Desktop, Cursor, and Codex. Paste the config. This is not the tool list the in-profile agent receives.",
  },
  {
    n: "04",
    title: "Browser, not a screenshot",
    text: "The agent reads the page structure and acts in the tab. Auth headers stay hidden in the network view.",
  },
  {
    n: "05",
    title: "Saved playbooks and batches",
    text: "Replay a saved run with no model call. A missed selector is proposed, not applied, until you accept it. Batches run across profiles.",
  },
  {
    n: "06",
    title: "Local API",
    text: "Script Hollow over http://127.0.0.1:8787 with profile-scoped tokens. The API stays on your Mac.",
  },
] as const;

export const HARNESS_LADDER = [
  {
    n: "01",
    title: "Saved playbooks",
    text: "Replay a saved run with no model call. If a selector misses, Hollow proposes a fix and waits for you to keep it.",
  },
  {
    n: "02",
    title: "Grok Build",
    text: "The default agent. It shows the plan, you approve, then it drives that one profile.",
  },
  {
    n: "03",
    title: "Claude, Codex, OpenCode",
    text: "Use Claude, Codex, OpenCode, or your own command on the same profile, with the same limits.",
  },
  {
    n: "04",
    title: "Built-in fallback",
    text: "If no agent app is installed, Hollow can still run the task on an OpenAI-compatible model you already configured.",
  },
] as const;

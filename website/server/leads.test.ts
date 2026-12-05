import { afterEach, describe, expect, it, vi } from "vitest";
import worker, { type Env, type WorkerExecutionContext } from "../worker/index";
import { createSqliteD1 } from "./testD1";
import { DOWNLOAD_LINK_ACK, LEAD_ACK } from "../worker/leads";
import type { EmailMessageBuilder } from "../worker/billing";

const ctx: WorkerExecutionContext = { waitUntil() {} };

function setup() {
  const { db, sqlite } = createSqliteD1();
  const sentEmails: EmailMessageBuilder[] = [];
  const env: Env = {
    BILLING_DB: db,
    EMAIL: {
      async send(message) {
        sentEmails.push(message);
        return { messageId: `msg_${sentEmails.length}` };
      },
    },
    HOLLOW_PUBLIC_ORIGIN: "https://hollowbrowser.com",
    HOLLOW_EMAIL_FROM: "access@hollowbrowser.com",
    HOLLOW_EMAIL_REPLY_TO: "support@hollowbrowser.com",
  };
  return { env, sqlite, sentEmails };
}

function postLead(
  env: Env,
  body: Record<string, unknown>,
  ip = "203.0.113.40"
) {
  return worker.fetch(
    new Request("https://hollowbrowser.com/api/leads", {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        "CF-Connecting-IP": ip,
      },
      body: JSON.stringify(body),
    }),
    env,
    ctx
  );
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe("POST /api/leads", () => {
  it("stores a lead, dedupes email and source, and drops the honeypot", async () => {
    const { env, sqlite } = setup();
    const first = await postLead(env, {
      email: "Sam@Example.com",
      name: "Sam",
      source: "availability",
      platform: "macos",
      company: "",
    });
    const firstBody = await first.text();
    expect(first.status).toBe(200);
    expect(firstBody).toBe(JSON.stringify({ ok: true, message: LEAD_ACK }));

    const again = await postLead(env, {
      email: "sam@example.com",
      name: "Samantha",
      source: "availability",
      platform: "windows",
    });
    expect(await again.text()).toBe(firstBody);

    const footer = await postLead(env, {
      email: "sam@example.com",
      name: "Sam",
      source: "footer",
    });
    expect(footer.status).toBe(200);

    const rows = sqlite
      .prepare(
        "SELECT email, source, platform, name FROM leads ORDER BY source"
      )
      .all() as Array<{
      email: string;
      source: string;
      platform: string | null;
      name: string | null;
    }>;
    expect(rows).toEqual([
      {
        email: "sam@example.com",
        source: "availability",
        platform: "windows",
        name: "Samantha",
      },
      {
        email: "sam@example.com",
        source: "footer",
        platform: null,
        name: "Sam",
      },
    ]);

    const honeypot = await postLead(
      env,
      {
        email: "bot@example.com",
        name: "Bot",
        source: "footer",
        company: "Acme Widgets",
      },
      "203.0.113.41"
    );
    expect(honeypot.status).toBe(200);
    expect(await honeypot.json()).toEqual({ ok: true, message: LEAD_ACK });
    expect(
      (
        sqlite
          .prepare("SELECT COUNT(*) AS n FROM leads WHERE email = ?")
          .get("bot@example.com") as { n: number }
      ).n
    ).toBe(0);
  });

  it("rejects a bad email, source, or platform", async () => {
    const { env, sqlite } = setup();
    expect(
      (
        await postLead(env, {
          email: "nope",
          source: "footer",
        })
      ).status
    ).toBe(400);
    expect(
      (
        await postLead(env, {
          email: "ok@example.com",
          source: "billboard",
        })
      ).status
    ).toBe(400);
    expect(
      (
        await postLead(env, {
          email: "ok@example.com",
          source: "footer",
          platform: "android",
        })
      ).status
    ).toBe(400);
    expect(
      (sqlite.prepare("SELECT COUNT(*) AS n FROM leads").get() as { n: number })
        .n
    ).toBe(0);
    expect(
      (
        await worker.fetch(
          new Request("https://hollowbrowser.com/api/leads"),
          env,
          ctx
        )
      ).status
    ).toBe(405);
  });

  it("rate-limits repeated signups", async () => {
    const { env } = setup();
    for (let i = 0; i < 5; i++) {
      const res = await postLead(env, {
        email: "repeat@example.com",
        source: "footer",
        name: "Repeat",
      });
      expect(res.status).toBe(200);
    }
    const limited = await postLead(env, {
      email: "repeat@example.com",
      source: "footer",
      name: "Repeat",
    });
    expect(limited.status).toBe(429);
    expect(await limited.json()).toEqual({
      error: "Please try again in a moment.",
    });
  });

  it("emails the Mac download link once a mobile request is stored", async () => {
    const { env, sentEmails, sqlite } = setup();
    const res = await postLead(env, {
      email: "phone@example.com",
      source: "mobile-download",
      platform: "macos",
    });
    expect(res.status).toBe(200);
    expect(await res.json()).toEqual({
      ok: true,
      message: DOWNLOAD_LINK_ACK,
    });
    expect(sentEmails).toHaveLength(1);
    expect(sentEmails[0].to).toBe("phone@example.com");
    expect(sentEmails[0].subject).toBe("Your Hollow for Mac download link");
    expect(sentEmails[0].text).toContain(
      "https://hollowbrowser.com/downloads/Hollow-macOS.dmg"
    );
    expect(
      (sqlite.prepare("SELECT COUNT(*) AS n FROM leads").get() as { n: number })
        .n
    ).toBe(1);

    const { env: noMail, sqlite: noMailDb } = setup();
    noMail.EMAIL = undefined;
    const stored = await postLead(noMail, {
      email: "phone@example.com",
      source: "mobile-download",
    });
    expect(stored.status).toBe(200);
    expect(await stored.json()).toEqual({
      ok: true,
      message: DOWNLOAD_LINK_ACK,
    });
    expect(
      (
        noMailDb.prepare("SELECT COUNT(*) AS n FROM leads").get() as {
          n: number;
        }
      ).n
    ).toBe(1);
  });
});

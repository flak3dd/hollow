import { describe, expect, it, vi } from "vitest";
import {
  buildMetaCapiPayload,
  resolveMetaFbc,
  sendMetaConversionEvent,
  sha256Normalized,
} from "./metaCapi";

describe("Meta Conversions API (server-side CAPI)", () => {
  it("preserves case sensitivity of fbclid when formatting fbc", () => {
    const fbc = resolveMetaFbc(null, "IwZXh0bgNhZW0BMABhZGlkAasX9_AbCdEf", 1700000000123);
    expect(fbc).toBe("fb.1.1700000000123.IwZXh0bgNhZW0BMABhZGlkAasX9_AbCdEf");
  });

  it("normalizes and SHA-256 hashes email + external_id without leaking plaintext PII", () => {
    const payload = buildMetaCapiPayload(
      {
        eventName: "StartTrial",
        eventId: "evt_stripe_123",
        eventTimeSec: 1700000000,
        eventSourceUrl: "https://hollowbrowser.com/orders",
        email: "  Operator@Example.COM ",
        externalId: 42,
        fbclid: "AbCdEf123",
        value: 0,
        currency: "usd",
        predictedLtv: 9.99,
      },
      "TEST12345"
    );

    expect(payload.test_event_code).toBe("TEST12345");
    const events = payload.data as Array<Record<string, unknown>>;
    expect(events).toHaveLength(1);
    expect(events[0].event_name).toBe("StartTrial");
    expect(events[0].event_id).toBe("evt_stripe_123");
    expect(events[0].action_source).toBe("website");

    const userData = events[0].user_data as Record<string, unknown>;
    expect(userData.em).toEqual([sha256Normalized("operator@example.com")]);
    expect(userData.external_id).toEqual([sha256Normalized("42")]);
    expect(userData.fbc).toBe("fb.1.1700000000000.AbCdEf123");
    expect(JSON.stringify(payload)).not.toContain("Operator@Example.COM");

    const customData = events[0].custom_data as Record<string, unknown>;
    expect(customData).toEqual({
      value: 0,
      currency: "USD",
      predicted_ltv: 9.99,
    });
  });

  it("is a clean no-op when META_PIXEL_ID or META_CAPI_ACCESS_TOKEN is unset", async () => {
    vi.unstubAllEnvs();
    const fakeFetch = vi.fn();
    const res = await sendMetaConversionEvent(
      { eventName: "Lead", eventId: "lead_1", email: "dev@example.com" },
      fakeFetch as unknown as typeof fetch
    );
    expect(res).toEqual({ sent: false, reason: "not_configured" });
    expect(fakeFetch).not.toHaveBeenCalled();
  });

  it("posts JSON event batch to Graph API v22.0 when configured", async () => {
    vi.stubEnv("META_PIXEL_ID", "999888777");
    vi.stubEnv("META_CAPI_ACCESS_TOKEN", "EAAB_token");
    const fakeFetch = vi.fn(async () => new Response(JSON.stringify({ events_received: 1 }), { status: 200 }));

    const res = await sendMetaConversionEvent(
      {
        eventName: "Subscribe",
        eventId: "evt_sub_99",
        email: "pro@example.com",
        value: 9.99,
        currency: "USD",
      },
      fakeFetch as unknown as typeof fetch
    );
    expect(res).toEqual({ sent: true, eventsReceived: 1 });
    expect(fakeFetch).toHaveBeenCalledTimes(1);
    const [calledUrl] = fakeFetch.mock.calls[0] as unknown as [string];
    expect(calledUrl).toContain("https://graph.facebook.com/v22.0/999888777/events");
    vi.unstubAllEnvs();
  });
});

import { describe, expect, it, vi } from "vitest";
import { purchaseRouter, SALES_RELEASE_READY } from "./purchase";
import type { TrpcContext } from "./_core/context";

vi.mock("./db", () => ({ getDb: vi.fn(async () => null) }));
const user = {
  id: 42,
  openId: "buyer",
  name: "Test buyer",
  email: "buyer@example.test",
  loginMethod: "test",
  role: "user",
  createdAt: new Date(),
  updatedAt: new Date(),
  lastSignedIn: new Date(),
} as const;
const context = { user, req: {}, res: {} } as unknown as TrpcContext;

describe("purchase launch gate (dev-only legacy tRPC stub)", () => {
  it("remains closed even when hypothetical configuration is present", async () => {
    vi.stubEnv("HOLLOW_SALES_ENABLED", "true");
    vi.stubEnv("HOLLOW_STRIPE_PRICE_ID", "price_test");
    vi.stubEnv("HOLLOW_PUBLIC_ORIGIN", "https://example.test");
    expect(SALES_RELEASE_READY).toBe(false);
    const caller = purchaseRouter.createCaller(context);
    expect((await caller.availability()).available).toBe(false);
    await expect(
      caller.createCheckout({ browserOrigin: "https://example.test" })
    ).rejects.toThrow("Purchasing is not available yet");
    vi.unstubAllEnvs();
  });
  it("requires an authenticated buyer for checkout and purchase history", async () => {
    const caller = purchaseRouter.createCaller({ ...context, user: null });
    await expect(caller.history()).rejects.toMatchObject({
      code: "UNAUTHORIZED",
    });
    await expect(
      caller.createCheckout({ browserOrigin: "https://example.test" })
    ).rejects.toMatchObject({ code: "UNAUTHORIZED" });
  });
});

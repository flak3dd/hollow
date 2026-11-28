import crypto from "node:crypto";
import { TRPCError } from "@trpc/server";
import { desc, eq } from "drizzle-orm";
import { z } from "zod";
import { licenses } from "../drizzle/schema";
import { getDb } from "./db";
import { protectedProcedure, publicProcedure, router } from "./_core/trpc";

export const LICENSE_PREFIX = "hlw_lic_";

/** Generates a high-entropy opaque license key (`hlw_lic_<48 hex chars>`). */
export function mintLicenseKey(): string {
  return `${LICENSE_PREFIX}${crypto.randomBytes(24).toString("hex")}`;
}

export function isWellFormedLicenseKey(raw: string): boolean {
  const trimmed = raw.trim();
  if (!trimmed.startsWith(LICENSE_PREFIX)) return false;
  const hex = trimmed.slice(LICENSE_PREFIX.length);
  return hex.length >= 32 && hex.length <= 128 && /^[0-9a-fA-F]+$/.test(hex);
}

export function maskLicenseKey(key: string): string {
  if (key.length <= 16) return "hlw_lic_••••";
  return `${key.slice(0, 12)}••••••••${key.slice(-4)}`;
}

export const licenseRouter = router({
  verify: publicProcedure
    .input(z.object({ licenseKey: z.string().min(12).max(255) }))
    .mutation(async ({ input }) => {
      const normalized = input.licenseKey.trim();
      if (!isWellFormedLicenseKey(normalized)) {
        return {
          valid: false,
          status: "invalid" as const,
          expiresAt: null as string | null,
        };
      }
      const db = await getDb();
      if (!db) {
        throw new TRPCError({
          code: "SERVICE_UNAVAILABLE",
          message: "License verification is temporarily unavailable.",
        });
      }
      const [row] = await db
        .select()
        .from(licenses)
        .where(eq(licenses.licenseKey, normalized))
        .limit(1);
      if (!row) {
        return {
          valid: false,
          status: "invalid" as const,
          expiresAt: null as string | null,
        };
      }
      const now = Date.now();
      const expired = row.expiresAt ? row.expiresAt.getTime() <= now : false;
      const activeStatus = row.status === "active" || row.status === "trialing";
      return {
        valid: activeStatus && !expired,
        status: expired ? ("canceled" as const) : row.status,
        expiresAt: row.expiresAt ? row.expiresAt.toISOString() : null,
      };
    }),

  mine: protectedProcedure.query(async ({ ctx }) => {
    const db = await getDb();
    if (!db) {
      throw new TRPCError({
        code: "INTERNAL_SERVER_ERROR",
        message: "License records are temporarily unavailable.",
      });
    }
    const rows = await db
      .select()
      .from(licenses)
      .where(eq(licenses.userId, ctx.user.id))
      .orderBy(desc(licenses.createdAt));
    return rows.map(row => ({
      id: row.id,
      maskedKey: maskLicenseKey(row.licenseKey),
      status: row.status,
      expiresAt: row.expiresAt ? row.expiresAt.toISOString() : null,
      createdAt: row.createdAt.toISOString(),
    }));
  }),
});

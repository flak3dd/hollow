import type { InsertUser, User } from "@shared/types";
import { ENV } from "./_core/env";

/**
 * Dev-only in-memory user store for the local preview harness (`server/_core`).
 * Production runs entirely on Cloudflare Workers + D1 (`worker/index.ts`,
 * `worker/billing.ts`, and `migrations/`).
 */
const devUsers = new Map<string, User>();
let nextId = 1;

export async function getDb(): Promise<null> {
  return null;
}

export async function upsertUser(input: InsertUser): Promise<void> {
  if (!input.openId) {
    throw new Error("User openId is required for upsert");
  }
  const now = new Date();
  const existing = devUsers.get(input.openId);
  if (existing) {
    devUsers.set(input.openId, {
      ...existing,
      name: input.name !== undefined ? (input.name ?? null) : existing.name,
      email: input.email !== undefined ? (input.email ?? null) : existing.email,
      loginMethod:
        input.loginMethod !== undefined
          ? (input.loginMethod ?? null)
          : existing.loginMethod,
      role:
        input.role ??
        (input.openId === ENV.ownerOpenId ? "admin" : existing.role),
      updatedAt: now,
      lastSignedIn: input.lastSignedIn ?? now,
    });
    return;
  }
  devUsers.set(input.openId, {
    id: nextId++,
    openId: input.openId,
    name: input.name ?? null,
    email: input.email ?? null,
    loginMethod: input.loginMethod ?? null,
    role: input.role ?? (input.openId === ENV.ownerOpenId ? "admin" : "user"),
    createdAt: now,
    updatedAt: now,
    lastSignedIn: input.lastSignedIn ?? now,
  });
}

export async function getUserByOpenId(
  openId: string
): Promise<User | undefined> {
  return devUsers.get(openId);
}

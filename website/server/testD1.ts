// Test-only D1 stand-in backed by a real in-memory SQLite database, with the
// same migrations the Worker's hollow-billing database uses. Real SQL catches
// column, conflict-clause and migration mistakes a string-matching fake hides.
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { createRequire } from "node:module";
import type {
  D1DatabaseBinding,
  D1PreparedStatementLike,
} from "../worker/billing";

// Loaded through require: Vite 5's resolver doesn't know node:sqlite yet.
const { DatabaseSync } = createRequire(import.meta.url)(
  "node:sqlite"
) as typeof import("node:sqlite");
type DatabaseSync = InstanceType<typeof DatabaseSync>;

const MIGRATIONS_DIR = join(import.meta.dirname, "..", "migrations");

type SqlValue = string | number | bigint | null | Uint8Array;

function toSql(value: unknown): SqlValue {
  if (value === undefined || value === null) return null;
  if (typeof value === "boolean") return value ? 1 : 0;
  if (
    typeof value === "string" ||
    typeof value === "number" ||
    typeof value === "bigint" ||
    value instanceof Uint8Array
  )
    return value;
  return JSON.stringify(value);
}

export function migrationFiles(): string[] {
  return readdirSync(MIGRATIONS_DIR)
    .filter(name => name.endsWith(".sql"))
    .sort();
}

export function createSqliteD1(options?: { upTo?: string }): {
  db: D1DatabaseBinding;
  sqlite: DatabaseSync;
} {
  const sqlite = new DatabaseSync(":memory:");
  for (const file of migrationFiles()) {
    if (options?.upTo && file > options.upTo) break;
    sqlite.exec(readFileSync(join(MIGRATIONS_DIR, file), "utf8"));
  }
  const db: D1DatabaseBinding = {
    prepare(query: string): D1PreparedStatementLike {
      let args: SqlValue[] = [];
      const stmt: D1PreparedStatementLike = {
        bind(...values: unknown[]) {
          args = values.map(toSql);
          return stmt;
        },
        async first<T>(colName?: string) {
          const row = sqlite.prepare(query).get(...args) as
            | Record<string, unknown>
            | undefined;
          if (!row) return null;
          return (colName ? row[colName] : { ...row }) as T;
        },
        async all<T>() {
          const rows = sqlite.prepare(query).all(...args) as T[];
          return { results: rows.map(r => ({ ...r })) };
        },
        async run() {
          const res = sqlite.prepare(query).run(...args);
          return { success: true, meta: { changes: Number(res.changes) } };
        },
      };
      return stmt;
    },
  };
  return { db, sqlite };
}

/** Read-only, Map-like view over a table so assertions read naturally. */
export function tableView<T>(
  sqlite: DatabaseSync,
  table: string,
  key: string
): { readonly size: number; values(): T[]; get(id: string): T | undefined } {
  return {
    get size() {
      const row = sqlite
        .prepare(`SELECT COUNT(*) AS n FROM ${table}`)
        .get() as {
        n: number;
      };
      return Number(row.n);
    },
    values() {
      return (sqlite.prepare(`SELECT * FROM ${table}`).all() as T[]).map(r => ({
        ...r,
      }));
    },
    get(id: string) {
      const row = sqlite
        .prepare(`SELECT * FROM ${table} WHERE ${key} = ?`)
        .get(id) as T | undefined;
      return row ? { ...row } : undefined;
    },
  };
}

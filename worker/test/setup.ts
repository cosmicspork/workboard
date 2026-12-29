import { applyD1Migrations } from "cloudflare:test";
import { env } from "cloudflare:workers";
import { afterEach, beforeEach, vi } from "vitest";
import { resetJwksCache } from "../src/auth";
import { installAccess } from "./helpers";

// Every test starts from an empty Workboard and a schema built by the real migrations.
beforeEach(async () => {
  await applyD1Migrations(env.DB, env.TEST_MIGRATIONS);
  await env.DB.batch(["task", "project"].map((t) => env.DB.prepare(`DELETE FROM ${t}`)));
  resetJwksCache();
  await installAccess();
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.useRealTimers();
});

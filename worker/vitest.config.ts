import { cloudflareTest, readD1Migrations } from "@cloudflare/vitest-plugin";
import { defineConfig } from "vitest/config";

export default defineConfig(async () => {
  const migrations = await readD1Migrations("./migrations");
  return {
    plugins: [
      cloudflareTest({
        wrangler: { configPath: "./wrangler.jsonc" },
        miniflare: {
          bindings: {
            ACCESS_TEAM_DOMAIN: "team.cloudflareaccess.example",
            ACCESS_AUD: "test-audience",
            SPACES: {
              personal: { label: "Personal", tracon: "https://tracon.example", agents: { "home.access": "tracon", "both.access": "both" } },
              work: { label: "Work", agents: { "mac.access": "macos", "both.access": "both" } },
            },
            TEST_MIGRATIONS: migrations,
          },
        },
      }),
    ],
    test: { include: ["test/**/*.test.ts"], setupFiles: ["./test/setup.ts"], testTimeout: 30_000 },
  };
});

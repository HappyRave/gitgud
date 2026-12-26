import process from "node:process";
import { fileURLToPath } from "node:url";
import adapter from "@sveltejs/adapter-static";
import { sveltekit } from "@sveltejs/kit/vite";
import { vitePreprocess } from "@sveltejs/vite-plugin-svelte";
import { svelteTesting } from "@testing-library/svelte/vite";
import { defineConfig } from "vitest/config";
import pkg from "./package.json" with { type: "json" };
import { changelog } from "./src/build/changelog.ts";

const host = process.env.TAURI_DEV_HOST;

export default defineConfig({
  // A dev build's version (`scripts/release/build.ts` sets it); else the version files'.
  define: {
    __APP_VERSION__: JSON.stringify(process.env.GITGUD_VERSION || pkg.version),
  },
  resolve: {
    alias: {
      $lib: fileURLToPath(new URL("./src/lib", import.meta.url)),
    },
  },
  plugins: [
    sveltekit({
      preprocess: vitePreprocess(),
      adapter: adapter({ fallback: "index.html" }),
    }),
    svelteTesting(),
    changelog(fileURLToPath(new URL(".", import.meta.url))),
  ],
  // Tauri needs a fixed port and must see Rust errors in the terminal.
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host || "127.0.0.1",
    hmr: host ? { protocol: "ws", host, port: 1421 } : undefined,
    watch: { ignored: ["**/src-tauri/**", "**/target/**"] },
  },
  test: {
    environment: "jsdom",
    pool: "threads",
    include: ["src/**/*.test.ts", "scripts/**/*.test.ts"],
    setupFiles: ["src/lib/test/setup.ts"],
    // Above `asyncUtilTimeout` (setup.ts), so a missing element is named rather than timed out.
    testTimeout: 15_000,
    // A test that only passes after another one fails sooner or later; the run prints its seed.
    sequence: { shuffle: true },
    restoreMocks: true,
    unstubGlobals: true,
    // `pnpm coverage`, which CI runs. What only draws in WebGL or a worker counts as uncovered: E2E tests it.
    coverage: {
      include: ["src/**/*.{ts,svelte}", "scripts/release/*.ts"],
      exclude: ["src/**/*.test.ts", "src/lib/dev/**", "src/lib/test/**", "src/lib/api/bindings.ts"],
      reporter: ["text-summary", "html"],
      reportsDirectory: "coverage",
      // The floor: a run that does better raises it here, to commit with the tests that did.
      thresholds: {
        autoUpdate: (now, floor) => Math.max(floor ?? 0, Math.floor(now - 0.5)),
        lines: 85,
        branches: 76,
      },
    },
  },
});

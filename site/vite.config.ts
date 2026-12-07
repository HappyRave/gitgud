import process from "node:process";
import { fileURLToPath } from "node:url";
import adapter from "@sveltejs/adapter-static";
import { sveltekit } from "@sveltejs/kit/vite";
import { vitePreprocess } from "@sveltejs/vite-plugin-svelte";
import { defineConfig } from "vitest/config";

// GitHub Pages serves the project site under /gitgud; `pnpm dev` stays at the root.
const base = process.env.SITE_BASE ?? (process.argv.includes("dev") ? "" : "/gitgud");

export default defineConfig({
  resolve: {
    alias: {
      $lib: fileURLToPath(new URL("./src/lib", import.meta.url)),
    },
  },
  plugins: [
    sveltekit({
      preprocess: vitePreprocess(),
      adapter: adapter(),
      paths: { base: base as "" | `/${string}` },
    }),
  ],
  server: { port: 5180, strictPort: true, host: "127.0.0.1" },
  test: {
    environment: "node",
    include: ["src/**/*.test.ts"],
  },
});

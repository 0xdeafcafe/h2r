import { defineConfig } from "vite";
import solid from "vite-plugin-solid";

// h2r.forbes.red: a static site on GitHub Pages (.github/workflows/pages.yml).
// The Rust module (crates/apps/h2-web) is built into public/h2-web.wasm by
// `bun run wasm` or the workflow; the page loads it at run time.
export default defineConfig({
  plugins: [solid()],
  base: "/",
  // The dashboard's tokens and font come from the Live web app (../web).
  server: { port: 5175, fs: { allow: [".."] } },
  worker: { format: "es" },
  build: { outDir: "dist", target: "es2022" },
});

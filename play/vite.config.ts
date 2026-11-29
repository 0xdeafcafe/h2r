import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";
import solid from "vite-plugin-solid";

// h2r.forbes.red: a static site on GitHub Pages (.github/workflows/pages.yml).
// The Rust module (crates/apps/h2-web) is built into public/h2-web.wasm by
// `bun run wasm` or the workflow; the page loads it at run time.
// Two pages: the site (index.html) and the lite editor (editor/lite/index.html,
// served at /editor/lite/). Studio in the browser at /editor/ is a static page
// in public/editor/ over the module scripts/studio-web.sh builds into
// public/studio/ (docs/editor/web-editor.md); Vite copies both as they are.
// Static files all, so Pages needs no SPA fallback.
const page = (path: string) => fileURLToPath(new URL(path, import.meta.url));

export default defineConfig({
  plugins: [solid()],
  base: "/",
  // The dashboard's tokens and font come from the Live web app (../web).
  server: { port: 5175, fs: { allow: [".."] } },
  worker: { format: "es" },
  build: {
    outDir: "dist",
    target: "es2022",
    rollupOptions: { input: { main: page("./index.html"), lite: page("./editor/lite/index.html") } },
  },
});

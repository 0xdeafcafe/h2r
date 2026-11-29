import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { defineConfig, type Plugin } from "vite";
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

/** three.js's Basis Universal transcoder, served at /basis/ for the room's
 * KTX2 textures (src/room.ts): KTX2Loader fetches the two files by name. */
function basisTranscoder(): Plugin {
  const files = { "basis_transcoder.js": "text/javascript", "basis_transcoder.wasm": "application/wasm" };
  const read = (name: string) => readFileSync(page(`./node_modules/three/examples/jsm/libs/basis/${name}`));
  return {
    name: "basis-transcoder",
    configureServer(server) {
      server.middlewares.use((req, res, next) => {
        const name = req.url?.startsWith("/basis/") ? req.url.slice(7).split("?")[0]! : "";
        if (!(name in files)) return next();
        res.setHeader("Content-Type", files[name as keyof typeof files]);
        res.end(read(name));
      });
    },
    generateBundle() {
      for (const name of Object.keys(files)) this.emitFile({ type: "asset", fileName: `basis/${name}`, source: read(name) });
    },
  };
}

// Seton Kim's dashboard screens (docs/runtime/web-room.md, "Seton Kim's
// screens"): a build made with VITE_SETON=1 shows them, the dev server shows
// them at ?seton, and any other build leaves them out, files and all.
export default defineConfig(({ command }) => ({
  plugins: [solid(), basisTranscoder()],
  base: "/",
  define: { __SETON__: JSON.stringify(process.env.VITE_SETON === "1" ? "on" : command === "serve" ? "query" : "off") },
  // The dashboard's tokens and font come from the Live web app (../web).
  server: { port: 5175, fs: { allow: [".."] } },
  worker: { format: "es" },
  build: {
    outDir: "dist",
    target: "es2022",
    rollupOptions: { input: { main: page("./index.html"), lite: page("./editor/lite/index.html") } },
  },
}));

import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { defineConfig, type Plugin } from "vite";
import solid from "vite-plugin-solid";

// live.forbes.red/halo2/: a static site in the Live deploy; .github/workflows/pages.yml builds it as a check.
// This is the halo2 entry of the web/ workspace: its own Vite build
// (`bun run build:halo2`, `bun run dev:halo2` from web/), separate from the
// Live app's (web/vite.config.ts), so neither bundle holds the other's code.
// The Rust module (crates/apps/h2-web) is built into public/h2-web.wasm by
// `bun run wasm` or the workflow; the page loads it at run time.
// Two pages: the site (index.html) and the lite editor (editor/lite/index.html,
// served at /editor/lite/). Studio in the browser at /editor/ is a static page
// in public/editor/ over the module scripts/studio-web.sh builds into
// public/studio/ (docs/editor/web-editor.md); Vite copies both as they are.
// Static files all, so Pages needs no SPA fallback.
//
// The base path is a build input: H2_PLAY_BASE. A build defaults to "/halo2/"
// (live.forbes.red/halo2/, which the Live deploy uses: crates/live/live-worker/
// deploy.sh), the dev server to "/". The Pages check also builds at "/". Every
// URL the page makes goes through import.meta.env.BASE_URL, or is relative
// (public/editor/index.html). The build always writes to web/dist/halo2/.
const baseFor = (command: "build" | "serve") => {
  const raw = process.env.H2_PLAY_BASE?.trim() || (command === "build" ? "/halo2/" : "/");
  const withLead = raw.startsWith("/") ? raw : `/${raw}`;
  return withLead.endsWith("/") ? withLead : `${withLead}/`;
};
const page = (path: string) => fileURLToPath(new URL(path, import.meta.url));

/** three.js's Basis Universal transcoder, served at <base>basis/ for the room's
 * KTX2 textures (src/room.ts): KTX2Loader fetches the two files by name. */
function basisTranscoder(base: string): Plugin {
  const files = { "basis_transcoder.js": "text/javascript", "basis_transcoder.wasm": "application/wasm" };
  const read = (name: string) => readFileSync(page(`../node_modules/three/examples/jsm/libs/basis/${name}`));
  return {
    name: "basis-transcoder",
    configureServer(server) {
      server.middlewares.use((req, res, next) => {
        const at = `${base}basis/`;
        const name = req.url?.startsWith(at) ? req.url.slice(at.length).split("?")[0]! : "";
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

export default defineConfig(({ command }) => {
  const base = baseFor(command);
  return {
    // This file sits in halo2/, so the page's root is its folder even when
    // Vite is started from web/ (`vite -c halo2/vite.config.ts`).
    root: page("./"),
    plugins: [solid(), basisTranscoder(base)],
    base,
    // The dashboard's tokens and font come from src/shared/ in the Live app's folder (..).
    server: { port: 5175, fs: { allow: [".."] } },
    worker: { format: "es" as const },
    build: {
      outDir: page("../dist/halo2"),
      emptyOutDir: true,
      target: "es2022",
      rollupOptions: { input: { main: page("./index.html"), lite: page("./editor/lite/index.html") } },
    },
  };
});

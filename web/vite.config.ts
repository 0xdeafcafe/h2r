import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { defineConfig, type Plugin } from "vite";
import solid from "vite-plugin-solid";
import { fillNames } from "./src/brand";
import { PLAY_ROOT } from "./src/routes";

const here = (path: string) => fileURLToPath(new URL(`./${path}`, import.meta.url));
const mock = process.env.H2_LIVE_URL ?? "http://127.0.0.1:8075";
/** A remote https server (`bun run dev --live`) routes by Host and SNI, so the
 * proxy names it; a local server keeps this origin's Host. */
const remote = mock.startsWith("https:");
const art = process.env.H2_GAME_ART_URL ?? mock;

/** three.js's Basis Universal transcoder, served at /halo2/basis/ for the
 * room's KTX2 textures (src/halo2/room.ts): KTX2Loader fetches the two files
 * by name. The dev server answers them; the build writes them into
 * dist/halo2/basis/. */
function basisTranscoder(): Plugin {
  const files = { "basis_transcoder.js": "text/javascript", "basis_transcoder.wasm": "application/wasm" };
  const read = (name: string) =>
    readFileSync(here(`node_modules/three/examples/jsm/libs/basis/${name}`));
  const at = `${PLAY_ROOT}basis/`;
  return {
    name: "basis-transcoder",
    configureServer(server) {
      server.middlewares.use((req, res, next) => {
        const name = req.url?.startsWith(at) ? req.url.slice(at.length).split("?")[0]! : "";
        if (!(name in files)) return next();
        res.setHeader("Content-Type", files[name as keyof typeof files]);
        res.end(read(name));
      });
    },
    generateBundle() {
      for (const name of Object.keys(files)) this.emitFile({ type: "asset", fileName: `${at.slice(1)}${name}`, source: read(name) });
    },
  };
}

export default defineConfig({
  // The product names into index.html (src/brand.ts), where the server
  // also reads them for link previews.
  plugins: [solid(), { name: "h2-brand-names", transformIndexHtml: fillNames }, basisTranscoder()],
  base: "/",
  optimizeDeps: { entries: ["index.html", "couch/halo2/edit/index.html"] },
  // h2r in the browser's workers (src/halo2/) are ES modules.
  worker: { format: "es" },
  server: {
    port: 5174,
    // The Halo 2 room's fallback stills are docs/images/web-room/*.webp
    // (src/halo2/styles.css), outside web/: the build bundles them, the dev
    // server may serve them.
    fs: { allow: [".", "../docs/images"] },
    proxy: {
      // changeOrigin stays off for a local server so the mock's well-known names this origin.
      "/v1": { target: mock, ws: true, changeOrigin: remote },
      "/healthz": { target: mock, changeOrigin: remote },
      "/.well-known": { target: mock, changeOrigin: remote },
      // Optional game art; no forwarding headers, so a local server still sees a loopback client.
      // H2_GAME_ART_URL points just this at another server (say, a real one beside the mock).
      "/art/game": { target: art, changeOrigin: art.startsWith("https:") },
      "^/art/emblem/": { target: art, changeOrigin: art.startsWith("https:") },
    },
  },
  build: {
    outDir: "dist",
    target: "es2022",
    // The 3D viewer's chunk and h2r in the browser's (mostly three.js,
    // ~730 kB) are lazy: they load only when a 3D view or the room (/couch) opens,
    // never on first paint. Warn above that, not 500 kB.
    chunkSizeWarningLimit: 800,
    // Two pages: the app (index.html; the room, /couch and /sofa, is its
    // route) and Studio in the browser at /couch/halo2/edit/ (couch/halo2/edit/index.html,
    // docs/apps/studio-web/web-editor.md), a page of its own.
    rolldownOptions: { input: { main: here("index.html"), editor: here("couch/halo2/edit/index.html") } },
  },
});

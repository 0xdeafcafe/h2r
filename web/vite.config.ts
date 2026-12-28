import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { defineConfig, type Plugin } from "vite";
import solid from "vite-plugin-solid";
import { AGENT_PATH, startAgentRelay } from "./mock/agentRelay";
import { fillNames } from "./src/brand";
import { PLAY_ROOT } from "./src/routes";

const here = (path: string) => fileURLToPath(new URL(`./${path}`, import.meta.url));
const mock = process.env.H2_LIVE_URL ?? "http://127.0.0.1:8075";
/** A remote https server (`bun run dev --live`) routes by Host and SNI, so the
 * proxy names it; a local server keeps this origin's Host. */
const remote = mock.startsWith("https:");
const art = process.env.H2_GAME_ART_URL ?? mock;
/** The agent relay's port on 127.0.0.1 (mock/agentRelay.ts); the dev server
 * proxies AGENT_PATH to it. */
const agentPort = Number(process.env.H2_AGENT_RELAY_PORT ?? 5175);

/** The agent API for the browser game on the dev server
 * (docs/extensions/agent/agent-api.md, "The browser game"): the relay that
 * gives each page's game a socket `h2 agent` finds and carries its lines
 * over the page's WebSocket. The dev server only, under Bun (`bun run dev`):
 * the build has none, so the site never relays. */
function agentRelay(): Plugin {
  return {
    name: "h2-agent-relay",
    apply: "serve",
    configureServer(server) {
      const log = (text: string) => server.config.logger.info(text);
      if (typeof Bun === "undefined") {
        log("agent relay: off (it runs under Bun: bun run dev)");
        return;
      }
      try {
        const relay = startAgentRelay({ port: agentPort, log });
        server.httpServer?.on("close", () => relay.stop());
      } catch (e) {
        server.config.logger.warn(`agent relay: off (${e instanceof Error ? e.message : String(e)})`);
      }
    },
  };
}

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

/** What finds a person in a picture (src/halo2/studio/bodyWorker.ts), served
 * at /halo2/body/ beside its model (public/halo2/body/): the library fetches
 * its two files by name, from this site and no other. Its notices go with
 * them, as its licence asks. */
function bodyFinder(): Plugin {
  const files = { "vision_wasm_module_internal.js": "text/javascript", "vision_wasm_module_internal.wasm": "application/wasm", "NOTICE.txt": "text/plain; charset=utf-8" };
  const read = (name: string) => readFileSync(here(`node_modules/@mediapipe/tasks-vision/${name === "NOTICE.txt" ? "NOTICE" : `wasm/${name}`}`));
  const at = `${PLAY_ROOT}body/`;
  return {
    name: "body-finder",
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
  plugins: [solid(), { name: "h2-brand-names", transformIndexHtml: fillNames }, basisTranscoder(), bodyFinder(), agentRelay()],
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
      // The agent relay (agentRelay above), for a page's game worker on localhost.
      [AGENT_PATH]: { target: `ws://127.0.0.1:${agentPort}`, ws: true },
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

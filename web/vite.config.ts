import { defineConfig } from "vite";
import solid from "vite-plugin-solid";
import { fillNames } from "./src/brand";

const mock = process.env.H2_LIVE_URL ?? "http://127.0.0.1:8075";

export default defineConfig({
  // The product names into index.html (src/brand.ts), where the server
  // also reads them for link previews.
  plugins: [solid(), { name: "h2-brand-names", transformIndexHtml: fillNames }],
  base: "/",
  // The halo2 page (halo2/) is a build of its own (halo2/vite.config.ts); this
  // one scans only the Live app's page, so three.js's room code isn't pulled in.
  optimizeDeps: { entries: ["index.html"] },
  server: {
    port: 5174,
    proxy: {
      // changeOrigin stays off so the mock's well-known names this origin.
      "/v1": { target: mock, ws: true },
      "/healthz": { target: mock },
      "/.well-known": { target: mock },
      // Optional game art; no forwarding headers, so a local server still sees a loopback client.
      // H2_GAME_ART_URL points just this at another server (say, a real one beside the mock).
      "/art/game": { target: process.env.H2_GAME_ART_URL ?? mock },
      "^/art/emblem/": { target: process.env.H2_GAME_ART_URL ?? mock },
    },
  },
  build: {
    outDir: "dist",
    target: "es2022",
    // The 3D viewer's chunk (mostly three.js, ~730 kB) is lazy: it loads only
    // when a 3D view opens, never on first paint. Warn above that, not 500 kB.
    chunkSizeWarningLimit: 800,
  },
});

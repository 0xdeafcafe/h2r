// `bun run brand`: draws the web app's icons, its manifest and the
// link-preview cards into web/public from pictures in the repository
// (plan.ts says what and from where). The editor's card is page.html's and
// h2 live's card-live.html; the dashboard's is this tree's own /dash, built into a temporary folder and
// served here with no Live server behind it, so signed out. Run it again
// after the art, the main menu or a name in src/brand.ts changes, and
// commit what it writes.
//
//   bun run brand [--chrome PATH] [--out DIR] [--preview DIR]
//
// --out writes somewhere other than web/public; --preview also writes each
// icon and card into one folder. A headless Chrome draws: --chrome, else
// $CHROME, else the usual install.

import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { build } from "vite";
import { Cdp, defaultChrome, launchChrome } from "../banner/chrome";
import { CARD, CARDS, DASH_SHOT, ICONS, ICO_PARTS, SOURCES, faviconSvg, ico, outputs, webManifest, type Source } from "./plan";

const WEB = resolve(import.meta.dir, "..");
const ROOT = resolve(WEB, "..");

function arg(name: string): string | undefined {
  const i = process.argv.indexOf(name);
  return i >= 0 ? process.argv[i + 1] : undefined;
}

const TYPES: Record<string, string> = { ".png": "image/png", ".svg": "image/svg+xml", ".ttf": "font/ttf", ".webp": "image/webp" };

/** The drawing pages and the sources, by name only: nothing else is served. */
function serve() {
  return Bun.serve({
    hostname: "127.0.0.1",
    port: 0,
    fetch(req) {
      const path = new URL(req.url).pathname;
      const pages: Record<string, string> = { "/": "page.html", "/live": "card-live.html" };
      if (path in pages) return new Response(Bun.file(join(import.meta.dir, pages[path]!)), { headers: { "content-type": "text/html" } });
      const name = path.startsWith("/src/") ? (path.slice(5) as Source) : null;
      if (name && name in SOURCES) {
        const file = join(ROOT, SOURCES[name]);
        return new Response(Bun.file(file), { headers: { "content-type": TYPES[file.slice(file.lastIndexOf("."))] ?? "application/octet-stream" } });
      }
      return new Response("not found", { status: 404 });
    },
  });
}

/** The web app built from this tree into `dist`: its files, its pages at
 *  any other path, and nothing at the Live server's. */
async function serveSite(dist: string) {
  await build({ root: WEB, configFile: join(WEB, "vite.config.ts"), logLevel: "error", build: { outDir: dist, emptyOutDir: true, copyPublicDir: false } });
  return Bun.serve({
    hostname: "127.0.0.1",
    port: 0,
    async fetch(req) {
      const path = decodeURIComponent(new URL(req.url).pathname);
      if (/^\/(v1|healthz|\.well-known|art\/game|art\/emblem)(\/|$)/.test(path)) return new Response("no Live server", { status: 404 });
      for (const dir of path.endsWith("/") ? [] : [dist, join(WEB, "public")]) {
        const file = Bun.file(join(dir, path));
        if (await file.exists()) return new Response(file);
      }
      return new Response(Bun.file(join(dist, "index.html")));
    },
  });
}

const bytes = (dataUrl: string) => new Uint8Array(Buffer.from(dataUrl.slice(dataUrl.indexOf(",") + 1), "base64"));

function write(dir: string, file: string, data: Uint8Array | string) {
  mkdirSync(dirname(join(dir, file)), { recursive: true });
  writeFileSync(join(dir, file), data);
}

/** A tab at `url`, `width` x `height` at `scale` pixels each. With `stopAt`
 *  its clock (performance.now) stops there, in seconds, and it asks for
 *  reduced motion, so the same page gives the same picture. */
async function openTab(cdp: Cdp, url: string, width: number, height: number, { scale = 1, stopAt }: { scale?: number; stopAt?: number } = {}) {
  const { targetId } = await cdp.send("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await cdp.send("Target.attachToTarget", { targetId, flatten: true });
  await cdp.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: scale, mobile: false }, sessionId);
  await cdp.send("Emulation.setDefaultBackgroundColorOverride", { color: { r: 0, g: 0, b: 0, a: 0 } }, sessionId);
  await cdp.send("Page.enable", {}, sessionId);
  if (stopAt !== undefined) {
    await cdp.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] }, sessionId);
    const source = `{ const now = performance.now.bind(performance); performance.now = () => Math.min(now(), ${stopAt * 1000}); }`;
    await cdp.send("Page.addScriptToEvaluateOnNewDocument", { source }, sessionId);
  }
  await cdp.send("Page.navigate", { url }, sessionId);
  const evaluate = async (expression: string) => {
    const r = await cdp.send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true }, sessionId);
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
    return r.result.value;
  };
  return {
    evaluate,
    async until(ready: string, what: string) {
      const deadline = Date.now() + 30_000;
      while (!(await evaluate(ready).catch(() => false))) {
        if (Date.now() > deadline) throw new Error(`${what} did not load`);
        await Bun.sleep(100);
      }
    },
    /** What it shows, a PNG data URL. */
    async picture(): Promise<string> {
      return `data:image/png;base64,${(await cdp.send("Page.captureScreenshot", { format: "png" }, sessionId)).data}`;
    },
  };
}

async function main() {
  const out = resolve(arg("--out") ?? join(WEB, "public"));
  const preview = arg("--preview");
  const server = serve();
  const base = `http://127.0.0.1:${server.port}/`;
  const profile = mkdtempSync(join(tmpdir(), "h2-brand-chrome-"));
  const dist = mkdtempSync(join(tmpdir(), "h2-brand-site-"));
  const chrome = await launchChrome(arg("--chrome") ?? defaultChrome(), profile);
  let cdp: Cdp | null = null;
  let site: Awaited<ReturnType<typeof serveSite>> | null = null;
  try {
    cdp = await Cdp.open(chrome.ws);

    // The icons.
    const page = await openTab(cdp, base, 600, 600);
    await page.until("window.brandReady === true", "the drawing page");
    const drawn = new Map<string, Uint8Array>();
    for (const icon of ICONS) {
      const spec = { src: `/src/${icon.source}`, size: icon.size, svg: SOURCES[icon.source].endsWith(".svg"), scale: icon.scale ?? 1 };
      drawn.set(icon.file, bytes(await page.evaluate(`window.icon(${JSON.stringify(spec)})`)));
    }
    write(out, "favicon.ico", ico(ICO_PARTS.map((i) => ({ size: i.size, png: drawn.get(i.file)! }))));
    write(out, "favicon.svg", faviconSvg(readFileSync(join(ROOT, SOURCES.micro), "utf8")));
    for (const icon of ICONS) if (!ICO_PARTS.includes(icon)) write(out, icon.file, drawn.get(icon.file)!);
    write(out, "manifest.webmanifest", JSON.stringify(webManifest(), null, 2) + "\n");

    // The cards, each photographed at twice its size and scaled down.
    const cards = new Map<keyof typeof CARDS, Uint8Array>();
    const { width, height, quality } = CARD;
    const jpeg = async (src: string, crop?: { x: number; y: number; width: number; height: number }) =>
      bytes(await page.evaluate(`window.jpeg(${JSON.stringify({ src, crop, width, height, quality })})`));
    const ick = await openTab(cdp, `${base}?card=ick`, width, height, { scale: 2 });
    await ick.until("window.brandReady === true", "the ick card");
    await ick.evaluate("window.cardReady");
    cards.set("ick", await jpeg(await ick.picture()));
    const live = await openTab(cdp, `${base}live`, width, height, { scale: 2 });
    await live.until(`location.pathname === "/live" && document.readyState === "complete"`, "the h2 live card");
    await live.evaluate("document.fonts.ready.then(() => true)");
    cards.set("live", await jpeg(await live.picture()));
    site = await serveSite(dist);
    const { path, scale, seconds, crop } = DASH_SHOT;
    const dash = await openTab(cdp, `http://127.0.0.1:${site.port}${path}`, width, height, { scale, stopAt: seconds });
    await dash.until(`performance.now() >= ${seconds * 1000} && !!document.querySelector(".dx-xdash-canvas")`, "the dashboard");
    // The frame after the clock stopped.
    await Bun.sleep(1000);
    cards.set("dash", await jpeg(await dash.picture(), { x: crop.x * scale, y: crop.y * scale, width: crop.width * scale, height: crop.height * scale }));
    for (const [name, data] of cards) write(out, CARDS[name], data);

    if (preview) {
      for (const [file, png] of drawn) write(preview, file, png);
      for (const [name, data] of cards) write(preview, CARDS[name].replace("/", "-"), data);
    }
    console.log(`brand: wrote ${outputs().length} files into ${out}`);
    for (const f of outputs()) console.log(`  ${f}`);
  } finally {
    cdp?.close();
    chrome.proc.kill();
    await chrome.proc.exited;
    rmSync(profile, { recursive: true, force: true });
    rmSync(dist, { recursive: true, force: true });
    site?.stop(true);
    server.stop(true);
  }
}

await main();

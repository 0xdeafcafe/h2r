// Frames of the home screen's room from a real browser, for checking the
// built page and for the dashboard pictures web/scripts/halo2/room.py puts on the
// TV in its stills (docs/apps/h2-web/web-room.md, "Looking at a phase"). It
// starts Vite's dev server, opens the page in headless Chrome at each phase
// (`?room=`), and saves what it shows. Run from web/:
//
//   bun add --no-save puppeteer-core
//   bun scripts/halo2/room-shots.mjs --out DIR [--only disc-wide,nodisc-tall] [--wait 3500]
//
// Writes DIR/<phase>-<shape>.png, DIR/picture-<phase>.png (the 640 x 480
// dashboard alone), DIR/hover-<phase>-<target>.png (the pointer resting on a
// thing in the room, and picture-choose.png with it on the TV),
// DIR/lamp-off-wide.png (the lamp switched off) and DIR/fallback-<shape>.png
// (the page with WebGL off).
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { createServer } from "vite";

const arg = (name, fallback) => {
  const i = process.argv.indexOf(`--${name}`);
  return i < 0 ? fallback : process.argv[i + 1];
};
const out = resolve(arg("out", "shots"));
const only = arg("only", "")?.split(",").filter(Boolean);
const wait = Number(arg("wait", 3500));
const port = Number(arg("port", 5179));
const chrome = arg("chrome", "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome");
if (!existsSync(chrome)) throw new Error(`no browser at ${chrome}; pass --chrome PATH`);
let puppeteer;
try {
  puppeteer = (await import("puppeteer-core")).default;
} catch {
  throw new Error("puppeteer-core is not installed: bun add --no-save puppeteer-core");
}
mkdirSync(out, { recursive: true });

const SHAPES = { wide: { width: 1600, height: 900, deviceScaleFactor: 1 }, tall: { width: 430, height: 880, deviceScaleFactor: 2 } };
const PHASES = ["title", "nodisc", "reading", "disc", "boot"];
/** The pointer resting on a thing, by phase. */
const HOVERS = [["nodisc", "console"], ["nodisc", "screen"], ["nodisc", "github"], ["nodisc", "plaque"], ["nodisc", "lamp"], ["nodisc", "case"], ["disc", "screen"]];
const query = (phase) => `?room=${phase}&tier=${arg("tier", "high")}`;
const wanted = (name) => !only.length || only.includes(name);
const save = (name, bytes) => { writeFileSync(join(out, `${name}.png`), bytes); console.log(name); };
const pause = (ms) => new Promise((done) => setTimeout(done, ms));
const png = (dataUrl) => Buffer.from(dataUrl.slice(dataUrl.indexOf(",") + 1), "base64");

const server = await createServer({ root: join(dirname(fileURLToPath(import.meta.url)), "..", ".."), server: { port, strictPort: true }, logLevel: "warn" });
await server.listen();
const base = `http://localhost:${port}/halo2/`;

async function session(flags, run) {
  const browser = await puppeteer.launch({ executablePath: chrome, headless: true, args: ["--hide-scrollbars", "--autoplay-policy=no-user-gesture-required", ...flags] });
  try {
    const page = await browser.newPage();
    page.on("pageerror", (e) => console.warn("page error:", e.message));
    page.on("console", (m) => { if (m.type() === "error" || m.type() === "warn") console.warn(`page ${m.type()}:`, m.text()); });
    await run(page);
  } finally {
    await browser.close();
  }
}

try {
  await session(["--use-angle=metal", "--enable-gpu", "--ignore-gpu-blocklist"], async (page) => {
    for (const phase of PHASES) {
      for (const [shape, viewport] of Object.entries(SHAPES)) {
        const name = `${phase}-${shape}`;
        if (!wanted(name) && !(shape === "wide" && wanted(`picture-${phase}`))) continue;
        await page.setViewport(viewport);
        await page.goto(base + query(phase), { waitUntil: "load" });
        await page.waitForSelector(".land-room.ready", { timeout: 60000 });
        await pause(wait);
        if (wanted(name)) save(name, await page.screenshot({ type: "png" }));
        if (shape === "wide" && wanted(`picture-${phase}`)) save(`picture-${phase}`, png(await page.evaluate(() => window.h2rRoom.picture())));
      }
    }
    if (wanted("lamp-off-wide")) {
      await page.setViewport(SHAPES.wide);
      await page.goto(base + query("nodisc"), { waitUntil: "load" });
      await page.waitForSelector(".land-room.ready", { timeout: 60000 });
      await page.evaluate(() => window.h2rRoom.lamp(false));
      await pause(wait);
      save("lamp-off-wide", await page.screenshot({ type: "png" }));
    }
    for (const [phase, target] of HOVERS) {
      const name = `hover-${phase}-${target}`;
      if (!wanted(name)) continue;
      await page.setViewport(SHAPES.wide);
      await page.mouse.move(2, 2);
      await page.goto(base + query(phase), { waitUntil: "load" });
      await page.waitForSelector(".land-room.ready", { timeout: 60000 });
      await pause(wait);
      const at = await page.evaluate((t) => window.h2rRoom.where(t), target);
      if (!at) { console.warn(`${name}: the room has no ${target}`); continue; }
      await page.mouse.move(at.x - 6, at.y - 6);
      await page.mouse.move(at.x, at.y, { steps: 4 });
      await pause(1800);
      save(name, await page.screenshot({ type: "png" }));
      if (phase === "nodisc" && target === "screen") save("picture-choose", png(await page.evaluate(() => window.h2rRoom.picture())));
    }
  });
  await session(["--disable-3d-apis"], async (page) => {
    for (const [shape, viewport] of Object.entries(SHAPES)) {
      const name = `fallback-${shape}`;
      if (!wanted(name)) continue;
      await page.setViewport(viewport);
      await page.goto(`${base}?room=nodisc`, { waitUntil: "load" });
      await pause(1500);
      save(name, await page.screenshot({ type: "png" }));
    }
  });
} finally {
  await server.close();
}
process.exit(0);

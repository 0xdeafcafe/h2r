// Frames of the home screen's room from a real browser, for checking the
// built page and for the dashboard pictures play/scripts/room.py puts on the
// TV in its stills (docs/runtime/web-room.md, "Looking at a phase"). It
// starts Vite's dev server, opens the page in headless Chrome at each phase
// (`?room=`), and saves what it shows. Run from play/:
//
//   bun add --no-save puppeteer-core
//   bun scripts/room-shots.mjs --out DIR [--only disc-wide,nodisc-tall] [--wait 3500]
//
// Writes DIR/<phase>-<shape>.png, DIR/picture-<phase>.png (the 640 x 480
// dashboard alone) and DIR/fallback-<shape>.png (the page with WebGL off).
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
const wanted = (name) => !only.length || only.includes(name);
const png = (dataUrl) => Buffer.from(dataUrl.slice(dataUrl.indexOf(",") + 1), "base64");

const server = await createServer({ root: join(dirname(fileURLToPath(import.meta.url)), ".."), server: { port, strictPort: true }, logLevel: "warn" });
await server.listen();
const base = `http://localhost:${port}/`;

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
        await page.goto(`${base}?room=${phase}&tier=${arg("tier", "high")}`, { waitUntil: "load" });
        await page.waitForSelector(".land-room.ready", { timeout: 60000 });
        await new Promise((done) => setTimeout(done, wait));
        if (wanted(name)) {
          writeFileSync(join(out, `${name}.png`), await page.screenshot({ type: "png" }));
          console.log(name);
        }
        if (shape === "wide" && wanted(`picture-${phase}`)) {
          writeFileSync(join(out, `picture-${phase}.png`), png(await page.evaluate(() => window.h2rRoom.picture())));
          console.log(`picture-${phase}`);
        }
      }
    }
  });
  await session(["--disable-3d-apis"], async (page) => {
    for (const [shape, viewport] of Object.entries(SHAPES)) {
      const name = `fallback-${shape}`;
      if (!wanted(name)) continue;
      await page.setViewport(viewport);
      await page.goto(`${base}?room=nodisc`, { waitUntil: "load" });
      await new Promise((done) => setTimeout(done, 1500));
      writeFileSync(join(out, `${name}.png`), await page.screenshot({ type: "png" }));
      console.log(name);
    }
  });
} finally {
  await server.close();
}
process.exit(0);

// Make the plates for Seton Kim's dashboard screens (src/setonSkin.ts;
// docs/runtime/web-room.md, "Seton Kim's screens") from four of his pictures
// at https://setonkim.com/xboxdashboard, used with his permission. The
// pictures are not kept in the repository; fetch them and pass their paths.
// Run from play/:
//
//   bun add --no-save puppeteer-core
//   bun scripts/seton-plates.mjs --home A.jpg --games B.jpg --saved C.jpg --memory D.jpg \
//       [--out public/room/seton] [--preview DIR]
//
// home is his home screen (five orbs), games his games list, saved his saved
// game screen (PLAY GAME, PERSONALIZE, ...), memory his memory screen with
// the console in the middle orb. Each must be 640 x 480. Writes
// OUT/<name>.webp with the parts that are other people's work painted out
// (scripts/seton-plates.ts), and with --preview a finished PNG of each
// screen, for looking at and for sending to him.
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { createServer } from "vite";

const arg = (name, fallback) => {
  const i = process.argv.indexOf(`--${name}`);
  return i < 0 ? fallback : process.argv[i + 1];
};
const here = dirname(fileURLToPath(import.meta.url));
const NAMES = ["home", "games", "saved", "memory"];
const out = resolve(arg("out", join(here, "..", "public", "room", "seton")));
const previews = arg("preview");
const port = Number(arg("port", 5181));
const chrome = arg("chrome", "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome");
if (!existsSync(chrome)) throw new Error(`no browser at ${chrome}; pass --chrome PATH`);
let puppeteer;
try {
  puppeteer = (await import("puppeteer-core")).default;
} catch {
  throw new Error("puppeteer-core is not installed: bun add --no-save puppeteer-core");
}

const TYPES = { ".jpg": "image/jpeg", ".jpeg": "image/jpeg", ".png": "image/png", ".webp": "image/webp", ".ttf": "font/ttf" };
const dataUrl = (path) => `data:${TYPES[extname(path).toLowerCase()]};base64,${readFileSync(path).toString("base64")}`;
const bytes = (url) => Buffer.from(url.slice(url.indexOf(",") + 1), "base64");
mkdirSync(out, { recursive: true });

const server = await createServer({ root: join(here, ".."), server: { port, strictPort: true }, logLevel: "warn" });
await server.listen();
const browser = await puppeteer.launch({ executablePath: chrome, headless: true, args: ["--hide-scrollbars"] });
try {
  const page = await browser.newPage();
  page.on("pageerror", (e) => console.warn("page error:", e.message));
  await page.goto(`http://localhost:${port}/editor/lite/index.html`, { waitUntil: "domcontentloaded" });
  const plates = {};
  for (const name of NAMES) {
    const from = arg(name);
    if (from) {
      const made = await page.evaluate(async (n, picture) => (await import("/scripts/seton-plates.ts")).clean(n, picture), name, dataUrl(resolve(from)));
      writeFileSync(join(out, `${name}.webp`), bytes(made));
      console.log(`${name}.webp: ${(bytes(made).length / 1024).toFixed(0)} KB`);
    }
    plates[name] = dataUrl(join(out, `${name}.webp`));
  }
  if (previews) {
    mkdirSync(resolve(previews), { recursive: true });
    const cover = dataUrl(join(here, "..", "public", "room", "cover.webp"));
    const fonts = { "Share Tech Mono": dataUrl(join(out, "ShareTechMono-Regular.ttf")), Michroma: dataUrl(join(here, "..", "..", "web", "src", "assets", "fonts", "Michroma-Regular.ttf")) };
    const names = await page.evaluate(async () => Object.keys((await import("/scripts/seton-plates.ts")).PREVIEWS));
    for (const name of names) {
      const made = await page.evaluate(async (n, p, c, f) => (await import("/scripts/seton-plates.ts")).preview(n, p, c, f), name, plates, cover, fonts);
      writeFileSync(join(resolve(previews), `seton-${name}.png`), bytes(made));
      console.log(`seton-${name}.png`);
    }
  }
} finally {
  await browser.close();
  await server.close();
}
process.exit(0);

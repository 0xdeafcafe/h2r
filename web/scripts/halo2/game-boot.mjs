// Boots the game in a real browser from a disc image and reports how far it
// got (docs/extensions/agent/agent-api-wire.md, "Checking a boot"). It starts the
// dev server (`bun run dev`: the mock, Vite and the agent relay), opens the
// room in Chrome, hands the page the disc image through its own file input,
// and follows the worker's log (`[halo2] ...`) until the time is up or the
// game fails. Run from web/, after scripts/game-web.sh:
//
//   bun add --no-save puppeteer-core
//   bun scripts/halo2/game-boot.mjs --iso ../disc/halo2.iso --out DIR [--seconds 90] [--headed]
//     [--level halo1/bloodgulch]   local agent relay, h2 on PATH or --h2 PATH
//     [--profile DIR]   separate Chrome test profile for repeat visits
//     [--keys Space@100,Enter@130]   press a key that many seconds after the start
//     [--extra halo1=PATH,halo3=PATH,mappack=PATH]   the visitor's other discs, added first
//
// Writes DIR/console.log (every console line and page error), DIR/shot-<s>.png
// (the page every --every seconds) and DIR/result.json. Exits 0 when the game
// drew a picture, the requested level reached gameplay (when given), and
// neither the page nor the worker reported a failure, 1
// otherwise. While it runs, the game answers `h2 agent` (agent-api-wire.md,
// "The browser game").
import { execFile, spawn } from "node:child_process";
import { promisify } from "node:util";
import { appendFileSync, existsSync, mkdirSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const arg = (name, fallback) => {
  const i = process.argv.indexOf(`--${name}`);
  return i < 0 ? fallback : process.argv[i + 1];
};
const flag = (name) => process.argv.includes(`--${name}`);
const iso = resolve(arg("iso", "../disc/halo2.iso"));
const out = resolve(arg("out", "boot"));
const seconds = Number(arg("seconds", 90));
const every = Number(arg("every", 15));
const port = Number(arg("port", 5174));
const keys = arg("keys", "").split(",").filter(Boolean).map((k) => { const [key, when] = k.split("@"); return { key, when: Number(when) }; });
const chrome = arg("chrome", "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome");
if (!existsSync(iso)) throw new Error(`no disc image at ${iso}; pass --iso PATH`);
if (!existsSync(chrome)) throw new Error(`no browser at ${chrome}; pass --chrome PATH`);
let puppeteer;
try {
  puppeteer = (await import("puppeteer-core")).default;
} catch {
  throw new Error("puppeteer-core is not installed: bun add --no-save puppeteer-core");
}
mkdirSync(out, { recursive: true });
for (const f of readdirSync(out)) if (/^shot-.*\.png$/.test(f)) rmSync(join(out, f));
const logPath = join(out, "console.log");
writeFileSync(logPath, "");
const started = Date.now();
const at = () => ((Date.now() - started) / 1000).toFixed(1).padStart(6);
const lines = [];
const log = (kind, text) => {
  const line = `${at()} ${kind} ${text}`;
  lines.push({ kind, text });
  appendFileSync(logPath, `${line}\n`);
  if (kind !== "log" || text.startsWith("[halo2]")) console.log(line);
};
const pause = (ms) => new Promise((done) => setTimeout(done, ms));

const web = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
// --base URL checks a deployed site (no dev server, no agent relay).
const base = arg("base", `http://localhost:${port}`);
const room = new URL(`${base}/couch`);
const level = arg("level", "");
if (level) {
  if (!["localhost", "127.0.0.1", "[::1]"].includes(room.hostname)) throw new Error("--level needs the local dev server");
  room.searchParams.set("level", level);
}
// Only ask the socket announced by this tab. A menu picture or an
// unrelated, already-running game cannot satisfy a map check.
async function verifyLevel(socket) {
  const call = async (method, params) => {
    const argv = ["agent", "--socket", socket, "--timeout", String(seconds + 5), method];
    if (params) argv.push(JSON.stringify(params));
    const { stdout } = await promisify(execFile)(arg("h2", "h2"), argv, { maxBuffer: 8 << 20 });
    writeFileSync(join(out, `${method}.json`), stdout);
    return JSON.parse(stdout);
  };
  const methods = await call("session.methods");
  const { at } = await call("session.wait", {
    until: { phase: "gameplay", map_ticks: 150 }, timeout_ms: Math.min(600000, seconds * 1000),
  });
  const name = at.map.toLowerCase();
  const expected = level.toLowerCase();
  if (![expected, expected.replace("/", "_"), expected.split("/")[1]].includes(name)) {
    throw new Error(`Expected ${level}, reached ${at.map}`);
  }
  if (at.mode === "multiplayer") {
    await call("world.object", { id: "player.0" });
    if (methods.includes("render.first_person")) await call("render.first_person");
  }
  const frame = await call("render.stats");
  const status = await call("session.status");
  for (const check of [frame.at, status.at]) {
    if (check.activation !== at.activation || check.map !== at.map || check.phase !== "gameplay") {
      throw new Error(`Left ${level} while verifying gameplay`);
    }
  }
  if (!(frame.display_frame?.backend_draws > 0)) throw new Error(`No draw calls for ${level}`);
  return status.at;
}

const up = async () => { try { return (await fetch(`${base}/couch`)).ok; } catch { return false; } };
let server = null;
if (!(await up())) {
  server = spawn("bun", ["run", "dev"], { cwd: web, stdio: ["ignore", "pipe", "pipe"], detached: true });
  server.stdout.on("data", (b) => appendFileSync(logPath, `${at()} dev ${b}`));
  server.stderr.on("data", (b) => appendFileSync(logPath, `${at()} dev ${b}`));
  for (let i = 0; i < 120 && !(await up()); i++) await pause(500);
  if (!(await up())) throw new Error(`the dev server did not come up on ${base}`);
}

const browser = await puppeteer.launch({
  executablePath: chrome,
  userDataDir: flag("profile") ? resolve(arg("profile")) : undefined,
  headless: !flag("headed"),
  protocolTimeout: 600_000,
  defaultViewport: { width: 1280, height: 720 },
  args: ["--enable-unsafe-webgpu", "--enable-gpu", "--use-angle=metal", "--autoplay-policy=no-user-gesture-required", "--hide-scrollbars", "--window-size=1280,800"],
});
let code = 1;
try {
  const page = await browser.newPage();
  page.on("pageerror", (e) => log("pageerror", e.message));
  let verifying = false;
  let gameplay = null;
  page.on("console", (m) => {
    const text = m.text();
    log(m.type() === "error" ? "error" : m.type() === "warn" ? "warn" : "log", text);
    const socket = text.match(/^\[halo2\] agent: h2 agent finds this game at (\/.*\/browser-\d+-\d+\.sock)$/)?.[1];
    if (level && socket && !verifying) {
      verifying = true;
      verifyLevel(socket).then((at) => { gameplay = at; }, (e) => log("error", `[halo2] level check: ${e.message}`));
    }
  });
  page.on("requestfailed", (r) => log("warn", `request failed: ${r.url()} ${r.failure()?.errorText ?? ""}`));
  page.on("response", (r) => { if (r.status() >= 400) log("warn", `HTTP ${r.status()} ${r.url()}`); });
  page.on("workercreated", (w) => log("log", `worker ${w.url()}`));
  await page.goto(room.href, { waitUntil: "domcontentloaded" });
  const gpu = await page.evaluate(async () => {
    if (!navigator.gpu) return "no navigator.gpu";
    const a = await navigator.gpu.requestAdapter();
    return a ? `adapter ${a.info?.vendor ?? ""} ${a.info?.architecture ?? ""}`.trim() : "no adapter";
  });
  log("log", `WebGPU: ${gpu}`);
  const input = await page.waitForSelector('input[type=file][accept=".iso,.xiso"]:not([data-extra])', { timeout: 60_000 });
  for (const pair of arg("extra", "").split(",").filter(Boolean)) {
    const [kind, path] = pair.split("=");
    const extra = await page.waitForSelector(`input[type=file][data-extra="${kind}"]`, { timeout: 60_000 });
    await extra.uploadFile(resolve(path));
    log("log", `${kind} disc handed to the page: ${resolve(path)}`);
    await pause(1500);
  }
  await input.uploadFile(iso);
  log("log", `disc image handed to the page: ${iso}`);
  const failed = () => lines.some((l) => l.kind === "pageerror" || (l.kind === "error" && l.text.startsWith("[halo2]")));
  let shots = 0;
  for (let s = 0; s < seconds && !failed() && !gameplay; s++) {
    await pause(1000);
    for (const k of keys) {
      if (k.when !== s + 1) continue;
      await page.mouse.click(640, 360);
      await page.keyboard.press(k.key, { delay: 120 });
      log("log", `pressed ${k.key}`);
    }
    if ((s + 1) % every === 0) {
      try { await page.screenshot({ path: join(out, `shot-${String(s + 1).padStart(3, "0")}.png`) }); shots++; } catch (e) { log("warn", `screenshot: ${e.message}`); }
    }
  }
  try { await page.screenshot({ path: join(out, "shot-last.png") }); } catch (e) { log("warn", `screenshot: ${e.message}`); }
  const halo = lines.filter((l) => l.text.startsWith("[halo2]")).map((l) => l.text);
  const pictured = halo.includes("[halo2] First picture");
  const result = { iso, seconds: Number(at()), webgpu: gpu, level, gameplay, failed: failed() || Boolean(level && !gameplay), pictured, shots, last: halo.slice(-12) };
  writeFileSync(join(out, "result.json"), `${JSON.stringify(result, null, 2)}\n`);
  console.log(JSON.stringify(result, null, 2));
  code = !result.failed && pictured ? 0 : 1;
} finally {
  if (!flag("keep")) {
    await browser.close();
    if (server) { try { process.kill(-server.pid, "SIGTERM"); } catch {} }
  }
}
if (!flag("keep")) process.exit(code);

// Opens the browser editor in Chrome and waits for its window, so that a
// module that builds and then stops at its start is not taken for a good one
// (docs/apps/studio-web/web-editor.md, "Building it").
//
//   node scripts/ci/start-studio-web.mjs <web/dist, or the address of a site>
//
// CHROME names the browser, else the usual places are tried. Exits 1 with what
// the page and its console said when the editor does not start in a minute and
// a half, or stops in the ten seconds after.
import { spawn } from "node:child_process";
import { createReadStream, existsSync, mkdtempSync, readFileSync, rmSync, statSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { extname, join, normalize } from "node:path";

const START_MS = 90_000;
const STAYS_MS = 10_000;
const TYPES = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm", ".css": "text/css", ".json": "application/json", ".svg": "image/svg+xml" };
const PLACES = ["google-chrome", "google-chrome-stable", "chromium", "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"];

const wait = (ms) => new Promise((done) => setTimeout(done, ms));

/** The built site on this computer: its address. */
function serve(dist) {
  const server = createServer((request, response) => {
    const path = decodeURIComponent(new URL(request.url, "http://x").pathname);
    const file = join(dist, normalize(path === "/ick" ? "/ick.html" : path));
    if (!file.startsWith(join(dist, "/")) || !existsSync(file) || !statSync(file).isFile()) {
      response.writeHead(404).end();
      return;
    }
    response.writeHead(200, { "content-type": TYPES[extname(file)] ?? "application/octet-stream", "content-length": statSync(file).size });
    createReadStream(file).pipe(response);
  });
  return new Promise((done) => server.listen(0, "127.0.0.1", () => done(`http://127.0.0.1:${server.address().port}`)));
}

/** Chrome with nothing of anyone's in it. The editor needs WebGPU: a runner has no graphics card, so there it is the software one. */
async function browser(profile) {
  const flags = ["--headless=new", "--no-sandbox", "--no-first-run", "--mute-audio", "--window-size=1440,900", "--remote-debugging-port=0", `--user-data-dir=${profile}`];
  flags.push("--enable-unsafe-webgpu");
  if (process.platform === "linux") flags.push("--enable-features=Vulkan", "--use-vulkan=swiftshader", "--use-webgpu-adapter=swiftshader", "--enable-unsafe-swiftshader");
  flags.push("about:blank");
  for (const place of process.env.CHROME ? [process.env.CHROME] : PLACES) {
    const run = spawn(place, flags, { stdio: "ignore" });
    const gone = new Promise((done) => run.once("error", () => done(true)));
    if (await Promise.race([gone, wait(500).then(() => false)])) continue;
    for (let i = 0; i < 150; i++) {
      const said = join(profile, "DevToolsActivePort");
      if (existsSync(said) && readFileSync(said, "utf8").includes("\n")) return { run, port: readFileSync(said, "utf8").split("\n")[0] };
      await wait(200);
    }
    run.kill();
    throw new Error(`${place} did not start`);
  }
  throw new Error("no Chrome here: set CHROME");
}

async function page(port, said) {
  const tabs = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
  const socket = new WebSocket(tabs.find((tab) => tab.type === "page").webSocketDebuggerUrl);
  await new Promise((done) => (socket.onopen = done));
  const waiting = new Map();
  socket.onmessage = ({ data }) => {
    const { id, result, method, params } = JSON.parse(data);
    if (id) waiting.get(id)?.(result);
    if (method === "Runtime.consoleAPICalled" && params.type === "error") said.push(params.args.map((a) => a.value ?? a.description).join(" "));
    if (method === "Runtime.exceptionThrown") said.push(params.exceptionDetails.exception?.description ?? params.exceptionDetails.text);
  };
  let last = 0;
  return (method, params = {}) =>
    new Promise((done) => {
      waiting.set(++last, done);
      socket.send(JSON.stringify({ id: last, method, params }));
    });
}

const where = process.argv[2];
if (!where) {
  console.error("start-studio-web: name the built site's directory, or its address");
  process.exit(2);
}
const site = /^https?:/.test(where) ? where.replace(/\/$/, "") : await serve(where);
const profile = mkdtempSync(join(tmpdir(), "studio-start-"));
const { run, port } = await browser(profile);
const said = [];
const send = await page(port, said);
await send("Runtime.enable");
await send("Page.enable");
await send("Page.navigate", { url: `${site}/ick` });

const LOOK = `(() => {
  const start = document.getElementById("studio-start");
  const stopped = document.getElementById("studio-detail")?.textContent;
  return start ? { up: start.hidden, stopped } : { up: false };
})()`;
const began = Date.now();
let up = 0;
let why = "";
while (!why) {
  await wait(500);
  const { up: shown = false, stopped } = (await send("Runtime.evaluate", { expression: LOOK, returnByValue: true }))?.result?.value ?? {};
  if (stopped) why = stopped;
  else if (shown) {
    up ||= Date.now();
    if (Date.now() - up > STAYS_MS) break;
  } else if (Date.now() - began > START_MS) why = "it was still starting";
}
run.kill();
await wait(1000);
rmSync(profile, { recursive: true, force: true, maxRetries: 5 });
if (why) {
  console.error(`start-studio-web: the editor did not open: ${why}`);
  for (const line of said.slice(0, 20)) console.error(`  ${line.slice(0, 2000)}`);
  process.exit(1);
}
console.log(`start-studio-web: the editor opened in ${((up - began) / 1000).toFixed(1)} s and stayed open`);
process.exit(0);

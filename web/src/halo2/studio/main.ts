// /couch/halo2/edit/ (STUDIO_PAGE, src/routes.ts): Studio in the browser (docs/apps/studio-web/web-editor.md). Its
// host first (host.ts), then the modules scripts/studio-web.sh builds into
// public/halo2/studio/: the Dear ImGui provider (imgui-sys-v1.js, .wasm and
// -wrapper.js, whose memory both modules share; the page's importmap names
// the wrapper) and studio-web.js with studio-web_bg.wasm (wasm-bindgen).
// On live.forbes.red studio-web_bg.wasm is a blob (siteBlobs.ts).

import { publicPath, siteUrl } from "../siteBlobs";
import { install } from "./host";

const status = document.getElementById("studio-status")!;
const canvas = document.getElementById("studio-canvas") as HTMLCanvasElement;

function fail(why: string) {
  status.style.display = "block";
  status.textContent = why;
}

// The canvas's drawing buffer follows its CSS size and the pixel ratio.
function fit() {
  const dpr = window.devicePixelRatio || 1;
  const w = Math.floor(canvas.clientWidth * dpr);
  const h = Math.floor(canvas.clientHeight * dpr);
  if (canvas.width !== w || canvas.height !== h) {
    canvas.width = w;
    canvas.height = h;
  }
}
window.addEventListener("resize", fit);
fit();

/** Whether this server has Studio's modules (scripts/studio-web.sh's output), not a page in their place. */
async function built(): Promise<boolean> {
  try {
    const r = await fetch(publicPath("studio/studio-web.js"), { method: "HEAD" });
    return r.ok && /javascript/.test(r.headers.get("content-type") ?? "");
  } catch {
    return false;
  }
}

async function start() {
  if (!("gpu" in navigator)) {
    fail("Studio in the browser draws with WebGPU, which this browser does not offer. Chrome, Edge and Safari 26 have it.");
    return;
  }
  if (!(await built())) {
    fail("Studio is not built on this server: scripts/studio-web.sh builds it into web/public/halo2/studio/.");
    return;
  }
  install(canvas);
  try {
    // Through the importmap's names, so the glue's own imports of
    // "imgui-sys-v1" and "env" get this same module and its memory.
    const provider = "imgui-sys-v1";
    const { memory } = await import(/* @vite-ignore */ provider);
    const { default: init } = await import(/* @vite-ignore */ publicPath("studio/studio-web.js"));
    const wasm = await siteUrl("studio/studio-web_bg.wasm");
    await init({ module_or_path: new URL(wasm, location.href), memory });
  } catch (e) {
    const msg = String((e as Error)?.message ?? e);
    // winit may throw to leave a callback; that is not a failure.
    if (!msg.includes("Using exceptions for control flow")) {
      console.error(document.title, e);
      fail(`Studio could not start: ${msg}`);
    }
  }
}

void start();

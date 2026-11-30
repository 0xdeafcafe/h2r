// The main menu's scene on screen (docs/apps/play-web/web-scene.md, "In the
// page"): a full-screen canvas the scene worker draws into, the load's
// status over it, and Esc or Back to return. Self-contained: it starts the
// worker when it mounts and ends it when it goes; its styles are its own
// (./menuScene.css).

import { Show, createSignal, onCleanup, onMount } from "solid-js";
import { followVisibility } from "./workerFrames";
import type { Opened } from "./disc";
import { devicePixels, hasWebGpu, sceneSources, statsLine, type SceneReply, type SceneRequest, type SceneStats } from "./sceneFiles";
import { publicPath, siteFile } from "./siteBlobs";
import "./menuScene.css";

const MODULE = publicPath("scene/play-web.js");
/** The glue's module, which scripts/play-web.sh writes beside it. */
const WASM = "scene/play-web_bg.wasm";

export function MenuScene(props: { opened: Opened; onBack: () => void }) {
  let canvas!: HTMLCanvasElement;
  const [status, setStatus] = createSignal<string | null>("Loading the main menu's scene from your disc");
  const [err, setErr] = createSignal<string | null>(null);
  const [stats, setStats] = createSignal<SceneStats | null>(null);
  let worker: Worker | null = null;
  let resize: ResizeObserver | null = null;
  let gone = false;

  const stop = (why: string) => {
    setStatus(null);
    setErr(why);
  };
  const key = (e: KeyboardEvent) => {
    if (e.key === "Escape" || e.key === "Backspace") {
      e.preventDefault();
      props.onBack();
    }
  };
  const pixels = () => {
    const r = canvas.getBoundingClientRect();
    return devicePixels(r.width, r.height, devicePixelRatio);
  };
  const send = (q: SceneRequest, transfer: Transferable[] = []) => worker?.postMessage(q, transfer);

  onMount(() => {
    addEventListener("keydown", key);
    if (!hasWebGpu(navigator)) {
      stop("This browser has no WebGPU, which the scene is drawn with. Recent Chrome and Edge have it; Safari and Firefox have it on some systems.");
      return;
    }
    let sources: ReturnType<typeof sceneSources>;
    try {
      sources = sceneSources(props.opened);
    } catch (e) {
      stop((e as Error).message);
      return;
    }
    const offscreen = canvas.transferControlToOffscreen();
    worker = new Worker(new URL("./menuSceneWorker.ts", import.meta.url), { type: "module" });
    onCleanup(followVisibility(worker));
    worker.onmessage = (ev: MessageEvent<SceneReply>) => {
      if (ev.data.kind === "ready") {
        setStatus(null);
        try {
          setStats(JSON.parse(ev.data.stats) as SceneStats);
        } catch {
          setStats(null);
        }
      } else {
        stop(ev.data.message);
      }
    };
    worker.onerror = (e) => stop(e.message || "The scene worker stopped");
    const module = new URL(MODULE, location.href).href;
    // The glue's wasm is a blob on live.forbes.red (siteBlobs.ts); the size
    // waits for the start, so it is sent after it.
    void siteFile(WASM).then(({ url, sha256 }) => {
      if (gone) return;
      const wasm = sha256 ? new URL(url, location.href).href : undefined;
      send({ op: "start", canvas: offscreen, files: sources.files, spec: JSON.stringify(sources.spec), module, wasm, ...pixels() }, [offscreen]);
      resize = new ResizeObserver(() => send({ op: "size", ...pixels() }));
      resize.observe(canvas);
    });
  });
  onCleanup(() => {
    gone = true;
    removeEventListener("keydown", key);
    resize?.disconnect();
    worker?.terminate();
  });

  return (
    <section class="menu-scene" aria-label="The main menu's scene">
      <canvas ref={canvas} class="menu-scene-canvas" aria-hidden="true" />
      <Show when={status()}>
        <p class="menu-scene-status" role="status">{status()}</p>
      </Show>
      <Show when={err()}>
        <p class="menu-scene-err" role="alert">{err()}</p>
      </Show>
      <footer class="menu-scene-foot">
        <span class="menu-scene-stats">{stats() ? statsLine(stats()!) : ""}</span>
        <button type="button" class="menu-scene-back" onClick={() => props.onBack()}>
          Back
        </button>
      </footer>
    </section>
  );
}

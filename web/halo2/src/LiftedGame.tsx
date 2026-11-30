// The lifted game on screen (docs/runtime/web-runtime.md, "In the page"):
// a full-screen canvas the game worker draws the game on, with the worker's
// log, the step it is on and how the machine ended in a panel over it.
// Self-contained: it starts the worker when it mounts and ends it when it
// goes; its styles are its own (./liftedGame.css). Without WebGPU the
// canvas stays dark and the panel says so: the game still runs.

import { For, Show, createSignal, onCleanup, onMount } from "solid-js";
import type { Opened } from "./disc";
import { LIFTER_MODULE, RUNTIME_GLUE, RUNTIME_MODULE, discImage, liftCacheWanted, outcomeName, parseStep, ticksText, type GameReply, type GameRequest } from "./liftedRun";
import { devicePixels, hasWebGpu } from "./sceneFiles";
import { siteFile } from "./siteBlobs";
import "./liftedGame.css";

export function LiftedGame(props: { opened: Opened; onBack: () => void }) {
  let canvas!: HTMLCanvasElement;
  const [lines, setLines] = createSignal<string[]>([]);
  const [now, setNow] = createSignal<string | null>(null);
  const [end, setEnd] = createSignal<string | null>(null);
  const [err, setErr] = createSignal<string | null>(null);
  const [drawing, setDrawing] = createSignal<string | null>(null);
  const [logOpen, setLogOpen] = createSignal(true);
  let worker: Worker | null = null;
  let resize: ResizeObserver | null = null;
  let gone = false;
  const add = (line: string) => setLines((l) => [...l.slice(-199), line]);

  const key = (e: KeyboardEvent) => {
    if (e.key === "Escape" || e.key === "Backspace") {
      e.preventDefault();
      props.onBack();
    }
  };

  const describe = (code: number, report: string) => {
    const s = parseStep(report);
    if (!s) return `${outcomeName(code)}: ${report}`;
    return `${outcomeName(code)} · ${ticksText(s.ticks)} logical · ${s.frames} presents · ${s.slices} slices${s.detail ? ` · ${s.detail}` : ""}`;
  };
  const pixels = () => {
    const r = canvas.getBoundingClientRect();
    return devicePixels(r.width, r.height, devicePixelRatio);
  };

  onMount(() => {
    addEventListener("keydown", key);
    const image = discImage(props.opened);
    if (typeof image === "string") {
      setErr(image);
      return;
    }
    // The canvas goes to the worker only where WebGPU can draw on it.
    const offscreen = hasWebGpu(navigator) ? canvas.transferControlToOffscreen() : undefined;
    worker = new Worker(new URL("./gameWorker.ts", import.meta.url), { type: "module" });
    worker.onmessage = (ev: MessageEvent<GameReply>) => {
      const r = ev.data;
      if (r.kind === "log") add(r.text);
      else if (r.kind === "canvas") {
        add(r.text);
        setDrawing(r.drawing ? null : r.text);
      } else if (r.kind === "step") setNow(`Step ${r.step}: ${describe(r.code, r.report)}`);
      else if (r.kind === "end") {
        setNow(null);
        setEnd(describe(r.code, r.report));
        add(`End: ${describe(r.code, r.report)}`);
      } else {
        setErr(r.message);
        add(`Error: ${r.message}`);
      }
    };
    worker.onerror = (e) => setErr(e.message || "The game worker stopped");
    // The runtime's module and the lifter are blobs on live.forbes.red
    // (siteBlobs.ts); the glue is a static asset beside where the runtime's
    // module is when it isn't one.
    const abs = (url: string) => new URL(url, location.href).href;
    const glue = abs(`${import.meta.env.BASE_URL}${RUNTIME_GLUE}`);
    void Promise.all([siteFile(RUNTIME_MODULE), siteFile(LIFTER_MODULE)]).then(([runtime, lifter]) => {
      if (gone) return;
      const q: GameRequest = {
        op: "start",
        disc: image,
        runtime: glue,
        runtimeWasm: runtime.sha256 ? abs(runtime.url) : undefined,
        lifter: abs(lifter.url),
        lifterSha256: lifter.sha256 ?? undefined,
        options: "",
        liftCache: liftCacheWanted(location.search),
        canvas: offscreen,
        render: "",
        ...pixels(),
      };
      worker?.postMessage(q, offscreen ? [offscreen] : []);
      add("Starting the game worker");
      if (offscreen) {
        resize = new ResizeObserver(() => worker?.postMessage({ op: "size", ...pixels() } satisfies GameRequest));
        resize.observe(canvas);
      }
    });
  });
  onCleanup(() => {
    gone = true;
    removeEventListener("keydown", key);
    resize?.disconnect();
    worker?.terminate();
  });

  return (
    <section class="lifted-game" aria-label="The lifted game">
      <canvas ref={canvas} class="lifted-game-canvas" aria-label="The game" />
      <div class="lifted-game-panel" classList={{ "lifted-game-panel-closed": !logOpen() }}>
        <header class="lifted-game-head">
          <h2 class="lifted-game-title">The lifted game</h2>
          <button type="button" class="lifted-game-toggle" aria-expanded={logOpen()} onClick={() => setLogOpen((o) => !o)}>
            {logOpen() ? "Hide log" : "Show log"}
          </button>
        </header>
        <Show when={logOpen()}>
          <p class="lifted-game-note">Your default.xbe, lifted to WebAssembly in this tab, run on the web runtime and drawn by the native game's renderer on WebGPU.</p>
        </Show>
        <Show when={drawing()}>
          <p class="lifted-game-end" role="status">{drawing()}</p>
        </Show>
        <Show when={now()}>
          <p class="lifted-game-now" role="status">{now()}</p>
        </Show>
        <Show when={end()}>
          <p class="lifted-game-end" role="status">{end()}</p>
        </Show>
        <Show when={err()}>
          <p class="lifted-game-err" role="alert">{err()}</p>
        </Show>
        <Show when={logOpen()}>
          <ol class="lifted-game-log" aria-label="What the worker did">
            <For each={lines()}>{(l) => <li>{l}</li>}</For>
          </ol>
        </Show>
        <button type="button" class="lifted-game-back" onClick={() => props.onBack()}>
          Back
        </button>
      </div>
    </section>
  );
}

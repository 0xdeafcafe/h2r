// The lifted game on screen (docs/runtime/web-runtime.md, "In the page"):
// the game worker's log, the step it is on and how the machine ended.
// Self-contained: it starts the worker when it mounts and ends it when it
// goes; its styles are its own (./liftedGame.css). Nothing draws yet: the
// renderer behind the runtime's present seam is not in the browser build.

import { For, Show, createSignal, onCleanup, onMount } from "solid-js";
import type { Opened } from "./disc";
import { LIFTER_MODULE, RUNTIME_MODULE, discImage, liftCacheWanted, outcomeName, parseStep, ticksText, type GameReply, type GameRequest } from "./liftedRun";
import { siteFile } from "./siteBlobs";
import "./liftedGame.css";

export function LiftedGame(props: { opened: Opened; onBack: () => void }) {
  const [lines, setLines] = createSignal<string[]>([]);
  const [now, setNow] = createSignal<string | null>(null);
  const [end, setEnd] = createSignal<string | null>(null);
  const [err, setErr] = createSignal<string | null>(null);
  let worker: Worker | null = null;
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

  onMount(() => {
    addEventListener("keydown", key);
    const image = discImage(props.opened);
    if (typeof image === "string") {
      setErr(image);
      return;
    }
    worker = new Worker(new URL("./gameWorker.ts", import.meta.url), { type: "module" });
    worker.onmessage = (ev: MessageEvent<GameReply>) => {
      const r = ev.data;
      if (r.kind === "log") add(r.text);
      else if (r.kind === "step") setNow(`Step ${r.step}: ${describe(r.code, r.report)}`);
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
    // Both modules are blobs on live.forbes.red (siteBlobs.ts).
    const abs = (url: string) => new URL(url, location.href).href;
    void Promise.all([siteFile(RUNTIME_MODULE), siteFile(LIFTER_MODULE)]).then(([runtime, lifter]) => {
      if (gone) return;
      const q: GameRequest = {
        op: "start",
        disc: image,
        runtime: abs(runtime.url),
        lifter: abs(lifter.url),
        lifterSha256: lifter.sha256 ?? undefined,
        options: "",
        liftCache: liftCacheWanted(location.search),
      };
      worker?.postMessage(q);
      add("Starting the game worker");
    });
  });
  onCleanup(() => {
    gone = true;
    removeEventListener("keydown", key);
    worker?.terminate();
  });

  return (
    <section class="lifted-game" aria-label="The lifted game">
      <h2 class="lifted-game-title">The lifted game</h2>
      <p class="lifted-game-note">Your default.xbe, lifted to WebAssembly in this tab and run on the web runtime. Nothing is drawn yet; this shows how far the boot gets.</p>
      <Show when={now()}>
        <p class="lifted-game-now" role="status">{now()}</p>
      </Show>
      <Show when={end()}>
        <p class="lifted-game-end" role="status">{end()}</p>
      </Show>
      <Show when={err()}>
        <p class="lifted-game-err" role="alert">{err()}</p>
      </Show>
      <ol class="lifted-game-log" aria-label="What the worker did">
        <For each={lines()}>{(l) => <li>{l}</li>}</For>
      </ol>
      <button type="button" class="lifted-game-back" onClick={() => props.onBack()}>
        Back
      </button>
    </section>
  );
}

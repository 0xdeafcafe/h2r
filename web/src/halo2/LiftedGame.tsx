// The lifted game on screen (docs/runtime/web-runtime/web-runtime.md, "In the page"):
// a full-screen canvas the game worker draws the game on, with the worker's
// log, the step it is on and how the machine ended in a panel over it.
// Self-contained: it starts the worker when it mounts and ends it when it
// goes; its styles are its own (./liftedGame.css). Without WebGPU the
// canvas stays dark and the panel says so: the game still runs.
//
// Input (./pageInput.ts): pads, keys, mouse buttons and look go to the game
// only while it has focus. A click on the canvas focuses it and captures
// the mouse for look; Esc (the browser's) lets the mouse go, and the next
// Esc is the game's Start. The panel's Back button leaves the game.

import { ownedPads } from "../lib/pads";
import { For, Show, createEffect, createSignal, on, onCleanup, onMount } from "solid-js";
import { followVisibility } from "./workerFrames";
import type { Opened } from "./disc";
import { LIFTER_MODULE, devicePixels, hasWebGpu, RUNTIME_GLUE, RUNTIME_MODULE, discImage, liftCacheWanted, outcomeName, parseStep, ticksText, type GameReply, type GameRequest } from "./liftedRun";
import { gameLiveOptions } from "./gameLive";
import { padPorts } from "./padPorts";
import { Held, VIEW_KEYS, gameFocused, portNames, portReports } from "./pageInput";
import { publicPath, siteFile } from "./siteBlobs";
import "./liftedGame.css";

/** How far the game has come up, for the room's setup screen (Home.tsx):
 * fetching the runtime and the lifter, lifting default.xbe, booting the
 * machine, and its first picture. */
export type GameStage = "fetch" | "lift" | "boot" | "picture";

/** How far the download and the build have got (liftedRun.ts `GameReply`). */
export type InstallReport = Extract<GameReply, { kind: "download" | "build" }>;

/** The game's size on the room's tube, in device pixels: the tube's own picture (dashboard.ts, SCREEN_W and SCREEN_H). */
const TUBE_PIXELS = { width: 640, height: 480 } as const;

/** The stage a worker's log line starts. */
export function stageOf(line: string): GameStage | null {
  if (line.startsWith("Loaded the runtime")) return "lift";
  if (line.startsWith("Compiled the lifted module") || line.startsWith("Booted the machine")) return "boot";
  return null;
}

export function LiftedGame(props: {
  opened: Opened;
  onBack: () => void;
  /** Each stage as the game reaches it. */
  onStage?: (stage: GameStage) => void;
  /** The download's bytes and the build's states as they come. */
  onInstall?: (report: InstallReport) => void;
  /** What stopped the game: the worker's error, a disc it can't boot, or
   * the machine ending other than by a quit. */
  onError?: (message: string) => void;
  /** The remembered disc's name when this is its boot: a failure says it
   * won't start by itself next time (bootMark.ts). */
  remembered?: string;
  /** The game quit to the dashboard (signed out from its main menu): the machine has ended. */
  onQuit?: () => void;
  /** The panel starts closed: the room shows how far the game has come. */
  quiet?: boolean;
  /** The game plays on the room's TV (Home.tsx, the couch view): it draws at
   * the tube's 640 x 480, and each frame comes back through `onPicture`. */
  tube?: () => boolean;
  /** A frame of the game's picture for the tube, the receiver's to close. */
  onPicture?: (frame: ImageBitmap) => void;
  /** The room's views take their key (pageInput.ts, `VIEW_KEYS`): the game
   * never sees it. */
  viewTaken?: boolean;
  /** The page's way to capture the mouse for the game while its canvas is not what was clicked. */
  bind?: (api: { capture(): void }) => void;
}) {
  let canvas!: HTMLCanvasElement;
  const [lines, setLines] = createSignal<string[]>([]);
  const [now, setNow] = createSignal<string | null>(null);
  const [end, setEnd] = createSignal<string | null>(null);
  const [err, setErr] = createSignal<string | null>(null);
  const [drawing, setDrawing] = createSignal<string | null>(null);
  const [logOpen, setLogOpen] = createSignal(!props.quiet);
  let pictured = false;
  /** The failure's headline: before the first picture it failed to start. */
  const [failedHow, setFailedHow] = createSignal("");
  let worker: Worker | null = null;
  let resize: ResizeObserver | null = null;
  let gone = false;
  // Each line also goes to the console, where it can be read when the log
  // panel is out of view (the room's TV).
  const add = (line: string) => {
    console.info(`[halo2] ${line}`);
    setLines((l) => [...l.slice(-199), line]);
  };
  const fail = (message: string) => {
    if (err()) return;
    setFailedHow(pictured ? "Halo 2 failed." : "Halo 2 failed to start.");
    setErr(message);
    props.onError?.(message);
  };

  // What the page has passed to the game and not let go (./pageInput.ts).
  const held = new Held();
  let frame = 0;
  let wasFocused = false;
  const focused = () => gameFocused(document, canvas);
  const locked = () => document.pointerLockElement === canvas;
  const key = (down: boolean) => (e: KeyboardEvent) => {
    if (!focused()) return;
    if (props.viewTaken && VIEW_KEYS.includes(e.code)) return;
    // The game's keys are the game's: no page scroll on Space, no focus
    // walk on Tab.
    e.preventDefault();
    if (!e.repeat) held.key(e.code, down);
  };
  const keyDown = key(true);
  const keyUp = key(false);
  const button = (down: boolean) => (e: MouseEvent) => {
    if (locked()) held.button(e.button, down);
  };
  const mouseDown = button(true);
  const mouseUp = button(false);
  const mouseMove = (e: MouseEvent) => {
    if (locked()) held.motion(e.movementX, e.movementY);
  };
  const capture = () => {
    canvas.focus();
    if (!locked()) void Promise.resolve(canvas.requestPointerLock()).catch(() => {});
  };
  // Once a frame: the pads on their ports (./padPorts.ts; at rest out of
  // focus), and what came since.
  const post = () => {
    const now = focused();
    if (wasFocused && !now) held.release();
    wasFocused = now;
    const pads = ownedPads();
    worker?.postMessage({ op: "input", ...held.take(portReports(pads, now, padPorts), portNames(pads, padPorts)) } satisfies GameRequest);
    frame = requestAnimationFrame(post);
  };

  const describe = (code: number, report: string) => {
    const s = parseStep(report);
    if (!s) return `${outcomeName(code)}: ${report}`;
    return `${outcomeName(code)} · ${ticksText(s.ticks)} logical · ${s.frames} presents · ${s.slices} slices${s.detail ? ` · ${s.detail}` : ""}`;
  };
  const pixels = () => {
    if (props.tube?.()) return { ...TUBE_PIXELS };
    const r = canvas.getBoundingClientRect();
    return devicePixels(r.width, r.height, devicePixelRatio);
  };
  props.bind?.({ capture });
  // On the room's tube, or back on the canvas: the size and the copies follow.
  createEffect(on(() => !!props.tube?.(), (on) => {
    worker?.postMessage({ op: "tube", on } satisfies GameRequest);
    worker?.postMessage({ op: "size", ...pixels() } satisfies GameRequest);
  }, { defer: true }));

  onMount(() => {
    addEventListener("keydown", keyDown);
    addEventListener("keyup", keyUp);
    addEventListener("mousedown", mouseDown);
    addEventListener("mouseup", mouseUp);
    addEventListener("mousemove", mouseMove);
    const image = discImage(props.opened);
    if (typeof image === "string") {
      fail(image);
      return;
    }
    // The canvas goes to the worker only where WebGPU can draw on it.
    const offscreen = hasWebGpu(navigator) ? canvas.transferControlToOffscreen() : undefined;
    worker = new Worker(new URL("./gameWorker.ts", import.meta.url), { type: "module" });
    onCleanup(followVisibility(worker));
    worker.onmessage = (ev: MessageEvent<GameReply>) => {
      const r = ev.data;
      if (r.kind === "picture") {
        if (props.onPicture && props.tube?.()) props.onPicture(r.frame);
        else r.frame.close();
      } else if (r.kind === "log") {
        add(r.text);
        const stage = stageOf(r.text);
        if (stage) props.onStage?.(stage);
      }
      else if (r.kind === "download" || r.kind === "build") props.onInstall?.(r);
      else if (r.kind === "canvas") {
        add(r.text);
        setDrawing(r.drawing ? null : r.text);
      } else if (r.kind === "step") {
        setNow(`Step ${r.step}: ${describe(r.code, r.report)}`);
        // The first step that presents a frame: the game has a picture.
        if (!pictured && (outcomeName(r.code) === "presented" || (parseStep(r.report)?.frames ?? 0) > 0)) { pictured = true; props.onStage?.("picture"); }
      }
      else if (r.kind === "end") {
        setNow(null);
        setEnd(describe(r.code, r.report));
        add(`End: ${describe(r.code, r.report)}`);
        // Not a quit: the machine stopped under the game.
        const detail = parseStep(r.report)?.detail;
        fail(`The machine ${outcomeName(r.code)}${detail ? `: ${detail}` : ""}`);
      } else if (r.kind === "quit") {
        setNow(null);
        setEnd("The game quit to the dashboard");
        props.onQuit?.();
      } else {
        fail(r.message);
        add(`Error: ${r.message}`);
      }
    };
    worker.onerror = (e) => fail(e.message || "The game worker stopped");
    // The runtime's module and the lifter are blobs on live.forbes.red
    // (siteBlobs.ts); the glue is a static asset beside where the runtime's
    // module is when it isn't one.
    const abs = (url: string) => new URL(url, location.href).href;
    const glue = abs(publicPath(RUNTIME_GLUE));
    // The game signs in to this page's Live server as the visitor (gameLive.ts).
    void Promise.all([siteFile(RUNTIME_MODULE), siteFile(LIFTER_MODULE), gameLiveOptions()]).then(([runtime, lifter, live]) => {
      if (gone) return;
      const q: GameRequest = {
        op: "start",
        disc: image,
        runtime: glue,
        runtimeWasm: runtime.sha256 ? abs(runtime.url) : undefined,
        lifter: abs(lifter.url),
        lifterSha256: lifter.sha256 ?? undefined,
        options: live,
        liftCache: liftCacheWanted(location.search),
        canvas: offscreen,
        render: "",
        ...pixels(),
      };
      worker?.postMessage(q, offscreen ? [offscreen] : []);
      if (props.tube?.()) worker?.postMessage({ op: "tube", on: true } satisfies GameRequest);
      props.onStage?.("fetch");
      add("Starting the game worker");
      frame = requestAnimationFrame(post);
      if (offscreen) {
        resize = new ResizeObserver(() => worker?.postMessage({ op: "size", ...pixels() } satisfies GameRequest));
        resize.observe(canvas);
      }
    });
  });
  onCleanup(() => {
    gone = true;
    removeEventListener("keydown", keyDown);
    removeEventListener("keyup", keyUp);
    removeEventListener("mousedown", mouseDown);
    removeEventListener("mouseup", mouseUp);
    removeEventListener("mousemove", mouseMove);
    cancelAnimationFrame(frame);
    if (locked()) document.exitPointerLock();
    resize?.disconnect();
    worker?.terminate();
  });

  return (
    <section class="lifted-game" aria-label="The lifted game">
      <canvas
        ref={canvas}
        class="lifted-game-canvas"
        aria-label="The game: click to play with the keyboard and mouse"
        tabIndex={0}
        onClick={capture}
        onContextMenu={(e) => e.preventDefault()}
      />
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
          <p class="lifted-game-err" role="alert">
            {failedHow()} {err()}
            <Show when={props.remembered}>{(name) => <><br />{name()} won't start by itself next time: the room's menu offers to try it again.</>}</Show>
          </p>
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

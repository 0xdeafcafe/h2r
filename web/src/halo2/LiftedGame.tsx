// The lifted game on screen (docs/apps/web-runtime/web-runtime.md, "In the page"):
// a full-screen canvas the game worker draws the game on. The worker's log
// goes to the console (`[halo2] ...`); a failure and the no-WebGPU notice go
// to the room (`onError`, `onNote`). Self-contained: it starts the worker when
// it mounts and ends it when it goes; its styles are its own
// (./liftedGame.css). Without WebGPU the canvas stays dark: the game still runs.
//
// Input (./pageInput.ts): pads, keys, mouse buttons and look go to the game
// only while it has focus. A click on the canvas focuses it and captures
// the mouse for look; Esc (the browser's) lets the mouse go, and the next
// Esc is the game's Start. The room's Back and Esc leave the game.

import { ownedPads } from "../lib/pads";
import { createEffect, on, onCleanup, onMount } from "solid-js";
import { followVisibility } from "./workerFrames";
import type { Opened } from "./disc";
import { addedDiscs, addedFolders } from "./extraDiscs";
import { LIFTER_MODULE, devicePixels, hasWebGpu, RUNTIME_GLUE, RUNTIME_MODULE, discImage, type roomLaunch, outcomeName, parseStep, ticksText, type GameReply, type GameRequest } from "./liftedRun";
import { accountsFromFile, gameLiveOptions } from "./gameLive";
import { identity } from "../state/identity";
import { padPorts } from "./padPorts";
import { Held, VIEW_KEYS, gameFocused, portNames, portReports, wheelNotches } from "./pageInput";
import { rtcPage, type PeerLike } from "./rtcPage";
import { publicPath, siteFile } from "./siteBlobs";
import { stageOf, type GameStage } from "./bootFlow";
import { TUBE_PIXELS } from "./viewSwap";
import "./liftedGame.css";

export type { GameStage };

/** How far the download and the build have got (liftedRun.ts `GameReply`). */
export type InstallReport = Extract<GameReply, { kind: "download" | "build" | "import" }>;

export function LiftedGame(props: {
  opened: Opened;
  launch: ReturnType<typeof roomLaunch>;
  /** Each stage as the game reaches it. */
  onStage?: (stage: GameStage) => void;
  /** The download's bytes and the build's states as they come. */
  onInstall?: (report: InstallReport) => void;
  /** What stopped the game: the worker's error, a disc it can't boot, or
   * the machine ending other than by a quit. */
  onError?: (message: string) => void;
  /** The game quit to the dashboard (signed out from its main menu): the machine has ended. */
  onQuit?: () => void;
  /** A notice that is not a failure: the game runs but something is missing (no WebGPU). */
  onNote?: (message: string) => void;
  /** The room's TV wants the game's picture (Home.tsx, the couch view, or
   * the tube made ready before it): each frame comes back through
   * `onPicture`, its middle at the tube's 640 x 480 (viewSwap.ts). */
  tube?: () => boolean;
  /** The game draws at the tube's 640 x 480 rather than the window's size. */
  small?: () => boolean;
  /** A frame of the game's picture for the tube, the receiver's to close. */
  onPicture?: (frame: ImageBitmap) => void;
  /** The first frame at the size last asked for (`small`) is drawn: the canvas is ready to show. */
  onSized?: () => void;
  /** The room's views take their key (pageInput.ts, `VIEW_KEYS`): the game
   * never sees it. */
  viewTaken?: boolean;
  /** The page's way to capture the mouse for the game while its canvas is not what was clicked. */
  bind?: (api: { capture(): void }) => void;
}) {
  let canvas!: HTMLCanvasElement;
  let pictured = false;
  let failed = false;
  let worker: Worker | null = null;
  let resize: ResizeObserver | null = null;
  let gone = false;
  // The worker's log is the console's.
  const add = (line: string) => console.info(`[halo2] ${line}`);
  const fail = (message: string) => {
    if (failed) return;
    failed = true;
    console.error(`[halo2] ${message}`);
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
  const wheel = (e: WheelEvent) => {
    if (locked()) held.wheel(wheelNotches(e));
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
    if (props.small?.()) return { ...TUBE_PIXELS };
    const r = canvas.getBoundingClientRect();
    return devicePixels(r.width, r.height, devicePixelRatio);
  };
  props.bind?.({ capture });
  // The copies for the room's tube, and the size, each as Home asks
  // (viewSwap.ts): the one view is made ready before the other is left.
  createEffect(on(() => !!props.tube?.(), (on) => {
    worker?.postMessage({ op: "tube", on } satisfies GameRequest);
  }, { defer: true }));
  createEffect(on(() => !!props.small?.(), () => {
    worker?.postMessage({ op: "size", ...pixels() } satisfies GameRequest);
  }, { defer: true }));

  onMount(() => {
    addEventListener("keydown", keyDown);
    addEventListener("keyup", keyUp);
    addEventListener("mousedown", mouseDown);
    addEventListener("mouseup", mouseUp);
    addEventListener("mousemove", mouseMove);
    addEventListener("wheel", wheel, { passive: true });
    const image = discImage(props.opened);
    if (typeof image === "string") {
      fail(image);
      return;
    }
    // The canvas goes to the worker only where WebGPU can draw on it.
    const offscreen = hasWebGpu(navigator) ? canvas.transferControlToOffscreen() : undefined;
    worker = new Worker(new URL("./gameWorker.ts", import.meta.url), { type: "module" });
    onCleanup(followVisibility(worker));
    // The game's WebRTC links: a worker has no RTCPeerConnection (./rtcPage.ts).
    const rtc = rtcPage({
      peer: (config) => new RTCPeerConnection(config) as unknown as PeerLike,
      post: (msg, transfer) => worker?.postMessage({ op: "rtc", msg } satisfies GameRequest, transfer),
      log: (text) => add(text),
    });
    onCleanup(() => rtc.closeAll());
    worker.onmessage = (ev: MessageEvent<GameReply>) => {
      const r = ev.data;
      if (r.kind === "rtc") rtc.handle(r.msg);
      else if (r.kind === "picture") {
        if (props.onPicture && props.tube?.()) props.onPicture(r.frame);
        else r.frame.close();
      } else if (r.kind === "log") {
        add(r.text);
        const stage = stageOf(r.text);
        if (stage) props.onStage?.(stage);
      }
      else if (r.kind === "download" || r.kind === "build" || r.kind === "import") props.onInstall?.(r);
      else if (r.kind === "canvas") {
        add(r.text);
        if (!r.drawing) {
          console.warn(`[halo2] ${r.text}`);
          props.onNote?.(r.text);
        }
      } else if (r.kind === "notice") {
        add(r.text);
        console.warn(`[halo2] ${r.text}`);
        props.onNote?.(r.text);
      } else if (r.kind === "sized") {
        // Only the size last asked for: a window resize since is waited for in turn.
        const want = pixels();
        if (r.width === want.width && r.height === want.height) props.onSized?.();
      } else if (r.kind === "picture-ready") {
        // The first step that presents a frame: the game has a picture.
        if (!pictured) { pictured = true; add("First picture"); props.onStage?.("picture"); }
      }
      else if (r.kind === "end") {
        add(`End: ${describe(r.code, r.report)}`);
        // Not a quit: the machine stopped under the game.
        const detail = parseStep(r.report)?.detail;
        fail(`The machine ${outcomeName(r.code)}${detail ? `: ${detail}` : ""}`);
      } else if (r.kind === "account") {
        // Made or recovered in the game's own sign-in: kept and signed in
        // as the site's sign-up does, newest last (./gameLive.ts).
        for (const a of accountsFromFile(r.file)) {
          add(`Live: keeping ${a.gamertag}, made in game, as this page's account`);
          void identity.add(a);
        }
      } else if (r.kind === "quit") {
        add("The game quit to the dashboard");
        props.onQuit?.();
      } else if (r.kind === "error") {
        add(`Error: ${r.message}`);
        fail(r.message);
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
        extras: addedDiscs(),
        folders: [...addedFolders()],
        runtime: glue,
        runtimeWasm: runtime.sha256 ? abs(runtime.url) : undefined,
        lifter: abs(lifter.url),
        lifterSha256: lifter.sha256 ?? undefined,
        options: live,
        ...props.launch,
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
    removeEventListener("wheel", wheel);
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
    </section>
  );
}

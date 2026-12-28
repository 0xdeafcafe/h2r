// Studio's Play on the page (docs/apps/studio-web/web-play.md): the browser's
// own game (../gameWorker.ts) in a worker beside Studio, on the disc Studio has
// open. Studio shows each frame it hands over in the World view, and speaks to
// it by the agent API; the keys, the mouse and the pads go to it while it has
// the focus, and Escape gives them back.

import { ownedPads } from "../../lib/pads";
import { gameSound, type GameSound } from "../gameSound";
import { LIFTER_MODULE, RUNTIME_GLUE, RUNTIME_MODULE, outcomeName, parseStep, type GameReply, type GameRequest } from "../liftedRun";
import { Held, portNames, portReports, wheelNotches } from "../pageInput";
import { padPorts } from "../padPorts";
import { publicPath, siteFile } from "../siteBlobs";
import { GameCalls, cannotPlay, playFailure, type PlaySetup } from "../studioPlay";
import { followVisibility } from "../workerFrames";
import type { HostEvent } from "./model";

type Push = (e: HostEvent) => void;

/** The modules' addresses, as every start names them. */
async function modules() {
  const abs = (url: string) => new URL(url, location.href).href;
  const [runtime, lifter] = await Promise.all([siteFile(RUNTIME_MODULE), siteFile(LIFTER_MODULE)]);
  return {
    runtime: abs(publicPath(RUNTIME_GLUE)),
    runtimeWasm: runtime.sha256 ? abs(runtime.url) : undefined,
    lifter: abs(lifter.url),
    lifterSha256: lifter.sha256 ?? undefined,
  };
}

const newWorker = () => new Worker(new URL("../gameWorker.ts", import.meta.url), { type: "module" });

/** The words of a step on the way to the game, and how much of it is done where that is known. */
function stepOf(r: GameReply): { words: string; share?: number } | null {
  if (r.kind === "download") return { words: "Downloading the game", ...(r.total ? { share: r.done / r.total } : {}) };
  if (r.kind !== "build") return null;
  if (r.state === "cached" || r.state === "done") return { words: "Starting the level" };
  return { words: `Making the game from your disc: ${r.state}` };
}

/** The game made ready once, ahead of the first Play: lifted from the disc's
 * own program and kept in this browser. The worker ends after it, and the
 * memory the lift took goes with it. */
export class Ready {
  private worker: Worker | null = null;
  private disc: File | null = null;
  private done: Promise<void> = Promise.resolve();

  constructor(private readonly push: Push) {}

  start(disc: File) {
    if (this.disc === disc) return;
    this.stop();
    this.disc = disc;
    const why = cannotPlay(navigator);
    if (why) {
      this.push({ kind: "playReady", state: "off", words: why });
      return;
    }
    const worker = (this.worker = newWorker());
    this.done = new Promise((resolve) => {
      const end = (state: "ready" | "failed", words: string) => {
        if (this.worker === worker) {
          this.worker = null;
          this.push({ kind: "playReady", state, words });
        }
        worker.terminate();
        resolve();
      };
      worker.onmessage = (ev: MessageEvent<GameReply>) => {
        const r = ev.data;
        const step = stepOf(r);
        if (r.kind === "prepared") end("ready", r.kept ? "Kept in this browser" : "Made for this visit. This browser keeps nothing, so each start makes it again");
        else if (r.kind === "error") end("failed", playFailure(r.message));
        else if (step && this.worker === worker) this.push({ kind: "playReady", state: "making", ...step });
      };
      worker.onerror = (e) => end("failed", playFailure(e.message || "The game's worker stopped"));
      // The disc opened a moment ago and the person is picking a level: the
      // lift is on a thread of its own and does not hold the page up.
      this.push({ kind: "playReady", state: "making", words: "Downloading the game" });
      void modules().then(
        (m) => worker.postMessage({ op: "start", disc, ...m, options: "", prepare: true, width: 1, height: 1 } satisfies GameRequest),
        (e) => end("failed", (e as Error).message),
      );
      this.stopped = resolve;
    });
  }

  private stopped: () => void = () => {};

  /** The lift under way, if any, is over. */
  wait(): Promise<void> {
    return this.done;
  }

  stop() {
    this.worker?.terminate();
    this.worker = null;
    this.disc = null;
    this.stopped();
  }
}

/** One game: from a press of Play to Stop. */
class Game {
  private readonly worker = newWorker();
  private readonly held = new Held();
  private readonly undo: (() => void)[] = [];
  private frame: ImageBitmap | null = null;
  private pictured = false;
  private focused = false;
  private over = false;
  private raf = 0;
  readonly calls = new GameCalls((text) => this.post({ op: "agent", text }));

  constructor(private readonly push: Push, private readonly view: HTMLElement, private sound: GameSound | null, private readonly forgeKept: () => void) {}

  private post(q: GameRequest, transfer: Transferable[] = []) {
    this.worker.postMessage(q, transfer);
  }

  async start(disc: File, setup: PlaySetup, map: Blob | undefined, [width, height]: [number, number]) {
    this.worker.onmessage = (ev: MessageEvent<GameReply>) => this.heard(ev.data);
    this.worker.onerror = (e) => this.fail(e.message || "The game's worker stopped");
    this.undo.push(followVisibility(this.worker));
    const m = await modules();
    if (this.over) return;
    const canvas = new OffscreenCanvas(width, height);
    this.post({ op: "start", disc, ...m, options: "", studio: { ...setup, ...(map ? { map } : {}) }, canvas, render: "", width, height }, [canvas]);
    if (this.sound) this.post({ op: "sound", port: this.sound.port }, [this.sound.port]);
    this.listen();
    const input = () => {
      this.raf = requestAnimationFrame(input);
      const pads = ownedPads();
      this.post({ op: "input", ...this.held.take(portReports(pads, this.focused, padPorts), portNames(pads, padPorts)) });
    };
    this.raf = requestAnimationFrame(input);
  }

  private heard(r: GameReply) {
    if (this.over) {
      if (r.kind === "picture") r.frame.close();
      return;
    }
    const step = stepOf(r);
    if (step) this.push({ kind: "playStep", ...step });
    else if (r.kind === "agent") this.calls.take(r.text);
    else if (r.kind === "picture") {
      // The newest alone is shown: one Studio had no time for goes.
      this.frame?.close();
      this.frame = r.frame;
      if (!this.pictured) {
        this.pictured = true;
        this.push({ kind: "playStarted" });
      }
    } else if (r.kind === "forge-kept") this.forgeKept();
    else if (r.kind === "log" || r.kind === "notice") console.info(`[play] ${r.text}`);
    else if (r.kind === "error") this.fail(r.message);
    else if (r.kind === "end") {
      const detail = parseStep(r.report)?.detail;
      this.fail(`The game ${outcomeName(r.code)}${detail ? `: ${detail}` : ""}`);
    } else if (r.kind === "quit") {
      this.push({ kind: "playEnded" });
      this.stop();
    }
  }

  private fail(message: string) {
    if (this.over) return;
    console.error(`[play] ${message}`);
    this.push({ kind: "playEnded", why: playFailure(message) });
    this.stop();
  }

  /** The newest frame, the taker's to close; null when none came since. */
  take(): ImageBitmap | null {
    const frame = this.frame;
    this.frame = null;
    return frame;
  }

  size(width: number, height: number) {
    this.post({ op: "size", width, height });
  }

  private locked = () => document.pointerLockElement === this.view;

  /** Take the mouse for looking round, where the browser allows it; the pads and the keys go to the game anyway. */
  private capture() {
    void Promise.resolve(this.view.requestPointerLock()).catch(() => {});
  }

  /** The keys and the mouse are the game's, until Escape. */
  focus(on: boolean) {
    if (on === this.focused) return;
    this.focused = on;
    if (on) {
      this.sound?.resume();
      this.capture();
    } else {
      this.held.release();
      if (this.locked()) document.exitPointerLock();
    }
    this.push({ kind: "playFocus", on });
  }

  /** While the game has the focus every key and button is taken before
   * Studio's own listeners on the canvas see it. */
  private listen() {
    const on = <K extends keyof WindowEventMap>(type: K, f: (e: WindowEventMap[K]) => void) => {
      const taken = (e: WindowEventMap[K]) => {
        if (!this.focused) return;
        e.stopImmediatePropagation();
        e.preventDefault();
        f(e);
      };
      window.addEventListener(type, taken, { capture: true, passive: false });
      this.undo.push(() => window.removeEventListener(type, taken, { capture: true }));
    };
    on("keydown", (e) => {
      if (e.code === "Escape") this.focus(false);
      // The play keys are Studio's with the game in front too.
      else if (e.code === "F5" || e.code === "F6") this.push({ kind: "playKey", key: e.code, shift: e.shiftKey });
      else if (!e.repeat) this.held.key(e.code, true);
    });
    on("keyup", (e) => this.held.key(e.code, false));
    on("mousedown", (e) => {
      // A browser that would not give the mouse up at first gives it to a press.
      if (this.locked()) this.held.button(e.button, true);
      else this.capture();
    });
    on("mouseup", (e) => this.held.button(e.button, false));
    on("mousemove", (e) => {
      if (this.locked()) this.held.motion(e.movementX, e.movementY);
    });
    // winit listens to these.
    for (const type of ["pointerdown", "pointerup", "pointermove", "contextmenu"] as const) on(type, () => {});
    on("wheel", (e) => this.held.wheel(wheelNotches(e)));
    const lock = () => {
      // The browser's own Escape lets the mouse go and sends no key.
      if (this.focused && !this.locked()) this.focus(false);
    };
    document.addEventListener("pointerlockchange", lock);
    const blur = () => this.focus(false);
    window.addEventListener("blur", blur);
    this.undo.push(() => {
      document.removeEventListener("pointerlockchange", lock);
      window.removeEventListener("blur", blur);
    });
  }

  /** The game ends: its worker goes, and all of its memory with it. */
  stop() {
    if (this.over) return;
    this.focus(false);
    this.over = true;
    cancelAnimationFrame(this.raf);
    for (const undo of this.undo) undo();
    this.calls.end("the game stopped");
    this.worker.terminate();
    this.frame?.close();
    this.frame = null;
    this.sound?.close();
    this.sound = null;
  }
}

/** Studio's Play: at most one game at a time. */
export class StudioPlay {
  readonly ready: Ready;
  private game: Game | null = null;
  private turn = 0;

  /** `forgeKept` hears that a game saved a map or a prefab in Forge. */
  constructor(private readonly push: Push, private readonly view: HTMLElement, private readonly forgeKept: () => void) {
    this.ready = new Ready(push);
  }

  /** Play `setup` on `disc`; `map` makes the level's file when it is not the
   * disc's own. Asked from a press, so the sound may start. */
  async start(disc: File, setup: PlaySetup, map: (() => Promise<Blob>) | null, size: [number, number]) {
    this.stop();
    const turn = ++this.turn;
    const ends = (why: string) => {
      if (turn === this.turn) this.push({ kind: "playEnded", why });
    };
    const off = cannotPlay(navigator);
    if (off) return ends(off);
    const sound = gameSound().catch((e: unknown) => {
      console.warn("[play] no sound:", e);
      return null;
    });
    try {
      this.push({ kind: "playStep", words: map ? "Putting your changes in the level" : "Starting the game" });
      const file = await map?.();
      await this.ready.wait();
      const player = await sound;
      if (turn !== this.turn) {
        player?.close();
        return;
      }
      if (!player) this.push({ kind: "playNote", text: "This browser would not start the game's sound: it plays silently" });
      this.game = new Game(this.push, this.view, player, this.forgeKept);
      await this.game.start(disc, setup, file, size);
    } catch (e) {
      this.game?.stop();
      this.game = null;
      ends(playFailure((e as Error).message ?? String(e)));
    }
  }

  stop() {
    this.turn++;
    this.game?.stop();
    this.game = null;
  }

  take = (): ImageBitmap | null => this.game?.take() ?? null;

  size(width: number, height: number) {
    this.game?.size(width, height);
  }

  focus(on: boolean) {
    this.game?.focus(on);
  }

  /** A call to the game by its agent API; the answer comes back under `id`. */
  call(id: number, method: string, params: unknown) {
    const answer = (why: string | undefined, result?: unknown) => this.push({ kind: "playAnswer", id, method, ...(why === undefined ? { result: JSON.stringify(result ?? null) } : { why }) });
    if (!this.game) {
      answer("No game is running");
      return;
    }
    this.game.calls.call(method, params, (a) => (a.ok ? answer(undefined, a.result) : answer(a.why)));
  }
}

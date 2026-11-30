/// <reference lib="webworker" />
// The scene worker (docs/apps/play-web/web-scene.md, "Interfaces"): runs the
// play-web module (crates/apps/play-web) on the OffscreenCanvas the page
// hands it. It holds the disc's Files and answers the module's reads
// (`h2scene.readAt`, `h2scene.size`) with FileReaderSync, as worker.ts does
// for h2-web, then draws a frame on every animation frame.

import type { SceneReply, SceneRequest } from "./sceneFiles";

interface Viewer {
  frame(timeMs: number, width: number, height: number): void;
  stats(): string;
}

/** The wasm-bindgen glue scripts/play-web.sh writes (`--target web`). */
interface Glue {
  default(init?: { module_or_path: string }): Promise<unknown>;
  start(canvas: OffscreenCanvas, spec: string): Promise<Viewer>;
}

const files: File[] = [];
const reader = new FileReaderSync();

(self as unknown as { h2scene: unknown }).h2scene = {
  readAt(handle: number, offset: number, len: number): Uint8Array {
    const f = files[handle - 1];
    if (!f || offset >= f.size) return new Uint8Array(0);
    return new Uint8Array(reader.readAsArrayBuffer(f.slice(offset, Math.min(offset + len, f.size))));
  },
  size(handle: number): number {
    return files[handle - 1]?.size ?? 0;
  },
};

const post = (r: SceneReply) => self.postMessage(r);
const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

// A dedicated worker has requestAnimationFrame where it has OffscreenCanvas;
// a timer stands in elsewhere.
const nextFrame = (draw: (t: number) => void) => {
  if (typeof self.requestAnimationFrame === "function") self.requestAnimationFrame(draw);
  else setTimeout(() => draw(performance.now()), 1000 / 60);
};

let size = { width: 1, height: 1 };
let started = false;

self.onmessage = async (ev: MessageEvent<SceneRequest>) => {
  const q = ev.data;
  if (q.op === "size") {
    size = { width: q.width, height: q.height };
    return;
  }
  if (started) return;
  started = true;
  files.splice(0, files.length, ...q.files);
  size = { width: q.width, height: q.height };
  q.canvas.width = q.width;
  q.canvas.height = q.height;
  let glue: Glue;
  try {
    glue = (await import(/* @vite-ignore */ q.module)) as Glue;
    // Beside the glue (import.meta.url) unless the page named it elsewhere.
    await glue.default(q.wasm ? { module_or_path: q.wasm } : undefined);
  } catch (e) {
    post({ kind: "error", message: `The scene module isn't in this build of the site (${message(e)})` });
    return;
  }
  try {
    const viewer = await glue.start(q.canvas, q.spec);
    post({ kind: "ready", stats: viewer.stats() });
    const draw = (t: number) => {
      try {
        viewer.frame(t, size.width, size.height);
      } catch (e) {
        post({ kind: "error", message: message(e) });
        return;
      }
      nextFrame(draw);
    };
    nextFrame(draw);
  } catch (e) {
    post({ kind: "error", message: message(e) });
  }
};

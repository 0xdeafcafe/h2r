// The videos of short films (docs/apps/studio-web/web-editor.md, "A film's
// video"). Studio draws every picture and mixes the sound; filmWorker.ts makes
// the file of them. A finished one is held by this tab until it closes, and
// goes nowhere but into the visitor's downloads.

import type { FilmAsk } from "./filmCodec";

export type FilmHeard = { state: "ready" } | { state: "took"; n: number } | { state: "done"; name: string; bytes: number } | { state: "failed"; why: string };

let running: Worker | null = null;
const made = new Map<string, Blob>();

/** Begins a video. `sound` is left and right by turns, as 32-bit floats. */
export function startFilm(ask: FilmAsk, sound: Uint8Array | undefined, heard: (what: FilmHeard) => void) {
  stopFilm();
  const worker = new Worker(new URL("./filmWorker.ts", import.meta.url), { type: "module" });
  running = worker;
  const ended = (what: FilmHeard) => {
    worker.terminate();
    if (running !== worker) return;
    running = null;
    heard(what);
  };
  worker.onmessage = ({ data }) => {
    if (running !== worker) return;
    if (data.kind === "ready") heard({ state: "ready" });
    else if (data.kind === "took") heard({ state: "took", n: data.n });
    else if (data.kind === "failed") ended({ state: "failed", why: data.why });
    else if (data.kind === "done") {
      made.set(ask.name, data.file);
      ended({ state: "done", name: ask.name, bytes: data.file.size });
    }
  };
  worker.onerror = (e) => ended({ state: "failed", why: e.message || "The browser's encoder stopped" });
  const pcm = ask.sound && sound ? new Float32Array(sound.slice().buffer) : null;
  worker.postMessage({ kind: "start", ask, sound: pcm }, pcm ? [pcm.buffer] : []);
}

export function filmFrame(n: number, pixels: Uint8Array) {
  if (!running) return;
  const own = pixels.slice();
  running.postMessage({ kind: "frame", n, pixels: own }, [own.buffer]);
}

export const endFilm = () => running?.postMessage({ kind: "end" });

/** Ends the one that is made. Nothing of it is kept. */
export function stopFilm() {
  running?.terminate();
  running = null;
}

/** A finished video of this tab. */
export function filmFile(name: string): Blob {
  const file = made.get(name);
  if (!file) throw new Error(`${name} is not in this tab any more: make it again.`);
  return file;
}

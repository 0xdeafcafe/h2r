// The game's own pictures for Studio's cards, and those of the things of its
// palettes (docs/apps/studio-web/web-editor.md, "The game's pictures"). Each is
// drawn once from the visitor's disc, a map at a time, in a worker that ends
// when there is nothing more to draw, and is kept in this browser
// (fromDisc.ts). They are the visitor's game's: never sent anywhere.

import type { DiscFile, PicturesDrawn } from "../protocol";
import { SideWorker } from "../side";
import { keep, kept } from "./fromDisc";
import type { HostEvent } from "./model";

/** One picture Studio asks for (crates/tools/tag-pictures/src/ask.rs, `Ask`).
 * `what` is the worker's to read. */
export interface PictureAsk {
  id: string;
  maps: string[];
  what: unknown;
}

/** A map of the open disc by its name without `.map`: its files with it
 * first, and what a picture of it is kept under. */
export interface PictureDisc {
  files(map: string): DiscFile[];
  key(map: string): Promise<string>;
}

/** As many of one map are drawn before the next lot is handed over. */
const TOGETHER = 6;

const says = (e: unknown) => (e as Error | null)?.message ?? String(e);

let running: { stop: AbortController; asks: PictureAsk[] } | null = null;

/** Ends the drawing. It says nothing more, and what was kept stays. */
export function stopPictures() {
  running?.stop.abort();
  running = null;
}

/** Draws `asks` of `disc` after those that wait, and pushes each to Studio. */
export async function pictures(asks: PictureAsk[], disc: PictureDisc, push: (e: HostEvent) => void): Promise<void> {
  if (running) {
    running.asks.push(...asks);
    return;
  }
  const run = { stop: new AbortController(), asks: [...asks] };
  running = run;
  const here = () => !run.stop.signal.aborted;
  let side: SideWorker | null = null;
  run.stop.signal.addEventListener("abort", () => side?.stop());
  const keys = new Map<string, Promise<string>>();
  const none = (ask: PictureAsk, why: string) => push({ kind: "picture", id: ask.id, why });
  let on: string | null = null;
  try {
    while (here() && run.asks.length) {
      // Those that are kept need no worker. The key is of the first map that
      // has it, whichever it is drawn from.
      const lot = run.asks.splice(0);
      const left: { ask: PictureAsk; key: string }[] = [];
      for (const ask of lot) {
        const first = ask.maps[0];
        if (!first) {
          none(ask, "no map has it");
          continue;
        }
        try {
          if (!keys.has(first)) keys.set(first, disc.key(first));
          const key = await keys.get(first)!;
          const bytes = await kept("pictures", ask.id, key).catch(() => null);
          if (!here()) return;
          const had = bytes && unpacked(bytes);
          if (had) push({ kind: "picture", id: ask.id, ...had });
          else left.push({ ask, key });
        } catch (e) {
          if (here()) none(ask, says(e));
        }
      }
      while (here() && left.length) {
        // The map that is read stays the one while anything is of it.
        const map: string = on !== null && left.some(({ ask }) => ask.maps.includes(on!)) ? on : left[0]!.ask.maps[0]!;
        on = map;
        const now: typeof left = [];
        for (let i = 0; i < left.length && now.length < TOGETHER; ) {
          if (left[i]!.ask.maps.includes(map)) now.push(...left.splice(i, 1));
          else i++;
        }
        try {
          side ??= new SideWorker();
          const got = await side.ask<PicturesDrawn>({ op: "pictures.draw", files: disc.files(map), asks: { level: map, asks: now.map(({ ask }) => ask) } });
          let at = 0;
          for (const [i, { ask, key }] of now.entries()) {
            const one = got.drawn[i]!;
            if (one.why) {
              none(ask, one.why);
              continue;
            }
            const length = one.width * one.height * 4;
            const pixels = new Uint8Array(got.pixels, at, length).slice();
            at += length;
            const { width, height } = one;
            // Drawn again on another visit when the browser has no room.
            await keep("pictures", ask.id, key, packed(width, height, pixels)).catch(() => undefined);
            if (!here()) return;
            push({ kind: "picture", id: ask.id, width, height, pixels });
          }
        } catch (e) {
          if (!here()) return;
          for (const { ask } of now) none(ask, says(e));
          // Out of memory ends the worker: the next lot has a new one.
          side?.stop();
          side = null;
        }
      }
    }
  } finally {
    side?.stop();
    if (running === run) running = null;
  }
}

/** A picture in one run of bytes: its sides, and its pixels as RGBA. */
export function packed(width: number, height: number, pixels: Uint8Array): Uint8Array {
  const all = new Uint8Array(8 + pixels.length);
  const sides = new DataView(all.buffer);
  sides.setUint32(0, width, true);
  sides.setUint32(4, height, true);
  all.set(pixels, 8);
  return all;
}

/** What {@link packed} made, or null when it is not whole. */
export function unpacked(all: Uint8Array): { width: number; height: number; pixels: Uint8Array } | null {
  if (all.length < 8) return null;
  const sides = new DataView(all.buffer, all.byteOffset, all.byteLength);
  const [width, height] = [sides.getUint32(0, true), sides.getUint32(4, true)];
  return width && height && all.length === 8 + width * height * 4 ? { width, height, pixels: all.slice(8) } : null;
}

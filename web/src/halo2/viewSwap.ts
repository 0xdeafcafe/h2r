// Switching where the game's picture is (Home.tsx, the view control): its
// own canvas filling the window, or the room's tube (room.ts, `feed`) seen
// from the TV or the couch. The next view's first frame is made before the
// swap, and what is hidden does no GPU work until it is about to show
// (docs/apps/h2-web/web-room-tv.md, "Switching views").

/** The game's size on the room's tube, in device pixels: the tube's own picture (dashboard.ts, SCREEN_W and SCREEN_H). */
export const TUBE_PIXELS = { width: 640, height: 480 } as const;

/** Where the game's picture is (Home.tsx, `shown`). */
export type Shown = "off" | "glass" | "full" | "tv" | "couch" | "glide";

/** The view being made ready before the swap: the tube, before the game
 * leaves the window; the window, once the glide into the glass covers it. */
export type Warming = "tube" | "full" | null;

/** Seconds a swap waits at most for the next view's first frame: a game
 * that sends none (no WebGPU, paused, stopped) swaps anyway. */
export const WARM_CAP = 0.5;

/** The game sends its picture to the tube: on it, gliding from it into
 * the glass, or the tube being made ready before the game leaves the window. */
export function feeding(shown: Shown, warming: Warming): boolean {
  return shown === "tv" || shown === "couch" || shown === "glide" || warming === "tube";
}

/** The game draws at the tube's size: while its picture is the tube's,
 * until the glide into the glass makes the window's ready. */
export function drawsSmall(shown: Shown, warming: Warming): boolean {
  return shown === "tv" || shown === "couch" || (shown === "glide" && warming !== "full");
}

/** The room is out of sight: the game fills the window, or the disc report covers it. */
export function roomCovered(shown: Shown, report: boolean): boolean {
  return report || shown === "full";
}

/** The part of a `width` x `height` canvas the tube shows: its middle at
 * the tube's shape, so a frame drawn at the window's size, before or after
 * the game's size changes, lands on the tube unsquashed. */
export function tubeCrop(width: number, height: number): { sx: number; sy: number; sw: number; sh: number } {
  const shape = TUBE_PIXELS.width / TUBE_PIXELS.height;
  if (width / height > shape) {
    const sw = Math.max(1, Math.round(height * shape));
    return { sx: Math.floor((width - sw) / 2), sy: 0, sw, sh: height };
  }
  const sh = Math.max(1, Math.round(width / shape));
  return { sx: 0, sy: Math.floor((height - sh) / 2), sw: width, sh };
}

/** Run `then` once, when `ready` is called (the next view's first frame is
 * in) or after `cap` seconds anyway, as long as `still` holds (the switch
 * is still the one in force). */
export function whenReady(o: { cap: number; later: (seconds: number, f: () => void) => void; still: () => boolean; then: () => void }): { ready(): void } {
  let done = false;
  const finish = () => {
    if (done || !o.still()) return;
    done = true;
    o.then();
  };
  o.later(o.cap, finish);
  return { ready: finish };
}

/** The room's frame loop under a cover: stopped outright while covered (no
 * updates, no draws, no submits), and one fresh frame drawn the moment it
 * is uncovered, before the page shows it. */
export class Cover {
  covered = false;
  constructor(private readonly loop: { stop(): void; drawNow(): void }) {}

  set(on: boolean) {
    if (on === this.covered) return;
    this.covered = on;
    if (on) this.loop.stop();
    else this.loop.drawNow();
  }
}

// The way into the room (src/halo2/, docs/apps/h2-web/web-room.md, "Into
// the room from the dashboard") from the rest of the app: through the TV.
// The dashboard is what the room's TV shows, so a link from it to the room
// is a view transition: the dashboard holds until the room has loaded with
// its camera inside the TV's glass (its first frame is drawn as it ends), the one crossfades into
// the other, and the camera pulls out to the room. Back or Forward into the
// room starts inside the TV too, without the crossfade. Back out of the
// dashboard (B on its main menu, its escape item, the browser's Back) lands
// on the TV as it was gone into, the camera on the set (`takeAtTv`). Out of
// the room the other way (`outOfTheRoom`), the room's last frame is the
// dashboard's own picture and the transition holds it until the
// dashboard's first frame. In the main bundle, small: the room's own code
// loads with its route.

import { useLocation, useNavigate } from "@solidjs/router";
import { createEffect, onCleanup, onMount } from "solid-js";
import { roomOf } from "./routes";

/** Seconds the dashboard waits for the room to load before the
 * transition shows what is there (the browser gives a held update about 4 s). */
const HOLD = 3;

let throughTv = false;
let atTv = false;
let shown: (() => void) | null = null;
/** The address before the one the browser is moving to (the router's, kept after each move). */
let last = location.pathname;

// Back or Forward from the rest of the app into the room: inside the TV
// too. Added as this module loads, before the router's own listener (the
// window's listeners run in the order they were added, capture or not), so
// the flag is set before the router renders the room.
addEventListener("popstate", () => {
  if (intoRoom(last, location.pathname)) throughTv = atTv = true;
  last = location.pathname;
});

let playing = false;
/** Go into the room through the TV and straight on into the remembered game
 * (the dashboard's Games screen, its disc tile with a disc remembered). */
export function intoTheGame(navigate: (to: string) => void, path: string): void {
  playing = true;
  throughTheTv(navigate, path);
}
/** Whether the room opening now should go on into the remembered game (taken once). */
export function takePlay(): boolean {
  const was = playing;
  playing = false;
  return was;
}

/** Whether the room opening now came in from the rest of the app, so starts
 * inside the TV (taken once, by the room as it starts). */
export function takeThroughTv(): boolean {
  const was = throughTv;
  throughTv = false;
  return was;
}

/** Whether the room opening now came back out of the dashboard, so the
 * camera pulls out of the glass only as far as the TV, which is driven
 * (taken once, by the room as it starts). */
export function takeAtTv(): boolean {
  const was = atTv;
  atTv = false;
  return was;
}

/** The room is loaded and its first frame is next: a transition into it may
 * show it (the browser draws nothing while the transition holds). */
export function roomShown(): void {
  shown?.();
  shown = null;
}

/** Whether going from `from` to `to` is coming into the room from outside it. */
export const intoRoom = (from: string, to: string): boolean => !roomOf(from) && roomOf(to)?.at === "room";

type Transitioning = Document & { startViewTransition?: (update: () => Promise<void>) => unknown };

/** Go into the room at `path` through the TV: a view transition that holds
 * the dashboard until the room's first frame (or HOLD seconds). `back`:
 * the dashboard is left the way it was come into, so the camera stops on
 * the TV (`takeAtTv`) rather than going on to the couch. */
export function throughTheTv(navigate: (to: string) => void, path: string, back = false): void {
  throughTv = true;
  atTv = back;
  const go = () => navigate(path);
  const doc = document as Transitioning;
  if (!doc.startViewTransition || matchMedia("(prefers-reduced-motion: reduce)").matches) { go(); return; }
  doc.startViewTransition(() => new Promise<void>((done) => {
    shown = done;
    setTimeout(() => { if (shown === done) roomShown(); }, HOLD * 1000);
    go();
  }));
}

let fromRoom = false;
/** The menu item the dashboard opens once it shows (`outOfTheRoom`'s `open`). */
let opening: string | null = null;
let drawn: (() => void) | null = null;

/** Whether the dashboard opening now came out of the room's TV (taken once,
 * by the dashboard as it starts): no attract, and the picture as the TV left it. */
export function takeFromRoom(): boolean {
  const was = fromRoom;
  fromRoom = false;
  return was;
}

/** The main menu item picked on the room's TV, which the dashboard opens
 * from its main menu once it has taken over (taken once). */
export function takeOpening(): string | null {
  const was = opening;
  opening = null;
  return was;
}

/** The dashboard's replica has drawn its first frame: a transition out of
 * the room may show it. */
export function dashShown(): void {
  drawn?.();
  drawn = null;
}

/** Out of the room through the TV's glass to the dashboard at `path`. The
 * room's last frame is the dashboard's own picture (room.ts, the flat
 * pass), so a view transition holds it until the dashboard's first frame
 * (or HOLD seconds) and crossfades the one into the other: the same picture.
 * `open`: a main menu item the dashboard then opens as its own A would
 * (`takeOpening`), so the flight on to it is the dashboard's. */
export function outOfTheRoom(navigate: (to: string) => void, path: string, open: string | null = null): void {
  fromRoom = true;
  opening = open;
  const go = () => navigate(path);
  const doc = document as Transitioning;
  if (!doc.startViewTransition || matchMedia("(prefers-reduced-motion: reduce)").matches) { go(); return; }
  doc.startViewTransition(() => new Promise<void>((done) => {
    drawn = done;
    setTimeout(() => { if (drawn === done) dashShown(); }, HOLD * 1000);
    go();
  }));
}

/** In the router's root: takes the app's links into the room through the TV. */
export function RoomDoor() {
  const navigate = useNavigate();
  const at = useLocation();
  createEffect(() => { last = at.pathname; });
  onMount(() => {
    const click = (e: MouseEvent) => {
      if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
      const a = e.target instanceof Element ? e.target.closest("a[href]") : null;
      if (!(a instanceof HTMLAnchorElement) || (a.target && a.target !== "_self") || a.hasAttribute("download")) return;
      const to = new URL(a.href, location.href);
      if (to.origin !== location.origin || !intoRoom(location.pathname, to.pathname)) return;
      e.preventDefault();
      e.stopPropagation();
      throughTheTv(navigate, `${to.pathname}${to.search}${to.hash}`);
    };
    // Capture, so the router's own link handling never sees these clicks.
    document.addEventListener("click", click, true);
    onCleanup(() => {
      document.removeEventListener("click", click, true);
    });
  });
  return null;
}

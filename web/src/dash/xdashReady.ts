// The site's replica made ahead (docs/live/web/xdash.md, "Into and out of
// the TV"). Its WebGL context and its shaders take most of a second to
// make, which would freeze the picture at the moment the room's TV hands
// over to the site. The room makes one while its TV is driven, in idle
// time, and the site's menu (XdashMenu.tsx) takes it in place of making its own.

import * as THREE from "three";
import { createXdash, type Xdash } from "../xdash/scene";

/** A made replica, and the picture already in its orb's glass, if any. */
export type MadeXdash = Xdash & { readonly art?: { url: string; texture: THREE.Texture } };

/** Seconds a made replica waits to be taken once the room has let it go. */
const KEEP = 5;

let ready: MadeXdash | null = null;
/** The words `ready` was made with. */
let readyWords = "";
let making = false;
let dropTimer: ReturnType<typeof setTimeout> | undefined;

/** Make the replica for the site's menu, once, when the browser is next idle,
 * with `art` (the remembered disc's cover, as the TV shows it) in its orb. */
export function prepareXdash(words: readonly string[], art?: Promise<string> | null): void {
  if (ready || making) return;
  making = true;
  const idle = (f: () => void) => ("requestIdleCallback" in globalThis ? requestIdleCallback(f, { timeout: 1500 }) : setTimeout(f, 200));
  idle(() => {
    making = false;
    if (ready) return;
    const canvas = document.createElement("canvas");
    try {
      const dash = createXdash(canvas, words);
      dash.resize(innerWidth, innerHeight);
      const made: MadeXdash = dash;
      ready = made;
      readyWords = words.join("\n");
      void art?.then((url) => new THREE.TextureLoader().load(url, (texture) => {
        if (ready !== made) { texture.dispose(); return; }
        dash.orbArt(texture);
        (made as { art?: MadeXdash["art"] }).art = { url, texture };
      })).catch(() => {});
      void dash.warm().catch(() => {});
    } catch {
      // No WebGL 2 here: the menu makes its own, or shows without it.
    }
  });
}

if (import.meta.env.DEV) (globalThis as { xdashReady?: () => boolean }).xdashReady = () => !!ready;

/** The made replica, taken once, with the main menu's `words`: its canvas goes into the page. */
export function takeXdash(words: readonly string[]): MadeXdash | null {
  clearTimeout(dropTimer);
  const dash = ready;
  ready = null;
  // Remade only if the words have changed since (signing in, say).
  if (dash && words.join("\n") !== readyWords) dash.setItems(words);
  return dash;
}

/** The room is going: a replica not taken soon after is let go. */
export function releaseXdash(): void {
  clearTimeout(dropTimer);
  dropTimer = setTimeout(() => { ready?.art?.texture.dispose(); ready?.dispose(); ready = null; }, KEEP * 1000);
}

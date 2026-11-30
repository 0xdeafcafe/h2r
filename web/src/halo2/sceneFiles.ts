// The main menu's scene from the page's side (docs/apps/play-web/web-scene.md,
// "In the page"): which of the opened disc's files the scene worker needs,
// the spec the module's `start` reads, and the messages between the page
// (MenuScene.tsx) and the worker (menuSceneWorker.ts). Pure, so
// test/sceneFiles.test.ts covers it without a browser.

import { bootSources } from "./boot";
import type { Opened } from "./disc";
import type { Held } from "./protocol";
import type { VisibleRequest } from "./workerFrames";

/** A map as the module's `start` reads it (h2_web::boot::Place): a file of the worker's, and the path in it for a disc image. */
export interface ScenePlace {
  handle: number;
  inside: string | null;
}

/** `start`'s spec (crates/apps/play-web/src/web.rs, `Spec`). */
export interface SceneSpec {
  mainmenu: ScenePlace;
  shared: ScenePlace | null;
  single_player_shared: ScenePlace | null;
}

/** The page to the worker. Handles are 1 and up, positions in `files`.
 * `wasm` is the glue's module when it isn't beside the glue (a blob, siteBlobs.ts). */
export type SceneRequest =
  | { op: "start"; canvas: OffscreenCanvas; files: File[]; spec: string; module: string; wasm?: string; width: number; height: number }
  | { op: "size"; width: number; height: number }
  | VisibleRequest;

/** The worker to the page: the scene is drawing, or it stopped. */
export type SceneReply = { kind: "ready"; stats: string } | { kind: "error"; message: string };

/** What the load read (play-web `scene::Stats`). */
export interface SceneStats {
  scenario: string;
  bsps: number;
  sections: number;
  failed_sections: number;
  instances: number;
  vertices: number;
  triangles: number;
  draws: number;
  base_maps: number;
  lightmap_pages: number;
  texture_bytes: number;
  problems: string[];
  more_problems: number;
}

/**
 * The scene worker's files and the spec naming them: the boot load's main
 * menu and shared maps (bootSources), each distinct file of the disc
 * worker's once, renumbered from 1. A shared map whose file is not held is
 * left out; the main menu's is needed.
 */
export function sceneSources(o: Pick<Opened, "report" | "where" | "fontFiles" | "file">): { files: File[]; spec: SceneSpec } {
  const s = bootSources(o);
  const files: File[] = [];
  const numbers = new Map<number, number>();
  const place = (h: Held | undefined): ScenePlace | null => {
    if (!h) return null;
    let n = numbers.get(h.handle);
    if (n === undefined) {
      const f = o.file(h.handle);
      if (!f) return null;
      files.push(f);
      n = files.length;
      numbers.set(h.handle, n);
    }
    return { handle: n, inside: h.inside ?? null };
  };
  const mainmenu = place(s.mainmenu);
  if (!mainmenu) throw new Error("The main menu map's file is no longer open; open the disc again");
  return { files, spec: { mainmenu, shared: place(s.shared), single_player_shared: place(s.single_player_shared) } };
}

/** Whether this page can ask for WebGPU at all. */
export function hasWebGpu(nav: Navigator | { gpu?: unknown }): boolean {
  return !!(nav as { gpu?: unknown }).gpu;
}

const n = (v: number) => v.toLocaleString("en-GB");

/** One line of what is on screen. */
export function statsLine(s: SceneStats): string {
  const problems = s.problems.length + s.more_problems;
  return [
    s.scenario || "the main menu",
    `${n(s.triangles)} triangles`,
    `${n(s.base_maps)} base maps`,
    `${n(s.lightmap_pages)} lightmap pages`,
    ...(problems > 0 ? [`${n(problems)} things didn't load`] : []),
  ].join(" · ");
}

/** The device pixels of a CSS box, the ratio capped at 2 to keep the frame cheap. */
export function devicePixels(width: number, height: number, ratio: number): { width: number; height: number } {
  const r = Math.min(Math.max(ratio || 1, 1), 2);
  return { width: Math.max(1, Math.round(width * r)), height: Math.max(1, Math.round(height * r)) };
}

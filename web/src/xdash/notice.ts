// The server's line and the message of the day on the main menu
// (docs/live/web/xdash/main-menu.md, "The server's line"). Retail's main
// menu has neither; they are drawn as Live Today draws its date and its
// message of the day (x_LiveToday.xap's Text_DATE and message_Text_01), in
// the scene, so they scale with the menu at every window shape.

import * as THREE from "three";
import { measureData } from "./kit";
import { LIVE_LEVEL, MESSAGE_LINES } from "./live";
import type { Box, Viewpoint } from "./scene";
import { BODY_CAP, type BodyLine, layoutBody } from "./text";

/** The two lines' Text nodes on Live Today, in its world [data]
 * (x_LiveToday.xap; livetoday.xip outline 646-650 and 717-721).
 * - `server`: Text_DATE, the line over the message: outer scale 2.579 ×
 *   inner 0.1 world units per node unit, its baseline at y 5.501.
 * - `motd`: message_Text_01: outer scale 2.114 × inner 0.13, wrapping at
 *   width 10.5, its first baseline at y 4.791 + 0.025 × 2.114 (the inner
 *   translation's z, turned into y by the inner rotation) = 4.844; its
 *   origin at (103.6, 4.791, −226.7).
 * Both are the Body face in NavType (materials_retail.inl; text.ts TYPE_COLOURS). */
export const NOTICE_NODES = {
  server: { scale: 2.579 * 0.1, baseline: 5.501 },
  motd: { scale: 2.114 * 0.13, baseline: 4.791 + 0.025 * 2.114, width: 10.5, at: [103.6, 4.791, -226.7] as const },
  material: "NavType",
} as const;

/** Where the block sits on the main menu (the owner's pick, sheet-1 option
 * B): left-aligned at the orb's left edge, its middle at the A pod's middle,
 * ending `gap` (of the picture's width) before the A pod [by-eye]. A block
 * too tall for that (a long message) moves down until its top is at the
 * lowest bar's bottom (`noticeDrop`), so it never reaches the pods. */
export const NOTICE_PLACE = { gap: 0.03 } as const;

/** How far down a centred block moves so its top (`top`, up from its
 * middle) stays under `limit` (the lowest bar's bottom, up from the same
 * middle): 0 when it fits, else a negative y. */
export function noticeDrop(top: number, limit: number): number {
  return Math.min(0, limit - top);
}

const forward = new THREE.Vector3();
/** How far ahead of a viewpoint a point is, along its line of sight. */
export function depthOf(vp: Viewpoint, p: readonly [number, number, number]): number {
  const [x, y, z, angle] = vp.orientation;
  const q = new THREE.Quaternion().setFromAxisAngle(new THREE.Vector3(x, y, z).normalize(), angle);
  forward.set(0, 0, -1).applyQuaternion(q);
  return (p[0] - vp.position[0]) * forward.x + (p[1] - vp.position[1]) * forward.y + (p[2] - vp.position[2]) * forward.z;
}

/** The factor that draws a size seen from `from` at depth `fromDepth` as
 * the same share of the picture seen from `to` at depth `toDepth`: the
 * projection divides by depth × tan(fov / 2); the lens (aspect and `tall`)
 * is every level's alike, so it cancels [derived]. */
export function matchScale(from: Viewpoint, fromDepth: number, to: Viewpoint, toDepth: number): number {
  return (toDepth * Math.tan(to.fov / 2)) / (fromDepth * Math.tan(from.fov / 2));
}

/** One line of the block: its words, its baseline's y (world units, the
 * block's middle at 0) and its scale (world units per node unit). */
export interface NoticeLine { text: string; y: number; scale: number }

/** The block's lines for a world `k` (matchScale from Live Today) and a
 * `room` (world units from the left edge to the A pod's gap). The server's
 * line wraps at the room, never cut; the message wraps at message_Text_01's
 * 10.5 or the room, whichever is less, and keeps the message area's 8
 * lines (live.ts MESSAGE_LINES), cut with "…" past them. The lines keep Live
 * Today's baselines, scaled; the block's middle, from the first line's cap
 * top to the last baseline, is at y 0. */
export function noticeLines(server: string, motd: string, k: number, room: number, measure: (s: string) => number = measureData): NoticeLine[] {
  const s = NOTICE_NODES.server, m = NOTICE_NODES.motd;
  const out: NoticeLine[] = [];
  const add = (lines: BodyLine[], scale: number, top: number) => {
    for (const l of lines) if (l.text) out.push({ text: l.text, y: top + l.y * scale, scale });
  };
  const serverScale = s.scale * k;
  const motdScale = m.scale * k;
  if (server) add(layoutBody(server, room / serverScale, measure), serverScale, 0);
  if (motd) {
    const width = Math.min(m.width, room / motdScale);
    const lines = layoutBody(motd, width, measure);
    if (lines.length > MESSAGE_LINES) {
      lines.length = MESSAGE_LINES;
      const last = lines[MESSAGE_LINES - 1]!, max = width / BODY_CAP;
      let t = last.text;
      while (t && measure(t.trimEnd() + "…") > max) t = t.slice(0, -1);
      last.text = t.trimEnd() + "…";
    }
    const top = out.length ? out[out.length - 1]!.y - (s.baseline - m.baseline) * k : 0;
    add(lines, motdScale, top);
  }
  if (!out.length) return out;
  const first = out[0]!, last = out[out.length - 1]!;
  const top = first.y + BODY_CAP * first.scale;
  const mid = (top + last.y) / 2;
  return out.map((l) => ({ ...l, y: l.y - mid }));
}

/** The depth of the message on Live Today from its own viewpoint [derived]
 * (a function: live.ts and this file import each other through scene.ts). */
export const liveMessageDepth = (): number => depthOf(LIVE_LEVEL.viewpoint, NOTICE_NODES.motd.at);

/** Where the block goes on the main menu, from the orb's and the A pod's
 * boxes on the picture (y down) seen from the menu's viewpoint without its
 * drift: the left edge's picture x, the middle's picture y, and the right
 * end's picture x. */
export function noticeAnchor(orb: Box, pod: Box): { x0: number; y: number; x1: number } {
  return { x0: orb.x0, y: (pod.y0 + pod.y1) / 2, x1: pod.x0 - NOTICE_PLACE.gap };
}

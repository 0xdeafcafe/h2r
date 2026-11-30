// The field list's layout (docs/live/web/xdash/accounts.md, "The field
// list"): the retail ACCOUNT RECOVERY screen (the owner's capture
// `retail-account-recovery.webp`, "rec", 2560 x 1920) re-cut for two fields,
// as signed off on mock sheet 12. No scene in the reference set has it
// (x_AccountSelection.xap:240-244 calls into the online dashboard, which
// isn't in the set), so every number is from the capture, measured in
// plate-body heights `h` (values.md, "The drawn widgets" and "Field list").
// Pure: the outlines are in h, y up, the origin at the first plate body's
// top-left corner; `fieldsPlace` puts them in the world.

import * as THREE from "three";
import { ACCOUNTS_MASKS } from "./accountsParts";
import { pose, type Viewpoint } from "./scene";
import type { P2 } from "./slab";

/** The capture's proportions, in plate-body heights [capture] (rec):
 * plate 14.5 h long (x 817 to 2151 at a mid-row plate height of 92 px);
 * plate to bar 0.07, bar 1.06, pitch 2.35 (columns x 1000, 1485, 1700:
 * plate 86-93 px, gap 6-8, bar 92-96, pitch 217-223); the header's bottom
 * 0.3 above the first plate; the strip 0.35 under the last bar and 1.74
 * tall; CONTINUE 0.53 into the strip, 0.95 tall, 9.1 long (x 813-1597,
 * y 1500-1582). */
export const REC = { L: 14.5, gap: 0.07, bar: 1.06, pitch: 2.35, headGap: 0.3, toStrip: 0.35, strip: 1.74, contTop: 0.53, contH: 0.95, contL: 9.1 } as const;

/** The line weight: every slab's chamfer, 0.055 h [capture] (rec's lines;
 * the sl/ plate's 0.1 of 1.791 [data], construction.md widget 1). */
export const CHAMFER = 0.055;

/** A ring dot's radius [capture] (rec: the bracket dots at about (2250, 404)
 * and (2250, 480)). */
export const DOT_R = 0.16;

/** The words: cap height, x, and baseline offset, in h [capture] (rec). The
 * title: the A of ACCOUNT 302-347 px at x 845; a label: GAMERTAG 438-477 px
 * in a 416-502 plate; a value: the B of Bloop 532-580 px in a 508-601 bar;
 * CONTINUE centred in its bar. */
export const WORDS = {
  title: { cap: 0.55, x: 0.23, base: 0.88 },
  label: { cap: 0.45, x: 1.04, base: 0.29 },
  value: { cap: 0.56, x: 1.09, base: 0.25 },
  cont: { cap: 0.55, base: 0.22 },
} as const;

/** The label plate (construction.md widget 1, the sl/ plate's construction),
 * body y 0..1 from x 0: a top-left cut 0.52 x 0.61; the left side runs on
 * down to -0.58 as a tail to a point 0.27 right, 0.88 under; its inner edge
 * back up to the body's bottom at 0.96 (dx/dy 0.78); a chevron right end,
 * its point at mid-height, 45 degrees each side [capture] (rec, rows y
 * 420-600 at x 800-960; x 2100-2160). */
export function plateOutline(L: number = REC.L): P2[] {
  return [[0.96, 0], [L - 0.5, 0], [L, 0.5], [L - 0.5, 1], [0.52, 1], [0, 0.39], [0, -0.58], [0.27, -0.88]];
}

/** The value bar under a plate: `gap` below it, `bh` tall; its left end
 * parallel to the plate's tail, 0.1 h off it; its right end rises 45 degrees
 * under the chevron to 0.36 above its top, then down to a 45-degree cut at
 * the bottom [capture] (rec x 2100-2160). */
export function barOutline(L: number = REC.L, gap: number = REC.gap, bh: number = REC.bar): P2[] {
  const t = -gap, b = -gap - bh;
  return [[0.42, b], [L - 0.45, b], [L + 0.03, b + 0.45], [L + 0.03, t + 0.36], [L - 0.36, t], [1.0 + 0.78 * (0.07 - gap), t], [0.29, b + 0.15]];
}

/** A slim bar (CONTINUE): `w` x `hh` from (x, y) up, its corners cut 0.12 of
 * its height [capture] (rec CONTINUE; the data's slim bar has 0.4 cuts on two
 * corners only). */
export function slimOutline(x: number, y: number, w: number, hh: number, cut = 0.12): P2[] {
  const c = hh * cut;
  return [[x + c, y], [x + w - c, y], [x + w, y + c], [x + w, y + hh - c], [x + w - c, y + hh], [x + c, y + hh], [x, y + hh - c], [x, y + c]];
}

/** Written y down (as measured), drawn y up. */
const down = (pts: readonly P2[]): P2[] => pts.map(([x, y]) => [x, -y]);
const at = (pts: readonly P2[], dy: number): P2[] => pts.map(([x, y]) => [x, y + dy]);

/** One field's row: its plate and value bar, and its words' places. */
export interface FieldRowLayout {
  plate: P2[];
  bar: P2[];
  /** The label's baseline-left and the value's (h, y up). */
  label: P2;
  value: P2;
}

/** The whole panel for `n` fields, in h, y up. */
export interface FieldsLayout {
  /** PanelBacking_03's mask contour under the whole panel: the frame's outer edge. */
  backing: P2[];
  /** FlatSurfaces frame pieces: the header, the right bracket, the bottom strip. */
  frame: P2[][];
  /** The ring dots: two on the bracket, two on the strip's pointed end. */
  dots: P2[];
  rows: FieldRowLayout[];
  /** CONTINUE's slim bar and its word's baseline-centre. */
  cont: P2[];
  contWord: P2;
  /** The title's baseline-left. */
  title: P2;
  /** The panel's box: x0, y0 (bottom), x1, y1 (top). */
  box: [number, number, number, number];
}

/** The capture's frame re-cut for `n` fields: its strip and right bracket end
 * (5 - n) pitches higher than rec's five rows [derived], as retail swaps
 * whole panel meshes per row count (S3.xap:1244-1327). The header: bottom
 * 0.3 above the first plate, 1.95 tall, a top-left cut, a foot along its
 * bottom to -1.3, raised 0.4 over its right part from 9.5, a 45-degree right
 * end at 15.25; the bracket's inner edge 15.25 (0.75 right of the chevron's
 * point), 1.2 wide, its dots at 0.3 and 1.14; the strip's left end pointed,
 * with two dots [capture] (rec: header bottom line 393-397 px at x 900, top
 * about 212, the raised part from x about 1690; the bracket's inner line x
 * 2186-2188). */
export function fieldsLayout(n = 2): FieldsLayout {
  const R = REC, L = R.L;
  const lastBar = (n - 1) * R.pitch + 1 + R.gap + R.bar;
  const T = lastBar + R.toStrip, B = T + R.strip;
  // The backing under the whole panel: the frame's outer edge (the header, the
  // bracket and the strip, as below) and the well's left side, x -0.1 (the
  // plates' tails) [derived].
  const backing = down([
    [-0.35, -0.5], [-0.35, -1.6], [0.3, -2.25], [9.5, -2.25], [9.9, -2.65], [14.35, -2.65], [15.25, -1.75], [15.25, -1.55],
    [15.9, -2.2], [16.45, -2.2], [16.45, B - 0.55], [15.9, B], [-1.3, B], [-2.75, T + 0.9], [-2.0, T], [-0.1, T], [-0.1, -R.headGap],
  ]);
  const frame = [
    down([[-1.3, -0.3], [14.6, -0.3], [15.25, -0.95], [15.25, -1.75], [14.35, -2.65], [9.9, -2.65], [9.5, -2.25], [0.3, -2.25], [-0.35, -1.6], [-0.35, -0.5], [-1.3, -0.45]]),
    down([[15.25, -1.55], [15.9, -2.2], [16.45, -2.2], [16.45, B - 0.55], [15.9, B], [15.25, B]]),
    down([[-2.0, T], [15.25, T], [15.25, B], [-1.3, B], [-2.75, T + 0.9]]),
  ];
  const dots = down([[15.85, 0.3], [15.85, 1.14], [-2.1, T + 0.5], [-1.8, T + 1.15]]);
  const rows: FieldRowLayout[] = [];
  for (let i = 0; i < n; i++) {
    const y0 = i * R.pitch;
    rows.push({
      plate: at(plateOutline(L), -(y0 + 1)),
      bar: at(barOutline(L, R.gap, R.bar), -(y0 + 1)),
      label: [WORDS.label.x, -(y0 + 1 - WORDS.label.base)],
      value: [WORDS.value.x, -(y0 + 1 + R.gap + R.bar - WORDS.value.base)],
    });
  }
  const cy = T + R.contTop;
  const cont = down(slimOutline(0, cy, R.contL, R.contH));
  let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
  for (const p of [...frame.flat(), ...rows.flatMap((r) => [...r.plate, ...r.bar]), ...cont]) {
    x0 = Math.min(x0, p[0]); x1 = Math.max(x1, p[0]); y0 = Math.min(y0, p[1]); y1 = Math.max(y1, p[1]);
  }
  return {
    backing, frame, dots, rows, cont,
    contWord: [R.contL / 2, -(cy + R.contH - WORDS.cont.base)],
    title: [WORDS.title.x, WORDS.title.base],
    box: [x0, y0, x1, y1],
  };
}

/** The backing's feather in world units: the median of panel_select's per-edge
 * feather on the List's own panel_backing, 0.8465 [data] (ACCOUNTS_MASKS, the
 * 10%-90% run across each edge). The field list's backing is the same
 * PanelBacking_03 under the same mask's edge, on the same plane. */
export const BACKING_FEATHER = (() => {
  const f = [...ACCOUNTS_MASKS.as_panel_backing!.feather].sort((a, b) => a - b);
  return (f[(f.length - 1) >> 1]! + f[f.length >> 1]!) / 2;
})();

/** The List's panel plane [data] (accountselection.xip: the bars at z
 * -166.3, as/:533-708). */
export const PANEL_Z = -166.3;

/** The picture the mock was drawn at [derived] (sheet 12, 1288 x 942: the
 * retail 4:3 shape's projection, aspect 1.5). */
const MOCK = { w: 1288, h: 942 } as const;
/** The capture's first plate body: its top-left corner and length in rec
 * pixels [capture] (rec: body left x 817, top 392, 1331 px to the chevron's
 * point). */
const REC_PLATE = { x: 817, y: 392, len: 1331, w: 2560, h: 1920 } as const;

/** Where the panel sits in the world: its origin (the first plate body's
 * top-left) and the world units per h, on the panel plane z -166.3, laid
 * straight in world x and y. The capture's first plate keeps its place and
 * size on the picture (matched on height, centred across) through the List's
 * own viewpoint, `viewpoint` [capture + data] (AS.xap:171-177); then the panel's box moves
 * down until it is centred on the picture's height [owner's decision, sheet
 * 8] (rec's anchor moves about 390 px down). Without the camera's drift. */
export function fieldsPlace(viewpoint: Viewpoint, n = 2): { origin: THREE.Vector3; scale: number } {
  const cam = new THREE.PerspectiveCamera(60, 1.5, 0.1, 1000);
  pose(cam, viewpoint, cam.quaternion);
  cam.updateMatrixWorld(true);
  const ray = new THREE.Raycaster();
  const plane = new THREE.Plane(new THREE.Vector3(0, 0, 1), -PANEL_Z);
  // A capture pixel onto the plane, `dy` rec pixels lower.
  const toWorld = (px: number, py: number) => {
    const sx = MOCK.w / 2 + (px - REC_PLATE.w / 2) * (MOCK.h / REC_PLATE.h), sy = py * (MOCK.h / REC_PLATE.h);
    ray.setFromCamera(new THREE.Vector2((sx / MOCK.w) * 2 - 1, 1 - (sy / MOCK.h) * 2), cam);
    return ray.ray.intersectPlane(plane, new THREE.Vector3())!;
  };
  const box = fieldsLayout(n).box;
  let dy = 0, origin = toWorld(REC_PLATE.x, REC_PLATE.y), scale = 1;
  for (let i = 0; i < 4; i++) {
    origin = toWorld(REC_PLATE.x, REC_PLATE.y - dy);
    scale = origin.distanceTo(toWorld(REC_PLATE.x + REC_PLATE.len, REC_PLATE.y - dy)) / REC.L;
    // The box's corners on the picture (0 top, 1 bottom): its middle to the picture's.
    const ys = [[box[0], box[1]], [box[2], box[1]], [box[0], box[3]], [box[2], box[3]]]
      .map(([x, y]) => 0.5 - new THREE.Vector3(origin.x + x! * scale, origin.y + y! * scale, PANEL_Z).project(cam).y / 2);
    dy += ((Math.min(...ys) + Math.max(...ys)) / 2 - 0.5) * REC_PLATE.h;
  }
  return { origin, scale };
}

// The account List (docs/live/web/xdash/accounts.md): retail's account
// selection (x_AccountSelection.xap, theAccountSelectionLevel, over
// accountselection.xip's scene) as a level of its own, at its world place
// with its viewpoint and shell. On it: the pod cluster with the Live icon
// waving in it, the panel (backing, header plate, supports), four slim bars
// lit with GameHilite (GameHilite_01 on the highlighted bar, the outline
// texture on the others), their words, the scroll arrows, and the B and A
// pods. The rows are the accounts this browser keeps for the server, then
// the ways in: SIGN IN WITH A CODE (in ACCOUNT RECOVERY's place), NEW
// ACCOUNT and IMPORT ACCOUNT. The highlight and the scroll run as the
// script's OnMoveUp, OnMoveDown and UpdateAccountSelectionMenuHilite do.
// The parts are numbers (accountsParts.ts, podParts.ts); no retail mesh
// ships (THIRD_PARTIES.md).
//
// The List is a widget the other account screens reuse: a title and rows,
// each a key, a label and a kind; `setModel` swaps them in place.
//
// The level's other state is the field list (fields.ts), SIGN IN WITH A
// CODE: the List's contents (its panel pieces, bars, words and arrows), the
// Live icon and the pod cluster's hanging tubes give way to the drawn panel
// in place, with no flight (the account design, "2. FIELD LIST").

import * as THREE from "three";
import { STATE_FADE } from "./stateFade";
import { ACCOUNTS_MASKS } from "./accountsParts";
import { falloff, MATERIALS, type Rgba } from "./falloff";
import { createFieldsPanel, type FieldsView } from "./fields";
import { createFilesMaterials, type FilesMaterials } from "./filesMaterials";
import { dataText } from "./kit";
import type { V3, V4 } from "./layout";
import { fadeWithLevel, type Level, patch } from "./level";
import { gameHilite, pulseHilites } from "./materials";
import { nodeMatrix } from "./message";
import { partGeometry } from "./parts";
import type { Viewpoint } from "./scene";
import { BODY_CAP, textMesh, TYPE_COLOURS } from "./text";
import { createWall, type Shell, WALL } from "./wall";

/** theAccountSelectionLevel's viewpoint and shell [data]
 * (x_AccountSelection.xap:171-187). */
export const ACCOUNTS_LEVEL = {
  viewpoint: {
    position: [123.300003, -0.918, -152.600006],
    orientation: [0.1303, -0.9914, -0.007829, -0.1211],
    fov: 1.287,
  } satisfies Viewpoint,
  /** Scale 75 at (123.6, 1.041, -190.2), swaying with
   * theAccountSelectionWaver (rpm 0.75, the Waver's field pi/4). */
  shell: { ...WALL, scale: 75, centre: [123.599998, 1.041, -190.199997] } satisfies Shell,
} as const;

/** The bars the panel has [data] (accountselection.xip menubutton_01..04;
 * x_AccountSelection.xap:296-299, at most 4 buttons). */
export const BARS = 4;

/** The Live icon's sway [data] (accountselection.xip default.xap:480-484):
 * a Waver about z, rpm 5, field 0.392. */
export const ICON_WAVER = { rpm: 5, field: 0.392 } as const;

/** An Inline's first fade in, per second (CInline::Render: `(now - timeOfLoad) * 0.5`);
 * the List's scene loads through theAccountSelectionLevel's Inline
 * (x_AccountSelection.xap:143-145). */
const INLINE_FADE = 0.5;

/** The List's state change: the List's contents and the field list's
 * crossfade over 0.25 s, no flight [by-eye] (no retail scene; the overlay
 * fade's length, values.md "Timing and motion"). */
export { STATE_FADE };

/** The List's two states: the rows, or the field list in their place. */
export type AccountsState = "list" | "fields";

/** The parts the field list replaces: the List's panel pieces, bars, words
 * and arrows [data] (as/:509-1203); the Live icon [owner's decision, sheet
 * 8]; and the pod cluster's hanging tubes, whose loop crosses the centred
 * panel's bottom bracket and would show through CONTINUE [data] (as/:281-317;
 * a per-state hide as pv/ hides its A pod, LT.xap:79-104). */
export const LIST_ONLY = new Set([
  "panel_backing", "panel_header", "panel_support_02", "panel_support_03", "text_title",
  "menubutton_01", "menubutton_02", "menubutton_03", "menubutton_04",
  "text_01", "text_02", "text_03", "text_04", "arrow_up", "arrow_down",
  "Icon_live", "tube_03", "tube_04",
]);

/** The field list's title and fields (our words, by eye). */
export const FIELDS_TITLE = "SIGN IN WITH A CODE";
export const FIELD_LABELS = ["GAMERTAG", "SIGN-IN CODE"] as const;

/** Up and down on the field list: between the fields and CONTINUE (row
 * `count`), no wrap (the account design's input table). Null when it
 * can't move. */
export function fieldStep(row: number, input: "up" | "down", count: number): number | null {
  const to = input === "up" ? row - 1 : row + 1;
  return to < 0 || to > count ? null : to;
}

/** A row's kind: a kept account, or a way in. */
export type AccountRowKind = "account" | "code" | "new" | "import";

/** A row of the List: its key, the word on its bar, its kind, the screen
 * reader's words, and for an account its emblem's picture (a URL, and one
 * to fall back on). */
export interface AccountRow {
  key: string;
  label: string;
  kind: AccountRowKind;
  /** For the screen reader: "signed in", "kept here". */
  meta?: string;
  picture?: string | null;
  fallback?: string | null;
}

/** The ways in after the kept accounts [data for the place] (x_AccountSelection.xap:29-30:
 * retail's rows end NEW ACCOUNT, ACCOUNT RECOVERY); our words (Q5, Q7):
 * SIGN IN WITH A CODE where retail has ACCOUNT RECOVERY, then NEW ACCOUNT
 * and IMPORT ACCOUNT. */
export const WAYS_IN: readonly AccountRow[] = [
  { key: "#recover", label: "SIGN IN WITH A CODE", kind: "code" },
  { key: "#create", label: "NEW ACCOUNT", kind: "new" },
  { key: "#import", label: "IMPORT ACCOUNT", kind: "import" },
];

/** A kept account, as the List needs it. */
export interface KeptAccount { xuid: string; gamertag: string; picture?: string | null; fallback?: string | null }

/** The SIGN IN List's rows: the kept accounts (the active one first, the
 * rest as kept), then the ways in. Retail lists the console's accounts
 * first the same way (x_AccountSelection.xap:26-30). */
export function accountRows(kept: readonly KeptAccount[], active: string | null): AccountRow[] {
  const first = kept.filter((a) => a.xuid === active);
  const rest = kept.filter((a) => a.xuid !== active);
  return [
    ...[...first, ...rest].map((a): AccountRow => ({
      key: a.xuid, label: a.gamertag, kind: "account", meta: a.xuid === active ? "signed in" : "kept here",
      picture: a.picture ?? null, fallback: a.fallback ?? null,
    })),
    ...WAYS_IN,
  ];
}

/** Where the highlight starts: on the row keyed `key` when there is one
 * (NEW ACCOUNT from CREATE ACCOUNT, SIGN IN WITH A CODE back from it), else
 * on the first row, which is the active account, else the first kept one,
 * else SIGN IN WITH A CODE. */
export function firstRow(rows: readonly AccountRow[], key?: string | null): number {
  const i = key ? rows.findIndex((r) => r.key === key) : -1;
  return i >= 0 ? i : 0;
}

/** The highlighted row once the List's rows change from `before` (row
 * `index` highlighted) to `after`: the same row by its key while it is still
 * there, else where the List starts (`firstRow`). Never the old index: the
 * row under it may be another one. */
export function keptRow(before: readonly AccountRow[], index: number, after: readonly AccountRow[]): number {
  const key = before[index]?.key;
  const at = key ? after.findIndex((r) => r.key === key) : -1;
  return at >= 0 ? at : firstRow(after);
}

/** The List's highlight and scroll, as the script keeps them: the top row
 * shown (nTopVisibleAccount) and the highlighted bar (nCurrentAccountSelectionMenu). */
export class ListSelection {
  top = 0;
  bar = 0;
  constructor(public length: number) {}

  /** The highlighted row. */
  get index(): number { return this.top + this.bar; }
  /** The bars shown: one per row, at most four; the rest hide
   * (UpdateAccountList hides bars 3 and 4 when the list is short). */
  get bars(): number { return Math.min(BARS, this.length); }
  /** The arrows shown, and which is lit (HilightedType) [data]
   * (UpdateAccountSelectionMenuHilite, x_AccountSelection.xap:94-112): up
   * while rows are above, lit on the top bar; down while more than four rows
   * are from the top, lit on the fourth. */
  arrows(): { up: boolean; down: boolean; upLit: boolean; downLit: boolean } {
    const up = this.top > 0, down = this.length - this.top > BARS;
    return { up, down, upLit: up && this.bar === 0, downLit: down && this.bar === BARS - 1 };
  }

  /** UpdatePreselectedAccountSelection [data] (x_AccountSelection.xap:115-134):
   * row i highlighted, scrolled so it shows. */
  preselect(i: number): void {
    i = Math.max(0, Math.min(i, this.length - 1));
    if (this.length <= BARS) { this.top = 0; this.bar = i; }
    else if (i >= this.length - BARS) { this.top = this.length - BARS; this.bar = BARS - (this.length - i); }
    else { this.bar = 0; this.top = i; }
  }

  /** OnMoveUp [data] (x_AccountSelection.xap:274-290): up a bar, or scroll
   * on the top bar; nothing at the list's top. */
  up(): boolean {
    if (this.bar === 0) {
      if (this.top === 0) return false;
      this.top--;
    } else this.bar--;
    return true;
  }

  /** OnMoveDown [data] (x_AccountSelection.xap:292-315): down a bar, or
   * scroll on the last bar; nothing at the list's end. */
  down(): boolean {
    const max = this.bars;
    if (this.bar === max - 1) {
      if (this.length - this.top <= max) return false;
      this.top++;
    } else this.bar++;
    return true;
  }

  /** The pointer on bar `b` (this project's: retail has no pointer): it
   * takes the highlight; false when it had it or has no row. */
  point(b: number): boolean {
    if (b < 0 || b >= this.bars || b === this.bar) return false;
    this.bar = b;
    return true;
  }

  /** The rows changed: keep the highlighted row's place, clamped. */
  resize(length: number): void {
    const i = this.index;
    this.length = length;
    this.top = 0;
    this.bar = 0;
    if (length > 0) this.preselect(Math.min(i, length - 1));
  }
}

export interface AccountsModel { title: string; rows: AccountRow[] }

export type AccountsInput = "up" | "down" | "select" | "back";

/** What an input came to: nothing, a move, out (B), or A on a row. */
export type AccountsOutcome =
  | { kind: "none" }
  | { kind: "moved" }
  | { kind: "back" }
  | { kind: "pick"; row: AccountRow }
  /** On the field list: A on a field (0 GAMERTAG, 1 SIGN-IN CODE), A on CONTINUE. */
  | { kind: "field"; index: number }
  | { kind: "continue" };

/** A node of the scene: a VRML transform (message.ts `nodeMatrix`) and what it holds. */
interface Node {
  name?: string;
  t?: V3;
  r?: V4;
  s?: number | V3;
  so?: V4;
  /** A part in a material, a Heading word, or a Body word (its own Text node). */
  shape?: { geo: string; mat: string } | { heading: string; mat: string } | { body: string; mat: string; justify?: "begin" | "end"; width?: number };
  /** The Live icon's Waver. */
  waver?: true;
  kids?: Node[];
}

// Shared turns [data]: a node laid flat (rotation -1 0 0 -1.571), and a
// Text node's own turn back up (1 0 0 -1.571).
const FLAT: V4 = [-1, 0, 0, -1.571];
const UP: V4 = [1, 0, 0, -1.571];
const PANEL: V4 = [-0.5774, -0.5774, 0.5774, -4.189];
// The pod cluster's three game modules' holders and their own turn [data] (default.outline 91-219).
const MODULE = { r: [0, 1, 0, -0.1309] as V4, t: [-2.746, -1.8, 22.65] as V3 };
const SOCKET = { r: [0.8629, -0.3574, 0.3574, -1.718] as V4, s: 0.4485, so: [-0.9049, 0, -0.4256, -0.2869] as V4, t: [-12.85, -4.989, -10.46] as V3 };
const ARM_12 = { r: [0, 1, 0, -0.8814] as V4, s: [1.33, 1, 1] as V3, so: [0, -1, 0, -0.2531] as V4 };
const POD_ARM_45 = { r: [-1, 0, -0.004363, -3.142] as V4, t: [18.12, -7.862, 16.47] as V3 };
const bar = (n: number, y: number): Node => ({ name: `menubutton_0${n}`, r: FLAT, t: [127.5, y, -166.3], shape: { geo: "as_menubutton", mat: "GameHilite" } });
const row = (n: number, y: number): Node => ({ name: `text_0${n}`, r: FLAT, t: [123, y, -165.4], kids: [
  { r: UP, s: 0.87, t: [-3.3, 0, 0], kids: [{ name: `word_0${n}`, shape: { body: "", mat: "NavType", width: 11.5 } }] },
] });
const POD = { s: 0.465 };
const podBall = (name: string, geo: string, mat: string, b: boolean): Node => b
  ? { name, r: [-1, 0, 0, -3.142], s: POD.s, so: [0, -1, 0, -0.06712], t: [11.01, -11.29, 3.15], shape: { geo, mat } }
  : { name, s: POD.s, t: [0.178, -10.33, 3.15], shape: { geo, mat } };

/** accountselection.xip's scene [data] (unpacked/accountselection/default.outline,
 * the line of each node in the comments), in node order, which is draw order. */
export const ACCOUNTS_SCENE: Node[] = [
  { name: "orb_and_arm", t: [119.599998, 5.558, -180.800003], kids: [ // 1
    { name: "pod_backing", r: FLAT, s: 1.619, t: [-15.38, -5.05, -7.785], shape: { geo: "pod_backing", mat: "DarkenBacking" } }, // 6
    { name: "podsocket_outer", ...SOCKET, shape: { geo: "socketOuter", mat: "FlatSrfc/PodParts" } }, // 28
    { name: "Arm_02", ...ARM_12, t: [-6.863, -9.317, -5.357], shape: { geo: "pod_arm_02", mat: "Cell_Light" } }, // 49
    { name: "Arm_01", ...ARM_12, t: [-6.863, -7.967, -5.357], shape: { geo: "pod_arm_01", mat: "Cell_Light" } }, // 70
    { name: "tube_attachment_03", r: [-0.7798, 0.5946, 0.1961, -3.607], s: 0.427, so: [-0.08473, 0.4192, -0.9039, -0.4297], t: [-8.01, -21.32, 0.1478], kids: [ // 91
      { name: "S_Home_GameModule_142", ...MODULE, shape: { geo: "pod_module_142", mat: "CellEgg/Parts" } }, // 95
    ] },
    { name: "pod_shell_01", r: FLAT, s: 1.14, t: [-12.27, -5.05, -0.3981], shape: { geo: "pod_shell_01", mat: "FlatSrfc/PodParts" } }, // 120
    { name: "tube_attachment_02", r: [-0.7657, -0.5991, 0.2342, -2.643], s: 0.427, so: [0.1051, -0.5844, 0.8046, -0.5361], t: [-8.589, 10.23, -0.04446], kids: [ // 140
      { name: "S_Home_GameModule_144", ...MODULE, shape: { geo: "pod_module_144", mat: "CellEgg/Parts" } }, // 144
    ] },
    { name: "podsocket_inner", ...SOCKET, shape: { geo: "socketInner", mat: "FlatSrfc/PodParts" } }, // 169
    { name: "tube_attachment_01", r: [-0.7163, -0.6548, 0.2413, -2.637], s: 0.427, so: [0, -0.9588, 0.2842, -0.3632], t: [-11.6, 10.56, 1.059], kids: [ // 190
      { name: "S_Home_GameModule_140", ...MODULE, shape: { geo: "pod_module_140", mat: "CellEgg/Parts" } }, // 194
    ] },
    { name: "pod_support_01", r: [0, 0, 1, -2.356], s: 0.4485, so: [0.4554, 0.2351, 0.8587, -0.08188], t: [-20.98, -9.615, -9.773], shape: { geo: "pod_support_01", mat: "FlatSrfc/PodParts" } }, // 219
    { name: "pod_support_04", r: [0.3827, -0.9239, 0, -3.142], s: 0.4485, so: [0.03849, -0.01536, -0.9991, -0.1701], t: [-7.639, 3.723, -9.773], shape: { geo: "pod_support_04", mat: "FlatSrfc/PodParts" } }, // 240
    { name: "gamepod", r: [0, 1, 0, -1.571], s: 1.027, t: [-12.68, -5.46, -0.809], shape: { geo: "pod_gamepod", mat: "FlatSrfc/PodParts" } }, // 261
    { name: "tube_03", r: FLAT, t: [-7.393, -18.15, 9.665], shape: { geo: "pod_tube_03", mat: "Tubes" } }, // 281
    { name: "tube_04", r: FLAT, t: [-8.033, -18.15, 9.665], shape: { geo: "pod_tube_04", mat: "Tubes" } }, // 300
    { name: "pod_support_03", r: [-0.9239, 0.3827, 0, -3.142], s: 0.4485, so: [0, 0.002721, 1, -0.4235], t: [-20.98, 0.33, -9.773], shape: { geo: "pod_support_03", mat: "FlatSrfc/PodParts" } }, // 319
    { name: "pod_support_02", r: [0, 0, 1, -0.7854], s: 0.4485, t: [-7.639, -13.01, -9.773], shape: { geo: "pod_support_02", mat: "FlatSrfc/PodParts" } }, // 340
    { name: "Arm_03", r: [-0.1134, 0.9913, 0.06614, -0.6774], t: [7.427, -7.057, 5.76], shape: { geo: "pod_arm_03", mat: "Cell_Light" } }, // 361
    { name: "tube_01", t: [-4.253, 3.625, 4.327], shape: { geo: "pod_tube_01", mat: "Tubes" } }, // 380
    { name: "tube_02", t: [-1.86, 3.625, 5.274], shape: { geo: "pod_tube_02", mat: "Tubes" } }, // 398
    { name: "Arm_04", ...POD_ARM_45, shape: { geo: "pod_arm_04", mat: "Cell_Light" } }, // 416
    { name: "Arm_05", ...POD_ARM_45, shape: { geo: "pod_arm_05", mat: "Cell_Light" } }, // 435
    { name: "Arm_06", r: [0, 1, 0, -1.51], t: [9.431, -6.962, 9.358], shape: { geo: "pod_arm_06", mat: "Cell_Light" } }, // 454
  ] },
  { name: "Icon_live", t: [105, 0.7806, -183.176], r: [-0.9469, -0.2273, 0.2273, -1.625], s: 26, kids: [ // 476
    { name: "liveWaver", waver: true, shape: { geo: "as_icon_live", mat: "Metal_Chrome" }, kids: [ // 480
      // The logo's two islands inside its ring (one mesh in the data; a plate holds no island in a hole).
      { shape: { geo: "as_icon_live_tri", mat: "Metal_Chrome" } },
      { shape: { geo: "as_icon_live_dot", mat: "Metal_Chrome" } },
    ] },
  ] },
  { name: "panel_backing", r: PANEL, t: [132.5, -4.199, -166.600006], shape: { geo: "as_panel_backing", mat: "PanelBacking_03" } }, // 509
  bar(1, 1.041), // 533
  bar(2, -0.6256), // 556
  { name: "panel_header", r: UP, t: [118.400002, 2.297, -166.300003], shape: { geo: "as_panel_header", mat: "FlatSurfaces" } }, // 579
  { name: "panel_support_02", r: PANEL, t: [132.600006, -4.199, -166.5], shape: { geo: "as_panel_support_02", mat: "FlatSurfaces" } }, // 598
  { name: "panel_support_03", r: UP, t: [123, -6.064, -166.5], shape: { geo: "as_panel_support_03", mat: "FlatSurfaces" } }, // 617
  { name: "text_title", r: FLAT, t: [123.900002, 2.825, -165.600006], kids: [ // 636
    { r: UP, t: [-5, 0, 0], kids: [{ name: "title", shape: { heading: "", mat: "NavType" } }] }, // 640
  ] },
  bar(3, -2.292), // 664
  bar(4, -3.949), // 687
  { name: "Group06", r: [0, -1, 0, -0.1309], s: 2.225, t: [106.699997, -17.629999, -168.699997], kids: [ // 710
    { name: "MU_back_probearm", r: [0.7533, 0.3862, -0.5324, -1.747], s: POD.s, so: [0.9835, 0.1488, 0.1032, -0.5526], t: [20.68, 14.96, 6.071], shape: { geo: "MU_back_probearm", mat: "FlatSurfaces" } },
    { name: "MU_back_probe", r: [0.7533, 0.3862, -0.5324, -1.747], s: POD.s, so: [0.9835, 0.1488, 0.1032, -0.5526], t: [19.790001, 14.11, 6.235], shape: { geo: "MU_back_probe", mat: "FlatSurfaces" } },
    podBall("MU_back_pod_inner", "MU_back_pod_inner", "CellEgg/Parts", true),
    { name: "MU_Text_b", r: FLAT, s: POD.s, so: [0, 0, -1, -0.03274], t: [1.929, 2.322, -0.4093], kids: [ // 777
      { r: UP, s: 1.4, t: [0, 0, -0.2], shape: { heading: "B", mat: "NavType" } },
    ] },
    { name: "MU_Text_back", r: FLAT, s: POD.s, so: [0, 0, -1, -0.03274], t: [0.7633, 2.395, -0.4093], kids: [ // 807
      { r: UP, t: [0.5, 0, 0], shape: { body: "BACK", mat: "XBoxGreen2", justify: "end" } },
    ] },
    podBall("MU_back_pod_outer", "MU_back_pod_outer", "CellEgg/Parts", true),
    { name: "MU_back_tube", r: [0.9909, -0.09541, -0.09541, -1.58], s: POD.s, so: [0.00791, -0.1798, 0.9837, -0.09583], t: [-22.030001, -27.75, 9.817], shape: { geo: "MU_back_tube", mat: "TubesFade" } },
    podBall("MU_back_pod_HL", "MU_back_pod_HL", "EggGlow", true),
  ] },
  { name: "Group07", r: [0, -1, 0, -0.008727], s: 2.225, t: [133, -17.74, -171.5], kids: [ // 905
    { name: "MU_Text_a", r: FLAT, s: POD.s, so: [-0.000698, 0, -1, -0.00047], t: [-1.909, 2.391, -0.4432], kids: [ // 909
      { r: UP, s: 1.4, shape: { heading: "A", mat: "NavType" } },
    ] },
    { name: "MU_select_probearm", r: [-0.7865, 0.4999, 0.3626, -1.91], s: POD.s, so: [0.5058, 0.8627, 0, -0.17], t: [-9.489, 15.92, 6.071], shape: { geo: "MU_select_probearm", mat: "FlatSurfaces" } },
    { name: "MU_text_select", r: FLAT, s: POD.s, so: [-0.000508, 0, -1, -0.000411], t: [-0.3389, 2.456, -0.4093], kids: [ // 960
      { r: UP, t: [-1.5, 0, 0], shape: { body: "SELECT", mat: "XBoxGreen2" } },
    ] },
    { name: "MU_select_probe", r: [-0.7865, 0.4999, 0.3626, -1.91], s: POD.s, so: [0.5058, 0.8627, 0, -0.17], t: [-8.603, 15.06, 6.235], shape: { geo: "MU_select_probe", mat: "FlatSurfaces" } },
    podBall("MU_select_pod_inner", "MU_select_pod_inner", "CellEgg/Parts", false),
    podBall("MU_select_pod_outer", "MU_select_pod_outer", "CellEgg/Parts", false),
    { name: "MU_select_tube", r: [-0.9909, 0.09541, -0.09541, -1.58], s: POD.s, so: [-0.03564, 0.3774, 0.9254, -0.07843], t: [33.220001, -26.790001, 9.817], shape: { geo: "MU_select_tube", mat: "TubesFade" } },
    podBall("MU_select_pod_HL", "MU_select_pod_HL", "EggGlow", false),
  ] },
  { name: "arrow_down", r: [0.001016, -0.7071, 0.7071, -3.144], s: 0.8005, so: [-1, -0.001703, -0.004866, -0.276], t: [129.5, -3.636, -165.399994], shape: { geo: "as_arrow_down", mat: "XBoxGreen" } }, // 1094
  row(1, 0.6586), // 1115
  row(2, -0.8043), // 1137
  row(3, -2.466), // 1159
  row(4, -3.959), // 1181
  { name: "arrow_up", r: [1, 0.001438, 0.001438, -1.571], s: 0.8005, so: [-1, -0.00147, -0.006519, -0.2638], t: [129.100006, 0.909, -165.399994], shape: { geo: "as_arrow_up", mat: "XBoxGreen" } }, // 1203
];

/** The materials the List draws beyond the Games screen's set [data]
 * (materials_retail.inl, as Theseus documents it): Cell_Light (mat:132), a
 * falloff with PodParts' numbers; Metal_Chrome (mat:150), MK_ANISO, which
 * CAnisoMatInfo::Setup draws as a falloff (229,229,229,0 to 229,229,229,255)
 * through the anisotropic effect (effect 2), whose shader is not in the data.
 * Drawn plain, those numbers paint the icon an opaque white disc face-on,
 * which no capture shows; it is drawn instead with the signed-off mock's
 * chrome (by eye, sheet-1-account): bright 229 grey at the edges (alpha 230),
 * a 120 grey at 120 face-on. The solid XBoxGreen (mat:64) and
 * HilightedType (mat:71) of the arrows. XBoxGreen2 (mat:58) is XBoxGreen's
 * numbers. */
const CELL_LIGHT = MATERIALS.podParts;
const METAL_CHROME = { side: [229, 229, 229, 230], front: [120, 120, 120, 120] } as const satisfies { side: Rgba; front: Rgba };
const WORD_COLOUR: Record<string, string> = { XBoxGreen2: "XBoxGreen" };

const SOLID_VERT = /* glsl */ `void main() { gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0); }`;
const SOLID_FRAG = /* glsl */ `
  uniform vec4 colour;
  uniform float fade;
  void main() { gl_FragColor = vec4(colour.rgb, colour.a * fade); }
`;
const solid = (name: string) => new THREE.ShaderMaterial({
  uniforms: { colour: { value: new THREE.Vector4(...TYPE_COLOURS[name]!.map((v) => v / 255)) }, fade: { value: 1 } },
  vertexShader: SOLID_VERT, fragmentShader: SOLID_FRAG, transparent: true, depthWrite: false, side: THREE.DoubleSide,
});

type Word = THREE.Mesh & { setText(s: string): void; setColour(name: string): void };

export interface AccountsScreen {
  readonly level: Level;
  readonly model: AccountsModel;
  /** The highlighted row, and the top row shown. */
  readonly index: number;
  readonly top: number;
  /** The highlighted row's own data. */
  readonly row: AccountRow | null;
  setModel(m: AccountsModel): void;
  /** The state shown (or being crossfaded to). */
  readonly state: AccountsState;
  /** The field list: its values and highlighted row (the fields, then CONTINUE). */
  readonly fields: FieldsView;
  /** Show the field list in the List's place at the clock (a 0.25 s crossfade), with these values and highlight. */
  showFields(now: number, values: readonly string[], selected: number): void;
  /** New values and highlight on the field list, in place. */
  setFields(values: readonly string[], selected: number): void;
  /** Back to the List's rows at the clock, the highlight on `key`'s row. */
  showList(now: number, key?: string | null): void;
  /** Entering the List at the clock, the highlight on the row keyed `key`
   * (`firstRow`); the first entry starts the content's load fade. */
  enter(now: number, key?: string | null): void;
  act(input: AccountsInput, now: number): AccountsOutcome;
  /** The pointer on bar `b` (0 the top bar; on the field list, row `b`): the highlight moves to it. */
  point(b: number): boolean;
  /** A wheel notch, or an arrow's click: one row up or down. */
  scroll(by: -1 | 1): boolean;
  /** An account row's emblem (by its key), or null for none. */
  picture(key: string, t: THREE.Texture | null): void;
  /** The meshes to point at: `bar:n` for each bar shown, `up` and `down`
   * for the arrows shown, `A` and `B`. */
  targets(): { key: string; meshes: THREE.Mesh[] }[];
  /** The pointer on the A or B pod (null for neither): its glow held lit. */
  hover(which: "A" | "B" | null): void;
  advance(now: number): void;
}

/** The List as a level. `firstOrder` is where its draw order starts (after
 * the other levels'). */
export function createAccountsScreen(model: AccountsModel, firstOrder = 3000): AccountsScreen {
  const alpha = { value: 0 };
  const group = new THREE.Group();
  group.name = "accountsLevel";
  const wall = createWall(ACCOUNTS_LEVEL.shell);
  group.add(wall.group);
  for (const m of [...wall.group.children] as THREE.Mesh[]) m.renderOrder += firstOrder;
  const mats: FilesMaterials = createFilesMaterials(ACCOUNTS_MASKS);
  const content = { value: 0 };
  let loadedAt: number | null = null;
  // Every content material but the pods' press glow follows the Inline's load
  // fade; the List's own parts' also fade out for the field list.
  const faded = new Set<THREE.ShaderMaterial>();
  const listMats = new Set<THREE.ShaderMaterial>();
  const hilite = { lit: gameHilite("GameHilite_01"), rest: gameHilite("outline") };
  const arrowMats = { XBoxGreen: solid("XBoxGreen"), HilightedType: solid("HilightedType") };
  const local = new Map<string, THREE.ShaderMaterial>();
  const material = (name: string, geo: THREE.BufferGeometry, part: string): THREE.ShaderMaterial | null => {
    if (name === "GameHilite") return hilite.rest;
    if (name === "XBoxGreen") return arrowMats.XBoxGreen;
    if (name === "Cell_Light" || name === "Metal_Chrome") {
      if (!local.has(name)) local.set(name, falloff({ ...(name === "Cell_Light" ? CELL_LIGHT : METAL_CHROME), twoSided: true }));
      return local.get(name)!;
    }
    return mats.get(name, geo, part);
  };

  const named = new Map<string, THREE.Object3D>();
  const meshesOf = new Map<string, THREE.Mesh[]>();
  const words = new Map<string, Word>();
  let title: THREE.Mesh | null = null;
  let titleParent: THREE.Object3D | null = null;
  let titleOrder = 0;
  let order = firstOrder + 10;
  let waver: THREE.Object3D | null = null;
  // Materials only the List's own parts wear, so their fade is theirs.
  const exclusive = new Set<THREE.Material>([hilite.lit, hilite.rest, arrowMats.XBoxGreen, arrowMats.HilightedType]);
  /** A shared material as the List's own: a clone whose uniforms are the
   * original's (the pulses and the level's alpha run on), but for its fade. */
  const ownCopy = (m: THREE.ShaderMaterial): THREE.ShaderMaterial => {
    if (exclusive.has(m)) return m;
    const c = m.clone();
    for (const k of Object.keys(m.uniforms)) if (k !== "fade") c.uniforms[k] = m.uniforms[k]!;
    exclusive.add(c);
    return c;
  };
  const place = (mesh: THREE.Mesh, into: THREE.Object3D, owner: string | undefined, glow = false, listOnly = false) => {
    mesh.renderOrder = order++;
    if (listOnly && !glow) mesh.material = ownCopy(mesh.material as THREE.ShaderMaterial);
    const m = mesh.material as THREE.ShaderMaterial;
    if (!glow) (listOnly ? listMats : faded).add(m);
    into.add(mesh);
    if (owner) meshesOf.set(owner, [...(meshesOf.get(owner) ?? []), mesh]);
  };
  const build = (n: Node, owner?: string, pod?: "A" | "B", listOnly = false): THREE.Object3D => {
    const o = new THREE.Object3D();
    o.matrixAutoUpdate = false;
    o.matrix.copy(nodeMatrix(n));
    if (n.name) { o.name = n.name; named.set(n.name, o); }
    const own = n.name && !n.shape?.hasOwnProperty("body") ? n.name : owner;
    const only = listOnly || (!!n.name && LIST_ONLY.has(n.name));
    const p = n.name === "Group06" ? "B" : n.name === "Group07" ? "A" : pod;
    if (n.waver) waver = o;
    const sh = n.shape;
    if (sh && "geo" in sh) {
      const geo = partGeometry(sh.geo);
      const m = !geo ? null : sh.mat === "EggGlow" && p ? mats.glow(p) : material(sh.mat, geo, sh.geo);
      if (geo && m) place(new THREE.Mesh(geo, m), o, own, sh.mat === "EggGlow", only);
    } else if (sh && "heading" in sh) {
      if (sh.heading) { const w = textMesh("heading", sh.heading, sh.mat, "middle"); if (w) place(w, o, own, false, only); }
      else { titleParent = o; titleOrder = order++; }
    } else if (sh && "body" in sh) {
      // A Body Text node in the data face, its width in node units (kit.ts dataText).
      const w = dataText(sh.body, WORD_COLOUR[sh.mat] ?? sh.mat, sh.justify ?? "begin", sh.width ? sh.width / BODY_CAP : undefined) as Word;
      w.scale.setScalar(BODY_CAP);
      place(w, o, own, false, only);
      if (n.name) words.set(n.name, w);
    }
    for (const k of n.kids ?? []) o.add(build(k, own, p, only));
    return o;
  };
  for (const n of ACCOUNTS_SCENE) group.add(build(n));

  // The highlighted account's emblem in the Live icon's place (Q8, the
  // owner's choice; by eye: the data has no emblem): a disc the icon's
  // radius in its plane, inside the same Waver.
  const emblemMat = mats.icon(null);
  const emblem = new THREE.Mesh(new THREE.CircleGeometry(0.2749, 48).rotateX(-Math.PI / 2), emblemMat);
  emblem.visible = false;
  emblem.renderOrder = meshesOf.get("liveWaver")?.[0]?.renderOrder ?? order;
  listMats.add(emblemMat);
  waver!.add(emblem);
  const pictures = new Map<string, THREE.Texture | null>();

  const setTitle = (s: string) => {
    if (title) {
      titleParent!.remove(title);
      ((title.material as THREE.ShaderMaterial).uniforms.map?.value as THREE.Texture | undefined)?.dispose();
      (title.material as THREE.Material).dispose();
      listMats.delete(title.material as THREE.ShaderMaterial);
      title.geometry.dispose();
      title = null;
    }
    const mesh = textMesh("heading", s.toUpperCase(), "NavType", "begin");
    if (!mesh) return;
    // The title's Text width, 11.5 [data] (default.outline 640): a wider word is squeezed to it.
    mesh.geometry.computeBoundingBox();
    const b = mesh.geometry.boundingBox!;
    if (b.max.x - b.min.x > 11.5) mesh.scale.x = 11.5 / (b.max.x - b.min.x);
    mesh.renderOrder = titleOrder;
    patch(mesh.material as THREE.Material, alpha);
    listMats.add(mesh.material as THREE.ShaderMaterial);
    titleParent!.add(mesh);
    title = mesh;
  };

  let current = model;
  const sel = new ListSelection(model.rows.length);
  sel.preselect(firstRow(model.rows));

  /** UpdateAccountSelectionMenuHilite [data] (x_AccountSelection.xap:43-113):
   * the words, the bars' textures and words' colours, the arrows. */
  const show = () => {
    const bars = sel.bars;
    for (let b = 0; b < BARS; b++) {
      const r = current.rows[sel.top + b];
      const shown = b < bars && !!r;
      const lit = shown && b === sel.bar;
      const barMesh = meshesOf.get(`menubutton_0${b + 1}`)?.[0];
      if (barMesh) { barMesh.visible = shown; barMesh.material = lit ? hilite.lit : hilite.rest; }
      const w = words.get(`word_0${b + 1}`);
      if (w) { w.visible = shown; w.setText(r?.label ?? ""); w.setColour(lit ? "HilightedType" : "NavType"); }
    }
    const a = sel.arrows();
    for (const [name, on, lit] of [["arrow_up", a.up, a.upLit], ["arrow_down", a.down, a.downLit]] as const) {
      named.get(name)!.visible = on;
      const m = meshesOf.get(name)?.[0];
      if (m) m.material = lit ? arrowMats.HilightedType : arrowMats.XBoxGreen;
    }
    // The pod's icon: the highlighted account's emblem once it has one, else the Live icon.
    const r = current.rows[sel.index];
    const t = r?.kind === "account" ? pictures.get(r.key) ?? null : null;
    emblemMat.picture(t);
    emblem.visible = !!t;
    for (const m of meshesOf.get("liveWaver") ?? []) m.visible = !t;
  };

  setTitle(model.title);
  // The field list, drawn after the List's own shapes, hidden until shown.
  const panel = createFieldsPanel({ title: FIELDS_TITLE, fields: FIELD_LABELS.map((label) => ({ label, value: "" })), selected: 0 }, ACCOUNTS_LEVEL.viewpoint, order + 100);
  panel.group.visible = false;
  group.add(panel.group);
  fadeWithLevel(group, alpha);
  for (const m of [hilite.lit, hilite.rest, arrowMats.HilightedType]) { patch(m, alpha); listMats.add(m); }
  show();

  // The state and its crossfade: 0 the List, 1 the field list.
  let state: AccountsState = "list";
  let mix = { from: 0, to: 0, start: 0 };
  const mixAt = (now: number) => mix.from + (mix.to - mix.from) * Math.min(1, Math.max(0, (now - mix.start) / STATE_FADE));
  let lastMix = -1;
  const toState = (s: AccountsState, now: number) => {
    if (s === state) return;
    mix = { from: mixAt(now), to: s === "fields" ? 1 : 0, start: now };
    state = s;
  };
  // Hidden once faded out (the arrows keep the script's own show and hide; their fade covers them).
  const listParts = [...LIST_ONLY].filter((name) => !name.startsWith("arrow_")).map((name) => named.get(name)).filter((o): o is THREE.Object3D => !!o);
  const fieldsView = (values: readonly string[], selected: number): FieldsView =>
    ({ title: FIELDS_TITLE, fields: FIELD_LABELS.map((label, i) => ({ label, value: values[i] ?? "" })), selected: Math.max(0, Math.min(FIELD_LABELS.length, selected)) });

  const podMeshes = (name: string) => { const out: THREE.Mesh[] = []; named.get(name)?.traverse((o) => { if ((o as THREE.Mesh).isMesh) out.push(o as THREE.Mesh); }); return out; };
  const level: Level = { name: "accounts", group, viewpoint: ACCOUNTS_LEVEL.viewpoint, alpha };
  return {
    level,
    get model() { return current; },
    get index() { return sel.index; },
    get top() { return sel.top; },
    get row() { return current.rows[sel.index] ?? null; },
    get state() { return state; },
    get fields() { return panel.view; },
    showFields(now, values, selected) { panel.show(fieldsView(values, selected)); toState("fields", now); },
    setFields(values, selected) { panel.show(fieldsView(values, selected)); },
    showList(now, key) {
      if (key) { const i = current.rows.findIndex((r) => r.key === key); if (i >= 0) sel.preselect(i); }
      show();
      toState("list", now);
    },
    setModel(m) {
      const at = keptRow(current.rows, sel.index, m.rows);
      if (m.title !== current.title) setTitle(m.title);
      current = m;
      sel.resize(m.rows.length);
      if (at !== sel.index) sel.preselect(at);
      show();
    },
    enter(now, key) {
      state = "list";
      mix = { from: 0, to: 0, start: now };
      sel.top = 0;
      sel.bar = 0;
      sel.preselect(firstRow(current.rows, key));
      show();
      loadedAt ??= now;
    },
    act(input, now) {
      if (state === "fields") {
        const v = panel.view, count = v.fields.length;
        switch (input) {
          case "up": case "down": {
            const to = fieldStep(v.selected, input, count);
            if (to === null) return { kind: "none" };
            panel.show({ ...v, selected: to });
            return { kind: "moved" };
          }
          case "back": mats.flash("B", now); return { kind: "back" };
          case "select":
            mats.flash("A", now);
            return v.selected === count ? { kind: "continue" } : { kind: "field", index: v.selected };
          default: return { kind: "none" };
        }
      }
      switch (input) {
        case "up": if (!sel.up()) return { kind: "none" }; show(); return { kind: "moved" };
        case "down": if (!sel.down()) return { kind: "none" }; show(); return { kind: "moved" };
        case "back": mats.flash("B", now); return { kind: "back" };
        case "select": {
          mats.flash("A", now);
          const r = current.rows[sel.index];
          return r ? { kind: "pick", row: r } : { kind: "none" };
        }
        default: return { kind: "none" };
      }
    },
    point(b) {
      if (state === "fields") {
        const v = panel.view;
        if (b < 0 || b > v.fields.length || b === v.selected) return false;
        panel.show({ ...v, selected: b });
        return true;
      }
      if (!sel.point(b)) return false;
      show();
      return true;
    },
    scroll(by) {
      if (state === "fields") return false;
      if (!(by < 0 ? sel.up() : sel.down())) return false;
      show();
      return true;
    },
    picture(key, t) { pictures.set(key, t); show(); },
    targets() {
      const out: { key: string; meshes: THREE.Mesh[] }[] = [];
      if (state === "fields") {
        for (let i = 0; i <= panel.view.fields.length; i++) out.push({ key: `bar:${i}`, meshes: panel.rowMeshes(i) });
        for (let i = 0; i < panel.view.fields.length; i++) out.push({ key: `value:${i}`, meshes: panel.valueMeshes(i) });
      } else {
        for (let b = 0; b < sel.bars; b++) out.push({ key: `bar:${b}`, meshes: meshesOf.get(`menubutton_0${b + 1}`) ?? [] });
        for (const a of ["up", "down"] as const) if (named.get(`arrow_${a}`)!.visible) out.push({ key: a, meshes: meshesOf.get(`arrow_${a}`) ?? [] });
      }
      out.push({ key: "B", meshes: podMeshes("MU_back_pod_outer") }, { key: "A", meshes: podMeshes("MU_select_pod_outer") });
      return out;
    },
    hover: (which) => mats.hover(which),
    advance(now) {
      wall.advance(now);
      mats.advance(now);
      pulseHilites(now);
      if (waver) waver.matrix.makeRotationZ(Math.sin((Math.PI * now * ICON_WAVER.rpm) / 60) * ICON_WAVER.field * 0.5);
      const load = loadedAt === null ? 1 : Math.min(1, Math.max(0, (now - loadedAt) * INLINE_FADE));
      const k = mixAt(now);
      if (load !== content.value || k !== lastMix) {
        content.value = load;
        lastMix = k;
        for (const m of faded) if (m.uniforms.fade) m.uniforms.fade.value = load;
        for (const m of listMats) if (m.uniforms.fade) m.uniforms.fade.value = load * (1 - k);
        for (const m of panel.materials) if (m.uniforms.fade) m.uniforms.fade.value = load * k;
        for (const o of listParts) o.visible = k < 1;
        panel.group.visible = k > 0;
      }
    },
  };
}

/** A model for the dev page and the tests: one kept account. */
export function sampleAccounts(): AccountsModel {
  return { title: "SIGN IN", rows: accountRows([{ xuid: "sample", gamertag: "MasterChief" }], "sample") };
}


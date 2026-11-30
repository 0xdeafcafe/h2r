// The main menu (docs/live/web/xdash/main-menu.md, "The main menu"): the retail scene's
// layout (layout.ts) built from this project's parts and materials, run the
// way the retail script runs it for a four item menu: the selection turns
// the ring of items, swaps the bar and text materials and lights the
// selected pod; the attract flies the menu in. Groups take the retail
// transform (translation, rotation, scale; the scale orientation and centre
// are ignored, as the original's CalcMatrix ignores them), and draw in the
// file's order, nothing writing depth.

import * as THREE from "three";
import { type Group, isShape, MAIN_MENU_SCENE, type V3, type V4 } from "./layout";
import { createMaterials } from "./materials";
import { partGeometry } from "./parts";
import { TYPE_COLOURS, textMesh } from "./text";

/** The scene's five item slots, top to bottom: each one's group, ring pin,
 * glowing selection orb, bar and text materials, and the word the retail
 * menu puts on it. */
export const SLOTS = [
  { group: "theMemoryItem", pin: "Main_memory_ringpin_2", glow: "game_select_pod_inner02", panel: "MemoryPanelMaterial", text: "MemoryTextMaterial", word: "MEMORY" },
  { group: "theMusicItem", pin: "Main_memory_ringpin_3", glow: "game_select_pod_inner", panel: "MusicPanelMaterial", text: "MusicTextMaterial", word: "MUSIC" },
  { group: "theOnlineItem", pin: "Main_Online_ringpin", glow: "game_select_pod_inner04", panel: "OnlinePanelMaterial", text: "OnlineTextMaterial", word: "XONLINE" },
  { group: "theLauncherItem", pin: "Main_memory_ringpin_4", glow: "game_select_pod_inner03", panel: "LauncherPanelMaterial", text: "LauncherTextMaterial", word: "LAUNCHER" },
  { group: "theSettingsItem", pin: "Main_memory_ringpin_5", glow: "game_select_pod_inner05", panel: "SettingsPanelMaterial", text: "SettingsTextMaterial", word: "SETTINGS" },
] as const;

/** The retail script's layouts (the main menu's onLoad and its
 * Update4/5ButtonMainMenu), by item count: which slots show, where each
 * one's ring pin goes, and the ring's turn (radians) that selects it. */
export const LAYOUTS: Record<4 | 5, { slot: number; at: V3; turn: number }[]> = {
  4: [
    { slot: 0, at: [56.830002, 33.290001, 102], turn: -0.25 },
    { slot: 1, at: [62.779999, 13.892, 102], turn: 0 },
    { slot: 2, at: [62.779999, -6.092, 102], turn: 0.25 },
    { slot: 4, at: [57.43, -24.379999, 102], turn: 0.5 },
  ],
  5: [
    { slot: 0, at: [56.830002, 33.3, 102], turn: -0.25 },
    { slot: 1, at: [62.779999, 13.3, 102], turn: 0 },
    { slot: 2, at: [63.779999, -5.7, 102], turn: 0.25 },
    { slot: 3, at: [58.43, -23.7, 102], turn: 0.5 },
    { slot: 4, at: [45.910098, -38.380612, 102], turn: 0.75 },
  ],
};

/** The retail four item menu's words. */
export const RETAIL_WORDS = ["MEMORY", "MUSIC", "XONLINE", "SETTINGS"];

/** What the retail script hides whatever the layout: the orb's cell form
 * and the arms it only shows with that form. */
const HIDDEN = new Set(["Main_pod_backing02", "game_arm01", "game_arm02", "game_arm03", "game_arm04", "game_arm05"]);

/** Each transform's fade (seconds) from the scene file: how long a move the
 * script asks of it takes. */
const FADES: Record<string, number> = {
  Rotating_Large_X: 0.25, theMenuItems: 0.25,
  theMemoryItem: 0.25, theMusicItem: 0.25, theOnlineItem: 0.25, theLauncherItem: 0.25, theSettingsItem: 0.25,
};

/** The attract's two second flight in (the script's MainMenuAttract): where
 * each group starts, as translation and, for the level, rotation. */
export const ATTRACT = {
  fade: 2,
  from: {
    theMainMenuLevel: { t: [0, 0, -400], r: [-1, -5.1, 0, Math.PI] },
    Rotating_Large_X: { t: [-900, 500, 20] },
    ring: { t: [400, 0, -180] },
    main_pod: { t: [-400, 13.4, -300] },
  } as Record<string, { t: V3; r?: V4 }>,
};

export const axisAngle = (r: V4, into = new THREE.Quaternion()) => {
  const axis = new THREE.Vector3(r[0], r[1], r[2]);
  // A zero axis (the script's SetRotation(0,0,0,0)) is no turn.
  return axis.lengthSq() === 0 ? into.identity() : into.setFromAxisAngle(axis.normalize(), r[3]);
};

/** The retail transform: T * R * S. */
export function transformMatrix(g: { t?: V3; r?: V4; s?: number | V3 }): THREE.Matrix4 {
  const s = g.s === undefined ? [1, 1, 1] as const : typeof g.s === "number" ? [g.s, g.s, g.s] as const : g.s;
  return new THREE.Matrix4().compose(
    new THREE.Vector3(...(g.t ?? [0, 0, 0])),
    g.r ? axisAngle(g.r) : new THREE.Quaternion(),
    new THREE.Vector3(...s),
  );
}

/** A move under way: from, to, the clock it started at and how long it takes. */
interface Move<T> { from: T; to: T; start: number; fade: number }

/** A transform the script moves: its stored values and any moves under way. */
class Xform {
  readonly t = new THREE.Vector3();
  readonly q = new THREE.Quaternion();
  readonly s = new THREE.Vector3(1, 1, 1);
  fade = 0;
  private tMove: Move<THREE.Vector3> | null = null;
  private qMove: Move<THREE.Quaternion> | null = null;
  constructor(readonly o: THREE.Object3D) {}
  /** SetTranslation: a move over the fade, or at once when the fade is 0. */
  setTranslation(now: number, to: V3) {
    const v = new THREE.Vector3(...to);
    if (this.fade > 0) this.tMove = { from: this.t.clone(), to: v, start: now, fade: this.fade };
    else { this.tMove = null; this.t.copy(v); }
  }
  /** SetRotation: a slerp over the fade from the current turn, or at once. */
  setRotation(now: number, r: V4) {
    const q = axisAngle(r);
    if (this.fade > 0) this.qMove = { from: this.q.clone(), to: q, start: now, fade: this.fade };
    else { this.qMove = null; this.q.copy(q); }
  }
  get moving() { return this.tMove !== null || this.qMove !== null; }
  advance(now: number) {
    if (this.tMove) {
      const k = Math.min(1, Math.max(0, (now - this.tMove.start) / this.tMove.fade));
      this.t.lerpVectors(this.tMove.from, this.tMove.to, k);
      if (k >= 1) this.tMove = null;
    }
    if (this.qMove) {
      const k = Math.min(1, Math.max(0, (now - this.qMove.start) / this.qMove.fade));
      this.q.slerpQuaternions(this.qMove.from, this.qMove.to, k);
      if (k >= 1) this.qMove = null;
    }
    this.o.matrix.compose(this.t, this.q, this.s);
  }
}

export interface MainMenu {
  readonly group: THREE.Group;
  /** Groups by their scene name. */
  readonly named: ReadonlyMap<string, THREE.Object3D>;
  /** The selected item (0 to 3, top to bottom). */
  readonly selected: number;
  /** Whether the menu takes input (not during the attract). */
  readonly ready: boolean;
  /** Up (-1) or down (+1) the list, as the pad's up and down do. */
  move(now: number, by: -1 | 1): boolean;
  /** Select item `i` (0 at the top), turning straight to it. */
  select(now: number, i: number): void;
  /** Each item's bar meshes, top to bottom (for pointing at them). */
  bars(): THREE.Mesh[][];
  /** The orb's ball, the disc its picture is drawn on. */
  orb(): THREE.Mesh[];
  /** The A button: flashes the select pod. */
  press(now: number): void;
  /** The select pod and its word, to point at. */
  pod(): THREE.Mesh[];
  /** The pointer on the select pod: its glow held lit. */
  hover(on: boolean): void;
  /** Fly the menu in, as it does after boot. */
  attract(now: number): void;
  /** How far each item's other word (`createMainMenu`'s `others`) has
   * crossfaded in over its own: 0 its own, 1 the other. */
  blend(k: number): void;
  advance(now: number): void;
}

/** The menu: its words top to bottom (four or five, in a layout of the
 * retail script's), the first renderOrder to use, the item selected at
 * the start, and for each item another word it can crossfade to (`blend`),
 * where it has one: the room's TV words the escape item PLAY MORE and the
 * site LIFE'S SHORT (web/src/dash/menu.ts, `menuWords`). */
export function createMainMenu(firstOrder: number, words: readonly string[] = RETAIL_WORDS, initial = 1, others: readonly string[] = []): MainMenu {
  const count = words.length === 5 ? 5 : 4;
  if (words.length !== count) throw new Error(`the main menu takes 4 or 5 items, not ${words.length}`);
  const layout = LAYOUTS[count].map((l, i) => ({ ...l, ...SLOTS[l.slot]!, word: words[i]! }));
  const used = new Set(layout.map((l) => l.slot));
  const hidden = new Set([...HIDDEN, ...SLOTS.filter((_, i) => !used.has(i)).map((s) => s.pin)]);
  const wordOf = new Map(layout.map((l) => [l.text as string, l.word]));
  const otherOf = new Map(layout.flatMap((l, i) => (others[i] && others[i] !== l.word ? [[l.text as string, others[i]!] as const] : [])));
  const materials = createMaterials();
  const named = new Map<string, THREE.Object3D>();
  const xforms = new Map<string, Xform>();
  const panels = new Map<string, THREE.Mesh[]>();
  const texts = new Map<string, THREE.Mesh[]>();
  /** The other words' meshes, by the same keys as `texts`. */
  const otherTexts = new Map<string, THREE.Mesh[]>();
  /** How far the other words are in (`blend`). */
  let blended = 0;
  const at = new Map<string, V3>(layout.map((l) => [l.pin as string, l.at]));
  let order = firstOrder;

  const keep = (into: Map<string, THREE.Mesh[]>, key: string, mesh: THREE.Mesh) => {
    const list = into.get(key) ?? [];
    list.push(mesh);
    into.set(key, list);
  };

  const build = (g: Group): THREE.Object3D | null => {
    if (g.hidden || (g.name && hidden.has(g.name))) return null;
    const o = new THREE.Group();
    o.matrixAutoUpdate = false;
    const pin = g.name ? at.get(g.name) : undefined;
    if (g.name) {
      o.name = g.name;
      named.set(g.name, o);
      const x = new Xform(o);
      x.t.set(...(pin ?? g.t ?? [0, 0, 0]));
      if (g.r) axisAngle(g.r, x.q);
      if (g.s !== undefined) typeof g.s === "number" ? x.s.setScalar(g.s) : x.s.set(...g.s);
      x.fade = FADES[g.name] ?? 0;
      xforms.set(g.name, x);
      x.advance(0);
    } else {
      o.matrix.copy(transformMatrix(g));
    }
    for (const k of g.kids ?? []) {
      if (isShape(k) && k.geo.startsWith("text:")) {
        // "text:<font>:<key>"; the A in the select pod is centred.
        const [, font, fileKey] = k.geo.split(":") as [string, string, string];
        const key = (k.matDef && wordOf.get(k.matDef)) ?? fileKey;
        const mesh = textMesh(font.toLowerCase() === "body" ? "body" : "heading", key, k.mat, key === "A" ? "middle" : "begin");
        if (!mesh) continue;
        mesh.renderOrder = order++;
        if (k.matDef) keep(texts, k.matDef, mesh);
        o.add(mesh);
        // The item's other word, in the same place, faded out until `blend`.
        const other = k.matDef ? otherOf.get(k.matDef) : undefined;
        const otherMesh = other ? textMesh(font.toLowerCase() === "body" ? "body" : "heading", other, k.mat, "begin") : null;
        if (otherMesh && k.matDef) {
          otherMesh.renderOrder = order++;
          keep(otherTexts, k.matDef, otherMesh);
          o.add(otherMesh);
        }
      } else if (isShape(k)) {
        const geo = partGeometry(k.geo);
        const mat = materials.get(g.name === "Main_memory_pod03" ? "PodHarness" : k.mat);
        if (!geo || !mat) continue;
        const mesh = new THREE.Mesh(geo, mat);
        mesh.renderOrder = order++;
        mesh.matrixAutoUpdate = false;
        if (k.matDef) keep(panels, k.matDef, mesh);
        o.add(mesh);
      } else {
        const child = build(k);
        if (child) o.add(child);
      }
    }
    return o;
  };

  const group = new THREE.Group();
  group.name = "mainMenu";
  for (const g of MAIN_MENU_SCENE) {
    const o = build(g);
    if (o) group.add(o);
  }

  let selected = initial;
  let attracting: number | null = null;
  const x = (name: string) => xforms.get(name);

  /** Each word's type colour, lit or not, its alpha shared with its other word by `blended`. */
  const paint = () => {
    layout.forEach((it, i) => {
      const [r, g, b, a] = TYPE_COLOURS[i === selected ? "HilightedType" : "NavType"]!.map((v) => v / 255) as [number, number, number, number];
      const has = otherTexts.has(it.text);
      const set = (list: THREE.Mesh[] | undefined, share: number) => {
        for (const m of list ?? []) ((m.material as THREE.ShaderMaterial).uniforms.colour!.value as THREE.Vector4).set(r, g, b, a * share);
      };
      set(texts.get(it.text), has ? 1 - blended : 1);
      set(otherTexts.get(it.text), blended);
    });
  };
  // The script's Update4ButtonMainMenu and Update5ButtonMainMenu.
  const update = (now: number) => {
    const item = layout[selected]!;
    layout.forEach((it, i) => {
      const on = i === selected;
      const glow = named.get(it.glow);
      if (glow) glow.visible = on;
      const panel = materials.get(on ? "GameHilite" : "FlatSurfaces2sided");
      for (const m of panels.get(it.panel) ?? []) if (panel) m.material = panel;
    });
    paint();
    x("Rotating_Large_X")?.setRotation(now, [0, 0, 1, item.turn]);
    x("theMenuItems")?.setRotation(now, [0, 0, 1, item.turn]);
    for (const it of layout) x(it.group)?.setRotation(now, [0, 1, 0, item.turn]);
  };
  update(0);
  for (const xf of xforms.values()) xf.advance(1);

  return {
    group,
    named,
    get selected() { return selected; },
    get ready() { return attracting === null; },
    move(now, by) {
      if (attracting !== null) return false;
      const next = selected + by;
      if (next < 0 || next >= layout.length) return false;
      selected = next;
      update(now);
      return true;
    },
    select(now, i) {
      if (attracting !== null || i === selected || i < 0 || i >= layout.length) return;
      selected = i;
      update(now);
    },
    bars: () => layout.map((it) => panels.get(it.panel) ?? []),
    orb() {
      const out: THREE.Mesh[] = [];
      named.get("Main_pod_backing01")?.traverse((o) => { if (o instanceof THREE.Mesh) out.push(o); });
      return out;
    },
    press(now) {
      if (attracting === null) materials.flash(now);
    },
    pod() {
      const out: THREE.Mesh[] = [];
      for (const n of ["Main_select_pod_outer", "Main_select_text_select"]) named.get(n)?.traverse((o) => { if (o instanceof THREE.Mesh) out.push(o); });
      return out;
    },
    hover: (on) => materials.hover(on),
    blend(k) {
      const next = Math.min(1, Math.max(0, k));
      if (next === blended) return;
      blended = next;
      paint();
    },
    attract(now) {
      const select = named.get("select");
      if (select) select.visible = false;
      // At once to the start, then over two seconds to where the file has them.
      const ends = new Map<string, { t: V3; r?: V4 }>();
      for (const [name, from] of Object.entries(ATTRACT.from)) {
        const xf = x(name);
        if (!xf) continue;
        ends.set(name, { t: [xf.t.x, xf.t.y, xf.t.z], r: from.r ? [0, 0, 0, 0] : undefined });
        xf.fade = 0;
        xf.setTranslation(now, from.t);
        if (from.r) xf.setRotation(now, from.r);
        xf.fade = ATTRACT.fade;
      }
      for (const [name, end] of ends) {
        const xf = x(name)!;
        xf.setTranslation(now, end.t);
        if (end.r) xf.setRotation(now, end.r);
      }
      attracting = now;
    },
    advance(now) {
      materials.advance(now);
      for (const xf of xforms.values()) xf.advance(now);
      // The script's behaviour: once the level stops, show the select pod,
      // take input and set the large X's fade back for the selection.
      if (attracting !== null && !x("theMainMenuLevel")?.moving) {
        attracting = null;
        const select = named.get("select");
        if (select) select.visible = true;
        for (const name of Object.keys(ATTRACT.from)) {
          const xf = x(name);
          if (xf) xf.fade = FADES[name] ?? 0;
        }
      }
    },
  };
}

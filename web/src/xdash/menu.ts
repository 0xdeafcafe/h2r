// The main menu (docs/live/web/xdash.md, "The main menu"): the retail scene's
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

/** The four items, top to bottom: the script's index for each, where it
 * puts each one's ring pin for a four item menu, the turn of the ring
 * (radians) that selects it, and the names of its glowing selection orb,
 * bar and text materials. */
export const ITEMS = [
  { index: 0, pin: "Main_memory_ringpin_2", at: [56.830002, 33.290001, 102], turn: -0.25, glow: "game_select_pod_inner02", panel: "MemoryPanelMaterial", text: "MemoryTextMaterial" },
  { index: 1, pin: "Main_memory_ringpin_3", at: [62.779999, 13.892, 102], turn: 0, glow: "game_select_pod_inner", panel: "MusicPanelMaterial", text: "MusicTextMaterial" },
  { index: 2, pin: "Main_Online_ringpin", at: [62.779999, -6.092, 102], turn: 0.25, glow: "game_select_pod_inner04", panel: "OnlinePanelMaterial", text: "OnlineTextMaterial" },
  { index: 4, pin: "Main_memory_ringpin_5", at: [57.43, -24.379999, 102], turn: 0.5, glow: "game_select_pod_inner05", panel: "SettingsPanelMaterial", text: "SettingsTextMaterial" },
] as const;

/** The item groups the script turns about their own y with the ring. */
const ITEM_GROUPS = ["theMemoryItem", "theMusicItem", "theOnlineItem", "theSettingsItem"];

/** What the retail script hides: the fifth item, the orb's cell form and the
 * arms it only shows with that form. */
const HIDDEN = new Set(["Main_memory_ringpin_4", "Main_pod_backing02", "game_arm01", "game_arm02", "game_arm03", "game_arm04", "game_arm05"]);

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

const axisAngle = (r: V4, into = new THREE.Quaternion()) => {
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
  /** The A button: flashes the select pod. */
  press(now: number): void;
  /** Fly the menu in, as it does after boot. */
  attract(now: number): void;
  advance(now: number): void;
}

export function createMainMenu(firstOrder: number, initial = 1): MainMenu {
  const materials = createMaterials();
  const named = new Map<string, THREE.Object3D>();
  const xforms = new Map<string, Xform>();
  const panels = new Map<string, THREE.Mesh[]>();
  const texts = new Map<string, THREE.Mesh[]>();
  const at = new Map<string, V3>(ITEMS.map((item) => [item.pin, item.at]));
  let order = firstOrder;

  const keep = (into: Map<string, THREE.Mesh[]>, key: string, mesh: THREE.Mesh) => {
    const list = into.get(key) ?? [];
    list.push(mesh);
    into.set(key, list);
  };

  const build = (g: Group): THREE.Object3D | null => {
    if (g.hidden || (g.name && HIDDEN.has(g.name))) return null;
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
        const [, font, key] = k.geo.split(":") as [string, string, string];
        const mesh = textMesh(font.toLowerCase() === "body" ? "body" : "heading", key, k.mat, key === "A" ? "middle" : "begin");
        if (!mesh) continue;
        mesh.renderOrder = order++;
        if (k.matDef) keep(texts, k.matDef, mesh);
        o.add(mesh);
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

  // The script's Update4ButtonMainMenu.
  const update = (now: number) => {
    const item = ITEMS[selected]!;
    ITEMS.forEach((it, i) => {
      const on = i === selected;
      const glow = named.get(it.glow);
      if (glow) glow.visible = on;
      const panel = materials.get(on ? "GameHilite" : "FlatSurfaces2sided");
      for (const m of panels.get(it.panel) ?? []) if (panel) m.material = panel;
      const rgba = TYPE_COLOURS[on ? "HilightedType" : "NavType"]!;
      for (const m of texts.get(it.text) ?? []) {
        ((m.material as THREE.ShaderMaterial).uniforms.colour!.value as THREE.Vector4).set(...rgba.map((v) => v / 255) as [number, number, number, number]);
      }
    });
    x("Rotating_Large_X")?.setRotation(now, [0, 0, 1, item.turn]);
    x("theMenuItems")?.setRotation(now, [0, 0, 1, item.turn]);
    for (const name of ITEM_GROUPS) x(name)?.setRotation(now, [0, 1, 0, item.turn]);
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
      if (next < 0 || next >= ITEMS.length) return false;
      selected = next;
      update(now);
      return true;
    },
    press(now) {
      if (attracting === null) materials.flash(now);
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

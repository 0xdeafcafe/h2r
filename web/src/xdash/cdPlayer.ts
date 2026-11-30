// The Audio CD player as a level (docs/live/web/xdash/cd-player.md): retail's
// theMusicPlayMenu in play mode (cdPlayerLayout.ts), which the room's TV
// flies to while Halo 2 installs. Its words are a view's (`set`): the disc's
// title, the step count, a row per step with its time, the lit row, the
// whole install's share on the knob and as a percentage. The cover art sits
// where the visualizer draws, inside the orb's glass (`cover`). B BACK is
// live; the transport row and A SELECT are shown greyed and do nothing (the
// owner's answer on sheet 1). The parts are numbers (cdPlayerParts.ts); no
// retail mesh ships (THIRD_PARTIES.md).

import * as THREE from "three";
import { CD_MASKS, CD_PLAYER_LEVEL, CD_PLAYER_SCENE, type CdNode, knobX, ROW_MATERIAL, TRACK_LINES, trackLineZ, VISIBLE_ROWS } from "./cdPlayerLayout";
import { createFilesMaterials } from "./filesMaterials";
import { dataText } from "./kit";
import { fadeWithLevel, type Level, patch } from "./level";
import { nodeMatrix } from "./message";
import { partGeometry } from "./parts";
import { BODY_CAP, textMesh } from "./text";
import { createWall } from "./wall";

/** A row of the list: its words (the number and name, or the lit step's
 * detail) and its time. */
export interface CdRow { words: string; time: string }

/** What the player shows: the disc's title (TitleText), the count
 * (TrackCountText), up to nine rows, the row the cursor is on (-1 for none),
 * the knob's place p (0..1) and the time box's words (MusicTimeText). */
export interface CdView {
  title: string;
  count: string;
  rows: readonly CdRow[];
  lit: number;
  p: number;
  time: string;
}

/** The view before anything is set: no title, no rows, the knob at 0. */
export const EMPTY_CD_VIEW: CdView = { title: "", count: "", rows: [], lit: -1, p: 0, time: "" };

/** The greyed parts' share of their own alpha: the transport row and A
 * SELECT, shown but inert [by-eye]. */
export const INERT = 0.35;

/** The subtrees drawn greyed. */
const INERT_NODES = new Set(["select1", "play_buttons"]);

export type CdInput = "up" | "down" | "left" | "right" | "select" | "back" | "none";
export type CdOutcome = { kind: "none" } | { kind: "back" };

export interface CdPlayerScreen {
  readonly level: Level;
  readonly view: CdView;
  /** Show `v`: the words, the lit row and the knob. */
  set(v: CdView): void;
  /** The picture in the orb (the disc's cover), or none for the dark disc. */
  cover(t: THREE.Texture | null): void;
  /** B goes back; everything else does nothing (the transport is inert). */
  act(input: CdInput, now: number): CdOutcome;
  /** The meshes to point at: `B` only (A is inert). */
  targets(): { key: string; meshes: THREE.Mesh[] }[];
  hover(which: "A" | "B" | null): void;
  advance(now: number): void;
}

const LINES_VERT = /* glsl */ `
  varying vec3 vLocal;
  void main() {
    vLocal = position;
    gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
  }
`;

// PanelBacking_04 under tracklist_lines: the colour everywhere but on the
// eight lines, which are clear (the backing behind shows through). Each
// line's alpha is 0 at its centre and its colour's 0.5 at half its width
// from it (TRACK_LINES' width is at half the texture's peak).
const LINES_FRAG = /* glsl */ `
  uniform vec4 colour;
  uniform float rows[${TRACK_LINES.rows.length}];
  uniform float width;
  uniform float fade;
  varying vec3 vLocal;
  void main() {
    float a = 1.0;
    for (int i = 0; i < ${TRACK_LINES.rows.length}; i++) a = min(a, smoothstep(0.0, width, abs(vLocal.z - rows[i])));
    gl_FragColor = vec4(colour.rgb, colour.a * a * fade);
  }
`;

/** PanelBacking_04 (14,46,7,255; materials_retail.inl:155) under the track
 * list's lines [data]. */
function linesMaterial(): THREE.ShaderMaterial {
  const lines = TRACK_LINES.rows.map((_, i) => trackLineZ(i));
  return new THREE.ShaderMaterial({
    uniforms: {
      colour: { value: new THREE.Vector4(14 / 255, 46 / 255, 7 / 255, 1) },
      rows: { value: lines.map((l) => l.z) },
      width: { value: lines[0]!.width },
      fade: { value: 1 },
    },
    vertexShader: LINES_VERT,
    fragmentShader: LINES_FRAG,
    transparent: true,
    depthWrite: false,
    side: THREE.DoubleSide,
  });
}

type Word = THREE.Mesh & { setText(s: string): void; setColour(name: string): void };

/** The CD player, its draw order from `firstOrder`. */
export function createCdPlayerScreen(firstOrder = 7000): CdPlayerScreen {
  const alpha = { value: 0 };
  const group = new THREE.Group();
  group.name = "cdPlayerLevel";
  const wall = createWall(CD_PLAYER_LEVEL.shell);
  group.add(wall.group);
  for (const m of [...wall.group.children] as THREE.Mesh[]) m.renderOrder += firstOrder;
  const mats = createFilesMaterials(CD_MASKS);
  const lines = linesMaterial();
  const equalizer = mats.icon(null);
  const material = (name: string, geo: THREE.BufferGeometry, part: string): THREE.Material | null =>
    name === "PanelBacking_04" ? lines : name === "equalizer" ? equalizer : mats.get(name, geo, part);
  const named = new Map<string, THREE.Object3D>();
  /** The words the view fills, by their retail DEF. */
  const words = new Map<string, (s: string) => void>();
  const rowWords: Word[] = [], rowTimes: Word[] = [];
  /** The greyed meshes, given materials of their own at INERT. */
  const inert: THREE.Mesh[] = [];
  let order = firstOrder + 10;

  const fit = (mesh: THREE.Mesh, width: number) => {
    mesh.geometry.computeBoundingBox();
    const b = mesh.geometry.boundingBox!;
    const w = b.max.x - b.min.x;
    if (w > width) mesh.scale.x = width / w;
  };

  const build = (n: CdNode, pod?: "A" | "B", grey = false): THREE.Object3D => {
    const o = new THREE.Object3D();
    o.matrixAutoUpdate = false;
    o.matrix.copy(nodeMatrix(n));
    if (n.name) { o.name = n.name; named.set(n.name, o); }
    const p = n.name === "back1" ? "B" : n.name === "select1" ? "A" : pod;
    const g = grey || (n.name !== undefined && INERT_NODES.has(n.name));
    const sh = n.shape;
    let mesh: THREE.Mesh | null = null;
    if (sh && "geo" in sh) {
      const geo = partGeometry(sh.geo);
      const m = !geo ? null : sh.mat === "EggGlow" && p ? mats.glow(p) : material(sh.mat, geo, sh.geo);
      if (geo && m) mesh = new THREE.Mesh(geo, m);
    } else if (sh && sh.font === "heading") {
      const at = order++;
      if (sh.def) {
        // A heading the view fills: made again for each new word.
        let made: THREE.Mesh | null = null;
        words.set(sh.def, (s) => {
          if (made) { o.remove(made); (made.material as THREE.ShaderMaterial).uniforms.map?.value?.dispose(); made.geometry.dispose(); made = null; }
          made = s ? textMesh("heading", s.toUpperCase(), sh.mat, sh.justify ?? "begin") : null;
          if (!made) return;
          if (sh.width) fit(made, Math.abs(sh.width));
          made.renderOrder = at;
          patch(made.material as THREE.Material, alpha);
          o.add(made);
        });
      } else mesh = textMesh("heading", sh.text, sh.mat, sh.justify ?? "begin");
    } else if (sh) {
      const w = dataText(sh.def ? "" : sh.text, sh.mat, sh.justify ?? "begin", sh.width ? Math.abs(sh.width) / BODY_CAP : undefined) as Word;
      w.scale.setScalar(BODY_CAP);
      mesh = w;
      if (sh.def) {
        words.set(sh.def, (s) => w.setText(s));
        const row = /^Track(Name|Num)(\d)$/.exec(sh.def);
        if (row) (row[1] === "Name" ? rowWords : rowTimes)[Number(row[2]) - 1] = w;
      }
    }
    if (mesh) {
      mesh.renderOrder = order++;
      if (g && sh && !("geo" in sh && sh.mat === "EggGlow")) inert.push(mesh);
      o.add(mesh);
    }
    for (const k of n.kids ?? []) o.add(build(k, p, g));
    return o;
  };
  for (const n of CD_PLAYER_SCENE) group.add(build(n));
  // The greyed parts at INERT: a word's material is its own (and repaints
  // itself when the face loads), a part's is shared, so it gets a copy.
  for (const m of inert) {
    const own = m instanceof THREE.Mesh && "setText" in m ? (m.material as THREE.ShaderMaterial) : (m.material as THREE.ShaderMaterial).clone();
    own.uniforms.fade!.value = INERT;
    m.material = own;
  }
  fadeWithLevel(group, alpha);

  const knob = named.get("MU_L3_timeslider")!;
  const podMeshes = (name: string) => { const out: THREE.Mesh[] = []; named.get(name)?.traverse((o) => { if ((o as THREE.Mesh).isMesh) out.push(o as THREE.Mesh); }); return out; };
  const level: Level = { name: "cd", group, viewpoint: CD_PLAYER_LEVEL.viewpoint, alpha };
  let view: CdView = EMPTY_CD_VIEW;
  const show = (v: CdView) => {
    view = v;
    words.get("TitleText")?.(v.title);
    words.get("TrackCountText")?.(v.count);
    words.get("MusicTimeText")?.(v.time);
    for (let i = 0; i < VISIBLE_ROWS; i++) {
      const r = v.rows[i];
      const colour = i === v.lit ? ROW_MATERIAL.lit : ROW_MATERIAL.rest;
      rowWords[i]?.setText(r?.words ?? "");
      rowTimes[i]?.setText(r?.time ?? "");
      rowWords[i]?.setColour(colour);
      rowTimes[i]?.setColour(colour);
    }
    knob.matrix.elements[12] = knobX(v.p);
  };
  show(view);
  return {
    level,
    get view() { return view; },
    set: show,
    cover(t) { equalizer.picture(t); },
    act(input, now) {
      if (input !== "back") return { kind: "none" };
      mats.flash("B", now);
      return { kind: "back" };
    },
    targets: () => [{ key: "B", meshes: podMeshes("MU_back_pod_outer") }],
    hover: (which) => mats.hover(which === "B" ? "B" : null),
    advance(now) {
      wall.advance(now);
      mats.advance(now);
    },
  };
}

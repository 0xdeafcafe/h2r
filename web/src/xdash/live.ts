// The ACCOUNT screen (docs/live/web/xdash/account.md): the
// retail Live Today level (LiveToday.xap's theLiveToday level over
// livetoday.xip, the 5960 dashboard's signed-in Xbox Live page) with the
// account's words in it. A level of its own at Live Today's place, with its
// viewpoint and shell: the panel and its chrome, the header band (the logo's
// pocket reads LIVE), the gamertag and date, four menu bars, the message of
// the day, three status lines with their icons, and the B and A pods.
// FRIENDS and MESSAGES are states of the same level (the owner's decision
// K): the bars hold any number of rows, scrolling with the List's arrows,
// each with a mark at its end; the pocket names the state; the status lines
// hide on a single friend's or message's state.

import * as THREE from "three";
import { ListSelection } from "./accounts";
import { STATE_FADE } from "./stateFade";
import { falloff, type Falloff, MATERIALS } from "./falloff";
import { bodyText, measureData } from "./kit";
import { type Group, isShape } from "./layout";
import { fadeWithLevel, type Level } from "./level";
import { LIVE_SCENE } from "./liveLayout";
import { liveTexture, type LiveTextureName } from "./liveTextures";
import { HOVER, modulate } from "./materials";
import { transformMatrix } from "./menu";
import { partGeometry } from "./parts";
import type { Viewpoint } from "./scene";
import { BODY_CAP, type Justify, layoutBody, LINE_DROP, textMesh, TYPE_COLOURS } from "./text";
import { createWall, type Shell, WALL } from "./wall";

/** The retail Live Today level: its viewpoint and its shell. */
export const LIVE_LEVEL = {
  /** theLiveTodayViewpoint [data] (LiveToday.xap:334-340). */
  viewpoint: {
    position: [102.5, 3.965, -215.8],
    orientation: [-0.01971, -0.9998, 0.001194, -0.1211],
    fov: 0.622,
  } satisfies Viewpoint,
  /** The shell: scale 12.1811 at (100.6, 5.085, -223.1), swaying with
   * theLiveTodayWaver (rpm 0.75) [data] (LiveToday.xap:174-185, 342-349). */
  shell: { ...WALL, scale: 12.1811, centre: [100.6, 5.085, -223.1] } satisfies Shell,
} as const;

/** The LIVE word in the header's pocket: world place and scale (by-eye,
 * see createLiveScreen). `letters` is the most the pocket holds at that
 * scale: FRIENDS fits it on the render; MESSAGES at 0.36 ends at the
 * pocket's slope, so a longer word shrinks to seven letters' width (the
 * Heading face is monospaced) [by-eye limit, friends sheet 4 tile 4]. */
export const LIVE_WORD = { at: [97.85, 6.0, -226.45] as [number, number, number], scale: 0.36, letters: 7 } as const;

/** The pocket word's scale: LIVE_WORD's, shrunk so a word past
 * `LIVE_WORD.letters` letters keeps their width. */
export function pocketScale(word: string): number {
  return LIVE_WORD.scale * Math.min(1, LIVE_WORD.letters / Math.max(1, word.length));
}

/** A row's mark at its bar's far end: the friend panel's own icon for it
 * [data] (the panel pairs Icon_01 with invitations, Icon_02 with friends
 * online, Icon_03 with friend requests, LiveToday.xap:67-77; the owner's
 * decision F2). */
export type LiveMark = "invite" | "online" | "request";
export const MARK_ICON: Record<LiveMark, string> = { invite: "Icon_01", online: "Icon_02", request: "Icon_03" };

/** A state change on the level (ACCOUNT, FRIENDS, a friend, MESSAGES, a
 * message): the old words fade out as the new fade in over 0.25 s, with no
 * flight [by-eye]: the List's own state change (accounts.ts STATE_FADE, as
 * SIGNED IN), since no retail scene has these states. The bars' highlight
 * moves at once, as a texture swap does. */
export const LIVE_STATE_FADE = STATE_FADE;

/** The message area's lines [derived]: message_Text_01's height, 8.5 node
 * units [data] (the outline's 646-650), over LINE_DROP. */
export const MESSAGE_LINES = Math.floor(8.5 / LINE_DROP);
/** Its wrap width, 10.5 node units [data] (the node's width, WORDS below). */
export const MESSAGE_WIDTH = 10.5;

/** The lines of `text` the message area shows from line `top` (wrapped at
 * MESSAGE_WIDTH, MESSAGE_LINES of them), and how many lines it has in all.
 * With `cut`, a text longer than the area ends its last line in "…" (a
 * list's row; the owner's decision Q7); otherwise the caller scrolls `top`.
 * `measure` is a string's width in cap heights (kit.ts measureData). */
export function messageWindow(text: string, o: { top?: number; cut?: boolean }, measure: (s: string) => number = measureData): { text: string; lines: number; top: number } {
  const all = layoutBody(text, MESSAGE_WIDTH, measure).map((l) => l.text);
  const top = Math.max(0, Math.min(o.top ?? 0, all.length - MESSAGE_LINES));
  const shown = all.slice(top, top + MESSAGE_LINES);
  if (o.cut && all.length > MESSAGE_LINES) {
    const max = MESSAGE_WIDTH / BODY_CAP;
    const last = [...shown[shown.length - 1]!];
    while (last.length && measure(last.join("").trimEnd() + "…") > max) last.pop();
    shown[shown.length - 1] = last.join("").trimEnd() + "…";
  }
  return { text: shown.join("\n"), lines: all.length, top };
}

/** A row of the level's list: its word and its mark. */
export interface LiveRow { word: string; mark?: LiveMark | null }

/** Where the arrows and marks sit (the measurements in
 * docs/live/web/notes/2026-12-01-live-list.md).
 * - The arrows sit where the account List puts its own: on the top and
 *   bottom bars, inside their far end [derived from the List's data,
 *   accountselection.xip: arrow_up spans x 129.023..129.648 on menubutton_01,
 *   x 118.778..130.470, y 0.477..1.737]. In bar heights (the List's 1.26,
 *   Live's 0.412): the arrow is `arrowScale` 0.262 (the List's 0.8005 ×
 *   0.412 / 1.26), its right edge `arrowInset` 0.652 bar heights in from the
 *   bar's far end, its centre `upDy` 0.057 below the top bar's centre and
 *   `downDy` 0.096 above the bottom bar's. The far end is the straight bars'
 *   least outer end, x 101.172 (Highlight_07) [derived], so both arrows
 *   share one column clear of Highlight_06's slant.
 * - `markGap`: the marks' column ends this far left of the arrows' column
 *   [by-eye], so a mark and an arrow on one bar never touch. The column's
 *   centre leaves room for the widest icon, Icon_01, 0.46 across [derived].
 * - Arrows and marks sit at their bar's own centre y (the bar's mesh box)
 *   [derived], never at the word's node, whose y differ from bar to bar.
 * - z: −226.6, the icons' and words' own plane [data] (the Icon_0N nodes). */
export const LIVE_LIST = {
  barEnd: 101.172, barHeight: 0.412, arrowScale: 0.262, arrowInset: 0.652, upDy: 0.057, downDy: 0.096,
  markGap: 0.04, markHalf: 0.23, z: -226.6,
} as const;
/** The arrows' right edge and the marks' column centre [derived from LIVE_LIST]. */
export const ARROW_RIGHT = LIVE_LIST.barEnd - LIVE_LIST.arrowInset * LIVE_LIST.barHeight;
const ARROW_WIDTH = 0.204; // the as_arrow_* outline (0.78 across) × 0.262 [derived]
export const MARK_X = ARROW_RIGHT - ARROW_WIDTH - LIVE_LIST.markGap - LIVE_LIST.markHalf;

/** The menu's bars and words, top to bottom [data]: UpdateLiveTodayMenuHilite
 * (LiveToday.xap:31-63) pairs text_menu_01 with Highlight_06, _02 with _05,
 * _03 with _07 and _04 with _08. */
export const LIVE_MENU = [
  { bar: "Highlight_06", word: "text_menu_01" },
  { bar: "Highlight_05", word: "text_menu_02" },
  { bar: "Highlight_07", word: "text_menu_03" },
  { bar: "Highlight_08", word: "text_menu_04" },
] as const;

/** The status lines top to bottom, each with its icon [data]: the file's
 * Text_FRIENDS_01 / _02 / _03 sit beside Icon_01 / Icon_02 / Icon_03 (y 3.09,
 * 2.55 + 0.3 drop, 2.21) as UpdateFriendPanel fills them (LiveToday.xap:67-77). */
export const LIVE_STATUS = ["Text_FRIENDS_01", "Text_FRIENDS_02", "Text_FRIENDS_03"] as const;

/** The words' Text nodes [data]: justification and wrap width (node units). */
const WORDS: Record<string, { justify: Justify; width?: number }> = {
  text_gamertag: { justify: "end" },
  Text_DATE: { justify: "end" },
  message_Text_01: { justify: "begin", width: 10.5 },
};

/** The falloffs this scene draws [data] (materials_retail.inl:115-117 and
 * the shared table). */
const FALLOFFS: Record<string, Falloff> = {
  Tubes: MATERIALS.tubes,
  "CellEgg/Parts": MATERIALS.egg,
  FlatSurfaces: MATERIALS.flat,
  "dark green panels falloff": MATERIALS.darkPanels,
  "grill grey": { side: [32, 32, 32, 0], front: [64, 64, 64, 255] },
  grey: { side: [71, 83, 69, 0], front: [86, 100, 82, 255] },
};

/** The pod part that lights while the pointer is on its pod: the outer
 * shell, whose material retail swaps to EggGlow on the A press [data]
 * (LiveToday.xap:360-361, OnADown sets S_Lang_select_pod_outer01's material
 * to EggGlow); B's twin, S_Lang_select_pod_outer02, the same [derived: the
 * pods are one build, outline 259-472; retail's OnBDown swaps nothing]. The
 * glow is held at HOVER (materials.ts, by-eye), as on the other screens. */
export const POD_GLOW = { A: "S_Lang_select_pod_outer01", B: "S_Lang_select_pod_outer02" } as const;

/** MK_SOLID colours [data] (materials_retail.inl:86, 164). orangeEggGlow is
 * textured (Pulse1) in 5960 and untraced in Theseus; drawn solid. */
const SOLIDS: Record<string, readonly [number, number, number, number]> = {
  "dark green panels": [9, 41, 0, 255],
  orangeEggGlow: [254, 255, 188, 255],
};

/** MK_MODULATE materials and the texture each draws [data]
 * (materials_retail.inl:158-163; the scene's texture urls). */
const MODULATED: Record<string, LiveTextureName> = {
  button: "button",
  highlight: "highlight",
  LiveChrome: "LiveChrome",
  footer: "footer",
  "live header": "Live_header",
};

const SOLID_FRAG = /* glsl */ `
  uniform vec4 colour;
  uniform float fade;
  void main() { gl_FragColor = vec4(colour.rgb, colour.a * fade); }
`;
const SOLID_VERT = /* glsl */ `void main() { gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0); }`;

export interface LiveScreen {
  readonly level: Level;
  /** The four menu words, top to bottom ("" leaves a bar empty), no marks. */
  setMenu(words: readonly string[]): void;
  /** The list's rows, any number: four bars show at a time and scroll with
   * the List's arrows; a bar past the rows hides with its word; each row's
   * mark sits at its bar's end. The highlight goes to row `selected`
   * (scrolled as the List's preselect), or keeps its row's place. */
  setRows(rows: readonly LiveRow[], selected?: number): void;
  /** Light row `i` (highlight texture, HilightedType word), scrolled into
   * view as the List's preselect; the rest unlit. */
  select(i: number): void;
  /** The highlighted row. */
  readonly selected: number;
  /** The top row shown. */
  readonly top: number;
  /** Up or down a row, scrolling at the shown bars' ends; false at the
   * list's ends (no wrap; a move's sound plays only on true) [data]
   * (LiveToday.xap:430-456; the List's OnMoveUp / OnMoveDown). */
  up(): boolean;
  down(): boolean;
  /** The arrows shown, and which is lit, by the List's rule. */
  arrows(): { up: boolean; down: boolean; upLit: boolean; downLit: boolean };
  /** The word in the header's pocket: LIVE on ACCOUNT, the state's name
   * on FRIENDS and MESSAGES (the owner's decision F1). */
  setPocket(word: string): void;
  /** The friend panel (the three status lines and their icons) on or off:
   * off on a single friend's or message's state. */
  showStatus(on: boolean): void;
  setGamertag(s: string): void;
  setDate(s: string): void;
  /** The message area's words (the message of the day), wrapped at 10.5. */
  setMessage(s: string): void;
  /** A longer text in the message area: the lines from `top` (scrolled), or
   * cut with "…" (`cut`); says how many lines it has and the top shown. */
  setMessageWindow(s: string, o: { top?: number; cut?: boolean }): { lines: number; top: number };
  /** The three status lines' words. */
  setStatus(lines: readonly [string, string, string]): void;
  /** Each menu bar's meshes, top to bottom (for boxes on the picture). */
  bars(): THREE.Mesh[][];
  /** The arrows' meshes while shown (for boxes on the picture). */
  arrowMeshes(): { up: THREE.Mesh[]; down: THREE.Mesh[] };
  /** The B and A pods' meshes. */
  pods(): { A: THREE.Mesh[]; B: THREE.Mesh[] };
  /** The pointer on the A or B pod (null for neither): its outer shell
   * (POD_GLOW) draws EggGlow at HOVER in place of CellEgg/Parts. */
  hover(which: "A" | "B" | null): void;
  /** Change the state at the clock: the words `change` sets (rows, pocket,
   * message, status lines) crossfade from the old over LIVE_STATE_FADE; a
   * change during a crossfade ends the old one at once. */
  crossfade(now: number, change: () => void): void;
  /** Whether a crossfade is under way. */
  readonly fading: boolean;
  /** The pointer on bar `b` (0 at the top): the highlight moves there;
   * false when it was there already or the bar is hidden. */
  point(b: number): boolean;
  /** A row up (-1) or down (+1) from an arrow's click or the wheel. */
  scroll(by: -1 | 1): boolean;
  /** The page's buttons' targets: `bar:0..3` for the bars shown, `up` and
   * `down` for the arrows shown, `A` and `B` for the pods. */
  targets(): { key: string; meshes: THREE.Mesh[] }[];
  advance(seconds: number): void;
}

export function createLiveScreen(firstOrder = 3000): LiveScreen {
  const alpha = { value: 0 };
  const group = new THREE.Group();
  group.name = "liveLevel";
  const wall = createWall(LIVE_LEVEL.shell);
  group.add(wall.group);
  for (const m of [...wall.group.children] as THREE.Mesh[]) m.renderOrder += firstOrder;

  // The state crossfade: the words replaced during `crossfade` fade out
  // (`out`) as their replacements fade in (`in`), by each mesh's `fade`.
  let crossing = false;
  let fade: { start: number; out: THREE.Object3D[]; in: THREE.Object3D[] } | null = null;
  const setFade = (o: THREE.Object3D, k: number) => o.traverse((x) => {
    const u = ((x as THREE.Mesh).material as THREE.ShaderMaterial | undefined)?.uniforms?.fade;
    if ((x as THREE.Mesh).isMesh && u) u.value = k;
  });
  /** A word node or mark gone from the level, with what it alone holds:
   * each word paints its own canvas texture and material (kit.ts
   * `dataText`), so a node left undisposed holds GPU memory, and refilling
   * the words on every data change ran the context out (WebGL context
   * lost, the level's text gone). A mark shares its icon's geometry. */
  const drop = (o: THREE.Object3D) => {
    o.removeFromParent();
    o.traverse((x) => {
      const mesh = x as THREE.Mesh;
      if (!mesh.isMesh) return;
      if (!o.userData.sharedGeometry) mesh.geometry.dispose();
      for (const m of Array.isArray(mesh.material) ? mesh.material : [mesh.material]) {
        ((m as THREE.ShaderMaterial).uniforms?.map?.value as THREE.Texture | null | undefined)?.dispose();
        m.dispose();
      }
    });
  };
  const endFade = () => {
    if (!fade) return;
    for (const o of fade.out) drop(o);
    for (const o of fade.in) setFade(o, 1);
    fade = null;
  };
  /** A word node's end: kept to fade out during a crossfade, else gone. */
  const retire = (o: THREE.Object3D | null | undefined) => {
    if (!o) return;
    if (crossing && fade) fade.out.push(o); else drop(o);
  };
  /** A word node's start: faded in during a crossfade. */
  const born = (o: THREE.Object3D) => {
    if (crossing && fade) { fade.in.push(o); setFade(o, 0); }
  };

  const made = new Map<string, THREE.Material | null>();
  const material = (name: string, lit?: boolean): THREE.Material | null => {
    const key = `${name}${lit === undefined ? "" : lit ? "+" : "-"}`;
    if (made.has(key)) return made.get(key)!;
    let m: THREE.Material | null = null;
    const f = FALLOFFS[name];
    const s = SOLIDS[name];
    const t = MODULATED[name];
    if (f) m = falloff({ ...f, twoSided: true });
    else if (s) m = new THREE.ShaderMaterial({ uniforms: { colour: { value: new THREE.Vector4(...s.map((v) => v / 255)) }, fade: { value: 1 } }, vertexShader: SOLID_VERT, fragmentShader: SOLID_FRAG, transparent: true, depthWrite: false, side: THREE.DoubleSide });
    else if (t) m = modulate(liveTexture(lit === undefined ? t : lit ? "highlight" : "button"));
    else if (TYPE_COLOURS[name]) m = new THREE.ShaderMaterial({ uniforms: { colour: { value: new THREE.Vector4(...TYPE_COLOURS[name]!.map((v) => v / 255)) }, fade: { value: 1 } }, vertexShader: SOLID_VERT, fragmentShader: SOLID_FRAG, transparent: true, depthWrite: false, side: THREE.DoubleSide });
    made.set(key, m);
    return m;
  };

  // Draw order is node order (ShapeRender): one rising renderOrder.
  let order = firstOrder + 100;
  const named = new Map<string, THREE.Object3D>();
  const meshesOf = new Map<string, THREE.Mesh[]>();
  const holders = new Map<string, { o: THREE.Object3D; mat: string; order: number; node?: THREE.Object3D }>();
  const barNames = new Set<string>(LIVE_MENU.map((m) => m.bar));

  const build = (g: Group, owner?: string): THREE.Object3D | null => {
    if (g.hidden) return null;
    const o = new THREE.Object3D();
    o.matrixAutoUpdate = false;
    o.matrix.copy(transformMatrix(g));
    if (g.name) { o.name = g.name; named.set(g.name, o); }
    const top = g.name && (g.name.startsWith("text_") || g.name.startsWith("Text_") || g.name === "message_Text_01" || barNames.has(g.name) || g.name === "select" || g.name === "back") ? g.name : owner;
    for (const k of g.kids ?? []) {
      if (!isShape(k)) { const c = build(k, top); if (c) o.add(c); continue; }
      if (k.geo.startsWith("text:")) {
        // "text:<face>:<word>[:<justify>]", the Text node's own justify
        // (begin when the node names none) [data].
        const [, font, word, justify = "begin"] = k.geo.split(":") as [string, string, string, Justify?];
        if (word && font === "body") {
          // The Body face in the data face, as the filled words are (BODY_CAP):
          // the stroked body glyphs cover only SELECT's letters.
          const node = bodyText(word, k.mat, { justify });
          const at = order++;
          node.traverse((x) => { if ((x as THREE.Mesh).isMesh) (x as THREE.Mesh).renderOrder = at; });
          o.add(node);
          continue;
        }
        if (word) {
          const mesh = textMesh("heading", word, k.mat, justify);
          if (mesh) { mesh.renderOrder = order++; o.add(mesh); }
          continue;
        }
        // A word the screen fills: an empty holder in the node's place.
        if (top) holders.set(top, { o, mat: k.mat, order: order++ });
        continue;
      }
      const geo = partGeometry(k.geo);
      const isBar = top !== undefined && barNames.has(top);
      const m = geo ? material(k.mat, isBar ? top === LIVE_MENU[0].bar : undefined) : null;
      if (!geo || !m) continue;
      const mesh = new THREE.Mesh(geo, m);
      mesh.renderOrder = order++;
      o.add(mesh);
      if (top) meshesOf.set(top, [...(meshesOf.get(top) ?? []), mesh]);
    }
    return o;
  };
  group.add(build(LIVE_SCENE)!);

  // The header band's pocket, where retail draws the XBOX LIVE logo (a
  // picture, which doesn't ship): a word in the Heading face, OrangeNavType,
  // LIVE unless a state names itself. by-eye: the logo has no Text node; its
  // place and size are set to the logo's on the data render (the owner's
  // decision, sheet 3).
  const pocketOrder = order++;
  let pocket: THREE.Mesh | null = null;
  const setPocket = (word: string) => {
    retire(pocket);
    pocket = textMesh("heading", word, "OrangeNavType", "begin");
    if (!pocket) return;
    pocket.name = "pocketWord";
    pocket.position.set(...LIVE_WORD.at);
    pocket.scale.setScalar(pocketScale(word));
    pocket.renderOrder = pocketOrder;
    group.add(pocket);
    fadeWithLevel(pocket, alpha);
    born(pocket);
  };
  setPocket("LIVE");

  // Each bar's centre y, from its meshes' box [derived].
  group.updateMatrixWorld(true);
  const barY = LIVE_MENU.map(({ bar }) => {
    const o = named.get(bar);
    return o ? new THREE.Box3().setFromObject(o).getCenter(new THREE.Vector3()).y : 0;
  });

  // The marks: a clone of the friend panel's icon at the bar's end, its own
  // scale and turn [data], its place LIVE_LIST's; NavType, HilightedType on
  // the lit bar (as the bar's word turns HilightedType) [by-eye pairing].
  const markOrder = order++;
  const marks: (THREE.Object3D | null)[] = [null, null, null, null];
  const setMark = (i: number, mark: LiveMark | null | undefined, lit: boolean) => {
    retire(marks[i]);
    marks[i] = null;
    const src = mark ? named.get(MARK_ICON[mark]) : undefined;
    if (!src) return;
    const c = src.clone(true);
    c.name = `mark_${i + 1}`;
    c.userData.sharedGeometry = true;
    c.visible = true;
    c.matrixAutoUpdate = false;
    c.matrix.copy(src.matrixWorld);
    c.matrix.elements[12] = MARK_X;
    c.matrix.elements[13] = barY[i]!;
    c.matrix.elements[14] = LIVE_LIST.z;
    // Its own material, so its fade is its own (a crossfade).
    const m = material(lit ? "HilightedType" : "NavType")!.clone();
    c.traverse((k) => { const mesh = k as THREE.Mesh; if (mesh.isMesh) { mesh.material = m; mesh.renderOrder = markOrder; } });
    group.add(c);
    fadeWithLevel(c, alpha);
    born(c);
    marks[i] = c;
  };

  // The arrows: the List's meshes and turns [data] (accounts.ts arrow_up,
  // arrow_down), XBoxGreen, HilightedType when their bar is lit [data]
  // (AS.xap:95-112), placed as LIVE_LIST says.
  const arrowOrder = order++;
  const arrowOf = (up: boolean) => {
    const geo = partGeometry(up ? "as_arrow_up" : "as_arrow_down");
    const mesh = new THREE.Mesh(geo ?? undefined, material("XBoxGreen")!);
    mesh.name = up ? "arrow_up" : "arrow_down";
    mesh.matrixAutoUpdate = false;
    mesh.matrix.copy(transformMatrix({
      t: [0, 0, LIVE_LIST.z],
      r: up ? [1, 0.001438, 0.001438, -1.571] : [0.001016, -0.7071, 0.7071, -3.144],
      s: LIVE_LIST.arrowScale,
    }));
    // Placed by its box: right edge at ARROW_RIGHT, centre off its bar's.
    const b = new THREE.Box3();
    if (geo) { const g = geo.clone().applyMatrix4(mesh.matrix); g.computeBoundingBox(); b.copy(g.boundingBox!); g.dispose(); }
    const y = up ? barY[0]! - LIVE_LIST.upDy * LIVE_LIST.barHeight : barY[3]! + LIVE_LIST.downDy * LIVE_LIST.barHeight;
    mesh.matrix.elements[12] = ARROW_RIGHT - b.max.x;
    mesh.matrix.elements[13] = y - (b.min.y + b.max.y) / 2;
    mesh.renderOrder = arrowOrder;
    mesh.visible = false;
    group.add(mesh);
    return mesh;
  };
  const arrowMesh = { up: arrowOf(true), down: arrowOf(false) };

  const fill = (name: string, s: string, colour?: string) => {
    const h = holders.get(name);
    if (!h) return;
    retire(h.node);
    const w = WORDS[name];
    const node = bodyText(s, colour ?? h.mat, { justify: w?.justify ?? "begin", width: w?.width });
    node.traverse((x) => { if ((x as THREE.Mesh).isMesh) (x as THREE.Mesh).renderOrder = h.order; });
    h.o.add(node);
    h.node = node;
    fadeWithLevel(node, alpha);
    born(node);
  };

  // The list: its rows, the List's highlight and scroll (ListSelection), and
  // whether a bar past the rows hides (setRows) or stays empty (setMenu).
  let rows: LiveRow[] = [{ word: "" }, { word: "" }, { word: "" }, { word: "" }];
  const list = new ListSelection(4);
  const paintMenu = () => {
    const a = list.arrows();
    LIVE_MENU.forEach(({ bar, word }, i) => {
      const row = rows[list.top + i];
      const shown = i < list.bars;
      for (const n of [bar, word]) { const o = named.get(n); if (o) o.visible = shown; }
      const lit = shown && i === list.bar;
      for (const mesh of meshesOf.get(bar) ?? []) mesh.material = material("button", lit)!;
      // HilightedType lit, OrangeNavType otherwise [data] (LiveToday.xap:40-63).
      fill(word, shown ? row?.word ?? "" : "", lit ? "HilightedType" : "OrangeNavType");
      setMark(i, shown ? row?.mark : null, lit);
    });
    arrowMesh.up.visible = a.up;
    arrowMesh.down.visible = a.down;
    arrowMesh.up.material = material(a.upLit ? "HilightedType" : "XBoxGreen")!;
    arrowMesh.down.material = material(a.downLit ? "HilightedType" : "XBoxGreen")!;
    fadeWithLevel(group, alpha);
  };
  const setList = (next: LiveRow[], selected?: number) => {
    const key = rows[list.index]?.word;
    rows = next;
    list.length = rows.length;
    let at = selected ?? rows.findIndex((r) => r.word === key);
    if (at < 0) at = Math.min(list.index, rows.length - 1);
    list.top = 0;
    list.bar = 0;
    if (rows.length > 0) list.preselect(at);
    paintMenu();
  };

  // The pods' hover glow: EggGlow, one each, its fade held at HOVER.
  const glowOf = () => { const m = falloff({ ...MATERIALS.eggGlow, twoSided: true }); m.uniforms.fade!.value = HOVER; return m; };
  const glow = { A: glowOf(), B: glowOf() };

  fadeWithLevel(group, alpha);
  const level: Level = { name: "account", group, viewpoint: LIVE_LEVEL.viewpoint, alpha };

  return {
    level,
    setMenu(words) { setList([0, 1, 2, 3].map((i) => ({ word: words[i] ?? "" })), list.index); },
    setRows(next, selected) { setList([...next], selected); },
    select(i) { if (rows.length > 0) { list.preselect(i); paintMenu(); } },
    get selected() { return list.index; },
    get top() { return list.top; },
    up() { const moved = list.up(); if (moved) paintMenu(); return moved; },
    down() { const moved = list.down(); if (moved) paintMenu(); return moved; },
    arrows: () => list.arrows(),
    setPocket,
    showStatus(on) {
      for (const n of [...LIVE_STATUS, ...Object.values(MARK_ICON)]) { const o = named.get(n); if (o) o.visible = on; }
    },
    arrowMeshes: () => ({ up: arrowMesh.up.visible ? [arrowMesh.up] : [], down: arrowMesh.down.visible ? [arrowMesh.down] : [] }),
    setGamertag: (s) => fill("text_gamertag", s),
    setDate: (s) => fill("Text_DATE", s),
    setMessage: (s) => fill("message_Text_01", s),
    setMessageWindow(s, o) { const w = messageWindow(s, o); fill("message_Text_01", w.text); return { lines: w.lines, top: w.top }; },
    setStatus: (lines) => LIVE_STATUS.forEach((n, i) => fill(n, lines[i] ?? "")),
    bars: () => LIVE_MENU.map(({ bar }) => meshesOf.get(bar) ?? []),
    pods: () => ({ A: meshesOf.get("select") ?? [], B: meshesOf.get("back") ?? [] }),
    hover(which) {
      for (const k of ["A", "B"] as const) {
        const o = named.get(POD_GLOW[k]);
        if (!o) continue;
        const m = which === k ? glow[k] : material("CellEgg/Parts")!;
        o.traverse((x) => { if ((x as THREE.Mesh).isMesh) (x as THREE.Mesh).material = m; });
        fadeWithLevel(o, alpha);
      }
    },
    crossfade(now, change) {
      endFade();
      fade = { start: now, out: [], in: [] };
      crossing = true;
      try { change(); } finally { crossing = false; }
      if (!fade.out.length && !fade.in.length) fade = null;
    },
    get fading() { return fade !== null; },
    point(b) { if (!list.point(b)) return false; paintMenu(); return true; },
    scroll(by) { const moved = by < 0 ? list.up() : list.down(); if (moved) paintMenu(); return moved; },
    targets() {
      const out: { key: string; meshes: THREE.Mesh[] }[] = [];
      LIVE_MENU.forEach(({ bar }, b) => { if (b < list.bars) out.push({ key: `bar:${b}`, meshes: meshesOf.get(bar) ?? [] }); });
      if (arrowMesh.up.visible) out.push({ key: "up", meshes: [arrowMesh.up] });
      if (arrowMesh.down.visible) out.push({ key: "down", meshes: [arrowMesh.down] });
      out.push({ key: "B", meshes: meshesOf.get("back") ?? [] }, { key: "A", meshes: meshesOf.get("select") ?? [] });
      return out;
    },
    advance(seconds) {
      wall.advance(seconds);
      if (fade) {
        const k = Math.min(1, Math.max(0, (seconds - fade.start) / LIVE_STATE_FADE));
        if (k >= 1) endFade();
        else { for (const o of fade.out) setFade(o, 1 - k); for (const o of fade.in) setFade(o, k); }
      }
    },
  };
}

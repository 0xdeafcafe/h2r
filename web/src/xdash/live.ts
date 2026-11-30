// The ACCOUNT screen (docs/live/web/xdash.md, "The ACCOUNT screen"): the
// retail Live Today level (LiveToday.xap's theLiveToday level over
// livetoday.xip, the 5960 dashboard's signed-in Xbox Live page) with the
// account's words in it. A level of its own at Live Today's place, with its
// viewpoint and shell: the panel and its chrome, the header band (the logo's
// pocket reads LIVE), the gamertag and date, four menu bars, the message of
// the day, three status lines with their icons, and the B and A pods.

import * as THREE from "three";
import { falloff, type Falloff, MATERIALS } from "./falloff";
import { bodyText } from "./kit";
import { type Group, isShape } from "./layout";
import { fadeWithLevel, type Level } from "./level";
import { LIVE_SCENE } from "./liveLayout";
import { liveTexture, type LiveTextureName } from "./liveTextures";
import { modulate } from "./materials";
import { transformMatrix } from "./menu";
import { partGeometry } from "./parts";
import type { Viewpoint } from "./scene";
import { type Justify, textMesh, TYPE_COLOURS } from "./text";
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
 * see createLiveScreen). */
export const LIVE_WORD = { at: [97.85, 6.0, -226.45] as [number, number, number], scale: 0.36 } as const;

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
  /** The four menu words, top to bottom ("" leaves a bar empty). */
  setMenu(words: readonly string[]): void;
  /** Light bar `i` (highlight texture, HilightedType word); the rest unlit. */
  select(i: number): void;
  readonly selected: number;
  setGamertag(s: string): void;
  setDate(s: string): void;
  /** The message area's words (the message of the day), wrapped at 10.5. */
  setMessage(s: string): void;
  /** The three status lines' words. */
  setStatus(lines: readonly [string, string, string]): void;
  /** Each menu bar's meshes, top to bottom (for boxes on the picture). */
  bars(): THREE.Mesh[][];
  /** The B and A pods' meshes. */
  pods(): { A: THREE.Mesh[]; B: THREE.Mesh[] };
  advance(seconds: number): void;
}

export function createLiveScreen(firstOrder = 3000): LiveScreen {
  const alpha = { value: 0 };
  const group = new THREE.Group();
  group.name = "liveLevel";
  const wall = createWall(LIVE_LEVEL.shell);
  group.add(wall.group);
  for (const m of [...wall.group.children] as THREE.Mesh[]) m.renderOrder += firstOrder;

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
  // picture, which doesn't ship): the word LIVE in the Heading face,
  // OrangeNavType. by-eye: the logo has no Text node; its place and size are
  // set to the logo's on the data render (the owner's decision, sheet 3).
  const live = textMesh("heading", "LIVE", "OrangeNavType", "begin");
  if (live) {
    live.position.set(...LIVE_WORD.at);
    live.scale.setScalar(LIVE_WORD.scale);
    live.renderOrder = order++;
    group.add(live);
  }

  const fill = (name: string, s: string, colour?: string) => {
    const h = holders.get(name);
    if (!h) return;
    h.node?.removeFromParent();
    const w = WORDS[name];
    const node = bodyText(s, colour ?? h.mat, { justify: w?.justify ?? "begin", width: w?.width });
    node.traverse((x) => { if ((x as THREE.Mesh).isMesh) (x as THREE.Mesh).renderOrder = h.order; });
    h.o.add(node);
    h.node = node;
    fadeWithLevel(node, alpha);
  };

  let menu: string[] = ["", "", "", ""];
  let selected = 0;
  const paintMenu = () => {
    LIVE_MENU.forEach(({ bar, word }, i) => {
      const lit = i === selected;
      for (const mesh of meshesOf.get(bar) ?? []) mesh.material = material("button", lit)!;
      // HilightedType lit, OrangeNavType otherwise [data] (LiveToday.xap:40-63).
      fill(word, menu[i] ?? "", lit ? "HilightedType" : "OrangeNavType");
    });
    fadeWithLevel(group, alpha);
  };

  fadeWithLevel(group, alpha);
  const level: Level = { name: "account", group, viewpoint: LIVE_LEVEL.viewpoint, alpha };

  return {
    level,
    setMenu(words) { menu = [0, 1, 2, 3].map((i) => words[i] ?? ""); paintMenu(); },
    select(i) { selected = Math.max(0, Math.min(3, i)); paintMenu(); },
    get selected() { return selected; },
    setGamertag: (s) => fill("text_gamertag", s),
    setDate: (s) => fill("Text_DATE", s),
    setMessage: (s) => fill("message_Text_01", s),
    setStatus: (lines) => LIVE_STATUS.forEach((n, i) => fill(n, lines[i] ?? "")),
    bars: () => LIVE_MENU.map(({ bar }) => meshesOf.get(bar) ?? []),
    pods: () => ({ A: meshesOf.get("select") ?? [], B: meshesOf.get("back") ?? [] }),
    advance(seconds) { wall.advance(seconds); },
  };
}

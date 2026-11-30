// The sub-screens' kit (its data face: docs/live/web/xdash/type.md, "The type"): the pieces the
// menus behind the main menu are built from: glass panels with a dark
// backing, list bars that light when selected, tubes, pods holding a
// picture, the A and B prompt pods, and words (the heading face, and a data
// face for names and numbers). The colours and formulas are the retail
// materials table's (falloff.ts, materials.ts); the shapes are this
// project's own, sized against the retail captures.
//
// A screen is laid out on its "picture": a plane in front of its level's
// viewpoint, in the pixels of the original's 640 x 480 frame (x right, y
// down, from the top left), so that a piece's place reads straight off a
// capture. `z` is towards the eye, in the same pixels.

import * as THREE from "three";
import { falloff, type Falloff, MATERIALS, type Rgba } from "./falloff";
import { gameHilite, pulseHilites, FLASH } from "./materials";
import { PARTS } from "./parts";
import { patch } from "./level";
import type { Viewpoint } from "./scene";
import { BODY_CAP, type BodyLine, CAP, type Face, type Justify, layoutBody, TYPE_COLOURS, textMesh } from "./text";

/** The original's frame, the picture's pixels. */
export const PICTURE = { w: 640, h: 480 } as const;
/** The projection's aspect (scene.ts ASPECT): a pixel is this much wider than tall on the plane. */
const ASPECT = 1.5;

type P2 = readonly [number, number];
type P3 = readonly [number, number, number];

/** The plane a screen is laid out on: a group at the viewpoint whose local
 * units are the picture's pixels at `depth` scene units in front of the eye
 * (y flipped, so a piece's own y runs up: use `at`). */
export function pictureRig(vp: Viewpoint, depth: number): THREE.Group {
  const rig = new THREE.Group();
  rig.name = "picture";
  rig.position.set(...vp.position);
  const [x, y, z, angle] = vp.orientation;
  rig.quaternion.setFromAxisAngle(new THREE.Vector3(x, y, z).normalize(), angle);
  const plane = new THREE.Group();
  // One pixel of the frame's height at this depth, and of its width under
  // the fixed 1.5 aspect.
  const k = (2 * depth * Math.tan(vp.fov / 2)) / PICTURE.h;
  const kx = (k * PICTURE.h * ASPECT) / PICTURE.w;
  plane.position.set(-(PICTURE.w / 2) * kx, (PICTURE.h / 2) * k, -depth);
  plane.scale.set(kx, k, k);
  plane.name = "pixels";
  rig.add(plane);
  return rig;
}

/** A point on the picture (px, py down) as the plane's local coordinates. */
export const at = (px: number, py: number, pz = 0) => new THREE.Vector3(px, -py, pz);

/** An outline with cut corners: a box from (x0, y0) to (x1, y1), each corner
 * cut by its own size (top left, top right, bottom right, bottom left). */
export function cutBox(x0: number, y0: number, x1: number, y1: number, cut: readonly [number, number, number, number]): P2[] {
  const [tl, tr, br, bl] = cut;
  const out: P2[] = [];
  const push = (x: number, y: number) => out.push([x, y]);
  if (tl) { push(x0, y0 + tl); push(x0 + tl, y0); } else push(x0, y0);
  if (tr) { push(x1 - tr, y0); push(x1, y0 + tr); } else push(x1, y0);
  if (br) { push(x1, y1 - br); push(x1 - br, y1); } else push(x1, y1);
  if (bl) { push(x0 + bl, y1); push(x0, y1 - bl); } else push(x0, y1);
  return out;
}

/** The kit's materials, by retail name, and the pulses and flashes that run them. */
export interface KitMaterials {
  get(name: string): THREE.ShaderMaterial;
  /** GameHilite with GameHilite_01, on the mesh's UVs. */
  hilite(): THREE.ShaderMaterial;
  /** A solid colour (the table's MK_SOLID and MK_BACKING kinds). */
  solid(rgba: Rgba): THREE.ShaderMaterial;
  /** A falloff of the table's. */
  falloff(f: Falloff): THREE.ShaderMaterial;
  /** The press glow of the A or B pod (EggGlow), clear at rest. */
  glow(which: "A" | "B"): THREE.ShaderMaterial;
  /** Light an A or B pod's glow, fading out over FLASH seconds. */
  flash(which: "A" | "B", seconds: number): void;
  advance(seconds: number): void;
}

const FALLOFFS: Record<string, Falloff> = {
  FlatSurfaces: MATERIALS.flat,
  FlatSurfaces2sided: { ...MATERIALS.flat, twoSided: true },
  FlatSurfacesSelected: MATERIALS.flatSelected,
  DarkSurfaces: MATERIALS.darkSurfaces,
  MemoryHeader: MATERIALS.memoryHeader,
  MemoryHeaderHilite: MATERIALS.memoryHeaderHilite,
  Tubes: MATERIALS.tubes,
  "CellEgg/Parts": MATERIALS.egg,
  "FlatSrfc/PodParts": MATERIALS.podParts,
  MenuCell: MATERIALS.menuCell,
};

const SOLID_FRAG = /* glsl */ `
  uniform vec4 colour;
  uniform float fade;
  void main() { gl_FragColor = vec4(colour.rgb, colour.a * fade); }
`;
const PLAIN_VERT = /* glsl */ `
  varying vec3 vLocal;
  varying vec2 vUv;
  void main() {
    vLocal = position;
    vUv = uv;
    gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
  }
`;
const v4 = (c: Rgba) => new THREE.Vector4(c[0] / 255, c[1] / 255, c[2] / 255, c[3] / 255);

export function createKitMaterials(): KitMaterials {
  const made = new Map<string, THREE.ShaderMaterial>();
  const clear = () => { const m = falloff(MATERIALS.eggGlow); m.uniforms.fade!.value = 0; return m; };
  const glows = { A: { m: clear(), at: -Infinity }, B: { m: clear(), at: -Infinity } };
  const api: KitMaterials = {
    get(name) {
      const hit = made.get(name);
      if (hit) return hit;
      const f = FALLOFFS[name];
      if (!f) throw new Error(`the kit has no material ${name}`);
      const m = falloff(f);
      made.set(name, m);
      return m;
    },
    falloff: (f) => falloff(f),
    hilite: () => gameHilite(),
    solid(rgba) {
      return new THREE.ShaderMaterial({
        uniforms: { colour: { value: v4(rgba) }, fade: { value: 1 } },
        vertexShader: PLAIN_VERT, fragmentShader: SOLID_FRAG, transparent: true, depthWrite: false, side: THREE.DoubleSide,
      });
    },
    glow: (which) => glows[which].m,
    flash(which, seconds) { glows[which].at = seconds; },
    advance(seconds) {
      pulseHilites(seconds);
      for (const g of Object.values(glows)) g.m.uniforms.fade!.value = Math.max(0, 1 - (seconds - g.at) / FLASH);
    },
  };
  return api;
}

/** Builds pieces onto a picture plane in draw order: each mesh drawn after
 * the ones before it (nothing writes depth). */
export class Builder {
  order: number;
  /** `alpha` is the level's effect alpha (level.ts), given to every material. */
  constructor(readonly into: THREE.Object3D, readonly mats: KitMaterials, firstOrder: number, readonly alpha: THREE.IUniform<number>) {
    this.order = firstOrder;
  }

  add(geo: THREE.BufferGeometry, mat: THREE.Material, parent: THREE.Object3D = this.into): THREE.Mesh {
    const mesh = new THREE.Mesh(geo, mat);
    mesh.renderOrder = this.order++;
    patch(mat, this.alpha);
    parent.add(mesh);
    return mesh;
  }

  /** A glass plate: the outline (picture pixels) extruded `depth` towards
   * the eye from `z`, its rim catching the falloff's bright side colour,
   * over a dark backing (null for none). */
  panel(outline: P2[], o: { z?: number; depth?: number; mat?: string; backing?: Rgba | null; parent?: THREE.Object3D } = {}): THREE.Mesh {
    const z = o.z ?? 0, depth = o.depth ?? 3;
    const shape = new THREE.Shape(outline.map(([x, y]) => new THREE.Vector2(x, -y)));
    if (o.backing !== null) {
      // The retail panels' dark glass: PanelBacking-like, a solid colour.
      const back = new THREE.ShapeGeometry(shape).translate(0, 0, z - 0.01);
      this.add(back, this.mats.solid(o.backing ?? PANEL_BACKING), o.parent);
    }
    const bevel = Math.min(depth * 0.4, 1.2);
    const geo = new THREE.ExtrudeGeometry(shape, {
      depth: Math.max(0.01, depth - 2 * bevel), bevelEnabled: true, bevelThickness: bevel, bevelSize: bevel, bevelOffset: -bevel, bevelSegments: 2, curveSegments: 8,
    }).translate(0, 0, z + bevel);
    return this.add(geo, this.mats.get(o.mat ?? "FlatSurfaces"), o.parent);
  }

  /** A list bar: a cut box in `rest` (MemoryHeader), `chosen`
   * (MemoryHeaderHilite: selected where the focus isn't) or lit (GameHilite,
   * pulsing: selected where the focus is). */
  bar(x0: number, y0: number, x1: number, y1: number, o: { cut?: readonly [number, number, number, number]; rest?: string; chosen?: string; z?: number; parent?: THREE.Object3D } = {}): Bar {
    const outline = cutBox(x0, y0, x1, y1, o.cut ?? [0, 6, 0, 0]);
    const mesh = this.panel(outline, { z: o.z, depth: 2, mat: o.rest ?? "MemoryHeader", backing: null, parent: o.parent });
    const looks: Record<BarState, THREE.Material> = {
      rest: mesh.material as THREE.Material,
      chosen: this.mats.get(o.chosen ?? "MemoryHeaderHilite"),
      lit: this.mats.hilite(),
    };
    // The texture spans the bar's extent: u along it, v down it (the
    // plane's y runs up, so the bar spans -y1 to -y0).
    const pos = mesh.geometry.attributes.position!;
    const uv = new Float32Array(pos.count * 2);
    for (let i = 0; i < pos.count; i++) {
      uv[i * 2] = (pos.getX(i) - x0) / (x1 - x0);
      uv[i * 2 + 1] = (-y0 - pos.getY(i)) / (y1 - y0);
    }
    mesh.geometry.setAttribute("uv", new THREE.Float32BufferAttribute(uv, 2));
    for (const m of Object.values(looks)) patch(m, this.alpha);
    let state: BarState = "rest";
    return {
      mesh,
      get state() { return state; },
      light: (s) => { state = s; mesh.material = looks[s]; },
    };
  }

  /** A tube through points on the picture (z towards the eye). */
  tube(points: P3[], radius: number, parent?: THREE.Object3D): THREE.Mesh {
    const curve = new THREE.CatmullRomCurve3(points.map(([x, y, z]) => at(x, y, z)));
    return this.add(new THREE.TubeGeometry(curve, points.length * 10, radius, 8, false), this.mats.get("Tubes"), parent);
  }

  /** A pod: the retail socket's lathe (parts.ts socketOuter and socketInner)
   * facing the eye, `r` pixels round, holding a picture disc. */
  pod(cx: number, cy: number, r: number, parent: THREE.Object3D = this.into, fallback?: string): Pod {
    const g = new THREE.Group();
    g.position.copy(at(cx, cy));
    parent.add(g);
    const outer = PARTS.socketOuter!, inner = PARTS.socketInner!;
    const lathe = (p: typeof outer) => new THREE.LatheGeometry((p as { profile: P2[] }).profile.map(([pr, h]) => new THREE.Vector2(pr, h)), 24);
    // The socket's widest radius is 16.54: scale it to r, its axis towards the eye.
    const s = r / 16.54;
    for (const [part, mat] of [[outer, "MenuCell"], [inner, "CellEgg/Parts"]] as const) {
      const m = this.add(lathe(part).rotateX(Math.PI / 2).scale(s, s, s * 0.35), this.mats.get(mat), g);
      m.position.z = -6 * s;
    }
    const discR = r * (9.13 / 16.54);
    const disc = new THREE.CircleGeometry(discR, 48);
    const picMat = pictureMaterial();
    const pic = this.add(disc, picMat, g);
    pic.position.z = 1;
    // The glass over it: a flattened sphere in the egg's falloff.
    const glass = this.add(new THREE.SphereGeometry(discR, 32, 16).scale(1, 1, 0.35), this.mats.get("CellEgg/Parts"), g);
    glass.position.z = 1.2;
    // Without a picture, a word in the heading face stands in (the retail
    // shows the Xbox mark for a title without an icon).
    const word = fallback ? this.text("heading", fallback, { x: 0, y: 0, cap: discR * 0.55, colour: "NavType", justify: "middle", parent: g, middleY: true }) : null;
    if (word) word.position.z = 2;
    return {
      group: g,
      picture(t) {
        picMat.uniforms.map!.value = t;
        picMat.uniforms.has!.value = t ? 1 : 0;
        if (word) word.visible = !t;
      },
    };
  }

  /** An A or B pod (the main menu's select pod: an inner and an outer egg
   * and the press glow, radii 10.54, 11.55 and 11.53), `r` pixels round,
   * its letter and a caption beside it. */
  prompt(which: "A" | "B", cx: number, cy: number, r: number, caption: string, parent: THREE.Object3D = this.into): THREE.Group {
    const g = new THREE.Group();
    g.position.copy(at(cx, cy));
    parent.add(g);
    const k = r / 11.55;
    // The Memory screen's pods read as filled discs: Material #1335 of the
    // retail table (76, 162, 0, 200) under the eggs, chosen by eye.
    this.add(new THREE.CircleGeometry(10.54 * k, 32), this.mats.solid(PROMPT_FILL), g);
    for (const [rad, mat] of [[10.54, this.mats.get("CellEgg/Parts")], [11.55, this.mats.get("CellEgg/Parts")], [11.53, this.mats.glow(which)]] as const) {
      this.add(new THREE.SphereGeometry(rad * k, 32, 16).scale(1, 1, 0.6), mat, g);
    }
    // The letter: the select pod's A is 15 node units of heading type in a
    // pod of 11.55, a cap height of CAP.heading * 15 / 11.55 of the radius.
    const letter = this.text("heading", which, { x: 0, y: 0, cap: (CAP.heading * 15 / 11.55) * r, colour: "HilightedType", justify: "middle", parent: g, middleY: true });
    letter.position.z = r * 0.7;
    this.text("body", caption, { x: r * 1.2, y: r * 0.3, cap: r * 0.55, colour: "XBoxGreen", parent: g, data: true });
    return g;
  }

  /** Words on the picture: `heading` in the blocky face (text.ts), else the
   * data face; `cap` is the cap height in pixels, (x, y) the baseline's start
   * (or middle, or end, by `justify`). */
  text(face: Face, words: string, o: { x: number; y: number; cap: number; colour: string; justify?: Justify; parent?: THREE.Object3D; data?: boolean; maxWidth?: number; middleY?: boolean }): THREE.Mesh {
    const parent = o.parent ?? this.into;
    const mesh = face === "heading" && !o.data
      ? textMesh("heading", words.toUpperCase(), o.colour, o.justify ?? "begin")!
      : dataText(words, o.colour, o.justify ?? "begin", o.maxWidth ? o.maxWidth / o.cap : undefined);
    const unit = face === "heading" && !o.data ? CAP.heading : 1;
    mesh.scale.setScalar(o.cap / unit);
    mesh.position.copy(at(o.x, o.y - (o.middleY ? -o.cap / 2 : 0), 0.5));
    mesh.renderOrder = this.order++;
    patch(mesh.material as THREE.Material, this.alpha);
    parent.add(mesh);
    return mesh;
  }
}

export type BarState = "rest" | "chosen" | "lit";
export interface Bar { mesh: THREE.Mesh; readonly state: BarState; light(state: BarState): void }
export interface Pod { group: THREE.Group; picture(t: THREE.Texture | null): void }

/** The panels' glass: PanelBacking_04's colour of the retail table (14, 46,
 * 7) at an alpha set by eye against the Memory screen's capture, where the
 * wall shows through the panels. */
export const PANEL_BACKING: Rgba = [14, 46, 7, 150];
/** The A and B pods' fill: Material #1335 (76, 162, 0, 200), by eye. */
export const PROMPT_FILL: Rgba = [76, 162, 0, 200];

// A picture on a disc: drawn as is (the table's icon kind), its edge softened.
const PICTURE_FRAG = /* glsl */ `
  uniform sampler2D map;
  uniform float has;
  uniform float fade;
  varying vec2 vUv;
  void main() {
    float d = length(vUv * 2.0 - 1.0);
    float edge = 1.0 - smoothstep(0.92, 1.0, d);
    vec4 c = has > 0.5 ? texture2D(map, vUv) : vec4(4.0 / 255.0, 20.0 / 255.0, 0.0, 1.0);
    gl_FragColor = vec4(c.rgb, c.a * edge * fade);
  }
`;
function pictureMaterial(): THREE.ShaderMaterial {
  return new THREE.ShaderMaterial({
    uniforms: { map: { value: null }, has: { value: 0 }, fade: { value: 1 } },
    vertexShader: PLAIN_VERT, fragmentShader: PICTURE_FRAG, transparent: true, depthWrite: false, side: THREE.DoubleSide,
  });
}

// ---- the data face ----

/** The data face: a condensed sans for names and numbers the glyph faces
 * don't cover (Barlow Condensed, the site's own, under the OFL;
 * THIRD_PARTIES.md). Its cap height is 0.7 of its size. */
export const DATA_FONT = { family: "Barlow Condensed", weight: 500, cap: 0.7 } as const;
const DATA_PX = 64; // canvas pixels per cap height

let fontReady: Promise<void> | null = null;
const waiting = new Set<() => void>();
/** Load the data face once; repaint every data word when it arrives. */
function loadFont(): void {
  if (fontReady || typeof document === "undefined" || !document.fonts) return;
  // The face is declared by the page (src/styles/dash.css, or the dev
  // page's own @font-face); asking for it loads it.
  fontReady = document.fonts.load(`${DATA_FONT.weight} 64px "${DATA_FONT.family}"`).then(() => {
    for (const r of waiting) r();
  }, () => {});
}

const TEXT_VERT = /* glsl */ `
  varying vec2 vUv;
  void main() {
    vUv = uv;
    gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
  }
`;
const TEXT_FRAG = /* glsl */ `
  uniform sampler2D map;
  uniform vec4 colour;
  uniform float fade;
  varying vec2 vUv;
  void main() {
    float a = texture2D(map, vUv).a;
    gl_FragColor = vec4(colour.rgb, colour.a * a * fade);
  }
`;

/** A data word on a quad, one unit to the cap height, its baseline at y 0.
 * `setText` repaints it. */
export function dataText(words: string, colour: string, justify: Justify = "begin", maxCaps?: number): THREE.Mesh & { setText(s: string): void; setColour(name: string): void } {
  loadFont();
  const rgba = TYPE_COLOURS[colour] ?? TYPE_COLOURS.NavType!;
  const mat = new THREE.ShaderMaterial({
    uniforms: { map: { value: null }, colour: { value: new THREE.Vector4(...rgba.map((v) => v / 255)) }, fade: { value: 1 } },
    vertexShader: TEXT_VERT, fragmentShader: TEXT_FRAG, transparent: true, depthWrite: false, side: THREE.DoubleSide,
  });
  const mesh = new THREE.Mesh(new THREE.PlaneGeometry(1, 1), mat) as unknown as THREE.Mesh & { setText(s: string): void; setColour(name: string): void };
  let text = words;
  const pad = 0.35; // cap heights round the word, for descenders and the edge
  const paint = () => {
    if (typeof document === "undefined") return;
    // A new canvas and texture each time: a texture's size is fixed once
    // it is on the GPU, and a word's width changes with it.
    const canvas = document.createElement("canvas");
    const g = canvas.getContext("2d");
    if (!g) return;
    const size = DATA_PX / DATA_FONT.cap;
    const font = `${DATA_FONT.weight} ${size}px "${DATA_FONT.family}", "Arial Narrow", sans-serif`;
    g.font = font;
    let s = text;
    if (maxCaps) {
      const max = maxCaps * DATA_PX;
      if (g.measureText(s).width > max) {
        while (s.length > 1 && g.measureText(s + "…").width > max) s = s.slice(0, -1);
        s = s.trimEnd() + "…";
      }
    }
    const w = Math.max(1, Math.ceil(g.measureText(s).width));
    canvas.width = Math.ceil(w + 2 * pad * DATA_PX);
    canvas.height = Math.ceil(DATA_PX * (1 + 2 * pad));
    g.font = font;
    g.fillStyle = "#fff";
    g.textBaseline = "alphabetic";
    g.fillText(s, pad * DATA_PX, DATA_PX * (1 + pad));
    const map = new THREE.CanvasTexture(canvas);
    map.colorSpace = THREE.NoColorSpace;
    map.anisotropy = 4;
    (mat.uniforms.map!.value as THREE.Texture | null)?.dispose();
    mat.uniforms.map!.value = map;
    const wCaps = canvas.width / DATA_PX, hCaps = canvas.height / DATA_PX;
    const left = justify === "begin" ? -pad : justify === "middle" ? -wCaps / 2 : -(wCaps - pad);
    mesh.geometry.dispose();
    mesh.geometry = new THREE.PlaneGeometry(wCaps, hCaps).translate(left + wCaps / 2, -pad + hCaps / 2, 0);
  };
  paint();
  waiting.add(paint);
  mesh.setText = (s) => { if (s !== text) { text = s; paint(); } };
  mesh.setColour = (name) => {
    const c = TYPE_COLOURS[name];
    if (c) (mat.uniforms.colour!.value as THREE.Vector4).set(...c.map((v) => v / 255) as [number, number, number, number]);
  };
  return mesh;
}

let measureCtx: CanvasRenderingContext2D | null = null;
/** A string's width in data-face cap heights, as `dataText` paints it. */
export function measureData(s: string): number {
  if (!measureCtx) {
    if (typeof document === "undefined") return s.length * 0.5;
    measureCtx = document.createElement("canvas").getContext("2d");
    if (!measureCtx) return s.length * 0.5;
  }
  measureCtx.font = `${DATA_FONT.weight} ${DATA_PX / DATA_FONT.cap}px "${DATA_FONT.family}", "Arial Narrow", sans-serif`;
  return measureCtx.measureText(s).width / DATA_PX;
}

/** A Body Text node's words in the data face, in the node's units: lines
 * from text.ts `layoutBody` (wrapped at a positive `width`), each a
 * `dataText` at `BODY_CAP`, the first baseline at y 0. */
export function bodyText(text: string, colour: string, o: { justify?: Justify; width?: number } = {}): THREE.Group & { lines: BodyLine[] } {
  const g = new THREE.Group() as THREE.Group & { lines: BodyLine[] };
  g.lines = layoutBody(text, o.width, measureData);
  for (const line of g.lines) {
    const m = dataText(line.text, colour, o.justify ?? "begin");
    m.scale.setScalar(BODY_CAP);
    m.position.y = line.y;
    g.add(m);
  }
  return g;
}

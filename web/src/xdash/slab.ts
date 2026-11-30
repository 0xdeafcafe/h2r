// Drawn widgets (docs/live/web/xdash/accounts.md, "The field list"): the
// account panels that have no retail scene are drawn from numbers with
// retail's construction (the account design's construction.md, "Engine
// rules"). Retail draws no lines: what reads as an outline is the bevel of a
// chamfered slab under a falloff material. A slab here is an outline (the
// centre of the line the capture shows), its front face inset by the
// chamfer, and the chamfer band round it; faceted normals, so the front
// faces the eye (|n.v| 1) and the band turns away (the data's 0.555)
// [data] (settings_list.xip S_Aud_panel_support_21's normals and rings).
// Seen off-axis, side walls drew dark bands either side of each line that the
// captures don't have, so there are none [by-eye]. Behind a panel, a flat
// backing polygon stands in for the mask texture's shape (MK_BACKING's
// colour, a hard edge [by-eye: the masks' 10-30 texel feather isn't drawn]).

import * as THREE from "three";
import { falloff, type Falloff, type Rgba } from "./falloff";

/** A point of an outline: x right, y up, in the widget's units. */
export type P2 = readonly [number, number];

/** Twice an outline's area, signed: positive when it runs counter-clockwise. */
export function signedArea(p: readonly P2[]): number {
  let a = 0;
  for (let i = 0; i < p.length; i++) {
    const [x0, y0] = p[i]!, [x1, y1] = p[(i + 1) % p.length]!;
    a += x0 * y1 - x1 * y0;
  }
  return a / 2;
}

const unit = (x: number, y: number): P2 => { const l = Math.hypot(x, y) || 1; return [x / l, y / l]; };

/** `p` moved `d` along each corner's bisector, the edges kept parallel
 * (mitre joins, a sharp corner's mitre capped at 1/0.3 of `d`): inward for
 * positive `d`, outward for negative. Any winding; the result keeps it. */
export function offset(p: readonly P2[], d: number): P2[] {
  const ccw = signedArea(p) > 0 ? 1 : -1;
  const n = p.length;
  return p.map((b, i) => {
    const a = p[(i + n - 1) % n]!, c = p[(i + 1) % n]!;
    const e1 = unit(b[0] - a[0], b[1] - a[1]), e2 = unit(c[0] - b[0], c[1] - b[1]);
    // The inward normal of each edge: its left side on a counter-clockwise outline.
    const n1: P2 = [-e1[1] * ccw, e1[0] * ccw], n2: P2 = [-e2[1] * ccw, e2[0] * ccw];
    const m = unit(n1[0] + n2[0], n1[1] + n2[1]);
    const k = d / Math.max(0.3, m[0] * n1[0] + m[1] * n1[1]);
    return [b[0] + m[0] * k, b[1] + m[1] * k] as P2;
  });
}

/** A chamfered slab of `outline` (y up) at z 0: its front face inset by `c`
 * and raised `depth` (1.5 c, the 0.555 normal's slope [data]), the chamfer
 * band between, and side walls `walls` deep (none by default). UVs span the
 * outline's box, v down (GameHilite's texture lies along the bar). */
export function slabGeometry(outline: readonly P2[], c: number, depth = c * 1.5, walls = 0): THREE.BufferGeometry {
  const p = signedArea(outline) < 0 ? [...outline].reverse() : [...outline];
  const q = offset(p, c);
  let x0 = Infinity, x1 = -Infinity, y0 = Infinity, y1 = -Infinity;
  for (const [x, y] of p) { x0 = Math.min(x0, x); x1 = Math.max(x1, x); y0 = Math.min(y0, y); y1 = Math.max(y1, y); }
  const pos: number[] = [], nor: number[] = [], uv: number[] = [];
  const put = (x: number, y: number, z: number, n: readonly number[]) => {
    pos.push(x, y, z);
    nor.push(n[0]!, n[1]!, n[2]!);
    uv.push((x - x0) / (x1 - x0 || 1), (y1 - y) / (y1 - y0 || 1));
  };
  for (const t of THREE.ShapeUtils.triangulateShape(q.map(([x, y]) => new THREE.Vector2(x, y)), [])) {
    for (const i of t) put(q[i]![0], q[i]![1], depth, [0, 0, 1]);
  }
  const lc = Math.hypot(c, depth);
  const quad = (a: number[], b: number[], cc: number[], dd: number[], n: number[]) => { for (const v of [a, b, cc, a, cc, dd]) put(v[0]!, v[1]!, v[2]!, n); };
  for (let i = 0; i < p.length; i++) {
    const j = (i + 1) % p.length;
    const e = unit(p[j]![0] - p[i]![0], p[j]![1] - p[i]![1]);
    const out: P2 = [e[1], -e[0]];
    quad([p[i]![0], p[i]![1], 0], [p[j]![0], p[j]![1], 0], [q[j]![0], q[j]![1], depth], [q[i]![0], q[i]![1], depth],
      [(out[0] * depth) / lc, (out[1] * depth) / lc, c / lc]);
    if (walls > 0) quad([p[i]![0], p[i]![1], -walls], [p[j]![0], p[j]![1], -walls], [p[j]![0], p[j]![1], 0], [p[i]![0], p[i]![1], 0], [out[0], out[1], 0]);
  }
  const g = new THREE.BufferGeometry();
  g.setAttribute("position", new THREE.Float32BufferAttribute(pos, 3));
  g.setAttribute("normal", new THREE.Float32BufferAttribute(nor, 3));
  g.setAttribute("uv", new THREE.Float32BufferAttribute(uv, 2));
  return g;
}

/** A flat polygon of `outline` at depth `z`: a backing's shape. */
export function polygonGeometry(outline: readonly P2[], z = 0): THREE.BufferGeometry {
  const p = signedArea(outline) < 0 ? [...outline].reverse() : [...outline];
  return new THREE.ShapeGeometry(new THREE.Shape(p.map(([x, y]) => new THREE.Vector2(x, y)))).translate(0, 0, z);
}

/** A ring dot (a bracket's dots): `sides` points round (x, y) at radius `r`. */
export function ring(x: number, y: number, r: number, sides = 12): P2[] {
  return Array.from({ length: sides }, (_, i) => [x + r * Math.cos((i * 2 * Math.PI) / sides), y + r * Math.sin((i * 2 * Math.PI) / sides)] as P2);
}

/** The falloff materials the drawn widgets wear [data] (materials_retail.inl
 * as Theseus documents it, mat:87, 120, 91). */
export const SLAB_MATERIALS = {
  /** FlatSurfaces: the frame pieces (bevels only). */
  FlatSurfaces: { side: [243, 255, 107, 192], front: [20, 192, 0, 0] },
  /** JewelSurface02/PodMesh: an unlit label plate or slim bar. */
  JewelSurface02: { side: [242, 250, 153, 215], front: [7, 104, 0, 37] },
  /** DarkSurfaces2: a value bar (only its bevels show; the backing is its fill). */
  DarkSurfaces2: { side: [203, 205, 85, 90], front: [10, 100, 0, 0] },
} as const satisfies Record<string, Falloff>;

/** PanelBacking_03 [data] (mat:154): the panels' dark fill. */
export const PANEL_BACKING_03: Rgba = [4, 20, 0, 240];
/** A ring dot's dark hole [capture] (rec: the dots' centres, 0,8,0). */
export const DOT_HOLE: Rgba = [0, 8, 0, 230];

/** A falloff slab material, both faces drawn (a panel's mapping may mirror it). */
export function slabMaterial(name: keyof typeof SLAB_MATERIALS): THREE.ShaderMaterial {
  return falloff({ ...SLAB_MATERIALS[name], twoSided: true });
}

const FLAT_VERT = /* glsl */ `void main() { gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0); }`;
const FLAT_FRAG = /* glsl */ `
  uniform vec4 colour;
  uniform float fade;
  void main() { gl_FragColor = vec4(colour.rgb, colour.a * fade); }
`;

/** A flat colour (MK_BACKING): a backing or a dot's hole. */
export function flatMaterial(c: Rgba): THREE.ShaderMaterial {
  return new THREE.ShaderMaterial({
    uniforms: { colour: { value: new THREE.Vector4(c[0] / 255, c[1] / 255, c[2] / 255, c[3] / 255) }, fade: { value: 1 } },
    vertexShader: FLAT_VERT, fragmentShader: FLAT_FRAG, transparent: true, depthWrite: false, side: THREE.DoubleSide,
  });
}

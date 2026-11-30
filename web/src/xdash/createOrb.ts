// The create orb (docs/live/web/xdash/code.md, "How it works"): the orb the
// create capture shows right of its panel belongs to the online dashboard
// (xonlinedash.xbe), none of whose files are in the set, so it is composed
// from retail pieces (the account design's construction.md, recipe E): the
// main menu orb's ball (Main_pod_backing01, MainMenuOrb, its X dropped) and
// harness sphere (Main_memory_pod03), as menu.ts builds them; a core of
// orangeEggGlow under LiveToday's Pulse1; a Wireframe skin and shells. Each
// piece's material is data; how they are put together is by eye, against the
// capture, as signed off on mock sheet 12 (values.md, "The create orb").
//
// The orb is seen from the main menu's own viewpoint and carried onto the
// code level by a linear map of the main camera's view space into the code
// camera's (`orbMap`): the sphere's centre to the capture's orb, its radius to
// the capture's, and the main menu's perspective kept, as a picture of the
// main menu's orb scaled and moved on the screen would be.

import * as THREE from "three";
import { qrEncode } from "../lib/qr";
import { falloff, MATERIALS } from "./falloff";
import { createMainMenu, type MainMenu } from "./menu";
import { MAIN_MENU, pose, type Viewpoint } from "./scene";

/** Pulse1.tga [data] (livetoday.xip entry 6, 512 x 16 A8R8G8B8): rgb
 * 255,114,0 in every texel; alpha the same down every column, across u every
 * 32 texels from u 0 to 0.5, mirrored about 0.5. */
export const PULSE1_ALPHA = [0, 21, 51, 87, 126, 165, 202, 232, 252];
export const PULSE1_RGB = [255, 114, 0] as const;
/** orangeEggGlow: MK_SOLID 254,255,188,255 [data] (materials_retail.inl:164),
 * modulated by Pulse1 (x_livetoday/default.xap:232-255, Cylinder02). */
export const ORANGE_EGG_GLOW = [254, 255, 188, 255] as const;
/** Wireframe: MK_FALLOFFTEX, side 125,198,34,100, front 125,198,34,0 [data]
 * (materials_retail.inl:118); no mesh in the set names its texture, so white. */
export const WIREFRAME = { side: [125, 198, 34, 100], front: [125, 198, 34, 0] } as const;

/** The ball drawn at this share of its alpha, so the glass reads green and
 * see-through [by-eye] (the capture's interior 72,95,25 against the ball's
 * 150-209,160-196,10-16 at full alpha). */
export const BALL_FADE = 0.4;
/** The core, in sphere radii in the eye's frame [by-eye] (no data for a
 * core): Pulse1's alpha x 0.55, rim 0.62 R, 0.37 R left and 0.11 R down of
 * the sphere's centre; it breathes 8% on the dashboard's 2 s pulse. */
export const CORE = { at: [-0.37, -0.11, 0] as const, r: 0.62, alpha: 0.55, breathe: 0.08 };
/** A Wireframe skin at the ball's rim, both faces, for the capture's bright
 * rim [by-eye] (the material data). */
export const SKIN_R = 1.0;
/** The shells [by-eye] (no data): Wireframe both faces, flattened and dented
 * so they read as lumps; one wide flat disc round the right, four lumps over
 * the top left, one under the left. Sizes in sphere radii, the eye's frame. */
export const SHELLS: { r: number; s: [number, number, number]; at: [number, number, number]; tilt: [number, number, number]; theta: number; dent: number; seed: number }[] = [
  { r: 1.3, s: [1.2, 1.05, 0.15], at: [0.3, -0.05, -0.5], tilt: [0, 0, 0.25], theta: 3.1416, dent: 0.03, seed: 1 },
  { r: 0.62, s: [1.2, 0.5, 0.45], at: [-0.6, 0.9, -0.1], tilt: [-0.35, 0.15, 0.12], theta: 1.9, dent: 0.1, seed: 2 },
  { r: 0.55, s: [1.1, 0.5, 0.45], at: [-1.0, 0.55, -0.1], tilt: [0.3, 0.6, 0.75], theta: 1.8, dent: 0.1, seed: 3 },
  { r: 0.5, s: [1.3, 0.42, 0.45], at: [-0.15, 1.05, -0.2], tilt: [-0.9, 0.1, -0.1], theta: 1.7, dent: 0.1, seed: 4 },
  { r: 0.5, s: [1.2, 0.45, 0.45], at: [-1.05, 0.15, 0], tilt: [0.2, 0.9, 1.3], theta: 1.7, dent: 0.1, seed: 6 },
  { r: 0.5, s: [1.3, 0.42, 0.4], at: [-0.55, -0.95, -0.1], tilt: [1.0, 0.2, -0.3], theta: 1.8, dent: 0.1, seed: 7 },
];
/** The shells' spin, 7.75 rpm, alternate ones opposite ways [data] (the
 * cell form's Spinners, layout.ts Main_pod_backing02), about the eye's axis
 * [by-eye]. */
const RPM = 7.75;
/** The clock at which the shells sit as laid out above (the sheet's stills). */
const STILL_T = 3;

/** The QR code on the orb's disc (the account design's Q2: on the pod's
 * disc, Main_pod_backing01, flat to the camera), on a glowing plate: the
 * owner's pick, option B of the QR style sheet (docs/live/web/xdash/code.md,
 * "SIGN-IN CODE").
 *
 * Centred on the glass the disc fills, in the glass's radii: the code with
 * its 4-module quiet zone 1.3 r across (inside the square the glass holds,
 * 1.41 r, and clear of the panel's header to its left) [by-eye] (no retail
 * QR; it must scan from a phone, slice 11's note). The plate's rim and the
 * halo lie outside the quiet zone, so a module keeps that size.
 *
 * In modules: `frame` the rim round the quiet zone, `bevel` its bright outer
 * line, `cut` the plate's four 45-degree corner cuts (the field's 0.6 of
 * it), `halo` the glow outside the plate [by-eye]. Colours:
 * - `field` 254,255,188, EggGlow [data] (materials_retail.inl:164);
 * - `module` 5,35,5, DarkPanels' front [data] (falloff.ts darkPanels);
 * - `rim` 125,198,34, Wireframe [data] (materials_retail.inl:118);
 * - `bevel` 243,255,107, MenuCell's side [data] (falloff.ts menuCell);
 * - `glow` 30,255,0, FlatSelected's front [data] (falloff.ts flatSelected),
 *   its alpha Pulse1's profile from its peak at the plate's edge [data]
 *   (PULSE1_ALPHA) times `glowK` [by-eye].
 * Field against modules 16.2:1 [derived] (WCAG relative luminance). */
export const QR = {
  side: 1.3, quiet: 4,
  frame: 0.75, bevel: 0.25, cut: 1.5, halo: 3,
  field: [254, 255, 188], module: [5, 35, 5], rim: [125, 198, 34], bevelRgb: [243, 255, 107], glow: [30, 255, 0], glowK: 0.7,
} as const;

/** Texels a module: 16, so the rim (0.75) and halo (3) are whole texels and
 * every module's edges land on texel edges [derived]. */
const QR_TEXELS = 16;

/** The QR picture's sizes in modules for a code `size` modules across:
 * `code` the code and quiet zone (the 1.3 r square), `plate` with the rim,
 * `whole` with the halo. */
export function qrLayout(size: number): { code: number; plate: number; whole: number } {
  const code = size + 2 * QR.quiet;
  const plate = code + 2 * QR.frame;
  return { code, plate, whole: plate + 2 * QR.halo };
}

const QR_FRAG = /* glsl */ `
  uniform sampler2D map;
  uniform float fade;
  varying vec2 vUv;
  void main() { vec4 t = texture2D(map, vUv); gl_FragColor = vec4(t.rgb, t.a * fade); }
`;

/** Pulse1's alpha (0..1) at `d` of the way out from its peak to its edge. */
function pulseOut(d: number): number {
  const f = Math.min(1, Math.max(0, d)) * 8, k = Math.min(7, Math.floor(f));
  const a = PULSE1_ALPHA[8 - k]!, b = PULSE1_ALPHA[7 - k]!;
  return (a + (b - a) * (f - k)) / 255;
}

/** A square of side `s` at (`x`, `y`) with its four corners cut by `c`. */
function cutSquare(g: CanvasRenderingContext2D, x: number, y: number, s: number, c: number): void {
  g.beginPath();
  g.moveTo(x + c, y); g.lineTo(x + s - c, y); g.lineTo(x + s, y + c);
  g.lineTo(x + s, y + s - c); g.lineTo(x + s - c, y + s); g.lineTo(x + c, y + s);
  g.lineTo(x, y + s - c); g.lineTo(x, y + c); g.closePath();
}

const rgba = (c: readonly number[], a = 1): string => `rgba(${c[0]},${c[1]},${c[2]},${a})`;

/** The QR of `text` on its plate, painted on a canvas `QR_TEXELS` texels a
 * module: the halo, the plate's rim and bevel, the field, the modules.
 * Transparent outside the halo. Error correction L: a screen shows it
 * undamaged, and L's fewer modules are each larger (a 15-letter gamertag's
 * URI is version 6, 41 modules, against M's version 8, 49) [derived]. */
export function paintQr(text: string): { canvas: HTMLCanvasElement; size: number } | null {
  if (typeof document === "undefined") return null;
  let q;
  try { q = qrEncode(text, "L"); } catch { return null; }
  const { plate, whole } = qrLayout(q.size);
  const c = document.createElement("canvas");
  c.width = c.height = whole * QR_TEXELS;
  const g = c.getContext("2d");
  if (!g) return null;
  g.scale(QR_TEXELS, QR_TEXELS);
  const o = QR.halo;
  // The halo: rings out from the plate's edge, each Pulse1's alpha there.
  const RINGS = 24, w = QR.halo / RINGS;
  g.lineWidth = w * 1.05;
  for (let i = 0; i < RINGS; i++) {
    const d = (i + 0.5) / RINGS, e = d * QR.halo;
    cutSquare(g, o - e, o - e, plate + 2 * e, QR.cut);
    g.strokeStyle = rgba(QR.glow, pulseOut(d) * QR.glowK);
    g.stroke();
  }
  // The plate: the rim, its bevel line, the field inside the rim.
  cutSquare(g, o, o, plate, QR.cut);
  g.fillStyle = rgba(QR.rim);
  g.fill();
  g.lineWidth = QR.bevel;
  g.strokeStyle = rgba(QR.bevelRgb);
  cutSquare(g, o + QR.bevel / 2, o + QR.bevel / 2, plate - QR.bevel, QR.cut);
  g.stroke();
  const f = o + QR.frame;
  cutSquare(g, f, f, plate - 2 * QR.frame, QR.cut * 0.6);
  g.fillStyle = rgba(QR.field);
  g.fill();
  g.fillStyle = rgba(QR.module);
  q.modules.forEach((row, y) => row.forEach((on, x) => { if (on) g.fillRect(x + f + QR.quiet, y + f + QR.quiet, 1, 1); }));
  return { canvas: c, size: q.size };
}

/** The main menu nodes the orb keeps [data] (layout.ts): the ball and the
 * harness sphere; the MenuCell shells (main_pod), the claws and sockets
 * (MainPod_4_Spinner), the ring and the items are not drawn (the owner's
 * choice, sheet 11). */
const KEEP = ["Main_pod_backing01", "Main_memory_pod03"];

const CORE_FRAG = /* glsl */ `
  uniform float table[9];
  uniform vec3 colour;
  uniform float k;
  uniform float fade;
  varying vec2 vUv;
  float pulse1(float u) {
    float m = u > 0.5 ? 1.0 - u : u;
    float f = clamp(m, 0.0, 0.5) * 16.0;
    int i = int(min(floor(f), 7.0));
    return mix(table[i], table[i + 1], f - float(i)) / 255.0;
  }
  void main() {
    float r = length(vUv * 2.0 - 1.0);
    // Pulse1's u from its peak (0.5) at the middle to its edge (0) at the rim.
    float a = r >= 1.0 ? 0.0 : pulse1(0.5 - 0.5 * r);
    gl_FragColor = vec4(colour, a * k * fade);
  }
`;
const CORE_VERT = /* glsl */ `varying vec2 vUv; void main() { vUv = uv; gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0); }`;

/** A partial sphere, its radius dented by a low, smooth wobble. */
function lump(r: number, theta: number, dent: number, seed: number): THREE.BufferGeometry {
  const g = new THREE.SphereGeometry(r, 48, 24, 0, Math.PI * 2, 0, theta);
  const p = g.getAttribute("position");
  const v = new THREE.Vector3();
  for (let i = 0; i < p.count; i++) {
    v.fromBufferAttribute(p, i);
    const n = v.clone().normalize();
    const w = Math.sin(3 * n.x + seed) * Math.sin(2.3 * n.y + 1.7 * seed) + 0.6 * Math.sin(4.1 * n.z + 0.9 * seed);
    v.multiplyScalar(1 + dent * w);
    p.setXYZ(i, v.x, v.y, v.z);
  }
  g.computeVertexNormals();
  return g;
}

/** A camera at a viewpoint at the retail aspect, without the drift. */
export function stillCamera(vp: Viewpoint): THREE.PerspectiveCamera {
  const cam = new THREE.PerspectiveCamera(60, 1.5, 0.1, 1000);
  pose(cam, vp, cam.quaternion);
  cam.updateMatrixWorld(true);
  return cam;
}

/** The linear map of a camera's view space into another's that takes a
 * sphere's centre at view point `a`, its picture half-height `ra` (NDC), to
 * view point `b` with half-height `rb`, and keeps the first camera's
 * perspective: x' = s x + kx z, y' = s y + ky z, z' = l z. Through the second
 * camera that is the first's picture scaled by rb / ra about the sphere and
 * moved onto `b`, at any aspect [derived]. `fromTan` and `toTan` are the
 * cameras' tan(fov / 2). */
export function orbMap(a: THREE.Vector3, ra: number, b: THREE.Vector3, rb: number, fromTan: number, toTan: number): THREE.Matrix4 {
  const l = b.z / a.z;
  const s = (rb / ra) * l * (toTan / fromTan);
  const kx = (b.x - s * a.x) / a.z, ky = (b.y - s * a.y) / a.z;
  return new THREE.Matrix4().set(
    s, 0, kx, 0,
    0, s, ky, 0,
    0, 0, l, 0,
    0, 0, 0, 1,
  );
}

export interface CreateOrb {
  /** The orb's group: put it in the level; its matrix carries the main menu's world into the level's. */
  readonly group: THREE.Group;
  readonly materials: THREE.ShaderMaterial[];
  /** Place it so its sphere lands on view point `at` of the camera `cam`
   * (still, the level's viewpoint) with a picture half-height `r` (NDC). */
  place(cam: THREE.PerspectiveCamera, at: THREE.Vector3, r: number): void;
  /** The QR code of `text` on the disc, or none. */
  qr(text: string | null): void;
  /** The QR's mesh, for the pointer and the stills. */
  readonly qrMesh: THREE.Mesh;
  advance(now: number): void;
}

/** The orb, its meshes' draw order from `order`. */
export function createCreateOrb(order: number): CreateOrb {
  const menu: MainMenu = createMainMenu(order);
  const keep = (o: THREE.Object3D): boolean => { for (let p: THREE.Object3D | null = o; p; p = p.parent) if (KEEP.includes(p.name)) return true; return false; };
  const materials: THREE.ShaderMaterial[] = [];
  menu.group.updateMatrixWorld(true);
  menu.group.traverse((o) => {
    const m = o as THREE.Mesh;
    if (!m.isMesh) return;
    if (!keep(m)) { m.visible = false; return; }
    materials.push(m.material as THREE.ShaderMaterial);
  });
  // The ball see-through, its X dropped; the harness sphere at PodParts' own
  // side alpha 51 [data] (falloff.ts podParts, the retail table's), not the
  // main menu's halved PodHarness.
  for (const m of menu.orb()) {
    const u = (m.material as THREE.ShaderMaterial).uniforms;
    if (u.fade) u.fade.value = BALL_FADE;
    if (u.cross) u.cross.value = 0;
  }
  const harness = falloff(MATERIALS.podParts);
  menu.named.get("Main_memory_pod03")?.traverse((o) => {
    const m = o as THREE.Mesh;
    if (!m.isMesh) return;
    materials.splice(materials.indexOf(m.material as THREE.ShaderMaterial), 1, harness);
    m.material = harness;
  });

  // The harness sphere's centre and radius in the main menu's world.
  const box = new THREE.Box3().setFromObject(menu.named.get("Main_memory_pod03")!);
  const centre = box.getCenter(new THREE.Vector3());
  const radius = Math.max(...box.getSize(new THREE.Vector3()).toArray()) / 2;
  const main = stillCamera(MAIN_MENU);
  // The harness sphere's picture half-height through the main menu's camera
  // (NDC, its vertices' extent up the picture): what the capture's orb radius
  // is matched to.
  let y0 = Infinity, y1 = -Infinity;
  const v = new THREE.Vector3();
  menu.named.get("Main_memory_pod03")!.traverse((o) => {
    const m = o as THREE.Mesh;
    if (!m.isMesh) return;
    const pos = m.geometry.getAttribute("position");
    for (let i = 0; i < pos.count; i++) {
      v.fromBufferAttribute(pos, i).applyMatrix4(m.matrixWorld).project(main);
      y0 = Math.min(y0, v.y); y1 = Math.max(y1, v.y);
    }
  });
  const harnessHalf = (y1 - y0) / 2;

  // The core, skin and shells round the sphere, facing the main menu's eye.
  const extras = new THREE.Group();
  extras.position.copy(centre);
  extras.quaternion.copy(main.quaternion);
  extras.scale.setScalar(radius);
  let o = order + 500;
  const colour = new THREE.Vector3(...ORANGE_EGG_GLOW.slice(0, 3).map((c, i) => (c * PULSE1_RGB[i]!) / 255 / 255) as [number, number, number]);
  const coreMat = new THREE.ShaderMaterial({
    uniforms: { table: { value: PULSE1_ALPHA }, colour: { value: colour }, k: { value: CORE.alpha }, fade: { value: 1 } },
    vertexShader: CORE_VERT, fragmentShader: CORE_FRAG, transparent: true, depthWrite: false,
  });
  materials.push(coreMat);
  const core = new THREE.Mesh(new THREE.PlaneGeometry(2, 2), coreMat);
  core.position.set(...CORE.at);
  core.renderOrder = o++;
  extras.add(core);
  const wire = falloff({ side: WIREFRAME.side, front: WIREFRAME.front, twoSided: true });
  materials.push(wire);
  const skin = new THREE.Mesh(new THREE.SphereGeometry(SKIN_R, 48, 24), wire);
  skin.renderOrder = o++;
  extras.add(skin);
  const spins = SHELLS.map((s) => {
    const spin = new THREE.Group();
    const m = new THREE.Mesh(lump(s.r, s.theta, s.dent, s.seed), wire);
    m.position.set(...s.at);
    m.scale.set(...s.s);
    m.rotation.set(...s.tilt);
    m.renderOrder = o++;
    spin.add(m);
    extras.add(spin);
    return spin;
  });
  // The QR on the disc, after the shells so nothing crosses it.
  const qrMat = new THREE.ShaderMaterial({
    uniforms: { map: { value: null }, fade: { value: 1 } },
    vertexShader: CORE_VERT, fragmentShader: QR_FRAG, transparent: true, depthWrite: false, depthTest: false,
  });
  materials.push(qrMat);
  // On the glass the disc fills: at the sphere's centre, facing the eye, so
  // its picture is the glass's own size (it draws over the glass by order,
  // not depth).
  const qrMesh = new THREE.Mesh(new THREE.PlaneGeometry(QR.side * radius, QR.side * radius), qrMat);
  qrMesh.name = "qr";
  qrMesh.position.copy(centre);
  qrMesh.quaternion.copy(main.quaternion);
  qrMesh.renderOrder = o++;
  qrMesh.visible = false;
  let qrText: string | null = null;
  menu.group.add(extras);
  menu.group.add(qrMesh);

  const group = new THREE.Group();
  group.name = "createOrb";
  group.matrixAutoUpdate = false;
  group.add(menu.group);
  return {
    group,
    materials,
    place(cam, at, r) {
      const a = centre.clone().applyMatrix4(main.matrixWorldInverse);
      const tan = (c: THREE.PerspectiveCamera) => Math.tan(THREE.MathUtils.degToRad(c.fov) / 2);
      const L = orbMap(a, harnessHalf, at, r, tan(main), tan(cam));
      group.matrix.copy(cam.matrixWorld).multiply(L).multiply(main.matrixWorldInverse);
      group.matrixWorldNeedsUpdate = true;
    },
    qrMesh,
    qr(text) {
      if (text === qrText) return;
      qrText = text;
      (qrMat.uniforms.map!.value as THREE.Texture | null)?.dispose();
      const p = text ? paintQr(text) : null;
      if (!p) { qrMat.uniforms.map!.value = null; qrMesh.visible = false; return; }
      // The plane holds the code and quiet zone at 1.3 r; grown by the rim
      // and halo, so a module keeps its size.
      const { code, whole } = qrLayout(p.size);
      qrMesh.scale.setScalar(whole / code);
      const t = new THREE.CanvasTexture(p.canvas);
      t.anisotropy = 4;
      t.colorSpace = THREE.NoColorSpace;
      qrMat.uniforms.map!.value = t;
      qrMesh.visible = true;
    },
    advance(now) {
      menu.advance(now);
      spins.forEach((s, i) => { s.rotation.z = (i % 2 ? -1 : 1) * ((now - STILL_T) * RPM / 60) * 2 * Math.PI; });
      const breathe = 1 - CORE.breathe * Math.abs(Math.sin((now * Math.PI) / 2));
      core.scale.setScalar(CORE.r * breathe);
    },
  };
}

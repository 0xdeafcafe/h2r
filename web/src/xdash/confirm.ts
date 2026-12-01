// The confirm panel (docs/live/web/xdash/code.md, "How it works"): the
// code level's panel, CREATE ACCOUNT? in its `confirm` state. The retail
// screen (the owner's capture; no scene in the set) drawn from
// confirmLayout.ts's numbers with slab.ts's widgets, in draw order: the
// backings (PanelBacking_03 under a mask, the well, the hint tab's fill), the
// frame, the hint tab, the dots, the plate and its value bar, YES and NO, the
// words. Built in plane units (y up); the caller sets the plane in the world.
// A button's highlight is a material swap, GameHilite on GameHilite_01 lit and
// FlatSurfaces unlit, its word HilightedType or NavType [data]
// (UpdatePanelMenu, S3.xap; construction.md widget 3).

import * as THREE from "three";
import { ACCOUNTS_LEVEL } from "./accounts";
import { buttonOutline, buttonRow, CONFIRM, CONFIRM_CHAMFER, CONFIRM_WORDS, FILLS, PLATE_H } from "./confirmLayout";
import { BACKING_FEATHER, fieldsPlace } from "./fieldsLayout";
import { createFilesMaterials } from "./filesMaterials";
import { dataText, measureData } from "./kit";
import { gameHilite } from "./materials";
import { flatMaterial, offset, polygonGeometry, ring, slabGeometry, slabMaterial, type P2 } from "./slab";
import { BODY_CAP, CAP, layoutBody, textMesh } from "./text";

/** What the panel shows: the heading, the field's label and value, the
 * buttons' words (two, YES and NO's, or four short ones: `buttonRow`), the
 * highlighted button (0 the left), and the hint for each button (the hint
 * follows the highlight [data], UpdateRootMeta, S3.xap:3659-3786). */
export interface ConfirmView {
  heading: string;
  label: string;
  value: string;
  buttons: readonly string[];
  selected: number;
  hints: readonly string[];
}

export interface ConfirmPanel {
  readonly group: THREE.Group;
  /** Every material the panel draws, for the level's and the state's fades. */
  readonly materials: THREE.ShaderMaterial[];
  readonly view: ConfirmView;
  show(v: ConfirmView): void;
  /** Button `i`'s meshes (its bar), for the pointer; none past the row. */
  buttonMeshes(i: number): THREE.Mesh[];
}

/** The backing's feather in plane units [derived]: the field list's, in
 * plate heights (BACKING_FEATHER, 0.8465 world units, over that panel's
 * plate height of 1.052 world units), times this plate's 24.9. Both panels
 * then fade off their frames alike on the picture. */
export const confirmFeather = (): number => (BACKING_FEATHER / fieldsPlace(ACCOUNTS_LEVEL.viewpoint).scale) * PLATE_H;

const RAMP_VERT = /* glsl */ `varying float vx; void main() { vx = position.x; gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0); }`;
const RAMP_FRAG = /* glsl */ `
  uniform vec4 c0;
  uniform vec4 c1;
  uniform vec2 xs;
  uniform float fade;
  varying float vx;
  void main() {
    vec4 c = mix(c0, c1, clamp((vx - xs.x) / (xs.y - xs.x), 0.0, 1.0));
    gl_FragColor = vec4(c.rgb, c.a * fade);
  }
`;
const v4 = (c: readonly number[]) => new THREE.Vector4(c[0]! / 255, c[1]! / 255, c[2]! / 255, c[3]! / 255);

type Word = THREE.Mesh & { setText(s: string): void; setColour(name: string): void };

/** The panel for `view`, its meshes' draw order from `order`. */
export function createConfirmPanel(view: ConfirmView, order: number): ConfirmPanel {
  const group = new THREE.Group();
  group.name = "confirmPanel";
  const materials: THREE.ShaderMaterial[] = [];
  const own = <M extends THREE.ShaderMaterial>(m: M): M => { materials.push(m); return m; };
  const add = (geo: THREE.BufferGeometry, m: THREE.Material): THREE.Mesh => {
    const mesh = new THREE.Mesh(geo, m);
    mesh.renderOrder = order++;
    group.add(mesh);
    return mesh;
  };
  const c = CONFIRM_CHAMFER;
  // Each outline is its line's centre: the slab's edge half a chamfer outside it.
  const slab = (pts: readonly P2[], m: THREE.Material) => add(slabGeometry(offset(pts, -c / 2), c), m);

  const flat = own(slabMaterial("FlatSurfaces"));
  const jewel = own(slabMaterial("JewelSurface02"));
  const dark = own(slabMaterial("DarkSurfaces2"));
  const lit = own(gameHilite("GameHilite_01"));
  lit.side = THREE.DoubleSide;

  // PanelBacking_03 under the frame, as the field list's (slice 3's mask
  // backing): 4,20,0 at 240 [data] (mat:154) under a mask whose 50% contour is
  // the frame's outer edge [derived] and whose feather is `confirmFeather`. The
  // mask reads the mesh's own x and z: laid in x, z and turned up.
  const feather = confirmFeather();
  const backingGeo = polygonGeometry(offset(CONFIRM.frame, -feather)).rotateX(Math.PI / 2);
  const mask = { polygon: CONFIRM.frame, feather: CONFIRM.frame.map(() => feather), peak: 1 };
  const backing = add(backingGeo, own(createFilesMaterials({ confirmBacking: mask }).get("PanelBacking_03", backingGeo, "confirmBacking")!));
  backing.rotation.x = -Math.PI / 2;
  backing.position.z = -0.05;
  add(polygonGeometry(CONFIRM.well, -0.04), own(flatMaterial(FILLS.well)));
  const T = FILLS.tab;
  add(polygonGeometry(CONFIRM.tab, -0.04), own(new THREE.ShaderMaterial({
    uniforms: { c0: { value: v4(T.c0) }, c1: { value: v4(T.c1) }, xs: { value: new THREE.Vector2(T.u0, T.u1) }, fade: { value: 1 } },
    vertexShader: RAMP_VERT, fragmentShader: RAMP_FRAG, transparent: true, depthWrite: false, side: THREE.DoubleSide,
  })));
  slab(CONFIRM.frame, flat);
  slab(CONFIRM.tab, flat);
  for (const [x, y] of CONFIRM.dots) slab(ring(x, y, CONFIRM.dotR, 16), flat);
  slab(CONFIRM.plate, jewel);
  slab(CONFIRM.bar, dark);
  // Both rows are built (YES and NO's two, SIGN-IN CODE's four); the view's count shows one.
  const rows = { 2: [0, 1].map((i) => slab(buttonOutline(i, 2), flat)), 4: [0, 1, 2, 3].map((i) => slab(buttonOutline(i, 4), flat)) };

  // The words, after every slab: Heading at its cap (CAP.heading a node unit),
  // Body in the data face (dataText, one unit a cap).
  const heading = (s: string, u: number, base: number, cap: number) => {
    const m = textMesh("heading", s, "NavType", "begin");
    if (!m) return null;
    m.scale.setScalar(cap / CAP.heading);
    m.position.set(u, base, 0);
    m.renderOrder = order++;
    own(m.material as THREE.ShaderMaterial);
    group.add(m);
    return m;
  };
  const body = (s: string, u: number, base: number, cap: number, justify: "begin" | "middle"): Word => {
    const m = dataText(s, "NavType", justify);
    m.scale.setScalar(cap);
    m.position.set(u, base, 0);
    m.renderOrder = order++;
    own(m.material as THREE.ShaderMaterial);
    group.add(m);
    return m;
  };
  const W = CONFIRM_WORDS;
  let title = heading(view.heading.toUpperCase(), W.title.u, W.title.base, W.title.cap);
  let label = heading(view.label.toUpperCase(), W.label.u, W.label.base, W.label.cap);
  const value = body(view.value, W.value.u, W.value.base, W.value.cap, "middle");
  const wordsOf = (n: 2 | 4) => buttonRow(n).map(([x, , w]) => body("", x + w / 2, W.button.base, W.button.cap, "middle"));
  const rowWords = { 2: wordsOf(2), 4: wordsOf(4) };
  const rowOf = (v: ConfirmView): 2 | 4 => (v.buttons.length > 2 ? 4 : 2);
  // The hint: three Body lines at most, wrapped at the tab's width.
  const hintLines = [0, 1, 2].map((i) => body("", W.hint.u, W.hint.base - i * W.hint.pitch, W.hint.cap, "begin"));
  const swapHeading = (old: THREE.Mesh | null, s: string, w: { u: number; base: number; cap: number }) => {
    if (old) {
      group.remove(old);
      ((old.material as THREE.ShaderMaterial).uniforms.map?.value as THREE.Texture | undefined)?.dispose();
      materials.splice(materials.indexOf(old.material as THREE.ShaderMaterial), 1);
      (old.material as THREE.Material).dispose();
      old.geometry.dispose();
    }
    const at = old?.renderOrder ?? order;
    const m = heading(s, w.u, w.base, w.cap);
    if (m) m.renderOrder = at;
    return m;
  };

  let current = view;
  const show = (v: ConfirmView) => {
    if (v.heading !== current.heading) title = swapHeading(title, v.heading.toUpperCase(), W.title);
    if (v.label !== current.label) label = swapHeading(label, v.label.toUpperCase(), W.label);
    current = v;
    value.setText(v.value);
    const n = rowOf(v);
    for (const k of [2, 4] as const) {
      rows[k].forEach((b, i) => { b.visible = k === n; b.material = i === v.selected ? lit : flat; });
      rowWords[k].forEach((w, i) => { w.setText(k === n ? v.buttons[i] ?? "" : ""); w.setColour(i === v.selected ? "HilightedType" : "NavType"); });
    }
    const lines = layoutBody(v.hints[v.selected] ?? "",(W.hint.wrap / W.hint.cap) * BODY_CAP, measureData);
    hintLines.forEach((w, i) => w.setText(lines[i]?.text ?? ""));
  };
  show(view);
  return {
    group,
    materials,
    get view() { return current; },
    show,
    buttonMeshes: (i) => { const b = rows[rowOf(current)][i]; return b ? [b] : []; },
  };
}

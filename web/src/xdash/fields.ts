// The field list (docs/live/web/xdash/accounts.md, "The field list"): the
// account List level's `fields` state, SIGN IN WITH A CODE. The retail
// ACCOUNT RECOVERY screen (from the owner's capture; no scene in the set)
// with our two fields: a label plate with a chevron end over a dark value
// bar for each, CONTINUE as a slim bar in the bottom bracket, the frame
// re-cut for two rows. Drawn from fieldsLayout.ts's numbers with slab.ts's
// widgets, in draw order: backing, frame, dots, rows (plate then bar),
// CONTINUE, words. A plate's highlight is a material swap (JewelSurface02
// unlit, GameHilite on GameHilite_01 lit) and its label's NavType to
// HilightedType, as the sl/ plate does [data] (S3.xap:1519-1545).

import * as THREE from "three";
import { BACKING_FEATHER, CHAMFER, DOT_R, fieldsLayout, fieldsPlace, WORDS } from "./fieldsLayout";
import { createFilesMaterials } from "./filesMaterials";
import { dataText } from "./kit";
import { gameHilite } from "./materials";
import type { Viewpoint } from "./scene";
import { DOT_HOLE, flatMaterial, offset, polygonGeometry, ring, slabGeometry, slabMaterial, type P2 } from "./slab";
import { CAP, textMesh, TYPE_COLOURS } from "./text";

/** A field of the list: its label and the value shown in its bar. */
export interface FieldView { label: string; value: string }

/** What the panel shows: the title, the fields, and the highlighted row
 * (0..n-1 a field, n CONTINUE). */
export interface FieldsView { title: string; fields: FieldView[]; selected: number }

export interface FieldsPanel {
  readonly group: THREE.Group;
  /** Every material the panel draws, for the level's and the state's fades. */
  readonly materials: THREE.ShaderMaterial[];
  readonly view: FieldsView;
  show(v: FieldsView): void;
  /** The meshes of row `i` (a field's plate and bar, or CONTINUE), for the pointer. */
  rowMeshes(i: number): THREE.Mesh[];
  /** Field `i`'s value bar, where its value is typed in place (keyboardInput.ts `inline`). */
  valueMeshes(i: number): THREE.Mesh[];
}

type Word = THREE.Mesh & { setText(s: string): void; setColour(name: string): void };

/** The panel for `view`, placed on the List's panel plane for `viewpoint`;
 * its meshes' draw order starts at `order`. */
export function createFieldsPanel(view: FieldsView, viewpoint: Viewpoint, order: number): FieldsPanel {
  const n = view.fields.length;
  const L = fieldsLayout(n);
  const place = fieldsPlace(viewpoint, n);
  const group = new THREE.Group();
  group.name = "fieldList";
  group.position.copy(place.origin);
  group.scale.setScalar(place.scale);
  const materials: THREE.ShaderMaterial[] = [];
  const own = <M extends THREE.ShaderMaterial>(m: M): M => { materials.push(m); return m; };
  const add = (geo: THREE.BufferGeometry, m: THREE.Material): THREE.Mesh => {
    const mesh = new THREE.Mesh(geo, m);
    mesh.renderOrder = order++;
    group.add(mesh);
    return mesh;
  };
  const slab = (pts: readonly P2[], c = CHAMFER) => slabGeometry(pts, c);

  const flat = own(slabMaterial("FlatSurfaces"));
  const jewel = own(slabMaterial("JewelSurface02"));
  const dark = own(slabMaterial("DarkSurfaces2"));
  const lit = own(gameHilite("GameHilite_01"));
  lit.side = THREE.DoubleSide;

  // PanelBacking_03 under the whole panel, shaped as the List's own backing is
  // (slice 3's mask backing): 4,20,0 at 240 [data] (mat:154) under a mask
  // whose 50% contour is the frame's outer edge [derived] and whose feather is
  // panel_select's [data] (BACKING_FEATHER, in world units, so / scale). The
  // mask shader reads the mesh's own x and z: the polygon is laid in x, z and
  // turned up into the panel's plane.
  const feather = BACKING_FEATHER / place.scale;
  // The mesh reaches a feather past the contour, where the mask is spent.
  const backingGeo = polygonGeometry(offset(L.backing, -feather)).rotateX(Math.PI / 2);
  const mask = { polygon: L.backing, feather: L.backing.map(() => feather), peak: 1 };
  const backing = add(backingGeo, own(createFilesMaterials({ fieldsBacking: mask }).get("PanelBacking_03", backingGeo, "fieldsBacking")!));
  backing.rotation.x = -Math.PI / 2;
  backing.position.z = -0.01;
  for (const f of L.frame) add(slab(f), flat);
  const hole = own(flatMaterial(DOT_HOLE));
  for (const [x, y] of L.dots) {
    add(polygonGeometry(ring(x, y, DOT_R)), hole);
    add(slab(ring(x, y, DOT_R), DOT_R * 0.3), flat);
  }
  const rows: THREE.Mesh[][] = [];
  const plates: THREE.Mesh[] = [];
  for (const r of L.rows) {
    const plate = add(slab(r.plate), jewel);
    plates.push(plate);
    rows.push([plate, add(slab(r.bar), dark)]);
  }
  const cont = add(slab(L.cont), jewel);
  plates.push(cont);
  rows.push([cont]);

  // The words, after every slab: Heading (its cap from CAP.heading) and Body (dataText, one unit a cap).
  const heading = (s: string, [x, y]: P2, cap: number) => {
    const m = textMesh("heading", s, "NavType", "begin");
    if (!m) return null;
    m.scale.setScalar(cap / CAP.heading);
    m.position.set(x, y, 0);
    m.renderOrder = order++;
    own(m.material as THREE.ShaderMaterial);
    group.add(m);
    return m;
  };
  const body = (s: string, [x, y]: P2, cap: number, justify: "begin" | "middle"): Word => {
    const m = dataText(s, "NavType", justify);
    m.scale.setScalar(cap);
    m.position.set(x, y, 0);
    m.renderOrder = order++;
    own(m.material as THREE.ShaderMaterial);
    group.add(m);
    return m;
  };
  heading(view.title.toUpperCase(), L.title, WORDS.title.cap);
  const labels = L.rows.map((r, i) => heading(view.fields[i]!.label.toUpperCase(), r.label, WORDS.label.cap));
  const values = L.rows.map((r, i) => body(view.fields[i]!.value, r.value, WORDS.value.cap, "begin"));
  const contWord = body("CONTINUE", L.contWord, WORDS.cont.cap, "middle");

  const colour = (m: THREE.Mesh | null, name: string) => {
    const u = (m?.material as THREE.ShaderMaterial | undefined)?.uniforms.colour;
    if (u) u.value.set(...TYPE_COLOURS[name]!.map((v) => v / 255));
  };
  let current = view;
  const show = (v: FieldsView) => {
    current = v;
    plates.forEach((p, i) => { p.material = i === v.selected ? lit : jewel; });
    labels.forEach((w, i) => colour(w, i === v.selected ? "HilightedType" : "NavType"));
    values.forEach((w, i) => w.setText(v.fields[i]?.value ?? ""));
    contWord.setColour(v.selected === n ? "HilightedType" : "NavType");
  };
  show(view);
  return {
    group,
    materials,
    get view() { return current; },
    show,
    rowMeshes: (i) => rows[i] ?? [],
    valueMeshes: (i) => (i < n ? rows[i]!.slice(1) : []),
  };
}

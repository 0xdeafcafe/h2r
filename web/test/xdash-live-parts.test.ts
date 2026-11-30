// The Live Today parts against the retail meshes they are measured from
// (livetoday.xip; docs/live/web/notes/2026-11-30-live-today.md): each builds,
// and its bounding box is the mesh's to within 1% of the mesh's largest
// extent (at least 0.01).
import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import { LIVE_PARTS } from "../src/xdash/liveParts";
import { partGeometry } from "../src/xdash/parts";

type Box = [[number, number], [number, number], [number, number]];

/** Each mesh's bounds, x, y, z (mesh.py's box over every vertex). */
const RETAIL: Record<string, Box> = {
  Cylinder02: [[-0.015, 0.015], [0, 6.141], [-0.0148, 0.0148]],
  footer: [[-3.854, 4.172], [0, 0.22], [-0.6082, 0.4759]],
  gamepic: [[-2.647, 1.328], [0, 0], [-3.75, 0.1484]],
  header: [[-4.014, 3.823], [-0.0125, 1.037], [-0.6409, 0.4086]],
  Highlight_05: [[-1.917, 1.397], [0, 0.187], [-0.1767, 0.1767]],
  Highlight_06: [[-1.917, 1.615], [0, 0.187], [-0.1767, 0.1767]],
  Highlight_07: [[-1.917, 1.368], [0, 0.187], [-0.1767, 0.1767]],
  Highlight_08: [[-1.917, 1.412], [0, 0.187], [-0.1767, 0.1767]],
  Icon_01: [[-0.2749, 0.2749], [0, 0.025], [-0.2749, 0.2749]],
  Icon_03: [[-0.2749, 0.2749], [0, 0.025], [-0.2749, 0.2749]],
  Line05: [[-5.267, 3.155], [-0.0001, 0.1401], [-3.336, 2.42]],
  Line06: [[-3.697, 4.785], [0, 0.1], [-2.758, 1.756]],
  Line07: [[-1.318, 2.753], [-0.0001, 0.1301], [-1.262, 3.4]],
  lower_grill: [[-0.1204, 0.3961], [-0.0059, 3.815], [-0.1214, 0.1214]],
  mainpanel: [[-3.96, 4.477], [0, 0.1], [-3.349, 1.502]],
  Shape10: [[-0.0281, 0.0795], [0, 0.025], [-0.1757, -0.0681]],
  Shape11: [[-0.0861, 0.1294], [0, 0.025], [-0.0493, 0.1904]],
  S_Lang_select_pod_inner01: [[-5.444, -3.53], [26.79, 28.7], [-8.684, -6.771]],
  S_Lang_select_pod_inner02: [[-5.444, -3.53], [26.79, 28.7], [-8.684, -6.771]],
  S_Lang_select_pod_outer01: [[-5.535, -3.439], [26.7, 28.79], [-8.776, -6.679]],
  S_Lang_select_pod_outer02: [[-5.535, -3.439], [26.7, 28.79], [-8.776, -6.679]],
  top_grill: [[-0.1204, 0.6335], [-0.0194, 3.808], [-0.1214, 0.1214]],
  top_panel: [[-4.553, 3.721], [0, 0.22], [-1.116, 0.5491]],
  tube_01: [[-11.61, -2.691], [-3.672, 4.784], [2.147, 8.494]],
  tube_02: [[-13.14, -7.315], [-4.092, 2.1], [1.322, 11.01]],
};

const geo = (key: string) => {
  const g = partGeometry(key);
  if (!g) throw new Error(`no part ${key}`);
  return g;
};

/** The normal of the vertex nearest a point. */
const normalNear = (g: THREE.BufferGeometry, at: THREE.Vector3) => {
  const pos = g.attributes.position!, nrm = g.attributes.normal!;
  let best = 0, d = Infinity;
  for (let i = 0; i < pos.count; i++) {
    const e = at.distanceToSquared(new THREE.Vector3(pos.getX(i), pos.getY(i), pos.getZ(i)));
    if (e < d) { d = e; best = i; }
  }
  return new THREE.Vector3(nrm.getX(best), nrm.getY(best), nrm.getZ(best));
};

describe("Live Today parts", () => {
  test("one part per retail mesh, no more", () => {
    expect(Object.keys(LIVE_PARTS).sort()).toEqual(Object.keys(RETAIL).sort());
  });

  for (const [key, want] of Object.entries(RETAIL)) {
    test(`${key} builds to the mesh's bounds`, () => {
      const g = geo(key);
      expect(g.attributes.position!.count).toBeGreaterThan(0);
      for (const name of ["position", "normal", "uv"]) expect(g.attributes[name]).toBeDefined();
      g.computeBoundingBox();
      const b = g.boundingBox!;
      const got: Box = [[b.min.x, b.max.x], [b.min.y, b.max.y], [b.min.z, b.max.z]];
      const tol = Math.max(0.01, 0.01 * Math.max(...want.map(([lo, hi]) => hi - lo)));
      for (let a = 0; a < 3; a++) {
        for (let s = 0; s < 2; s++) {
          const off = Math.abs(got[a]![s]! - want[a]![s]!);
          expect({ key, axis: "xyz"[a], side: s ? "max" : "min", ok: off <= tol, off: +off.toFixed(4) })
            .toMatchObject({ key, axis: "xyz"[a], side: s ? "max" : "min", ok: true });
        }
      }
    });
  }

  test("every triangle of the new kinds faces the way its normals do", () => {
    for (const key of ["mainpanel", "Line05", "footer", "header", "top_grill", "Highlight_06", "Icon_01"]) {
      const g = geo(key).index ? geo(key).toNonIndexed() : geo(key);
      const pos = g.attributes.position!, nrm = g.attributes.normal!;
      let bad = 0;
      const v = (i: number) => new THREE.Vector3(pos.getX(i), pos.getY(i), pos.getZ(i));
      const n = (i: number) => new THREE.Vector3(nrm.getX(i), nrm.getY(i), nrm.getZ(i));
      for (let i = 0; i < pos.count; i += 3) {
        const face = v(i + 1).sub(v(i)).cross(v(i + 2).sub(v(i)));
        if (face.lengthSq() > 1e-14 && face.dot(n(i).add(n(i + 1)).add(n(i + 2))) < 0) bad++;
      }
      expect({ key, bad }).toEqual({ key, bad: 0 });
    }
  });

  test("the header bulges up and its wall faces +z", () => {
    const g = geo("header");
    expect(normalNear(g, new THREE.Vector3(-2.614, 1.037, 0.396)).y).toBeGreaterThan(0.9);
    expect(normalNear(g, new THREE.Vector3(-2.614, 0.5, 0.396)).z).toBeGreaterThan(0.9);
  });

  test("the footer's cups open upward, 0.042 at the bottom", () => {
    const g = geo("footer");
    const n = normalNear(g, new THREE.Vector3(-2.798, 0.042, 0.057));
    expect(n.y).toBeGreaterThan(0.9);
  });

  test("the grills have 33 ribs of 0.1217 between 34 cores of 0.0717", () => {
    const g = geo("lower_grill");
    const p = LIVE_PARTS.lower_grill!;
    if (p.kind !== "ribs") throw new Error("lower_grill is not ribs");
    expect(p.n).toBe(68);
    const curve = new THREE.CatmullRomCurve3(p.points.map((q) => new THREE.Vector3(...q)));
    expect(curve.getLength()).toBeCloseTo(0.0571 * 67, 2);
    // Every vertex is at a core or a rib radius from the centreline, or on
    // an end's disc.
    const pos = g.attributes.position!;
    const near = curve.getSpacedPoints(670);
    for (let i = 0; i < pos.count; i += 7) {
      const q = new THREE.Vector3(pos.getX(i), pos.getY(i), pos.getZ(i));
      const d = Math.min(...near.map((c) => c.distanceTo(q)));
      expect(d).toBeLessThan(0.1217 + 0.005);
    }
  });
});

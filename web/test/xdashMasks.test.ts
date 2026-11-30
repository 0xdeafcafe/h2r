// The Games screen's mask backings (web/src/xdash/filesMasks.ts): the signed
// distance mask against the polygons measured from memory_files2.xip
// (docs/live/web/notes/2026-11-30-games-backing-masks.md).

import { describe, expect, test } from "bun:test";
import { FEATHER_HALF, MASK_POINTS, MASKS, maskAlpha } from "../src/xdash/filesMasks";
import { BACKINGS } from "../src/xdash/filesMaterials";
import { FILES_GRID_PARTS, FILES_SCENE } from "../src/xdash/filesLayout";
import type { Group, Shape } from "../src/xdash/layout";

const masks = Object.entries(MASKS);

/** Each edge's midpoint and its outward normal (x, z). */
const edges = (polygon: readonly (readonly [number, number])[]) => {
  let area = 0;
  for (let i = 0; i < polygon.length; i++) {
    const [ax, az] = polygon[i]!, [bx, bz] = polygon[(i + 1) % polygon.length]!;
    area += ax * bz - bx * az;
  }
  return polygon.map(([ax, az], i) => {
    const [bx, bz] = polygon[(i + 1) % polygon.length]!;
    const L = Math.hypot(bx - ax, bz - az);
    const s = area > 0 ? 1 : -1;
    return { mid: [(ax + bx) / 2, (az + bz) / 2] as const, n: [(s * (bz - az)) / L, (s * -(bx - ax)) / L] as const, len: L };
  });
};

describe("mask backings", () => {
  test("every mask has one feather per edge and fits the shader", () => {
    for (const [, m] of masks) {
      expect(m.feather.length).toBe(m.polygon.length);
      expect(m.polygon.length).toBeLessThanOrEqual(MASK_POINTS);
      expect(m.peak).toBeGreaterThan(0);
      expect(m.peak).toBeLessThanOrEqual(1);
    }
  });

  test("the smoothstep's 10%-90% run is the feather", () => {
    const s = (x: number) => { const t = (x + FEATHER_HALF) / (2 * FEATHER_HALF); return t * t * (3 - 2 * t); };
    expect(s(-0.5)).toBeCloseTo(0.1, 3);
    expect(s(0.5)).toBeCloseTo(0.9, 3);
    expect(s(0)).toBe(0.5);
  });

  test("the measured peaks: NamePanel_Backing 255, MemMetaBacking2 238", () => {
    expect(MASKS.MEM_L2_header_backing!.peak).toBe(1);
    expect(MASKS.MEM_L2_meta_backinga!.peak).toBeCloseTo(238 / 255, 6);
  });

  for (const [name, m] of masks) {
    test(`${name}: half the peak on the contour, 90% and 10% half a feather in and out`, () => {
      for (const [i, e] of edges(m.polygon).entries()) {
        const f = m.feather[i]!;
        // Only where this edge is the nearest in feather units (not near a
        // corner or a narrower edge): check the edge's own middle.
        const nearest = (x: number, z: number) => {
          let best = Infinity, which = -1;
          for (let j = 0; j < m.polygon.length; j++) {
            const [ax, az] = m.polygon[j]!, [bx, bz] = m.polygon[(j + 1) % m.polygon.length]!;
            const ex = bx - ax, ez = bz - az;
            const t = Math.min(1, Math.max(0, ((x - ax) * ex + (z - az) * ez) / (ex * ex + ez * ez)));
            const d = Math.hypot(x - ax - ex * t, z - az - ez * t) / m.feather[j]!;
            if (d < best) { best = d; which = j; }
          }
          return which;
        };
        const [mx, mz] = e.mid, [nx, nz] = e.n;
        const at = (k: number) => [mx + nx * k * f, mz + nz * k * f] as const;
        expect(maskAlpha(m, mx, mz)).toBeCloseTo(m.peak / 2, 2);
        const inside = at(-0.5), outside = at(0.5);
        if (nearest(...inside) === i) expect(maskAlpha(m, ...inside)).toBeCloseTo(0.9 * m.peak, 2);
        if (nearest(...outside) === i) expect(maskAlpha(m, ...outside)).toBeCloseTo(0.1 * m.peak, 2);
      }
    });
  }

  test("NamePanel_Backing: full deep inside, clear far out, its open end fading over 4-6 units", () => {
    const m = MASKS.MEM_L2_header_backing!;
    expect(maskAlpha(m, 2, -1.2)).toBeCloseTo(1, 3);
    expect(maskAlpha(m, 20, 0)).toBe(0);
    // The long feather down the open end (texture u 0.58-0.83).
    const open = m.feather.slice(6, 15);
    for (const f of open) expect(f).toBeGreaterThan(4);
    for (const f of [...m.feather.slice(0, 6), ...m.feather.slice(15)]) expect(f).toBeLessThan(2);
  });

  test("MemMetaBacking2: flat at 238 over the panel, its bottom-right notch fading", () => {
    const m = MASKS.MEM_L2_meta_backinga!;
    expect(maskAlpha(m, 10, -0.5)).toBeCloseTo(238 / 255, 3);
    expect(maskAlpha(m, 5.6, 2.6)).toBeLessThan(0.5 * m.peak);
  });

  test("the scene's mask backings each have their mask", () => {
    const found: string[] = [];
    const walk = (g: Group | Shape) => {
      if ("geo" in g) { if (BACKINGS[g.mat]?.kind === "mask") found.push(g.geo); return; }
      for (const k of g.kids ?? []) walk(k);
    };
    walk(FILES_SCENE);
    for (const g of Object.values(FILES_GRID_PARTS)) walk(g);
    expect(found.sort()).toEqual(["MEM_L2_header_backing", "MEM_L2_meta_backinga"]);
    for (const geo of found) expect(MASKS[geo]).toBeDefined();
  });

  test("the row panels are plain FlatSurfacesMemory, and firstMURow sits where the retail node does", () => {
    for (const k of ["firstMURow", "firstRow", "secondRow", "otherRow"]) {
      const mats: string[] = [];
      const walk = (g: Group | Shape) => { if ("geo" in g) mats.push(g.mat); else for (const c of g.kids ?? []) walk(c); };
      walk(FILES_GRID_PARTS[k]!);
      expect(mats).toEqual(["FlatSurfacesMemory"]);
    }
    expect(FILES_GRID_PARTS.firstMURow!.t).toEqual([2.8, 0.1, 0.18]);
    expect(FILES_GRID_PARTS.firstMURow!.s).toBeUndefined();
  });
});

import { describe, expect, test } from "bun:test";
import { CD_MASKS, CD_PLAYER_LEVEL, CD_PLAYER_SCENE, type CdNode, knobX, KNOB, TRACK_LINES, trackLineZ, VISIBLE_ROWS } from "../src/xdash/cdPlayerLayout";
import { CD_PLAYER_PARTS } from "../src/xdash/cdPlayerParts";
import { MASK_POINTS } from "../src/xdash/filesMasks";
import { partGeometry } from "../src/xdash/parts";

function* walk(nodes: readonly CdNode[]): Generator<CdNode> {
  for (const n of nodes) {
    yield n;
    if (n.kids) yield* walk(n.kids);
  }
}

describe("the Audio CD player's layout", () => {
  test("the level looks from musicPlayerViewpoint", () => {
    expect(CD_PLAYER_LEVEL.viewpoint.fov).toBe(1.316);
    expect(CD_PLAYER_LEVEL.viewpoint.position).toEqual([-45.23, 54.81, -202.4]);
    expect(CD_PLAYER_LEVEL.shell.scale).toBe(4.3176);
  });

  test("every shape in the scene is a part the engine can make", () => {
    const geos = [...walk(CD_PLAYER_SCENE)].flatMap((n) => (n.shape && "geo" in n.shape ? [n.shape.geo] : []));
    expect(geos.length).toBeGreaterThan(40);
    for (const g of geos) expect([g, partGeometry(g) !== null]).toEqual([g, true]);
  });

  test("every part of this screen is used by the scene", () => {
    const used = new Set([...walk(CD_PLAYER_SCENE)].flatMap((n) => (n.shape && "geo" in n.shape ? [n.shape.geo] : [])));
    for (const k of Object.keys(CD_PLAYER_PARTS)) expect([k, used.has(k)]).toEqual([k, true]);
  });

  test("the list has nine rows of names and numbers the screen fills", () => {
    const defs = [...walk(CD_PLAYER_SCENE)].flatMap((n) => (n.shape && "def" in n.shape && n.shape.def ? [n.shape.def] : []));
    expect(VISIBLE_ROWS).toBe(9);
    for (let i = 1; i <= VISIBLE_ROWS; i++) {
      expect(defs).toContain(`TrackName${i}`);
      expect(defs).toContain(`TrackNum${i}`);
    }
    expect(defs).toContain("TitleText");
    expect(defs).toContain("TrackCountText");
    expect(defs).toContain("MusicTimeText");
  });

  test("the knob runs its slot and stops at the ends", () => {
    expect(knobX(0)).toBe(KNOB.x0);
    expect(knobX(1)).toBeCloseTo(KNOB.x0 + KNOB.travel, 9);
    expect(knobX(0.46)).toBeCloseTo(-1.579 + 0.73 * 0.46, 9);
    expect(knobX(-1)).toBe(KNOB.x0);
    expect(knobX(2)).toBeCloseTo(KNOB.x0 + KNOB.travel, 9);
    expect(knobX(Number.NaN)).toBe(KNOB.x0);
  });

  test("the track lines step down the list, evenly and thin", () => {
    const zs = TRACK_LINES.rows.map((_, i) => trackLineZ(i));
    for (let i = 1; i < zs.length; i++) expect(zs[i]!.z).toBeLessThan(zs[i - 1]!.z);
    for (const z of zs) expect(z.width).toBeCloseTo(zs[0]!.width, 9);
    expect(zs[0]!.width).toBeLessThan(0.2);
  });

  test("the masks fit the engine's mask shader", () => {
    for (const [k, m] of Object.entries(CD_MASKS)) {
      expect([k, m.polygon.length <= MASK_POINTS]).toEqual([k, true]);
      expect(m.feather.length).toBe(m.polygon.length);
      expect(m.peak).toBeGreaterThan(0);
    }
  });
});

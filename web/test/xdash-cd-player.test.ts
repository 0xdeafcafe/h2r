import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import { createCdPlayerScreen, EMPTY_CD_VIEW, INERT } from "../src/xdash/cdPlayer";
import { CD_MASKS, CD_PLAYER_LEVEL, CD_PLAYER_SCENE, type CdNode, knobX, KNOB, TRACK_LINES, trackLineZ, VISIBLE_ROWS } from "../src/xdash/cdPlayerLayout";
import { CD_PLAYER_PARTS } from "../src/xdash/cdPlayerParts";
import { MASK_POINTS } from "../src/xdash/filesMasks";
import { partGeometry } from "../src/xdash/parts";

// The replica's words are painted on canvases: a stand-in, as only the layout matters here.
const ctx: object = new Proxy({}, { get: (_t, k) => (k === "measureText" ? () => ({ width: 10, actualBoundingBoxAscent: 5, actualBoundingBoxDescent: 1 }) : () => ctx), set: () => true });
(globalThis as { document?: unknown }).document ??= { createElement: () => ({ width: 1, height: 1, getContext: () => ctx, style: {} }) };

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

describe("the Audio CD player's level", () => {
  const view = {
    title: "Halo 2", count: "4 Steps", lit: 1, p: 0.46, time: "46%",
    rows: [{ words: "1. Reading the disc", time: "00:21" }, { words: "2. Downloading 18.6 of 31.0 MB", time: "00:04" }, { words: "3. Building for this browser", time: "" }, { words: "4. Starting Halo 2", time: "" }],
  };
  const colourOf = (m: THREE.Mesh) => ((m.material as THREE.ShaderMaterial).uniforms.colour!.value as THREE.Vector4).toArray().map((v) => Math.round(v * 255));

  test("it opens empty, at the level's viewpoint", () => {
    const cd = createCdPlayerScreen();
    expect(cd.view).toEqual(EMPTY_CD_VIEW);
    expect(cd.level.name).toBe("cd");
    expect(cd.level.viewpoint).toBe(CD_PLAYER_LEVEL.viewpoint);
  });

  test("the knob goes where the view's p puts it", () => {
    const cd = createCdPlayerScreen();
    cd.set(view);
    const knob = cd.level.group.getObjectByName("MU_L3_timeslider")!;
    expect(knob.matrix.elements[12]).toBeCloseTo(knobX(0.46), 9);
    cd.set({ ...view, p: 1 });
    expect(knob.matrix.elements[12]).toBeCloseTo(knobX(1), 9);
  });

  test("the lit row is CellEgg/Partsz, the rest Material #1335", () => {
    const cd = createCdPlayerScreen();
    cd.set(view);
    const names = cd.level.group.getObjectByName("TrackNames")!.children.map((o) => o.children[0] as THREE.Mesh);
    expect(colourOf(names[1]!)).toEqual([170, 170, 170, 255]);
    for (const i of [0, 2, 3, 8]) expect(colourOf(names[i]!)).toEqual([76, 162, 0, 200]);
  });

  test("B goes back; A and the transport do nothing", () => {
    const cd = createCdPlayerScreen();
    expect(cd.act("back", 0)).toEqual({ kind: "back" });
    for (const k of ["select", "left", "right", "up", "down"] as const) expect(cd.act(k, 0)).toEqual({ kind: "none" });
    expect(cd.targets().map((t) => t.key)).toEqual(["B"]);
  });

  test("the transport row and A SELECT are drawn at INERT", () => {
    const cd = createCdPlayerScreen();
    for (const name of ["play_buttons", "select1"]) {
      const fades: number[] = [];
      cd.level.group.getObjectByName(name)!.traverse((o) => {
        const m = o as THREE.Mesh;
        if (m.isMesh && m.name !== "MU_select_pod_HL") fades.push((m.material as THREE.ShaderMaterial).uniforms.fade!.value as number);
      });
      expect(fades.length).toBeGreaterThan(3);
      // The A pod's glow keeps its own fade (clear at rest).
      expect(fades.filter((f) => f !== INERT && f !== 0)).toEqual([]);
    }
    // A part shared with the panel keeps its full fade there.
    const header = cd.level.group.getObjectByName("MU_L3_panel_header")!.children[0] as THREE.Mesh;
    expect((header.material as THREE.ShaderMaterial).uniforms.fade!.value).toBe(1);
  });
});

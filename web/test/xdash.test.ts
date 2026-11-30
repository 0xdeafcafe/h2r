import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import { type Group, isShape, MAIN_MENU_SCENE, type Shape } from "../src/xdash/layout";
import { createMaterials, pulse } from "../src/xdash/materials";
import { ATTRACT, LAYOUTS, SLOTS, transformMatrix } from "../src/xdash/menu";
import { partGeometry } from "../src/xdash/parts";
import { HEADING_LETTERS } from "../src/xdash/text";

/** Every shape in a group the retail menu draws, with its group's name. */
function drawn(groups: Group[], hidden: Set<string>): { group: string; shape: Shape }[] {
  const out: { group: string; shape: Shape }[] = [];
  const walk = (g: Group) => {
    if (g.hidden || (g.name && hidden.has(g.name))) return;
    for (const k of g.kids ?? []) {
      if (isShape(k)) out.push({ group: g.name ?? "", shape: k });
      else walk(k);
    }
  };
  groups.forEach(walk);
  return out;
}
const RETAIL_HIDDEN = new Set(["Main_memory_ringpin_4", "Main_pod_backing02", "game_arm01", "game_arm02", "game_arm03", "game_arm04", "game_arm05"]);

describe("the main menu's parts", () => {
  test("every shape the retail menu draws has a part, and every part has finite vertices", () => {
    const missing: string[] = [];
    for (const { shape } of drawn(MAIN_MENU_SCENE, RETAIL_HIDDEN)) {
      if (shape.geo.startsWith("text:")) continue;
      const geo = partGeometry(shape.geo);
      if (!geo) { missing.push(shape.geo); continue; }
      const pos = geo.getAttribute("position");
      expect(pos.count).toBeGreaterThan(0);
      for (let i = 0; i < pos.array.length; i++) expect(Number.isFinite(pos.array[i]!)).toBe(true);
    }
    expect(missing).toEqual([]);
  });

  test("a scene sphere takes its radius from its name", () => {
    const geo = partGeometry("sphere:10.54")!;
    geo.computeBoundingSphere();
    expect(geo.boundingSphere!.radius).toBeCloseTo(10.54, 2);
  });
});

describe("the main menu's materials", () => {
  test("every drawn material has a shader, but for the press glow and the text", () => {
    const materials = createMaterials();
    const none = new Set<string>();
    for (const { shape } of drawn(MAIN_MENU_SCENE, RETAIL_HIDDEN)) {
      if (shape.geo.startsWith("text:")) continue;
      if (!materials.get(shape.mat)) none.add(shape.mat);
    }
    // PanelBacking_01 is only the cell orb's arms' material (hidden at retail).
    expect([...none].filter((m) => m !== "PanelBacking_01")).toEqual([]);
  });

  test("the pulse runs 1 to 0 and back every two seconds", () => {
    expect(pulse(0)).toBeCloseTo(1);
    expect(pulse(1)).toBeCloseTo(0);
    expect(pulse(2)).toBeCloseTo(1);
  });

  test("the press glow is clear at rest, lit by a press and gone 1.25 s later", () => {
    const materials = createMaterials();
    const glow = materials.get("EggGlow") as THREE.ShaderMaterial;
    materials.advance(5);
    expect(glow.uniforms.fade!.value).toBe(0);
    materials.flash(5);
    materials.advance(5);
    expect(glow.uniforms.fade!.value).toBe(1);
    materials.advance(5.625);
    expect(glow.uniforms.fade!.value).toBeCloseTo(0.5);
    materials.advance(6.25);
    expect(glow.uniforms.fade!.value).toBe(0);
  });
});

describe("the main menu's transforms and script", () => {
  test("a transform is translation * rotation * scale, the scale orientation ignored", () => {
    const g = { t: [1, 2, 3] as const, r: [0, 0, 1, Math.PI / 2] as const, s: [2, 3, 4] as const, so: [1, 0, 0, 1] as const };
    const p = new THREE.Vector3(1, 0, 0).applyMatrix4(transformMatrix(g));
    // Scaled to (2, 0, 0), turned a quarter about z to (0, 2, 0), then moved.
    expect(p.x).toBeCloseTo(1);
    expect(p.y).toBeCloseTo(4);
    expect(p.z).toBeCloseTo(3);
  });

  test("the four and five item menus: the script's slots, pin positions and ring turns", () => {
    expect(LAYOUTS[4].map((l) => l.slot)).toEqual([0, 1, 2, 4]);
    expect(LAYOUTS[4].map((l) => l.turn)).toEqual([-0.25, 0, 0.25, 0.5]);
    expect(LAYOUTS[4][1]!.at).toEqual([62.779999, 13.892, 102]);
    expect(LAYOUTS[5].map((l) => l.slot)).toEqual([0, 1, 2, 3, 4]);
    expect(LAYOUTS[5].map((l) => l.turn)).toEqual([-0.25, 0, 0.25, 0.5, 0.75]);
    expect(LAYOUTS[5][4]!.at).toEqual([45.910098, -38.380612, 102]);
    expect(SLOTS.map((s) => s.word)).toEqual(["MEMORY", "MUSIC", "XONLINE", "LAUNCHER", "SETTINGS"]);
  });

  test("the attract starts each group where MainMenuAttract puts it and takes two seconds", () => {
    expect(ATTRACT.fade).toBe(2);
    expect(ATTRACT.from.theMainMenuLevel!.t).toEqual([0, 0, -400]);
    expect(ATTRACT.from.Rotating_Large_X!.t).toEqual([-900, 500, 20]);
    expect(ATTRACT.from.ring!.t).toEqual([400, 0, -180]);
    expect(ATTRACT.from.main_pod!.t).toEqual([-400, 13.4, -300]);
  });
});

describe("the type", () => {
  test("the heading face has every letter the menus use", () => {
    const words = [...SLOTS.map((s) => s.word), "XBOX LIVE", "A", "SIGN IN", "CREATE ACCOUNT", "GAMES", "ESCAPE", "FRIENDS", "MESSAGES"];
    const missing = [...new Set(words.join("").replace(/ /g, ""))].filter((c) => !HEADING_LETTERS.includes(c));
    expect(missing).toEqual([]);
  });
});

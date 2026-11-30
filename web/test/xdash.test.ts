import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import { FILES_GRID, FILES_GRID_PARTS, FILES_SCENE } from "../src/xdash/filesLayout";
import { GridSelection, sampleGames } from "../src/xdash/games";
import { settle } from "../src/xdash/level";
import { ASPECT, ASPECT_WIDE, lens } from "../src/xdash/scene";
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

  test("a bar's far end has the retail mesh's cut corner, with its UVs", () => {
    // mainmenu5.xip music_metapanel, mesh.py: the widest ring runs
    // (-43.63, -8.238) u 0.9584 v 0.1353 to (-44.71, -7.215) u 0.9871 v 0.2879.
    for (const name of ["games_metapanel", "music_metapanel", "settings_text_metapanel"]) {
      const geo = partGeometry(name)!;
      const pos = geo.getAttribute("position"), uv = geo.getAttribute("uv");
      let corner = -1;
      for (let i = 0; i < pos.count; i++) {
        // Nothing in the square corner the cut takes off.
        expect(pos.getX(i) < -44.3 && pos.getZ(i) < -7.9).toBe(false);
        if (Math.abs(pos.getX(i) + 44.71) < 1e-3 && Math.abs(pos.getZ(i) + 7.215) < 1e-3) corner = i;
      }
      expect(corner).toBeGreaterThanOrEqual(0);
      expect(uv.getX(corner)).toBeCloseTo(0.9871, 3);
      expect(Math.abs(uv.getY(corner) - 0.2879)).toBeLessThan(0.004);
    }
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

  test("GameHilite culls back faces, as retail's CULLMODE CCW does", () => {
    expect(createMaterials().get("GameHilite")!.side).toBe(THREE.FrontSide);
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

describe("the Games screen's grid", () => {
  // Titles with 6, 3 and 14 items; the disc row (-1) has none.
  const counts = [6, 3, 14];
  const grid = () => new GridSelection(counts.length, (n) => (n < 0 ? 0 : counts[n]!));

  test("it starts on the disc row, scrolled to the top", () => {
    const g = grid();
    g.selectTitle(-1, 0, true);
    expect([g.title, g.item, g.scroll]).toEqual([-1, -1, 0]);
  });

  test("down selects the next title and scrolls it to the top over a quarter second", () => {
    const g = grid();
    g.selectTitle(-1, 0, true);
    expect(g.down(1)).toBe(true);
    expect(g.title).toBe(0);
    // The disc row: header, one icon row and the gap.
    const s = FILES_GRID.step;
    expect(g.scrollTarget).toBeCloseTo(s.header + s.first + s.gap, 6);
    g.advance(1 + FILES_GRID.scrollTime);
    expect(g.scroll).toBeCloseTo(g.scrollTarget, 6);
    expect(g.scrollStart).toBeNull();
  });

  test("right walks the items, left from the first column returns to the title", () => {
    const g = grid();
    g.selectTitle(0, 0, true);
    expect(g.right()).toBe(true);
    expect(g.item).toBe(0);
    g.right();
    expect(g.item).toBe(1);
    g.left();
    g.left();
    expect([g.item, g.prefColumn]).toEqual([-1, -1]);
  });

  test("the column is kept across titles: down lands in the first row, clamped to the last item", () => {
    const g = grid();
    g.selectTitle(0, 0, true);
    g.right(); g.right(); g.right(); // item 2, column 2
    expect(g.down(0)).toBe(true); // to the second row: item 5 (6 items, clamped)
    expect(g.item).toBe(5);
    expect(g.down(0)).toBe(true); // to title 1, column 1 (the clamped item's)
    expect([g.title, g.item]).toEqual([1, 1]);
  });

  test("going up into a title lands in its last row and scrolls its rows to show it", () => {
    const g = grid();
    g.selectTitle(2, 0, true);
    g.right(); // item 0 of title 2, column 0
    g.up(0); // title 1, last row, column 0
    expect([g.title, g.item]).toEqual([1, 0]);
    g.selectTitle(2, 0, true); // down: first row
    expect(g.item).toBe(0);
    g.down(0); g.down(0); g.down(0); // rows 1, 2 and 3 of 4
    expect(g.item).toBe(12);
    expect(g.iconRowScroll).toBe(1); // rows 1 to 3 shown
  });

  test("unselected titles draw at half strength", () => {
    const g = grid();
    g.selectTitle(0, 0, true);
    expect(g.strength(0, 5)).toBe(1);
    expect(g.strength(1, 5)).toBe(FILES_GRID.restAlpha);
  });

  test("every grid and scene shape has a part", () => {
    const missing: string[] = [];
    for (const g of [FILES_SCENE, ...Object.values(FILES_GRID_PARTS)]) {
      for (const { shape } of drawn([g], new Set())) {
        if (shape.geo.startsWith("text:")) continue;
        if (!partGeometry(shape.geo)) missing.push(shape.geo);
      }
    }
    expect(missing).toEqual([]);
  });

  test("the sample has the disc and Halo 2's five lists", () => {
    const m = sampleGames();
    expect(m.header.title).toBe("HALO 2");
    expect(m.lists.map((l) => l.name)).toEqual(["Game variants", "Map variants", "Cloud saves", "Theater films", "Recent matches"]);
  });
});

describe("the dashboard's lens and flight", () => {
  test("a 4:3 picture and up to the widescreen shape keep the retail 1.5", () => {
    expect(lens(4 / 3)).toEqual({ aspect: ASPECT, tall: 1 });
    expect(lens(1.5)).toEqual({ aspect: ASPECT, tall: 1 });
    expect(lens(16 / 9)).toEqual({ aspect: ASPECT_WIDE, tall: 1 });
  });
  test("a taller window keeps the 4:3 view across and sees more above and below", () => {
    const shape = 0.9, l = lens(shape);
    expect(l.tall).toBeCloseTo((4 / 3) / shape);
    // Across: aspect x tan(fov / 2) x tall is the 4:3 view's ASPECT x tan(fov / 2).
    expect(l.aspect * l.tall).toBeCloseTo(ASPECT);
  });
  test("the flight eases out from 0 to 1", () => {
    expect(settle(0)).toBe(0);
    expect(settle(1)).toBe(1);
    expect(settle(0.5)).toBeCloseTo(0.875);
    // The last quarter second covers only the last 1.6 % of the way.
    expect(1 - settle(0.75)).toBeCloseTo(1 / 64);
  });
});


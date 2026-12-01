// The Settings screen (web/src/xdash/settings.ts, docs/live/web/xdash.md
// "The Settings screen"): retail's list script (x_settings3.xap) and the
// scene's parts. The built level needs a canvas for its words, so it is
// checked by its stills (xdash.html?screen=settings).

import { describe, expect, test } from "bun:test";
import { BACKINGS } from "../src/xdash/filesMaterials";
import { MASKS } from "../src/xdash/filesMasks";
import { isShape, type Group, type Shape } from "../src/xdash/layout";
import { partGeometry } from "../src/xdash/parts";
import { clockWords, sampleSettings, SETTINGS_SHOWN, SettingsSelection } from "../src/xdash/settings";
import { SETTINGS_PARTS } from "../src/xdash/settingsParts";
import { SETTINGS_BARS, SETTINGS_LEVEL, SETTINGS_SCENE, SETTINGS_TEXT_FIT, SETTINGS_WORDS } from "../src/xdash/settingsLayout";

const nodes = new Map<string, Group>();
const shapes: Shape[] = [];
const walk = (g: Group) => {
  if (g.name) nodes.set(g.name, g);
  for (const k of g.kids ?? []) if (isShape(k)) shapes.push(k); else walk(k);
};
walk(SETTINGS_SCENE);

describe("the Settings list (x_settings3.xap)", () => {
  test("six bars; five rows hide bar 6, four rows bars 5 and 6", () => {
    expect(SETTINGS_SHOWN).toBe(6);
    expect(new SettingsSelection(8).bars).toBe(6);
    expect(new SettingsSelection(6).bars).toBe(6);
    expect(new SettingsSelection(5).bars).toBe(5);
    expect(new SettingsSelection(4).bars).toBe(4);
  });

  test("up and down wrap at the ends", () => {
    const s = new SettingsSelection(5);
    s.up();
    expect([s.item, s.scroll, s.button]).toEqual([4, 0, 4]);
    s.down();
    expect([s.item, s.scroll, s.button]).toEqual([0, 0, 0]);
  });

  test("a long list scrolls past the sixth bar and wraps to its end", () => {
    const s = new SettingsSelection(9);
    for (let i = 0; i < 6; i++) s.down();
    expect([s.item, s.scroll, s.button]).toEqual([6, 1, 5]);
    expect(s.arrows).toEqual({ up: true, down: true });
    const t = new SettingsSelection(9);
    t.up();
    expect([t.item, t.scroll, t.button]).toEqual([8, 3, 5]);
    expect(t.arrows).toEqual({ up: true, down: false });
  });

  test("left and right page by six, clamped, and refuse at the ends", () => {
    const s = new SettingsSelection(6);
    expect(s.left()).toBe(false);
    s.down(); s.down();
    expect(s.left()).toBe(true);
    expect(s.item).toBe(0);
    expect(s.right()).toBe(true);
    expect([s.item, s.button]).toEqual([5, 5]);
    expect(s.right()).toBe(false);
    const l = new SettingsSelection(14);
    expect(l.right()).toBe(true);
    expect([l.item, l.scroll, l.button]).toEqual([6, 6, 0]);
  });

  test("a pointer lights only a shown bar with a row", () => {
    const s = new SettingsSelection(5);
    s.point(5);
    expect(s.item).toBe(0);
    s.point(3);
    expect([s.item, s.button]).toEqual([3, 3]);
  });

  test("coming back to a row keeps it in view", () => {
    const s = new SettingsSelection(9);
    s.at(8);
    expect([s.item, s.scroll, s.button]).toEqual([8, 3, 5]);
    s.at(1);
    expect([s.item, s.scroll, s.button]).toEqual([1, 1, 0]);
  });

  test("an empty list stays at row 0", () => {
    const s = new SettingsSelection(0);
    s.at(3);
    expect([s.item, s.scroll, s.button]).toEqual([0, 0, 0]);
  });

  test("the clock's words as the capture shows them", () => {
    expect(clockWords(new Date(2022, 11, 14, 0, 19))).toBe("12/14/2022 12:19 AM");
    expect(clockWords(new Date(2023, 0, 2, 13, 5))).toBe("1/2/2023 1:05 PM");
  });

  test("the sample rows: an admin's six, each with its icon and meta", () => {
    const rows = sampleSettings();
    expect(rows.map((r) => r.label)).toEqual(["Account", "Notifications", "Games", "Event Log", "Server", "Admin"]);
    expect(rows.map((r) => r.icon)).toEqual(["Icon_live", "MonoIcon", "ConsoleIcon", "ClockIcon", "network_icon", "LockIcon"]);
    expect(rows[3]!.meta).toBe("12/14/2022 12:19 AM");
  });
});

describe("the Settings scene (settings3.xip)", () => {
  test("the level is retail's: theSettingsViewpoint and its shell", () => {
    expect(SETTINGS_LEVEL.viewpoint.fov).toBe(1.287);
    [123.3, -0.918, -152.6].forEach((v, i) => expect(SETTINGS_LEVEL.viewpoint.position[i]!).toBeCloseTo(v, 4));
    expect(SETTINGS_LEVEL.shell.scale).toBe(75);
  });

  test("every shape's part exists and builds", () => {
    for (const s of shapes) {
      if (s.geo.startsWith("text:")) continue;
      expect(partGeometry(s.geo)).not.toBeNull();
    }
  });

  test("the bars and words are nodes of the scene, top to bottom", () => {
    const y = (n: string) => nodes.get(n)!.t![1];
    for (const n of [...SETTINGS_BARS, ...SETTINGS_WORDS]) expect(nodes.has(n)).toBe(true);
    for (let i = 1; i < 6; i++) {
      expect(y(SETTINGS_BARS[i]!)).toBeLessThan(y(SETTINGS_BARS[i - 1]!));
      expect(y(SETTINGS_WORDS[i]!)).toBeLessThan(y(SETTINGS_WORDS[i - 1]!));
    }
  });

  test("the tubes' radii are their meshes' (from the ring normals)", () => {
    const r = (n: string) => (SETTINGS_PARTS[n] as { radius: number }).radius;
    expect(r("S_Home_tube_01")).toBeCloseTo(0.118, 3);
    expect(r("S_Home_tube_02")).toBeCloseTo(0.06, 3);
    expect(r("S_Home_tube_03")).toBeCloseTo(0.118, 3);
    expect(r("S_Home_tube_04")).toBeCloseTo(0.06, 3);
  });

  test("the panel backing has its mask", () => {
    const masked = shapes.filter((s) => BACKINGS[s.mat]?.kind === "mask").map((s) => s.geo);
    expect(masked).toEqual(["S_Home_panel_backing"]);
    expect(MASKS.S_Home_panel_backing!.peak).toBeCloseTo(238 / 255, 6);
  });

  test("the text fits: title, rows and meta tab only", () => {
    expect(Object.keys(SETTINGS_TEXT_FIT).sort()).toEqual(["S_Home_text_games", "metaPanel", ...SETTINGS_WORDS].sort());
  });
});

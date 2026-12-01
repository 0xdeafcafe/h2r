import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import { type Group, isShape } from "../src/xdash/layout";
import { ARROW_RIGHT, createLiveScreen, LIVE_LEVEL, LIVE_LIST, MARK_X, LIVE_MENU, LIVE_STATUS, LIVE_WORD, POD_GLOW, pocketScale } from "../src/xdash/live";
import { MATERIALS } from "../src/xdash/falloff";
import { HOVER } from "../src/xdash/materials";
import { LIVE_SCENE } from "../src/xdash/liveLayout";
import { liveTexture } from "../src/xdash/liveTextures";
import { partGeometry } from "../src/xdash/parts";
import { HEADING_LETTERS, TYPE_COLOURS } from "../src/xdash/text";

// The replica's words are painted on canvases: a stand-in, as only the scene matters here.
const ctx: object = new Proxy({}, { get: (_t, k) => (k === "measureText" ? () => ({ width: 10, actualBoundingBoxAscent: 5, actualBoundingBoxDescent: 1 }) : () => ctx), set: () => true });
(globalThis as { document?: unknown }).document ??= { createElement: () => ({ width: 1, height: 1, getContext: () => ctx, style: {} }) };

/** Every mesh shape the scene draws (not hidden, not a word). */
function shapes(g: Group, out: { group: string; geo: string; mat: string }[] = []) {
  if (g.hidden) return out;
  for (const k of g.kids ?? []) {
    if (isShape(k)) { if (!k.geo.startsWith("text:")) out.push({ group: g.name ?? "", geo: k.geo, mat: k.mat }); }
    else shapes(k, out);
  }
  return out;
}

const names = (g: Group, out = new Set<string>()) => {
  if (g.name) out.add(g.name);
  for (const k of g.kids ?? []) if (!isShape(k)) names(k, out);
  return out;
};

const mapOf = (m: THREE.Material) => ((m as THREE.ShaderMaterial).uniforms?.map?.value ?? null) as THREE.Texture | null;

describe("the ACCOUNT screen (Live Today)", () => {
  test("the level is Live Today's: viewpoint and shell [data]", () => {
    expect(LIVE_LEVEL.viewpoint.position).toEqual([102.5, 3.965, -215.8]);
    expect(LIVE_LEVEL.viewpoint.fov).toBe(0.622);
    expect(LIVE_LEVEL.shell.scale).toBe(12.1811);
    expect(LIVE_LEVEL.shell.centre).toEqual([100.6, 5.085, -223.1]);
  });

  test("every bar, word and status line the screen fills is a node of the scene", () => {
    const all = names(LIVE_SCENE);
    for (const { bar, word } of LIVE_MENU) { expect(all.has(bar)).toBe(true); expect(all.has(word)).toBe(true); }
    for (const s of LIVE_STATUS) expect(all.has(s)).toBe(true);
    for (const n of ["text_gamertag", "Text_DATE", "message_Text_01", "select", "back"]) expect(all.has(n)).toBe(true);
  });

  test("every shape the scene draws has a part with finite vertices", () => {
    const missing: string[] = [];
    for (const s of shapes(LIVE_SCENE)) {
      const geo = partGeometry(s.geo);
      if (!geo) { missing.push(`${s.group}:${s.geo}`); continue; }
      const p = geo.getAttribute("position").array;
      expect(p.length).toBeGreaterThan(0);
      for (const v of p) expect(Number.isFinite(v)).toBe(true);
    }
    expect(missing).toEqual([]);
  });

  test("every drawn shape gets a mesh: no material is left unresolved", () => {
    const screen = createLiveScreen();
    let meshes = 0;
    screen.level.group.traverse((o) => { if ((o as THREE.Mesh).isMesh && (o as THREE.Mesh).geometry.getAttribute("position")) meshes++; });
    // The wall's meshes and the words come on top of the scene's shapes.
    expect(meshes).toBeGreaterThanOrEqual(shapes(LIVE_SCENE).length);
    const unresolved = shapes(LIVE_SCENE).filter((s) => !["Tubes", "CellEgg/Parts", "FlatSurfaces", "dark green panels falloff", "grill grey", "grey", "dark green panels", "orangeEggGlow", "button", "highlight", "LiveChrome", "footer", "live header"].includes(s.mat) && !TYPE_COLOURS[s.mat]);
    expect(unresolved).toEqual([]);
  });

  test("the LIVE word's letters are in the heading face", () => {
    for (const c of "LIVE") expect(HEADING_LETTERS.includes(c)).toBe(true);
  });

  test("selection is a texture swap: the lit bar draws highlight, the rest button [data]", () => {
    const screen = createLiveScreen();
    screen.setMenu(["SIGN-IN CODE", "SIGNED IN", "SWITCH ACCOUNT", "SIGN OUT"]);
    for (const i of [0, 2, 3]) {
      screen.select(i);
      expect(screen.selected).toBe(i);
      screen.bars().forEach((meshes, j) => {
        expect(meshes.length).toBeGreaterThan(0);
        for (const m of meshes) expect(mapOf(m.material as THREE.Material)).toBe(liveTexture(j === i ? "highlight" : "button"));
      });
    }
    screen.select(9);
    expect(screen.selected).toBe(3);
  });

  test("the pods are the scene's B and A", () => {
    const { A, B } = createLiveScreen().pods();
    expect(A.length).toBeGreaterThan(0);
    expect(B.length).toBeGreaterThan(0);
  });

  test("a hovered pod's outer shell draws EggGlow at HOVER; the rest keep CellEgg/Parts", () => {
    const screen = createLiveScreen();
    const shell = (k: "A" | "B") => screen.level.group.getObjectByName(POD_GLOW[k])!.children[0] as THREE.Mesh;
    const rest = shell("A").material;
    const eggGlowFront = new THREE.Vector4(...MATERIALS.eggGlow.front.map((v) => v / 255));
    for (const k of ["A", "B"] as const) {
      screen.hover(k);
      const lit = shell(k).material as THREE.ShaderMaterial;
      expect(lit).not.toBe(rest);
      expect((lit.uniforms.front!.value as THREE.Vector4).equals(eggGlowFront)).toBe(true);
      expect(lit.uniforms.fade!.value).toBe(HOVER);
      expect(lit.uniforms.levelAlpha).toBe(screen.level.alpha);
      expect(shell(k === "A" ? "B" : "A").material).toBe(rest);
      // The inner shell and the words never change.
      expect(screen.pods()[k].filter((m) => m.material === lit)).toHaveLength(1);
    }
    screen.hover(null);
    expect(shell("A").material).toBe(rest);
    expect(shell("B").material).toBe(rest);
  });
});

describe("the Live level's list states (FRIENDS, MESSAGES)", () => {
  const ROWS = ["Arbiter", "Johnson", "Cortana", "Miranda Keyes", "Jorge", "Kat", "ADD FRIEND"].map((word, i) => ({ word, mark: i === 0 ? ("request" as const) : i < 4 ? ("online" as const) : null }));
  const visible = (o: THREE.Object3D | undefined) => { for (let p: THREE.Object3D | null | undefined = o; p; p = p.parent) if (!p.visible) return false; return !!o; };
  const named = (s: ReturnType<typeof createLiveScreen>, n: string) => s.level.group.getObjectByName(n);
  const lit = (s: ReturnType<typeof createLiveScreen>) => s.bars().map((ms) => mapOf(ms[0]!.material as THREE.Material) === liveTexture("highlight"));

  test("past four rows the bars scroll one row at a time, as the List [data]", () => {
    const s = createLiveScreen();
    s.setRows(ROWS, 0);
    expect(s.arrows()).toEqual({ up: false, down: true, upLit: false, downLit: false });
    for (let i = 0; i < 3; i++) expect(s.down()).toBe(true);
    expect([s.selected, s.top]).toEqual([3, 0]);
    expect(s.arrows().downLit).toBe(true);
    expect(s.down()).toBe(true);
    expect([s.selected, s.top]).toEqual([4, 1]);
    expect(lit(s)).toEqual([false, false, false, true]);
    while (s.down());
    expect([s.selected, s.top]).toEqual([6, 3]);
    expect(s.arrows()).toEqual({ up: true, down: false, upLit: false, downLit: false });
    expect(s.down()).toBe(false); // no wrap at the end
    for (let i = 0; i < 3; i++) s.up();
    expect([s.selected, s.top]).toEqual([3, 3]);
    expect(s.arrows().upLit).toBe(true);
    expect(visible(named(s, "arrow_up"))).toBe(true);
    expect(visible(named(s, "arrow_down"))).toBe(false);
    while (s.up());
    expect([s.selected, s.top]).toEqual([0, 0]);
    expect(s.up()).toBe(false);
  });

  test("a bar past the rows hides with its word; setMenu keeps four bars", () => {
    const s = createLiveScreen();
    s.setRows([{ word: "NONE YET" }]);
    expect(LIVE_MENU.map(({ bar, word }) => [visible(named(s, bar)), visible(named(s, word))])).toEqual([[true, true], [false, false], [false, false], [false, false]]);
    expect(s.arrows()).toEqual({ up: false, down: false, upLit: false, downLit: false });
    s.setMenu(["SIGN-IN CODE", "", "", ""]);
    expect(LIVE_MENU.every(({ bar }) => visible(named(s, bar)))).toBe(true);
  });

  test("each row's mark is the friend panel's own icon at the bar's centre, one column [derived]", () => {
    const s = createLiveScreen();
    s.setRows(ROWS, 0);
    s.down(); // Johnson, the second bar (preselect would scroll him to the top bar)
    s.level.group.updateMatrixWorld(true);
    const at = (n: string) => new THREE.Vector3().setFromMatrixPosition(named(s, n)!.matrixWorld);
    const barY = LIVE_MENU.map(({ bar }) => new THREE.Box3().setFromObject(named(s, bar)!).getCenter(new THREE.Vector3()).y);
    for (let i = 0; i < 4; i++) {
      const m = at(`mark_${i + 1}`);
      expect(m.x).toBeCloseTo(MARK_X, 5);
      expect(m.y).toBeCloseTo(barY[i]!, 5);
    }
    // Icon_03 marks the request, Icon_02 the friends online; lit on the highlighted bar.
    const meshOf = (n: string) => { let g: THREE.Mesh | null = null; named(s, n)!.traverse((k) => { if (!g && (k as THREE.Mesh).isMesh) g = k as THREE.Mesh; }); return g! as THREE.Mesh; };
    expect(meshOf("mark_1").geometry).toBe(meshOf("Icon_03").geometry);
    expect(meshOf("mark_2").geometry).toBe(meshOf("Icon_02").geometry);
    const colour = (n: string) => ((meshOf(n).material as THREE.ShaderMaterial).uniforms.colour!.value as THREE.Vector4).toArray().map((v) => Math.round(v * 255));
    expect(colour("mark_2")).toEqual([...TYPE_COLOURS.HilightedType!]);
    expect(colour("mark_1")).toEqual([...TYPE_COLOURS.NavType!]);
    // A row without a mark has none; scrolling moves the marks with the rows.
    s.setRows(ROWS, 6);
    expect(named(s, "mark_1")).toBeDefined(); // Miranda Keyes, online
    expect(named(s, "mark_2")).toBeUndefined();
  });

  test("the arrows sit on the end bars where the List puts its own; the marks clear them [derived]", () => {
    const s = createLiveScreen();
    s.setRows(ROWS, 3);
    s.level.group.updateMatrixWorld(true);
    const boxOf = (n: string) => new THREE.Box3().setFromObject(named(s, n)!);
    const bars = LIVE_MENU.map(({ bar }) => boxOf(bar));
    for (const [arrow, bar, dy] of [["arrow_up", bars[0]!, -LIVE_LIST.upDy], ["arrow_down", bars[3]!, LIVE_LIST.downDy]] as const) {
      const a = boxOf(arrow);
      expect(a.max.x).toBeCloseTo(ARROW_RIGHT, 5);
      expect(a.max.x - a.min.x).toBeCloseTo(0.204, 2);
      // Inside its bar, as the List's arrow is inside menubutton_01 / _04.
      expect(a.min.y).toBeGreaterThan(bar.min.y);
      expect(a.max.y).toBeLessThan(bar.max.y);
      expect((a.min.y + a.max.y) / 2 - (bar.min.y + bar.max.y) / 2).toBeCloseTo(dy * LIVE_LIST.barHeight, 3);
    }
    // In bar heights, the List's numbers: right edge 0.652 in from the end.
    expect((130.47 - 129.648) / 1.26).toBeCloseTo(LIVE_LIST.arrowInset, 3);
    // Every bar's far end lies right of the arrows.
    for (const b of bars) expect(b.max.x).toBeGreaterThan(ARROW_RIGHT + 0.2);
    // Icon_01, the widest icon, in the marks' column, clear of the arrows.
    const icon = boxOf("Icon_01");
    expect(MARK_X + (icon.max.x - icon.min.x) / 2).toBeLessThan(ARROW_RIGHT - 0.204);
  });

  test("the pocket names the state; a word past seven letters keeps seven letters' width", () => {
    expect(pocketScale("LIVE")).toBe(LIVE_WORD.scale);
    expect(pocketScale("FRIENDS")).toBe(LIVE_WORD.scale);
    expect(pocketScale("MESSAGES")).toBeCloseTo((LIVE_WORD.scale * 7) / 8, 10);
    const s = createLiveScreen();
    s.setPocket("MESSAGES");
    const words = s.level.group.children.filter((o) => o.name === "pocketWord");
    expect(words.length).toBe(1);
    expect(words[0]!.scale.x).toBeCloseTo(pocketScale("MESSAGES"), 10);
    for (const c of "FRIENDSMESSAGES") expect(HEADING_LETTERS.includes(c)).toBe(true);
  });

  test("the status lines and their icons hide on a single item's state", () => {
    const s = createLiveScreen();
    s.showStatus(false);
    for (const n of [...LIVE_STATUS, "Icon_01", "Icon_02", "Icon_03"]) expect(visible(named(s, n))).toBe(false);
    s.setRows(ROWS, 0); // the marks stay, though their source icons hide
    expect(visible(named(s, "mark_1"))).toBe(true);
    s.showStatus(true);
    for (const n of [...LIVE_STATUS, "Icon_01", "Icon_02", "Icon_03"]) expect(visible(named(s, n))).toBe(true);
  });
});

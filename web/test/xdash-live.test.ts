import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import { type Group, isShape } from "../src/xdash/layout";
import { createLiveScreen, LIVE_LEVEL, LIVE_MENU, LIVE_STATUS } from "../src/xdash/live";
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
});

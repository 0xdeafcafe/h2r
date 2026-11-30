import { describe, expect, test } from "bun:test";
import * as THREE from "three";
import { ACCOUNTS_LEVEL, ACCOUNTS_SCENE, accountRows, BARS, createAccountsScreen, fieldStep, firstRow, ListSelection, LIST_ONLY, STATE_FADE, WAYS_IN } from "../src/xdash/accounts";
import { BACKING_FEATHER, barOutline, CHAMFER, fieldsLayout, fieldsPlace, plateOutline, REC, slimOutline } from "../src/xdash/fieldsLayout";
import { offset, signedArea, slabGeometry } from "../src/xdash/slab";
import { ACCOUNTS_MASKS } from "../src/xdash/accountsParts";
import { MASK_POINTS, maskAlpha } from "../src/xdash/filesMasks";
import { partGeometry } from "../src/xdash/parts";
import { createXdashScene } from "../src/xdash/scene";
import { rowAction, SIGN_IN_TITLE, signInModel } from "../src/dash/accountsModel";

// The replica's words are painted on canvases: a stand-in, as only the layout matters here.
const ctx: object = new Proxy({}, { get: (_t, k) => (k === "measureText" ? () => ({ width: 10, actualBoundingBoxAscent: 5, actualBoundingBoxDescent: 1 }) : () => ctx), set: () => true });
(globalThis as { document?: unknown }).document ??= { createElement: () => ({ width: 1, height: 1, getContext: () => ctx, style: {} }) };

const kept = (...tags: string[]) => tags.map((t) => ({ xuid: `x-${t}`, gamertag: t }));

describe("the List's rows", () => {
  test("the kept accounts, the active one first, then the three ways in", () => {
    const rows = accountRows(kept("Arbiter", "MasterChief", "Cortana"), "x-MasterChief");
    expect(rows.map((r) => r.label)).toEqual(["MasterChief", "Arbiter", "Cortana", "SIGN IN WITH A CODE", "NEW ACCOUNT", "IMPORT ACCOUNT"]);
    expect(rows.map((r) => r.meta ?? null)).toEqual(["signed in", "kept here", "kept here", null, null, null]);
    expect(rows.slice(3).map((r) => r.kind)).toEqual(["code", "new", "import"]);
  });

  test("with no kept account the list is the three ways in", () => {
    expect(accountRows([], null)).toEqual([...WAYS_IN]);
  });

  test("the highlight starts on the first row, or on the row asked for", () => {
    const rows = accountRows(kept("MasterChief"), null);
    expect(firstRow(rows)).toBe(0);
    expect(firstRow(rows, "#create")).toBe(2);
    expect(firstRow(rows, "#recover")).toBe(1);
    expect(firstRow(rows, "gone")).toBe(0);
    const none = accountRows([], null);
    expect(none[firstRow(none)]!.label).toBe("SIGN IN WITH A CODE");
  });

  test("the site's model titles it SIGN IN and carries the emblems", () => {
    const m = signInModel(kept("MasterChief"), "x-MasterChief", (x) => ({ picture: `/e/${x}.png`, fallback: null }));
    expect(m.title).toBe(SIGN_IN_TITLE);
    expect(m.rows[0]!.picture).toBe("/e/x-MasterChief.png");
  });

  test("A on IMPORT ACCOUNT goes to the import page; the ways in to their screens; an account signs in", () => {
    const rows = signInModel(kept("MasterChief"), null).rows;
    expect(rows.map(rowAction)).toEqual([
      { kind: "signIn", xuid: "x-MasterChief" },
      { kind: "fields" },
      { kind: "go", href: "/dash/signup" },
      { kind: "go", href: "/dash/server/import" },
    ]);
  });
});

describe("the List's selection (x_AccountSelection.xap)", () => {
  test("short lists hide their spare bars and show no arrows", () => {
    const s = new ListSelection(3);
    expect(s.bars).toBe(3);
    expect(s.arrows()).toEqual({ up: false, down: false, upLit: false, downLit: false });
    expect(s.up()).toBe(false);
    expect(s.down()).toBe(true);
    expect(s.down()).toBe(true);
    expect(s.index).toBe(2);
    expect(s.down()).toBe(false);
  });

  test("a long list scrolls at the ends of its four bars, the arrows lit on the end bars", () => {
    const s = new ListSelection(9); // six kept accounts and the three ways in
    expect(s.bars).toBe(BARS);
    for (let i = 0; i < 3; i++) s.down();
    expect([s.top, s.bar]).toEqual([0, 3]);
    expect(s.arrows()).toEqual({ up: false, down: true, upLit: false, downLit: true });
    expect(s.down()).toBe(true);
    expect([s.top, s.bar, s.index]).toEqual([1, 3, 4]);
    expect(s.arrows().up).toBe(true);
    while (s.down());
    expect([s.top, s.bar, s.index]).toEqual([5, 3, 8]);
    expect(s.arrows()).toEqual({ up: true, down: false, upLit: false, downLit: false });
    for (let i = 0; i < 3; i++) s.up();
    expect([s.top, s.bar]).toEqual([5, 0]);
    expect(s.arrows().upLit).toBe(true);
    s.up();
    expect([s.top, s.bar, s.index]).toEqual([4, 0, 4]);
  });

  test("preselect scrolls the row into view as UpdatePreselectedAccountSelection does", () => {
    const s = new ListSelection(9);
    s.preselect(2);
    expect([s.top, s.bar]).toEqual([2, 0]);
    s.preselect(7);
    expect([s.top, s.bar]).toEqual([5, 2]);
    const short = new ListSelection(3);
    short.preselect(2);
    expect([short.top, short.bar]).toEqual([0, 2]);
  });

  test("the pointer takes a shown bar only", () => {
    const s = new ListSelection(3);
    expect(s.point(2)).toBe(true);
    expect(s.index).toBe(2);
    expect(s.point(2)).toBe(false);
    expect(s.point(3)).toBe(false);
  });

  test("new rows keep the highlighted row's place, clamped", () => {
    const s = new ListSelection(9);
    s.preselect(8);
    s.resize(4);
    expect(s.index).toBe(3);
  });
});

describe("the List as a level", () => {
  test("every part the scene names is built, and the mask fits the shader", () => {
    const geos = new Set<string>();
    const walk = (n: (typeof ACCOUNTS_SCENE)[number]) => {
      const sh = n.shape;
      if (sh && "geo" in sh) geos.add(sh.geo);
      for (const k of n.kids ?? []) walk(k);
    };
    ACCOUNTS_SCENE.forEach(walk);
    for (const g of geos) expect([g, partGeometry(g) !== null]).toEqual([g, true]);
    expect(ACCOUNTS_MASKS.as_panel_backing!.polygon.length).toBeLessThanOrEqual(MASK_POINTS);
  });

  test("bars, words and arrows follow the selection; A picks the row, B goes back", () => {
    const rows = accountRows(kept("A1", "A2", "A3", "A4", "A5", "A6"), "x-A1");
    const l = createAccountsScreen({ title: "SIGN IN", rows });
    l.enter(0);
    expect(l.targets().filter((t) => t.key.startsWith("bar:")).length).toBe(4);
    expect(l.targets().some((t) => t.key === "down")).toBe(true);
    expect(l.targets().some((t) => t.key === "up")).toBe(false);
    for (let i = 0; i < 8; i++) l.act("down", 0);
    const out = l.act("select", 0);
    expect(out.kind === "pick" && out.row.label).toBe("IMPORT ACCOUNT");
    expect(l.targets().some((t) => t.key === "up")).toBe(true);
    expect(l.act("back", 0).kind).toBe("back");
    l.setModel({ title: "SIGN IN", rows: accountRows([], null) });
    expect(l.targets().filter((t) => t.key.startsWith("bar:")).length).toBe(3);
    expect(l.row?.label).toBe("IMPORT ACCOUNT");
  });

  test("the scene flies to the List and back, starting on the row asked for", () => {
    const x = createXdashScene();
    x.accounts().setModel({ title: "SIGN IN", rows: accountRows(kept("MasterChief"), null) });
    x.update(0);
    x.goTo("accounts", "#create");
    expect(x.moving).toBe(true);
    x.update(1.01);
    expect(x.screen).toBe("accounts");
    expect(x.moving).toBe(false);
    expect(x.accounts().row?.label).toBe("NEW ACCOUNT");
    expect(x.pods().map((p) => p.key).sort()).toEqual(["A", "B"]);
    x.goTo("menu");
    x.update(2.02);
    expect(x.screen).toBe("menu");
  });
});

describe("the field list (SIGN IN WITH A CODE)", () => {
  test("up and down run GAMERTAG, SIGN-IN CODE, CONTINUE, without wrapping", () => {
    expect(fieldStep(0, "up", 2)).toBeNull();
    expect(fieldStep(0, "down", 2)).toBe(1);
    expect(fieldStep(1, "down", 2)).toBe(2);
    expect(fieldStep(2, "down", 2)).toBeNull();
  });

  test("the plate is 14.5 h with a 45-degree chevron; the bar nests under it", () => {
    const p = plateOutline();
    expect(Math.max(...p.map(([x]) => x))).toBe(REC.L);
    expect(p).toContainEqual([REC.L, 0.5]);
    const b = barOutline();
    // its top 0.07 under the plate, 1.06 tall
    expect(Math.max(...b.filter(([x]) => x < 5).map(([, y]) => y))).toBeCloseTo(-REC.gap, 6);
    expect(Math.min(...b.map(([, y]) => y))).toBeCloseTo(-REC.gap - REC.bar, 6);
    const s = slimOutline(0, 0, REC.contL, REC.contH);
    expect(Math.max(...s.map(([x]) => x)) - Math.min(...s.map(([x]) => x))).toBeCloseTo(REC.contL, 6);
  });

  test("two fields, a pitch of 2.35 h, CONTINUE in the bottom strip under the last bar", () => {
    const L = fieldsLayout(2);
    expect(L.rows.length).toBe(2);
    expect(L.rows[0]!.plate[0]![1] - L.rows[1]!.plate[0]![1]).toBeCloseTo(REC.pitch, 6);
    const lastBarBottom = Math.min(...L.rows[1]!.bar.map(([, y]) => y));
    const contTop = Math.max(...L.cont.map(([, y]) => y));
    const strip = L.frame[2]!;
    expect(contTop).toBeLessThan(lastBarBottom);
    expect(Math.max(...strip.map(([, y]) => y))).toBeCloseTo(lastBarBottom - REC.toStrip, 6);
    expect(contTop).toBeCloseTo(lastBarBottom - REC.toStrip - REC.contTop, 6);
  });

  test("the backing: PanelBacking_03's mask under the whole panel, panel_select's feather", () => {
    const L = fieldsLayout(2);
    expect(L.backing.length).toBeLessThanOrEqual(MASK_POINTS);
    expect(BACKING_FEATHER).toBeCloseTo(0.8465, 4);
    const mask = { polygon: L.backing, feather: L.backing.map(() => 0.8), peak: 1 };
    // Solid well inside the header, the well, the bracket and the strip; spent well outside.
    for (const [x, y] of [[5, 1.2], [5, -1.5], [15.85, -2], [5, L.box[1] + 0.9], [12, -3.6]] as const) expect(maskAlpha(mask, x, y)).toBeGreaterThan(0.98);
    for (const [x, y] of [[5, 3.6], [17.6, -1], [-3.5, -1]] as const) expect(maskAlpha(mask, x, y)).toBeLessThan(0.01);
  });

  test("placed on the List's panel plane, its box centred on the picture's height", () => {
    const { origin, scale } = fieldsPlace(ACCOUNTS_LEVEL.viewpoint);
    expect(origin.z).toBeCloseTo(-166.3, 4);
    const cam = new THREE.PerspectiveCamera(60, 1.5, 0.1, 1000);
    const [x, y, z, a] = ACCOUNTS_LEVEL.viewpoint.orientation;
    cam.position.set(...ACCOUNTS_LEVEL.viewpoint.position);
    cam.quaternion.setFromAxisAngle(new THREE.Vector3(x, y, z).normalize(), a);
    cam.fov = THREE.MathUtils.radToDeg(ACCOUNTS_LEVEL.viewpoint.fov);
    cam.updateProjectionMatrix();
    cam.updateMatrixWorld(true);
    const [x0, y0, x1, y1] = fieldsLayout(2).box;
    const ys = [[x0, y0], [x1, y0], [x0, y1], [x1, y1]].map(([px, py]) => new THREE.Vector3(origin.x + px! * scale, origin.y + py! * scale, origin.z).project(cam).y);
    expect((Math.min(...ys) + Math.max(...ys)) / 2).toBeCloseTo(0, 2);
  });

  test("a slab: the front face inset by the chamfer, facing the eye; the band turned to the 0.555 normal", () => {
    const sq = [[0, 0], [10, 0], [10, 1], [0, 1]] as const;
    expect(signedArea(offset(sq, 0.1))).toBeCloseTo(9.8 * 0.8, 6);
    const g = slabGeometry(sq, CHAMFER);
    const n = g.getAttribute("normal");
    const zs = new Set<number>();
    for (let i = 0; i < n.count; i++) zs.add(Math.round(n.getZ(i) * 1000) / 1000);
    expect([...zs].sort()).toEqual([0.555, 1]);
  });

  test("the List's state: A on a field or CONTINUE, B out; the List's own parts fade out over 0.25 s", () => {
    const l = createAccountsScreen({ title: "SIGN IN", rows: accountRows(kept("MasterChief"), null) });
    l.enter(0);
    l.advance(10);
    l.showFields(10, ["", ""], 0);
    expect(l.state).toBe("fields");
    expect(l.targets().filter((t) => t.key.startsWith("bar:")).length).toBe(3);
    expect(l.act("select", 10)).toEqual({ kind: "field", index: 0 });
    expect(l.act("down", 10).kind).toBe("moved");
    expect(l.act("down", 10).kind).toBe("moved");
    expect(l.act("down", 10).kind).toBe("none");
    expect(l.act("select", 10)).toEqual({ kind: "continue" });
    expect(l.point(0)).toBe(true);
    expect(l.fields.selected).toBe(0);
    l.setFields(["MasterChief", "123 456"], 2);
    expect(l.fields.fields.map((f) => f.value)).toEqual(["MasterChief", "123 456"]);
    // the tubes and the Live icon hide once the crossfade ends
    const tubes = l.level.group.getObjectByName("tube_03")!;
    l.advance(10 + STATE_FADE / 2);
    expect(tubes.visible).toBe(true);
    l.advance(10 + STATE_FADE);
    expect(tubes.visible).toBe(false);
    expect(l.level.group.getObjectByName("Icon_live")!.visible).toBe(false);
    expect(l.level.group.getObjectByName("fieldList")!.visible).toBe(true);
    expect(l.act("back", 11).kind).toBe("back");
    l.showList(11, "#recover");
    expect(l.state).toBe("list");
    expect(l.row?.label).toBe("SIGN IN WITH A CODE");
    l.advance(11 + STATE_FADE);
    expect(tubes.visible).toBe(true);
    expect(l.level.group.getObjectByName("fieldList")!.visible).toBe(false);
    expect([...LIST_ONLY].every((n) => l.level.group.getObjectByName(n))).toBe(true);
  });
});

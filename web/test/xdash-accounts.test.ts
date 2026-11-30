import { describe, expect, test } from "bun:test";
import { ACCOUNTS_SCENE, accountRows, BARS, createAccountsScreen, firstRow, ListSelection, WAYS_IN } from "../src/xdash/accounts";
import { ACCOUNTS_MASKS } from "../src/xdash/accountsParts";
import { MASK_POINTS } from "../src/xdash/filesMasks";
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
      { kind: "go", href: "/dash/recover" },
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

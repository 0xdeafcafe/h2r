// A list's selection after its items change underneath it: picked again by
// identity, never by the old index (docs/live/web/xdash/main-menu.md, "The
// selection"; accounts.md; xdash.md, the Games screen).
import { describe, expect, test } from "bun:test";
import { accountRows, createAccountsScreen, keptRow } from "../src/xdash/accounts";
import { DISC, gridPlace, type GamesItem, type GamesModel } from "../src/xdash/games";
import { createXdashScene } from "../src/xdash/scene";
import { keptItem, menuFor, MENU_WORDS } from "../src/dash/menu";

// The replica's words are painted on canvases: a stand-in, as only the layout matters here.
const ctx: object = new Proxy({}, { get: (_t, k) => (k === "measureText" ? () => ({ width: 10, actualBoundingBoxAscent: 5, actualBoundingBoxDescent: 1 }) : () => ctx), set: () => true });
(globalThis as { document?: unknown }).document ??= { createElement: () => ({ width: 1, height: 1, getContext: () => ctx, style: {} }) };

const kept = (...tags: string[]) => tags.map((t) => ({ xuid: `x-${t}`, gamertag: t }));

describe("the main menu's item after its items change", () => {
  test("signing in: an item still there stays; a gone one takes the flow's landing, else the first", () => {
    const out = menuFor(false), inn = menuFor(true);
    expect(keptItem(inn, "games")).toBe("games");
    expect(keptItem(inn, "signin", "settings")).toBe("settings");
    expect(keptItem(inn, "signin")).toBe("games");
    // Signing out: FRIENDS is gone, the fallback must be one of the four.
    expect(keptItem(out, "friends", "messages")).toBe("signin");
    expect(keptItem(out, "escape")).toBe("escape");
  });

  test("the replica rebuilds its items on the page's pick, even while a layer owns the input", () => {
    const x = createXdashScene();
    x.update(0);
    x.select(0);
    // Wait over the level (the sign-in's request): select is refused...
    x.layers.get("wait")!.show(0);
    x.select(3);
    expect(x.selected).toBe(0);
    // ...but the new items take the pick with them.
    const words = menuFor(true).map((id) => MENU_WORDS[id]);
    x.setItems(words, undefined, menuFor(true).indexOf("settings"));
    expect(x.selected).toBe(3);
    // Without a pick, the old index, clamped.
    x.setItems(menuFor(false).map((id) => MENU_WORDS[id]));
    expect(x.selected).toBe(3);
  });
});

describe("the account List's row after its rows change", () => {
  test("the same row by key, else where the List starts", () => {
    const before = accountRows(kept("A1", "A2"), "x-A1");
    const after = accountRows(kept("A0", "A1", "A2"), "x-A0");
    expect(keptRow(before, 1, after)).toBe(after.findIndex((r) => r.key === "x-A2"));
    // A forgotten account: not the row that slid under its index, the first.
    expect(keptRow(before, 1, accountRows(kept("A1"), "x-A1"))).toBe(0);
  });

  test("setModel keeps the highlighted row by key, and falls back to the first", () => {
    const l = createAccountsScreen({ title: "SIGN IN", rows: accountRows(kept("A1", "A2", "A3"), "x-A1") });
    l.enter(0);
    l.act("down", 0);
    expect(l.row?.label).toBe("A2");
    // An account signs in at the top: A2 stays highlighted where it went.
    l.setModel({ title: "SIGN IN", rows: accountRows(kept("A0", "A1", "A2", "A3"), "x-A0") });
    expect(l.row?.label).toBe("A2");
    // A2 forgotten: the first row, not A3 sliding into its place.
    l.setModel({ title: "SIGN IN", rows: accountRows(kept("A0", "A1", "A3"), "x-A0") });
    expect(l.index).toBe(0);
  });

  test("the field list's value bars are targets, for the inputs typed in place", () => {
    const l = createAccountsScreen({ title: "SIGN IN", rows: accountRows([], null) });
    l.enter(0);
    expect(l.targets().some((t) => t.key.startsWith("value:"))).toBe(false);
    l.showFields(0, ["", ""], 0);
    const values = l.targets().filter((t) => t.key.startsWith("value:"));
    expect(values.map((t) => t.key)).toEqual(["value:0", "value:1"]);
    for (const t of values) expect(t.meshes.length).toBe(1);
  });
});

describe("the Games grid's place after its model changes", () => {
  const item = (key: string): GamesItem => ({ key, name: key, lines: [] });
  const model = (lists: [string, string[]][]): GamesModel => ({
    header: { title: "HALO 2", line: "" },
    disc: { name: "HALO 2", badge: "H2", lines: [], items: [item("play")] },
    lists: lists.map(([key, items]) => ({ key, name: key, badge: key, lines: [], items: items.map(item) })),
  });

  test("the same title and item by key, wherever they moved", () => {
    const m = model([["saves", ["s1"]], ["films", ["f1", "f2", "f3"]]]);
    expect(gridPlace(m, "films", "f2")).toEqual({ title: 1, item: 1 });
    expect(gridPlace(m, DISC, "play")).toEqual({ title: -1, item: 0 });
    // The films list first now, and f2 after a new film.
    const n = model([["films", ["f0", "f1", "f2", "f3"]], ["saves", ["s1"]]]);
    expect(gridPlace(n, "films", "f2")).toEqual({ title: 0, item: 2 });
  });

  test("a gone item leaves its title selected; a gone title, the disc", () => {
    const m = model([["saves", ["s1"]], ["films", ["f1"]]]);
    expect(gridPlace(m, "films", "f9")).toEqual({ title: 1, item: -1 });
    expect(gridPlace(m, "maps", "m1")).toEqual({ title: -1, item: -1 });
    expect(gridPlace(m, "saves")).toEqual({ title: 0, item: -1 });
  });

  test("the screen's selection follows its item when a list comes in above it", () => {
    const x = createXdashScene();
    const g = x.games();
    g.setModel(model([["saves", ["s1"]], ["films", ["f1", "f2"]]]));
    g.point({ title: 1, item: 1 }, 0);
    expect([g.title, g.item]).toEqual([1, 1]);
    g.setModel(model([["maps", ["m1"]], ["saves", ["s1"]], ["films", ["f0", "f1", "f2"]]]));
    expect([g.title, g.item]).toEqual([2, 2]);
    g.setModel(model([["maps", ["m1"]]]));
    expect([g.title, g.item]).toEqual([-1, -1]);
  });
});

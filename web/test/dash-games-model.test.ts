import { describe, expect, test } from "bun:test";
import { type Glyph, GridSelection, lineSlots } from "../src/xdash/games";
import { BOX_ART_CROP, CLOUD_KINDS, DISC_LINES, GLYPH_ART, gamesModelFrom, PICK, playedLine } from "../src/dash/gamesModel";

const base = { disc: null, boxArt: "cover.webp", signedIn: false, playedMs: null, saves: [], day: () => "1 Dec 2026" };
const save = (key: string, variant: boolean) => ({ key, title: null, size: 16384 * 3, modified: 0, picture: null, variant });

describe("the Games screen's model", () => {
  const firstLine = (m: ReturnType<typeof gamesModelFrom>) => m.disc.items!.filter((i) => !i.inert).map((i) => i.key);
  test("one row, Halo 2, under the header GAMES", () => {
    const m = gamesModelFrom(base);
    expect(m.header.title).toBe("GAMES");
    expect(m.lists).toEqual([]);
    expect(m.disc).toMatchObject({ name: "Halo 2", picture: "cover.webp", crop: BOX_ART_CROP, lines: DISC_LINES.none });
  });
  test("its first line: open an ISO and the stats site side by side", () => {
    expect(firstLine(gamesModelFrom(base))).toEqual([PICK.open, PICK.uplink]);
  });
  test("with a disc remembered: play, the editor and the stats site", () => {
    const m = gamesModelFrom({ ...base, disc: { name: "halo2.iso" } });
    expect(firstLine(m)).toEqual([PICK.play, PICK.editor, PICK.uplink]);
    expect(m.disc.lines).toEqual(DISC_LINES.ready("halo2.iso"));
  });
  test("signed out, its next line is each kind the cloud keeps, read only", () => {
    const m = gamesModelFrom(base);
    expect(m.header.line).toBe("NOT SIGNED IN");
    const cloud = m.disc.items!.filter((i) => i.inert);
    expect(cloud.map((i) => i.glyph)).toEqual(CLOUD_KINDS.map((k) => k.glyph));
    expect(cloud.map((i) => !!i.newLine)).toEqual([true, false, false, false]);
    expect(lineSlots(m.disc.items!).map((i) => i?.key ?? null)).toEqual([PICK.open, PICK.uplink, null, null, ...CLOUD_KINDS.map((k) => `kind:${k.key}`)]);
  });
  test("signed in, its next line is the player's saves, a variant with its own icon, read only", () => {
    const m = gamesModelFrom({ ...base, signedIn: true, playedMs: 41 * 3_600_000, saves: [save("a", false), save("b", true)] });
    expect(m.header.line).toBe("41 HOURS PLAYED");
    const cloud = m.disc.items!.filter((i) => i.inert);
    expect(cloud.map((i) => [i.key, i.glyph, !!i.newLine])).toEqual([["save:a", "save", true], ["save:b", "variant", false]]);
    expect(cloud[0]!.lines).toEqual(["1 Dec 2026", "3 blocks"]);
  });
  test("each badge takes its kind's picture from the game's menus when the server has it", () => {
    const have = new Set(Object.values(GLYPH_ART).filter((k) => k !== "menu/live/variants"));
    const art = (g: Glyph) => {
      const key = GLYPH_ART[g];
      return key && have.has(key) ? `/art/game/${key}.png` : null;
    };
    const m = gamesModelFrom({ ...base, disc: { name: "halo2.iso" }, art });
    const byKey = Object.fromEntries(m.disc.items!.map((i) => [i.key, i.art ?? null]));
    expect(byKey[PICK.play]).toBe("/art/game/menu/profile/controller.png");
    expect(byKey[PICK.uplink]).toBe("/art/game/menu/live_menu/standings.png");
    expect(byKey["kind:profiles"]).toBe("/art/game/menu/profile/appearance.png");
    expect(byKey["kind:campaign"]).toBe("/art/game/menu/difficulty/heroic.png");
    expect(byKey["kind:settings"]).toBe("/art/game/menu/difficulty/legendary.png");
    // The editor has no picture in the game's menus; a picture the server
    // lacks leaves the glyph.
    expect(byKey[PICK.editor]).toBeNull();
    expect(byKey["kind:variants"]).toBeNull();
    // Without the game's art, no badge has one.
    expect(gamesModelFrom(base).disc.items!.every((i) => i.art === undefined)).toBe(true);
  });
  test("the header counts the hours played", () => {
    expect(playedLine(null)).toBe("NOT SIGNED IN");
    expect(playedLine(35 * 60_000)).toBe("35 MINUTES PLAYED");
    expect(playedLine(41 * 3_600_000 + 5)).toBe("41 HOURS PLAYED");
    expect(playedLine(3_600_000)).toBe("1 HOUR PLAYED");
  });
});

describe("a row's lines on the grid", () => {
  const thing = (key: string, newLine = false) => ({ key, name: key, lines: [], newLine });
  test("a thing on a new line pads the row before it", () => {
    expect(lineSlots([thing("a"), thing("b", true)]).map((i) => i?.key ?? null)).toEqual(["a", null, null, null, "b"]);
    expect(lineSlots([thing("a", true)]).map((i) => i?.key)).toEqual(["a"]);
  });
  test("the selection steps over the empty slots", () => {
    const slots = lineSlots([thing("a"), thing("b"), thing("c"), thing("d", true), thing("e"), thing("f"), thing("g")]);
    const sel = new GridSelection(0, () => slots.length, (_n, i) => slots[i] === null);
    sel.selectTitle(-1, 0, true);
    sel.item = 0; sel.prefColumn = 0;
    sel.right(); sel.right();
    expect(sel.item).toBe(2);
    expect(sel.right()).toBe(false);
    sel.down(0);
    expect(sel.item).toBe(6);
    sel.right();
    expect(sel.item).toBe(7);
    sel.up(0);
    expect(sel.item).toBe(2);
  });
});

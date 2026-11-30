import { describe, expect, test } from "bun:test";
import { BOX_ART_CROP, DISC_LINES, gamesModelFrom, PICK, playedLine } from "../src/dash/gamesModel";

const base = { disc: null, boxArt: "cover.webp", signedIn: false, playedMs: null, matches: [], saves: [], day: () => "1 Dec 2026" };

describe("the Games screen's model", () => {
  test("signed out: the disc and the stats site, one badge each", () => {
    const m = gamesModelFrom(base);
    expect(m.header.line).toBe("NOT SIGNED IN");
    expect(m.disc.items).toEqual([expect.objectContaining({ key: PICK.open, glyph: "disc" })]);
    expect(m.disc.lines).toEqual(DISC_LINES.none);
    expect(m.lists).toHaveLength(1);
    expect(m.lists[0]).toMatchObject({ key: PICK.stats, name: "Halo 2 stats" });
    expect(m.lists[0]!.items).toEqual([expect.objectContaining({ key: PICK.uplink, glyph: "stats" })]);
  });
  test("a remembered disc's badge plays it", () => {
    const m = gamesModelFrom({ ...base, disc: { name: "halo2.iso" } });
    expect(m.disc.items![0]!.key).toBe(PICK.play);
    expect(m.disc.lines).toEqual(DISC_LINES.ready("halo2.iso"));
  });
  test("signed in: one Halo 2 section, Uplink then saves then matches, each kind its icon", () => {
    const m = gamesModelFrom({
      ...base,
      signedIn: true,
      playedMs: 41 * 3_600_000,
      matches: [{ key: "g1", map: "Lockout", type: "Slayer", ended: "just now" }],
      saves: [{ key: "abc", title: "Campaign", size: 16384 * 3, modified: 0, picture: null }],
    });
    expect(m.header.line).toBe("41 HOURS PLAYED");
    expect(m.lists).toHaveLength(1);
    const h = m.lists[0]!;
    expect(h).toMatchObject({ key: PICK.halo2, name: "Halo 2", picture: "cover.webp", crop: BOX_ART_CROP });
    expect(h.items.map((i) => [i.key, i.glyph])).toEqual([[PICK.uplink, "stats"], ["save:abc", "save"], ["match:g1", "match"]]);
    expect(h.items[1]!.lines).toEqual(["1 Dec 2026", "3 blocks"]);
  });
  test("the header counts the hours played", () => {
    expect(playedLine(null)).toBe("NOT SIGNED IN");
    expect(playedLine(35 * 60_000)).toBe("35 MINUTES PLAYED");
    expect(playedLine(41 * 3_600_000 + 5)).toBe("41 HOURS PLAYED");
    expect(playedLine(3_600_000)).toBe("1 HOUR PLAYED");
  });
});

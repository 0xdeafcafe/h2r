import { describe, expect, test } from "bun:test";
import { LIVE_LEVEL } from "../src/xdash/live";
import { depthOf, liveMessageDepth, matchScale, NOTICE_NODES, NOTICE_PLACE, noticeAnchor, noticeDrop, noticeLines } from "../src/xdash/notice";
import { MAIN_MENU } from "../src/xdash/scene";
import { BODY_CAP } from "../src/xdash/text";

/** A stand-in for the data face: every character half a cap wide. */
const half = (s: string) => s.length * 0.5;

describe("the main menu's server line and message of the day", () => {
  test("the message sits ahead of Live Today's viewpoint", () => {
    expect(liveMessageDepth()).toBeGreaterThan(5);
    expect(liveMessageDepth()).toBeLessThan(20);
    expect(depthOf(LIVE_LEVEL.viewpoint, LIVE_LEVEL.viewpoint.position)).toBeCloseTo(0, 9);
  });

  test("matchScale keeps a size's share of the picture between viewpoints", () => {
    expect(matchScale(MAIN_MENU, 10, MAIN_MENU, 10)).toBeCloseTo(1, 9);
    expect(matchScale(MAIN_MENU, 10, MAIN_MENU, 20)).toBeCloseTo(2, 9);
    // From the narrow Live Today lens to the menu's wide one, at one depth: bigger.
    const k = matchScale(LIVE_LEVEL.viewpoint, 10, MAIN_MENU, 10);
    expect(k).toBeCloseTo(Math.tan(MAIN_MENU.fov / 2) / Math.tan(LIVE_LEVEL.viewpoint.fov / 2), 9);
    expect(k).toBeGreaterThan(1);
  });

  test("the block's middle is at the A pod's middle, its left at the orb's left", () => {
    const a = noticeAnchor({ x0: 0.25, y0: 0.2, x1: 0.46, y1: 0.62 }, { x0: 0.64, y0: 0.78, x1: 0.68, y1: 0.84 });
    expect(a.x0).toBe(0.25);
    expect(a.y).toBeCloseTo(0.81, 9);
    expect(a.x1).toBeCloseTo(0.64 - NOTICE_PLACE.gap, 9);
  });

  test("Live Today's sizes and baselines, scaled; the block centred on y 0", () => {
    const k = 2;
    const lines = noticeLines("mock.h2live.local • 1 live • 13 online", "welcome", k, 100, half);
    expect(lines.map((l) => l.text)).toEqual(["mock.h2live.local • 1 live • 13 online", "welcome"]);
    expect(lines[0]!.scale).toBeCloseTo(NOTICE_NODES.server.scale * k, 9);
    expect(lines[1]!.scale).toBeCloseTo(NOTICE_NODES.motd.scale * k, 9);
    expect(lines[0]!.y - lines[1]!.y).toBeCloseTo((NOTICE_NODES.server.baseline - NOTICE_NODES.motd.baseline) * k, 9);
    const top = lines[0]!.y + BODY_CAP * lines[0]!.scale;
    expect((top + lines[1]!.y) / 2).toBeCloseTo(0, 9);
  });

  test("the server's line wraps at the room and is never cut", () => {
    const server = "a-very-long-server-name.example • 1 live • 13 online";
    const room = 3;
    const lines = noticeLines(server, "", 1, room, half);
    expect(lines.length).toBeGreaterThan(1);
    expect(lines.map((l) => l.text).join(" ")).toBe(server);
  });

  test("the message wraps at 10.5 node units or the room, and keeps 8 lines", () => {
    const motd = Array.from({ length: 80 }, (_, i) => `w${i}`).join(" ");
    const wide = noticeLines("", motd, 1, 1000, half);
    expect(wide.length).toBe(8);
    expect(wide[7]!.text.endsWith("…")).toBe(true);
    const max = NOTICE_NODES.motd.width / BODY_CAP;
    for (const l of wide) expect(half(l.text)).toBeLessThanOrEqual(max);
    const room = 1;
    const narrow = noticeLines("", "one two three four", 1, room, half);
    const maxNarrow = room / NOTICE_NODES.motd.scale / BODY_CAP;
    for (const l of narrow) if (l.text.includes(" ")) expect(half(l.text)).toBeLessThanOrEqual(maxNarrow);
  });

  test("a block too tall moves down to the lowest bar's bottom, never up", () => {
    expect(noticeDrop(1, 2)).toBe(0);
    expect(noticeDrop(3, 2)).toBe(-1);
  });

  test("nothing to show draws nothing", () => {
    expect(noticeLines("", "", 1, 10, half)).toEqual([]);
  });
});

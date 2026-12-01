// The server line's place and size (docs/live/web/xdash/main-menu.md, "The server's line").
import { describe, expect, test } from "bun:test";
import { NOTICE_GAP, noticePlace, noticeUnit, ORB_REF_PX, U_REF } from "../src/xdash/noticePlace";

const orb = { x0: 0.25, y0: 0.2, x1: 0.46, y1: 0.6 };
const a = { x0: 0.64, y0: 0.78, x1: 0.74, y1: 0.89 };

describe("the main menu's server line", () => {
  test("its unit is the page's at 1288 x 725, and follows the orb's height", () => {
    const ref = { x0: 0.25, y0: 0.2, x1: 0.46, y1: 0.2 + ORB_REF_PX / 725 };
    expect(noticeUnit(ref, 725)).toBeCloseTo(U_REF, 9);
    // Same box in a picture twice as tall: twice the size.
    expect(noticeUnit(ref, 1450)).toBeCloseTo(2 * U_REF, 9);
    // A taller view (a narrow window) shrinks the orb's box, and the words with it.
    expect(noticeUnit({ ...ref, y1: 0.2 + (ref.y1 - 0.2) / 2 }, 725)).toBeCloseTo(U_REF / 2, 9);
  });

  test("left at the orb's left, ending a gap before the A pod, middle at the pod's", () => {
    const p = noticePlace(orb, a, 0.65, 0.05);
    expect(p.left).toBe(0.25);
    expect(p.left + p.width).toBeCloseTo(0.64 - NOTICE_GAP, 9);
    expect(p.top + 0.025).toBeCloseTo((0.78 + 0.89) / 2, 9);
  });

  test("never above the lowest bar's bottom", () => {
    expect(noticePlace(orb, a, 0.9, 0.05).top).toBe(0.9);
  });

  test("no room is no width, not a negative one", () => {
    expect(noticePlace({ ...orb, x0: 0.7 }, a, 0, 0.05).width).toBe(0);
  });
});

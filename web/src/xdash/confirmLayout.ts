// The confirm panel's layout (docs/live/web/xdash/code.md, "How it
// works"): the retail CREATE ACCOUNT? screen, from the owner's capture
// `retail-create-account-confirm.webp` ("create", 739 x 415, a 4:3 picture
// shown 16:9, so x is stretched 1.336), as signed off on mock sheet 12. No
// scene in the reference set has it (D.xap:909-915 reboots into the online
// dashboard, which isn't in the set), so every outline is from the capture.
//
// The capture's panel is not face-on: its horizontals, 12 lines fitted to
// 0.3 px, meet at one vanishing point, (2540, 207.5) px as shot, on the
// picture's middle row; the hint tab's lines meet there too. Every point is
// measured on that plane, rectified, in plane units: one unit is one
// de-stretched capture pixel at the pivot column (x 280 as shot), U right and
// V up from the pivot at the picture's middle row (account-design values.md,
// "Confirm panel"; construction.md, "`create` on its plane"). Each outline is
// the centre of the capture's line. Pure: `code.ts` puts the plane in the world.

import type { P2 } from "./slab";

/** The capture and its plane [capture] (create): the picture's size as shot,
 * its stretch, the vanishing point of the panel's horizontals (x as shot, y
 * the picture's middle row) and the pivot column. */
export const CREATE_CAPTURE = { w: 739, h: 415, stretch: 1.336, vpx: 2540, vpy: 207.5, pivotX: 280 } as const;

/** The line weight: every slab's chamfer, 1.3 plane units (0.052 of the
 * plate's 24.9) [capture] (create: every line 2 to 3 px across at half height
 * as shot, the photo's blur included). */
export const CONFIRM_CHAMFER = 1.3;

/** The label plate's body height, 24.9 plane units [capture]: the unit the
 * fill ratios and the field list's feather are carried in. */
export const PLATE_H = 24.9;

/** Every outline, in plane units, y up [capture] (create, line centres along
 * rows and columns; corners where two fitted lines meet; within 0.5 unit). */
export const CONFIRM = {
  /** The frame: one C-shaped slab, clockwise from the top-left cut. Every cut
   * is short and steep, 33 to 56 degrees, 7 to 40 units long. */
  frame: [
    [-140, 45.2], [-118.5, 70], // the top-left cut, 21.5 x 24.8 (49 degrees)
    [-9.6, 70], [10.6, 56.8], // the top's step down, 20.2 x 13.2 (33 degrees)
    [92.2, 56.8], [111, 39.2], [111, 30.4], // the header's right end: a cut 18.8 x 17.6 (43 degrees), then square
    [-88.1, 30.4], [-107, 11.5], // the well's top-left cut, 18.9 x 18.9
    [-107, -38.6], [-86.3, -61.5], // the well's bottom-left cut, 20.7 x 22.9
    [149.2, -61.2], [140.9, -71.9], [124.8, -77.6], [106.6, -94], // the strip's right end: a cut (52), a jog, a cut (42)
    [-89.6, -94], [-127.5, -54.5], // the bottom-left cut, 37.9 x 39.5
    [-127.9, -12.4], [-140, 5.9], // the left side's step out, 12.1 x 18.3
  ] as P2[],
  /** The well inside the C, closed at the header's end (U 111) so the orb
   * shows past it. */
  well: [[-88.1, 30.4], [111, 30.4], [111, -61.2], [-86.3, -61.5], [-107, -38.6], [-107, 11.5]] as P2[],
  /** The ring dots on the left side, radius 3.5 to the ring's line. */
  dots: [[-122, 34.2], [-122, 11.5]] as P2[],
  dotR: 3.5,
  /** The label plate: a raised top over its left third that steps down 6.6
   * at 37 degrees, a 45-degree cut at its top right, then square; a tail down
   * the left beside the bar's end. Its body is 24.9 tall, 230.6 long. */
  plate: [
    [-98, 5.5], [-86, 16.5], // the top-left cut, 12 x 11
    [29.2, 16.5], [37.9, 9.9], // the step down, 8.7 x 6.6
    [125.7, 9.9], [132.6, 3.0], // the top-right cut, 6.9 x 6.9
    [132.6, -15], [-74.5, -15], // square down; the bottom back to the tail
    [-91.5, -36.5], // the tail's point (its inner edge 17 x 21.5)
    [-98, -28],
  ] as P2[],
  /** The value bar: 5.2 under the plate, offset right of it (its point 8.5
   * right of the plate's side), running 34.4 past it, its own pointed left
   * end parallel to the plate's tail; 26.8 tall (1.08 of the plate). */
  bar: [
    [-72.5, -20.2], [167, -20.2], [167, -40.7], [157.9, -47], // square top right, a cut at the bottom right
    [-84, -47], [-89.5, -40.5], // the lower-left cut, 5.5 x 6.5; it closes with the upper-left cut, 17 x 20.3
  ] as P2[],
  /** YES and NO: thin bars with square ends, 85.3 x 18.1 (4.7 : 1), 9.4
   * apart, their tops at V -68.7: [left, top, width, height]. */
  buttons: [[-81, -68.7, 84.8, 18.1], [13.2, -68.7, 85.8, 18.1]] as [number, number, number, number][],
  /** The hint tab: its upper-left side a connector (a cut, a jog, a cut)
   * following the frame strip's stepped end 6.5 off it, to a point 3.3 under
   * the frame's bottom; 35-degree cuts at its right corners. 227 x 91.5. */
  tab: [
    [114.1, -96.9], [128.8, -81.6], [145.6, -75.6], [178.9, -39.8], // the connector: cut, jog, cut (47 degrees)
    [321.6, -39.8], [341.5, -53.6], // the top-right cut, 19.9 x 13.8
    [341.5, -115.2], [319, -131.3], // the bottom-right cut, 22.5 x 16.1
    [159.9, -131.3], // the back-cut to the point, 45.8 x 34.4
  ] as P2[],
} as const;

/** The fills [capture] (create): the well 3,11,6 between the plate and the
 * frame (drawn 2,9,3 at 240 over the backing); the hint tab's fill ramps
 * along U from 21,57,13 at U 150 to 56,108,30 at U 335, alpha 230 (row V
 * -120 reads 20,54,13 at U 150 to 44,86,21 at U 300; 52,100,28 by the right
 * side). No retail material gives either (construction.md, recipe B 5). */
export const FILLS = {
  well: [2, 9, 3, 240] as const,
  tab: { u0: 150, u1: 335, c0: [21, 57, 13, 230] as const, c1: [56, 108, 30, 230] as const },
} as const;

/** The words, cap heights and baselines in plane units [capture] (create,
 * the ink's 50% edge): the heading's cap 10.0 (0.38 of the header band); the
 * label's 10.0 (0.40 of the plate); the value's 12.75 (0.48 of the bar),
 * centred on the bar's middle; YES and NO 11.5 (0.64 of their bars), centred;
 * the hint's 12.9, three lines 19.75 apart from 29.1 under the tab's top,
 * under its top-left corner, wrapping at 150 (the wrap width by eye inside
 * the tab's right side). */
export const CONFIRM_WORDS = {
  title: { u: -104, base: 40.3, cap: 10.0 },
  label: { u: -76.2, base: -8.0, cap: 10.0 },
  value: { u: 43.9, base: -40.0, cap: 12.75 },
  button: { base: -84.0, cap: 11.5 },
  hint: { u: 176.5, base: -68.9, cap: 12.9, pitch: 19.75, wrap: 150 },
} as const;

/** The panel's extent, U -140 to 341.5 (the tab's right side), V -131.3 to 70. */
export function confirmBox(): [number, number, number, number] {
  let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
  for (const [x, y] of [...CONFIRM.frame, ...CONFIRM.tab]) {
    x0 = Math.min(x0, x); x1 = Math.max(x1, x); y0 = Math.min(y0, y); y1 = Math.max(y1, y);
  }
  return [x0, y0, x1, y1];
}

/** The row's buttons for `n` buttons: YES and NO's two [capture], or four
 * short ones (SIGN-IN CODE's SHOW, COPY, APP, NEW; the owner's decision on
 * account-page sheet 3) sharing the same row, from YES's left end to NO's
 * right end, at YES and NO's height and 9.4 gap, so each is 37.95 wide
 * [derived]. [left, top, width, height] each. */
export function buttonRow(n: 2 | 4): [number, number, number, number][] {
  if (n === 2) return CONFIRM.buttons.map((b) => [...b] as [number, number, number, number]);
  const [l, top, , h] = CONFIRM.buttons[0]!;
  const [x1, , w1] = CONFIRM.buttons[1]!;
  const gap = x1 - (l + CONFIRM.buttons[0]![2]);
  const w = (x1 + w1 - l - 3 * gap) / 4;
  return [0, 1, 2, 3].map((i) => [l + i * (w + gap), top, w, h]);
}

/** A button's outline (square ends): button `i` of a row of `n`. */
export function buttonOutline(i: number, n: 2 | 4 = 2): P2[] {
  const [x, top, w, h] = buttonRow(n)[i]!;
  return [[x, top], [x + w, top], [x + w, top - h], [x, top - h]];
}

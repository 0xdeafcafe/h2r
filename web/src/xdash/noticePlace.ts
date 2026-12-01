// Where the main menu's server line and message of the day sit on the
// picture, and how big their words are (docs/live/web/xdash/main-menu.md,
// "The server's line"). The words are the page's own HTML; this is only the
// maths for its box, from the replica's boxes (`orb()`, `pods()`, `bars()`).

/** A box on the picture, from 0 to 1, y down (`Box` in scene.ts). */
export interface PlaceBox { x0: number; y0: number; x1: number; y1: number }

/** The orb's height on the picture at 1288 x 725, in pixels [derived]: its
 * box's 0.40617 of the picture's 725. The words' sizes are right there, so
 * the size at another picture is that size times the orb's height over
 * this. */
export const ORB_REF_PX = 0.40617 * 725;
/** The page's --u at 1288 x 725, min(1288 / 1060, 725 / 720), in pixels:
 * the unit the words' sizes are written in. */
export const U_REF = 725 / 720;
/** How far the block ends before the A pod, in widths of the picture
 * [by-eye: the owner's pick]. */
export const NOTICE_GAP = 0.03;

/** The page's --u for the block, in pixels: the unit at 1288 x 725, scaled
 * as the orb's height on screen is to its height there, so the words keep
 * their share of the menu at every window shape. */
export function noticeUnit(orb: PlaceBox, pictureHeight: number): number {
  return (U_REF * (orb.y1 - orb.y0) * pictureHeight) / ORB_REF_PX;
}

/** The block's box on the picture, from 0 to 1: its left at the orb's left,
 * ending `gap` of the picture before the A pod, its middle at the A pod's
 * middle, and never above the lowest bar's bottom (`barsBottom`). `height`
 * is the block's own, as a share of the picture's. */
export function noticePlace(orb: PlaceBox, a: PlaceBox, barsBottom: number, height: number, gap = NOTICE_GAP): { left: number; top: number; width: number } {
  const left = orb.x0;
  const width = Math.max(0, a.x0 - gap - left);
  const top = Math.max((a.y0 + a.y1) / 2 - height / 2, barsBottom);
  return { left, top, width };
}

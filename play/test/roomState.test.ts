import { expect, test } from "bun:test";
import { ATTENTION, BOB, DISC_ROWS, TIERS, actFor, approach, bob, lower, phaseOf, pickTier, restOn, ringLight, trayOut, viewOf, type Phase } from "../src/roomState";
import { HOME_ORBS, SCREEN_W, STYLE, orbSpot, panelBox, rowAtPoint, rowBox, screenOf } from "../src/dashboard";
import layout from "../src/roomLayout.json";

const page = (over: Partial<Parameters<typeof phaseOf>[0]> = {}) => ({ started: false, busy: false, opened: false, booting: false, ...over });

test("the room's phase follows the page", () => {
  expect(phaseOf(page())).toBe("title");
  expect(phaseOf(page({ started: true }))).toBe("nodisc");
  expect(phaseOf(page({ started: true, busy: true }))).toBe("reading");
  expect(phaseOf(page({ started: true, opened: true }))).toBe("disc");
  expect(phaseOf(page({ started: true, opened: true, booting: true }))).toBe("boot");
  // A drop on the title screen reads before Start; opening another disc reads over the old one.
  expect(phaseOf(page({ busy: true }))).toBe("reading");
  expect(phaseOf(page({ started: true, opened: true, busy: true }))).toBe("reading");
  // Booting means nothing without a disc.
  expect(phaseOf(page({ started: true, booting: true }))).toBe("nodisc");
});

test("the tray is out with no disc and shut with one", () => {
  const out: Record<Phase, boolean> = { title: true, nodisc: true, reading: false, disc: false, boot: false };
  for (const [phase, want] of Object.entries(out)) expect(trayOut(phase as Phase)).toBe(want);
});

test("the eject light is amber with no disc, green with one, and alternates while reading", () => {
  const amber = ringLight("nodisc", 0), green = ringLight("disc", 0);
  expect(amber[0]).toBeGreaterThan(amber[1]);
  expect(green[1]).toBeGreaterThan(green[0]);
  expect(ringLight("title", 3)).toEqual(amber);
  expect(ringLight("boot", 3)).toEqual(green);
  expect(ringLight("reading", 0)).toEqual(green);
  expect(ringLight("reading", 0.3)).toEqual(amber);
  expect(ringLight("reading", 0.55)).toEqual(green);
});

test("the camera sits back for the title, close for the menu and on the tube for the boot", () => {
  expect(viewOf("title")).toBe("title");
  expect(viewOf("nodisc")).toBe("menu");
  expect(viewOf("reading")).toBe("menu");
  expect(viewOf("disc")).toBe("menu");
  expect(viewOf("boot")).toBe("boot");
  expect(restOn("nodisc")).toBe("console");
  expect(restOn("disc")).toBe("screen");
});

test("a click in the room means what the phase allows", () => {
  for (const target of ["console", "tray", "eject", "case", "screen"] as const) {
    expect(actFor(target, "title")).toBe("start");
    expect(actFor(target, "reading")).toBeNull();
    expect(actFor(target, "boot")).toBeNull();
  }
  expect(actFor("console", "nodisc")).toBe("open");
  expect(actFor("tray", "nodisc")).toBe("open");
  expect(actFor("case", "nodisc")).toBe("open");
  expect(actFor("screen", "nodisc")).toBeNull();
  expect(actFor("eject", "disc")).toBe("eject");
  expect(actFor("tray", "disc")).toBe("eject");
  expect(actFor("console", "disc")).toBeNull();
  expect(actFor("case", "disc")).toBeNull();
});

test("the camera's sway is small, stays in its bounds and stops for reduced motion", () => {
  for (let t = 0; t < 120; t += 0.37) {
    const s = bob(t, false);
    expect(Math.abs(s.x)).toBeLessThanOrEqual(BOB.sway[0]);
    expect(Math.abs(s.y)).toBeLessThanOrEqual(BOB.sway[1]);
    expect(Math.abs(s.roll)).toBeLessThanOrEqual(BOB.roll);
  }
  expect(bob(1.7, false).x).not.toBe(0);
  expect(bob(42, true)).toEqual({ x: 0, y: 0, roll: 0 });
});

test("approach closes most of a gap in its time and jumps when the time is zero", () => {
  expect(approach(0, 1, 0, 0.5)).toBe(0);
  expect(approach(0, 1, 0.5, 0.5)).toBeCloseTo(1 - 1 / Math.E, 6);
  expect(approach(0, 1, 0.2, 0)).toBe(1);
  let x = 0;
  for (let i = 0; i < 600; i++) x = approach(x, 1, 1 / 60, ATTENTION.focusTime);
  expect(x).toBeCloseTo(1, 6);
});

test("weak machines get the low tier and only capable desktops depth of field", () => {
  const desktop = { coarse: false, cores: 10, memory: 8, floatTargets: true };
  expect(pickTier(desktop)).toBe("high");
  expect(pickTier({ ...desktop, floatTargets: false })).toBe("medium");
  expect(pickTier({ ...desktop, coarse: true })).toBe("medium");
  expect(pickTier({ ...desktop, cores: 4 })).toBe("low");
  expect(pickTier({ ...desktop, memory: 4, coarse: true })).toBe("low");
  expect(lower("high")).toBe("medium");
  expect(lower("medium")).toBe("low");
  expect(lower("low")).toBe("low");
  expect(TIERS.high.depthOfField).toBe(true);
  expect(TIERS.medium.depthOfField || TIERS.low.depthOfField).toBe(false);
  expect(TIERS.low.pixelRatio).toBeLessThan(TIERS.high.pixelRatio);
});

test("home's orbs hang inside the picture, clear of each other and of the badges", () => {
  for (let n = 1; n <= HOME_ORBS; n++) {
    const spots = Array.from({ length: n }, (_, i) => orbSpot(i, n));
    spots.forEach(([cx, cy, r], i) => {
      const grown = r * (1 + STYLE.home.swell);
      expect(cx - grown).toBeGreaterThan(0);
      expect(cx + grown).toBeLessThan(SCREEN_W);
      expect(cy - grown).toBeGreaterThan(0);
      expect(cy + grown).toBeLessThan(STYLE.status.y - STYLE.status.size - 4);
      for (const [ox, oy, or] of spots.slice(i + 1)) expect(Math.hypot(cx - ox, cy - oy)).toBeGreaterThan(grown + or);
    });
  }
});

test("the list's rows sit in the panel, apart from each other, right of the picture orb", () => {
  for (const n of [1, 3, 5]) {
    const [px, py, pw, ph] = panelBox(n);
    expect(px + pw).toBeLessThan(SCREEN_W);
    expect(py + ph).toBeLessThan(STYLE.badges.y - STYLE.badges.radius * 1.5);
    let below = py;
    for (let i = 0; i < n; i++) {
      const [left, top, width, height] = rowBox(i, n);
      expect(top).toBeGreaterThan(below);
      expect(left).toBeGreaterThan(STYLE.picture.at[0] + STYLE.picture.radius);
      expect(left).toBeGreaterThan(px);
      expect(left + width).toBeLessThan(px + pw);
      below = top + height;
    }
    expect(below).toBeLessThan(py + ph);
  }
  const [dx, dy, dw, dh] = STYLE.plate.box;
  expect(dy).toBeGreaterThan(STYLE.picture.at[1] + STYLE.picture.radius);
  expect(dy + dh).toBeLessThan(STYLE.badges.y - STYLE.badges.radius);
  expect(dx + dw).toBeLessThan(SCREEN_W);
});

test("the screens follow the phase", () => {
  expect((["title", "nodisc", "reading", "disc", "boot"] as Phase[]).map(screenOf)).toEqual(["home", "home", "wait", "list", "wait"]);
});

test("a point on the picture finds its row", () => {
  const n = Object.keys(DISC_ROWS).length;
  expect(n).toBe(5);
  for (let i = 0; i < n; i++) {
    const [left, top, width, height] = rowBox(i, n);
    expect(rowAtPoint(left + width / 2, top + height / 2, n)).toBe(i);
    expect(rowAtPoint(left + width / 2, top + height / 2, n, "wait")).toBe(-1);
    const [cx, cy, r] = orbSpot(i, n);
    expect(rowAtPoint(cx, cy, n, "home")).toBe(i);
    expect(rowAtPoint(cx + r * 0.7, cy - r * 0.7, n, "home")).toBe(i);
  }
  expect(rowAtPoint(STYLE.picture.at[0], STYLE.picture.at[1], n)).toBe(-1);
  expect(rowAtPoint(SCREEN_W - 2, 4, n)).toBe(-1);
  expect(rowAtPoint(SCREEN_W - 2, 4, n, "home")).toBe(-1);
  expect(rowAtPoint(400, 240, 0)).toBe(-1);
});

test("the layout keeps the console at the 2001 Xbox's size and the picture at 4:3", () => {
  expect(layout.xbox.size).toEqual([0.324, 0.1, 0.265]);
  expect(layout.screen.size[0]! / layout.screen.size[1]!).toBeCloseTo(4 / 3, 2);
  for (const set of [layout.views, layout.portrait]) {
    for (const view of [set.title, set.menu, set.boot]) {
      expect(view.pos).toHaveLength(3);
      expect(view.at).toHaveLength(3);
      // Inside the room, in front of the TV wall.
      expect(Math.abs(view.pos[0]!)).toBeLessThan(2.5);
      expect(view.pos[2]!).toBeGreaterThan(0.6);
      expect(view.pos[2]!).toBeLessThan(4.6);
    }
  }
});

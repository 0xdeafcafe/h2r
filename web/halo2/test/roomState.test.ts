import { expect, test } from "bun:test";
import { ATTENTION, BOB, DISC_HOLD, DISC_ROWS, TIERS, actFor, approach, bob, glowSet, invites, leanFor, lower, noDisc, onConsole, phaseOf, pickTier, restOn, ringLight, rowFor, tipFor, trayPlan, viewOf, type Phase, type Target } from "../src/roomState";
import { HOME_ORBS, SCREEN_W, STYLE, nodeSpot, rowAtPoint, rowBox, screenOf } from "../src/dashboard";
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

test("no disc is in before one is read", () => {
  const none: Record<Phase, boolean> = { title: true, nodisc: true, reading: false, disc: false, boot: false };
  for (const [phase, want] of Object.entries(none)) expect(noDisc(phase as Phase)).toBe(want);
});

/** Run the tray and the disc for `seconds` toward what `trayPlan` asks. */
function settle(from: { tray: number; disc: number }, seated: boolean, inviting: boolean, seconds = 6) {
  let { tray, disc } = from;
  let lipCrossedShut = false;
  for (let t = 0; t < seconds; t += 1 / 60) {
    const plan = trayPlan(tray, disc, seated, inviting);
    const next = approach(disc, plan.disc, 1 / 60, 0.12);
    if (tray < 0.5 && (disc - 0.8) * (next - 0.8) < 0) lipCrossedShut = true;
    tray = approach(tray, plan.tray, 1 / 60, 0.22);
    disc = next;
  }
  return { tray, disc, lipCrossedShut };
}

test("the tray rests shut, comes out for a disc, takes it and gives it back", () => {
  const rest = settle({ tray: 0, disc: 0 }, false, false);
  expect(rest.tray).toBeCloseTo(0, 3);
  expect(rest.disc).toBeCloseTo(0, 3);
  // The pointer on the console: the tray out, the disc hanging part way.
  const asked = settle(rest, false, true);
  expect(asked.tray).toBeCloseTo(1, 3);
  expect(asked.disc).toBeCloseTo(DISC_HOLD, 3);
  // It leaves: both go back.
  const left = settle(asked, false, false);
  expect(left.tray).toBeCloseTo(0, 3);
  expect(left.disc).toBeCloseTo(0, 3);
  // A disc is opened, from the hover or from rest: it lands and the tray shuts.
  for (const from of [asked, rest]) {
    const taken = settle(from, true, false);
    expect(taken.tray).toBeCloseTo(0, 3);
    expect(taken.disc).toBeCloseTo(1, 3);
    expect(taken.lipCrossedShut).toBe(false);
  }
  // Eject: the tray comes out before the disc leaves, then shuts behind it.
  const given = settle({ tray: 0, disc: 1 }, false, false);
  expect(given.tray).toBeCloseTo(0, 3);
  expect(given.disc).toBeCloseTo(0, 3);
  expect(given.lipCrossedShut).toBe(false);
  expect(trayPlan(0, 1, false, false)).toEqual({ tray: 1, disc: 1 });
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

test("a click on the console leans the camera in on it, and the eye rests there", () => {
  for (const phase of ["title", "nodisc", "disc"] as const) {
    expect(viewOf(phase, true)).toBe("console");
    expect(restOn(phase, true)).toBe("console");
  }
  // A disc reading and the boot load take the view back, leaned or not.
  expect(viewOf("reading", true)).toBe("menu");
  expect(viewOf("boot", true)).toBe("boot");
  expect(restOn("disc", true)).toBe("console");
});

test("only the console's own parts count as the console", () => {
  for (const target of ["console", "tray", "eject", "power", "jewel"] as const) expect(onConsole(target)).toBe(true);
  for (const target of ["case", "screen", "lamp", "github", "plaque"] as const) expect(onConsole(target)).toBe(false);
  expect(onConsole(null)).toBe(false);
});

test("a click in the room means what the phase allows", () => {
  const all: Target[] = ["console", "tray", "eject", "power", "jewel", "case", "screen", "lamp", "github", "plaque"];
  for (const target of ["console", "tray", "eject", "power", "case", "screen"] as const) expect(actFor(target, "title")).toBe("start");
  for (const target of all) {
    expect(actFor(target, "reading")).toBeNull();
    expect(actFor(target, "boot")).toBeNull();
  }
  // The jewel is the repository's, whatever the phase.
  expect(actFor("jewel", "title")).toBe("github");
  expect(actFor("jewel", "disc")).toBe("github");
  expect(actFor("console", "nodisc")).toBe("open");
  expect(actFor("power", "nodisc")).toBe("open");
  expect(actFor("tray", "nodisc")).toBe("open");
  expect(actFor("case", "nodisc")).toBe("open");
  expect(actFor("screen", "nodisc")).toBe("open");
  expect(actFor("eject", "disc")).toBe("eject");
  expect(actFor("tray", "disc")).toBe("eject");
  expect(actFor("console", "disc")).toBeNull();
  expect(actFor("case", "disc")).toBeNull();
  expect(actFor("screen", "disc")).toBeNull();
  // The lamp and the wall art answer the same before and after a disc.
  for (const phase of ["title", "nodisc", "disc"] as const) {
    expect(actFor("lamp", phase)).toBe("lamp");
    expect(actFor("github", phase)).toBe("github");
    expect(actFor("plaque", phase)).toBe("readme");
  }
});

test("the console's box and power button carry the camera; nothing else does", () => {
  for (const phase of ["title", "nodisc", "disc"] as const) {
    expect(leanFor("console", phase, false)).toBe("in");
    expect(leanFor("power", phase, false)).toBe("in");
  }
  for (const phase of ["title", "disc"] as const) {
    expect(leanFor("console", phase, true)).toBe("back");
    expect(leanFor("power", phase, true)).toBe("back");
  }
  // With no disc in, the second click opens the picker and the camera stays leaned in.
  expect(leanFor("console", "nodisc", true)).toBeNull();
  expect(leanFor("power", "nodisc", true)).toBeNull();
  for (const target of ["tray", "eject", "jewel", "case", "screen", "lamp"] as const) expect(leanFor(target, "disc", false)).toBeNull();
  // Nothing answers while a disc reads or the game boots.
  expect(leanFor("console", "reading", false)).toBeNull();
  expect(leanFor("power", "boot", true)).toBeNull();
});

test("the pointer on the TV stands for a row", () => {
  expect(rowFor("screen", "nodisc", 2)).toBe(2);
  expect(rowFor("screen", "nodisc", -1)).toBe(-1);
  expect(rowFor("screen", "disc", -1)).toBe(0); // the set's frame lights the game's row
  expect(rowFor("screen", "disc", 3)).toBe(3);
  expect(rowFor("screen", "title", 0)).toBe(-1);
  expect(rowFor("screen", "boot", 0)).toBe(-1);
  expect(rowFor("console", "disc", -1)).toBe(-1);
});

test("the label by the pointer says what a click will do", () => {
  expect(tipFor("console", "nodisc")).toEqual({ badge: "a", text: "open your disc" });
  expect(tipFor("screen", "nodisc")).toEqual({ badge: "a", text: "open your disc" });
  expect(tipFor("case", "title")).toEqual({ badge: "a", text: "press start" });
  expect(tipFor("eject", "disc")).toEqual({ badge: "b", text: "eject the disc" });
  expect(tipFor("github", "disc")).toEqual({ badge: "a", text: "view the code on GitHub" });
  expect(tipFor("plaque", "nodisc")?.text).toBe("read the readme");
  expect(tipFor("lamp", "title")?.text).toBe("switch the lamp");
  expect(tipFor("console", "disc")).toEqual({ badge: "a", text: "lean in on the console" });
  expect(tipFor("console", "boot")).toBeNull();
  expect(tipFor("screen", "disc", { label: "HALO 2", tip: "play Halo 2" })).toEqual({ badge: "a", text: "play Halo 2" });
  expect(tipFor("screen", "disc", { label: "MEMORY", plain: "Browse tags" })?.text).toBe("browse tags");
  expect(tipFor("screen", "disc", { label: "HALO 2", off: true })).toBeNull();
});

test("leaned in on the console, its body offers to sit you back", () => {
  expect(tipFor("console", "disc", undefined, true)).toEqual({ badge: "b", text: "sit back" });
  expect(tipFor("power", "nodisc", undefined, true)).toEqual({ badge: "a", text: "open your disc" });
  // With a disc in, the console has something to offer again: the lean itself.
  expect(tipFor("console", "disc", undefined, false)).toEqual({ badge: "a", text: "lean in on the console" });
  // Not the console's body, or not leaned in: the label says the act as before.
  expect(tipFor("tray", "disc", undefined, true)).toEqual({ badge: "b", text: "eject the disc" });
  expect(tipFor("jewel", "disc", undefined, true)).toEqual({ badge: "a", text: "view the code on GitHub" });
  expect(tipFor("console", "nodisc", undefined, false)).toEqual({ badge: "a", text: "open your disc" });
  expect(tipFor("lamp", "disc", undefined, true)).toEqual({ badge: "a", text: "switch the lamp" });
});

test("what lights under the pointer is what a click would answer", () => {
  // The console's parts light with the parts a click treats the same: the box
  // and the power button carry the camera together, the tray and the eject
  // button are the disc's, the jewel is the repository's alone.
  expect(glowSet("console", "nodisc")).toEqual(["console", "power"]);
  expect(glowSet("power", "nodisc")).toEqual(["console", "power"]);
  expect(glowSet("tray", "nodisc")).toEqual(["tray", "eject"]);
  expect(glowSet("eject", "disc")).toEqual(["tray", "eject"]);
  expect(glowSet("jewel", "disc")).toEqual(["jewel"]);
  // With a disc in, the console answers with the lean itself; leaned in, with sitting back.
  expect(glowSet("console", "disc")).toEqual(["console", "power"]);
  expect(glowSet("console", "disc", -1, true)).toEqual(["console", "power"]);
  expect(glowSet("case", "nodisc")).toEqual(["case"]);
  expect(glowSet("case", "disc")).toEqual([]);
  expect(glowSet("screen", "nodisc")).toEqual(["screen"]);
  expect(glowSet("screen", "disc")).toEqual([]);
  expect(glowSet("screen", "disc", 0)).toEqual(["screen"]);
  expect(glowSet("lamp", "disc")).toEqual(["lamp"]);
  expect(glowSet("github", "title")).toEqual(["github"]);
  expect(glowSet("plaque", "boot")).toEqual([]);
  expect(glowSet("console", "reading")).toEqual([]);
});

test("only a pointer on the console or the case, with no disc, brings the tray out", () => {
  expect(invites("console", "nodisc")).toBe(true);
  expect(invites("power", "nodisc")).toBe(true);
  expect(invites("jewel", "nodisc")).toBe(true);
  expect(invites("case", "nodisc")).toBe(true);
  expect(invites("screen", "nodisc")).toBe(false);
  expect(invites("console", "title")).toBe(false);
  expect(invites("console", "disc")).toBe(false);
  expect(invites(null, "nodisc")).toBe(false);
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

test("the menu's bars sit right of the orb, inside the picture, apart and clear of the badges", () => {
  for (const n of [1, 3, HOME_ORBS]) {
    let below = 0;
    for (let i = 0; i < n; i++) {
      const [left, top, width, height] = rowBox(i, n);
      // Right of the orb, clear of it, and inside the picture.
      expect(left).toBeGreaterThan(STYLE.logo.at[0] + STYLE.logo.radius + 8);
      expect(left + width).toBeLessThan(SCREEN_W - 24);
      expect(top).toBeGreaterThan(24);
      expect(top + height).toBeLessThan(STYLE.plate.box[1] - 8);
      // Apart from each other, in order.
      expect(top).toBeGreaterThan(below);
      below = top + height;
      // The bar's node sits on the wire, left of the bar and clear of the orb.
      const [nx, ny, nr] = nodeSpot(i, n);
      expect(nx + nr).toBeLessThan(left);
      expect(nx - nr).toBeGreaterThan(STYLE.logo.at[0] + STYLE.logo.radius);
      expect(ny).toBeGreaterThan(top);
      expect(ny).toBeLessThan(top + height);
    }
  }
  const [dx, dy, dw, dh] = STYLE.plate.box;
  // The details plate sits below the orb, clear of the badges.
  expect(dy).toBeGreaterThan(STYLE.logo.at[1] + STYLE.logo.radius);
  expect(dy + dh).toBeLessThan(STYLE.badges.y - STYLE.badges.radius);
  expect(dx + dw).toBeLessThan(SCREEN_W);
});

test("the screens follow the phase", () => {
  expect((["title", "nodisc", "reading", "disc", "boot"] as Phase[]).map((phase) => screenOf(phase))).toEqual(["home", "home", "wait", "list", "wait"]);
  // The pointer on the TV, or the keys, swap home for the list that asks for a disc; nothing else changes.
  expect((["title", "nodisc", "reading", "disc", "boot"] as Phase[]).map((phase) => screenOf(phase, true))).toEqual(["home", "list", "wait", "list", "wait"]);
});

test("a point on the picture finds its row", () => {
  const n = Object.keys(DISC_ROWS).length;
  expect(n).toBe(4);
  for (let i = 0; i < n; i++) {
    const [left, top, width, height] = rowBox(i, n);
    expect(rowAtPoint(left + width / 2, top + height / 2, n)).toBe(i);
    expect(rowAtPoint(left + width / 2, top + height / 2, n, "wait")).toBe(-1);
    // Home and the list share the menu's bars.
    expect(rowAtPoint(left + width / 2, top + height / 2, n, "home")).toBe(i);
  }
  // Not on a bar: the orb's ground, the corner, the empty menu.
  expect(rowAtPoint(STYLE.logo.at[0], STYLE.logo.at[1], n)).toBe(-1);
  expect(rowAtPoint(SCREEN_W - 2, 4, n)).toBe(-1);
  expect(rowAtPoint(SCREEN_W - 2, 4, n, "home")).toBe(-1);
  expect(rowAtPoint(400, 240, 0)).toBe(-1);
});

test("the layout keeps the console at the 2001 Xbox's size and the picture at 4:3", () => {
  expect(layout.xbox.size).toEqual([0.324, 0.1, 0.265]);
  expect(layout.screen.size[0]! / layout.screen.size[1]!).toBeCloseTo(4 / 3, 2);
  for (const set of [layout.views, layout.portrait]) {
    for (const view of [set.title, set.menu, set.boot, set.console]) {
      expect(view.pos).toHaveLength(3);
      expect(view.at).toHaveLength(3);
      // Inside the room, in front of the TV wall.
      expect(Math.abs(view.pos[0]!)).toBeLessThan(2.5);
      expect(view.pos[2]!).toBeGreaterThan(0.6);
      expect(view.pos[2]!).toBeLessThan(4.6);
    }
  }
});

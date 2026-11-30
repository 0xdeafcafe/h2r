import { describe, expect, test } from "bun:test";
import { ATTENTION, BOB, DISC_HOLD, glide, IDLE_SECONDS, TIERS, actFor, approach, bob, glowSet, inRoom, invites, keyStops, leaveBy, lookOf, lower, nearestIn, noDisc, onConsole, phaseOf, pickTier, restOn, ringLight, tipFor, trayPlan, viewOf, viewSeat, wheelStep, type Phase, type Target } from "../../src/halo2/roomState";
import { TITLE_BRIGHT, tvScreen } from "../../src/halo2/dashboard";
import { EMPTY_CD_VIEW } from "../../src/xdash/cdPlayer";
import layout from "../../src/halo2/roomLayout.json";

const page = (over: Partial<Parameters<typeof phaseOf>[0]> = {}) => ({ idle: false, busy: false, opened: false, booting: false, ...over });
const ALL: Phase[] = ["title", "nodisc", "reading", "disc", "boot", "editor"];

test("the room's phase follows the page", () => {
  expect(phaseOf(page())).toBe("nodisc");
  expect(phaseOf(page({ idle: true }))).toBe("title");
  expect(phaseOf(page({ busy: true }))).toBe("reading");
  expect(phaseOf(page({ opened: true }))).toBe("disc");
  expect(phaseOf(page({ opened: true, booting: true }))).toBe("boot");
  expect(phaseOf(page({ editor: true }))).toBe("editor");
  // Opening another disc reads over the old one; booting means nothing without a disc.
  expect(phaseOf(page({ opened: true, busy: true }))).toBe("reading");
  expect(phaseOf(page({ booting: true }))).toBe("nodisc");
  expect(IDLE_SECONDS).toBeGreaterThanOrEqual(15);
});

test("only the room's own phases answer the room", () => {
  expect(ALL.filter(inRoom)).toEqual(["title", "nodisc"]);
  expect(ALL.filter(noDisc)).toEqual(["title", "nodisc", "editor"]);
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

test("the tray rests open for a disc, takes one and shuts, and opens to give it back", () => {
  const rest = settle({ tray: 0, disc: 0 }, false, false);
  expect(rest.tray).toBeCloseTo(1, 3);
  expect(rest.disc).toBeCloseTo(0, 3);
  // A remembered disc offered: it lifts part way out of its case.
  const offered = settle(rest, false, true);
  expect(offered.tray).toBeCloseTo(1, 3);
  expect(offered.disc).toBeCloseTo(DISC_HOLD, 3);
  // A disc opened, from the offer or from rest: it lands and the tray shuts on it.
  for (const from of [offered, rest]) {
    const taken = settle(from, true, false);
    expect(taken.tray).toBeCloseTo(0, 3);
    expect(taken.disc).toBeCloseTo(1, 3);
    expect(taken.lipCrossedShut).toBe(false);
  }
  // Back: the tray opens before the disc leaves, and stays open.
  const given = settle({ tray: 0, disc: 1 }, false, false);
  expect(given.tray).toBeCloseTo(1, 3);
  expect(given.disc).toBeCloseTo(0, 3);
  expect(given.lipCrossedShut).toBe(false);
  expect(trayPlan(0, 1, false, false)).toEqual({ tray: 1, disc: 1 });
});

test("the eject light is amber with no disc, green with one, and alternates while reading", () => {
  const amber = ringLight("nodisc", 0), green = ringLight("disc", 0);
  expect(amber[0]).toBeGreaterThan(amber[1]);
  expect(green[1]).toBeGreaterThan(green[0]);
  expect(ringLight("title", 3)).toEqual(amber);
  expect(ringLight("editor", 3)).toEqual(amber);
  expect(ringLight("boot", 3)).toEqual(green);
  expect(ringLight("reading", 0)).toEqual(green);
  expect(ringLight("reading", 0.3)).toEqual(amber);
});

test("the camera sits back when idle, on the bench in use, at the TV's glass for a disc and the PC's for the editor", () => {
  expect(ALL.map(viewOf)).toEqual(["title", "menu", "tv", "tv", "tv", "pc"]);
  expect(ALL.map(restOn)).toEqual(["console", "console", "screen", "screen", "screen", "pc"]);
});

test("only the console's own parts count as the console", () => {
  for (const target of ["console", "tray", "eject", "power", "jewel"] as const) expect(onConsole(target)).toBe(true);
  for (const target of ["case", "screen", "pc", "lamp", "github", "plaque"] as const) expect(onConsole(target)).toBe(false);
  expect(onConsole(null)).toBe(false);
});

test("the Xbox opens an ISO, the case continues, the TV hands over its dashboard, the PC starts the editor", () => {
  const all: Target[] = ["console", "tray", "eject", "power", "jewel", "case", "screen", "pc", "lamp", "github", "plaque", "poster"];
  for (const phase of ["title", "nodisc"] as const) {
    for (const target of ["console", "tray", "eject", "power", "jewel"] as const) expect(actFor(target, phase)).toBe("open");
    expect(actFor("case", phase, true)).toBe("continue");
    expect(actFor("screen", phase, true)).toBe("dashboard");
    // With no disc remembered there is no case; the TV still has its dashboard.
    expect(actFor("case", phase, false)).toBeNull();
    expect(actFor("screen", phase, false)).toBe("dashboard");
    expect(actFor("pc", phase)).toBe("editor");
    expect(actFor("lamp", phase)).toBe("lamp");
    expect(actFor("github", phase)).toBe("github");
    expect(actFor("plaque", phase)).toBe("lagswitch");
    expect(actFor("poster", phase)).toBe("poster");
  }
  // Away from the room, the room answers nothing: Back does.
  for (const phase of ["reading", "disc", "boot", "editor"] as const) for (const target of all) expect(actFor(target, phase, true)).toBeNull();
});

test("the label by the pointer says what a click will do, once, in plain words", () => {
  expect(tipFor("tray", "nodisc")).toEqual({ badge: "a", text: "open your Halo 2 ISO" });
  expect(tipFor("case", "nodisc", "halo2.iso")).toEqual({ badge: "a", text: "continue with halo2.iso" });
  expect(tipFor("screen", "title", "halo2.iso")?.text).toBe("use the dashboard");
  expect(tipFor("screen", "nodisc")?.text).toBe("use the dashboard");
  expect(tipFor("pc", "nodisc")?.text).toBe("open the editor");
  expect(tipFor("plaque", "nodisc")?.text).toBe("learn from the masters");
  expect(tipFor("poster", "nodisc")?.text).toBe("in the eeeeeend");
  expect(tipFor("console", "boot")).toBeNull();
});

test("what lights under the pointer is what a click would answer", () => {
  expect(glowSet("tray", "nodisc")).toEqual(["console", "tray", "eject", "power", "jewel"]);
  expect(glowSet("case", "nodisc", true)).toEqual(["case"]);
  expect(glowSet("screen", "nodisc", true)).toEqual(["screen"]);
  expect(glowSet("screen", "nodisc", false)).toEqual(["screen"]);
  expect(glowSet("pc", "title")).toEqual(["pc"]);
  expect(glowSet("lamp", "nodisc")).toEqual(["lamp"]);
  expect(glowSet("console", "boot")).toEqual([]);
  expect(glowSet("pc", "editor")).toEqual([]);
});

test("a pointer on the console or the case offers a remembered disc", () => {
  expect(invites("console", "nodisc", true)).toBe(true);
  expect(invites("case", "title", true)).toBe(true);
  expect(invites("screen", "nodisc", true)).toBe(false);
  expect(invites("console", "nodisc", false)).toBe(false);
  expect(invites("pc", "nodisc", true)).toBe(false);
  expect(invites("console", "disc", true)).toBe(false);
  expect(invites(null, "nodisc", true)).toBe(false);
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

test("the glide eases away and in, arrives in about its time, and never overshoots", () => {
  let at = 0, speed = 0, most = 0;
  const steps: number[] = [];
  for (let t = 0; t < ATTENTION.glideTime * 1.5; t += 1 / 60) {
    [at, speed] = glide(at, speed, 1, 1 / 60, ATTENTION.glideTime);
    most = Math.max(most, at);
    steps.push(at);
  }
  expect(most).toBeLessThanOrEqual(1 + 1e-9);
  expect(at).toBeCloseTo(1, 2);
  // Slow to leave: the first frame moves less than the frames after it.
  expect(steps[0]!).toBeLessThan(steps[10]! - steps[9]!);
  expect(glide(0, 0, 1, 0.1, 0)).toEqual([1, 0]);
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

test("the TV shows the launcher at the launch, the CD player while there is an install, the main menu otherwise", () => {
  expect(tvScreen({ phase: "nodisc", remembered: null, cd: null })).toBe("menu");
  expect(tvScreen({ phase: "reading", remembered: null, cd: EMPTY_CD_VIEW })).toBe("cd");
  // At the launch, the launcher's black, the install still kept.
  expect(tvScreen({ phase: "boot", remembered: null, cd: EMPTY_CD_VIEW, launching: true })).toBe("launch");
  expect(TITLE_BRIGHT).toBeGreaterThan(0.4);
  expect(TITLE_BRIGHT).toBeLessThan(1);
});

test("the wheel steps the camera while the game comes up: out of the glass to the TV, then Back; in, into the glass", () => {
  const at = (seat: "tv" | "glass" | "couch", over: Partial<Parameters<typeof wheelStep>[0]> = {}) => ({ installing: true, seat, mayGoBack: true, asking: false, ...over });
  expect(wheelStep(at("glass"), true)).toBe("tv");
  expect(wheelStep(at("tv"), true)).toBe("back");
  expect(wheelStep(at("tv"), false)).toBe("glass");
  expect(wheelStep(at("glass"), false)).toBe("wake");
  expect(wheelStep(at("tv", { asking: true }), false)).toBe("wake");
  // In the room, or once the game is on the glass: Back where it may, else sit back.
  expect(wheelStep(at("tv", { installing: false, mayGoBack: false }), true)).toBe("sit");
  expect(wheelStep(at("glass", { installing: false }), true)).toBe("back");
});

test("Halo 2's quit ends the game in the room: no disc in, the TV on its main menu, the wheel out leaves the TV", () => {
  // Home.tsx `quit`: `leave` drops the disc, the game and the install; the remembered disc stays.
  const after = phaseOf(page({ opened: false, booting: false }));
  expect(after).toBe("nodisc");
  expect(tvScreen({ phase: after, remembered: "halo2.iso", cd: null, launching: false })).toBe("menu");
  // Driving the TV, nothing is installing and Back is not the page's: the wheel out sits back (`leaveTv`).
  expect(wheelStep({ installing: false, seat: "tv", mayGoBack: false, asking: false }, true)).toBe("sit");
});

test("the address leaves the game's as it came: by history when the game added it, else replaced", () => {
  expect(leaveBy(false, false)).toBe("here");
  expect(leaveBy(false, true)).toBe("here");
  expect(leaveBy(true, true)).toBe("history");
  // A reload or a link at /couch/halo2: no entry of the page's to go back over.
  expect(leaveBy(true, false)).toBe("replace");
});

test("the view control while the game comes up: to the couch, and back to the close view it left", () => {
  expect(viewSeat("tv", "tv")).toBe("couch");
  expect(viewSeat("glass", "glass")).toBe("couch");
  expect(viewSeat("couch", "glass")).toBe("glass");
  expect(viewSeat("couch", "tv")).toBe("tv");
});

test("a failed install, or a disc waiting on permission, keeps the disc in until Back", () => {
  expect(phaseOf(page({ held: true }))).toBe("disc");
  expect(phaseOf(page({ held: true, busy: true }))).toBe("reading");
  expect(inRoom(phaseOf(page({ held: true })))).toBe(false);
});

test("the layout keeps the console at the 2001 Xbox's size and the picture at 4:3", () => {
  expect(layout.xbox.size).toEqual([0.324, 0.1, 0.265]);
  expect(layout.screen.size[0]! / layout.screen.size[1]!).toBeCloseTo(4 / 3, 2);
  for (const set of [layout.views, layout.portrait]) {
    for (const view of [set.title, set.menu]) {
      expect(view.pos).toHaveLength(3);
      expect(view.at).toHaveLength(3);
      // Inside the room, in front of the TV wall.
      expect(Math.abs(view.pos[0]!)).toBeLessThan(2.5);
      expect(view.pos[2]!).toBeGreaterThan(0.6);
      expect(view.pos[2]!).toBeLessThan(4.6);
    }
  }
});

test("the keys stop once on each thing a click in the room answers", () => {
  expect(keyStops("nodisc")).toEqual(["console", "screen", "tvpower", "mute", "pc", "lamp", "poster", "plaque", "github", "chair"]);
  expect(keyStops("nodisc", true)).toEqual(["console", "case", "screen", "tvpower", "mute", "pc", "lamp", "poster", "plaque", "github", "chair"]);
  for (const t of keyStops("title", true)) expect(actFor(t, "title", true)).not.toBeNull();
  expect(keyStops("disc", true)).toEqual([]);
  expect(keyStops("editor")).toEqual([]);
});

describe("nearestIn", () => {
  // Where the room's things sit on a 1456×821 screen from the couch.
  const stops = [
    { target: "pc", at: { x: 390, y: 335 } },
    { target: "poster", at: { x: 413, y: 95 } },
    { target: "screen", at: { x: 713, y: 390 } },
    { target: "plaque", at: { x: 1060, y: 330 } },
    { target: "console", at: { x: 1135, y: 520 } },
    { target: "github", at: { x: 1316, y: 330 } },
  ] as const;
  const middle = { x: 728, y: 410 };
  const at = (t: string) => stops.find((s) => s.target === t)!.at;

  test("from the screen's middle, left is the PC", () => {
    expect(nearestIn(middle, "left", stops, undefined, 146)).toBe("pc");
  });
  test("from the PC, right crosses to the TV, then on to the right", () => {
    expect(nearestIn(at("pc"), "right", stops, "pc")).toBe("screen");
  });
  test("from the PC, up is the poster", () => {
    expect(nearestIn(at("pc"), "up", stops, "pc")).toBe("poster");
  });
  test("from the plaque, down is the console", () => {
    expect(nearestIn(at("plaque"), "down", stops, "plaque")).toBe("console");
  });
  test("nothing ahead stays put", () => {
    expect(nearestIn(at("poster"), "up", stops, "poster")).toBeNull();
  });
});

test("nearestIn: a thing level with this one is never below it", () => {
  const stops = [{ target: "mute", at: { x: 813, y: 591 } }, { target: "console", at: { x: 1264, y: 600 } }];
  expect(nearestIn({ x: 813, y: 591 }, "down", stops, "mute")).toBeNull();
  expect(nearestIn({ x: 813, y: 591 }, "right", stops, "mute")).toBe("console");
});

test("lookOf: a little in the middle, up to about 15° across at the edge", () => {
  expect(lookOf(0, 0)).toBe(0);
  expect(lookOf(0.3, 0)).toBeCloseTo(0.3 * ATTENTION.drift[0]);
  expect(lookOf(1, 0)).toBeCloseTo(ATTENTION.drift[0] + ATTENTION.look[0]);
  expect(lookOf(-1, 1)).toBeCloseTo(-(ATTENTION.drift[1] + ATTENTION.look[1]));
  expect(lookOf(0.7, 0)).toBeGreaterThan(lookOf(0.5, 0));
});

test("the corner chair lights and labels, but its A is greyed and a click there does nothing", () => {
  expect(actFor("chair", "nodisc")).toBe("wait");
  expect(tipFor("chair", "nodisc")).toEqual({ badge: "a", text: "be patient", off: true });
  expect(glowSet("chair", "nodisc")).toEqual(["chair"]);
});

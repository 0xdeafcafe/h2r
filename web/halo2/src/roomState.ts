// What the Xbox room shows for what the page is doing: which phase it is
// in, where the tray and the camera belong, what a click on a thing in the
// room means, and how much the machine can draw. No three.js here, so
// `bun test` covers it (test/roomState.test.ts). See
// docs/runtime/web-room.md, "States".

/** The room's phases, in the order a visit passes through them. */
export type Phase = "title" | "nodisc" | "reading" | "disc" | "boot";

/** Home.tsx's signals, as the room needs them. */
export interface PageState {
  /** Start has been pressed. */
  started: boolean;
  /** A disc image or folder is being read. */
  busy: boolean;
  /** A disc is open. */
  opened: boolean;
  /** The boot load, the menu's scene or the lifted game is up. */
  booting: boolean;
}

export function phaseOf(p: PageState): Phase {
  if (p.busy) return "reading";
  if (p.opened) return p.booting ? "boot" : "disc";
  return p.started ? "nodisc" : "title";
}

/** One row of the dashboard's menu. */
export interface Row {
  label: string;
  /** Dimmed and not selectable. */
  off?: boolean;
  /** The page's own name for the row, where the dashboard's differs. */
  plain?: string;
  /** What choosing it does, in a few words, for the label by the pointer. */
  tip?: string;
  /** One line about it, for the picture's details plate. */
  hint?: string;
}

/** Everything the room draws from. */
export interface RoomState {
  phase: Phase;
  rows: readonly Row[];
  /** The selected row. */
  sel: number;
  /** The disc's name, under the orb. */
  title: string;
  /** One line under the heading. */
  note: string;
  /** How far a read has got, 0 to 1; null while it cannot say. */
  progress: number | null;
}

export const IDLE: RoomState = { phase: "title", rows: [], sel: 0, title: "", note: "", progress: null };

/** No disc is in the console. */
export function noDisc(phase: Phase): boolean {
  return phase === "title" || phase === "nodisc";
}

/** The camera's four places (roomLayout.json, `views`): the three the phases
 * walk through, and the console, leaned in on by a click on it. */
export type View = "title" | "menu" | "boot" | "console";

/** Where the camera sits: the phase's view, unless a click on the console has
 * it leaned in close. A disc reading or the boot load takes the view back:
 * those phases have somewhere else to be. */
export function viewOf(phase: Phase, leaned = false): View {
  if (phase === "boot") return "boot";
  if (leaned && phase !== "reading") return "console";
  return phase === "title" ? "title" : "menu";
}

/** The light around the eject button, linear RGB: amber with no disc, green
 * with one, the two alternating about twice a second while a disc reads. */
export function ringLight(phase: Phase, seconds: number): readonly [number, number, number] {
  const amber = [1, 0.42, 0.03] as const, green = [0.5, 0.88, 0] as const;
  if (phase === "reading") return Math.floor(seconds * 4) % 2 ? amber : green;
  return noDisc(phase) ? amber : green;
}

/** Things in the room a pointer can land on. `screen` is the whole TV set. */
export type Target = "console" | "tray" | "eject" | "power" | "jewel" | "case" | "screen" | "lamp" | "github" | "plaque";

/** The console's own parts: the box, its tray, its eject and power buttons, and its jewel. */
export const CONSOLE: readonly Target[] = ["console", "tray", "eject", "power", "jewel"];

/** The pointer, or a click, is on the console itself: not the TV, not the game case. */
export function onConsole(target: Target | null): boolean {
  return target !== null && CONSOLE.includes(target);
}

/** What a click on a thing asks the page to do. */
export type Act = "start" | "open" | "eject" | "lamp" | "github" | "readme" | null;

export function actFor(target: Target, phase: Phase): Act {
  if (phase === "reading" || phase === "boot") return null;
  if (target === "lamp") return "lamp";
  if (target === "github" || target === "jewel") return "github";
  if (target === "plaque") return "readme";
  if (phase === "title") return "start";
  if (target === "screen") return phase === "nodisc" ? "open" : null; // with a disc in, the rows answer
  if (phase === "nodisc") return "open";
  return target === "eject" || target === "tray" ? "eject" : null;
}

/** What a click on the console's box or its power button does to the camera:
 * leans it in, sits it back, or nothing. The camera's own button, both of
 * them; the jewel and the tray stay put. Nothing answers while a disc reads
 * or the game boots. With no disc in, a click while leaned in opens the disc
 * picker (`actFor`), so the camera stays where it is. */
export function leanFor(target: Target, phase: Phase, leaned: boolean): "in" | "back" | null {
  if (target !== "console" && target !== "power") return null;
  if (phase === "reading" || phase === "boot") return null;
  if (leaned && phase === "nodisc") return null;
  return leaned ? "back" : "in";
}

/** Where the eye rests: the console until a disc is in, then the picture — and
 * the console itself while the camera is leaned in on it. */
export function restOn(phase: Phase, leaned = false): "console" | "screen" {
  return leaned || noDisc(phase) ? "console" : "screen";
}

/** The console's boot animation, played once on the tube when the page loads:
 * the light it throws on the room while it plays (linear RGB, brighter than
 * any dashboard screen), the seconds after the set's switch-on before it
 * starts (so the warming line and the thump lead it), and the seconds to
 * wait for its file before the set gives up on it and the console comes on
 * anyway. */
export const ANIM = { light: [0.14, 0.38, 0.05] as const, after: 0.9, patience: 20 } as const;

// ---- the camera ---------------------------------------------------------

/** A held camera: a slow two-axis sway, a few millimetres, and a breath of roll. */
export const BOB = {
  /** Metres of sway, across and up. */
  sway: [0.006, 0.004],
  /** Seconds per cycle, across and up; unequal so the path does not close. */
  period: [9.1, 5.9],
  /** Radians of roll, and its seconds per cycle. */
  roll: 0.0018,
  rollPeriod: 13.3,
} as const;

/** The pointer's pull on the camera. */
export const ATTENTION = {
  /** How far the aim leans toward the thing under the pointer, 0 to 1. */
  lean: 0.16,
  /** Radians the view turns with the pointer's place on the page, across and up. */
  drift: [0.018, 0.011],
  /** Seconds for the aim to cover most of the way to a new target. */
  aimTime: 0.55,
  /** Seconds for the focus to follow. */
  focusTime: 0.32,
  /** Seconds for the camera to travel between views. */
  travelTime: 1.1,
} as const;

export interface Sway { x: number; y: number; roll: number }

export function bob(seconds: number, still: boolean): Sway {
  if (still) return { x: 0, y: 0, roll: 0 };
  const turn = Math.PI * 2;
  return {
    x: BOB.sway[0] * Math.sin((seconds / BOB.period[0]) * turn),
    y: BOB.sway[1] * Math.sin((seconds / BOB.period[1]) * turn + 1.3),
    roll: BOB.roll * Math.sin((seconds / BOB.rollPeriod) * turn),
  };
}

/** Move `from` toward `to`, covering 1 - 1/e of the gap every `time` seconds. */
export function approach(from: number, to: number, dt: number, time: number): number {
  if (time <= 0) return to;
  return to + (from - to) * Math.exp(-dt / time);
}

// ---- how much to draw ---------------------------------------------------

/** high: depth of field, full resolution. medium: no depth of field.
 * low: fewer pixels and the picture redrawn at a third of the rate. */
export type Tier = "high" | "medium" | "low";

export interface Machine {
  /** A touch screen is the main pointer. */
  coarse: boolean;
  cores: number;
  /** Gigabytes, where the browser says. */
  memory: number;
  /** The GPU renders to half-float targets (the depth-of-field pass needs one). */
  floatTargets: boolean;
}

export function pickTier(m: Machine): Tier {
  if (m.cores <= 4 || m.memory <= 4) return "low";
  if (m.coarse || !m.floatTargets) return "medium";
  return "high";
}

/** One step down, for a machine that turns out slow. */
export function lower(tier: Tier): Tier {
  return tier === "high" ? "medium" : "low";
}

export const TIERS: Record<Tier, { pixelRatio: number; depthOfField: boolean; screenEvery: number; antialias: boolean }> = {
  high: { pixelRatio: 2, depthOfField: true, screenEvery: 1, antialias: false },
  medium: { pixelRatio: 1.5, depthOfField: false, screenEvery: 1, antialias: true },
  low: { pixelRatio: 1, depthOfField: false, screenEvery: 3, antialias: false },
};

// ---- the dashboard's rows -----------------------------------------------

/** The home screen's rows once a disc is in: the game's own, then the retail dashboard's. */
export const DISC_ROWS = { play: "Halo 2", tags: "Memory", live: "Xbox Live", another: "Settings" } as const;

// ---- the pointer --------------------------------------------------------

/** The row a pointer stands for: the one it is on, or, on the TV with a disc
 * in, the game's own row. -1 when it stands for none. */
export function rowFor(target: Target, phase: Phase, row: number): number {
  if (target !== "screen" || phase === "title" || phase === "reading" || phase === "boot") return -1;
  if (row >= 0) return row;
  return phase === "disc" ? 0 : -1;
}

/** The label by the pointer: a button's badge and what it will do. */
export interface Tip { badge: "a" | "b"; text: string }

const TIPS: Record<Exclude<Act, null>, Tip> = {
  start: { badge: "a", text: "press start" },
  open: { badge: "a", text: "open your disc" },
  eject: { badge: "b", text: "eject the disc" },
  lamp: { badge: "a", text: "switch the lamp" },
  github: { badge: "a", text: "view the code on GitHub" },
  readme: { badge: "a", text: "read the readme" },
};

/** The label for a thing under the pointer. `row` is the row it stands for
 * (`rowFor`), if any. Leaned in on the console, its body and power button
 * offer to sit you back instead of their phase's act, which the click that
 * leaned you in already ran; with a disc in, the console offers to lean in
 * where it had nothing to offer before. */
export function tipFor(target: Target, phase: Phase, row?: Row, leaned = false): Tip | null {
  if (row) return row.off ? null : { badge: "a", text: row.tip ?? (row.plain ?? row.label).toLowerCase() };
  const lean = leanFor(target, phase, leaned);
  if (lean === "back") return { badge: "b", text: "sit back" };
  const act = actFor(target, phase);
  if (act) return TIPS[act];
  return lean ? { badge: "a", text: "lean in on the console" } : null;
}

/** The things that light when the pointer is on one: itself, and the rest of
 * the console where a click on them would do the same, act and camera both.
 * Nothing lights that a click would not answer. `row` is the row the pointer
 * stands for. */
export function glowSet(target: Target, phase: Phase, row = -1, leaned = false): readonly Target[] {
  const act = actFor(target, phase), lean = leanFor(target, phase, leaned);
  if (!act && !lean) return target === "screen" && row >= 0 ? ["screen"] : [];
  if (!CONSOLE.includes(target)) return [target];
  return CONSOLE.filter((part) => actFor(part, phase) === act && leanFor(part, phase, leaned) === lean);
}

/** A pointer on the console or the case, with no disc in, asks for one: the tray comes out. */
export function invites(target: Target | null, phase: Phase): boolean {
  return phase === "nodisc" && (onConsole(target) || target === "case");
}

/** How far along its path from the case to the tray the disc hangs while the tray is held out for it. */
export const DISC_HOLD = 0.55;

/** Where the tray (0 shut, 1 out) and the disc (0 in its case, 1 on the tray)
 * head next, from where they are. The tray rests shut. It comes out while
 * the pointer invites a disc, to take one that has been opened, and to give
 * one back; the disc only passes over the tray's lip while the tray is out. */
export function trayPlan(tray: number, disc: number, seated: boolean, inviting: boolean): { tray: 0 | 1; disc: number } {
  const out = tray > 0.9;
  if (seated) {
    if (disc > 0.95) return { tray: 0, disc: 1 };
    return { tray: 1, disc: out ? 1 : Math.max(disc, DISC_HOLD) };
  }
  if (inviting) return { tray: 1, disc: disc > 0.8 && !out ? disc : DISC_HOLD };
  if (disc > 0.8 && !out) return { tray: 1, disc };
  return { tray: disc > 0.7 ? 1 : 0, disc: 0 };
}

/** The table lamp's switch: the room's baked light with it off, and the seconds the change takes. */
export const LAMP = { off: 0.4, time: 0.3 } as const;

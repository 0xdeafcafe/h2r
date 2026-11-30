// What the Xbox room shows for what the page is doing: which phase it is
// in, where the tray and the camera belong, what a click on a thing in the
// room means, and how much the machine can draw. No three.js here, so
// `bun test` covers it (test/roomState.test.ts). See
// docs/apps/h2-web/web-room.md, "States".

import type { CdView } from "../xdash/cdPlayer";

/** The room's phases. `title` is the room left alone a while (`IDLE_SECONDS`):
 * the camera sits back and the page says press start. `nodisc` is the room
 * in use; `reading`, `disc` and `boot` are the disc going in and the game
 * coming up on the TV; `editor` is the PC starting the editor. */
export type Phase = "title" | "nodisc" | "reading" | "disc" | "boot" | "editor";

/** Seconds without a key, a click, a pointer move or a pad before the room sits back to `title`. */
export const IDLE_SECONDS = 30;

/** Home.tsx's signals, as the room needs them. */
export interface PageState {
  /** Nothing has been touched for `IDLE_SECONDS`. */
  idle: boolean;
  /** A disc image or folder is being read. */
  busy: boolean;
  /** A disc is open. */
  opened: boolean;
  /** The boot load, the menu's scene or the lifted game is up. */
  booting: boolean;
  /** The PC is starting the editor. */
  editor?: boolean;
  /** The TV holds the CD player until Back: an install failed (its
   * message, or its step lit), or a remembered disc waits on the browser's
   * permission. The disc stays in. */
  held?: boolean;
}

export function phaseOf(p: PageState): Phase {
  if (p.busy) return "reading";
  if (p.opened) return p.booting ? "boot" : "disc";
  if (p.held) return "disc";
  if (p.editor) return "editor";
  return p.idle ? "title" : "nodisc";
}

/** The room's own place: no disc in, nothing on the TV or the PC but their idle pictures. */
export function inRoom(phase: Phase): boolean {
  return phase === "title" || phase === "nodisc";
}

/** Everything the room draws from. */
export interface RoomState {
  phase: Phase;
  /** The name of the disc the page remembers (Continue), or null: its case
   * stands by the console only then. */
  remembered: string | null;
  /** The install on the TV, as the Audio CD player shows it
   * (installState.ts), or null for the main menu. */
  cd: CdView | null;
  /** The game is launching: the TV's dashboard goes to the launcher's
   * black until the intro or the game's picture takes the tube. */
  launching?: boolean;
}

export const IDLE: RoomState = { phase: "nodisc", remembered: null, cd: null };

/** Where the camera is while the game comes up (Home.tsx `seat`): at the
 * TV, inside its glass, or back on the couch. */
export type Seat = "tv" | "glass" | "couch";

/** What a turn of the wheel does (`out`: turned toward the visitor).
 * While the game comes up it steps the camera: out of the glass to the TV,
 * then from the TV Back to the room; in, from the TV into the glass (the
 * owner's answer 4, boot-design-2). Otherwise out goes Back where Back is
 * the visitor's (`mayGoBack`), or sits the room back; in wakes it. A
 * message on the TV keeps the wheel from stepping into the glass. */
export function wheelStep(o: { installing: boolean; seat: Seat; mayGoBack: boolean; asking: boolean }, out: boolean): Seat | "back" | "sit" | "wake" {
  if (out) {
    if (o.installing && o.seat === "glass") return "tv";
    return o.mayGoBack ? "back" : "sit";
  }
  return o.installing && o.seat === "tv" && !o.asking ? "glass" : "wake";
}

/** How the address leaves the game's (`<room>/halo2`) when the room takes
 * back over (Home.tsx `back`, `quit`): nothing to do off it; through the
 * browser's history when the game added it this visit (`pushed`), so the
 * address and the Back button agree; otherwise replaced by the room's. */
export function leaveBy(atPlay: boolean, pushed: boolean): "here" | "history" | "replace" {
  if (!atPlay) return "here";
  return pushed ? "history" : "replace";
}

/** The view control (` or the touchpad) while the game comes up: the couch,
 * and back to the close view it left (`close`). */
export function viewSeat(seat: Seat, close: "tv" | "glass"): Seat {
  return seat === "couch" ? close : "couch";
}

/** No disc is in the console. */
export function noDisc(phase: Phase): boolean {
  return phase === "title" || phase === "nodisc" || phase === "editor";
}

/** The camera's places: the corner (`title`), the TV and the console
 * (`menu`), both from roomLayout.json's `views`, and right up to the TV's
 * glass (`tv`) and the PC's (`pc`), which room.ts frames from the screens'
 * own places. */
export type View = "title" | "menu" | "tv" | "pc";

export function viewOf(phase: Phase): View {
  if (phase === "title") return "title";
  if (phase === "nodisc") return "menu";
  return phase === "editor" ? "pc" : "tv";
}

/** The light around the eject button, linear RGB: amber with no disc, green
 * with one, the two alternating about twice a second while a disc reads. */
export function ringLight(phase: Phase, seconds: number): readonly [number, number, number] {
  const amber = [1, 0.42, 0.03] as const, green = [0.5, 0.88, 0] as const;
  if (phase === "reading") return Math.floor(seconds * 4) % 2 ? amber : green;
  return noDisc(phase) ? amber : green;
}

/** Things in the room a pointer can land on. `screen` is the whole TV set, `pc` the whole computer. */
export type Target = "console" | "tray" | "eject" | "power" | "jewel" | "case" | "screen" | "pc" | "lamp" | "github" | "plaque" | "poster" | "tvpower" | "mute" | "chair";

/** The console's own parts: the box, its tray, its eject and power buttons, and its jewel. */
export const CONSOLE: readonly Target[] = ["console", "tray", "eject", "power", "jewel"];

/** The pointer, or a click, is on the console itself: not the TV, not the game case. */
export function onConsole(target: Target | null): boolean {
  return target !== null && CONSOLE.includes(target);
}

/** What a click on a thing asks the page to do: open an ISO, continue with
 * the remembered one, start the editor, or the room's own links and lamp. */
export type Act = "open" | "continue" | "dashboard" | "editor" | "lamp" | "github" | "lagswitch" | "poster" | "tvpower" | "mute" | "wait" | null;

/** Only the room answers clicks: the Xbox opens an ISO, the case continues
 * with the remembered one (and does nothing without one), the TV hands the
 * keys or the pad to its dashboard, the PC starts the editor. */
export function actFor(target: Target, phase: Phase, remembered = false): Act {
  if (!inRoom(phase)) return null;
  if (target === "lamp") return "lamp";
  if (target === "tvpower") return "tvpower";
  if (target === "mute") return "mute";
  // The corner chair lights and labels, but a click there does nothing ("be patient").
  if (target === "chair") return "wait";
  if (target === "github") return "github";
  if (target === "plaque") return "lagswitch";
  if (target === "poster") return "poster";
  if (target === "pc") return "editor";
  if (target === "screen") return "dashboard";
  if (onConsole(target)) return "open";
  return remembered ? "continue" : null;
}

/** What the keys and a pad move between in the room: one thing for each
 * action a click there takes (the console for every part of it), so a stop
 * lights and acts as the pointer on it would. */
export function keyStops(phase: Phase, remembered = false): Target[] {
  const all: Target[] = ["console", "case", "screen", "tvpower", "mute", "pc", "lamp", "poster", "plaque", "github", "chair"];
  return all.filter((t) => actFor(t, phase, remembered));
}

/** A direction the keys or a pad press in the room. */
export type Way = "left" | "right" | "up" | "down";

/** The stop nearest `from` in `way`, on the screen (pixels): it lies ahead
 * by more than `reach` (a few pixels from a lit thing; from the screen's
 * middle, more, so what sits in the middle is neither left nor right) and
 * no more than twice as far aside as ahead (so a thing level with it is
 * never "down"), and the one with the least of how far ahead
 * plus twice how far aside wins. Nothing ahead is null. */
export function nearestIn<T>(from: { x: number; y: number }, way: Way, stops: readonly { target: T; at: { x: number; y: number } }[], skip?: T, reach = 8): T | null {
  let best: T | null = null, score = Infinity;
  for (const s of stops) {
    if (s.target === skip) continue;
    const dx = s.at.x - from.x, dy = s.at.y - from.y;
    const ahead = way === "left" ? -dx : way === "right" ? dx : way === "up" ? -dy : dy;
    const aside = way === "left" || way === "right" ? Math.abs(dy) : Math.abs(dx);
    if (ahead <= reach || aside > 2 * ahead) continue;
    const sc = ahead + 2 * aside;
    if (sc < score) { score = sc; best = s.target; }
  }
  return best;
}

/** Where the eye rests: the console in the room, the TV's glass while the disc goes in, the PC's for the editor. */
export function restOn(phase: Phase): "console" | "screen" | "pc" {
  if (inRoom(phase)) return "console";
  return phase === "editor" ? "pc" : "screen";
}

/** The console's boot animation, played once on the tube when the page loads:
 * the seconds after the set's switch-on before it starts (so the warming
 * line and the thump lead it), and the seconds to wait for its file before
 * the set gives up on it and the console comes on anyway. Its light on the
 * room is its picture's (tubeLight.ts). */
export const ANIM = { after: 0.9, patience: 20 } as const;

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
  /** Radians more the view turns as the pointer nears the window's edge
   * (about 15° across, 7° up), from `lookFrom` of the way out from the middle:
   * looking round the room, within reason. */
  look: [0.26, 0.12],
  lookFrom: 0.4,
  /** Seconds for the view to follow the pointer's turn. */
  lookTime: 0.7,
  /** Seconds for the aim to cover most of the way to a new target. */
  aimTime: 0.55,
  /** Seconds for the focus to follow. */
  focusTime: 0.32,
  /** Seconds for the camera to travel between views. */
  travelTime: 1.1,
  /** Seconds for the glide to a screen (the TV for the game, the PC's monitor for the editor): slow to leave, slow to arrive. */
  glideTime: 2.2,
  /** How much of the held camera's sway stays while it rests on a screen. */
  closeSway: 0.45,
} as const;

/** Radians the view turns for the pointer at `p` (-1 to 1, the window's
 * edges) on one axis: a little everywhere (`drift`), and more once the
 * pointer is past `lookFrom` toward the edge, easing in. */
export function lookOf(p: number, axis: 0 | 1): number {
  const out = Math.min(1, Math.max(0, (Math.abs(p) - ATTENTION.lookFrom) / (1 - ATTENTION.lookFrom)));
  const ease = out * out * (3 - 2 * out);
  return p * ATTENTION.drift[axis] + Math.sign(p) * ease * ATTENTION.look[axis];
}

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

/** One step of a critically damped spring from `at` (moving at `speed`)
 * toward `to`: it eases off and eases in, with no overshoot, arriving in
 * about `time` seconds. Returns the new place and speed. */
export function glide(at: number, speed: number, to: number, dt: number, time: number): [number, number] {
  if (time <= 0) return [to, 0];
  const w = 2 / (time / 2.5), x = w * dt;
  const decay = 1 / (1 + x + 0.48 * x * x + 0.235 * x * x * x);
  const gap = at - to, pull = (speed + w * gap) * dt;
  return [to + (gap + pull) * decay, (speed - w * pull) * decay];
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

// ---- the pointer --------------------------------------------------------

/** The label by the pointer: what a click will do. */
/** A label: its button badge and words; `off` greys the badge (a thing that lights but does nothing). */
export interface Tip { badge: "a" | "b"; text: string; off?: boolean }

/** The label for a thing under the pointer; `remembered` is the disc's name the case and TV continue with. */
export function tipFor(target: Target, phase: Phase, remembered: string | null = null): Tip | null {
  const act = actFor(target, phase, !!remembered);
  if (!act) return null;
  const text = {
    open: "open your Halo 2 ISO",
    continue: `continue with ${remembered}`,
    dashboard: "use the dashboard",
    editor: "open the editor",
    lamp: "switch the lamp",
    tvpower: "switch the TV",
    mute: "mute",
    github: "view the code on GitHub",
    lagswitch: "learn from the masters",
    poster: "in the eeeeeend",
    wait: "be patient",
  }[act];
  return act === "wait" ? { badge: "a", text, off: true } : { badge: "a", text };
}

/** The things that light when the pointer is on one: itself, or the whole
 * console for any of its parts. Nothing lights that a click would not answer. */
export function glowSet(target: Target, phase: Phase, remembered = false): readonly Target[] {
  const act = actFor(target, phase, remembered);
  if (!act) return [];
  if (act === "open") return CONSOLE;
  if (act === "continue") return ["case"];
  return [target];
}

/** A pointer on the case or the console, with a remembered disc and none in,
 * offers it: the disc lifts part way out of its case toward the tray. */
export function invites(target: Target | null, phase: Phase, remembered: boolean): boolean {
  return remembered && inRoom(phase) && (onConsole(target) || target === "case");
}

/** How far along its path from the case to the tray the disc hangs while it is offered. */
export const DISC_HOLD = 0.4;

/** Where the tray (0 shut, 1 out) and the disc (0 in its case, 1 on the tray)
 * head next, from where they are. With no disc in, the tray rests open,
 * waiting for one. A disc going in lands on the open tray, then the tray
 * shuts on it; one coming out waits for the tray to open before it leaves. */
export function trayPlan(tray: number, disc: number, seated: boolean, inviting: boolean): { tray: 0 | 1; disc: number } {
  const out = tray > 0.9;
  if (seated) {
    if (disc > 0.95) return { tray: 0, disc: 1 };
    return { tray: 1, disc: out ? 1 : Math.max(disc, DISC_HOLD) };
  }
  if (!out && disc > 0.5) return { tray: 1, disc };
  return { tray: 1, disc: inviting ? DISC_HOLD : 0 };
}

/** The table lamp's switch: the room's baked light with it off, and the seconds the change takes. */
export const LAMP = { off: 0.4, time: 0.3 } as const;

// A level Studio plays in the page (docs/apps/studio-web/web-play.md): what
// the page asks of the game worker, and the agent API's calls to it. Pure, so
// test/halo2/studioPlay.test.ts covers it without a browser.
//
// The game answers the same agent API as the native one, over the lines the
// dev relay carries (./agentLink.ts); here the page itself is the relay's
// other end (`pageSocket`), so nothing leaves the tab.

import type { AgentLink, AgentSocket } from "./agentLink";

/** The worker's read handle for the map file the page hands over: after the
 * disc (1) and the other discs (2 to 4), before the loose folders (16). */
export const PLAY_MAP = 5;

/** The handles for what Forge and Firefight built (forgeMaker.ts, `BuiltFiles`),
 * each while the runtime reads it: the first, and how many. */
export const FORGE_FILES_FROM = 6;
export const FORGE_FILES_HELD = 10;

/** How a level starts: Studio's words for the runtime's options (crates/apps/web-runtime/src/options.rs, `Play`). */
export interface PlaySetup {
  /** The map file's name with no folder or ending. */
  stem: string;
  variant?: string;
  timeLimit?: number;
  score?: number;
  difficulty?: string;
  /** How many bots play the round, and how well: the level is then hosted as a lobby they join, inside the runtime. */
  bots?: number;
  skill?: string;
  /** Nothing moves once it is loaded, until `sim.mount`. */
  hold?: boolean;
  /** The level starts in Forge: with the kit when it is the disc's own, and as it is when the page hands it over. */
  forge?: boolean;
  /** The map variant Forge opens with, what its file holds. It goes to the runtime by itself (`h2rt_forge_open`), not in the options. */
  forgeMap?: string;
}

/** What the lobby's keys are drawn from: the runtime has no randomness of its own. */
function lobbySeed(): string {
  return Array.from(crypto.getRandomValues(new Uint8Array(32)), (b) => b.toString(16).padStart(2, "0")).join("");
}

/** The runtime's option string for `s`: a value it could not hold is refused here, not passed on. */
export function playOptions(s: PlaySetup): string {
  if (!/^[a-z0-9_-]+$/i.test(s.stem)) throw new Error(`${s.stem} is not a name the game can open a level by`);
  const word = (key: string, value: string | undefined) => {
    if (value === undefined) return null;
    if (!/^[a-z0-9_-]+$/i.test(value)) throw new Error(`${value} is not a ${key} the game knows`);
    return `${key}=${value}`;
  };
  const count = (key: string, value: number | undefined) => {
    if (value === undefined) return null;
    if (!Number.isInteger(value) || value < 0) throw new Error(`${value} is not a whole number for ${key}`);
    return `${key}=${value}`;
  };
  return [
    `play=${s.stem}`, "agent=1",
    word("variant", s.variant), word("difficulty", s.difficulty),
    count("time_limit", s.timeLimit), count("score", s.score),
    count("bots", s.bots), word("skill", s.skill), s.bots ? `live_seed=${lobbySeed()}` : null,
    s.hold ? "hold=1" : null, s.forge ? "forge=1" : null,
  ].filter(Boolean).join(" ");
}

/** The worker's end of the page's own link: `post` carries a message to the
 * page, and `take` one from it. */
export function pageLink(post: (text: string) => void): { link: AgentLink; take(text: string): void } {
  const socket: AgentSocket = { readyState: 1, send: post, close() {}, onopen: null, onerror: null, onclose: null, onmessage: null };
  const link: AgentLink = { socket, early: [] };
  return {
    link,
    take(text) {
      if (socket.onmessage) socket.onmessage({ data: text });
      else link.early.push(text);
    },
  };
}

/** An answer to a call: its result, or why there is none. */
export type Answer = { ok: true; result: unknown } | { ok: false; why: string };

const CONNECTION = 1;

/** The page's end: calls to the game, answered in any order. A call made
 * before the game is up goes with the first of them, once it is. */
export class GameCalls {
  private next = 1;
  private readonly waiting = new Map<number, (a: Answer) => void>();
  private held: string[] | null = [];

  constructor(private readonly post: (text: string) => void) {}

  /** Call `method`; `done` hears its answer once. */
  call(method: string, params: unknown, done: (a: Answer) => void = () => {}): void {
    const id = this.next++;
    this.waiting.set(id, done);
    const line = JSON.stringify({ jsonrpc: "2.0", id, method, ...(params == null ? {} : { params }) });
    const text = JSON.stringify({ t: "line", id: CONNECTION, line });
    if (this.held) this.held.push(text);
    else this.post(text);
  }

  /** A message of the worker's end. */
  take(text: string): void {
    const m = JSON.parse(text) as { t?: string; line?: string };
    if (m.t === "ready") {
      const held = this.held ?? [];
      this.held = null;
      this.post(JSON.stringify({ t: "open", id: CONNECTION }));
      // What moves the player or the camera needs the claim, once.
      this.post(JSON.stringify({ t: "line", id: CONNECTION, line: JSON.stringify({ jsonrpc: "2.0", method: "session.claim" }) }));
      for (const line of held) this.post(line);
      return;
    }
    if (m.t === "close") {
      this.end("the game closed the call");
      return;
    }
    if (m.t !== "line" || !m.line) return;
    const got = JSON.parse(m.line) as { id?: number; result?: unknown; error?: { message?: string } };
    if (typeof got.id !== "number") return;
    const done = this.waiting.get(got.id);
    if (!done || !("result" in got || "error" in got)) return;
    this.waiting.delete(got.id);
    done(got.error ? { ok: false, why: got.error.message ?? "the game refused it" } : { ok: true, result: got.result });
  }

  /** The game is gone: whoever waits hears why. */
  end(why: string): void {
    const waiting = [...this.waiting.values()];
    this.waiting.clear();
    for (const done of waiting) done({ ok: false, why });
  }
}

/** Why this browser cannot play, or null: said before a press of Play does anything. */
export function cannotPlay(nav: { gpu?: unknown; deviceMemory?: number }): string | null {
  if (!nav.gpu) return "This browser has no WebGPU, and the game draws with it. Open this page in Chrome or Edge";
  // `deviceMemory` is a power of two and stops at 8; browsers without it say nothing.
  if (nav.deviceMemory !== undefined && nav.deviceMemory < 4) {
    return `This computer has ${nav.deviceMemory} GB of memory, and the game and the editor need 4 GB together`;
  }
  return null;
}

/** What went wrong in words, for a failure whose cause is known. */
export function playFailure(message: string): string {
  if (/out of memory|could not allocate|memory\.grow|Array buffer allocation|table\.grow|WebAssembly\.Memory/i.test(message)) {
    return "There was not enough memory in this tab for the game. Close other tabs, or save and open the page again, then press Play";
  }
  return message;
}

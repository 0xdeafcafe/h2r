// Which browser pad sits on which of Halo 2's four controller ports
// (docs/runtime/web-runtime/web-runtime.md, "Input"). A pad keeps the port
// it took when it connected until it unplugs; a new pad takes the lowest
// free port; an unplugged pad's port stays empty, so nobody shifts up a
// port mid-game. A fifth pad waits for a free port. The page keeps one map
// (`padPorts`): the game (LiftedGame.tsx) reads it, and so can anything else
// that shows a pad on its port. The pads come from `ownedPads`
// (lib/pads.ts): while another tab owns them, every port here is empty.

import type { PadLike } from "./pageInput";

/** The controller ports the runtime fills. */
export const PORTS = 4;

/** What the port map reads of a `Gamepad`: its slot in the browser's list
 * and its name tell one pad from another. */
export interface PortPad extends PadLike {
  /** `Gamepad.index`; the pad's place in the list where it has none. */
  readonly index?: number;
  /** `Gamepad.connected`; a pad without it is connected. */
  readonly connected?: boolean;
}

/** A pad's key: its index and its name, so a different pad the browser
 * hands the same index is a new pad. */
export const padKey = (pad: PortPad, at: number): string => `${pad.index ?? at}:${pad.id ?? ""}`;

/** The pads on the ports, kept from one read of the browser's pads to the next. */
export class PadPorts {
  private keys: (string | null)[] = Array(PORTS).fill(null);

  /** The browser's pads (`ownedPads`' list) on the ports:
   * each port's pad, `null` for an empty one. Pads gone from the list free
   * their ports; pads new to it take the lowest free ones, in list order. */
  assign<P extends PortPad>(pads: readonly (P | null | undefined)[]): (P | null)[] {
    const here = new Map<string, P>();
    pads.forEach((p, at) => {
      if (p && p.connected !== false) here.set(padKey(p, at), p);
    });
    this.keys = this.keys.map((k) => (k != null && here.has(k) ? k : null));
    for (const k of here.keys()) {
      if (this.keys.includes(k)) continue;
      const free = this.keys.indexOf(null);
      if (free < 0) break;
      this.keys[free] = k;
    }
    return this.keys.map((k) => (k == null ? null : here.get(k)!));
  }

  /** Each port's pad key, `null` for an empty port, as of the last `assign`. */
  ports(): readonly (string | null)[] {
    return this.keys;
  }
}

/** The page's one port map. */
export const padPorts = new PadPorts();

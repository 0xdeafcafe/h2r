// One tab reads the gamepads at a time. A browser hands a pad's input to
// every visible tab, so two of the site's windows side by side would both
// act on one press. The tab the player used last (focused, clicked or
// typed in) claims the pads over a BroadcastChannel; the others read them
// as unplugged until they are used again. See docs/live/web/web-app.md,
// "Gamepads".

const CHANNEL = "h2r.pads";

/** Whether this tab reads the pads, and the way to claim them. */
export interface PadClaim {
  owns(): boolean;
  claim(): void;
}

/** The claim over `channel` (a BroadcastChannel, or a stand-in), owned at the
 * start when `focused`. */
export function padClaim(channel: Pick<BroadcastChannel, "postMessage"> & { onmessage: ((e: MessageEvent) => void) | null }, focused: boolean, id = `${Math.random()}`): PadClaim {
  let owner = focused;
  channel.onmessage = (e: MessageEvent) => {
    const from = (e.data as { claim?: string } | null)?.claim;
    if (from && from !== id) owner = false;
  };
  const claim = () => {
    if (owner) return;
    owner = true;
    channel.postMessage({ claim: id });
  };
  if (focused) channel.postMessage({ claim: id });
  return { owns: () => owner, claim };
}

let mine: PadClaim | null = null;

function claimHere(): PadClaim | null {
  if (mine) return mine;
  if (typeof window === "undefined" || typeof BroadcastChannel === "undefined") return null;
  mine = padClaim(new BroadcastChannel(CHANNEL), document.hasFocus());
  const take = () => mine!.claim();
  addEventListener("focus", take);
  addEventListener("pointerdown", take, { capture: true });
  addEventListener("keydown", take, { capture: true });
  return mine;
}

/** The gamepads, as `navigator.getGamepads()` gives them, in the tab that
 * owns them; none in any other. */
export function ownedPads(): (Gamepad | null)[] {
  if (typeof navigator === "undefined" || typeof navigator.getGamepads !== "function") return [];
  const c = claimHere();
  return !c || c.owns() ? [...navigator.getGamepads()] : [];
}

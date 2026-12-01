// A worker's frame clock that stops while the page is hidden. A dedicated
// worker has requestAnimationFrame where it has OffscreenCanvas, and the
// browser stops that with the tab; elsewhere a timer stands in, which
// would keep drawing in a hidden tab, so the page tells the worker when it
// is hidden (`followVisibility`) and the clock parks the next frame until
// it shows again. See docs/runtime/web-runtime/web-runtime.md.

/** The page to a worker: whether the page shows. */
export type VisibleRequest = { op: "visible"; visible: boolean };

export interface FrameClock {
  /** Run `f` on the next frame, or when the page next shows. */
  next(f: (t: number) => void): void;
  /** Run `f` as the next task, without waiting for the display (the game
   * is behind: a step is still due), or when the page next shows. */
  soon(f: (t: number) => void): void;
  /** The page shows, or is hidden. */
  visible(on: boolean): void;
}

export function frameClock(scope: { requestAnimationFrame?: (f: (t: number) => void) => number } = self as never): FrameClock {
  let hidden = false;
  let parked: ((t: number) => void) | null = null;
  const next = (f: (t: number) => void) => {
    if (hidden) { parked = f; return; }
    if (typeof scope.requestAnimationFrame === "function") scope.requestAnimationFrame(f);
    else setTimeout(() => f(performance.now()), 1000 / 60);
  };
  // A message to ourselves runs as the next task, after any input or page
  // messages already queued, with no timer clamp and no wait for vsync.
  let soonQueue: ((t: number) => void)[] = [];
  let channel: MessageChannel | null = null;
  const soon = (f: (t: number) => void) => {
    if (hidden) { parked = f; return; }
    if (typeof MessageChannel !== "function") { setTimeout(() => f(performance.now()), 0); return; }
    if (!channel) {
      channel = new MessageChannel();
      channel.port1.onmessage = () => {
        const due = soonQueue;
        soonQueue = [];
        const t = performance.now();
        for (const g of due) g(t);
      };
    }
    soonQueue.push(f);
    channel.port2.postMessage(0);
  };
  return {
    next,
    soon,
    visible(on) {
      hidden = !on;
      if (on && parked) { const f = parked; parked = null; next(f); }
    },
  };
}

/** Tell `worker` whenever the page is hidden or shows; stop with the returned function. */
export function followVisibility(worker: Worker, doc: Document = document): () => void {
  const send = () => worker.postMessage({ op: "visible", visible: doc.visibilityState === "visible" } satisfies VisibleRequest);
  send();
  doc.addEventListener("visibilitychange", send);
  return () => doc.removeEventListener("visibilitychange", send);
}

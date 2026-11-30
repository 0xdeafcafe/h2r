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
  return {
    next,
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

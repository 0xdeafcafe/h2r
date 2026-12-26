// A `document` whose canvases paint nothing, for tests that build the
// replica's screens, whose words are painted on canvases.
import { afterAll } from "bun:test";

const ctx: object = new Proxy({}, {
  get: (_t, k) => (k === "measureText" ? () => ({ width: 10, actualBoundingBoxAscent: 5, actualBoundingBoxDescent: 1 }) : () => ctx),
  set: () => true,
});

/** Puts the document in place until the tests of the calling file (or
 *  `describe`) end. Every file runs in one process, and a component that
 *  finds a `document` left behind takes itself to be in a browser. */
export function fakeDocument(): void {
  const g = globalThis as { document?: unknown };
  if (g.document !== undefined) return;
  g.document = { createElement: () => ({ width: 1, height: 1, getContext: () => ctx, style: {} }) };
  afterAll(() => { delete g.document; });
}

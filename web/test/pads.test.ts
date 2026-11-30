import { expect, test } from "bun:test";
import { padClaim } from "../src/lib/pads";

/** Two tabs on one in-memory channel. */
function tabs() {
  const ends: { onmessage: ((e: MessageEvent) => void) | null; postMessage(m: unknown): void }[] = [];
  const end = () => {
    const me = { onmessage: null as ((e: MessageEvent) => void) | null, postMessage: (m: unknown) => { for (const o of ends) if (o !== me) o.onmessage?.({ data: m } as MessageEvent); } };
    ends.push(me);
    return me;
  };
  return { a: end(), b: end() };
}

test("the tab used last owns the pads; the other reads none", () => {
  const { a, b } = tabs();
  const ta = padClaim(a, true, "a");
  const tb = padClaim(b, false, "b");
  expect(ta.owns()).toBe(true);
  expect(tb.owns()).toBe(false);
  tb.claim(); // the player focuses tab b and presses a button there
  expect(tb.owns()).toBe(true);
  expect(ta.owns()).toBe(false);
  ta.claim();
  expect(ta.owns()).toBe(true);
  expect(tb.owns()).toBe(false);
});

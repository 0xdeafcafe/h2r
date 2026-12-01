import { describe, expect, test } from "bun:test";
import { HINT, createPlaceHint, hintText, type HintStore } from "../../src/halo2/placeHint";

const memory = (): HintStore & { data: Map<string, string> } => {
  const data = new Map<string, string>();
  return { data, getItem: (k) => data.get(k) ?? null, setItem: (k, v) => { data.set(k, v); } };
};

/** `HINT.stuck` inputs that did nothing, a second apart from `at`; the last one's answer. */
const stuck = (h: ReturnType<typeof createPlaceHint>, at: number) => {
  let out = false;
  for (let i = 0; i < HINT.stuck; i++) out = h.nothing(at + i);
  return out;
};

describe("the place hint", () => {
  test("wanted until the visitor changes place, and remembered", () => {
    const store = memory();
    const h = createPlaceHint(store);
    expect(h.wanted).toBe(true);
    h.switched();
    expect(h.wanted).toBe(false);
    expect(createPlaceHint(store).wanted).toBe(false);
  });

  test("inputs that did nothing bring it back only when close together", () => {
    const h = createPlaceHint(memory());
    h.switched();
    expect(h.nothing(0)).toBe(false);
    expect(h.nothing(HINT.within + 1)).toBe(false);
    expect(h.nothing(2 * HINT.within + 2)).toBe(false);
    expect(stuck(h, 100)).toBe(true);
  });

  test("once learned it comes back at most HINT.reshows times", () => {
    const store = memory();
    const h = createPlaceHint(store);
    h.switched();
    const back = [0, 1, 2, 3].map((i) => stuck(h, i * 100));
    expect(back.filter(Boolean).length).toBe(HINT.reshows);
    expect(stuck(createPlaceHint(store), 1000)).toBe(false);
  });

  test("an unreadable store starts fresh", () => {
    const h = createPlaceHint({ getItem: () => "{nope", setItem: () => { throw new Error("full"); } });
    expect(h.wanted).toBe(true);
    h.switched();
    expect(h.wanted).toBe(false);
  });

  test("the words name the device's key and what the wheel does there", () => {
    expect(hintText("game", "keys", false)).toBe("Press ` to step out and watch on the TV");
    expect(hintText("game", "pad", false)).toContain("the Xbox button");
    expect(hintText("game", "pad", true)).toContain("the touchpad");
    expect(hintText("tv", "keys", false)).toBe("Scroll back to sit on the couch · ` to play again");
    expect(hintText("couch", "keys", false)).toBe("Scroll in to go to the TV · ` to play again");
    expect(hintText("tv", "pad", false)).toBe("Press the Xbox button to play again");
  });
});

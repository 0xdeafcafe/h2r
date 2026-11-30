import { describe, expect, test } from "bun:test";
import { BODY_CAP, LINE_DROP, layoutBody } from "../src/xdash/text";

/** A face where every character is 0.5 cap heights wide. */
const half = (s: string) => s.length * 0.5;

describe("a Body Text node's lines", () => {
  test("the Body face's cap is 0.58 of a line, and a line drops 1.0", () => {
    expect(BODY_CAP).toBe(0.58);
    expect(LINE_DROP).toBe(1);
  });

  test("without a width, only newlines break, each dropping one line", () => {
    expect(layoutBody("Searching for saved games and accounts...\nPlease wait.", undefined, half)).toEqual([
      { text: "Searching for saved games and accounts...", y: 0 },
      { text: "Please wait.", y: -1 },
    ]);
    expect(layoutBody("a\r\nb\rc", 0, half).map((l) => l.y)).toEqual([0, -1, -2]);
  });

  test("a width wraps at the last space that fits, one line per wrap", () => {
    // 5.8 node units is 10 cap heights: 20 characters.
    expect(layoutBody("Searching for saved games and accounts...", 5.8, half)).toEqual([
      { text: "Searching for saved", y: 0 },
      { text: "games and", y: -1 },
      { text: "accounts...", y: -2 },
    ]);
  });

  test("wraps and newlines drop alike", () => {
    const lines = layoutBody("one two three\nfour", 5 * 0.5 * BODY_CAP, half);
    expect(lines).toEqual([
      { text: "one", y: 0 },
      { text: "two", y: -1 },
      { text: "three", y: -2 },
      { text: "four", y: -3 },
    ]);
  });

  test("a word wider than the width keeps a line to itself", () => {
    expect(layoutBody("a unbreakableword b", 1, half)).toEqual([
      { text: "a", y: 0 },
      { text: "unbreakableword", y: -1 },
      { text: "b", y: -2 },
    ]);
  });

  test("an empty line still takes its drop", () => {
    expect(layoutBody("a\n\nb", undefined, half)).toEqual([
      { text: "a", y: 0 },
      { text: "", y: -1 },
      { text: "b", y: -2 },
    ]);
  });
});

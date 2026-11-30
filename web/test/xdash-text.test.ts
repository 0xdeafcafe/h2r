import { describe, expect, test } from "bun:test";
import { BODY_CAP, CAP, LINE_DROP, layoutBody, measure } from "../src/xdash/text";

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

describe("the Heading face's widths", () => {
  // Retail's word widths in cap heights, measured on the captures and
  // corrected for each text plane's perspective
  // (docs/live/web/notes/2026-11-30-xdash-heading-width.md).
  const retail: [string, number][] = [
    ["MEMORY", 6.69], ["MUSIC", 5.70], ["XBOX LIVE", 9.97], ["SETTINGS", 9.11], // main menu
    ["XBOX HARD DISK", 14.2], // Games, f071-35.0s
    ["GAMERTAG", 9.48], // the create capture
  ];
  test("each word is within 5% of retail's", () => {
    for (const [word, caps] of retail) expect(Math.abs(measure("heading", word) / caps - 1)).toBeLessThan(0.05);
  });

  test("the face is monospaced: a letter is 0.97 cap, its advance 1.16, a space 0.77 letter to letter", () => {
    expect(measure("heading", "M")).toBeCloseTo(0.97, 5);
    expect(measure("heading", "I")).toBeCloseTo(0.97, 5);
    expect(measure("heading", "MI") - measure("heading", "M")).toBeCloseTo(1.16, 5);
    expect(measure("heading", "M I") - 2 * measure("heading", "M")).toBeCloseTo(0.77, 5);
  });

  test("the heading cap is 0.605 of a Text node's unit", () => {
    expect(CAP.heading).toBe(0.605);
  });
});

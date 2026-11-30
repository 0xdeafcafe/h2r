import { describe, expect, test } from "bun:test";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";

// Every pad read goes through lib/pads.ts's ownedPads(), so a press acts in
// one tab only (docs/live/web/web-app.md, "Gamepads"). A direct
// navigator.getGamepads() call elsewhere would act in every visible window.
const SRC = join(import.meta.dir, "../src");

function files(dir: string): string[] {
  return readdirSync(dir).flatMap((n) => {
    const p = join(dir, n);
    return statSync(p).isDirectory() ? files(p) : /\.tsx?$/.test(n) ? [p] : [];
  });
}

describe("pads", () => {
  test("only lib/pads.ts reads navigator.getGamepads()", () => {
    const direct = files(SRC)
      .filter((f) => !f.endsWith(join("lib", "pads.ts")))
      .filter((f) => /getGamepads\s*\??\.?\s*\(/.test(readFileSync(f, "utf8")));
    expect(direct).toEqual([]);
  });
});

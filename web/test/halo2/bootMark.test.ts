import { describe, expect, test } from "bun:test";
import { REASON_MAX, UNFINISHED, abandoned, broke, brokeText, fine, lastFailure, mayStartByItself, sameDisc, shortReason, started, type Marked } from "../../src/halo2/bootMark";

const iso: Marked = { kind: "iso", name: "halo2.iso", size: 100, modified: 5 };
const id = { kind: "iso" as const, name: "halo2.iso", size: 100, modified: 5 };

describe("the remembered disc's boot mark", () => {
  test("a disc never booted, or booted fine, starts by itself", () => {
    expect(mayStartByItself(iso)).toBe(true);
    expect(mayStartByItself(fine(broke(iso, id, "Step 0 trapped: unreachable", 1), id))).toBe(true);
    expect(mayStartByItself(null)).toBe(false);
  });

  test("a boot that broke keeps the disc from starting by itself, with its reason", () => {
    const r = broke(started(iso, id, 1), id, "  Step 0 trapped: unreachable\n  at wasm-function[12]  ", 2);
    expect(mayStartByItself(r)).toBe(false);
    expect(lastFailure(r)).toEqual({ at: 2, message: "Step 0 trapped: unreachable\n  at wasm-function[12]" });
    expect(brokeText(r.name, lastFailure(r)!.message)).toBe("The last boot of halo2.iso failed: Step 0 trapped: unreachable. It won't start by itself until you try it again.");
  });

  test("a boot left unfinished (the tab closed or died) counts as broken", () => {
    const r = started(iso, id, 1);
    expect(mayStartByItself(r)).toBe(false);
    expect(lastFailure(r)?.message).toBe(UNFINISHED);
  });

  test("Back before a verdict forgets the boot, but not a break from before", () => {
    expect(abandoned(started(iso, id, 1), id)).toEqual(iso);
    const before = broke(iso, id, "The machine failed", 1);
    const retried = started(before, id, 2);
    expect(retried.boot?.state).toBe("booting");
    expect(lastFailure(abandoned(retried, id))).toEqual({ at: 1, message: "The machine failed" });
  });

  test("trying a broken disc anyway and booting fine clears the mark", () => {
    const r = fine(started(broke(iso, id, "x", 1), id, 2), id);
    expect(r.boot).toBeUndefined();
    expect(r).toEqual(iso);
  });

  test("a mark is only for the same disc", () => {
    const other = { kind: "iso" as const, name: "other.iso" };
    expect(broke(iso, other, "x", 1)).toBe(iso);
    expect(started(iso, other, 1)).toBe(iso);
    const marked = broke(iso, id, "x", 1);
    expect(fine(marked, other)).toBe(marked);
    expect(sameDisc(iso, { ...id, size: 101 })).toBe(false);
    expect(sameDisc(iso, { kind: "folder", name: "halo2.iso" })).toBe(false);
    // A folder has no size or time: kind and name decide.
    expect(sameDisc({ kind: "folder", name: "Halo 2" }, { kind: "folder", name: "Halo 2" })).toBe(true);
  });

  test("a reason is its first line, without a trailing stop, and short", () => {
    expect(shortReason("The runtime refused the boot.\nmore")).toBe("The runtime refused the boot");
    const long = shortReason("x".repeat(500));
    expect(long.length).toBe(REASON_MAX);
    expect(long.endsWith("…")).toBe(true);
    expect(broke(iso, id, "   ", 1).boot).toEqual({ state: "broke", at: 1, message: "The game stopped" });
  });
});

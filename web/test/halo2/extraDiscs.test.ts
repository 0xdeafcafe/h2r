import { describe, expect, test } from "bun:test";
import { EXTRA_KINDS, addDisc, addedDiscs, extraCode, extraHandle, extraImage, fileOf, onDiscs, removeDisc } from "../../src/halo2/extraDiscs";

const file = (name: string) => ({ name, size: 1 }) as unknown as File;

describe("extra discs", () => {
  test("each kind has the runtime's code and a handle after Halo 2's", () => {
    expect(EXTRA_KINDS.map(extraCode)).toEqual([0, 1, 2]);
    expect(EXTRA_KINDS.map(extraHandle)).toEqual([2, 3, 4]);
  });

  test("a handle finds its own file", () => {
    const h2 = file("h2.iso");
    const extras = { halo1: file("h1.iso"), halo3: file("h3.iso") };
    expect(fileOf(1, h2, extras)).toBe(h2);
    expect(fileOf(3, h2, extras)).toBe(extras.halo1);
    expect(fileOf(4, h2, extras)).toBe(extras.halo3);
    expect(fileOf(2, h2, extras)).toBeNull();
    expect(fileOf(9, h2, extras)).toBeNull();
    expect(fileOf(1, null, undefined)).toBeNull();
  });

  test("an extra disc is one image", () => {
    expect(extraImage([{ name: "pack.XISO" }]).ok).toBe(true);
    expect(extraImage([{ name: "a.iso" }, { name: "b.iso" }]).ok).toBe(false);
    expect(extraImage([{ name: "default.xbe" }]).ok).toBe(false);
  });

  test("added discs are held and announced", () => {
    let heard = 0;
    const stop = onDiscs(() => heard++);
    addDisc("halo3", file("h3.iso"));
    expect(Object.keys(addedDiscs())).toEqual(["halo3"]);
    removeDisc("halo3");
    expect(addedDiscs()).toEqual({});
    stop();
    addDisc("halo1", file("h1.iso"));
    expect(heard).toBe(2);
    removeDisc("halo1");
  });
});

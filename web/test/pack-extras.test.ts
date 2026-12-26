// Packed version 9: a version 8 stream with each player's sample from the
// tick before the frame's and active camouflage.
import { describe, expect, test } from "bun:test";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { chunkContainer } from "../src/api/chunk";
import { FrameDecoder, PackError, dyaw, isMachineBaseline, records, unoct } from "../src/api/pack";
import { oct } from "../src/api/pack-math";
import type { Frame } from "../src/api/types";
import { RangeWriter, leb } from "./range-writer";

const dir = join(import.meta.dir, "fixtures/pack");
/** A recorded version 7 key with sixteen players: a version 9 key holds one. */
const inner = records(await chunkContainer(new Uint8Array(readFileSync(join(dir, "v7-chunk.bin")))))[0]!;
const plain = new FrameDecoder().decode(inner).frame;
const BASE = 8 * 24 * 128 + 256;

/** A version 9 key around `inner`, its section written by `section`. */
function key(section: (w: RangeWriter) => void): Uint8Array {
  const w = new RangeWriter();
  section(w);
  return Uint8Array.from([9 | 16, 0, ...leb(inner.length), ...inner, ...w.finish()]);
}

const nobodyMid = (w: RangeWriter) => { for (let i = 0; i < 16; i++) w.bit(BASE + 1, false); };

describe("packed version 9", () => {
  test("camouflage is on the units that have it", () => {
    const camo = (levels: Record<number, number>) => key(w => {
      nobodyMid(w);
      w.bit(BASE, false);
      for (let i = 0; i < 16; i++) w.uint(BASE + 32, levels[i] ?? 0);
    });
    const got = new FrameDecoder().decode(camo({ 2: 3, 9: 1 })).frame;
    expect(got).toEqual({ ...plain, players: plain.players.map((p, i) => i === 2 ? { ...p, camo: 3 } : i === 9 ? { ...p, camo: 1 } : p) });
    expect(new FrameDecoder().decode(camo({})).frame).toEqual(plain);
    expect(() => new FrameDecoder().decode(camo({ 0: 4 }))).toThrow(PackError);
  });

  test("a key's samples sit back along the velocity, plus what was sent", () => {
    const off = [5, -2, 0];
    const got = new FrameDecoder().decode(key(w => {
      for (let i = 0; i < 16; i++) {
        w.bit(BASE + 1, i === 3);
        if (i !== 3) continue;
        off.forEach((v, k) => w.signed(BASE + 64 + 32 * k, v));
        w.signed(BASE + 160, -7);
        w.bit(BASE + 3, true);
        w.signed(BASE + 192, 4);
        w.signed(BASE + 224, -9);
      }
      w.bit(BASE, true);
    }));
    expect(got.keyframe).toBe(true);
    expect(isMachineBaseline(got.frame)).toBe(true);
    const p = plain.players[3]!, mid = got.frame.players[3]!.mid!;
    const pos = off.map((v, k) => {
      const n = 8 * p.vel![k]! * 128;
      return (p.pos[k]! * 1024 - Math.trunc((n + 15 * Math.sign(n)) / 30) + v) / 1024;
    });
    expect(mid.pos).toEqual(pos as typeof mid.pos);
    const yaw = Math.round(p.yaw / (2 * Math.PI) * 16384);
    expect(mid.yaw).toBeCloseTo(dyaw((yaw - 7 + 16384) % 16384), 12);
    const [x, y] = oct(...p.aim!);
    expect(mid.aim).toEqual(unoct(x + 4, y - 9, 16382));
    // Nobody else has one, and nothing else changed.
    expect(got.frame).toEqual({ ...plain, players: plain.players.map((q, i) => i === 3 ? { ...q, mid } : q) });
  });

  test("a damaged key is refused", () => {
    const bytes = key(w => { nobodyMid(w); w.bit(BASE, true); });
    expect(new FrameDecoder().decode(bytes).frame).toEqual(plain);
    for (const n of [2, 5, inner.length, bytes.length - 1])
      expect(() => new FrameDecoder().decode(bytes.subarray(0, n))).toThrow(PackError);
    expect(() => new FrameDecoder().decode(Uint8Array.from([...bytes, 0]))).toThrow(PackError);
  });

  // `golden_vectors` in live-proto's pack tests writes it.
  const golden = join(dir, "v9-multiplayer.bin");
  test.skipIf(!existsSync(golden))("the Rust writer's stream reads to its frames", () => {
    const want = JSON.parse(readFileSync(join(dir, "v9-multiplayer.json"), "utf8")) as Frame[];
    const got: Frame[] = [];
    new FrameDecoder().forEachRecord(new Uint8Array(readFileSync(golden)), f => got.push(f));
    expect(got).toEqual(want);
    expect(got.at(-1)!.players.every(p => p.mid)).toBe(true);
    expect(new Set(got.map(f => f.players[3]!.camo ?? 0))).toEqual(new Set([0, 1, 2, 3]));
  });
});

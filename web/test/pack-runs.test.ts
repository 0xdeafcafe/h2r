// Recorded chunks of codec 2: a version 9 key and its deltas on one stream.
import { describe, expect, test } from "bun:test";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { chunkContainer, chunkHeader, decodeChunk } from "../src/api/chunk";
import { PackError, isMachineBaseline } from "../src/api/pack";
import { runFrames } from "../src/api/pack-runs";
import type { Frame } from "../src/api/types";
import { RangeWriter, leb } from "./range-writer";

// An empty version 7 key for game g, tick 10 (pack-v8.test.ts).
const inner = Buffer.from("778039ab000028499204", "hex");
const META = 8 * 24 * 128, BASE = META + 256, STEP = BASE + 256;

/** A run of empty frames `steps` ticks apart; the second delta moves
 *  machine 5 to 200. */
function run(steps: readonly number[]): number[] {
  // The key's own section ends its range payload; its models go on.
  const w = new RangeWriter();
  w.bit(BASE, true);
  const key = [9 | 16, 0, ...leb(inner.length), ...inner, ...w.finish()];
  w.restart();
  steps.forEach((step, n) => {
    w.uint(STEP, step);
    w.bit(META, false);
    for (let list = 0; list < 8; list++) {
      const at = list * 24 * 128 + 23 * 128;
      if (list === 3 || list === 4 || list === 6) w.bit(at + 40, true);
      else w.signed(at, 0);
    }
    w.bit(META + 37, n === 1);
    if (n === 1) { w.uint(META + 96, 0); w.uint(META + 128, 5); w.literal(200); }
    w.bit(BASE, true);
  });
  const stream = steps.length ? w.finish() : [];
  return [...leb(key.length), ...key, ...leb(steps.length), ...leb(stream.length), ...stream];
}

function chunkOf(body: readonly number[], frames: number, raw = body.length): Uint8Array {
  return Uint8Array.from([0x48, 0x32, 0x43, 0x4b, 1, 2, ...leb(raw), ...leb(frames), ...leb(10), ...leb(18), ...body]);
}

const empty = (tick: number): Frame => ({ game_id: "g", tick, players: [] });

describe("runs", () => {
  test("a chunk's frames come off one stream, and each run starts afresh", async () => {
    const got = await decodeChunk(chunkOf([...run([2, 2, 4]), ...run([]), ...run([1])], 7));
    expect(got).toEqual([empty(10), empty(12), { ...empty(14), machine_positions: [{ i: 5, p: 200 }] }, empty(18),
      empty(10), empty(10), empty(11)]);
    expect(got.map(isMachineBaseline)).toEqual([true, false, false, false, true, true, false]);
  });

  test("a chunk of runs says so, and has no records", async () => {
    const chunk = chunkOf(run([2]), 2);
    expect(chunkHeader(chunk).codec).toBe(2);
    await expect(chunkContainer(chunk)).rejects.toThrow("no records");
  });

  test("damaged runs are refused", async () => {
    const good = run([2, 2, 4]);
    for (let n = 1; n < good.length; n++) expect(() => runFrames(Uint8Array.from(good.slice(0, n)), 4)).toThrow(PackError);
    for (const frames of [0, 3, 5]) expect(() => runFrames(Uint8Array.from(good), frames)).toThrow(PackError);
    expect(() => runFrames(Uint8Array.from([...good, 0]), 4)).toThrow(PackError);
    expect(() => runFrames(Uint8Array.from(good), 1 << 20)).toThrow("too large");
    await expect(decodeChunk(chunkOf(good, 4, good.length + 1))).rejects.toThrow("does not match");
  });

  // `golden_chunk_matches_the_writer` in live-proto's chunk tests writes it.
  const dir = join(import.meta.dir, "fixtures/pack"), golden = join(dir, "v9-chunk.bin");
  test.skipIf(!existsSync(golden))("the Rust writer's chunk reads to its frames", async () => {
    const got = await decodeChunk(new Uint8Array(readFileSync(golden)));
    expect(got).toEqual(JSON.parse(readFileSync(join(dir, "v9-chunk.json"), "utf8")));
    expect(got.map(isMachineBaseline).flatMap((b, i) => b ? [i] : [])).toEqual([0, 12]);
  });
});

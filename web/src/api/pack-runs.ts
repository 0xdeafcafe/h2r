// Runs: how a recorded chunk of codec 2 holds its frames. The writer is
// crates/live/live-proto/src/pack/v8/run.rs. A run is a version 9 key and
// then all its deltas on one range-coded stream; runs follow each other to
// the chunk's end, a new one where a live stream would send a key.
import { FrameDecoder, LIVE_VERSION, PackError } from "./pack";
import { ByteCursor } from "./pack-v8";
import type { Frame } from "./types";

/** The most frames a chunk of runs says it has (the server's `MAX_FRAMES`):
 *  a frame where nothing changes costs almost nothing. */
const MAX_FRAMES = 1 << 16;

function bad(): never { throw new PackError("invalid frame chunk run"); }

/** Every frame of a chunk's runs, which hold `frames` of them. */
export function runFrames(bytes: Uint8Array, frames: number): Frame[] {
  if (frames > MAX_FRAMES) throw new PackError("frame chunk too large");
  const out: Frame[] = [];
  const c = new ByteCursor(bytes);
  const piece = (): [start: number, end: number] => {
    const n = c.uint(), start = c.at;
    if (n > c.end - start) bad();
    return [start, c.at += n];
  };
  while (c.at < c.end) {
    const [key, keyEnd] = piece();
    if (key === keyEnd || bytes[key] !== (LIVE_VERSION | 16)) bad();
    const decoder = new FrameDecoder();
    out.push(decoder.decode(bytes.subarray(key, keyEnd)).frame);
    const deltas = c.uint(), [start, end] = piece();
    if (out.length + deltas > frames) bad();
    if (deltas) decoder.run(bytes, start, end, deltas, f => out.push(f));
    else if (start !== end) bad();
  }
  if (out.length !== frames) bad();
  return out;
}

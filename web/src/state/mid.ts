// Players at 30 Hz: a frame comes every second tick and carries where each
// player on foot was on the tick before it (`FrameMid`,
// docs/live/web/replay-fidelity.md). Between two frames a player is drawn
// between the two samples either side of the moment, which may be that one.
import type { FramePlayer } from "../api/types";
import { cleanAim, cleanVel, TICKS_PER_SECOND, type Aim } from "./frames";

/** A player at one tick. */
export interface Sample { tick: number; pos: readonly number[]; yaw: number; aim: Aim | null; vel: Aim | null }

const finite = (v: unknown): v is number => typeof v === "number" && Number.isFinite(v);

function sampleOf(p: FramePlayer, tick: number): Sample {
  return { tick, pos: p.pos, yaw: p.yaw, aim: cleanAim(p.aim), vel: cleanVel(p.vel) };
}

/** `b`'s in-between sample, when it lies between the two frames and neither
 *  has them in a vehicle. Its velocity is the mean over the two frames when
 *  it is halfway, else what the last tick covered; none when a frame has
 *  none, so an older sender's path stays straight. */
function middle(a: Sample, b: Sample, pa: FramePlayer, pb: FramePlayer): Sample | null {
  const m = pb.mid, tick = b.tick - 1;
  if (!m || tick <= a.tick || pa.vehicle || pb.vehicle) return null;
  if (!Array.isArray(m.pos) || m.pos.length !== 3 || !m.pos.every(finite) || !finite(m.yaw)) return null;
  const from = tick - a.tick === 1 ? a : { tick, pos: m.pos };
  const rate = TICKS_PER_SECOND / (b.tick - from.tick);
  const speed = (k: number) => (b.pos[k]! - from.pos[k]!) * rate;
  return {
    tick, pos: m.pos, yaw: m.yaw, aim: cleanAim(m.aim),
    vel: a.vel && b.vel ? [speed(0), speed(1), speed(2)] : null,
  };
}

/** The samples either side of `tick`, between a player's two frames. */
export function samplesAround(pa: FramePlayer, tickA: number, pb: FramePlayer, tickB: number, tick: number): [Sample, Sample] {
  const a = sampleOf(pa, tickA), b = sampleOf(pb, tickB);
  const m = middle(a, b, pa, pb);
  if (!m) return [a, b];
  return tick < m.tick ? [a, m] : [m, b];
}

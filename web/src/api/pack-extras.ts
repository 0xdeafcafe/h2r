// What packed version 9 adds after a version 8 frame's lists: each player's
// sample from the tick before the frame's, so players move at 30 Hz. The
// writer is crates/live/live-proto/src/pack/v8/extras.rs, whose arithmetic
// this follows step for step.
import { PackError, dir, dyaw, unoct, type Direction, type Entity, type Vec3 } from "./pack";
import { oct } from "./pack-math";
import type { RangeReader } from "./pack-range";
import type { Frame, FrameMid } from "./types";

/** The models this section uses, after the version 8 ones. */
export const EXTRA_CONTEXTS = 256;
const MAX_DIR = 16382;
const MAX_POS = 1e9 * 1024;

function bad(): never { throw new PackError("invalid v9 packed frame"); }

/** Where a player was in a frame, on the wire grids. */
interface Pose { index: number; pos: Vec3; vel: Vec3 | null; yaw: number; aim: [number, number] | null }

/** A key's directions come off its v7 frame, so they are quantised again as
 *  the writer does; a delta's are the wire's own. */
function poseOf(e: Entity, key: boolean): Pose {
  const p = e[2] as Vec3, v = e[13] as Vec3 | null, a = e[6] as Direction | null;
  return {
    index: e[0] as number,
    pos: [p[0] * 1024, p[1] * 1024, p[2] * 1024],
    vel: v && [v[0] * 128, v[1] * 128, v[2] * 128],
    yaw: e[3] as number,
    aim: a && (key ? oct(...dir(a)) : [a.x, a.y]),
  };
}

/** `n / 30`, rounded with ties away from zero. */
const thirtieth = (n: number) => Math.trunc((n + 15 * Math.sign(n)) / 30);
const wrap = (n: number) => ((n % 16384) + 16384) % 16384;
/** A 14-bit turn, the short way round. */
const turn = (d: number) => wrap(d + 8192) - 8192;

/** The version 9 section of one stream. */
export class ExtraStream {
  private poses: Pose[] = [];
  private had: boolean[] = [];

  constructor(private readonly base: number) {}

  /** Reads the section after `players`, `dt` ticks after the last frame,
   *  and gives `frame` with it. `frame` stays as it is: its players are
   *  shared between frames. */
  read(r: RangeReader, frame: Frame, players: Entity[], dt: number, key: boolean): Frame {
    const poses = players.map(e => poseOf(e, key));
    const mids: (FrameMid | undefined)[] = [];
    let any = false;
    for (let i = 0; i < poses.length; i++) {
      const has = this.had[i] = r.bit(this.base + 1 + Number(this.had[i] ?? false));
      any ||= has;
      mids.push(has ? this.mid(r, poses[i]!, dt === 2 ? this.poses[i] : undefined) : undefined);
    }
    this.had.length = poses.length;
    this.poses = poses;
    if (!any) return frame;
    return { ...frame, players: frame.players.map((p, i) => mids[i] ? { ...p, mid: mids[i] } : p) };
  }

  /** One sample: its error from the middle of the Hermite curve between the
   *  two frames, or from straight back along the velocity without one. */
  private mid(r: RangeReader, now: Pose, last: Pose | undefined): FrameMid {
    const a = last?.index === now.index ? last : undefined, axes = this.base + 64;
    const pos: Vec3 = [0, 0, 0];
    for (let k = 0; k < 3; k++) {
      const guess = a
        ? thirtieth(15 * (a.pos[k]! + now.pos[k]!) + (a.vel && now.vel ? 2 * (a.vel[k]! - now.vel[k]!) : 0))
        : now.pos[k]! - thirtieth(8 * (now.vel?.[k] ?? 0));
      const q = guess + r.signed(axes + 32 * k);
      if (!(Math.abs(q) <= MAX_POS)) bad();
      pos[k] = q / 1024;
    }
    const heading = a ? a.yaw + (turn(now.yaw - a.yaw) >> 1) : now.yaw;
    const mid: FrameMid = { pos, yaw: dyaw(wrap(heading + r.signed(axes + 96))) };
    if (r.bit(this.base + 3)) {
      const from = a?.aim && now.aim
        ? [(a.aim[0] + now.aim[0]) >> 1, (a.aim[1] + now.aim[1]) >> 1]
        : now.aim ?? [MAX_DIR / 2, MAX_DIR / 2];
      const x = from[0]! + r.signed(axes + 128), y = from[1]! + r.signed(axes + 160);
      if (!(x >= 0 && x <= MAX_DIR && y >= 0 && y <= MAX_DIR)) bad();
      mid.aim = unoct(x, y, MAX_DIR);
    }
    return mid;
  }
}

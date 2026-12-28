// Which of the browser's encoders makes a film's video. The worker
// (filmWorker.ts) asks for them; here is what it asks, so a test has it.

import type { Colour } from "./mp4";

/** How a film's video is made (crates/apps/studio/src/app/film/pages.rs). */
export interface FilmAsk { name: string; width: number; height: number; fps: number; bitrate: number; frames: number; sound: boolean }

/** The sound's own samples a second. */
export const RATE = 48_000;

/** H.264's levels: the number its name has, and the most of the picture's
 * blocks of 16 by 16 it takes in one frame and in one second. */
const LEVELS: [number, number, number][] = [
  [0x1f, 3_600, 108_000],
  [0x20, 5_120, 216_000],
  [0x28, 8_192, 245_760],
  [0x2a, 8_704, 522_240],
  [0x32, 22_080, 589_824],
  [0x33, 36_864, 983_040],
  [0x34, 36_864, 2_073_600],
];

/** The kinds of H.264 to ask for, the one that looks best first. */
export function kinds({ width, height, fps }: Pick<FilmAsk, "width" | "height" | "fps">): string[] {
  const blocks = Math.ceil(width / 16) * Math.ceil(height / 16);
  const level = LEVELS.find(([, frame, second]) => blocks <= frame && blocks * fps <= second);
  if (!level) return [];
  const end = level[0].toString(16);
  return ["6400", "4d00", "42e0"].map((profile) => `avc1.${profile}${end}`);
}

const PRIMARIES: Record<string, number> = { bt709: 1, bt470bg: 5, smpte170m: 6, bt2020: 9 };
const TRANSFER: Record<string, number> = { bt709: 1, smpte170m: 6, linear: 8, "iec61966-2-1": 13 };
const MATRICES: Record<string, number> = { rgb: 0, bt709: 1, bt470bg: 5, smpte170m: 6, "bt2020-ncl": 9 };

/** The encoder's own word for its colours, as the file has it. None when it
 * does not say: a player then goes by the size. */
export function colour(of: VideoColorSpaceInit | undefined): Colour | undefined {
  const primaries = PRIMARIES[of?.primaries ?? ""];
  const transfer = TRANSFER[of?.transfer ?? ""];
  const matrix = MATRICES[of?.matrix ?? ""];
  if (primaries === undefined || transfer === undefined || matrix === undefined) return undefined;
  return { primaries, transfer, matrix, full: of?.fullRange ?? false };
}

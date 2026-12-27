// A level that a package is built on (crates/apps/h2-web/src/package_build.rs,
// `Part`): most of its bytes are the disc's own, and stay in the disc's file.

/** A run of a built level: of the disc's file from `at` on, or, with none, of
 * the build's own bytes, which follow one another. */
export interface Run { at?: number; len: number }

/** The built level that `runs` lists, for a Blob. */
export function pieces(runs: readonly Run[], disc: Blob, own: Uint8Array<ArrayBuffer>): BlobPart[] {
  let used = 0;
  return runs.map(({ at, len }) => (at === undefined ? own.subarray(used, (used += len)) : disc.slice(at, at + len)));
}

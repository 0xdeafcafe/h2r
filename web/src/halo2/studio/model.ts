// What Studio's host (host.ts) hands Studio, worked out without a browser
// so test/studio.test.ts covers it: the events Studio's page.rs reads,
// and which dropped files are opened.

import { pick } from "../files";
import type { DiscReport } from "../report";

/** One event for Studio (crates/apps/studio/src/web/page.rs, `incoming`). */
export type HostEvent =
  | { kind: "reading"; name: string }
  | { kind: "disc"; name: string; maps: { path: string; name: string; kind: string; scenario: string; bytes: number }[] }
  | { kind: "opened"; file: string; ranges: Uint8Array }
  | { kind: "saved"; name: string; bytes: number }
  | { kind: "remembered"; name: string | null }
  | { kind: "failed"; why: string };

/** The events an opened disc gives Studio: its maps, then a line for what
 * could not be read. */
export function hostEvents(name: string, report: DiscReport): HostEvent[] {
  const out: HostEvent[] = [
    {
      kind: "disc",
      name,
      maps: report.maps.map(({ path, name, kind, scenario, bytes }) => ({ path, name, kind, scenario, bytes })),
    },
  ];
  if (report.maps.length === 0) out.push({ kind: "failed", why: `${name} has no maps Studio can open.` });
  const [first, ...more] = report.problems;
  if (first) {
    const rest = more.length ? ` (and ${more.length} more)` : "";
    out.push({ kind: "failed", why: `${first.path}: ${first.error}${rest}` });
  }
  return out;
}

/** Which dropped files to open: a disc image, or .map files. A folder is
 * not readable from a drop in every browser, so it goes through the
 * folder picker. */
export function routeDrop<F extends { name: string; webkitRelativePath?: string }>(files: F[]): { files: F[] } | { why: string } {
  const p = pick(files);
  if (p.kind === "none") return { why: `${p.why} Drop a disc image or .map files, or use File > Open game folder.` };
  if (p.kind === "iso") return { files: [p.image] };
  if (p.maps.length === 0) return { why: "Drop a disc image or .map files; open a game folder with File > Open game folder." };
  return { files: p.maps };
}

// The reports crates/apps/h2-web/src/report.rs sends back, as the page
// reads them. Field names match the Rust structs' serde names.

export interface Section { name: string; flags: string; va: number; vsize: number }
export interface Library { name: string; version: string }

export interface XbeReport {
  path: string;
  title_id: string;
  title_name: string;
  version: number;
  kind: string;
  base: number;
  entry: number;
  size_of_image: number;
  sections: Section[];
  libraries: Library[];
}

export interface MapReport {
  path: string;
  bytes: number;
  name: string;
  kind: string;
  scenario: string;
  tags: number;
  groups: [string, number][];
}

export interface Problem { path: string; error: string }

/** A font file from a game folder's `maps/fonts/`. Set by the page, not the module. */
export interface FontFile { path: string; bytes: number }

export interface DiscReport {
  source: "iso" | "folder";
  partition_offset: number;
  files: number;
  xbe: XbeReport | null;
  maps: MapReport[];
  /** A folder's font files; a disc image's are not listed. */
  fonts?: FontFile[];
  problems: Problem[];
}

export interface TagRow { group: string; name: string }

/** Halo 2's retail title ID. Any other disc still reads; the page says so. */
export const HALO2_TITLE_ID = "4D530064";

export const hex = (n: number) => `0x${n.toString(16).padStart(8, "0")}`;

/** The files a disc needs before h2r can boot it, by name. */
export const NEEDED_MAPS = ["mainmenu.map", "shared.map", "single_player_shared.map"];

export interface Check { ok: boolean; text: string }

/** What the summary says about a disc: is it Halo 2, is anything missing or unreadable. */
export function check(r: DiscReport): Check[] {
  const out: Check[] = [];
  const x = r.xbe;
  if (!x) out.push({ ok: false, text: "No default.xbe: nothing to boot" });
  else if (x.title_id !== HALO2_TITLE_ID) out.push({ ok: false, text: `Title ${x.title_id} isn't Halo 2` });
  else out.push({ ok: true, text: `Halo 2, ${x.kind} build, version ${x.version}` });
  const names = new Set(r.maps.map((m) => m.path.split("/").pop()!.toLowerCase()));
  const missing = NEEDED_MAPS.filter((n) => !names.has(n));
  if (missing.length) out.push({ ok: false, text: `Missing ${missing.join(", ")}` });
  const levels = r.maps.filter((m) => m.kind === "campaign" || m.kind === "multiplayer").length;
  out.push({ ok: r.maps.length > 0, text: `${r.maps.length} maps read, ${levels} of them levels` });
  if (r.fonts?.length) out.push({ ok: true, text: `${r.fonts.length} font file${r.fonts.length === 1 ? "" : "s"}` });
  if (r.problems.length) out.push({ ok: false, text: `${r.problems.length} file${r.problems.length === 1 ? "" : "s"} couldn't be read` });
  return out;
}

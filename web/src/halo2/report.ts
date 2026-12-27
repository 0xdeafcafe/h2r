// The reports crates/apps/h2-web/src/report.rs sends back, as the page
// reads them. Field names match the Rust structs' serde names.

export interface Section { name: string; flags: string; va: number; vsize: number }
export interface Library { name: string; version: string }

export interface XbeReport {
  path: string;
  bytes: number;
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

/** A font file of `maps/fonts/`. The module lists a disc image's, the page a game folder's. */
export interface FontFile { path: string; bytes: number }

export interface DiscReport {
  source: "iso" | "folder";
  partition_offset: number;
  files: number;
  xbe: XbeReport | null;
  maps: MapReport[];
  /** The font files. A disc image's are missing when the module is an older one. */
  fonts?: FontFile[];
  problems: Problem[];
}

export interface TagRow { group: string; name: string }

/** Halo 2's retail title ID. Any other disc still reads; the page says so. */
export const HALO2_TITLE_ID = "4D530064";

export const hex = (n: number) => `0x${n.toString(16).padStart(8, "0")}`;

/** The one map h2r boots with: the main menu. With the executable and
 * the fonts it is enough to boot; the levels need the shared maps too. */
export const BOOT_MAP = "mainmenu.map";

/** The maps the levels load with them; not needed to boot to the menu. */
export const LEVEL_MAPS = ["shared.map", "single_player_shared.map"];

export interface Check { ok: boolean; text: string }

const fileName = (path: string) => path.split("/").pop()!.toLowerCase();

/** Whether h2r can boot this disc to the main menu: a Halo 2 executable,
 * mainmenu.map and, for a folder, its fonts. A disc image's fonts count as
 * there. */
export function canBoot(r: DiscReport): boolean {
  const fonts = r.source === "iso" || (r.fonts?.length ?? 0) > 0;
  return r.xbe?.title_id === HALO2_TITLE_ID && r.maps.some((m) => fileName(m.path) === BOOT_MAP) && fonts;
}

/** What the summary says about a disc: is it Halo 2, can it boot, is anything unreadable. */
export function check(r: DiscReport): Check[] {
  const out: Check[] = [];
  const x = r.xbe;
  if (!x) out.push({ ok: false, text: "No .xbe: nothing to boot" });
  else if (x.title_id !== HALO2_TITLE_ID) out.push({ ok: false, text: `Title ${x.title_id} isn't Halo 2` });
  else out.push({ ok: true, text: `Halo 2, ${x.kind} build, version ${x.version}` });
  const names = new Set(r.maps.map((m) => fileName(m.path)));
  if (!names.has(BOOT_MAP)) out.push({ ok: false, text: `Missing ${BOOT_MAP}: nothing to boot to` });
  if (r.source === "folder") {
    const n = r.fonts?.length ?? 0;
    out.push(n ? { ok: true, text: `${n} font file${n === 1 ? "" : "s"}` } : { ok: false, text: "No fonts folder (maps/fonts): the menus have no text" });
  }
  const levels = r.maps.filter((m) => m.kind === "campaign" || m.kind === "multiplayer").length;
  out.push({ ok: r.maps.length > 0, text: `${r.maps.length} maps read, ${levels} of them levels` });
  const absent = LEVEL_MAPS.filter((n) => !names.has(n));
  if (absent.length && names.has(BOOT_MAP)) out.push({ ok: true, text: `Boots to the menu; levels also need ${absent.join(", ")}` });
  if (r.problems.length) out.push({ ok: false, text: `${r.problems.length} file${r.problems.length === 1 ? "" : "s"} couldn't be read` });
  return out;
}

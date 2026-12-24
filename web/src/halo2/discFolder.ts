// A picked folder sorted by what it holds, as the native installer sorts
// `disc/` (crates/apps/ark-install/src/discovery.rs over level_sources'
// finders): each disc image by its directory (the worker's `isoIdentify`),
// each folder of loose maps by its maps' headers, never by a name. Halo 2
// is what boots; the rest is offered as extra imports (Home.tsx, "Also in
// this folder"). Pure, with the reads handed in, so
// test/halo2/discFolder.test.ts covers it without a browser.

import { pick, pathOf, type Named, type Picked } from "./files";
import type { ExtraKind } from "./extraDiscs";
import { HALO2_TITLE_ID } from "./report";

/** What the worker says a disc image is (crates/apps/h2-web/src/report.rs, `IsoLayout`). */
export type IsoLayout =
  | { layout: "mappack" }
  | { layout: "xbox"; title_id: string; title_name: string }
  | { layout: "xbox360" }
  | { layout: "unknown"; why: string };

/** Halo 1's title ID (crates/games/h1-map/src/disc.rs, `HALO1_TITLE_ID`). */
export const HALO1_TITLE_ID = "4D530004";

/** Bytes of each loose map read to tell it (level_sources' `HEAD_LEN`). */
export const HEAD_LEN = 0x800;

/** What a loose map is, by its header: level_sources::host (Halo 2),
 * h1_store::finder (Halo 1) and h3_map::finder (Halo 3). */
export type MapClaim = "halo1" | "resource" | "halo1-xbox" | "h2x" | "h2pc" | "halo3" | "unknown";

/** The Halo 2 retail build string (crates/formats/map/src/build.rs, `BUILD_STRING`). */
const H2_RETAIL_BUILD = "02.09.27.09809";

const le32 = (b: Uint8Array, at: number) => (at + 4 <= b.length ? new DataView(b.buffer, b.byteOffset).getUint32(at, true) : -1);
const be32 = (b: Uint8Array, at: number) => (at + 4 <= b.length ? new DataView(b.buffer, b.byteOffset).getUint32(at, false) : -1);
const tag = (b: Uint8Array) => String.fromCharCode(...b.subarray(0, 4));
const cstr = (b: Uint8Array, at: number, len: number) => {
  const s = b.subarray(at, at + len);
  const end = s.indexOf(0);
  return String.fromCharCode(...(end < 0 ? s : s.subarray(0, end)));
};
const stemOf = (f: Named) => f.name.replace(/\.map$/i, "").toLowerCase();

export function claimMap(stem: string, head: Uint8Array): MapClaim {
  if (tag(head) === "daeh") {
    const v = le32(head, 4);
    // Halo PC retail (7) and Custom Edition (0x261) levels.
    if (v === 7 || v === 0x261) return "halo1";
    if (v === 8) return cstr(head, 0x120, 32) === H2_RETAIL_BUILD ? "h2x" : "h2pc";
    if (v === 5) return "halo1-xbox";
  }
  if (tag(head) === "head" && be32(head, 4) === 11) return "halo3";
  // Halo PC's resource maps carry no header.
  if (["bitmaps", "sounds", "loc"].includes(stem)) return "resource";
  return "unknown";
}

/** One thing found beside Halo 2. */
export interface Found<F extends Named = Named> {
  /** The disc slot it fills, or the loose maps' kind. */
  kind: ExtraKind | "h1maps" | "h2x" | "h2pc" | "h3maps" | "halo1-xbox-maps" | "unknown";
  /** The image, or the folder, from the picked folder. */
  path: string;
  label: string;
  /** The image, or the folder's maps (and its resource maps). */
  files: F[];
  /** Levels it holds (loose maps); 0 for an image. */
  levels: number;
  /** Whether the browser imports it; else why not. */
  why: string | null;
}

export interface Sorted<F extends Named> {
  /** What boots: the Halo 2 image, or a Halo 2 game folder; null for neither. */
  halo2: Picked<F> | null;
  found: Found<F>[];
}

const dirOf = (f: Named) => pathOf(f).split("/").slice(0, -1).join("/");
const isIso = (f: Named) => /\.(iso|xiso)$/i.test(f.name);
const isMap = (f: Named) => /\.map$/i.test(f.name);

/** Where a Halo 2 game folder keeps its maps: a folder holding its shared caches. */
const isGameMaps = (stems: string[]) => stems.includes("mainmenu") || stems.includes("shared");

const LOOSE: Record<string, { kind: Found["kind"]; label: string; why: string | null }> = {
  halo1: { kind: "h1maps", label: "Halo PC / Custom Edition levels", why: null },
  h2x: { kind: "h2x", label: "Halo 2 Xbox maps", why: "Studio extracts their tags natively; the browser game has nothing to play from them" },
  h2pc: { kind: "h2pc", label: "Halo 2 Vista maps", why: "Halo 2 Vista maps have no importer yet" },
  halo3: { kind: "h3maps", label: "Halo 3 maps", why: "loose Halo 3 maps have no importer; Halo 3 imports from its disc" },
  "halo1-xbox": { kind: "halo1-xbox-maps", label: "Halo 1 Xbox maps", why: "Halo 1 Xbox maps import from the Halo 1 disc" },
};

/** Sort `files` (a folder pick: paths in `webkitRelativePath`). */
export async function sortFolder<F extends Named>(
  files: readonly F[],
  identify: (f: F) => Promise<IsoLayout>,
  head: (f: F) => Promise<Uint8Array>,
): Promise<Sorted<F>> {
  const found: Found<F>[] = [];
  let halo2: Picked<F> | null = null;
  const taken = new Set<ExtraKind | "halo2">();
  for (const f of files.filter(isIso).sort((a, b) => pathOf(a).localeCompare(pathOf(b)))) {
    const l = await identify(f);
    const kind: ExtraKind | "halo2" | null =
      l.layout === "mappack" ? "mappack"
      : l.layout === "xbox360" ? "halo3"
      : l.layout === "xbox" && l.title_id.toUpperCase() === HALO2_TITLE_ID ? "halo2"
      : l.layout === "xbox" && l.title_id.toUpperCase() === HALO1_TITLE_ID ? "halo1"
      : null;
    const base = { path: pathOf(f), files: [f], levels: 0 };
    if (kind === null) {
      const why = l.layout === "unknown" ? l.why : l.layout === "xbox" ? `an Xbox disc of another game (${l.title_name || l.title_id})` : "not a disc this page reads";
      found.push({ ...base, kind: "unknown", label: f.name, why });
    } else if (taken.has(kind)) {
      found.push({ ...base, kind: "unknown", label: f.name, why: `a second ${kind === "halo2" ? "Halo 2" : kind} disc; the first in the folder is used` });
    } else if (kind === "halo2") {
      taken.add(kind);
      halo2 = { kind: "iso", image: f };
    } else {
      taken.add(kind);
      found.push({ ...base, kind, label: f.name, why: null });
    }
  }
  // Loose maps, a folder at a time.
  const dirs = new Map<string, F[]>();
  for (const f of files.filter(isMap)) dirs.set(dirOf(f), [...(dirs.get(dirOf(f)) ?? []), f]);
  const gameDirs = new Set<string>();
  for (const [dir, maps] of [...dirs].sort(([a], [b]) => a.localeCompare(b))) {
    if (isGameMaps(maps.map(stemOf))) { gameDirs.add(dir); continue; }
    const claims = await Promise.all(maps.map(async (m) => [m, claimMap(stemOf(m), await head(m))] as const));
    const levels = claims.filter(([, c]) => c !== "resource" && c !== "unknown");
    const kinds = [...new Set(levels.map(([, c]) => c))];
    if (kinds.length === 0) continue;
    for (const k of kinds) {
      const own = levels.filter(([, c]) => c === k).map(([m]) => m);
      // A Halo 1 folder's resource maps go with its levels: the import reads them beside them.
      const res = k === "halo1" ? claims.filter(([, c]) => c === "resource").map(([m]) => m) : [];
      const l = LOOSE[k]!;
      found.push({ kind: l.kind, path: dir, label: `${l.label} (${dir.split("/").pop() || dir})`, files: [...own, ...res], levels: own.length, why: l.why });
    }
  }
  // No Halo 2 image: a Halo 2 game folder boots, from its own files.
  if (!halo2 && (gameDirs.size || files.some((f) => /\.xbe$/i.test(f.name)))) {
    const loose = new Set(found.flatMap((x) => x.files));
    const p = pick(files.filter((f) => !isIso(f) && !loose.has(f)));
    if (p.kind !== "none") halo2 = p;
  }
  return { halo2, found };
}

/** Whether a pick is a folder to sort: images or loose map folders beside each other. */
export const isDiscFolder = (files: readonly Named[]) =>
  files.filter(isIso).length > 0 && files.some((f) => pathOf(f).includes("/"));

/** The offer's words: what imports, then what doesn't and why. */
export function offerText(found: readonly Found[]): string {
  const yes = found.filter((f) => !f.why);
  const no = found.filter((f) => f.why);
  const line = (f: Found) => `${f.label}${f.levels ? `, ${f.levels} level${f.levels === 1 ? "" : "s"}` : ""}`;
  return [
    yes.length ? `Also in this folder:\n${yes.map((f) => `• ${line(f)}`).join("\n")}` : "",
    no.length ? `Not imported here:\n${no.map((f) => `• ${line(f)}: ${f.why}`).join("\n")}` : "",
  ].filter(Boolean).join("\n\n");
}

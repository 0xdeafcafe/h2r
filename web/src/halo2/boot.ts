// The boot load from the page's side (docs/apps/h2-web/web-play.md, "The boot
// load"): hand the worker the main menu map, the shared maps when the disc
// has them and the fonts, then step the module's load
// (crates/apps/h2-web/src/boot.rs) one unit at a time, reporting each.
// Everything above `boot` is pure, so test/boot.test.ts covers it without
// a browser; the worker is imported only when a load runs.

import type { Opened } from "./disc";
import type { Held } from "./protocol";
import { BOOT_MAP, type MapReport } from "./report";
import { size } from "./files";

export type Stage = "fonts" | "maps" | "scenario" | "structure" | "lightmaps" | "shaders" | "bitmaps" | "done";

/** The stages in the order the module runs them (boot.rs `STAGES`), as the page names them. */
export const STAGES: readonly { id: Exclude<Stage, "done">; label: string }[] = [
  { id: "fonts", label: "Fonts" },
  { id: "maps", label: "Maps" },
  { id: "scenario", label: "Scenario" },
  { id: "structure", label: "Level geometry" },
  { id: "lightmaps", label: "Lightmaps" },
  { id: "shaders", label: "Shaders" },
  { id: "bitmaps", label: "Bitmaps" },
];

/** What one step did (boot.rs `Progress`). `index` is the stage's place in STAGES, its length once finished. */
export interface BootProgress {
  stage: Stage;
  index: number;
  done: number;
  total: number;
  detail: string;
  finished: boolean;
}

/** What the load was given (`h2w_boot_begin`'s answer). */
export interface BootPlan {
  stages: Stage[];
  shared: boolean;
  single_player_shared: boolean;
  fonts: string[];
}

export interface MapLoaded { name: string; present: boolean; tags: number; bytes: number }

/** What the load read (boot.rs `Summary`). */
export interface BootSummary {
  maps: MapLoaded[];
  fonts: number;
  glyphs: number;
  font_tables: number;
  tags_indexed: number;
  tags_resolved: number;
  scenario: string;
  bsps: number;
  sections: number;
  failed_sections: number;
  vertices: number;
  triangles: number;
  instances: number;
  lightmaps: number;
  lightmap_buckets: number;
  shaders: number;
  bitmaps: number;
  bitmaps_decoded: number;
  bitmaps_failed: number;
  images: number;
  texel_bytes: number;
  bytes_read: number;
  problems: string[];
  more_problems: number;
}

/** The `boot.begin` request's files. */
export interface BootSources {
  mainmenu: Held;
  shared?: Held;
  single_player_shared?: Held;
  fonts: File[];
  /** A disc image's handle: its maps/fonts folder is read inside it. */
  fontsIn?: number;
}

const fileName = (path: string) => path.split("/").pop()!.toLowerCase();

/** Where the boot load's files are on an opened disc. Only mainmenu.map is needed. */
export function bootSources(o: Pick<Opened, "report" | "where" | "fontFiles">): BootSources {
  const find = (name: string) => o.report.maps.find((m) => fileName(m.path) === name);
  const at = (m: MapReport | undefined) => (m ? o.where(m) : undefined);
  const menu = find(BOOT_MAP);
  if (!menu) throw new Error(`No ${BOOT_MAP}: nothing to boot to`);
  const mainmenu = o.where(menu);
  return {
    mainmenu,
    shared: at(find("shared.map")),
    single_player_shared: at(find("single_player_shared.map")),
    fonts: [...o.fontFiles],
    fontsIn: o.report.source === "iso" ? mainmenu.handle : undefined,
  };
}

export type StageState = "waiting" | "running" | "done";

/** Stage `i` of STAGES after progress `p`. */
export function stageState(p: BootProgress | null, i: number): StageState {
  if (!p) return "waiting";
  if (p.finished || i < p.index) return "done";
  if (i === p.index) return p.done >= p.total ? "done" : "running";
  return "waiting";
}

/** The whole load's progress, 0 to 100: each stage an equal share. */
export function percent(p: BootProgress | null): number {
  if (!p) return 0;
  if (p.finished) return 100;
  const within = p.total > 0 ? Math.min(p.done / p.total, 1) : 1;
  return Math.round(((p.index + within) / STAGES.length) * 100);
}

const n = (v: number) => v.toLocaleString("en-GB");

/** The summary as label and value rows, in load order. */
export function summaryRows(s: BootSummary): [string, string][] {
  const maps = s.maps.filter((m) => m.present);
  return [
    ["Maps", `${maps.map((m) => m.name).join(", ") || "none"} · ${n(s.tags_indexed)} tags`],
    ["Fonts", `${n(s.fonts)} · ${n(s.glyphs)} glyphs`],
    ["Scenario", s.scenario || "none"],
    ["Tags resolved", n(s.tags_resolved)],
    ["Level geometry", `${n(s.bsps)} BSP${s.bsps === 1 ? "" : "s"} · ${n(s.sections)} sections · ${n(s.vertices)} vertices · ${n(s.triangles)} triangles`],
    ["Lightmaps", `${n(s.lightmaps)} · ${n(s.lightmap_buckets)} buckets`],
    ["Shaders", n(s.shaders)],
    ["Bitmaps", `${n(s.bitmaps_decoded)} of ${n(s.bitmaps)} · ${n(s.images)} images · ${size(s.texel_bytes)} decoded`],
    ["Read from the disc", size(s.bytes_read)],
  ];
}

/** Every problem the load counted, as lines. */
export function problemLines(s: BootSummary): string[] {
  return s.more_problems > 0 ? [...s.problems, `and ${n(s.more_problems)} more`] : s.problems;
}

/**
 * Run the boot load over an opened disc, calling `progress` after every
 * step. Resolves with the summary; rejects with the module's error (the main
 * menu map did not open, or this build has no boot load), or an AbortError
 * when `signal` stops it between steps.
 */
export async function boot(o: Opened, progress: (p: BootProgress) => void = () => {}, signal?: AbortSignal): Promise<BootSummary> {
  const { ask } = await import("./disc");
  await ask<BootPlan>({ op: "boot.begin", ...bootSources(o) });
  try {
    for (;;) {
      if (signal?.aborted) throw new DOMException("The boot load was stopped", "AbortError");
      const p = await ask<BootProgress>({ op: "boot.step" });
      progress(p);
      if (p.finished) break;
    }
    return await ask<BootSummary>({ op: "boot.summary" });
  } finally {
    ask({ op: "boot.end" }).catch(() => {});
  }
}

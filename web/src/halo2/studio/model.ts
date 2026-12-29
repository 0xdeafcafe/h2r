// What Studio's host (host.ts) hands Studio, worked out without a browser
// so test/studio.test.ts covers it: the events Studio's page.rs reads,
// and which dropped files are opened.

import { pick } from "../files";
import type { DiscReport } from "../report";
import type { PlaySetup } from "../studioPlay";
import type { PackageAsk } from "./packageLevels";
import type { BodyHeard } from "./bodyCamera";
import type { LiveHeard } from "./liveDesk";

/** What the grid room is made for (crates/apps/h2-web/src/map_exports.rs, `TryAsk`). */
export interface RangeAsk {
  group: string;
  name: string;
  /** Room is left for a vehicle between the targets. */
  driven: boolean;
  /** The theme's own, each colour 0 to 1. */
  colours: { floor: number[]; wall: number[] };
}

/** Studio's Play (crates/apps/studio/src/play/browser_game.rs): how the open
 * level starts, whether it has changes no disc has, and the World view's size
 * in pixels. */
export interface PlayAsk {
  setup: PlaySetup;
  changed: boolean;
  /** A Forge variant of the level, as its file holds it: the game's Forge opens it (`setup.forge`), or it plays in place of the level. */
  variant?: string;
  size: [number, number];
  /** The grid room is played in place of the level, for this tag to be tried in. */
  range?: RangeAsk;
}

/** One event for Studio (crates/apps/studio/src/web/page.rs, `incoming`). */
export type HostEvent =
  /** Halo and Halo 3 (otherGames.ts, `OthersState`), as JSON. */
  | { kind: "others"; data: string }
  | { kind: "reading"; name: string }
  | { kind: "readCancelled" }
  | { kind: "disc"; name: string; maps: { path: string; name: string; kind: string; scenario: string; bytes: number }[]; executable: number; fonts: { name: string; bytes: number }[] }
  | { kind: "opened"; file: string; ranges: Uint8Array; laid: boolean }
  | { kind: "unlaid"; file: string; why: string }
  | { kind: "scenario"; file: string; files: Uint8Array }
  | { kind: "bytes"; id: number; files: Uint8Array }
  | { kind: "bytes"; id: number; why: string }
  | { kind: "saved"; name: string; bytes: number }
  /** How the game made ready ahead of the first Play stands (play.ts, `Ready`). */
  | { kind: "playReady"; state: "making" | "ready" | "failed" | "off"; words: string; share?: number }
  /** A step on the way from Play to the game's first picture. */
  | { kind: "playStep"; words: string; share?: number }
  | { kind: "playNote"; text: string }
  /** The game's first picture is there. */
  | { kind: "playStarted" }
  /** It is over: by itself, or `why`. */
  | { kind: "playEnded"; why?: string }
  /** Whether the keys and the mouse are the game's. */
  | { kind: "playFocus"; on: boolean }
  /** A play key pressed while they are. */
  | { kind: "playKey"; key: string; shift: boolean }
  /** The answer to a `playCall`: its result as JSON, or why there is none. */
  | { kind: "playAnswer"; id: number; method: string; result?: string; why?: string }
  | { kind: "patched"; file: string; sha256: string; patch: Uint8Array }
  | { kind: "patched"; file: string; why: string }
  | { kind: "summed"; file: string; sha256: string }
  | { kind: "summed"; file: string; why: string }
  | { kind: "cutting"; level: string; doing: string; done: number; of: number }
  | { kind: "cut"; level: string; bytes: Uint8Array; kept: boolean; unkept?: string }
  | { kind: "cut"; level: string; why: string }
  | { kind: "structuresCutting"; level: string; doing: string; done: number; of: number }
  | { kind: "structuresCut"; level: string; files: OwnFile[]; bytes: Uint8Array; kept: boolean; unkept?: string }
  | { kind: "structuresCut"; level: string; why: string }
  | { kind: "listing"; map: string; done: number; of: number }
  | { kind: "listed"; map: string; bytes: Uint8Array }
  | { kind: "lists"; missing: number; of: number; failed: string[]; unkept?: string }
  | { kind: "valuesReading"; map: string; done: number; of: number }
  | { kind: "valuesFound"; map: string; found: string }
  | { kind: "valuesDone"; why?: string }
  | { kind: "palettesReading"; map: string; done: number; of: number }
  | { kind: "palettes"; catalogue: Uint8Array; problems: string[]; unkept?: string }
  | { kind: "palettes"; why: string }
  | { kind: "picture"; id: string; width: number; height: number; pixels: Uint8Array }
  | { kind: "picture"; id: string; why: string }
  | { kind: "building"; doing: string; done: number; of: number }
  | { kind: "built"; name: string; notes: string[]; files: OwnFile[]; bytes: Uint8Array; gone: string[]; unkept?: string }
  | { kind: "built"; why: string }
  | { kind: "packing"; doing: string; done: number; of: number }
  | { kind: "packed"; rows: string }
  | { kind: "packed"; why: string }
  | { kind: "makingXbox"; doing: string; done: number; of: number }
  | { kind: "madeXbox"; check: string; ofDisc: boolean }
  | { kind: "madeXbox"; why: string }
  | { kind: "film"; state: "ready" }
  | { kind: "film"; state: "took"; n: number }
  | { kind: "film"; state: "done"; name: string; bytes: number }
  | { kind: "film"; state: "failed"; why: string }
  | ({ kind: "body" } & BodyHeard)
  | ({ kind: "live" } & LiveHeard)
  | { kind: "file"; name: string; bytes: Uint8Array }
  | { kind: "levelMesh"; name: string; bytes: Uint8Array }
  | { kind: "structureExported"; name: string; notes: string[] }
  | { kind: "dropped"; name: string; bytes: Uint8Array }
  | { kind: "remembered"; name: string | null }
  | { kind: "discStorage"; data: string }
  | { kind: "discNote"; text: string }
  | { kind: "kept"; path: string; bytes: Uint8Array }
  /** A Forge map or a prefab as a game or another tab saved it, or with no bytes when it is gone (./forgeFiles.ts). */
  | { kind: "forgeFile"; path: string; bytes?: Uint8Array }
  | { kind: "startupFinished" }
  | { kind: "openFailed"; why: string }
  | { kind: "failed"; why: string };

/** The events an opened disc gives Studio: its maps, then a line for what
 * could not be read. */
export function hostEvents(name: string, report: DiscReport): HostEvent[] {
  const out: HostEvent[] = [
    {
      kind: "disc",
      name,
      maps: report.maps.map(({ path, name, kind, scenario, bytes }) => ({ path, name, kind, scenario, bytes })),
      // Its size: the tables materials are drawn with are in it.
      executable: report.xbe?.bytes ?? 0,
      // The text of the game's screens is drawn with them.
      fonts: (report.fonts ?? []).map(({ path, bytes }) => ({ name: fontName(path), bytes })),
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

/** One of Studio's own files, in a buffer that has several one after another. */
export interface OwnFile { path: string; len: number }

/** The package of a map built here (madeMaps.ts): `files` are in the buffer
 * beside it. `layer` is the SHA-256 of its map, which this browser keeps, as
 * it does those of the maps it took the place of (`kept`). */
export interface MadeAsk { name: string; layer: string; kept: string[]; files: OwnFile[] }

/** What Studio asks to open: a map's path, and the SHA-256 of the map that
 * the patch beside it was made for. A map built here comes with its package,
 * whose files are in the buffer after the `patch` bytes of the patch. */
export interface MapAsk { path: string; sha256?: string; patch: number; made?: MadeAsk }

/** What Studio asks to build: `ask` for the worker
 * (crates/apps/h2-web/src/made_maps.rs), the package it changes, and the levels
 * whose ready-made structures stand in it (structures.ts). */
export interface BuildAsk { ask: unknown; own?: MadeAsk | null; mesh?: string | null; structures?: string[] }

/** What Studio asks to build of a package: `ask` for packageLevels.ts, and the
 * packages' files, in the buffer beside it. */
export interface PackAsk { ask: PackageAsk; files: OwnFile[] }

/** What Studio asks to make for the original Xbox: `ask` for the worker
 * (crates/apps/h2-web/src/xbox.rs), the package of a level that was built here,
 * and the files of what goes in. The buffer has the package's files first. */
export interface XboxAsk { ask: unknown; own?: MadeAsk | null; files: OwnFile[] }

/** The saved source of the open level's structure, with its patch alongside the request. */
export interface StructureAsk { file: string; sha256?: string | null; fromDisc: boolean }

/** The last part of a map's path: a disc lists `/maps/zanzibar.map`. */
export const fileName = (path: string) => path.split(/[\\/]/).pop() || path;

/** The caches a level's raw data may be in (scenario-edit, `SHARED_CACHES`). */
const SHARED = ["mainmenu.map", "shared.map", "single_player_shared.map"];

/** A level's files for the worker, by name: the map, then the shared caches
 * of its disc under the names the document looks for. */
export function levelFiles<M extends { path: string }>(maps: readonly M[], level: M): { name: string; map: M }[] {
  const out = [{ name: fileName(level.path), map: level }];
  for (const name of SHARED) {
    const map = maps.find((m) => m !== level && fileName(m.path).toLowerCase() === name);
    if (map) out.push({ name, map });
  }
  return out;
}

/** Every map of the level's disc, for Studio to ask for runs of: the level
 * under its own name, the others under theirs in small letters, as Studio
 * lists them (crates/apps/studio/src/web/shell.rs, `disc_bytes`). With no
 * level, all of them are in small letters. */
export function discFiles<M extends { path: string }>(maps: readonly M[], level: M | null): { name: string; map: M }[] {
  const out: { name: string; map: M }[] = level ? [{ name: fileName(level.path), map: level }] : [];
  for (const map of maps) {
    const name = fileName(map.path).toLowerCase();
    if (!out.some((f) => f.name.toLowerCase() === name)) out.push({ name, map });
  }
  return out;
}

/** What Studio asks for when a screen shows a picture, a model, a sound or a
 * sky (crates/apps/h2-web/src/on_demand.rs, `Ask`): runs of the disc's files. */
export interface BytesAsk {
  id: number;
  files: { name: string; runs: [number, number][] }[];
}

/** The name of the font at `path` beside a level's files, as Studio's
 * screens look for it (crates/apps/studio/src/app/screen_kit.rs, `DiscFiles`). */
export const fontName = (path: string) => `fonts/${fileName(path).toLowerCase()}`;

/** The executable's name beside a level's files (crates/apps/studio/src/web/shell.rs, `EXECUTABLE`). */
export const EXECUTABLE = "default.xbe";

/** Studio's ask, each file as `files` has it. A file the disc has not is an error. */
export function askedFiles<F extends { name: string }>(files: readonly F[], ask: BytesAsk): (F & { runs: [number, number][] })[] {
  return ask.files.map(({ name, runs }) => {
    const file = files.find((f) => f.name === name);
    if (!file) throw new Error(`${name} is not on the open disc.`);
    return { ...file, runs };
  });
}

/** The files of the visitor's own that were dropped, sounds, pictures, clips,
 * models, packages, game variants, scripts and fonts, when nothing else was. */
export function droppedOwn<F extends { name: string }>(files: F[]): F[] {
  return files.every((f) => /\.(wav|flac|png|jpe?g|tga|psd|dds|glb|gltf|obj|h2pkg|h2variant|hsc|dat|ttf|otf|map-variants\.json)$/i.test(f.name)) ? files : [];
}

/** The video among what was dropped: motion capture reads one at a time. */
export function droppedVideo<F extends { name: string }>(files: F[]): F | undefined {
  return files.length === 1 && /\.(mp4|mov|m4v)$/i.test(files[0]!.name) ? files[0] : undefined;
}

/** Which dropped files to open: a disc image, or .map files. A folder is
 * not readable from a drop in every browser, so it goes through the
 * folder picker. */
export function routeDrop<F extends { name: string; webkitRelativePath?: string }>(files: F[]): { files: F[] } | { why: string } {
  const p = pick(files);
  if (p.kind === "none") return { why: `${p.why} Drop a disc image, .map files, a WAV or FLAC, a picture, a clip, a model, a .h2pkg package, a game variant (.h2variant), playlists (.dat) or a level's scripts (.hsc), or a video on Motion capture, or use File > Open game folder.` };
  if (p.kind === "iso") return { files: [p.image] };
  if (p.maps.length === 0) return { why: "Drop a disc image or .map files; open a game folder with File > Open game folder." };
  return { files: p.maps };
}

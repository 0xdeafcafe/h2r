// Halo and Halo 3 in Studio (docs/apps/studio-web/web-editor.md, "Halo and Halo
// 3"): the visitor's discs of them, which the site finds and remembers for the
// game (extraDiscs.ts, remember.ts), and the levels converted from them. The
// game converts them the same way into the same place, in this browser
// (otherGamesWorker.ts), so there is one copy, and either has what the other
// made. Nothing of a disc leaves the browser.

import { hasDataRoot } from "../dataRoot";
import { headOf, identifyIso } from "../disc";
import { sortFolder } from "../discFolder";
import { addDisc, addedDiscs, addedFolders, extraImage, removeDisc, setFolders } from "../extraDiscs";
import { RUNTIME_GLUE, RUNTIME_MODULE } from "../liftedRun";
import type { Converted, ConvertedLevel, OnDisc, OtherGame, OtherJob, OtherReply, OtherRequest, StoreRow } from "../otherGamesWorker";
import type { MapReport } from "../report";
import { canRemember, forgetExtra, lastExtras, pickExtra, reopenExtra } from "../remember";
import { publicPath, siteUrl } from "../siteBlobs";
import type { HostEvent } from "./model";

export const OTHER_GAMES = ["halo1", "halo3"] as const satisfies readonly OtherGame[];
export const isOther = (s: string): s is OtherGame => (OTHER_GAMES as readonly string[]).includes(s);

/** One of the games as Studio lists it (crates/apps/studio/src/web/others.rs). */
export interface GameState {
  game: OtherGame;
  /** The disc's file, or the folders of loose maps; empty with none. */
  source: string;
  bytes: number;
  /** A disc the site remembers, which the browser asks for again. */
  remembered: string;
  /** What is on it; null until it is read. */
  levels: OnDisc[] | null;
  /** Why it was not read. */
  why: string;
}

/** What runs: one job at a time. */
export interface JobState { game: string; doing: string; level: string; done: number; of: number; stops: boolean }

/** What Studio is told, all of it each time. */
export interface OthersState { games: GameState[]; rows: StoreRow[]; job: JobState | null; said: string; failed: boolean }

/** Where a converted level is, as a path no disc has. */
export const convertedPath = (r: Pick<StoreRow, "game" | "map">) => `/converted/${r.game}/${r.map}.map`;

/** The map's name in such a path; null for another's. */
export function convertedMap(path: string): string | null {
  return /^\/converted\/halo[13]\/([^/]+)\.map$/.exec(path)?.[1] ?? null;
}

/** The converted level as the maps of a disc are reported. */
export const reportOf = (path: string, map: string, kind: string, bytes: number): MapReport => ({ path, name: map, kind, scenario: "", bytes, tags: 0, groups: [] });

/** The converted levels named in the text of a package's files: a patch that
 * takes a tag out of one has its name. */
export function donorsIn(own: readonly { path: string; bytes: Uint8Array }[], rows: readonly Pick<StoreRow, "map">[]): string[] {
  if (!rows.length) return [];
  const text = own.filter((f) => /\.(toml|ya?ml)$/i.test(f.path)).map((f) => new TextDecoder().decode(f.bytes).toLowerCase());
  return rows.map((r) => r.map).filter((map) => text.some((t) => new RegExp(`\\b${map.toLowerCase().replace(/[^\w]/g, "\\$&")}\\b`).test(t)));
}

/** What is said once a conversion ends early. */
export const STOPPED = "Stopped. The levels that were done stay";

/** How many converted levels are held as files at a time. The browser has them
 * outside the page's memory, but each is a whole map. */
const HELD_LEVELS = 4;

class Ended extends Error {}

/** One job in a worker of its own, which ends with it. */
class Job {
  private worker: Worker | null = null;
  private end: ((why: Error) => void) | null = null;

  async run<T>(job: OtherJob, halo2: File | null, heard: (at: Extract<OtherReply, { kind: "step" }>) => void): Promise<T> {
    const wasm = new URL(await siteUrl(RUNTIME_MODULE), location.href).href;
    const runtime = new URL(publicPath(RUNTIME_GLUE), location.href).href;
    const worker = new Worker(new URL("../otherGamesWorker.ts", import.meta.url), { type: "module" });
    this.worker = worker;
    try {
      return await new Promise<T>((ok, err) => {
        this.end = err;
        worker.onmessage = ({ data }: MessageEvent<OtherReply>) => {
          if (data.kind === "step") heard(data);
          else if (data.kind === "ok") ok(data.ok as T);
          else err(new Error(data.why));
        };
        worker.onerror = (e) => err(new Error(e.message || "the browser ended the job, most likely for want of memory"));
        const { mappack: _, ...extras } = addedDiscs();
        worker.postMessage({ ...job, runtime, wasm, files: { halo2, extras, folders: [...addedFolders()] } } satisfies OtherRequest);
      });
    } finally {
      worker.terminate();
      this.worker = this.end = null;
    }
  }

  stop() {
    this.worker?.terminate();
    this.end?.(new Ended());
  }
}

/** The other games of one page of Studio. `halo2` is the open disc as one image. */
export function otherGames(push: (e: HostEvent) => void, halo2: () => File | null) {
  const state: OthersState = {
    games: OTHER_GAMES.map((game) => ({ game, source: "", bytes: 0, remembered: "", levels: null, why: "" })),
    rows: [],
    job: null,
    said: "",
    failed: false,
  };
  const files = new Map<string, ConvertedLevel>();
  let running: Job | null = null;
  /** Jobs one after another: the data root has room for one. */
  let last: Promise<unknown> = Promise.resolve();
  let looked = false;

  const tell = () => push({ kind: "others", data: JSON.stringify(state) });
  const of = (game: OtherGame) => state.games.find((g) => g.game === game)!;
  const why = (e: unknown) => (e as Error | null)?.message ?? String(e);

  function ask<T>(job: OtherJob, stops: boolean): Promise<T> {
    const next = last.catch(() => {}).then(async () => {
      const mine = (running = new Job());
      const game = "game" in job ? job.game : "";
      const at = (doing: string, level = "", done = 0, of = 0) => {
        state.job = { game, doing, level, done, of, stops };
        tell();
      };
      at(job.op === "disc" ? "Reading the disc" : job.op === "store" ? "Looking for converted levels" : "Starting");
      try {
        return await mine.run<T>(job, halo2(), (s) => at(s.doing, s.level, s.done, s.of));
      } finally {
        if (running === mine) running = null;
        state.job = null;
        tell();
      }
    });
    last = next;
    return next;
  }

  function took(rows: StoreRow[]) {
    state.rows = rows;
    looked = true;
  }

  /** What is on the visitor's disc of `game`, or in folders of its maps. */
  async function readDisc(game: OtherGame) {
    const g = of(game);
    const disc = addedDiscs()[game];
    const folders = game === "halo1" ? addedFolders() : [];
    g.source = [disc?.name, ...folders.map((f) => f.path.split("/").pop() || f.path)].filter(Boolean).join(", ");
    g.bytes = (disc?.size ?? 0) + folders.flatMap((f) => f.files).reduce((n, f) => n + f.size, 0);
    g.levels = null;
    g.why = "";
    if (g.source) {
      g.remembered = "";
      try {
        g.levels = await ask<OnDisc[]>({ op: "disc", game }, false);
      } catch (e) {
        g.why = why(e);
      }
    }
    tell();
  }

  /** The discs the site remembers. `click` may ask the browser for them. */
  async function restore(click: OtherGame | null) {
    for (const r of await lastExtras()) {
      if (!isOther(r.kind) || addedDiscs()[r.kind] || (click && r.kind !== click)) continue;
      const file = await reopenExtra(r, click !== null).catch(() => null);
      if (file) {
        addDisc(r.kind, file);
        await readDisc(r.kind);
      } else {
        of(r.kind).remembered = r.name;
        tell();
      }
    }
  }

  /** The levels converted before, by Studio or by the game. */
  async function look() {
    if (looked) return;
    if (!(await hasDataRoot())) {
      looked = true;
      return tell();
    }
    try {
      took(await ask<StoreRow[]>({ op: "store" }, false));
    } catch (e) {
      state.said = `The levels converted before are not listed: ${why(e)}`;
      state.failed = true;
    }
    tell();
  }

  return {
    state,
    /** Whether a level is converted under this name. */
    row: (map: string) => state.rows.find((r) => r.map === map && r.opens),
    rows: () => state.rows.filter((r) => r.opens),
    look,
    async start() {
      tell();
      for (const game of OTHER_GAMES) if (addedDiscs()[game]) await readDisc(game);
      await restore(null);
    },
    /** Pick a disc, or let the browser open the remembered one again. */
    async disc(game: OtherGame, input: (accept: string, folder: boolean) => Promise<File[]>) {
      if (of(game).remembered) {
        await restore(game);
        if (of(game).source) return;
      }
      let file: File;
      if (canRemember()) file = await pickExtra(game);
      else {
        const picked = await input(".iso,.xiso", false);
        if (!picked.length) return;
        const got = extraImage(picked);
        if (!got.ok) throw new Error(got.why);
        file = got.file as File;
      }
      addDisc(game, file);
      await readDisc(game);
    },
    /** A folder with discs and loose maps of Halo in it. */
    async collection(files: File[]) {
      if (!files.length) return;
      const { found } = await sortFolder(files, identifyIso, (f) => headOf(f, 0x800));
      const mine = found.filter((x) => !x.why && (isOther(x.kind) || x.kind === "h1maps"));
      if (!mine.length) throw new Error("There is no disc of Halo or Halo 3 in that folder, and no maps of Halo");
      for (const x of mine) if (isOther(x.kind)) addDisc(x.kind, x.files[0]!);
      const maps = mine.filter((x) => x.kind === "h1maps");
      if (maps.length) setFolders(maps.map((x) => ({ kind: "h1maps" as const, path: x.path, files: x.files })));
      for (const game of OTHER_GAMES) if (mine.some((x) => x.kind === game || (game === "halo1" && x.kind === "h1maps"))) await readDisc(game);
    },
    /** Take a disc off. What was converted from it stays. */
    async forget(game: OtherGame) {
      removeDisc(game);
      if (game === "halo1") setFolders([]);
      await forgetExtra(game);
      Object.assign(of(game), { source: "", bytes: 0, remembered: "", levels: null, why: "" });
      tell();
    },
    async convert(game: OtherGame, levels: string[]) {
      if (!halo2()) throw new Error("Open your Halo 2 disc, or the whole game folder, first: levels of the other games are made with what is on it");
      state.said = "";
      state.failed = false;
      try {
        const done = await ask<Converted>({ op: "convert", game, levels }, true);
        took(done.rows);
        for (const r of done.rows) files.delete(r.map);
        state.said = done.said;
        state.failed = done.failed;
      } catch (e) {
        state.failed = !(e instanceof Ended);
        state.said = e instanceof Ended ? STOPPED : why(e);
        looked = false;
        await look();
      }
      tell();
    },
    stop: () => running?.stop(),
    /** The converted level `map` as the file the game would load. */
    async level(map: string): Promise<ConvertedLevel> {
      const have = files.get(map);
      const got = have ?? (await ask<ConvertedLevel>({ op: "level", map }, true).catch((e) => {
        throw e instanceof Ended ? new DOMException("Stopped", "AbortError") : e;
      }));
      // The last ones used are held.
      files.delete(map);
      files.set(map, got);
      for (const old of [...files.keys()].slice(0, -HELD_LEVELS)) files.delete(old);
      return got;
    },
  };
}

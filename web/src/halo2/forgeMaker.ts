// What Forge and Firefight ask of the page while the game runs
// (docs/apps/web-runtime/web-forge.md, "The build"): a map's hash, a built
// map, Firefight's kits and what a session in Forge builds, made over the disc
// in a worker of its own (side.ts, crates/apps/h2-web/src/forge_maps.rs), one
// ask at a time. The game worker hands the runtime each answer between two
// steps.

import type { DiscFile, ForgeMade, Heard } from "./protocol";
import { FORGE_FILES_FROM, FORGE_FILES_HELD } from "./studioPlay";

/** An answer for `h2rt_forge_answer`, and the file it reads. */
export interface ForgeAnswer { text: string; file: Blob | null }

/** The worker that does the asks (`SideWorker`). */
export interface ForgeWorker {
  ask<T>(q: { op: "isoList"; file: File } | { op: "forge.make"; files: DiscFile[]; ask: string }, heard?: (at: Heard) => void): Promise<T>;
  stop(): void;
}

type Ask = { kind: "hash"; map: string } | { kind: "build"; id: string; document: string } | { kind: "kits"; maps: string[] }
  // A build of the session that is played: the game names it by its number.
  | { kind: "job"; job: number; work: unknown };

const said = (e: unknown) => (e instanceof Error ? e.message : String(e));
const step = (at: Heard) => `${at.doing}${at.of > 1 ? ` (${at.done + 1} of ${at.of})` : ""}`;

/** The files that came with answers, each under a handle of its own while the
 * runtime reads it: a map the session built is read for as long as it is
 * played, the rest only while its answer is taken. */
export class BuiltFiles {
  private readonly files = new Map<number, Blob>();

  /** `keeps`: whether the runtime still reads the file under a handle. */
  constructor(private readonly keeps: (handle: number) => boolean) {}

  get(handle: number): Blob | undefined {
    return this.files.get(handle);
  }

  /** `file`'s handle. */
  hold(file: Blob): number {
    for (let handle = FORGE_FILES_FROM; handle < FORGE_FILES_FROM + FORGE_FILES_HELD; handle++) {
      if (this.files.has(handle)) continue;
      this.files.set(handle, file);
      return handle;
    }
    throw new Error("the game is still reading every map Forge built");
  }

  /** Lets go of what the runtime has finished with. */
  tidy() {
    for (const handle of this.files.keys()) if (!this.keeps(handle)) this.files.delete(handle);
  }
}

export class ForgeMaker {
  private readonly answers: ForgeAnswer[] = [];
  private chain: Promise<void> = Promise.resolve();
  private waiting = 0;
  private worker: ForgeWorker | null = null;
  private maps: DiscFile[] | null = null;

  /** `pack` is the Map Pack's disc, when the visitor gave it. */
  constructor(private readonly disc: File, private readonly pack: File | undefined, private readonly start: () => ForgeWorker, private readonly log: (line: string) => void = () => {}) {}

  /** Does `text` after what was asked before it. */
  ask(text: string) {
    const ask = JSON.parse(text) as Ask;
    this.waiting++;
    this.chain = this.chain.then(() => this.make(ask, text)).finally(() => {
      // The worker goes with the last of them, and its memory with it.
      if (--this.waiting === 0) this.stop();
    });
  }

  /** The answers since the last call, oldest first. */
  take(): ForgeAnswer[] {
    return this.answers.splice(0);
  }

  /** Everything asked so far is answered. */
  idle(): Promise<void> {
    return this.chain;
  }

  stop() {
    this.worker?.stop();
    this.worker = null;
  }

  private async make(ask: Ask, text: string) {
    try {
      this.worker ??= this.start();
      this.maps ??= await this.mapsOf(this.worker);
      const { answer, file } = await this.worker.ask<ForgeMade>({ op: "forge.make", files: this.maps, ask: text }, (at) => this.heard(ask, at));
      this.put(answer, file);
    } catch (e) {
      this.log(ask.kind === "kits" ? `Firefight: the maps were not made: ${said(e)}` : `Forge: ${ask.kind === "hash" ? ask.map : "a map"} was not ${ask.kind === "hash" ? "read" : "built"}: ${said(e)}`);
      // A worker that ended is started again for the next one.
      this.stop();
      this.put(this.failed(ask, said(e)));
    }
  }

  /** How far the worker is with `ask`, for who asked. */
  private heard(ask: Ask, at: Heard) {
    if (ask.kind === "build") this.put({ kind: "says", id: ask.id, doing: step(at) });
    else if (ask.kind === "job") this.put({ kind: "doing", job: ask.job, doing: step(at) });
    // The lobby says it is preparing them; how far it is goes in the log.
    else if (ask.kind === "kits") this.log(`Firefight: ${step(at)}`);
  }

  /** The answer to an `ask` the worker could not do. */
  private failed(ask: Ask, why: string) {
    switch (ask.kind) {
      case "kits": return { kind: "kits", kits: [], failures: [`The maps could not be made: ${why}`] };
      case "hash": return { kind: "hash", map: ask.map, hash: null };
      case "job": return { kind: "notMade", job: ask.job, sentence: `It could not be built: ${why}` };
      case "build": return { kind: "failed", id: ask.id, code: "variant_build", sentence: `The map could not be built: ${why}` };
    }
  }

  private put(answer: unknown, file: Blob | null = null) {
    this.answers.push({ text: JSON.stringify(answer), file });
  }

  /** The discs' maps, each by its file name, read inside its image. */
  private async mapsOf(worker: ForgeWorker): Promise<DiscFile[]> {
    const disc = await mapsIn(worker, this.disc);
    if (!this.pack) return disc;
    try {
      const own = new Set(disc.map((m) => m.name));
      const pack = await mapsIn(worker, this.pack);
      return [...disc, ...pack.filter((m) => PACK_MAP.test(m.inside!) && !own.has(m.name))];
    } catch (e) {
      // Halo 2's own maps are built without it.
      this.log(`Forge: the Map Pack was not read: ${said(e)}`);
      return disc;
    }
  }
}

/** Where the Map Pack's disc has its maps (crates/formats/xiso/src/mappack.rs, `DLC_DIR`). */
const PACK_MAP = /^\/?demos\/dlc\/[0-9a-f]{8}\/[^/]+\.map$/i;

async function mapsIn(worker: ForgeWorker, file: File): Promise<DiscFile[]> {
  const { report } = await worker.ask<{ report: { maps: { path: string }[] } }>({ op: "isoList", file });
  return report.maps.map(({ path }) => ({ name: path.slice(path.lastIndexOf("/") + 1).toLowerCase(), file, inside: path }));
}

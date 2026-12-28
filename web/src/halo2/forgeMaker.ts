// What Forge and Firefight ask of the page while the game runs
// (docs/apps/web-runtime/web-forge.md, "The build"): a map's hash, a built
// map and Firefight's kits, made over the disc in a worker of its own (side.ts,
// crates/apps/h2-web/src/forge_maps.rs), one ask at a time. The game worker
// hands the runtime each answer between two steps.

import type { DiscFile, ForgeMade, Heard } from "./protocol";

/** An answer for `h2rt_forge_answer`, and the file it reads. */
export interface ForgeAnswer { text: string; file: Blob | null }

/** The worker that does the asks (`SideWorker`). */
export interface ForgeWorker {
  ask<T>(q: { op: "isoList"; file: File } | { op: "forge.make"; files: DiscFile[]; ask: string }, heard?: (at: Heard) => void): Promise<T>;
  stop(): void;
}

type Ask = { kind: "hash"; map: string } | { kind: "build"; id: string; document: string } | { kind: "kits"; maps: string[] };

const said = (e: unknown) => (e instanceof Error ? e.message : String(e));

export class ForgeMaker {
  private readonly answers: ForgeAnswer[] = [];
  private chain: Promise<void> = Promise.resolve();
  private waiting = 0;
  private worker: ForgeWorker | null = null;
  private maps: DiscFile[] | null = null;

  constructor(private readonly disc: File, private readonly start: () => ForgeWorker, private readonly log: (line: string) => void = () => {}) {}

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
      const heard = ask.kind === "build"
        ? (at: Heard) => this.put({ kind: "says", id: ask.id, doing: `${at.doing}${at.of > 1 ? ` (${at.done + 1} of ${at.of})` : ""}` })
        : ask.kind === "kits"
          // The lobby says it is preparing them; how far it is goes in the log.
          ? (at: Heard) => this.log(`Firefight: ${at.doing}${at.of > 1 ? ` (${at.done + 1} of ${at.of})` : ""}`)
          : undefined;
      const { answer, file } = await this.worker.ask<ForgeMade>({ op: "forge.make", files: this.maps, ask: text }, heard);
      this.put(answer, file);
    } catch (e) {
      this.log(ask.kind === "kits" ? `Firefight: the maps were not made: ${said(e)}` : `Forge: ${ask.kind === "hash" ? ask.map : "a map"} was not read: ${said(e)}`);
      // A worker that ended is started again for the next one.
      this.stop();
      this.put(ask.kind === "kits" ? { kind: "kits", kits: [], failures: [`The maps could not be made: ${said(e)}`] } : ask.kind === "hash" ? { kind: "hash", map: ask.map, hash: null } : { kind: "failed", id: ask.id, code: "variant_build", sentence: `The map could not be built: ${said(e)}` });
    }
  }

  private put(answer: unknown, file: Blob | null = null) {
    this.answers.push({ text: JSON.stringify(answer), file });
  }

  /** The disc's maps, each by its file name, read inside the image. */
  private async mapsOf(worker: ForgeWorker): Promise<DiscFile[]> {
    const { report } = await worker.ask<{ report: { maps: { path: string }[] } }>({ op: "isoList", file: this.disc });
    return report.maps.map(({ path }) => ({ name: path.slice(path.lastIndexOf("/") + 1).toLowerCase(), file: this.disc, inside: path }));
  }
}

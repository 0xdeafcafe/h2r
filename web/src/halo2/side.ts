// A second worker of the same module (worker.ts) for one long job: the
// page's own (disc.ts) answers meanwhile, and the job ends when it is
// stopped, with its memory.

import { wasmUrl, type Ask } from "./disc";
import type { Heard, Reply, Request } from "./protocol";

export class SideWorker {
  private worker = new Worker(new URL("./worker.ts", import.meta.url), { type: "module" });
  private seq = 0;
  private ended: Error | null = null;
  private waiting = new Map<number, { ok: (v: unknown) => void; err: (e: Error) => void; heard?: (at: Heard) => void }>();

  constructor() {
    this.worker.onmessage = (ev: MessageEvent<Reply>) => {
      const w = this.waiting.get(ev.data.id);
      if (!w) return;
      if ("heard" in ev.data) return w.heard?.(ev.data.heard);
      this.waiting.delete(ev.data.id);
      if ("error" in ev.data) w.err(new Error(ev.data.error));
      else w.ok(ev.data.ok);
    };
    // The module ran out of memory, or did not load.
    this.worker.onerror = (e) => this.end(new Error(e.message || "the job ended early"));
  }

  /** One request; its `ok` answer, or its error thrown. `heard` is told how
   * far the job is. */
  async ask<T>(q: Ask, heard?: (at: Heard) => void): Promise<T> {
    const wasm = await wasmUrl();
    if (this.ended) throw this.ended;
    return new Promise<T>((ok, err) => {
      const id = ++this.seq;
      this.waiting.set(id, { ok: ok as (v: unknown) => void, err, heard });
      this.worker.postMessage({ ...q, id, wasm } as Request);
    });
  }

  /** Ends the worker, and what it was asked for with an AbortError. */
  stop() {
    this.end(new DOMException("The job was stopped.", "AbortError"));
  }

  private end(why: Error) {
    this.ended ??= why;
    this.worker.terminate();
    for (const w of this.waiting.values()) w.err(why);
    this.waiting.clear();
  }
}

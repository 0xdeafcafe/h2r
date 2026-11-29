/// <reference lib="webworker" />
// The worker that runs the Rust module (crates/apps/h2-web). It keeps each
// File the page sends under a handle and answers the module's reads with
// FileReaderSync, which only a worker has: the module reads a 7 GB image a
// few kilobytes at a time and nothing is copied whole or uploaded.

import type { Request, Reply } from "./protocol";

interface Exports {
  memory: WebAssembly.Memory;
  h2w_alloc(len: number): number;
  h2w_free(ptr: number, len: number): void;
  h2w_result_ptr(): number;
  h2w_result_len(): number;
  h2w_inspect_iso(handle: number): number;
  h2w_iso_list(handle: number): number;
  h2w_iso_map(handle: number, ptr: number, len: number): number;
  h2w_inspect_xbe(handle: number, ptr: number, len: number): number;
  h2w_inspect_map(handle: number, ptr: number, len: number): number;
  h2w_menu_music(handle: number, iso: number, looping: number, permutation: number): number;
  h2w_map_tags(handle: number, ptr: number, len: number): number;
  // The web editor (docs/editor/web-editor.md).
  h2w_doc_open(handle: number, ptr: number, len: number): number;
  h2w_doc_call(ptr: number, len: number): number;
  h2w_doc_save(): number;
  h2w_saved_ptr(): number;
  h2w_saved_len(): number;
  h2w_saved_free(): void;
}

const files = new Map<number, File>();
const reader = new FileReaderSync();
let mod: Exports | null = null;

const imports = {
  h2w: {
    read_at(handle: number, offset: number, ptr: number, len: number): number {
      const f = files.get(handle);
      if (!f || offset >= f.size) return 0;
      const buf = reader.readAsArrayBuffer(f.slice(offset, Math.min(offset + len, f.size)));
      new Uint8Array(mod!.memory.buffer, ptr, buf.byteLength).set(new Uint8Array(buf));
      return buf.byteLength;
    },
    file_size(handle: number): number {
      return files.get(handle)?.size ?? 0;
    },
  },
};

async function load(url: string): Promise<Exports> {
  if (mod) return mod;
  const res = await fetch(url);
  if (!res.ok) throw new Error(`the Rust module isn't at ${url} (${res.status}); build it with \`bun run wasm\``);
  const { instance } = await WebAssembly.instantiate(await res.arrayBuffer(), imports);
  mod = instance.exports as unknown as Exports;
  return mod;
}

/** Call an export with an optional string argument; parse its JSON answer. */
function call(m: Exports, run: (ptr: number, len: number) => number, text = ""): unknown {
  const bytes = new TextEncoder().encode(text);
  const ptr = bytes.length ? m.h2w_alloc(bytes.length) : 0;
  if (bytes.length) new Uint8Array(m.memory.buffer, ptr, bytes.length).set(bytes);
  try {
    run(ptr, bytes.length);
  } finally {
    if (bytes.length) m.h2w_free(ptr, bytes.length);
  }
  const out = new Uint8Array(m.memory.buffer, m.h2w_result_ptr(), m.h2w_result_len());
  const doc = JSON.parse(new TextDecoder().decode(out)) as { ok?: unknown; error?: string };
  if (doc.error !== undefined) throw new Error(doc.error);
  return doc.ok;
}

let next = 1;
function hold(f: File): number {
  const h = next++;
  files.set(h, f);
  return h;
}

self.onmessage = async (ev: MessageEvent<Request>) => {
  const q = ev.data;
  const reply = (r: Omit<Reply, "id">) => self.postMessage({ id: q.id, ...r } as Reply);
  try {
    if (q.op === "decodeMenuAudio") {
      const { decodeMenuAsf } = await import("./menuAsf");
      reply({ ok: await decodeMenuAsf(new Uint8Array(await q.source.arrayBuffer())) });
      return;
    }
    const m = await load(q.wasm);
    switch (q.op) {
      case "iso": {
        const h = hold(q.file);
        reply({ ok: { handle: h, report: call(m, () => m.h2w_inspect_iso(h)) } });
        break;
      }
      case "isoList": {
        const h = hold(q.file);
        reply({ ok: { handle: h, report: call(m, () => m.h2w_iso_list(h)) } });
        break;
      }
      case "isoMap":
        reply({ ok: call(m, (p, n) => m.h2w_iso_map(q.handle, p, n), q.path) });
        break;
      case "xbe": {
        const h = hold(q.file);
        reply({ ok: { handle: h, report: call(m, (p, n) => m.h2w_inspect_xbe(h, p, n), q.path) } });
        break;
      }
      case "map": {
        const h = hold(q.file);
        reply({ ok: { handle: h, report: call(m, (p, n) => m.h2w_inspect_map(h, p, n), q.path) } });
        break;
      }
      case "menuAudioSource": {
        if (!Number.isInteger(q.permutation) || q.permutation < 0 || q.permutation > 3) {
          throw new Error("Invalid menu music permutation.");
        }
        call(m, () => m.h2w_menu_music(q.handle, Number(q.iso), Number(q.part === "loop"), q.permutation));
        try {
          const bytes = new Uint8Array(m.memory.buffer, m.h2w_saved_ptr(), m.h2w_saved_len());
          reply({ ok: new Blob([bytes], { type: "audio/x-ms-wma" }) });
        } finally {
          m.h2w_saved_free();
        }
        break;
      }
      case "tags":
        reply({ ok: call(m, (p, n) => m.h2w_map_tags(q.handle, p, n), q.inside ?? "") });
        break;
      case "forget":
        files.clear();
        reply({ ok: null });
        break;
      case "doc.open":
        reply({ ok: call(m, (p, n) => m.h2w_doc_open(q.handle, p, n), q.inside ?? "") });
        break;
      case "doc.call":
        reply({ ok: call(m, (p, n) => m.h2w_doc_call(p, n), JSON.stringify({ method: q.method, params: q.params ?? {} })) });
        break;
      case "doc.save": {
        const info = call(m, () => m.h2w_doc_save()) as { bytes: number; name: string };
        // A copy out of the module's memory, then the module's buffer is freed.
        const bytes = new Uint8Array(m.memory.buffer, m.h2w_saved_ptr(), m.h2w_saved_len()).slice();
        m.h2w_saved_free();
        reply({ ok: { ...info, blob: new Blob([bytes], { type: "application/octet-stream" }) } });
        break;
      }
    }
  } catch (e) {
    reply({ error: (e as Error).message });
  }
};

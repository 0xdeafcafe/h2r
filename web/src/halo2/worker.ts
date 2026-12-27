/// <reference lib="webworker" />
// The worker that runs the Rust module (crates/apps/h2-web). It keeps each
// File the page sends under a handle and answers the module's reads with
// FileReaderSync, which only a worker has: the module reads a 7 GB image a
// few kilobytes at a time and nothing is copied whole or uploaded.

import type { DocLaid, DocOpened, DocPatched, DocSaved, FilesRead, MovieFrame, Request, Reply, ScenarioOpened } from "./protocol";

interface Exports {
  memory: WebAssembly.Memory;
  h2w_alloc(len: number): number;
  h2w_free(ptr: number, len: number): void;
  h2w_result_ptr(): number;
  h2w_result_len(): number;
  h2w_inspect_iso(handle: number): number;
  h2w_iso_list(handle: number): number;
  /** What a disc image is (crates/apps/h2-web/src/report.rs, `IsoLayout`). */
  h2w_iso_identify(handle: number): number;
  h2w_iso_map(handle: number, ptr: number, len: number): number;
  h2w_inspect_xbe(handle: number, ptr: number, len: number): number;
  h2w_inspect_map(handle: number, ptr: number, len: number): number;
  h2w_menu_music(handle: number, iso: number, looping: number, permutation: number): number;
  h2w_map_tags(handle: number, ptr: number, len: number): number;
  // Studio's disc reader (docs/apps/studio-web/web-editor.md, "How files get in").
  h2w_doc_open(handle: number, ptr: number, len: number): number;
  h2w_scenario_open(ptr: number, len: number): number;
  h2w_files_read(ptr: number, len: number): number;
  h2w_doc_save(handle: number, pathPtr: number, pathLen: number, patchPtr: number, patchLen: number): number;
  h2w_doc_lay(handle: number, pathPtr: number, pathLen: number, sumPtr: number, sumLen: number, patchPtr: number, patchLen: number): number;
  h2w_doc_patch(handle: number, pathPtr: number, pathLen: number, over: number, textPtr: number, textLen: number, changesPtr: number, changesLen: number): number;
  h2w_saved_ptr(): number;
  h2w_saved_len(): number;
  h2w_saved_free(): void;
  // The intro movie (docs/apps/h2-web/web-play.md, "The intro movie"); absent
  // from a module built without the `movie` feature.
  h2w_movie_open?(handle: number, ptr: number, len: number): number;
  h2w_movie_next?(): number;
  h2w_movie_pixels_ptr?(): number;
  h2w_movie_pixels_len?(): number;
  h2w_movie_audio_ptr?(): number;
  h2w_movie_audio_len?(): number;
  h2w_movie_close?(): number;
}

/** The movie exports, or the error a build without them answers. */
function movieOf(m: Exports) {
  const { h2w_movie_open: open, h2w_movie_next: next, h2w_movie_pixels_ptr: pixelsPtr, h2w_movie_pixels_len: pixelsLen, h2w_movie_audio_ptr: audioPtr, h2w_movie_audio_len: audioLen, h2w_movie_close: close } = m;
  if (!open || !next || !pixelsPtr || !pixelsLen || !audioPtr || !audioLen || !close) throw new Error("this build of the site has no movie player");
  return { open, next, pixelsPtr, pixelsLen, audioPtr, audioLen, close };
}

/** The decoded frame's buffers copied out of the module's memory, once, into
 * buffers of their own that the reply transfers. */
function movieFrame(m: Exports): MovieFrame {
  const mv = movieOf(m);
  const pixels = new Uint8Array(m.memory.buffer, mv.pixelsPtr(), mv.pixelsLen()).slice().buffer;
  const samples = mv.audioLen();
  const audio = samples ? new Int16Array(m.memory.buffer, mv.audioPtr(), samples).slice().buffer : null;
  return { pixels, audio };
}

/** The file the open movie is read from, while it is open. */
let movieFile = 0;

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
  return callWith(m, (args) => run(args[0]!, args[1]!), new TextEncoder().encode(text));
}

/** Call an export with byte arguments, each passed as a pointer and a
 * length (0, 0 for an empty one); parse its JSON answer. */
function callWith(m: Exports, run: (args: number[]) => number, ...parts: Uint8Array[]): unknown {
  const held = parts.map((bytes) => {
    const ptr = bytes.length ? m.h2w_alloc(bytes.length) : 0;
    if (bytes.length) new Uint8Array(m.memory.buffer, ptr, bytes.length).set(bytes);
    return [ptr, bytes.length] as const;
  });
  try {
    run(held.flat());
  } finally {
    for (const [ptr, len] of held) if (len) m.h2w_free(ptr, len);
  }
  const out = new Uint8Array(m.memory.buffer, m.h2w_result_ptr(), m.h2w_result_len());
  const doc = JSON.parse(new TextDecoder().decode(out)) as { ok?: unknown; error?: string };
  if (doc.error !== undefined) throw new Error(doc.error);
  return doc.ok;
}

/** The module's binary result, copied out; then its buffer is freed. */
function takeSaved(m: Exports): Uint8Array<ArrayBuffer> {
  const bytes = new Uint8Array(m.memory.buffer, m.h2w_saved_ptr(), m.h2w_saved_len()).slice();
  m.h2w_saved_free();
  return bytes;
}

let next = 1;
function hold(f: File): number {
  const h = next++;
  files.set(h, f);
  return h;
}

self.onmessage = async (ev: MessageEvent<Request>) => {
  const q = ev.data;
  const reply = (r: Omit<Reply, "id">, transfer: Transferable[] = []) => self.postMessage({ id: q.id, ...r } as Reply, transfer);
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
      case "isoIdentify": {
        // Held only for the call: a folder is sorted before its disc is opened.
        const h = hold(q.file);
        try {
          reply({ ok: call(m, () => m.h2w_iso_identify(h)) });
        } finally {
          files.delete(h);
        }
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
      case "doc.open": {
        const info = call(m, (p, n) => m.h2w_doc_open(q.handle, p, n), q.inside ?? "") as Omit<DocOpened, "ranges">;
        // A copy out of the module's memory, handed over without another.
        const ranges = takeSaved(m).buffer as ArrayBuffer;
        reply({ ok: { ...info, ranges } satisfies DocOpened }, [ranges]);
        break;
      }
      case "scenario.open": {
        const info = call(m, (p, n) => m.h2w_scenario_open(p, n), JSON.stringify(q.files)) as Omit<ScenarioOpened, "files">;
        const files = takeSaved(m).buffer as ArrayBuffer;
        reply({ ok: { ...info, files } satisfies ScenarioOpened }, [files]);
        break;
      }
      case "files.read": {
        call(m, (p, n) => m.h2w_files_read(p, n), JSON.stringify(q.files));
        const files = takeSaved(m).buffer as ArrayBuffer;
        reply({ ok: { files } satisfies FilesRead }, [files]);
        break;
      }
      case "doc.save": {
        const path = new TextEncoder().encode(q.inside ?? "");
        const info = callWith(m, ([pp, pl, xp, xl]) => m.h2w_doc_save(q.handle, pp!, pl!, xp!, xl!), path, new Uint8Array(q.patches)) as Omit<DocSaved, "blob">;
        const blob = new Blob([takeSaved(m)], { type: "application/octet-stream" });
        reply({ ok: { ...info, blob } satisfies DocSaved });
        break;
      }
      case "doc.lay": {
        const enc = new TextEncoder();
        const info = callWith(
          m,
          ([pp, pl, sp, sl, xp, xl]) => m.h2w_doc_lay(q.handle, pp!, pl!, sp!, sl!, xp!, xl!),
          enc.encode(q.inside ?? ""),
          enc.encode(q.sha256),
          new Uint8Array(q.patch),
        ) as Omit<DocLaid, "handle">;
        try {
          const bytes = new Uint8Array(m.memory.buffer, m.h2w_saved_ptr(), m.h2w_saved_len());
          reply({ ok: { ...info, handle: hold(new File([bytes], q.name)) } satisfies DocLaid });
        } finally {
          m.h2w_saved_free();
        }
        break;
      }
      case "doc.unlay":
        files.delete(q.handle);
        reply({ ok: null });
        break;
      case "doc.patch": {
        const enc = new TextEncoder();
        const info = callWith(
          m,
          ([pp, pl, tp, tl, cp, cl]) => m.h2w_doc_patch(q.handle, pp!, pl!, q.over ?? 0, tp!, tl!, cp!, cl!),
          enc.encode(q.inside ?? ""),
          enc.encode(q.text),
          new Uint8Array(q.changes),
        ) as Omit<DocPatched, "patch">;
        const patch = takeSaved(m).buffer as ArrayBuffer;
        reply({ ok: { ...info, patch } satisfies DocPatched }, [patch]);
        break;
      }
      case "movie.open": {
        const mv = movieOf(m);
        if (movieFile) files.delete(movieFile);
        movieFile = 0;
        if ("file" in q) {
          const h = (movieFile = hold(q.file));
          reply({ ok: call(m, () => mv.open(h, 0, 0)) });
        } else {
          reply({ ok: call(m, (p, n) => mv.open(q.handle, p, n), q.inside) });
        }
        break;
      }
      case "movie.next": {
        const more = call(m, () => movieOf(m).next()) as boolean;
        if (!more) { reply({ ok: null }); break; }
        const frame = movieFrame(m);
        reply({ ok: frame }, frame.audio ? [frame.pixels, frame.audio] : [frame.pixels]);
        break;
      }
      case "movie.close":
        if (movieFile) files.delete(movieFile);
        movieFile = 0;
        reply({ ok: call(m, () => movieOf(m).close()) });
        break;
    }
  } catch (e) {
    reply({ error: (e as Error).message });
  }
};

/// <reference lib="webworker" />
// The worker that runs the Rust module (crates/apps/h2-web). It keeps each
// File the page sends under a handle and answers the module's reads with
// FileReaderSync, which only a worker has: the module reads a 7 GB image a
// few kilobytes at a time and nothing is copied whole or uploaded.

import { withStandIns, type H2W } from "./moduleImports";
import { pieces, type Run } from "./pieces";
import { TWO_VERSIONS } from "./protocol";
import type { BuildingsCut, DiscFile, DocLaid, DocOpened, DocPatched, DocSaved, DocSummed, FilesRead, ForgeMade, Heard, LevelBuilt, LevelRow, MapBuilt, MovieFrame, Request, Reply, ScenarioOpened, StructureExported, PalettesJoined, PicturesDrawn, StructuresCut, TagsListed, ValuesFound, VariantBuilt, XboxMade } from "./protocol";

/** Said when the browser kept the module from before the site changed. */
const OLD_MODULE = "this page is part old and part new. Reload the page, then try again.";

const NO_BUILDINGS = "this build of the site cuts no buildings";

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
  h2w_structure_export?(ptr: number, len: number, fromDisc: number): number;
  h2w_variant_build?(filesPtr: number, filesLen: number, variantPtr: number, variantLen: number, typePtr: number, typeLen: number): number;
  h2w_scenario_open(ptr: number, len: number): number;
  h2w_files_read(ptr: number, len: number): number;
  h2w_doc_save(handle: number, pathPtr: number, pathLen: number, patchPtr: number, patchLen: number): number;
  h2w_doc_lay(handle: number, pathPtr: number, pathLen: number, sumPtr: number, sumLen: number, patchPtr: number, patchLen: number): number;
  /** Missing in a module the browser kept from before it was there. */
  h2w_doc_sum?(handle: number, pathPtr: number, pathLen: number): number;
  h2w_doc_patch(handle: number, pathPtr: number, pathLen: number, over: number, textPtr: number, textLen: number, changesPtr: number, changesLen: number): number;
  // A level's buildings (crates/apps/h2-web/src/buildings.rs); absent from a
  // module built without the `buildings` feature.
  h2w_buildings_key?(filesPtr: number, filesLen: number, levelPtr: number, levelLen: number): number;
  h2w_buildings_cut?(filesPtr: number, filesLen: number, levelPtr: number, levelLen: number): number;
  // A level's ready-made structures (crates/apps/h2-web/src/structures.rs);
  // missing in a module the browser kept from before it was there.
  h2w_structures_key?(filesPtr: number, filesLen: number, levelPtr: number, levelLen: number): number;
  h2w_structures_cut?(filesPtr: number, filesLen: number, levelPtr: number, levelLen: number): number;
  // A map of the visitor's own (crates/apps/h2-web/src/map_exports.rs); missing
  // in a module the browser kept from before it was there.
  h2w_map_build?(filesPtr: number, filesLen: number, askPtr: number, askLen: number): number;
  h2w_map_whole?(filesPtr: number, filesLen: number, namePtr: number, nameLen: number): number;
  h2w_try_range?(filesPtr: number, filesLen: number, askPtr: number, askLen: number): number;
  h2w_package_level?(filesPtr: number, filesLen: number, askPtr: number, askLen: number): number;
  h2w_xbox_make?(filesPtr: number, filesLen: number, askPtr: number, askLen: number): number;
  h2w_forge_make?(filesPtr: number, filesLen: number, askPtr: number, askLen: number): number;
  // What tags a map holds (crates/apps/h2-web/src/tag_lists.rs); missing in a
  // module the browser kept from before it was there.
  h2w_tag_list_key?(handle: number, pathPtr: number, pathLen: number): number;
  h2w_tag_list?(handle: number, pathPtr: number, pathLen: number): number;
  // The values of a map that match (crates/apps/h2-web/src/values.rs); as above.
  h2w_values_find?(handle: number, pathPtr: number, pathLen: number, askPtr: number, askLen: number): number;
  // What a map adds to the palettes (crates/apps/h2-web/src/palettes.rs); as above.
  h2w_palettes_key?(handle: number, pathPtr: number, pathLen: number): number;
  h2w_palettes_part?(filesPtr: number, filesLen: number, levelPtr: number, levelLen: number): number;
  h2w_palettes_join?(filesPtr: number, filesLen: number, nonePtr: number, noneLen: number): number;
  // The game's pictures (crates/apps/h2-web/src/pictures.rs); as above.
  h2w_pictures_key?(handle: number, pathPtr: number, pathLen: number): number;
  h2w_pictures_draw?(filesPtr: number, filesLen: number, asksPtr: number, asksLen: number): number;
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

/** Run `job`, an export that takes files and a text, with `list` held while it
 * does. `none` is said when this build has no such export. */
function withDisc(m: Exports, job: Exports["h2w_buildings_cut"], list: DiscFile[], text: string, none: string): unknown {
  if (!job) throw new Error(none);
  const held = list.map(({ name, file, inside }) => ({ name, inside, handle: hold(file) }));
  const enc = new TextEncoder();
  try {
    return callWith(m, ([fp, fl, lp, ll]) => job(fp!, fl!, lp!, ll!), enc.encode(JSON.stringify(held)), enc.encode(text));
  } finally {
    for (const { handle } of held) files.delete(handle);
  }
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
/** The request that runs, for what its job says of itself. */
let asked = 0;

const imports = {
  // The names are H2W in moduleImports.ts, which the build checks.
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
    heard(ptr: number, len: number, done: number, of: number) {
      const doing = new TextDecoder().decode(new Uint8Array(mod!.memory.buffer, ptr, len));
      self.postMessage({ id: asked, heard: { doing, done, of } satisfies Heard } as Reply);
    },
  } satisfies Record<(typeof H2W)[number], unknown>,
};

async function load(url: string): Promise<Exports> {
  if (mod) return mod;
  const res = await fetch(url);
  if (!res.ok) throw new Error(`the Rust module isn't at ${url} (${res.status}); build it with \`bun run wasm\``);
  const module = await WebAssembly.compile(await res.arrayBuffer());
  const instance = await WebAssembly.instantiate(module, withStandIns(module, imports));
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
/** Keep the handle only when the caller can use it. */
function inspectHeld<T>(file: File, inspect: (handle: number) => T): { handle: number; report: T } {
  const handle = hold(file);
  try {
    return { handle, report: inspect(handle) };
  } catch (e) {
    files.delete(handle);
    throw e;
  }
}

function hold(f: File): number {
  const h = next++;
  files.set(h, f);
  return h;
}

self.onmessage = async (ev: MessageEvent<Request>) => {
  const q = ev.data;
  asked = q.id;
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
      case "isoList":
        reply({ ok: inspectHeld(q.file, (h) => call(m, () => m.h2w_iso_list(h))) });
        break;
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
      case "xbe":
        reply({ ok: inspectHeld(q.file, (h) => call(m, (p, n) => m.h2w_inspect_xbe(h, p, n), q.path)) });
        break;
      case "map":
        reply({ ok: inspectHeld(q.file, (h) => call(m, (p, n) => m.h2w_inspect_map(h, p, n), q.path)) });
        break;
      case "hold":
        reply({ ok: hold(q.file) });
        break;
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
      case "structure.export": {
        const write = m.h2w_structure_export;
        if (!write) throw new Error(OLD_MODULE);
        const info = call(m, (p, n) => write(p, n, Number(q.fromDisc)), JSON.stringify(q.files)) as Omit<StructureExported, "blob">;
        try {
          const bytes = new Uint8Array(m.memory.buffer, m.h2w_saved_ptr(), m.h2w_saved_len());
          reply({ ok: { ...info, blob: new Blob([bytes], { type: "model/gltf-binary" }) } satisfies StructureExported });
        } finally {
          m.h2w_saved_free();
        }
        break;
      }
      case "variant.build": {
        const build = m.h2w_variant_build;
        if (!build) throw new Error(OLD_MODULE);
        const enc = new TextEncoder();
        const info = callWith(m, ([fp, fl, vp, vl, tp, tl]) => build(fp!, fl!, vp!, vl!, tp!, tl!), enc.encode(JSON.stringify(q.files)), enc.encode(q.variant), enc.encode(q.gameType)) as Omit<VariantBuilt, "blob">;
        const blob = new Blob([takeSaved(m)], { type: "application/octet-stream" });
        reply({ ok: { ...info, blob } satisfies VariantBuilt });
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
      case "doc.sum": {
        const read = m.h2w_doc_sum;
        if (!read) throw new Error(TWO_VERSIONS);
        const path = new TextEncoder().encode(q.inside ?? "");
        reply({ ok: callWith(m, ([pp, pl]) => read(q.handle, pp!, pl!), path) as DocSummed });
        break;
      }
      case "tags.key": {
        const read = m.h2w_tag_list_key;
        if (!read) throw new Error(OLD_MODULE);
        reply({ ok: call(m, (p, n) => read(q.handle, p, n), q.inside ?? "") });
        break;
      }
      case "tags.list": {
        const read = m.h2w_tag_list;
        if (!read) throw new Error(OLD_MODULE);
        const h = hold(q.file.file);
        try {
          const tags = call(m, (p, n) => read(h, p, n), q.file.inside ?? "") as number;
          const list = takeSaved(m).buffer as ArrayBuffer;
          reply({ ok: { tags, list } satisfies TagsListed }, [list]);
        } finally {
          files.delete(h);
        }
        break;
      }
      case "values.find": {
        const read = m.h2w_values_find;
        if (!read) throw new Error(OLD_MODULE);
        const h = hold(q.file.file);
        const enc = new TextEncoder();
        try {
          reply({ ok: callWith(m, ([pp, pl, ap, al]) => read(h, pp!, pl!, ap!, al!), enc.encode(q.file.inside ?? ""), enc.encode(q.ask)) as ValuesFound });
        } finally {
          files.delete(h);
        }
        break;
      }
      case "palettes.key": {
        const read = m.h2w_palettes_key;
        if (!read) throw new Error(OLD_MODULE);
        reply({ ok: call(m, (p, n) => read(q.handle, p, n), q.inside ?? "") });
        break;
      }
      case "palettes.part": {
        withDisc(m, m.h2w_palettes_part, q.files, q.level, OLD_MODULE);
        const part = takeSaved(m).buffer as ArrayBuffer;
        reply({ ok: part }, [part]);
        break;
      }
      case "palettes.join": {
        const info = withDisc(m, m.h2w_palettes_join, q.parts, "", OLD_MODULE) as Omit<PalettesJoined, "catalogue">;
        const catalogue = takeSaved(m).buffer as ArrayBuffer;
        reply({ ok: { ...info, catalogue } satisfies PalettesJoined }, [catalogue]);
        break;
      }
      case "pictures.key": {
        const read = m.h2w_pictures_key;
        if (!read) throw new Error(OLD_MODULE);
        reply({ ok: call(m, (p, n) => read(q.handle, p, n), q.inside ?? "") });
        break;
      }
      case "pictures.draw": {
        const drawn = withDisc(m, m.h2w_pictures_draw, q.files, JSON.stringify(q.asks), OLD_MODULE) as PicturesDrawn["drawn"];
        const pixels = takeSaved(m).buffer as ArrayBuffer;
        reply({ ok: { drawn, pixels } satisfies PicturesDrawn }, [pixels]);
        break;
      }
      case "buildings.key":
        reply({ ok: withDisc(m, m.h2w_buildings_key, q.files, q.level, NO_BUILDINGS) });
        break;
      case "buildings.cut": {
        const info = withDisc(m, m.h2w_buildings_cut, q.files, q.level, NO_BUILDINGS) as Omit<BuildingsCut, "stock">;
        const stock = takeSaved(m).buffer as ArrayBuffer;
        reply({ ok: { ...info, stock } satisfies BuildingsCut }, [stock]);
        break;
      }
      case "structures.key":
        reply({ ok: withDisc(m, m.h2w_structures_key, q.files, q.level, OLD_MODULE) });
        break;
      case "structures.cut": {
        const info = withDisc(m, m.h2w_structures_cut, q.files, q.level, OLD_MODULE) as Omit<StructuresCut, "bytes">;
        const bytes = takeSaved(m).buffer as ArrayBuffer;
        reply({ ok: { ...info, bytes } satisfies StructuresCut }, [bytes]);
        break;
      }
      case "map.build": {
        const info = withDisc(m, m.h2w_map_build, q.files, q.ask, OLD_MODULE) as Omit<MapBuilt, "bytes">;
        const bytes = takeSaved(m).buffer as ArrayBuffer;
        reply({ ok: { ...info, bytes } satisfies MapBuilt }, [bytes]);
        break;
      }
      case "map.whole":
      case "try.range": {
        if (q.op === "try.range") withDisc(m, m.h2w_try_range, q.files, q.ask, OLD_MODULE);
        else withDisc(m, m.h2w_map_whole, q.files, q.name, OLD_MODULE);
        try {
          reply({ ok: new Blob([new Uint8Array(m.memory.buffer, m.h2w_saved_ptr(), m.h2w_saved_len())]) });
        } finally {
          m.h2w_saved_free();
        }
        break;
      }
      case "package.level": {
        const got = withDisc(m, m.h2w_package_level, q.files, q.ask, OLD_MODULE) as { row: LevelRow; parts: Run[] } | null;
        if (!got) { reply({ ok: null }); break; }
        const own = takeSaved(m);
        const disc = q.files.find((f) => !f.name.startsWith("/data/"))?.file;
        const file = disc && got.parts.length > 0 ? new Blob(pieces(got.parts, disc, own)) : null;
        reply({ ok: { row: got.row, file } satisfies LevelBuilt });
        break;
      }
      case "forge.make": {
        const answer = withDisc(m, m.h2w_forge_make, q.files, q.ask, OLD_MODULE) as ForgeMade["answer"];
        try {
          const file = m.h2w_saved_len() > 0 ? new Blob([new Uint8Array(m.memory.buffer, m.h2w_saved_ptr(), m.h2w_saved_len())]) : null;
          reply({ ok: { answer, file } satisfies ForgeMade });
        } finally {
          m.h2w_saved_free();
        }
        break;
      }
      case "xbox.make": {
        const got = withDisc(m, m.h2w_xbox_make, q.files, q.ask, OLD_MODULE) as { check: unknown; file: boolean; of_disc: boolean };
        try {
          const file = got.file ? new Blob([new Uint8Array(m.memory.buffer, m.h2w_saved_ptr(), m.h2w_saved_len())]) : null;
          reply({ ok: { ...got, file } satisfies XboxMade });
        } finally {
          m.h2w_saved_free();
        }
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

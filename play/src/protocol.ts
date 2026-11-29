// Messages between the page (disc.ts, editor/doc.ts) and the worker (worker.ts).

type Base = { id: number; wasm: string };

export type Request = Base &
  (
    | { op: "iso"; file: File }
    /** A disc image's files, executable and maps still to read. */
    | { op: "isoList"; file: File }
    /** One map inside a disc image opened by isoList. */
    | { op: "isoMap"; handle: number; path: string }
    | { op: "xbe"; file: File; path: string }
    | { op: "map"; file: File; path: string }
    /** Tags of a loose map (`inside` unset) or of the map at `inside` in a disc image. */
    | { op: "tags"; handle: number; inside?: string }
    | { op: "menuAudioSource"; handle: number; iso: boolean; part: "intro" | "loop"; permutation: number }
    | { op: "decodeMenuAudio"; source: Blob }
    | { op: "forget" }
    /** The web editor (docs/editor/web-editor.md): open a map as `tags` names one. */
    | { op: "doc.open"; handle: number; inside?: string }
    /** One of Studio's agent API methods on the open map. */
    | { op: "doc.call"; method: string; params?: unknown }
    /** The open map with its edits, as a Blob. */
    | { op: "doc.save" }
  );

export type Reply = { id: number } & ({ ok: unknown } | { error: string });

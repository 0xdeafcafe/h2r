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
    /** Begin the boot load (boot.ts): the maps as `tags` names them, a
     * folder's font Files, or the disc image whose maps/fonts to read. */
    | { op: "boot.begin"; mainmenu: Held; shared?: Held; single_player_shared?: Held; fonts: File[]; fontsIn?: number }
    /** One unit of the boot load. */
    | { op: "boot.step" }
    | { op: "boot.summary" }
    | { op: "boot.end" }
  );

/** Where the worker holds a map: a loose map's handle, or a disc image's and the map's path in it. */
export type Held = { handle: number; inside?: string };

export type Reply = { id: number } & ({ ok: unknown } | { error: string });

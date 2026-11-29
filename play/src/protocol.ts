// Messages between the page (disc.ts) and the worker (worker.ts).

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
    | { op: "forget" }
  );

export type Reply = { id: number } & ({ ok: unknown } | { error: string });

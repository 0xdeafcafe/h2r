// Messages between the page (disc.ts) and the worker (worker.ts).

type Base = { id: number; wasm: string };

export type Request = Base &
  (
    | { op: "iso"; file: File }
    | { op: "xbe"; file: File; path: string }
    | { op: "map"; file: File; path: string }
    /** Tags of a loose map (`inside` unset) or of the map at `inside` in a disc image. */
    | { op: "tags"; handle: number; inside?: string }
    | { op: "forget" }
  );

export type Reply = { id: number } & ({ ok: unknown } | { error: string });

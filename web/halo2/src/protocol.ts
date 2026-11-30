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
    | { op: "menuAudioSource"; handle: number; iso: boolean; part: "intro" | "loop"; permutation: number }
    | { op: "decodeMenuAudio"; source: Blob }
    | { op: "forget" }
    /** Begin the boot load (boot.ts): the maps as `tags` names them, a
     * folder's font Files, or the disc image whose maps/fonts to read. */
    | { op: "boot.begin"; mainmenu: Held; shared?: Held; single_player_shared?: Held; fonts: File[]; fontsIn?: number }
    /** One unit of the boot load. */
    | { op: "boot.step" }
    | { op: "boot.summary" }
    | { op: "boot.end" }
    /** Open a movie (intro.ts): the file at `inside` of the disc image
     * `handle`, or a loose `file` (a game folder's). Answers MovieInfo. */
    | { op: "movie.open"; handle: number; inside: string }
    | { op: "movie.open"; file: File }
    /** The open movie's next frame (MovieFrame, its buffers transferred), or null at its end. */
    | { op: "movie.next" }
    | { op: "movie.close" }
  );

/** A movie's picture size, rate (`fps_num / fps_den`), frames and sound (0 channels: none). */
export interface MovieInfo {
  width: number;
  height: number;
  fps_num: number;
  fps_den: number;
  frames: number;
  sample_rate: number;
  channels: number;
}

/** One decoded frame: RGBA8 rows top first, and the interleaved i16 sound it carried (maybe none). */
export interface MovieFrame {
  pixels: ArrayBuffer;
  audio: ArrayBuffer | null;
}

/** Where the worker holds a map: a loose map's handle, or a disc image's and the map's path in it. */
export type Held = { handle: number; inside?: string };

export type Reply = { id: number } & ({ ok: unknown } | { error: string });

// Messages between the page (disc.ts, studio/host.ts) and the worker (worker.ts).

type Base = { id: number; wasm: string };

export type Request = Base &
  (
    | { op: "iso"; file: File }
    /** A disc image's files, executable and maps still to read. */
    | { op: "isoList"; file: File }
    /** What a disc image is, by its directory (IsoLayout); the file is not kept. */
    | { op: "isoIdentify"; file: File }
    /** One map inside a disc image opened by isoList. */
    | { op: "isoMap"; handle: number; path: string }
    | { op: "xbe"; file: File; path: string }
    | { op: "map"; file: File; path: string }
    /** Hold a loose file that has no report, a font, for `files.read`; answers its handle. */
    | { op: "hold"; file: File }
    /** Tags of a loose map (`inside` unset) or of the map at `inside` in a disc image. */
    | { op: "tags"; handle: number; inside?: string }
    | { op: "menuAudioSource"; handle: number; iso: boolean; part: "intro" | "loop"; permutation: number }
    | { op: "decodeMenuAudio"; source: Blob }
    | { op: "forget" }
    /** Studio (docs/apps/studio-web/web-editor.md, "How files get in"): load the map
     * `tags` names and answer the byte ranges the load read (`DocOpened`). */
    | { op: "doc.open"; handle: number; inside?: string }
    /** Read a level's scenario document: the map first, then its disc's shared
     * caches; answers the parts of each file the read touched (`ScenarioOpened`). */
    | { op: "scenario.open"; files: LevelFile[] }
    /** The first BSP of the saved map and its shared caches as a GLB. */
    | { op: "structure.export"; files: LevelFile[]; fromDisc: boolean }
    /** The first map of `files`, whole, with a Forge variant built into it
     * for a round of `gameType` (`VariantBuilt`). `variant` is what the
     * variant's file holds. */
    | { op: "variant.build"; files: LevelFile[]; variant: string; gameType: string }
    /** Parts of a level's files that a picture, a model or a sound is made of,
     * read when Studio shows one (`FilesRead`). */
    | { op: "files.read"; files: FileParts[] }
    /** The same map with Studio's changes written into it (`DocSaved`). */
    | { op: "doc.save"; handle: number; inside?: string; patches: ArrayBuffer }
    /** The same map with a patch laid over it that a package keeps of it, as
     * a file of its own called `name` (`DocLaid`). `sha256` is of the map the
     * patch was made for. */
    | { op: "doc.lay"; handle: number; inside?: string; name: string; sha256: string; patch: ArrayBuffer }
    /** Let go of the file `doc.lay` made. */
    | { op: "doc.unlay"; handle: number }
    /** The patch from the same map to itself with a level's changes in it,
     * which a package keeps (`DocPatched`). `over` is the file the changes
     * were made to when `doc.lay` made one. `text` is its description. */
    | { op: "doc.patch"; handle: number; inside?: string; over?: number; text: string; changes: ArrayBuffer }
    /** The same map's SHA-256 (`DocSummed`), by which a map variant names it.
     * The map is read whole. */
    | { op: "doc.sum"; handle: number; inside?: string }
    /** What the buildings of `level` are kept under, a string, by the map
     * they are cut from: the first of `files`. */
    | { op: "buildings.key"; files: DiscFile[]; level: string }
    /** Cut the buildings of `level` out of `files` (`BuildingsCut`). It takes
     * minutes and says how far it is (`Heard`), so it has a worker of its
     * own (side.ts). */
    | { op: "buildings.cut"; files: DiscFile[]; level: string }
    /** What the structures of `level` are kept under, a string, by the map
     * they are cut from: the first of `files`. */
    | { op: "structures.key"; files: DiscFile[]; level: string }
    /** Cut the ready-made structures of `level` out of `files`
     * (`StructuresCut`). It says how far it is (`Heard`) and has a worker of
     * its own (side.ts). */
    | { op: "structures.cut"; files: DiscFile[]; level: string }
    /** Build a map of the visitor's own (`MapBuilt`). `files` are every map of
     * the disc by its name in small letters, and Studio's own files by their
     * path under `/data/`; `ask` is what to build
     * (crates/apps/h2-web/src/made_maps.rs, `Ask`). It says how far it is
     * (`Heard`) and has a worker of its own (side.ts). */
    | { op: "map.build"; files: DiscFile[]; ask: string }
    /** The map of the package `name` whole, a Blob, out of the package's `files`. */
    | { op: "map.whole"; files: DiscFile[]; name: string }
    /** The grid room a tag is tried in, a Blob, over the first of `files`: the
     * level that is open, then the maps of the disc by their names in small
     * letters. `ask` is what it is made for (crates/apps/h2-web/src/map_exports.rs,
     * `TryAsk`). For a worker of its own (side.ts). */
    | { op: "try.range"; files: DiscFile[]; ask: string }
    /** Build a package on one level (`LevelBuilt`), or null when it has nothing
     * for it. `files` are the packages' files by their path under `/data/`, and
     * the maps of the disc by their names in small letters, the level first;
     * `ask` is what to build
     * (crates/apps/h2-web/src/package_build.rs, `Ask`). For a worker of its own
     * (side.ts). */
    | { op: "package.level"; files: DiscFile[]; ask: string }
    /** Make a level for Halo 2 on the original Xbox (`XboxMade`). `files` are
     * as `map.build` takes them; `ask` is what to make
     * (crates/apps/h2-web/src/xbox.rs, `Ask`). It says how far it is (`Heard`)
     * and takes some four times the level in memory, so it has a worker of its
     * own (side.ts). */
    | { op: "xbox.make"; files: DiscFile[]; ask: string }
    /** Do what the game's lobby asks of Forge (`ForgeMade`). `files` are the
     * maps of the disc; `ask` is the lobby's own words
     * (crates/apps/h2-web/src/forge_maps.rs, `Ask`). It says how far it is
     * (`Heard`) and has a worker of its own (forgeMaker.ts). */
    | { op: "forge.make"; files: DiscFile[]; ask: string }
    /** What the list of a map's tags is kept under, a string (crates/apps/h2-web/src/tag_lists.rs, `key`). */
    | { op: "tags.key"; handle: number; inside?: string }
    /** The tags of a map and which of them each names (`TagsListed`), for a
     * worker of its own (side.ts). */
    | { op: "tags.list"; file: DiscFile }
    /** What the part of a map is kept under, a string (crates/tools/level-read/src/palettes.rs, `part_key`). */
    | { op: "palettes.key"; handle: number; inside?: string }
    /** What the map `level`, the first of `files`, adds to the palettes: an
     * ArrayBuffer, transferred. A level takes its while, so it has a worker of
     * its own (side.ts). */
    | { op: "palettes.part"; files: DiscFile[]; level: string }
    /** The palettes' catalogue of `parts`, named in the order the disc has
     * their maps (`PalettesJoined`). */
    | { op: "palettes.join"; parts: DiscFile[] }
    /** What a picture of a map is kept under, a string (crates/apps/h2-web/src/pictures.rs). */
    | { op: "pictures.key"; handle: number; inside?: string }
    /** Pictures of what the first of `files` holds (`PicturesDrawn`), each as
     * Studio asked for it (crates/tools/tag-pictures/src/ask.rs). */
    | { op: "pictures.draw"; files: DiscFile[]; asks: { level: string; asks: unknown[] } }
    /** The values of a map that match `ask` (crates/apps/h2-web/src/values.rs,
     * `Ask`), `ValuesFound`, for a worker of its own (side.ts). */
    | { op: "values.find"; file: DiscFile; ask: string }
    /** Open a movie (intro.ts): the file at `inside` of the disc image
     * `handle`, or a loose `file` (a game folder's). Answers MovieInfo. */
    | { op: "movie.open"; handle: number; inside: string }
    | { op: "movie.open"; file: File }
    /** The open movie's next frame (MovieFrame, its buffers transferred), or null at its end. */
    | { op: "movie.next" }
    | { op: "movie.close" }
  );

/** What `variant.build` answers: the built map and its size. */
export interface VariantBuilt { bytes: number; blob: Blob }
export interface StructureExported { bsp: string; notes: string[]; blob: Blob }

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

/** The answer to a request, or how far its job is while it runs. */
export type Reply = { id: number } & ({ ok: unknown } | { error: string } | { heard: Heard });

/** What a job is at, and how many of how many are done: 0 of 0 while that is
 * not known. */
export interface Heard { doing: string; done: number; of: number }

/** What `doc.open` answers: the map's name, its scenario, its tag count,
 * the bytes held and the map's own size, and the ranges buffer
 * (crates/apps/h2-web/src/ranges.rs, `Ranges::encode`), transferred. */
export interface DocOpened { name: string; scenario: string; tags: number; held: number; map: number; ranges: ArrayBuffer }

/** One file `scenario.open` reads: its name and where the worker holds it. */
export type LevelFile = Held & { name: string };

/** One file handed to a worker that holds none of the disc: a loose map, or
 * the disc image and the map's path in it. */
export interface DiscFile { name: string; file: File; inside?: string }

/** What `buildings.cut` answers: the buildings (building-chunks,
 * `Stock::to_bytes`), transferred, their size and how many there are. */
export interface BuildingsCut { bytes: number; buildings: number; stock: ArrayBuffer }

/** What `structures.cut` answers: how many structures there are, and the files
 * of the pack by their path in it. `bytes` has them one after another,
 * transferred. */
export interface StructuresCut { structures: number; files: { path: string; len: number }[]; bytes: ArrayBuffer }

/** What `map.build` answers: the map's name, what there is to say of it, which
 * of Studio's files are new or changed, and which are gone. `bytes` has the
 * files one after another, transferred. `layer` is the SHA-256 of the package's
 * own map when it is among them. */
export interface MapBuilt { name: string; notes: string[]; files: { path: string; len: number }[]; gone: string[]; layer: string | null; bytes: ArrayBuffer }

/** What a package gives a level, as `package.build` says it
 * (crates/tools/workspace/src/one_level.rs, `LevelRow`). Studio reads the rest. */
export interface LevelRow { map: string; touched: boolean; problems: string[]; took_ms?: number }

/** What `package.level` answers: what there is to say, and the built level,
 * whose bytes are mostly the disc's file's own. A level that does not build has
 * no file. */
export interface LevelBuilt { row: LevelRow; file: Blob | null }

/** What `forge.make` answers: what the lobby or the session hears
 * (crates/apps/h2-web/src/forge_maps.rs, `Answer`), and what was built: a
 * map's files one after another, or a session's map or nav. */
export interface ForgeMade { answer: { kind: string }; file: Blob | null }

/** What `xbox.make` answers: what the original has of the level
 * (crates/tools/workspace/src/xbox.rs, `Check`, which Studio reads), the file,
 * none when something stops it, and whether something built from the visitor's
 * own disc is in it. */
export interface XboxMade { check: unknown; file: Blob | null; of_disc: boolean }

/** What `tags.list` answers: how many tags there are, and the list
 * (crates/apps/h2-web/src/tag_lists.rs, `MapTags::encode`), transferred. */
export interface TagsListed { tags: number; list: ArrayBuffer }

/** What `values.find` answers (crates/tools/tag-document/src/values.rs,
 * `Results::json`), handed on to Studio as it is. */
export interface ValuesFound { hits: unknown[]; truncated: boolean; problems: string[] }

/** What `palettes.join` answers: how many maps it is of, what did not decode,
 * and the catalogue (crates/tools/level-palettes) as JSON, transferred. */
export interface PalettesJoined { maps: number; problems: string[]; catalogue: ArrayBuffer }

/** What `pictures.draw` answers: each asked for, or why there is none, and the
 * pixels of those there are, one after the other, transferred. */
export interface PicturesDrawn { drawn: { id: string; width: number; height: number; why?: string }[]; pixels: ArrayBuffer }

/** What `scenario.open` answers: how much the level holds, the bytes sent,
 * and the files buffer (crates/apps/h2-web/src/scenario.rs, `encode`), transferred. */
export interface ScenarioOpened { placements: number; triangles: number; held: number; files: ArrayBuffer }

/** The runs of one file that `files.read` reads, each an offset and a length. */
export type FileParts = LevelFile & { runs: [number, number][] };

/** What `files.read` answers: the runs' bytes (crates/apps/h2-web/src/on_demand.rs,
 * `read_parts`), transferred. */
export interface FilesRead { files: ArrayBuffer }

/** What `doc.save` answers: the patched map and its size. */
export interface DocSaved { bytes: number; blob: Blob }

/** What `doc.lay` answers: the file, a whole map. */
export interface DocLaid { handle: number; bytes: number }

/** Said when Studio, the page and its Rust module are not of one version: a
 * browser may have kept one of them from before the site changed. */
export const TWO_VERSIONS = "this page is part old and part new. Reload the page, then save again. Reloading loses what isn't saved.";

/** What `doc.sum` answers, in hexadecimal. */
export interface DocSummed { sha256: string }

/** What `doc.patch` answers: the patch, transferred, its size, and the
 * SHA-256 of the map it is for (crates/apps/h2-web/src/scenario.rs, `Patched`). */
export interface DocPatched { sha256: string; bytes: number; patch: ArrayBuffer }

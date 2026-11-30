# h2r in the browser

Status: Partly built. The site reads a disc image or a game folder, browses each map's tags, runs the game's boot load (fonts, the main menu's maps, scenario, level geometry, lightmaps, shaders and bitmaps) over it, then draws the main menu's level geometry on WebGPU ([web-scene.md](../play-web/web-scene.md)); it does not run the game yet: the browser runs our Rust game once it builds for wasm32 ("Playing in the browser").
Code: `web/halo2/src/` (`Home.tsx`, `disc.ts`, `worker.ts`, `remember.ts`, `boot.ts`, `Loading.tsx`, `siteBlobs.ts`, `intro.ts`, `introState.ts`), `web/halo2/scripts/site-blobs.ts` and `crates/live/live-worker/src/siteblob.rs` (the heavy files), `crates/apps/h2-web/src/lib.rs` (the exports), `crates/apps/h2-web/src/report.rs` (the reports), `crates/apps/h2-web/src/boot.rs` (the boot load), `crates/apps/h2-web/src/movie.rs` (the intro movie). Tests: `web/halo2/test/`, `crates/apps/h2-web/src/report.rs` (`mod tests`), `crates/apps/h2-web/src/boot/tests.rs`, `crates/apps/h2-web/src/movie.rs` (`mod tests`; the retail intro's test reads `H2_ISO` or `disc/halo2.iso` and skips without one).
Switch: `H2_PLAY_BASE`, the build's base path ("Base path"). The module's `boot` feature (on by default) holds the boot load, its `movie` feature (on by default) the intro movie.

A static site at live.forbes.red/halo2/, beside the Live web app ("On
live.forbes.red"). The visitor opens their own
disc image or game folder; the project's Rust format crates, built to
WebAssembly, read it in a Web Worker. Disc and folder contents stay on the
visitor’s machine. The room behind the menu loads its own files from `web/halo2/public/room/`.

| Screen | File | What it does |
|---|---|---|
| Home | `web/halo2/src/Home.tsx` | The room is the menu ([web-room.md](web-room.md)): click the Xbox to open your Halo 2 ISO (or drop one on the page), the case or the TV to continue with the disc the page remembers, the PC for the editor. The page's own buttons say the same, with Open a game folder and Forget it. Once a disc is open: Browse tags and Back, and the game comes up on the TV. Back returns to the room. Problems appear below the menu. |
| Report, over Home | `web/halo2/src/DiscReport.tsx` | Disc check results, the XBE's certificate, sections and XDK libraries, each map, and a tag browser |
| Loading, over Home | `web/halo2/src/Loading.tsx`, `loading.css` | Play with `?boot=scene` on the address: the boot load, each stage with its count and what it read last, then the summary of what loaded |
| The main menu's scene, over the page | `web/halo2/src/MenuScene.tsx`, `menuScene.css` | Once the boot load finishes: the main menu's BSP from the disc, drawn on WebGPU with a slow orbit; Esc returns ([web-scene.md](../play-web/web-scene.md)) |
| The lifted game, over the page | `web/halo2/src/LiftedGame.tsx`, `liftedGame.css` | Play, for a disc image: the visitor's `default.xbe` lifted in the tab, stepped on the web runtime and drawn full screen by the native game's renderer on WebGPU, with the worker's log and how far the boot got in a panel over it; without WebGPU it runs undrawn and says so; Esc or Back returns ([web-runtime.md](../../runtime/web-runtime/web-runtime.md), "In the page") |

## The room

The page behind the menu is an Xbox on a TV bench, drawn by
`web/halo2/src/room.ts` ([web-room.md](web-room.md)). The room is the menu, with
the dashboard on its TV; the tray rests open with no disc, and a disc goes in when one is opened. A
[rendered still of the room](../../images/web-room/still-nodisc-wide.webp)
shows while the room loads and stays if WebGL is unavailable, with the menu
as plain buttons over it.

The footer carries the TV sound and Lamp controls, and one line:
insert your own Halo 2 disc to play it in the browser, or download h2r from
GitHub.


## How it works

```mermaid
sequenceDiagram
    participant P as page (disc.ts)
    participant W as worker (worker.ts)
    participant R as h2-web.wasm
    P->>W: File (iso, xbe or map)
    W->>R: h2w_inspect_iso(handle)
    R->>W: read_at(handle, offset, ptr, len)
    W->>W: FileReaderSync on File.slice
    R-->>W: JSON in the result buffer
    W-->>P: report
```

- `web/halo2/src/files.ts` (`pick`) sorts what was picked: one `.iso`/`.xiso`,
  or a folder's executable (the shallowest `default.xbe`, else the
  shallowest `.xbe` of any name), every `.map`, and every file in a folder
  named `fonts` (Halo 2's `maps/fonts/` files have no extension). The
  fonts are listed in the report's `fonts`; a disc image's are not.
- A disc boots to the main menu with a Halo 2 executable, `mainmenu.map`
  and, for a folder, its fonts (`canBoot` in `web/halo2/src/report.ts`).
  `shared.map` and `single_player_shared.map` are for the levels; the
  summary says when they're absent, and their absence doesn't stop a boot.
- Where the browser has the File System Access API (Chromium), the pickers
  are `showOpenFilePicker` and `showDirectoryPicker`, and the handle is
  kept in the site's IndexedDB (`web/halo2/src/remember.ts`). The next visit
  offers "Continue", which asks the browser for read permission again on
  that click; "Clear Continue" drops the handle. Studio at /editor/ reads
  and writes the same entry, so a disc opened in either is the one the
  other continues with. Elsewhere the page uses a plain file input and
  remembers nothing.
- The worker keeps each `File` under a handle. The module's `h2w.read_at`
  import reads through `FileReaderSync`, which only a worker has, so the
  format crates' `Read + Seek` readers work on a 7 GB image a few kilobytes
  at a time (`PageFile` in `lib.rs`).
- Every export writes `{"ok": ...}` or `{"error": "..."}` to one result
  buffer (`h2w_result_ptr`, `h2w_result_len`); the page copies it out before
  the next call.
- No wasm-bindgen: plain imports and exports, so the build needs only the
  `wasm32-unknown-unknown` target.

## Interfaces

| Export | Answers |
|---|---|
| `h2w_inspect_iso(handle)` | `DiscReport`: the XBE, each map, the files that didn't read |
| `h2w_iso_list(handle)` | `IsoListing`: the files, the XBE, and the maps still to read; the page reads each with `h2w_iso_map` to show progress |
| `h2w_iso_map(handle, path)` | `MapReport` for one map inside the image |
| `h2w_inspect_xbe(handle, path)` | `XbeReport` |
| `h2w_inspect_map(handle, path)` | `MapReport`: name, kind, scenario, tag count per group |
| `h2w_menu_music(handle, iso, looping, permutation)` | one original ASF stream, copied from the saved-byte buffer |
| `h2w_map_tags(handle, path)` | every tag's group and name; `path` empty for a loose map, else the map's path in the image |
| `h2w_boot_begin(spec)` | begins the boot load; `spec` is `{"mainmenu", "shared", "single_player_shared", "fonts", "fonts_in"}` (`boot::Spec`): each map `{handle, inside}` as `h2w_map_tags` names one, the shared maps `null` when absent, `fonts` loose font files `{handle, name}`, `fonts_in` a disc image's handle whose `/maps/fonts/` holds them. Answers the stages and what it was given |
| `h2w_boot_step()` | one unit of the boot load: `{stage, index, done, total, detail, finished}` (`boot::Progress`) |
| `h2w_boot_summary()` | what the boot load read (`boot::Summary`) |
| `h2w_boot_end()` | drops the boot load |
| `h2w_doc_open(handle, path)` | Studio's open: `{name, scenario, tags, held, map}`, and the byte ranges the document's load read in the binary buffer (`h2_web::ranges`; [web-editor.md](../studio-web/web-editor.md), "How files get in") |
| `h2w_doc_save(handle, path, patches)` | the map with Studio's patches written into its metadata, in the binary buffer; `{bytes, patches}` |
| `h2w_saved_ptr`, `h2w_saved_len`, `h2w_saved_free` | the binary buffer (`h2w_menu_music`, `h2w_doc_open`, `h2w_doc_save`), until the page copies it |
| `h2w_alloc`, `h2w_free` | memory for a string or byte argument |

Imports, module `h2w`: `read_at(handle, offset, ptr, len) -> copied` and
`file_size(handle)`. Offsets are `f64`, exact below 2^53.

## The boot load

What the game reads from the disc to reach the main menu, run in the
worker over the visitor's files with the game's own readers: `tags` and
`assets` (the loads `native-render/src/load.rs` builds the native world
from) and `font`. The page calls `h2w_boot_step` until `finished`, so each
step is short and `Loading.tsx` shows where it is.

| Stage | One step | Reads |
|---|---|---|
| `fonts` | one font file | `font::Font::parse`, then `validate`: every glyph decoded. `font_table.txt` counts as the table |
| `maps` | one map | `mainmenu.map`, then `shared.map` and `single_player_shared.map` when present: header and tag index. Each map's region becomes its resource selector through `assets::ReaderSource` (the main menu is both `Local` and `MainMenu`) |
| `scenario` | the scenario | the main menu's scenario and globals, and the scenario's (BSP, lightmap) list (`scnr+0x210`) |
| `structure` | one BSP | `tags::structure::StructureRender`, then every cluster's and instanced definition's section: vertices and triangles |
| `lightmaps` | one BSP | `tags::structure::Lightmap`, its first group's buckets |
| `shaders` | one BSP | the BSP's material shaders, and the bitmaps each names |
| `bitmaps` | 4 bitmaps | every `bitm` tag of the main menu, the scene's first: `assets::decode_image` on each image |

- Only `mainmenu.map` is needed: a main menu that does not open ends the
  load with an error. An absent shared map skips its step; a raw pointer
  into it fails as a missing resource. Every other failure is counted in
  the summary's `problems` and the load carries on.
- The summary counts the tags indexed and resolved, fonts and glyphs, BSPs,
  sections, vertices, triangles and instances, lightmaps and buckets,
  shaders, bitmaps and images decoded with their RGBA bytes, and the bytes
  read from the visitor's files (`boot::Counted`).
- Nothing is kept for drawing: each decoded image is counted and
  dropped. When the load finishes, `Home.tsx` opens the main menu's scene,
  whose own module (`crates/apps/play-web`) reads the scene's geometry and
  textures again in a worker of its own and draws them
  ([web-scene.md](../play-web/web-scene.md)).
- `web/halo2/src/boot.ts` (`boot`) drives it from the page: `bootSources` finds
  the maps in the report (`opened.where`) and the fonts (a folder's font
  Files, `Opened.fontFiles`, or the image's own folder), then it steps and
  reports each `BootProgress`. `web/halo2/scripts/wasm.ts` builds the module
  without the `boot` feature when it does not build for wasm32; the worker
  then answers that this build has no boot load.

## The intro movie

Halo 2's own intro, `/bink/intro_60.bik` on the disc (`movie::INTRO`, the
`d:\bink\intro_60.bik` the game's player asks for), plays on the room's TV
while the game comes up ([web-intro.md](web-intro.md)).
A game folder's `bink/intro_60.bik` plays the same way (`introIn` in
`disc.ts`).

- The decoder is `infinitier_bik_decoder` 0.1.0 (Bink v1 video and audio, a
  pure-Rust port of FFmpeg's), licensed GPL-3.0-or-later, as is its
  `infinitier_datasource`; the site's module is built with it on purpose.
  `crates/platform/bink-hle` uses the same version.
- It streams: `h2w_movie_open` reads the file's header and frame index, and
  each `h2w_movie_next` reads one frame's packet through `read_at`
  (`movie::Region` over the file's bytes in the image). The file is never
  read whole.
- `worker.ts` copies each frame's picture and sound out of the module's
  memory once, into buffers of their own, and transfers them to the page
  (`movie.next`); `intro.ts` keeps `INTRO.ahead` frames decoded or on their
  way.
- A module built without the `movie` feature answers that it has no movie
  player; the page then runs as without an intro.

## Building and deploying

The page is the `halo2` entry of the `web/` workspace, which the Live web app
([web-app.md](../../live/web/web-app.md)) shares: one `package.json` and `bun.lock`,
and two separate Vite builds, so the Live app's bundle holds none of
three.js's room, the workers or the wasm, and the page loads none of the
Live app.

| Part | Where |
|---|---|
| The Live app | `web/src/`, `web/index.html`, built by `web/vite.config.ts` into `web/dist/` |
| The page | `web/halo2/` (`src/`, `test/`, `public/`, `scripts/`, `editor/`), built by `web/halo2/vite.config.ts` into `web/dist/halo2/` |
| Shared by both | `web/src/shared/`: `theme.css` (the tokens and the Michroma face), `fonts/Michroma-*`, `H2rMark.tsx` (the brand mark, for the Live app) |

| Step | Command |
|---|---|
| The Rust module | `cd web && bun run wasm` (needs `rustup target add wasm32-unknown-unknown`); writes `web/halo2/public/h2-web.wasm` |
| Dev server | `bun run dev:halo2` in `web/`, http://localhost:5175 |
| Tests | in `web/`: `bun test` (the Live app's suite and the page's, `halo2/test/`), `bun run typecheck` (a project for each, `tsconfig.json` and `halo2/tsconfig.json`); `cargo xtask test -p h2-web` |
| Build | in `web/`: `bun run build` (the Live app into `dist/`, then the page into `dist/halo2/`), or `bun run build:app` and `bun run build:halo2` alone |
| Check | `.github/workflows/pages.yml` builds and tests the page on a push to master or pull request that touches `web/halo2/`, `web/src/shared/`, `h2-web` or the format and asset crates it builds; it deploys nothing |
| Deploy | `.github/workflows/live-deploy.yml` on every Live deploy, at /halo2/ ("On live.forbes.red") |

### Base path

`H2_PLAY_BASE` is Vite's `base` (`web/halo2/vite.config.ts`); a missing
slash at either end is added. A build defaults to `/halo2/`, the path the
Live deploy serves, and the dev server to `/`; the Pages check also builds at
`/`. The build writes to `web/dist/halo2/` whatever the base:

```sh
cd web && H2_PLAY_BASE=/ bun run build:halo2
```

Every URL the page makes goes through `import.meta.env.BASE_URL`: the Basis
transcoder (`room.ts`), the scene module's glue (`MenuScene.tsx`), the
web runtime's glue (`LiftedGame.tsx`), the
Editor entry (`Home.tsx`) and Studio's modules (`studio/main.ts`). The public files a heavy-file rule can pick (the
room's files in `room.ts` and `dashboard.ts`, `h2-web.wasm` in `disc.ts`,
the scene's `play-web_bg.wasm` in `MenuScene.tsx`, Studio's
`studio-web_bg.wasm` in `studio/main.ts`, the lifted game's
`web_runtime_bg.wasm` and `lift_web.wasm` in `LiftedGame.tsx`) go through `siteFile`/`siteUrl` in
`web/halo2/src/siteBlobs.ts`, which adds the base and, on live.forbes.red, swaps
the path for its blob's ("Heavy files").

Vite rewrites the two HTML pages' own links (`index.html`,
`editor/index.html`). It leaves Studio's importmap as it is, so the
importmap's URLs are relative to `editor/` (`../studio/`). Otherwise the
modules' glue finds its `.wasm` beside itself (`import.meta.url`),
whatever the base.

### On live.forbes.red

The Live deploy (`crates/live/live-worker/deploy.sh`, run by
`.github/workflows/live-deploy.yml`) builds `web/halo2/` with base `/halo2/` into
`web/dist/halo2/`, after the Live app's build (`bun run build` in `web/`, two
separate Vite builds, so neither bundle holds the other's code), so the site ships as the Live
Worker's static assets ([live-worker.md](../../live/live-worker/live-worker.md),
"Deploy"). The page is at https://live.forbes.red/halo2/ and Studio at
/halo2/editor/. The workflow
builds the modules first, as the Pages workflow does (`bun run wasm`,
`scripts/play-web.sh`, `scripts/game-web.sh`, `scripts/studio-web.sh`),
each `continue-on-error`; deploy.sh warns about each one `web/halo2/public/`
lacks, drops Pages' `CNAME`, moves the heavy files out to R2 ("Heavy
files"), and leaves out any file still over 25 MiB, the static asset
limit, which would fail the whole deploy.

Cloudflare serves `/halo2/` from the assets, apart from `/halo2/blob/*`,
the one path under it that `run_worker_first` in `wrangler.toml` sends to
the Worker. The assets' rules are in `web/public/_headers`:

| Path | Headers |
|---|---|
| `/halo2/*` | `Cross-Origin-Opener-Policy: same-origin`, `Cross-Origin-Embedder-Policy: require-corp` |
| `/halo2/assets/*` | `Cache-Control: public, max-age=31536000, immutable` (Vite names them by their hash) |
| `/halo2/blob/*` | the Worker's: the same two, `Cross-Origin-Resource-Policy: same-origin`, and a year's `immutable` cache ("Heavy files") |

The page is cross-origin isolated there (`crossOriginIsolated` is true), so
`SharedArrayBuffer` is available; nothing uses it yet. `require-corp` holds
because every file the page, its workers and Studio load is same-origin;
`credentialless` would do as well but Safari lacks it. A cross-origin file
the page loads later needs CORS or a `Cross-Origin-Resource-Policy` header.
The rest of live.forbes.red is not isolated.

Everything else under `/halo2/` keeps the assets' default: the content type
by extension (`application/wasm` for `.wasm`, which streaming compilation
needs; the room's `.glb` carry their KTX2 textures inside, so no `.ktx2` is
served) and revalidation on every load.
The pages are files (`index.html`, `editor/index.html`), reached with or without the trailing slash, so
the page needs no fallback of its own; an unknown path under `/halo2/` gets
the web app's `index.html`, the assets' single-page fallback. The web app's
Games screen links Play in browser to `/halo2/` (`PLAY_URL` in
`web/src/dash/Games.tsx`, `rel="external"` so its router hands the click to
the browser).

### Heavy files

Workers static assets refuse a file over 25 MiB, and the lifter
(`game/lift_web.wasm`) is far over it. So on live.forbes.red the heavy
files live in R2, content-addressed, and the Worker serves them
same-origin; the HTML and the small hashed JS and CSS stay static assets.

The rule (`isSiteBlob` in `web/halo2/src/siteBlobs.ts`, tested in
`web/halo2/test/siteBlobs.test.ts`): a built file is a blob when it is data the
page fetches (`.wasm`, `.glb`, `.ktx2`, `.webp`, `.png`, `.jpg`, `.bin`,
`.mp3`, `.ogg`, `.mp4`), whatever its size, or any other file over 1 MiB that is
not code or markup (`.html`, `.js`, `.css`, `.json`, `.svg`, `.txt`,
`.woff2`, `.map`). These stay static assets whatever they are: Vite's
`assets/` (named by hash and linked from the bundles, the room's stills
among them), `blobs.json`, and the two files whose loaders fetch them by
name and take no URL, `basis/` (three.js's KTX2Loader) and
`studio/imgui-sys-v1.wasm` (the Emscripten provider). A blob over 300 MiB,
what `wrangler r2 object put` takes, fails the deploy.

| Step | Where |
|---|---|
| Split | `web/halo2/scripts/site-blobs.ts`, run by deploy.sh on `web/dist/halo2` after the build: hashes each blob (SHA-256), moves it to `~/.cache/h2-live-worker/site-blobs/<sha256>` (`$H2_WORKER_HOME`) with an `index.tsv`, and writes the manifest `halo2/blobs.json` |
| Upload | deploy.sh, before the deploy: `wrangler r2 object put <bucket>/site/<sha256> --remote` with the content type and `public, max-age=31536000, immutable`, for each blob the live Worker doesn't already serve ([live-worker-deploy.md](../../live/live-worker/live-worker-deploy.md#deploy), step 7) |
| Serve | `GET`/`HEAD /halo2/blob/<sha256>` in the Worker (`crates/live/live-worker/src/siteblob.rs`, `site_blob` in `entry.rs`) |
| Resolve | `siteFile`/`siteUrl` in `web/halo2/src/siteBlobs.ts`; Studio's page does the same inline |

The manifest maps each logical path, relative to the base, to its blob:

```json
{
  "room/room.glb": {
    "sha256": "b7b2002a30b357323d98b984e558e69203ca1182190df2cf2f5ce09d994afd1b",
    "size": 3803600,
    "type": "model/gltf-binary"
  }
}
```

The page fetches `<base>blobs.json` once (revalidated on every load, like
any asset outside `assets/`) and asks for `<base>blob/<sha256>` in place of
each path it names. Without a manifest (the dev server, the Pages check
build), or for a path it doesn't name, the page uses the plain path. The
lifted game passes the lifter's hash to the game worker, which names the
browser's lift cache entry with it instead of hashing the lifter's bytes
([web-runtime.md](../../runtime/web-runtime/web-runtime.md), `liftCache.ts`); the name is the same
either way.

The route answers one hash, 64 lowercase hex digits, and never lists:
anything else under `/halo2/blob/` is a 404, as is a hash the bucket
lacks. It streams the object with its stored content type and
`Content-Length`, `Cache-Control: public, max-age=31536000, immutable`, the
hash as a strong `ETag` (an `If-None-Match` naming it is a 304 without a
read), one `bytes=` range (206, or 416 past the end), and
`Cross-Origin-Resource-Policy: same-origin` with `/halo2/`'s COOP and COEP.
A new build of a module is a new hash, so nothing is replaced in place and
nothing needs purging. The objects are under `site/` in the environment's
`BLOBS` bucket, a prefix none of the server's blobs use.

## Playing in the browser

```mermaid
flowchart LR
    disc[visitor's disc] --> fmt[formats + assets: maps, tags]
    fmt --> world["sim-world + sim-* systems"]
    pkg[content packages] --> ui[ui_kit screens]
    world --> ex[scene-extract] --> fs[FrameScene]
    ui --> fs
    fs --> nr[native-render on wgpu: WebGPU] --> canvas[OffscreenCanvas]
    world --> snd[audio: Web Audio]
    pad[Gamepad API] --> input[input: TickInput] --> world
```

The browser runs our own game, built to `wasm32-unknown-unknown`, over the
visitor's disc. No guest code runs: the lifted remainder is ported, replaced
or deleted until no lifter is left
([lifted-to-rust-map.md](../../rewrites/sim-bridge/lifted-to-rust-map.md), slice Z), and the
site ships the World-based game and reads only the disc's data.

| Piece | Crates | On the web |
|---|---|---|
| Disc and tags | `xiso`, `map`, `tags`, `assets` | read through the worker's `read_at`, as the reports are (`PageFile`) |
| Simulation | `sim-world`, `sim-core` and the `sim-*` stores and systems | one tick per frame callback, on one thread |
| Menus | `ui_kit` in `crates/extensions/game` running screens from content packages | slice U of the map: lobby, settings and pause screens as data, the HUD from `hud-kit-core` |
| Frame | `scene-extract`, `frame-scene` | `scene-extract` joins once its sources are guest-free (slice R) |
| Graphics | `native-render`, `gfx` on wgpu | WebGPU in the worker, drawing to an OffscreenCanvas. The first step is `play-web`'s own small renderer of the main menu's BSP ([web-scene.md](../play-web/web-scene.md)): `native-render` depends on `scene-extract` and so on guest offsets, which do not build for wasm32 |
| Host | `crates/platform/audio`, `crates/platform/input` | Web Audio for the mixer, the Gamepad API for `TickInput`, saves in OPFS |
| Threads | none | the game runs in one worker; live.forbes.red/halo2/ is cross-origin isolated ("On live.forbes.red"), so SharedArrayBuffer is there for threads later |

[wasm32-port.md](../../runtime/web-runtime/wasm32-port.md) is the work list: what stops each crate's
wasm32 build and the fix. The Pages workflow checks the crates that build
for wasm32 already, so they stay clean.

The lifter has a WebAssembly backend ([wasm-tier.md](../../recompiler/wasmgen/wasm-tier.md)):
the page can lift the visitor's XBE into one module and run it against the
runtime's wasm32 port. Lifted code is made in the browser from their disc
and never served.

The editor at live.forbes.red/halo2/editor/ is Studio's own `web` build, a module of
its own (`crates/apps/studio-web`). It opens the disc through this site's
picker, the remembered disc and this worker: the worker reads the disc and
hands Studio the bytes a map's document needs (`doc.open`), and writes the
patched copy from the disc (`doc.save`). See [web-editor.md](../studio-web/web-editor.md).

## Not verified

- The wasm module has not been built here: `cargo build -p h2-web --target wasm32-unknown-unknown`, with the `boot` feature and without. What the `movie` feature adds to its size is unmeasured.
- The intro movie has decoded only on the host (`movie.rs`, its first 30 frames of the retail disc's intro); in a browser its decode rate, whether its first frame beats `INTRO.firstFrame`, and the sound's sync are unchecked.
- No retail disc has been opened in a browser, and the boot load has run only over built maps (`boot/tests.rs`): its counts on a retail main menu, and how long each step takes, are unmeasured.
- live.forbes.red/halo2/ has not been deployed: the `_headers` rules (that `/halo2/*` matches `/halo2/` itself, that the headers reach the workers' scripts), the content types of `.wasm` and `.glb`, `crossOriginIsolated` in the page, and which modules fit under 25 MiB are unchecked.
- Firefox and Safari: `webkitdirectory` folder picking and `FileReaderSync` are expected to work; untested.

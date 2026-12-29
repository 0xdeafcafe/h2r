# h2r in the browser

Status: Partly built. The site reads a disc image or a game folder, browses each map's tags, and Play runs the lifted game, which has loaded levels in a browser; no full match there is recorded. Our Rust game does not run in the browser: it does not build for wasm32 ("Playing in the browser").
Code: `web/src/halo2/` (`Home.tsx`, `disc.ts`, `worker.ts`, `browserDisc.ts`, `remember.ts`, `folderImage.ts`, `discCopyWorker.ts`, `bootMark.ts`, `bootFlow.ts`, `siteBlobs.ts`, `intro.ts`, `introState.ts`, `gameLive.ts`), `web/scripts/halo2/site-blobs.ts` and `crates/live/live-worker/src/siteblob.rs` (the heavy files), `crates/apps/h2-web/src/lib.rs` (the exports), `crates/apps/h2-web/src/report.rs` (the reports), `crates/apps/h2-web/src/boot.rs` (the boot load), `crates/apps/h2-web/src/movie.rs` (the intro movie). Tests: `web/test/halo2/` (`gameLive.test.ts` for Xbox Live, `bootMark.test.ts` and `bootFlow.test.ts` for a disc that broke), `crates/apps/h2-web/src/report.rs` (`mod tests`), `crates/apps/h2-web/src/boot/tests.rs`, `crates/apps/h2-web/src/movie.rs` (`mod tests`; the retail intro's test reads `H2_ISO` or `disc/halo2.iso` and skips without one).
Switch: the module's `boot` feature (on by default) holds the boot load, its `movie` feature (on by default) the intro movie.

A route of the Live web app at live.forbes.red/halo2/ ("Building and
deploying", "On live.forbes.red"). The visitor opens their own
disc image or game folder; the project's Rust format crates, built to
WebAssembly, read it in a Web Worker. Disc and folder contents stay on the
visitor’s machine. The room behind the menu loads its own files from `web/public/halo2/room/`.

| Screen | File | What it does |
|---|---|---|
| Home | `web/src/halo2/Home.tsx` | The room is the menu ([web-room.md](web-room.md)). Open an image or game folder from the footer, or drop it on the room. The Xbox opens an image, the case continues with the available disc, and the PC opens Studio. Disc settings manages the shared source. Once a disc is open: Browse tags and Back, and the game comes up on the TV. Back returns to the room. Problems appear below the menu. |
| Report, over Home | `web/src/halo2/DiscReport.tsx` | Disc check results, the XBE's certificate, sections and XDK libraries, each map, and a tag browser |
| The lifted game, over the page | `web/src/halo2/LiftedGame.tsx`, `liftedGame.css` | Play, from an image or game folder. The visitor's `default.xbe` lifted in the tab, stepped on the web runtime and drawn full screen by the native game's renderer on WebGPU. The worker's log goes to the console as `[halo2] …` (failures with `console.error`), a failure to the room's TellUser (`onError`) and, without WebGPU, a notice on the room's hint line (`onNote`: the game runs undrawn); the room's Esc or Back returns ([web-runtime.md](../web-runtime/web-runtime.md), "In the page") |

## The room

The page behind the menu is an Xbox on a TV bench, drawn by
`web/src/halo2/room.ts` ([web-room.md](web-room.md)). The room is the menu, with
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

- The reader lists the maps and fonts from an ISO or a composed game folder.
  Loose maps and fonts can also be inspected. Play requires a Halo 2
  executable and `mainmenu.map` (`canBoot` in `web/src/halo2/report.ts`).
  The disc report also lists missing shared maps, which the levels use.
- The worker keeps each `File` under a handle. The module's `h2w.read_at`
  import reads through `FileReaderSync`, which only a worker has, so the
  format crates' `Read + Seek` readers work on a 7 GB image a few kilobytes
  at a time (`PageFile` in `lib.rs`).
- Every export writes `{"ok": ...}` or `{"error": "..."}` to one result
  buffer (`h2w_result_ptr`, `h2w_result_len`); the page copies it out before
  the next call.
- No wasm-bindgen: plain imports and exports, so the build needs only the
  `wasm32-unknown-unknown` target.

## The shared disc

**Open disc image** and **Open game folder** are beside each other in the
room. Drop either onto the page. Studio uses the same source
([web-editor.md](../studio-web/web-editor.md)).

- In Chrome and Edge, a picker or a drop that provides a handle remembers
  a read-only place in the site's IndexedDB (`h2r`, store `disc`, key
  `last`). **Disc settings** shows the name and whether it is a file or
  folder, with **Change** and **Forget**. It offers **Always load the ISO
  from this file**, **Always load the ISO from this directory** and
  **Always load the files from this directory**. The browser supplies the
  place's name. **Forget** clears the handle.
- The place is read afresh whenever it opens. An ISO directory is checked
  by title ID; if it holds several Halo 2 images, choose one and the page
  keeps its relative path. A place that has moved, been renamed or lost
  its drive stays in the settings with **Try again** and **Choose another
  place**.
- `browserDisc.ts` uses an allowed place on disk first, then a completed
  browser copy, then a disc image lent by an open game or Studio tab of
  this origin. The tab request ends after 250 ms without an answer. If
  read permission is needed, **Load <name>** asks on a click. Choose
  **Allow on every visit** in the browser's permission box when it is
  offered. The play address starts an available disc unless its boot
  mark blocks it. The living room offers it through **Continue**.
- Safari and Firefox use plain file and folder inputs or a drop. **Keep a
  copy in this browser** is the main way to reuse a disc after closing the
  tab. In browsers with lasting handles it is a secondary action in
  **Disc settings**. The button shows the disc's size.
- Copying starts on the button press. `discCopy.ts` checks the space
  reported by the browser and requests persistent storage. The origin
  uses a browser lock to serialise changes by different tabs. The worker
  (`discCopyWorker.ts`) streams pieces to the origin private file system
  (OPFS), reports progress and handles **Cancel**. The shared IndexedDB
  record is written after the worker flushes and closes the file.
  A partial or interrupted copy cannot open. **Remove it from this
  browser** shows the space it frees. If a tab is reading the copy,
  reopen the original to carry on after removing it.

All disc reads, tab hand-overs and copies stay in the browser. The game
and Studio make no network request with the disc's name or contents.

## A game folder

The folder picker and drop read a fresh list (`gameFolder.ts`),
skipping dot names and stopping at 10,000 files and folders or 32 levels.
The shallowest directory with `default.xbe` and `maps/` is the game root.
It retains the original paths for every file under that root, including
fonts, movies and media. Names are matched without regard to case.

`folderImage.ts` builds an XDVDFS descriptor and directory tables and
composes a virtual image from the original File objects and sector
padding. The game and Studio read it with the same worker and runtime
interfaces as a disc image. No extra image is written to storage unless
you ask for a browser copy. If `default.xbe`, `mainmenu.map`,
`shared.map` or the fonts are missing, the game names what it needs.
Missing movies are reported but do not prevent play. Studio can still
open a folder of loose maps for inspection.

## A disc collection

**Open a disc collection** takes a folder like the checkout's `disc/`,
with Halo 2 and other games beside it. `discFolder.ts` (`sortFolder`)
sorts it as the native installer sorts `disc/`
(`crates/apps/ark-install/src/discovery.rs`), by content, never by name:

| Found | Told by | In the browser |
|---|---|---|
| Halo 2 | an image whose `default.xbe` is title `4D530064`, else a game folder (`default.xbe`, `mainmenu.map`) | boots |
| Map Pack, Halo 1, Halo 3 | the worker's `isoIdentify` (`h2-web`'s `iso_identify`: the Map Pack layout, title `4D530004`, a `default.xex`) | the disc's slot ("Other discs" in [web-content.md](../web-runtime/web-content.md)) |
| Halo PC and Custom Edition levels (`h1pc/`, `h1pcce/`) | `daeh` version 7 or `0x261` heads, their `bitmaps`/`sounds`/`loc` beside them | the Halo 1 import's Custom Edition folders (`h2rt_source_file`) |
| Halo 2 Xbox maps (`h2x/`), Halo 2 Vista maps (`h2pc/`), loose Halo 3 maps (`h3x/`) | `daeh` 8 with the retail build, `daeh` 8 with another, `head` 11 | listed with why they are not imported |

Before Halo 2 boots the menu offers what it found: a row a thing, ✓ to
import and ○ to skip, the ones the browser can't take shown with why, then
**Import n and play**, **Play Halo 2 only** and **Back**. Each import is then
a step on the CD player ([web-room-install.md](web-room-install.md)). The
remembered folder's Continue takes what was picked last time without asking
(`localStorage` `h2r-folder-picks:<name>`); picking the folder again asks again.

## A disc that broke

A remembered disc whose boot broke is never started by itself again
(`web/src/halo2/bootMark.ts`, kept on the IndexedDB record by
`remember.ts`'s `mark`; `Home.tsx` drives it).

- A boot mark follows the disc identity across the remembered place,
  private copy and tab hand-over. For an image the identity is the name,
  size and modification time (`sameDisc`). Studio opens a disc regardless
  of the game's boot mark.
- A boot starts as unfinished (`started`). It breaks on the read failing,
  on the worker's error, or on the machine ending other than by a quit
  (`LiftedGame`'s `onError`), before its first picture or after it
  (`broke`, the error's first line, at most `REASON_MAX` characters).
- It counts as fine `FINE_SECONDS` (20) after its first picture, past the
  intro into the main menu where a disc that breaks at the start has
  broken already, or on a quit to the dashboard (`fine`): the mark goes.
- Back before either leaves no mark of its own; a break from before stands
  (`abandoned`). A reload, a closed tab or a dead tab leaves the boot
  unfinished, which counts as broken ("It didn't finish starting").
- With a mark, the game's address lands in the room, awake, and the room's
  line says "The last boot of <name> failed: <reason>. It won't start by
  itself until you try it again." The page's list offers "Try <name>
  anyway" in place of "Continue with <name>". The game case starts it
  on a click. The failure itself says "Halo 2 failed to
  start." (or "Halo 2 failed." after its picture) and "<name> won't start
  by itself next time", and the TV's TellUser ends "It won't start by
  itself next time."
- "Try <name> anyway" boots with no launch show (`web/src/halo2/bootFlow.ts`
  `introWanted`, `launches`): no intro movie and no launcher's black; the
  CD player's install stays on the TV until the game's picture, so a boot
  that breaks again shows its failure at once.
- Any failure (the read, the runtime refusing the boot, a trap, the
  machine ending, the worker's error) is left the way Escape leaves it:
  OK on the TellUser, B, Escape, Backspace, a click or a tap off the
  page's buttons go Back to the room (`failureLeaves`, `Home.tsx`
  `answered`, `introPoint`), where the list offers "Try <name> anyway".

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
| `h2w_tag_list_key(handle, path)` | what the list below is kept under: the layouts' version, the map's size and the SHA-256 of its header |
| `h2w_tag_list(handle, path)` | how many named tags the map holds, and the list of them with the tags each names in the binary buffer (`h2_web::tag_lists`; [web-editor.md](../studio-web/web-editor.md), "Every map's tags at once") |
| `h2w_boot_begin(spec)` | begins the boot load; `spec` is `{"mainmenu", "shared", "single_player_shared", "fonts", "fonts_in"}` (`boot::Spec`): each map `{handle, inside}` as `h2w_map_tags` names one, the shared maps `null` when absent, `fonts` loose font files `{handle, name}`, `fonts_in` a disc image's handle whose `/maps/fonts/` holds them. Answers the stages and what it was given |
| `h2w_boot_step()` | one unit of the boot load: `{stage, index, done, total, detail, finished}` (`boot::Progress`) |
| `h2w_boot_summary()` | what the boot load read (`boot::Summary`) |
| `h2w_boot_end()` | drops the boot load |
| `h2w_doc_open(handle, path)` | Studio's open: `{name, scenario, tags, held, map}`, and the byte ranges the document's load read in the binary buffer (`h2_web::ranges`; [web-editor.md](../studio-web/web-editor.md), "How files get in") |
| `h2w_doc_save(handle, path, patches)` | the map with Studio's changes written into it (a level's, `scenario::save_carried`, or the tag document's, `ranges::encode_patches`), in the binary buffer; `{bytes}` |
| `h2w_saved_ptr`, `h2w_saved_len`, `h2w_saved_free` | the binary buffer (`h2w_menu_music`, `h2w_tag_list`, `h2w_doc_open`, `h2w_doc_save`), until the page copies it |
| `h2w_alloc`, `h2w_free` | memory for a string or byte argument |

Imports, module `h2w`: `read_at(handle, offset, ptr, len) -> copied` and
`file_size(handle)`. Offsets are `f64`, exact below 2^53.

## The boot load

What the game reads from the disc to reach the main menu, run in the
worker over the visitor's files with the game's own readers: `tags` and
`assets` (the loads `native-render/src/load.rs` builds the native world
from) and `font`. A caller steps `h2w_boot_step` until `finished`, so each
step is short. The site's worker has no boot operations and no page drives
it: Play runs the lifted game.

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
  dropped. Nothing in the page draws them: Play runs the lifted game.
- `web/scripts/halo2/wasm.ts` builds the module without the `boot` feature
  when it does not build for wasm32.

## The intro movie

Halo 2's own intro, `/bink/intro_60.bik` on the disc (`movie::INTRO`, the
`d:\bink\intro_60.bik` the game's player asks for), plays on the room's TV
once the game's code is done and it boots ([web-intro.md](web-intro.md)).
A game's folder image carries `bink/intro_60.bik` at the same path.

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

The page is a route of the Live web app ([web-app.md](../../live/web/web-app.md)):
one Vite app in `web/`, one `package.json`, `bun.lock` and `tsconfig.json`.
The room is at `/couch`, and at `/sofa` too (`ROOMS` in
`web/src/routes.ts`); the address keeps the name the visitor used. Both
are one lazy route (`web/src/index.tsx`), so the page's code, three.js, the
room and the workers are a chunk of their own that loads only when the
route opens; the Live app's first bundle holds none of it.

| Address | What it shows (`roomOf`) |
|---|---|
| `/couch`, `/sofa` | the room |
| `/couch/halo2`, `/sofa/halo2` | Halo 2 coming up and playing on the TV; a reload, or the browser's Forward back to it, lands at the TV with a readable disc on its CD player. The room offers **Load <name>** when a click is needed, or **Try <name> anyway** after a failed boot ("A disc that broke"; `atGamePath` in `Home.tsx`) |
| `/ick` | Studio, a page of its own (`STUDIO_PAGE`) |
| `/couch/halo2/edit`, `/sofa/halo2/edit`, `/halo2/editor`, `/ick/` | a 301 to `/ick` from the servers (`page_meta::moved`); on the dev server the app sends them on |
| `/halo2` | an old link: the room (`movedPlayPath`) |

A link from the rest of the app into the room goes through the TV
([web-room.md](web-room.md#into-the-room-from-the-dashboard)).

| Part | Where |
|---|---|
| The page | `web/src/halo2/` (`Page.tsx` is the route: the page's title, description and icon while it is open, and its box), `web/test/halo2/`, `web/scripts/halo2/` |
| Its public files | `web/public/halo2/`, served at `/halo2/` (`PLAY_ROOT`: the room, the licences, the icon, and the modules the build steps write) |
| Studio's page | `web/ick.html`, the app's second Vite input, at `/ick` |
| Shared with the Live app | `web/src/shared/`: `theme.css` (the tokens and the Michroma face), `fonts/Michroma-*` |
| The build | `web/vite.config.ts` into `web/dist/` (the page's public files into `web/dist/halo2/`) |

The page fills the window over the Live app's own layer (the veil and its
notices, `web/src/dash/Veil.tsx`); the browser's colour on the route is
`PLAY_THEME` (`web/src/brand.ts`, `web/src/themeColor.ts`).

Its styles load with its chunk and stay out of the Live app once it has
been opened: every rule in `styles.css` sits under the page's box, `.h2p`,
at the specificity it would have alone (`:where(.h2p)`), with its keyframes
under an `h2p-` prefix, and the other stylesheets' classes all carry their
own prefix (`boot-`, `lifted-game-`, `menu-scene-`).

The page follows its address (`Page.tsx`, `Home.tsx`): playing pushes
`<room>/halo2` over the room (`play`), and the browser's Back out of it
brings the room back, as the game's own Back does. The web app's Games
screen links Play in browser to `/couch` (`PLAY_URL` in
`web/src/dash/Games.tsx`), an in-app link.

| Step | Command |
|---|---|
| The Rust module | `cd web && bun run wasm` (needs `rustup target add wasm32-unknown-unknown`); writes `web/public/halo2/h2-web.wasm`, and fails if the module asks the page for what the worker doesn't give (`web/src/halo2/moduleImports.ts`) |
| Dev server | `bun run dev` in `web/` (the mock and Vite), http://localhost:5174/couch; the game there answers `h2 agent` ([agent-api.md](../../extensions/agent/agent-api.md#the-browser-game)) |
| Tests | in `web/`: `bun test` (the whole suite; `bun test ./test/halo2` for the page's), `bun run typecheck`; `cargo xtask test -p h2-web` |
| Build | in `web/`: `bun run build`, the app into `dist/` |
| Check | `.github/workflows/pages.yml` tests the page, fails on a type error in its files, and builds the app on a push to master or pull request that touches the page's folders, the route, `web/src/shared/`, the build, `h2-web` or the format and asset crates it builds; it deploys nothing |
| Deploy | `.github/workflows/live-deploy.yml` on every Live deploy, at /couch ("On live.forbes.red") |

### Base path

The page's public files are served under the route's own path, `/halo2/`.
`BASE` and `publicPath` in `web/src/halo2/siteBlobs.ts` are the one place
that says so (from `PLAY_ROOT`): the Basis transcoder (`room.ts`), the
web runtime's glue
(`LiftedGame.tsx`), the Editor entry (`Home.tsx`) and Studio's modules
(`studio/main.ts`) go through `publicPath`. The public files a heavy-file
rule can pick (the room's files in `room.ts` and `dashboard.ts`,
`h2-web.wasm` in `disc.ts`, Studio's `studio-web_bg.wasm` in `studio/main.ts`, the
lifted game's `web_runtime_bg.wasm` and `lift_web.wasm` in
`LiftedGame.tsx`) go through `siteFile`/`siteUrl`, which add the base and,
on live.forbes.red, swap the path for its blob's ("Heavy files").

Vite rewrites the two HTML pages' own links (`web/index.html`,
`web/ick.html`). It leaves Studio's importmap as it is,
so the importmap names the public files' path itself (`/halo2/studio/`). Otherwise
the modules' glue finds its `.wasm` beside itself (`import.meta.url`).

### On live.forbes.red

The Live deploy (`crates/live/live-worker/deploy.sh`, run by
`.github/workflows/live-deploy.yml`) builds the web app (`bun run build` in
`web/`), so the page ships with it as the Live Worker's static assets
([live-worker.md](../../live/live-worker/live-worker.md), "Deploy"). The
room is at https://live.forbes.red/couch and Studio at https://live.forbes.red/ick.

Live uses the complete `web-modules` artifact from the same commit's
successful Pages job on master. Without it, three parallel jobs build
the modules with `bun run wasm`, `scripts/game-web.sh` and
`scripts/studio-web.sh`. The deploy job fetches the files into `web/public/halo2/`
([live-worker-deploy.md](../../live/live-worker/live-worker-deploy.md#deploy-from-ci));
deploy.sh warns about
each one `web/public/halo2/` lacks, moves the heavy files out of
`web/dist/halo2/` to R2 ("Heavy files"), and leaves out any file still over
25 MiB, the static asset limit, which would fail the whole deploy.

`/halo2/` and any path under it that is not a file get the web app's
`index.html` (the assets' single-page fallback), and the app's router opens
the page. The page's public files (`editor/index.html`, `blobs.json`,
`basis/`, the licences) are static assets; `/halo2/blob/*` is the one path
under it that `run_worker_first` in `wrangler.toml` sends to the Worker,
which sets its own `Cross-Origin-Resource-Policy: same-origin` and a
year's `immutable` cache ("Heavy files"). The page's code and styles are
in the app's `assets/`, which `web/public/_headers` keeps a year. Everything
else under `/halo2/` keeps the assets' default: the content type by
extension (`application/wasm` for `.wasm`, which streaming compilation
needs; the room's `.glb` carry their KTX2 textures inside, so no `.ktx2` is
served) and revalidation on every load.

The page is not cross-origin isolated: nothing in it, the web runtime or
`h2-web` uses `SharedArrayBuffer`, Atomics or threads, and isolation would
have to cover the whole app, which embeds other origins' art.

### Heavy files

Workers static assets refuse a file over 25 MiB, and the lifter
(`game/lift_web.wasm`) is far over it. So on live.forbes.red the heavy
files live in R2, content-addressed, and the Worker serves them
same-origin; the HTML and the small hashed JS and CSS stay static assets.

The rule (`isSiteBlob` in `web/src/halo2/siteBlobs.ts`, tested in
`web/test/halo2/siteBlobs.test.ts`): a built file is a blob when it is data the
page fetches (`.wasm`, `.glb`, `.ktx2`, `.webp`, `.png`, `.jpg`, `.bin`,
`.mp3`, `.ogg`, `.mp4`), whatever its size, or any other file over 1 MiB that is
not code or markup (`.html`, `.js`, `.css`, `.json`, `.svg`, `.txt`,
`.woff2`, `.map`). These stay static assets whatever they are: Vite's
`assets/` (named by hash and linked from the bundles, the room's stills
among them; the app's build writes them to its own `assets/`, outside
`dist/halo2/`), `blobs.json`, and the two files whose loaders fetch them by
name and take no URL, `basis/` (three.js's KTX2Loader) and
`studio/imgui-sys-v1.wasm` (the Emscripten provider). A blob over 300 MiB,
what `wrangler r2 object put` takes, fails the deploy.

| Step | Where |
|---|---|
| Split | `web/scripts/halo2/site-blobs.ts`, run by deploy.sh on `web/dist/halo2` after the build: hashes each blob (SHA-256), moves it to `~/.cache/h2-live-worker/site-blobs/<sha256>` (`$H2_WORKER_HOME`) with an `index.tsv`, and writes the manifest `halo2/blobs.json` |
| Upload | deploy.sh, before the deploy: `wrangler r2 object put <bucket>/site/<sha256> --remote` with the content type and `public, max-age=31536000, immutable`, for each blob the live Worker doesn't already serve ([live-worker-deploy.md](../../live/live-worker/live-worker-deploy.md#deploy), step 7) |
| Prune | deploy.sh, after the health check: deletes `site/<sha256>` blobs that none of the last 5 deploys' lists (`site/deploys/<git sha>.tsv`) name ([live-worker-deploy.md](../../live/live-worker/live-worker-deploy.md#pruning)) |
| Serve | `GET`/`HEAD /halo2/blob/<sha256>` in the Worker (`crates/live/live-worker/src/siteblob.rs`, `site_blob` in `entry.rs`) |
| Resolve | `siteFile`/`siteUrl` in `web/src/halo2/siteBlobs.ts`; Studio's page does the same inline |

The manifest maps each logical path, relative to `/halo2/`, to its blob:

```json
{
  "room/room.glb": {
    "sha256": "b7b2002a30b357323d98b984e558e69203ca1182190df2cf2f5ce09d994afd1b",
    "size": 3803600,
    "type": "model/gltf-binary"
  }
}
```

The page fetches `/halo2/blobs.json` once (revalidated on every load, like
any asset outside `assets/`) and asks for `/halo2/blob/<sha256>` in place of
each path it names. Without a manifest (the dev server, a build that was not split), or for a path it doesn't name, the page uses the plain path. The
lifted game passes the lifter's hash to the game worker, which names the
browser's lift cache entry with it instead of hashing the lifter's bytes
([web-runtime.md](../web-runtime/web-runtime.md), `liftCache.ts`); the name is the same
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
([lifted-to-rust-map.md](../../engine/sim-bridge/lifted-to-rust-map.md), slice Z), and the
site ships the World-based game and reads only the disc's data.

| Piece | Crates | On the web |
|---|---|---|
| Disc and tags | `xiso`, `map`, `tags`, `assets` | read through the worker's `read_at`, as the reports are (`PageFile`) |
| Simulation | `sim-world`, `sim-core` and the `sim-*` stores and systems | one tick per frame callback, on one thread |
| Menus | `ui_kit` in `crates/extensions/game` running screens from content packages | slice U of the map: lobby, settings and pause screens as data, the HUD from `hud-kit-core` |
| Frame | `scene-extract`, `frame-scene` | `scene-extract` joins once its sources are guest-free (slice R) |
| Graphics | `native-render`, `gfx` on wgpu | WebGPU in the worker, drawing to an OffscreenCanvas. `native-render` depends on `scene-extract` and so on guest offsets, which do not build for wasm32 |
| Host | `crates/platform/audio`, `crates/platform/input` | Web Audio for the mixer, the Gamepad API for `TickInput`, saves in OPFS |
| Threads | none | the game runs in one worker; threads would need SharedArrayBuffer, and with it cross-origin isolation for the whole web app, which the page does not have ("On live.forbes.red") |

[wasm32-port.md](../web-runtime/wasm32-port.md) is the work list: what stops each crate's
wasm32 build and the fix. The Pages workflow checks the crates that build
for wasm32 already, so they stay clean.

The lifter has a WebAssembly backend ([wasm-tier.md](../../recompiler/wasmgen/wasm-tier.md)):
the page can lift the visitor's XBE into one module and run it against the
runtime's wasm32 port. Lifted code is made in the browser from their disc
and never served.

The editor at live.forbes.red/ick is Studio's own `web` build, a module of
its own (`crates/apps/studio-web`). It opens the disc through this site's
picker, the remembered disc and this worker: the worker reads the disc and
hands Studio the bytes a map's document needs (`doc.open`), and writes the
patched copy from the disc (`doc.save`). See [web-editor.md](../studio-web/web-editor.md).

### Xbox Live

The game in the browser starts on Xbox Live, as `h2 play --live` does
natively: on the page's own Live server (its origin: live.forbes.red, or the
dev server, which proxies `/v1` and the well-known to the mock or, with
`bun run dev --live`, to live.forbes.red), signed in as the visitor's
signed-in account. `web/src/halo2/gameLive.ts` makes the web runtime's
options (`live`, `live_accounts`, `live_seed`;
[web-runtime.md](../web-runtime/web-runtime.md), "Interfaces"):

| Option | Value |
|---|---|
| `live` | `location.origin` |
| `live_accounts` | the account signed in for that origin (`h2live.active` in localStorage, the record in IndexedDB `h2live`, `web/src/state/identity.ts`) as the accounts file `h2` reads (`accountsFile`, `web/src/state/account.ts`), in hex; left out when no one is signed in, and the game then lists only "New Account" |
| `live_seed` | 32 bytes from `crypto.getRandomValues`, in hex: XNet's random source |

`LiftedGame.tsx` reads them as it starts the worker. The runtime installs
the Live client with them (`services::install_live`), and the game signs in
through the page's network ([web-network.md](../web-runtime/web-network.md)): each request a synchronous one in the game's worker, so a
frame waits for its round trip.

**An account made in game.** The game's sign-in lists "New Account" beside
the page's account ([live-client-hle-offline.md](../../live/live-hle/live-client-hle-offline.md),
"A new account in game"). An account the visitor makes there, or recovers
with its code, is saved into the accounts the game holds in memory, so it
signs in at once. After each step the worker asks for such accounts
(`h2rt_live_account`, `web_runtime::page_accounts::take`) and posts each
batch to the page as `{ kind: "account", file }`, the accounts file `h2`
reads. `LiftedGame.tsx` reads it into the site's records
(`accountsFromFile`, `web/src/halo2/gameLive.ts`) and keeps each as the
site's own sign-up does (`identity.add`: saved in IndexedDB `h2live` and
signed in for its server), so the site and the next game start sign in as
it. The file holds the private key; neither side logs it.

Sign-in, presence, friends, messages, invites, stats, the message of the
day, the hopper files and session lists go over HTTP and need nothing more
in the browser. The game's own traffic has no UDP there:
it reaches a dedicated host through the host's tunnel and any other
console over a WebRTC link, and matchmaking places a browser only on a
tunnel host ([game-traffic.md](../../live/live-hle/game-traffic.md)).

### Firefight and Forge

Firefight and Forge are off in the browser: each starts on a kit built
from the disc into a data root, which the page has none of, and no
pre-built kit comes from Live. The browser's plan switches both off
(`game::plan::browser_switches`), so the lobby offers neither mode and the
main menu has no FIREFIGHT row
([web-runtime.md](../web-runtime/web-runtime.md#the-feature-plan)).

### Kept between visits

The game's saves and profiles (the hard disk's E: and C:) are kept for
each disc, by the SHA-256 of its `default.xbe`, and the game's settings
(every settings page, the skulls, the HUD position, the Graphics rows)
once for every disc, both in the browser's origin private file system
beside the lifted module (`web/src/halo2/gameKeep.ts`). The next visit
boots with them. A change is written within two seconds, and at once when
the tab hides or the game ends; nothing leaves the visitor's browser
([web-content.md](../web-runtime/web-content.md#kept-between-visits)).

## Not verified

- Saves and settings kept across visits in a browser: the worker's wiring (`gameKeep.ts` in `gameWorker.ts`) and the `h2rt_settings_load` and `h2rt_settings` exports have not run in a browser; `gameKeep.test.ts` runs the keeping against a stubbed origin private file system.
- The game signed in to Live in a browser, and its game traffic: no browser build with `live` has played against Live ([game-traffic.md](../../live/live-hle/game-traffic.md#not-verified)).
- The wasm module has not been built here: `cargo build -p h2-web --target wasm32-unknown-unknown`, with the `boot` feature and without. What the `movie` feature adds to its size is unmeasured.
- The intro movie has decoded only on the host (`movie.rs`, its first 30 frames of the retail disc's intro); in a browser its decode rate, whether its first frame beats `INTRO.firstFrame`, and the sound's sync are unchecked.
- The boot load has run only over built maps (`boot/tests.rs`): its counts on a retail main menu, and how long each step takes, are unmeasured.
- live.forbes.red/halo2/ has not been deployed: the `_headers` rules (that `/halo2/*` matches `/halo2/` itself, that the headers reach the workers' scripts), the content types of `.wasm` and `.glb`, `crossOriginIsolated` in the page, and which modules fit under 25 MiB are unchecked.
- Chrome, Safari and Firefox: browser memory use for large composed Files, worker and tab reads of those Files, and OPFS copy, cancellation and reopening need a browser run. Bun tests cover the layout and fake storage and permissions.

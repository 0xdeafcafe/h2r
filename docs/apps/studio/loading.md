# Loading levels off the UI thread

Status: Partly built. Levels (a source's map, a Map Pack map, a package, a new map, an imported level, a Halo 1 map) and their tag documents, another map's tags, bitmaps and meshes read on a worker, and the open map's saves write on one; a source's directory and executable, the preview of a hovered tag and check runs still read on the UI thread.
Code: `crates/apps/studio/src/app/loading.rs` (`App::start_open`, `App::poll_loads`, `TagsPlan`), `crates/apps/studio/src/app/side_reads.rs` (`App::read_waits`, `App::poll_reads`), `crates/apps/studio/src/app/saves.rs` (`App::poll_saves`), `crates/apps/studio/src/app/kept_read.rs` (`Kept`), `crates/apps/studio/src/app/file_pictures.rs` (`FilePictures`), `crates/apps/studio/src/app/model_view/reading.rs`, `crates/apps/studio/src/app/anim/aside.rs`, `crates/apps/studio/src/app/package_set.rs` (`App::packages_written`), `crates/tools/scenario-edit/src/save_job.rs` (`SaveJob`), `crates/tools/tag-document/src/tag_doc.rs` (`TagDoc::into_read`, `TagDoc::adopt`), `crates/apps/studio/src/ui/play/loading.rs` (the World's waiting line), `crates/apps/studio/src/app/tag_browse.rs` (`SharedCacheFiles`), `crates/tools/scenario-edit/src/session/read.rs` (`read_map`, `read_map_offering`, `Session::install`), `crates/apps/studio/src/play/warm_copy.rs` (`Pending::offered`, the play copy). Tests: `crates/apps/studio/src/app/loading_tests.rs`, `crates/apps/studio/src/headless/never_blocks.rs`, `crates/apps/studio/src/app/side_reads_tests.rs`, `crates/apps/studio/src/api/tests/cinematic_people_tests.rs`, `crates/apps/studio/src/app/pose_hand_tests.rs`, `crates/apps/studio/src/app/saves_tests.rs`, `crates/apps/studio/src/api/tests/load_hold_tests.rs`, `crates/apps/studio/src/play/warm_copy.rs` (its tests).
Switch: none (`Loads::background`, set by the window).

Studio opens the level as soon as its shape, placements and starting view
are ready. The window reads these and the tags on workers. A second read
delivers collision, then the sky and models, while the level is visible.
Only the UI thread changes the session.

The game renderer supplies the World picture. Tools that draw the level
themselves (`view.snapshot`, `card.render`, comparison) load the native
textures, lightmaps and bake on first use (`Session::native_loaded`).
Asking for a placement's bounds only consults models already in memory.

## How it works

```text
click / agent call / restore
        |
        v
App::select_map, open_package_entry, select_halo1_map     app.rs, app/library.rs
        |  where the bytes are (cheap): Prep
        v
App::start_open(Open, Prep)                                app/loading.rs
        |  background: close the old level, tool = Scenario,
        |  spawn "studio-open"                 inline: read here, land now
        v
work(): package_source | read_map | Halo 1 view            worker thread
        |    + TagsPlan::read beside read_map ("studio-open-tags")
        |  stage -> AtomicUsize, cancel <- AtomicBool
        v  mpsc
App::poll_loads (Studio::frame, Runner::about_to_wait)     UI thread
        |
        v
App::land -> Session::install / install_package / install_derived / open_reference
           -> App::adopt_tags (the Tags tool's document)
           -> App::start_details                          studio-level-details
                   | collision, then scene
                   v
App::poll_details -> Session::install_detail               UI thread
```

1. The action finds where the bytes are (`App::map_location`: the
   source's file or disc region, or a Map Pack map over the Halo 2
   disc's caches) and builds an `Open` (what to make of the read) and a
   `Prep` (where the worker reads from).
2. `App::start_open` copies what the read needs out of the session
   (`Session::read_options`: whether scenes are built, the disc's scene
   palette, the cached scenes) and starts the worker. The old level
   closes at once, and what a World tool held of it goes with it: Select
   is in hand and no block-out or ghost of the last level is drawn
   (`App::level_left`). The same level read again keeps its tool. The
   side panels stay quiet while the read runs. After
   750 ms the status bar offers **Cancel** on every bench.
3. The worker runs `work`: for a package, `session::package_source`
   resolves the patch over the disc's map (the disc's map alone, with
   the reason, when it does not resolve); for a map a package keeps
   geometry of, that patch over the map
   ([bsp-editing.md](bsp-editing.md#saving)); for a new map,
   `editor_core::packages::read_map` reads its file; then
   `session::read_map` reads the level, stage by stage
   (`ReadStage`). Each stage stores its index for the progress line and
   checks the cancel flag. Beside it, a second thread reads the level's
   tag document ("The tag document" below). Studio's log gets the time of
   each part (including the shared structure index) when the details finish, and a separate line for the tags. The read line looks like
   `studio: <level> read: the scenario <n> ms, the structure <n> ms, …`.
4. `App::poll_loads` takes the result between frames and lands it
   (`App::land`): the read becomes the open level, the log says
   `opened <map>: ...`, and the tabs follow (`sync_tool_tabs`). A map the
   New map dialog had built takes its first tool here, Ground or Block-out
   (`Loads::lands_new_map`, `App::land_new_map`). A failed
   read logs `<map>: <why>` and, for a map of the source, shows its tags
   in the Tags tool when they read.
5. The open finishes here for the window and agent calls.
   `ReadMap::take_details` transfers the open file and the structure index
   to `studio-level-details`. It classifies collision in batches, then builds
   the scene unless the map already has one in the cache. A new open drops
   the receiver and cancels work between batches and models. Each reply
   carries the original world revision through its receiver. Installing it
   updates the overlays without changing the level, selection or camera.
   Placement changes that need point location wait for collision. A package's
   saved rows already carry their structure assignments.

`Session::open_named` is `read_map` and `Session::install` back to back,
so tests and tools that open a map inline read it the same way.

### Opening camera

Studio and level-view use `scenario_edit::session::OpeningPoses`.
A multiplayer level tries the first camera point first. A campaign tries
player starts at eye height, then authored camera points. Other candidates
include turns at a start, placed items and, in Studio, samples of walkable
pathfinding sectors. A moved multiplayer camera in the level document
uses the same checks before the first frame.

The structure read keeps the BSP node, plane and cluster tables for
point location. The collision classifier's grid indexes the opaque
triangles, including placed pieces. Probes check playable leaves where
available, clearance around the eye, ground below a standing view and
visible geometry beyond the near wall limit. The entire search shares
48 rays, 32,768 exact triangle tests and 131,072 grid entries. An
unfinished probe rejects the view. With no safe candidate the camera
looks down from above the structure. With no structure an authored camera
or the placement bounds supply the view.

The grid takes transparent faces after the opening view. The camera reads
no files and builds no separate index. The timing line lists the structure
index and the camera separately. A resize keeps the chosen eye.

### The tag document

The Tags tool, the bench's scenario link (`App::scenario_key`) and every
tag action work on `App::tags`, which `App::sync_tags` reads from the open
level's source: all of its metadata, its BSP regions, then the shared
caches for tags whose data is there (`App::mark_elsewhere`). The first
frame after a landing asks for it, so read there it would stall the
window as long as the level read took to show.

A background open reads it on the worker instead, on its own thread
beside `read_map`, from its own cursor over the same source
(`TagsPlan::read`). The start finds where the shared caches are
(`SharedCacheFiles::of`, no file opened); the worker opens them as
`MapSource::open_map` does. The landing installs the level, then makes
the read the document (`App::adopt_tags`, `TagDoc::adopt`), with its
`for_rev` the session's new revision, so `App::sync_tags` finds it
current and reads nothing.

| Case | What lands |
|---|---|
| the read is for the open level: same source, same map name, same library | the document, as `App::sync_tags` would read it now |
| another source, map or library (the landing installed something else, the library changed) | nothing: `App::sync_tags` reads as ever |
| the tag read failed, panicked or did not start | nothing: `App::sync_tags` reads, and reports the failure (`tags: ...`) as ever |
| the open was stopped or superseded | nothing: the tag thread stops before each read, the level read joins it |
| `App::sync_tags` already ran for this revision | nothing |

The level read waits for the tag thread before it hands back, so a
stopped open leaves no thread behind. Inline opens (tests, `--serve`,
replayed agent calls) read no tags ahead: `App::sync_tags` reads them
when something first asks.

### The play copy

The World's own game boots at rest on the open level
(`Play::begin_rest_copy`), and outside a store image it boots from a
preview copy of the document (`warm_copy::Pending`). A background open
starts that copy during the read instead of after the landing:
`read_map_offering` hands the source and the `PreviewSnapshot` (saved
areas loaded) to the worker once the scenario reads, and
`Pending::offered` writes the private file on its own thread while the
structure, collision and art read.

```text
read_map_offering: scenario -> load_areas -> offer ─> "Studio play copy" writes preparing-N.map
                   structure, collision, ... art      (beside the read)
App::land -> Loads::play_copy = (generation, copy @ new world_rev)
Play::begin_rest_copy -> Loads::take_play_copy -> matches? -> rest_copy
                                               \-> no: drop it, Pending::start as ever
```

| Case | What happens |
|---|---|
| background open of a map, package or new map, `game_start` `background`, nothing playing, native sandbox (`Pending::wanted`) | the copy starts at the offer |
| store image, Halo 1 map, inline open (tests, `--serve`, replays) | none: the store launches without a copy, the rest as before |
| the open is stopped, superseded or fails | the copy drops with the read; its file goes with it (`Ready`'s drop) |
| another open starts before Play takes it | dropped (`Loads::supersede`, generation) |
| Play takes it | rechecks `needs_rest_copy`, the sandbox, the direct store launch, then `Pending::matches`: same source, world revision, file stamp and snapshot. Otherwise dropped and a new copy starts |

The copy never launches a game itself, and Play never waits on it longer
than on its own copy: one still writing becomes `rest_copy` and
`poll_rest_copy` takes it as ever.

### Reading the tag store

The worker opens an imported level with `StoreLevels::store_file`. For a
Halo 2 disc entry, `app::store_levels::disc_source` selects the archive
only when the extraction stamp matches the image size, modification time
and map region, and the extent table has the stamped file hash and length.
Loose files, Map Packs and disc entries without a match keep their own
source.

`scenario_edit::MapSource` gives each reader an independent cursor over
the same skeleton and extent index. The scenario, Tags and local resources
read their ranges directly. The original location still supplies shared
caches.

Saving a derived map package includes the whole imported base in
its first layer. A Halo 2 disc package carries only the patch.
`crates/apps/studio/src/app/store_levels_tests.rs` covers both sources and
`crates/tools/scenario-core/src/save_tests.rs` checks that an unrelated raw
file can be missing during open.

### The World while a level loads

For the first 750 ms of a scenario read the editor stays quiet. On longer
reads the status bar shows the level and **Cancel**.
The read leaves the Tags inspector and World clear. After the read,
`PlayUi::world_note` draws one dim line in the World until ick has
drawn the level ([level-view.md](level-view.md)). Its picture stays, and can
be edited in, until somebody plays and the first game frame replaces it
(`play::world_cut`, [game-view.md](game-view.md), "No loading screens").

With `game_start` `background`, the interactive window starts one held game once it
opens the game disc, while there is no level or paired session. Headless
tools and `--no-disc` sessions skip this. The game initializes graphics, registers
the module and builds the map catalogue. It waits before mounting any
preview, without running a menu or simulation. This idle time is part of
`Studio preview` in the game's launch timeline.

For a direct disc or store level with a default setup, `Play::prepare_opening`
claims the game for one open generation. If the game is absent Studio
starts it alongside the scenario read. The pipe (`--level - --editor-view -`)
carries two messages.

1. As soon as the worker resolves the store file, Studio writes its stem,
   hash and source kind in a private directory and sends the level name.
   The game mounts that exact image and [prepares object models](../../engine/native-render/objects/native-objects.md#load-and-residency)
   while Studio reads tags and builds its scene. A physical play copy must
   finish and pass validation before Studio sends the name.
2. Once the document lands, `Play::start_prepared` checks the image and
   launch settings, sends the camera and closes the pipe. The first
   loaded draw waits for that camera and the full scene.

An empty pipe
cancels boot. A different open, cancellation or a failed read drops the
unpaired child and its directory. A different launch configuration uses
a fresh process. Attached games stay under their owner's control.
Packages and custom setups start after resolution with the pose in the
command line. The game binds the eye to the requested scenario on its first loaded
draw, after activation clears the old camera. A camera already placed
by the tool takes precedence. Later frames follow `render.view` as usual.

| When | Line | Cancel |
|---|---|---|
| The read takes at least 750 ms | `Opening <level> · <stage>` and its bar in the footer | `App::cancel_load` |
| The game starts, loads or has no frame here yet | `Preparing the live view of <level>…` | no |
| The game ended and is restarting | why, then `Restarting…` | no |
| The game stopped answering | the link's text | no |

The Scene, Scripts and Inspector panels draw nothing for the read
(`Loading::quiet`); `shell.state` answers it with its stage and share
done.

A failed start keeps its own card with **Restart** (`PlayUi::world_note`);
a failed read logs `<map>: <why>` and leaves no level, as above. Only
commands that stop the UI thread get a floating notice (`slow_step`).

### One open at a time

A newer open supersedes the one in flight: its cancel flag is set, its
thread stops at its next stage and sends nothing, and it is noted as
ended with "a newer open took this one's place". Picking the level that is
already loading starts nothing. **Cancel** in the footer stops the open
and leaves no level (`App::cancel_load`, logged `stopped opening <map>`).

On the desktop, a disc, maps folder or loose map is prepared on a worker
(`app::source_open`). The Open picker, status bar and Output show its
stage and offer **Cancel**. The worker checks the source, lists its maps
and reads the executable where one is available. The open source and
level stay available until the result lands. Cancelling drops the result
and stops the worker at its next check. A loose map then opens through
the level reader.

In the browser, Home, Games and the status bar offer **Cancel** while a
disc, level or structure export is being read. The host stops issuing
read requests when the current request returns, releases the temporary
file handles, and drops late results. The disc already in use stays in
place until the next one opens successfully.

### Actions that need the level

An action that opens a level and then works in it (opening a tag of
another map: `Action::OpenAsset`, `Action::OpenFields`) stops after
starting the open and runs again once that level lands
(`Loads::then_after`, run by `App::poll_loads`). A superseded or failed
open drops it.

### Beside a level

Some reads need no level to change: they go to a worker of their own while
the level, and everything on show, stays as it is (`app::side_reads`).

| What | Action | Read on the worker |
|---|---|---|
| Another map's tags | `BrowseTags`, `BrowseSharedTag`, a tag of another map in Disc, a shared cache in the Maps list, a level that did not open, a character of another map in Pose | the tag document, its shared-cache lookups |
| A bitmap | `BitmapAction::Select` | every image decoded |
| A mesh | `ModelAction::Open`, `BspAction::Open`, a pick on another cluster | the section, its mesh |
| A whole BSP | `WholeAction::Open` | every area's section and mesh |
| A HUD page | Design, Weapons and Compare (`ui::sandbox::open`), a weapon held | the level each HUD is previewed in, the weapons' pictures, the weapon's model |

1. The action asks (`App::read_waits`). While the read runs it returns
   and changes nothing.
2. The read lands between frames (`App::poll_reads`) and the action runs
   again (`side_reads::Then`), taking what was read.
3. The newest ask of a kind is the one acted on: of two bitmaps clicked
   one after the other the second is shown, and the first read is
   dropped. Going back to the open map's tags, closing the mesh or
   opening another level drops it too.
4. A read that lands on another level or source than it was made for is
   dropped. One that fails says why once, as the inline read does.

After 750 ms the footer names it (`Reading shared's tags`). A read is
not cancelled: it is short, and its result is dropped when nobody waits.

A HUD page needs several reads, some only known once another is in. The
page opens at once and says which HUD it builds, and each read that lands
tries it again (`ui::sandbox::carry_on`) until nothing is missing. At most
three run at a time, for each holds a level.

What the packages give a browsed map (its Saved layer) is applied when
the read lands, so it is always the packages as they are then.

### Saves

Save to a map's own file or its map package, **Save as** and **Export
map** write on a worker (`app::saves`). A save to an edit target writes
lines, not a map, and runs at once.

- The worker writes the map as it was when asked (`Session::file_save`,
  `Session::package_save`: a `SaveJob`). An edit made meanwhile is a step
  of its own and stays unsaved.
- A map writer cannot add a tag. For a map with tags of its own the
  worker writes the level without what names them, then runs a package's
  build over the bytes (`SaveJob::with_finish`), and only a whole map goes
  to the file or the patch.
- The map counts as saved once it is written (`Session::landed`), so its
  dot goes then. A failed write leaves the edits unsaved and says why.
- One write at a time. A save asked for during one follows it with the
  newest edits.
- An action that would drop unsaved edits, and quitting, waits for the
  write (`Saving lockout first`), then goes on, or asks about what is
  still unsaved.
- After 750 ms the footer shows `Saving lockout`.

A caller that needs the file at once writes inline (`App::inline`): the
unsaved-edits list when it saves several documents, with a receipt for
each, and an agent's call. It waits for a write in flight first.

## Interfaces

| Who | Does |
|---|---|
| `main.rs` | sets `app.loads.background` for the window; adds `"loading"`, `"reading"` and `"saving"` to the redraw's busy reasons; polls between frames |
| `ui.rs` | `Studio::frame` polls and `Studio::moving` keeps frames coming |
| `ui/shell/foot.rs` | `work_cells` makes the read a cell of the status bar (`Opening <level> · <stage>`, its bar filled by the stages read) with **Cancel** ([activity.md](activity.md)) |
| `ui/play/loading.rs` | `draw` paints the World's waiting line |
| `App::loading()` | the open in flight as a `Progress` (label, stage, step of total, elapsed) |
| `App::wait_loads()` | blocks until the open in flight, the reads and the save beside it land (tests) |
| `App::read_waits`, `App::poll_reads` | a read beside the level, and its landing (`App::poll_loads` runs it) |
| `App::inline` | runs a caller with its reads and saves inline |
| `Session::file_save`, `package_save`, `landed` | a save taken to another thread, and counted once written |
| `GeometrySession::read_target`, `read_structure`, `open_read` | a mesh read with no session, and opened from that read |
| `scenario_edit::session::read_map` | the level read, no session; `ReadMap` |
| `scenario_edit::session::read_map_offering` | the same, offering the source and `PreviewSnapshot` after the scenario reads |
| `Loads::take_play_copy` | the landed open's play copy, for `Play::begin_rest_copy` |
| `Session::install`, `install_package`, `install_derived` | make a read the open level |

## The agent API

Agent calls run on the UI thread between frames (`api::Api::pump`), so a
call cannot wait on the worker without stopping the window. Instead:

- The call that starts an open is held, unanswered, at the front of the
  queue (`Api::hold_for_load`). Once the level lands it runs again, with
  opens inline and the open that ended taken as done
  (`App::replay_loads`): it answers what it would have answered had the
  open been inline. A failed or superseded open fails the replayed call
  with the same reason; nothing is read twice.
- While a level loads, every call waits its turn in order (`Api::held`),
  `session.status` and `log` included. Once the shape lands the queue runs
  while collision and art finish.
- `tag.browse` of a map not read yet is held the same way while its tags
  read (`App::reads_for_call`).
- `hud.design`, `hud.design.copy` and `hud.weapons` are held while their
  HUDs are built (`App::hud_waits`), with `--serve` too, and answer once
  the page is complete. The first build of a level takes several seconds.
- Every other call reads and saves inline:
  its answer needs what it read or wrote, and one that does several
  things is never run twice.

`--serve` reads the shape inline and polls the detail worker between calls.
Inline tests and scripted shots finish the details before returning.

## Starting

A plain start (`h2studio` with no document named and no scripted step)
shows the [splash](design/start.md#the-splash) first. The turn after its
first frame opens the sources (the disc, the
Map Pack, Halo 1) and then restores the last session or the restart's
level (`Startup::run` in `main.rs`); the level reads on the worker. A
start that names what to show (`--pick`, `--package`, `--tool`,
`--select`, `--camera` and the rest) opens everything before the window,
inline through the shape. The window receives collision and art as usual.

## What a click may cost

A page or a pane opens in the frame it is asked for. What it shows of files
is read on a thread, and the pane has the last answer, or the kit's quiet
line, until the new one is in. A slot keeps its answer until something it was
made from is another.

| Shown | Kept by | Read again when |
|---|---|---|
| The package set (`app/package_set.rs`) | the stamp of `<data>/packages`: names, sizes and times | a file there is another. `App::packages_written` counts the sets given |
| One package's files (`app/package_doc/kept.rs`) | the stamp of its folder, for the whole process | a file of it is another, or was written less than a tenth of a second before the last read: a clock's step may give two writes one time |
| The Package pane, the packages' counts, a package's findings, its check before sharing, its changes, levels and history | a `Kept` slot (`app/kept_read.rs`), by the package and `App::packages_written` | that count is another |
| The game's menus and their fonts (`app/screen_kit.rs`) | the disc and the map | the disc is another |
| The map the listed HUDs are of (`app/menus/huds.rs`) | its name | another map has them |
| The pieces of a level's sky, and the pictures Studio draws of it (`app/sky_screen.rs`, `app/sky_outside.rs`) | `Kept` slots of the Sky page, by the sky, its hour, the camera and the size | one of those is another. Another level starts with nothing |
| What an entry of History changed, its files, its small picture, and a commit's files (`app/past/read.rs`, `small.rs`) | `Kept` slots, by the entry and the packages' count | a package is written. A file that is the same by its hash is not read again |
| A model's tags, geometry and pictures, its animations, its parts, and what it carries (`app/model_view/reading.rs`) | `Kept` slots, by its tag, the level, the paint and the edits | one of those is another, or a thing with another model is shown |
| The animations of the people and the cameras of a scene (`app/cinematics/troupe.rs`), and of the character on the Rig screen (`app/pose_hand.rs`), both by `app/anim/aside.rs` | the scene's troupe, by the graph, and the Rig screen's one chain | the graph, one it inherits from or its open clips are others, or another map is open |
| Pictures from their files: an asset's, a set's paintings, a look's previews, a card's captures, the picture that waits for a verdict (`app/file_pictures.rs`) | `FilePictures`, by the file, three read at once | a card's file has another time or size. The others are never written over |
| The skulls' marks (`ui/kit/skull_art.rs`) | the process | never |

- An action does not drop the package set. `App::packages_acted` has the
  package thread look at once, and what was made from the set stands unless
  a file is another. Code that writes a package calls
  `App::packages_changed`, and the next read of the set looks for itself.
- `App::packages_written` is the key for what is made from packages alone.
  `Cache::rev` also counts actions, for what depends on more.
- What is done to a sky with a piece of another level (`sky_scene::Deed`)
  is done once that level is read. A thread reads it, and the page says that
  it waits.
- While a model is read the picture that was drawn last stands
  (`art_reads::READING` is the answer, and the page asks again the next
  frame). An edit of its shape is drawn in the frame it is made, and an edit
  of its looks or damage reads the model there and then where it is not read.
  An edit of its animations reads them there and then, so the clip goes on.
- Somebody in a scene stands as he was drawn last while his next animation is
  read (`Troupe::stand`). On the first look he comes with it. A shot that
  plays an animation has its camera once all of the scene's are in.
- The Rig screen's clips and grips say that they are read. After an edit they
  are read there and then, so the shelf keeps its poses.
- An agent's call, a run without a window and the browser read there and
  then (`App::aside`). A call that needs what a thread is reading waits for
  it, or reads it for itself (`App::chain_read`). Neither is put by in
  `api/later.rs`, which is for what takes minutes.
- **Check** runs between frames (`app/problems/round.rs`): a few
  milliseconds of checks a frame, our screens a state at a time, the HUD kit
  and the packages on threads. Problems says what is being looked at over
  the rows of the last round, which stand until the new ones are all in.
  `problems.list` and `check.run` read there and then.
- The files of the tag store are listed once and kept until it is written
  (`workspace::store_files`), whatever number of packages ask.
- A read on a thread is counted while it runs (`app/being_read.rs`). The
  [proof walks](proof-walks.md) wait for that count before a picture and
  before the next press.
- A reader that takes longer than a frame says so with
  `perf::reads_files`. `headless::never_blocks` opens every page and pane
  over 40 packages and fails when the window's thread runs one while it
  draws, or when a frame makes over a million allocations.

## Rules and limits

- Also on the UI thread: the keys of a clip as it is first played
  (`Chain::sample`), the mouth of a line in a scene (`App::sound_mouth`), the
  list of a graph's animations in a scene's properties
  (`App::cinematic_animations`), the graph of the Clip screen
  (`App::ensure_anim`),
  the GPU's things for a picture of another size, a picture that waits for a
  verdict beside the one of now on the page of History, a package's own
  picture as it is opened (`App::own_pixels`), what the `h2` tool says it can
  do before the first bake (`jobs/h2.rs`), and the first receipt of a package
  on a tag's page (`App::patches_receipt`).
- Still on the UI thread: `MapSource::open` (a disc's directory) and the
  executable's scene palette (`App::open_source`, held a frame behind its
  notice), check runs, the preview of a hovered tag
  (`App::tag_preview_source`), the materials of a mesh (`ui::uv::picture`,
  each kept once read) and the lines the voice tools read
  (`voices::AppLines`). Each uses the one-frame notice
  (`Studio::finish_actions`) where it has one.
- A command on a bitmap that is not open (an import, a fill from the
  Command Palette) reads it inline first.
- `Session::open_package` (opening a package over the open map from the
  Package panel's list) reads inline.
- The cached scenes are copied into the worker as shared `Arc`s; a scene
  built by a superseded read is dropped with it.
- What is found wrong with a menu is found by drawing it, on the UI thread
  (`ui_kit::findings`).
- The tag document's read is not a progress stage: the level's stages
  name the progress, and the landing waits for whichever read ends last.
- The font and icon atlases and the GPU pipelines are built before the
  first frame (`studio::context`, `Win::new`).

## Not verified

- The timings on a full disc (a campaign level, a Map Pack map) and how
  live the window stays during the native world's read: check by hand.

## Related

- [studio-redesign.md](studio-redesign.md), "States": the panel states and the notice.
- [agent-api.md](agent-api/agent-api.md): the socket and the queue.
- [scenario-editor.md](../../tools/scenario-edit/scenario-editor.md): the session.

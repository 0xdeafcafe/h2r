# h2studio's agent API

Status: Built. Code: `crates/apps/studio-proto/src`, `crates/apps/studio/src`. Tests: in-source unit tests.
Switch: `H2_STUDIO` (the socket path), `H2_STUDIO_AGENT` (an agent session's grant; [The agent socket](#the-agent-socket)) (`crates/apps/studio-proto/src/lib.rs`).

An agent (or a script, or a test) edits what the editor edits: maps and
their tags, scenario placements, playlists and UI screens,
through JSON methods on a local socket. The style is the game's agent API
([agent-api.md](../../../extensions/agent/agent-api.md), `h2 agent`): JSON-RPC 2.0, one
object per line, short forms on the command line, scripts on stdin, and a
`session.methods` call that lists every method with its params and result. An AI starts with the ten tools over them ([Studio's tools for an AI](studio-tools.md), `h2studio mcp`). It narrows: `prefix` (`shell.`), `match` (words of the name or summary, any case: `new map`) and `brief` (one line of help a method, to scan the list in a screenful).

The descriptions and the answers of every method are in the system's own words: "this Mac",
"the Keychain" and `Cmd+S` on a Mac are "this PC", "Windows Credential
Manager" and `Ctrl+S` on Windows
([host-shell.md](../../../platform/host-shell/host-shell.md#words-wordsrs)).

Status: first slice built (`crates/apps/studio/src/api`, `crates/apps/studio-proto`).
The Tags tool (`tag.*`), the HUD tool (`hud.*`) and the models provider
(`model.*`) answer through providers. `model.colors`, `model.emblem` and
`custom.*` are planned: listed by `session.methods` as `planned` and
answering `NOT_YET` until their tools register.

## World inspection

`world.tool {"tool":"inspect"}` keeps picks beside the World picture.
`inspect.pick {"x":0.5,"y":0.5,"shift":true}` requests a pixel with lights
and transparent surfaces. Coordinates are fractions of the picture.
With `"source":"draft"` the call traces the editor camera through the
level’s cluster triangles immediately, even offline. Supply `size` in
pixels (default `[960,540]`) and `bsp` (default 0). The answer has
`asked: false`, the selected address, lens and other hits. It excludes
objects, instanced geometry, colour and renderer passes.
`inspect.face {"address":"game:face/0/c0/0/0","show":true}` opens an existing
face from the level without needing a running game. The camera goes to the
front of a face that was not in hand. Omit `show` to read
without navigating. `inspect.time {"step":5}` sets the step size. See
[Inspect](../inspect.md) for what the game and level can report.

## UV layouts

Open a render section with `geometry.open` and select elements with
`mesh.select`. Each UV method accepts an optional `target` and otherwise
uses the active target. World Geometry uses the same operations in Wrap.

| Method | Example params | Result |
|---|---|---|
| `mesh.uv.get` | `{}` | Target and selected corners in face winding order, each with face ID, loop ID and UV |
| `mesh.uv.transform` | `{"matrix":[[1,0,0.25],[0,1,0]]}` | Advances U by a quarter tile. The two affine rows also express rotation and scale. An optional integer `merge` groups drag updates for undo. |
| `mesh.uv.project` | `{"projection":"box"}` | Applies planar, box or cylindrical projection to the selection. Both edit methods return the target, write class and count of moved positions. |
| `mesh.uv.unwrap` | `{"angle":66}` | Unwraps the selected faces (every face when none is selected) into charts that do not overlap, packed into 0 to 1 ([modeling.md](../../../tools/mesh-edit/modeling.md), "Retopology, unwrap and LODs"). Returns the target, write class, moved positions and faces. |

## Running it

Two ways to have an editor to talk to:

- **The window listens.** `h2studio` opens its socket at start-up and
  answers between frames, on the documents the window shows, so the user
  sees each edit land (the outliner, inspector, viewport and title update;
  the log has a line per call that logs). `--no-listen` turns it off. When
  another editor already listens on the path, the window starts without
  the API and says so in its log. A request wakes an idle window
  ([redraw](agent-api-perf.md#redraw)). The window reads a level on a
  worker: the call that opens one (`doc.open`, `shell.open`,
  `source.open` of a single map) answers once the level is in, and every
  call after it waits its turn until then, so no call sees a half-open
  level ([loading.md](../loading.md), "The agent API"). `tag.browse`
  waits for its map's tags the same way. Headless, opens run inline.
- **Headless.** `h2studio --serve [--socket PATH] [--data DIR] [--map
  file.map | --disc iso ...]` runs the same API with no window and no GPU
  session. Every start-up flag still applies (`--map`, `--pick`,
  `--hopper`, ...), so a run can begin with a map open. Between requests
  it runs the game link as the window does between frames, so it holds
  the one game session, and answers `game.*` and
  `mirror.*`. Opening a level starts that level's game, an
  `h2 play --editor` process that waits hidden until something asks for it.
  Studio runs until SIGTERM, SIGINT or SIGHUP. It says on stderr which it was
  and what call that cut short, then ends the game and the level view and
  removes its socket (`studio::stop`). A call has 3 seconds to finish, and a
  second signal ends Studio at once. The game closes itself when Studio is
  gone some other way.
- **Private serve.** `--serve --isolated` takes an absolute `--socket`,
  `--data` equal to the absolute `H2_DATA`, and absolute
  `H2_CACHE_ROOT` and `H2_CONFIG_ROOT` directories. Give each worker its
  own directories and socket. It uses private game discovery and an
  offline Live account, and skips startup tidying, device discovery and
  automatic game starts. World still draws through `level-view`. Use
  `--with-stdin` when a parent owns the session, so closing the parent's
  pipe lets Studio and the renderer shut down.

The socket is `--socket`, else `$H2_STUDIO`, else `studio.sock` in the
game's cache directory beside `agent.sock`. The editor accepts local AF_UNIX
connections. The socket has mode 0600 on Unix. On Windows 10 version 1803
or later it inherits the directory's ACL. The client refuses a `tcp://` path.

Use `h2 studio <call>` or `h2studio call <call>` for the same client.
Calls, stdin scripts and socket options connect directly. Bare `h2 studio`
[opens a local editor](../editor.md#running-it) outside agent grants.

```
h2 studio status
h2 studio methods
h2 studio source ~/maps/example.map
h2 studio objects netgame_flags
h2 studio set netgame_flags:0 position [4,5,6]
h2 studio diff
h2 studio save-as /tmp/edited.map
h2 studio scenario.add '{"block":"weapons","like":0,"position":[1,2,3]}'
printf 'undo map\nredo map\ndocs\n' | h2 studio -
```

A call is a method and JSON params, or a short form (`h2 studio --help`
lists them). Results print as pretty JSON, one compact line per call in a
`-` script. An error prints to stderr as JSON (`{"code", "message",
"data"}`) and exits 1; a script stops at its first error.

### A call that takes long

One thread answers every call, in turn, and most take milliseconds. One that
takes long says what it is doing (`api/doing.rs`), and `h2 studio` prints it on
stderr every 5 seconds:

```
h2studio: reading the object for the game's renderer (35 s)
```

| | |
|---|---|
| A client asks for it | `"progress": true` beside `"id"` in the request (`agent_proto::Request::progress`, `Client::on_progress`) |
| It gets, before the answer | `{"jsonrpc": "2.0", "method": "progress", "params": {"id", "doing", "seconds"}}`, `seconds` being how long that step has run |
| `--timeout` (default 120 s) | starts again with each |
| A call queued behind the slow one | is told the same |
| A step that says nothing | the call ends at `--timeout`; Studio goes on with it and answers the next call after it |

`model.render` says its steps. A tool that ends commands after a time of its
own ends a Studio that it started too: start `h2studio --serve` apart from the
command that calls it.

### The agent socket

An agent session's calls go to an agent listener, not the ordinary
socket. `server::Listener::agent` opens it beside the ordinary socket,
sharing its queue (`crates/apps/studio/src/api/server.rs`,
`api/scope.rs`). The client binds when `$H2_STUDIO_AGENT` holds the
session's grant:

| Client environment | Socket | First request |
|---|---|---|
| no `H2_STUDIO_AGENT` | `--socket`, `$H2_STUDIO`, else the cache directory's `studio.sock` | the call |
| `H2_STUDIO_AGENT=<grant>` | `--socket` or `$H2_STUDIO` only; never the cache directory's | `session.bind {token}`, then the call on the same connection |

Each invocation binds afresh. The bind's answer is not printed and no
error carries the token. `session.bind` on the ordinary socket is
`REFUSED`, so a grant sent to the wrong socket runs nothing. The agent
listener admits only the methods on `scope::ADMITTED`, and only inside
the session's project; [Studio agent](../studio-agent.md#the-scoped-read)
has the rules, the refusals and the journal. Tokenless clients of the
ordinary socket keep the whole API.

## session.safe_start

After a run that did not end, Studio starts safe and holds the last
session back ([frame.md](../frame.md#the-session-and-a-safe-start)).
`session.status` reads the offer as `safe_start`: `null` when there is
none, else `{held}`, with `held` true when a session waits for Restore.
`session.safe_start {choice}` answers it as Home's buttons do
(`api/mod.rs`, `app/restore.rs`):

| `choice` | Effect | Answer |
|---|---|---|
| `safe` | `App::keep_safe_start`: the default layout stays and no game starts; the next clean close writes over the held session | `restored: false` |
| `restore` | `App::restore_after_crash`: Home's Carry on for the held session, checked first; `REFUSED` with the blockers, the offer still open, when it does not check out | `restored: true` when a session was held |

Each answer also gives `tool` and `home` as they stand after it. With no
offer the call is `REFUSED`; a `choice` other than `safe` or `restore` is
`INVALID_PARAMS`. The offer is answered once: a second call is `REFUSED`.
`api/tests/gate1_tests.rs` tests both choices.

## get_started.read and get_started.continue

Home as the window shows it ([home.md](../home.md#home),
`api/mod.rs`). `get_started.read {}` answers `home`, `attention`, `content` (the
install's `state`: `looking`, `empty`, `installing`, `missing_content` or
`ready`, with `levels`, `to_import`, `installing` and `source_open`),
`safe_start` as `session.status` has it, `continue` and
`continue_failed` and `work`. `continue` is `null` when no session is held, else
what **Carry on** reopens (`title`, `line`, `source`, `level`, `package`,
`repository`, `tool`, `tabs`), `interrupted`, `ok`, the `blockers` that
keep it off and the parts `left_out`.

`to_import` counts sources available for a first conversion in Games.
Updates and failed checks appear under `attention` instead.

`attention` lists the [Needs attention](../home.md#needs-attention) rows
in display order. Each has a `message` and an `action` (the button label).
An empty array means no such row shows. Reading it starts no repairs.

`get_started.continue {}` runs Continue (`App::continue_session`) and
answers the plan it applied with `home` and `tool`. It never starts the
game. It is `REFUSED`, with the blockers, when the session does not
check out or none is held. `api/tests/gate1_tests.rs` tests both.

`work` is [Where you were](../home.md#where-you-were), the newest first: `id`,
`title`, `kind`, `map`, `package`, `at` (seconds since 1970), `near`,
`unsaved` and `changes`, what was changed in it in words.

| Call | Does |
|---|---|
| `get_started.open {id}` | Opens the row where it was left, as a double press does. A level that loads in the background lands after the answer |
| `get_started.forget {id}` | Takes the row off the list. No file is changed |

Both are `REFUSED` for an `id` that is not on the list.

## guide.read, guide.try and guide.practice

[The guide](../design/guide.md) (`api/guide.rs`).

| Call | Does |
|---|---|
| `guide.read {page?}` | Every page (`pages`: `id`, `title`, `folder`), or the words of one: `lead`, `opens`, `sections`, `next`. A page of something to make has `tries`: its `id`, `steps`, `level`, `needs`, and `off`, why it cannot be tried now |
| `guide.try {id}` | **Try it**, by the topic's id (`sound`) or its page's (`make-sound`): saves go to the Practice package, the topic's level opens and then its editor. A level that loads in the background lands after the answer. `log` is what ick said while it opened it, and what could not be opened is refused. `REFUSED` with the reason `off` gives |
| `guide.practice {act?}` | How Practice is: `things` (`null` for no package), `saves`, `before` and `put_back`. `act` is `again`, `throw`, `leave` or `back`. `REFUSED` with unsaved changes |

## content.list

The disc folder's sources and the package cards
(`api/content.rs` over
`app/content_library.rs`). Read-only.

| Param | Type | Effect |
|---|---|---|
| `section` | `my`, `official` or `downloaded` | whose cards `items` lists; every tab's when absent. Any other value is `INVALID_PARAMS` |
| `query` | string | keeps the cards holding every word of it, in the title, kind, game, mode, source or detail |
| `wait` | boolean | holds the call up to 10 s for the first look at the disc folder |

| Result | Holds |
|---|---|
| `sections` | `[{section, label, count}]`, one per tab in its order; `count` is the cards `query` keeps |
| `items` | `[{id, section, title, kind, game, mode, source, detail, description, picture, modified, opens, why_not}]`; the fields are in [The disc folder](agent-api-workspace.md#the-disc-folder) |

`h2 studio content.list '{"section":"my","query":"lockout"}'`.
`api/tests/content_tests.rs` (`content_list_splits_the_library_into_sections`)
and `app/content_library_tests.rs` test it.

## studio.perf

Frame time, p95, max, fps, allocations a frame, the costliest stages and
the redraw mode:
[agent-api-perf.md](agent-api-perf.md). Measure with
`h2 studio studio.perf '{"reset":true}'`, act, then `h2 studio studio.perf`.

## studio.threads

CPU per thread name since the last call:
[agent-api-perf.md](agent-api-perf.md#studiothreads).

## studio.update and studio.restart

Studio and the game it starts report the state of their executables on
disk through `h2 studio studio.update`. Use
`h2 studio studio.restart '{"what":"studio"}'` to restart the window.
The answer gives `from_pid` for the request, and `held: true` if the
save question is open. The old socket closes with the window.

On the replacement socket,
`h2 studio studio.restart '{"what":"status"}'` reports the records and
timings, including the first frame and the first usable frame. Wait for
`pending: false` and `usable_frame_ms` before comparing the results.
The status is also available on a window that has not restarted.
`{"what":"game"}` stops and starts the game Studio owns.
See [Updates and restart](../update.md#agent-api).

## The command layer

Every edit the window makes is an `Action` on the `App`
(`crates/apps/studio/src/app.rs`). The window turns clicks into actions and
`App::dispatch`es them (an action that would drop unsaved edits waits for
the prompt). The API turns calls into the same actions and
`App::perform`s them: the action runs through the same `App::run`, and
the caller gets the log lines it wrote or why it failed. A notice line
(`App::notice`: the action was done, and the line says what of it is not
kept, such as a tag change no package line can say) is one of the lines,
not a failure.

### Unsaved changes

An action that would drop unsaved edits is refused (`UNSAVED`) unless the call passes
`"discard": true`; the API never holds one for a prompt. The calls that build a
level and open it (`map.new`, `structure.import`, `structure.place`,
`blockout.build`, `map.bring_back`, a level started in Games) say so before they build. Only
`map.new` takes `discard` of these: for another, `doc.save` first, or
`doc.close {"doc":"map","discard":true}`.

A call that comes upon the question all the same (`api/leaving.rs`) takes it back
and answers `UNSAVED`, with `data` `{unsaved, done}`: what is not saved, and
what the call did before. `studio.restart` alone leaves its question for the
person, and says so with `held`. A question the person raised in the window
stays through any call, until its level is closed or another opens;
`shell.dialogs` lists it as `unsaved`, and `shell.dialog {"id":"unsaved","open":false}`
is its Cancel.

What goes through actions, from both sides:

| Edit | Action | Window | API |
|---|---|---|---|
| Open a source, map, package, Halo 1 map | `OpenSource`, `SelectMap`, `OpenPackageEntry` | menus, Browser, map grid | `source.open`, `doc.open` |
| A placement's field | `EditSelection {field, edit, merge}` (every selected placement), `SetField {block, index, field, value, merge}` (one), `SealEdit` | the inspector dispatches `EditSelection` (a drag merges under one key, sealed when it ends) | `scenario.set`, `tag.set` |
| Any tag's field or block | `Tag(TagAction)` built by `app::tag_api::{set_field, block}`; named field writes can be packaged from the document with `package.patch.add`; Save files the draft in the edit target (`tag.save` for one tag) | the Tags tool | `tag.set`, `tag.block.*`, `tag.reference {clear}` |
| Inspect tag fields | read the registry layout | the Bench's Tag data tab and the inspector | `tag.data {tag, path?, unnamed?}` |
| Show unnamed fields, Show as, focus a field, the filter row | `App::tag_fields` (`fields::Settings`), `Navigate(Go)`, `fields::find` | the Tags tool's **Show unnamed fields**, **Show as**, **Find a field** and **Changed only** | `tag.view`, `tag.find` |
| Choices for a field | `fields::picker::{values, bits, kinds, tags, views}` | segments, dropdowns, switch grids and pickers | `tag.choices {tag, path, query?, kind?, limit?}` |
| An element's, field's or range's bytes with their fields, readings, finds and changes; put a field back to the file's value | `byte_map::bytes_json`, `tag_api::reset` | the tag's bytes ([bytes-lens.md](../bytes-lens.md)), what a changed field was | `tag.bytes {tag, path?, offset?, len?, structure?, at?, big?, find?, find_as?}`, `tag.reset {tag, path}` |
| Snap to ground, face a point | `SnapToGround {align}`, `FacePoint(Option<point>)` (the camera's eye when none): every selected placement, one step each | End, the toolbar's **To ground**, Edit > Snap to ground, the Snap popover, the Properties panel's **Snap to ground** and **Face camera**, and its rows' right-click menus | `tool.drop`, `tool.face` |
| Slide along the ground | `GestureSlide {ray, grab, offsets, opts}`, `EndGesture` (a drag: one step) | the move gizmo in slide mode (the Snap popover's switch, or Shift held) dispatches it every frame of a drag | `place.slide` |
| Move and turn a placement | `MovePlacement` (one step); `GestureSet {position, ypr}`, `GestureScale`, `EndGesture` (a drag: one step, a multi-selection riding along) | the viewport gizmo dispatches the gesture actions every frame of a drag | `scenario.move` |
| Add, duplicate, delete | `Add`, `DuplicateEntry`, `DeleteEntry` | outliner, toolbar, keys | `scenario.add`, `.duplicate`, `.delete`, `tag.block.*` |
| Put left out netgame flags in play | `FixLeftOutFlags` (one step) | Problems, **Fix all flags** | `scenario.fix_flags` |
| Select, frame | `Select`, `FocusSelected`, `FrameAll` | Scene, viewport, keys | `scenario.select`, `view.camera` |
| Select a trigger volume | `SelectVolume` (clears the placements; selecting a placement clears it), `FocusSelected` | a click on a box the viewport shows, the Scene tab's Volumes group, the inspector's Frame | `volume.select {index?, focus?}` |
| Move, turn and resize a trigger volume | `SetVolumeFrame {index, frame, merge}` (one step, or one per merge run); `VolumeGesture(frame)`, `EndGesture` (a gizmo drag: one step) | the viewport gizmo (move, turn, and scale along each axis), the inspector's centre, size and facing | `volume.set` |
| Select a level collision surface | `SelectSurface` (clears the placements and the volume), `FocusSelected` | a click on a surface a collision layer shows when nothing else is under the cursor | `collision.select {index?, focus?}`, `collision.at {..., select: true}` |
| Select a pathfinding sector, bot polygon, bot link or spot | `SelectNav` (clears the placements, the volume and the surface), `FocusSelected` | a click on what a Navigation layer shows when no placement or volume is under the cursor | `nav.pick {kind, index, focus?}`, `nav.pick {..., select: true}` |
| Add a trigger volume, make a kill volume, remove either | `AddVolume {frame, kill}` (with `kill`, the volume and a kill trigger naming it in one step), `RemoveVolume(kind, index)`; `Delete` on a selected volume | the Scene tab's Volumes menu, the inspector's Delete and a kill trigger's Remove, the Delete key | `volume.add`, `volume.remove` |
| Rename a level thing for scripts | `NameObject {block, index, name}`, `NameVolume {index, name}`, `Encounter(Set)` | Rename in the Level outliner offers to update references for squads and trigger volumes | `names.set {kind, index, name, preview?, update_scripts?}`, `names.list` |
| Set fly speed | `SetFlySpeed` | viewport toolbar, wheel while flying | `view.camera {fly_speed}` |
| Show or hide viewport layers | `SetLayers`, `SetOverlay` | World’s View menu, View > Halo 1 overlay | `view.layers` |
| Choose what the level is drawn with | `SetLighting` (a look of the game's renderer: Game, Flat, Lightmap only, Collision; it applies to whichever picture shows) | the View menu's Shading rows | `view.lighting {lit?, mode?}` |
| Navigate tag fields | `Navigate` | inspector links and breadcrumbs | `nav.go`, `nav.back`, `nav.forward` |
| Undo, redo | `Undo`, `Redo` (the front document: the tool's, or the tag tab in front), `UndoDoc(doc)`, `RedoDoc(doc)`, `UndoIn(tool)`, `RedoIn(tool)`, `StepModel { undo }`, `Steps { undo, count }` | Edit menu, keys, every editor's Undo and Redo button, the lists held behind the toolbar's | `doc.undo`, `doc.redo` |
| Save | `Save`, `SaveMapAs`, `SaveHopper(As)` | File menu, shortcuts, prompt | `doc.save`, `doc.save_as` |
| Open as Tag data | `OpenFields {asset, map}` | a Browser tag row's menu, **Tag data** in Edit's **Open with** | `shell.open {asset, tab: "data"}` |
| Drop a source file on a package | `DropFile {file, package}` | a WAV, a PNG or a model YAML dropped on the window: the package is the one the Browser's Packages root shows or has selected, else the edit target | `asset.drop` |
| Where used, Show edits | `WhereUsed {asset}`, `ShowEdits {asset}`, `ClearBrowse` | a Browser row's menu, the header's **Links** menu, the Browser view's **Clear** | `asset.where_used`, `asset.edits` |
| A Forge map variant's field, its things, its save | `Forge(ForgeAction::{Set, Place, PlaceMarker, Move, Rotate, SetProperty, Delete, Export, Refresh, Play, Save, Select})`, `UndoDoc(Doc::Forge)`, `RedoDoc(Doc::Forge)` | the Forge variant window's field boxes, rows, Delete and Start in Forge, the header's Undo, Redo and Save | `forge.variant.set`, `forge.variant.place`, `forge.variant.move`, `forge.variant.rotate`, `forge.variant.delete`, `forge.export`, `game.start {forge}`, `forge.variant.save`, `doc.undo`, `doc.redo` |
| The Live account and a variant's upload | `Live(LiveAction::{SignIn, SignOut, Menu})`, `Forge(ForgeAction::{Preview, Upload})` | **Tools > Live account** (the sign-in boxes, or your gamertag, **Sign out**, and **Playlists** for a Live admin), the Forge variant window's **Sign in to Live**, **Preview** and **Upload to Live** | `live.sign_in`, `live.sign_out`, `forge.upload`, `live.status` |
| Command pane | Document, placement, scope and panel navigation, menu commands and registered API actions; what matches nothing goes to the agent | Cmd/Ctrl+K or Cmd/Ctrl+P, the assistant's row | `command.list`, `command.run`, `shell.command` |
| Playlist edits | `EditPlaylist(PlaylistEdit)`, `SetEntryVariant`, `PlaylistLive(PlaylistLiveAction)` | the Playlists page: its cards, its pickers, the kinds of an unused slot, the old playlists, and its Live pane | `playlist.set`, `playlist.entry`, `playlist.entry_variant`, `playlist.live.*` |
| Menus and HUD | `Menus(MenusAction)`: the view, the screen, what it is drawn at, the walk, mends, an icon or a part of the kit put on it | the page Menus and HUD | `menus.*` |
| UI screens | `UiPick`, `UiPress`, `UiBrowse` | the page Menus and HUD | `ui.pick`, `ui.press`, `ui.select_folder` |
| UI screen edits | `UiEdit(EditAction)`, `UndoIn(UiScreens)`, `RedoIn(UiScreens)` | the page Menus and HUD: canvas drags, handles, nudges, inline text, Selected section and Save | `ui.select`, `ui.move`, `ui.set_rect`, `ui.set_text`, `ui.hide`, `ui.duplicate`, `ui.set_string`, `ui.revert`, `ui.undo`, `ui.redo`, `ui.save` |
| Playtest | `play::playtest::decide` | F5, Play button, Game menu and confirmation dialog | `game.play {confirm?, prompt?}` |
| Playtest settings | `play::pair::Bridge` | World and Playtest Setup, Game menu and spawn picker | `game.settings {sandbox?, physics?, loadout?, spawn?, pause_while_editing?, keep_game_loaded?, game_start?, warm_up?, live_world?, game_audio?}` |
| Level checks | `app::play_check` | World > Playtest > Level checks | `play_check.start`, `play_check.state`, `play_check.stop`, `play_check.show`, `play_check.open`, `play_check.visit`, `play_check.picture`, `play_check.known` ([pages](../level-checks.md)) |
| Live selection | `play::select` | click a live object, Aim select in the bar or Game menu | `mirror.pick`, `mirror.aim_select` |
| Shared camera and player moves | `play::presence` | viewport camera menu, T and Shift+T | `mirror.camera`, `mirror.player` |
| Game link | `play::pair::Request` | game link bar, Game menu and Game panel | `game.list`, `game.connect`, `game.disconnect`, `game.play`, `game.stop`, `game.need`, `game.cost`, `game.control`, `game.possession`, `mirror.control`, `game.edit`, `game.grip`, `game.vr` |
| A tag tried in the game | `play::try_it::Op` | the tag page's Drive, Fire and Damage | `preview.try`, `preview.do`, `preview.stop`, `preview.state` |

The Playlists page's text, weights and player counts are written as they are
typed or dragged, inside `HopperSession::edit_with`, so a run stays one undo
step (merged under the field's key) where the API's `playlist.set` is one
step per call. Everything else on the page is a `PlaylistEdit`.

The tests check that the window's path and the API's path make the same
document: the same scenario changes and byte-identical saved maps for a
dragged field against `scenario.set`, and equal playlists for the row
buttons against `playlist.entry` (`api::tests::the_window_and_the_api_make_identical_documents`).
Tag edits are the Tags tool's own `TagAction`s, so they are the same by
construction.

## Documents

A `doc` param names one: `map` (the scenario tool's map), `tags` (the
Tags tool's edits to the same map: their own undo stack; they save and
diff with the map), `playlists`, `ui`, `hud` (the HUD tool's
map: its widget edits, with their own undo stack and save), `scripts`
(the Scripts tool's view of the open map: read only, never dirty, and
`doc.save` and `doc.save_as` refuse it; its undo stack is the compiles,
as `script.undo`'s). Without one, a `doc.*` call means the tool shown, and `doc.save` the
document in front, as Save in the window does.
`doc.list` says, for each, whether it is open, its name, dirty, and
whether it can undo and redo. An open tag tab (below) is a document too:
its id is a `doc`, and `doc.list` lists it after the tools' documents.

### Document tabs

Every open document is a tab of the shell's state (`app/shell.rs`), listed
by `shell.tabs`. The strip below the global bar switches documents and
ends with **Open level**. The global bar shows followed links as breadcrumbs,
and **View → Home** opens Home.

A tool's document (`map`, `playlists`,
`ui`, `hud`) gets its tab when its tool opens it and loses it when the
tool closes it. A tag of the open map gets a tab from `shell.open` or a
double-click on a Library row; its id is its `group:path`, as `tag.*`
takes it, and its editor is the one its group's row of the kind registry
names (`tag.kinds`): a bitmap opens on the Picture screen, the scenario tag
is the map's own tab, the rest open in the Tags tool's field panel. A
tag tab belongs to the map it was opened on and closes with it.

Each tab has its own undo stack:

- **What it holds.** A tag's steps in the order they were made, wherever each is kept: its writes in the map's tag document (`TagDoc::undo_tag`), a sound's mouth curves (`sound.mouth`), a bitmap's pixels and shape (`bitmap.*`), an animation graph's documents (`anim.*`).
- **Order.** Two tag tabs undo and redo their own in any order, and a new edit drops its own tag's redo and keeps the others'. Undo takes the newest step not undone. Redo takes the oldest undone one, unless a newer step of the document was made after it was undone: that step made it wrong.
- **Refusal.** An undo is `REFUSED` while a later edit of another tag writes the same bytes, or both added strings; that one is undone first.
- **Which stack.** Undo and Redo in the window, and every editor's Undo and Redo button, take the front tab's stack while the Tags tool shows its tag, or the picture's own while one is in front; else the tool's.
- **The map.** `{"doc": "map"}` and `{"doc": "tags"}` name one stack: the placement edits and the tag edits of the open map in the order they were made, by the same rule. While a map is browsed, `"tags"` is the browsed draft's own stack.
- **The models.** `{"doc": "model"}` is what a model's page steps, whatever is in front (`Action::StepModel`, `App::model_step`): the edits of the meshes (`model.wrap.set`, `mesh.op`), the map's and the pictures', in the order they were made. A wrap edit and what it painted are one step. `{"doc": "bitmaps"}` and a picture's own tab take that step back too while it is the meshes' newest, and are `REFUSED` with this call named when it is not. There is nothing to save by that name.
- **Names.** `doc.undo` and `doc.redo` without a `doc` answer the names of the steps left each way, `undo` and `redo`, the next one first and at most 15. `steps` takes that many at once and stops at one that is refused.
- **Closing.** Closing a tag tab keeps its edits: they are the map's, saved or dropped with it.

| Method | Does |
|---|---|
| `shell.tabs` | a pure read: it syncs and starts nothing (the window's frame keeps the tabs). The tabs in order, the `front` one (null when Home is in front, with `home` true), the `scope` shown, the [Library](agent-api-workspace.md#layout) under `library` (`open`, `width`, `scope`) and the `body` the last frame drew under the bar (`page:home`, `scripts`, `cinematics`, `bench`, `dock` or a page of its own, `page:session`, `page:rendering`, `page:objects`, `page:devices`, `page:games`, or a tool's `page:make`, `page:history`, `page:shortcuts`, `page:new-asset`, `page:generate-lightmaps`; null before any frame; `Frame::body_drawn`, set in `ui/frame.rs`); the frame's description under `frame` ([frame.md](../frame.md#pages-and-focus): the front page, the body it draws and the window draws, the logical strip with Home (`home`) always first (its tab is visible on Home, Games and the Guide), World pinned next while a level is open and the other link pages (`session`, `rendering`, `objects`, `devices`, `imports`, `games`, `vr`, `films`, `packages`, `strings`, `fonts`, `controls` and the tools' `make`, `history`, `clouds`, `shortcuts`, `new-asset`, `generate-lightmaps`), the focus history and the frames whose drawn body disagreed); per tab its `doc` id, its stable `key`, `kind`, `title`, the `tool` it shows in, `dirty`, `can_undo`, `can_redo`, and for a tag its `editor`, `tab` (the tab it opens on: `data` when opened as Tag data, else the kind tab's id, as `tag.view` names it), `id`, `group`, `map`, `preview` (the preview tab, which the next preview takes) and `scope` (`map`, `all`, or null when the map may not write the tag) |
| `shell.front {tab?}` | the `front` tab, `home` or a document tab's id, the `home` flag, the `tool` shown, the `scope` (the layout the front tab picks, read only: no call sets it) and every tab's id in `tabs`, `home` first. With `tab` (`doc` names the same), brings that one forward as a click on it does: `home` brings Home forward and leaves every document open; a document id is `shell.focus`. An unknown tab is `INVALID_PARAMS` and lists the open ones |
| `shell.state` | `tool` (the tool shown) and each panel the window draws for the scope and tool shown, by its window id (`panel`) and tab `title`, with its `state` before its own content: `ready`, `loading`, `empty`, `error` or `stale`. A state that is not `ready` has its one line in `text`; `loading` adds `fraction` (null when the share done is unknown) and `cancel`, `error` adds `why`, an `empty` the window draws as nothing (a panel beside it asks for the same thing) adds `quiet: true`, and `action` is the one command the state offers, as `{id, label}`. Read from the document state alone (`App::panel_state`), so it answers the same headless ([studio-redesign.md](../studio-redesign.md), "States") |
| `shell.theme {theme?}` | Reads the saved choice or sets `dark`, `light` or `system` for this person. Returns `{theme,effective}`. The effective colour scheme is `dark` or `light`. A host with no system preference uses dark. |
| `shell.capture {theme?, size?, scale?, frames?, settle?, settle_timeout_ms?, out?, menu?, components?, items?, paint?, pose?}` | draws the shell for the open state at `size` points (default 1440 x 900) and `scale` (1, 1.5, 2) through the same offscreen frames as the UI quality gate ([ui-quality-gate.md](../ui-quality-gate.md)), waits for the renderer's picture where the World shows it ([level-view.md](../level-view.md#who-reads-the-picture)), writes the PNG (`out`, by default under `studio/shell` in the cache directory; refused inside a Git checkout) and answers `windows` (the windows drawn), `panels` (each docked panel with its `rect` and `width`), `items` (each labelled widget with its `label`, `window` and `rect`; `items: false` leaves them out), `body` (as `shell.tabs`), `widgets` and `findings`: each widget that overlaps another, is cut by its window's or the screen's edge, or lies where nothing scrolls it into view. `menu` (`file`, `edit`, `view`, `level`, `tag`, `game`, `animate`, `tools`, `window` or `help`) opens that menu in the capture only ([frame.md](../frame.md#menus)). In serve mode `{"theme":"light"}` uses Light for this picture alone. The field also takes `dark` and `system`. The window refuses a capture override. Use `shell.theme` before a window capture; `NO_GPU` with no renderer |
| `shell.open {asset?, tab?, tag?, map?, page?, discard?, preview?}` | opens the tag and shows its editor on the next frame, or brings a map's tab forward. With `map`, that map opens first (refused over unsaved edits unless `discard`). `asset` takes a `tag:`, `voice:`, `item:` or `package:` id. A package opens in the `package` tab. A voice opens on Setup while it has no dataset. A package item opens the editor of what it builds, with `item:` tab IDs for scripts and variants. A local authored tag, WAV or model can open in a source tab before its tag is available in a map. An item with no editor of its own (a playlist fragment, a wave set) opens its package's tab and the log says why, naming its file. `forge:<map>:<file>` opens a Forge map variant. With `tab` `data`, a `tag:` asset opens as Tag data (the Browser's **Open as Tag data**): its tab shows the field panel in place of its group's editor, a bitmap's leaving the Textures canvas and a sound's the sound editor, and says `editor: tag_data_panel` and `tab: "data"` until the tag is opened without `tab` or the tab closes; a scenario and an asset that is no tag are refused. With `preview`, a `tag` opens in the preview tab as a single click in a tag list does ([frame.md](../frame.md#opening-tags)). `page` opens a page by its key as `shell.tabs` lists it under `frame.strip`, and takes nothing else. It runs the menu rows' and the strip's own open (`App::open_page`, `Action::OpenPage`), and there is one of each page, so an open page comes forward: `home`, `world`, `scripts`, `cinematics`, the link pages `session`, `rendering`, `objects`, `devices`, `imports`, `games`, `vr`, `films`, `packages`, `strings`, `fonts`, `controls`, `textures`, the single tabs `ui`, `hud`, `playlists` (a Live admin's, else `REFUSED` with `why: not_admin`), `rules`, `skulls`, `campaigns`, `game-variants` and `game-content` (opened empty with nothing in them), `game-content:<kind>` (Game content showing one kind of row), `game-type:<game type>` (the game type page on that game type, through Save, Discard or Cancel when the script has edits), `scripts:<map>`, `cinematics:<map>` and `sky:<map>` (the open level's only), an item's id (`tag:`, `package:`, `item:`, `voice:`, `forge:`, `film:`, `shot:`, `clip:`) that opens where any other link to it opens, an open tab's key or id, or a tool document's name (`forge`, `package`) that opens it. None needs a game, headset or screen ([frame.md](../frame.md#pages-and-focus)). An unknown key is `INVALID_PARAMS` with the strip's keys; a page that cannot open now (World with no level) is `REFUSED`. `page: "tags"` focuses the sidebar search and keeps the front page. With `page` the call answers `library`, `page` (the key in front), `front` (the tab in front, null for a link page), `home`, `tab`, `frame` (as `shell.tabs`) and `log`; otherwise the `tab`, the `front` and the `log` |
| `shell.focus {doc, at?}` | brings a tab forward: its document shows in its editor. `at` puts the tab in that gap of the strip, as a drag of it does. A page that is no document (`history`, `world`) goes by its key of `frame.strip`, and answers `frame` with `tab` null. `tab` names the same as `doc`, as in `shell.front` and `shell.close` |
| `shell.split {page?, side?, end?}` | two documents at once ([frame.md](../frame.md#two-documents-at-once)): stands the page `page` (a key of `frame.strip`) at `side` (`left`, `right`, `top`, `foot`) with the page in front beside it, and `end` gives the page in front all the room. The front stays; the page in front named itself stands the document used last at the other side. Answers `front` and `split`: `page` (the one that rests), its `side` and `share`, and `why` the page in front has all the room, null while both are shown. The windows of the half that rested first end on `-2` |
| `shell.close {doc?, tab?, page?, discard?}` | closes a tab: a tool's document closes (`UNSAVED` over edits unless `discard`), a tag's tab closes keeping its edits. Closing the front tab brings forward the most recently used tab left open, then World, then Home; a tab behind the front, or any tab while Home is in front, closes without moving the front. `home` and `world` return `REFUSED` because both are pinned. `scripts` and `cinematics` close those tabs of the open level. The scenario closes as `map`. `tab` names the same as `doc`. An unpinned link page's key (`session`, `devices`, `films`, ...) as `doc`, `tab` or `page` takes the page out of the strip, as its **Close page** does, and the page under it shows again; the answer is `closed`, `page` (the key in front) and `frame` |

`shell.press {do, in?, size?, scale?, out?}` presses and types in the shell as a person does, for what no call reaches (`api/shell_press.rs`). It is there in `h2studio --serve --isolated` alone; a window a person has open, and a serve that is not private, answer `REFUSED` and say so. `do` is steps with `;` between them, those of `--do` ([headless-screenshots.md](../editor/headless-screenshots.md)):

| Step | Does |
|---|---|
| `click`, `rclick`, `dclick`, `hover`, `move` `<target>` | the mouse on a part |
| `down`, `up`, `drag <target> => <target>`, `wheel <dy>` | a drag, the wheel |
| `reveal <target>` | turns the wheel until the part shows whole |
| `type <words>`, `key [<modifier>+]<name>[*n]`, `hold <key>`, `release <key>` | the keyboard; the modifiers are `cmd`, `ctrl`, `shift` and `alt` |
| `until <target>`, `gone <target>` | waits, at most 20 seconds, until the part is drawn or is not |
| `wait <frames>`, `sleep <ms>` | waits |

An open menu and the words in a search box are the shell's own and last for the call, so what belongs together is one script. What the presses did to documents and settings stays, a question they raised too. The answer has `did`, the `words` and `items` (`{label, window, tip?}`; the last line of a tip says why the part is off) of the last frame, those of one window with `in`, the `windows`, what the `log` said meanwhile, and `findings`, `settled` and `pending` as `shell.capture` has them. `out` keeps the last frame, that of a refused script as well. A step that cannot be done is `REFUSED` with its number and the words on screen, and `data` has `did` and `words`; the steps before it stand.

A tab's id is one form: a tool document's name (`map`, `variant`, `playlists`, `skulls`, `campaigns`, `game-content`), `voice:<id>`, `material:<number>` (`shader.graph.list`), `item:<package>:<n>` or a tag's `group:path`; its `title` is what the tab says (`Game content`).

On a private serve session, `shell.capture {"components":"compact","size":[900,640]}`
draws a sample of the native controls without opening a document. Use
`comfortable` for the regular density. The result keeps the shell capture
schema, including window bounds and layout findings.

Only one of
`components`, `menu` and `chat` can be set. The window refuses a component
capture because it draws the active workspace.

With `settle_timeout_ms` in serve mode, `shell.capture` checks readiness on
the frame drawn at the requested size and scale
(`api/shell_capture.rs`). It waits for the minimum `frames` and two quiet
frames while it checks visible loading states, work that requests another
draw, and the renderer's current World frame and BSP picker pictures where
shown. Continuous preview animation can continue in a ready page.
`settled` reports whether the frame was ready. `settle_ms` measures the
wait in milliseconds before writing the PNG. `pending` lists work still
in progress, and `errors` lists terminal states shown on screen or reported
by the level renderer. The wait budget is 1 to 120000 ms, checked between
frames; a first frame that uses all of it is drawn once more, because a page
lays out its panes by what it read the frame before. A timed-out call still writes the frame and answers the layout
findings. A component catalogue has no page work and answers
`settled: true`, `settle_ms: 0` and empty lists.

In serve mode, `paint: true` adds `paint: {size, text, boxes, structures}`
from the frame written to the PNG, including when the call keeps a
timeout frame. Measurements use points at every capture scale. Rectangles
read `[left, top, right, bottom]` and colours read `[r, g, b, a]` with
byte channels. The `group` on a sample names its Dear ImGui draw list or
window. The field is independent of `items`.

| Paint sample | Fields |
|---|---|
| Text | `text`, `rect`, `role`, `group`, `family`, `size`, `weight`, `ink`. `background` is available over a recorded opaque solid fill in the same list. |
| Box | `rect`, `role`, `group`, and `fill` or `line` where painted. Two-colour fills also have `fill_end` and `gradient` (`down` or `across`). |
| Structure | `role`, `label`, `rect`, `group`, and point values in `metrics`. List rows supply `name_inset`, `right_gap`, and `arrow_inset` or `icon_inset` for the slots they use. Form rows supply `label_width`, and `field_height`, `field_width`, `field_gap` and `right_gap` when the field has bounds. Both supply `row_pitch` between consecutive rows on the same grid. A measured form group supplies `before_gap`, `after_gap` and `left_gap`. Bands and field wells supply their bounds. |

Paint reports the kit's text runs and rectangular primitives, and square
fills from Dear ImGui draw lists. Text and box bounds are clipped to the
viewport and their draw list. Font family and weight describe the
selected kit face, which can use fallback glyphs. Native widget internals
outside the kit's measurement calls, active or password input contents,
textures and occlusion by other windows have no paint measurement.

An isolated serve capture accepts `pose`.

| Field | Effect |
| --- | --- |
| `focus` | Bring a pane forward and give it focus by pane ID. |
| `closed` | Close these dockable pane IDs for the capture, then restore the layout. The focused pane must stay open. |
| `scroll` | Bring a `target` (exact kit caption or ID) to `align` (`top`, `middle` or `bottom`). An optional `window` name substring narrows the target. |
| `folds` | Apply each `{target, window?, open}` to its band or row. |
| `lights: true` | Draw the stand-in for the three resting window controls. |
| `home_tab: false` | Leave the pinned Home tab out of the picture when another document is in front. The open tabs in Studio stay as they are. |
| `front_page: "history"` | Require that page in the captured frame. A mismatch appears in `pose.problems`. Use a page key from `shell.tabs`. |
| `options: true` | Draw the shortcut labels and menu mnemonics shown while Option is held. |
| `pick` | Preview a `target` by exact choice ID or caption in the `picker` (`open` by default, or `weapon`). The choice stays unconfirmed. |
| `weapon` | Open the `field` (`primary` or `secondary`) weapon picker in the Play setup popup, with an optional `query`. Open the parent with `shell.dialog {id: "play-setup"}`. |
| `colour` | Open a real colour field by exact `target` caption or ID and optional `window` substring. `mode` is `popup` (default) or `pinned`. `stop` is a zero-based gradient stop, and `at` is the optional floating top-left position in points. |
| `shortcut` | Stage a key capture clash on the open Shortcuts page. `context` and `key` identify the command by its standard binding. `conflict` is a chord that already clashes, for example `{context: "scene", key: "G", conflict: "F5"}`. No binding is saved. |

| `package_move` | Open the native Move to a package dialog for a saved change from `from`. Choose an existing package with `to` or activate the inline name field with `new_name`. The move remains unconfirmed. |
| `close_level: true` | Ask to close the unsaved level and draw its confirmation. The level remains open with the action held. |

Missing, ambiguous or unreachable targets appear in `pose.problems`.
A request with `paint` or `pose` answers `state` with visible tabs and
their front and dirty flags, visible panes with point rectangles
`[left, top, right, bottom]`, focused pane, selection, menu, popups, level,
tool, lights and the observed pose controls. `state.scroll` describes the
observed target, scroll offset and alignment error in points when a
named scroll is requested. An isolated capture also
adds its game stand-in status.

In the window `shell.capture` waits for the window to draw three frames after the call (`app/window_capture.rs`, `SETTLE`) before the one it writes, so a dialog or window a call just opened, or a menu item it just ran, is in the picture.

### Dialogs

| Method | Does |
|---|---|
| `shell.dialogs` | Every registered dialog and picker with whether it is open, as `{dialogs: [{id, label, about, open, window}]}`. While a question about [unsaved changes](#unsaved-changes) waits it is the first: `{id: "unsaved", open: true, asks, unsaved}`, its words and what is not saved. While a package file that was read waits for an answer, `{id: "package-import", open: true, asks}` is listed too. The popups are `play-setup`, `command-bar`, `new-map`, `export-level`, `new-tag`, `bring`, `scenarios` (Open), `open-package` (Open on Packages) and `about`. The [tool pages](../frame.md#tool-pages) and Games (`imports`) are in the same list. About draws in the window and in a headless capture. |
| `shell.dialog {id, open?, fields?}` | opens (`open` true, the default) or closes a dialog, as its menu item and its Cancel do (`app/dialogs.rs`). `new-map` takes `fields` `{name?, kind?, starter?, replace?, bring?}` (`kind` multiplayer or campaign, `starter` a `map.templates` name). `map.new` runs the build. `export-level` takes `fields.target` (`this` by default or `xbox`) and opens the preview without saving. With the Xbox target open, `map.check` returns the finished checklist. `scenarios` accepts `fields` with a text `query` and `tab` (`levels`, `tags`, `recent` or `browse`). `open-package` accepts only `query` and opens on Packages. Both queue the picker for the next frame, including `shell.capture`. `unsaved` and `package-import` can be closed, which is Cancel, and not opened (`REFUSED`). An unknown id is `INVALID_PARAMS` naming every id. Answers `{id, open, queued}` |

For **Bring into**, use `shell.dialog` with
`{"id":"bring","fields":{"tag":"weap:objects\\weapons\\rifle\\battle_rifle\\battle_rifle","text":"coagulation","count":true}}`.
The tag is a group and path. The optional text names the donor level.
With `copy:true` the same dialog opens **New from this** and the text
sets the new tag path. Without text the dialog suggests a path for a
copy or looks for a donor on Count. The optional `count:true` runs the
preview and shows anything that blocks writing. The call writes nothing.
`{"id":"bring","open":false}` closes either form.

The window's buttons run the same switches
(`app::dialogs::tests`, `api::tests::shell_tests::shell_dialogs_open_and_close_each_dialog`).

The window's commands run the same ones (`Action::OpenDoc`,
`FocusDoc`, `CloseDoc`, `UndoDoc`, `RedoDoc`), so the window and the API
leave the same tabs
(`api::tests::shell_tests::the_window_commands_and_shell_calls_leave_the_same_state`,
`headless::tests::the_tab_strip_clicks_and_shell_calls_leave_the_same_state`).
Short forms: `tabs`, `focus <doc>`, `close <doc>`.

`doc.save_as` takes a path.

| Call | Writes |
|---|---|
| `doc.save` on a game type script or playlist | the edit target, as a package item; returns `{saved: true, path, edit_target}`. A playlist whose file has map variants beside it for another version of the file is `REFUSED` with `data: {why: "map_variants_mismatch", path}`, by `doc.save_as` too, until the call has `replace_map_variants: true` |
| `doc.save {}` with an asset, a material, a voice or another document in front that is no tool's | that document, as Save in the window does; returns `{saved: true, doc}`. `REFUSED` when it has nothing to save. `{doc: "map"}` still saves the level |
| `doc.save` on a base map | the tag edits are already lines in the edit target (`app::edit_target`), the level geometry goes in as its map patch, the placements as the level document ([level-document.md](../../../tools/scenario-edit/level-document.md)) and the plants and the flocks as theirs ([plants-document.md](../../../tools/scenario-edit/plants-document.md), [creatures-document.md](../../../tools/scenario-edit/creatures-document.md)); returns `{saved: true, edit_target}`. Level geometry that waits for **Allow unverified geometry writes** is in `not_saved` and keeps the map unsaved; with nothing else to save the call is `REFUSED`. Edits a package cannot hold (encounters, areas and the rest of `App::edits_beyond_lines`) are refused by name and the map stays unsaved: `doc.save_as` writes the whole map (`App::save_to_edit_target`) |
| `doc.save` on another map | the target `App::save_target` chooses: the open package, the file the last `doc.save_as` wrote, or the edit target. **Export map for this game...** writes a copy and leaves it |

A write with no package goes to Unsorted (`scratch`) and answers `package: "scratch"`; nothing asks for one. Field writes through `tag.set` stay in the document until packaged or discarded. The API keeps map outputs outside Git checkouts and uses a destination separate from the base source. Renders (`ui.render`, `view.snapshot`) default to `studio/` in the cache directory and refuse paths in Git checkouts.

`ui.render` draws the screen `ui.pick` shows, with the edits made on it in the open `mainmenu` map. To render a retail screen as a package's retail edit file designs it, open `mainmenu`, pick the screen, run `ui.apply_edits {file, art?}` and then `ui.render`. `ui.apply_edits` puts the screen back to the loaded map and makes the file's edits in order, so one session renders several designs one after another.

A bitmap's `set_rect` gives its top and left only (its size is its image's), as the package build reads it. `set_list_rows` sets how many rows the picture shows and `set_list_y` sets the vertical anchor of the first list in pane 0. `art` maps an image index the file's `set_image` edits name to a PNG, for art a package appends to a bitmap, which the disc's bitmap lacks.

A list our hooks fill is drawn with its hooked rows: the Xbox Live hub's list shows `custom_games::Menu::layout`'s rows (`Menu::ALL`, the first focused) in the game's `Menu::shape` (rows shown and `pitch` for that count; eight rows at 21 apart, five at 37), through `preview::hook_list`. `$RUSH_KEEP` is where a render of a design goes when it is for the user: `{"out":"$RUSH_KEEP/<name>.png"}`.

`doc.diff` is what a save would write against the document as opened:

- **Map:** each patched run with its address and the blocks that grew. Placement patches identify the block, entry and fields; a removal's count word shows as `count`. BSP patches also carry a `bsp_region_offset`, the map-relative file offset of their region.
- **Playlists:** which playlists changed and how.

`source.maps` returns `map_entries` for the open Halo 2 source and `halo1_maps` for the read-only Halo 1 source. Each entry has the file stem (`map`), display name (`label`) and section (`group`).

It also lists what the Open level picker offers from the disc folder (`content.sources`'s folder), by the games' finders: `level_sources` has one row per source (`id`, `game` key, `game_label`, `source` slug, `edition`, `path`, `levels`, and `state`, `availability`, `opens`), and `levels` one row per level (`game`, `source`, `edition`, `mode` of `campaign`, `multiplayer` or `shared`, `map`, `label`, `path`, and the source's `state`, `availability`, `opens`). `state` is the install state: `installed`, `stale`, `new`, `installing` or `unsupported`; `availability` folds it to `installed` (up to date), `available` (detected, to import or update) or `unsupported`; `opens` says Studio opens the source's maps. `levels_scanning` is true until the folder's first look lands (`content.sources` with `wait` holds for it).

- The groups in those arrays are `multiplayer`, `campaign`, `other` and `shared_and_menu`, in that order. Each section is sorted by display name. A level's `label` is its name in Studio ([A level's name](../design/games.md#a-levels-name-and-picture)), and its file name when nothing names it.
- `map_pack` and `packages` entries also report `group` (`map_pack`, `packages` or `halo1_sandbox`) and use display-name order within each group.
- `maps` remains the array of Halo 2 file stems in source order.

Use [`campaign-evolved.open`](campaign-evolved.md) for a single container or
[`campaign-evolved.scan.open`](campaign-evolved.md#live-folder-scans) to watch a folder load.
Poll `campaign-evolved.scan.state` with the last cursor for new rows.

## Command pane

Cmd/Ctrl+K or Cmd/Ctrl+P opens the command pane. Its prefixes and keys are in [component-kit.md](../component-kit.md#command-pane).

| Method | Input and result |
|---|---|
| `shell.dialog {id:"play-setup"}` | Open the current map's [Play setup](../playtest.md#play-setup) in World. `game.settings` changes the choices. |
| `shell.dialog {id:"scenarios", fields:{query?}}` | Opens the level list on a search. Use `open-package` for the Packages list. Neither opens the selection until the user acts. |
| `shell.dialog {id:"command-bar", fields:{query?}}` | Opens the command pane on a query. No result runs and nothing is sent. Use `shell.capture` to inspect it and `open:false` to close it. |
| `shell.command {text, ask?}` | Runs the first match and answers `{ran, label, kind, result}`. A miss is `REFUSED` (`no_match`), and nothing is sent. With `ask: true` a miss asks the [assistant](../assistant.md#the-command-pane) and answers `{sent: {conversation, new, queued, panel}}`. Empty text gives `INVALID_PARAMS`. The assistant's own socket gets `REFUSED` (`owner_bar`). |
| `command.list` | Pass `query` and optional `limit` (default 80, maximum 500). The [command index](../command-pane.md) orders all kinds together. Only `>` includes registered actions and only `?` includes shortcut help. Pass `in` to search a tag's fields by id, name or `group:path` in the level shown. A missing tag gives `INVALID_PARAMS`. Pass `users_of` with `group:path` for referring tags. This needs the Index. The reply contains `entries` and an optional `warning` for an incomplete library. Each entry has `id, kind, label, detail, shortcut, enabled, fields`. Settings include `on` and fields include `field: {tag, crumbs, value, type, path, on, matched}`. The window adds its own assistant row. |
| `command.run` | Pass the selected `id`, the original `query` and any `in` or `users_of` scope. Pass method arguments in `params`. The reply wraps the answer in `result`. Validation and unsaved-edit errors propagate. The assistant's socket gets `REFUSED` for owner decisions (`owner_only`). |
| `shell.panel` | `problems`, `jobs` (Output), `changes`, `review-drawer`, `console` and `chat` dock at the foot of the page in front. `patches` opens Edits for the game in Running game, `review` opens proposals in History, and `packages` opens the working package. `imports` opens the [Games](../design/games.md) page. Pass another `panel` id to show its layout and focus its dock tab (`assistant` opens the Assistant pane). For `assistant`, `connections:true` opens Connections, `connections:false` returns to the pane, and `conversation` selects a loaded id from `assistant.list` without sending anything. With `console`, an optional `query` (one line, at most 4096 bytes) selects Game and fills its prompt without submitting it. The panels that are the open level's own tabs (`outliner`, `scripts`, `playtest`, `cinematics`) choose that tab, and are `REFUSED` with no level open. Returns `{panel, scope}`. |
| `shell.menus` | Lists the command catalogue ([frame.md](../frame.md#menus)) as `{items: [{id, menu, group?, label, explain, shortcut, kind, enabled, why?, on?, current, methods?}]}`, in menu order; `on` is a switch's mark. `kind` is `window` (queued for the window's next frame, or run at once with no window where it changes only what ick keeps; otherwise its `why` is the one the window reported), `bar` (runs at once) or `method` (an agent-only row naming its calls in `methods`). `why` is null while an item can run and says why it is off otherwise: the same words as the menu tooltip and the command pane's reason, so every off item has one. `current` marks the row whose page is in front. `play` is the Play bar as it reads ([frame.md](../frame.md#the-play-button)): `{words, place, game_type, coming: {percent, left_s, line} \| null, ways: [{id, words, chosen}], places: [{id, name, state, chosen}]}`; `left_s` is null where the time left is not known. `menu` filters by a word of the menu's name, `match` by id or label. Cut, Copy, Paste and the system's items are not listed. |
| `shell.menu` | Pass an `item`, its id or its label in any case. An id the menus had before resolves to its command (`game-modes` is `game-content`). A window item is queued for the next frame (`{queued}`). One that changes only what ick keeps, such as folding the panes, locking the layout, when the game starts or Guilty Spark's box, runs without a window too (`{ran}`, `app/commands/own_items.rs`); the rest are `REFUSED` without one, and all are while unavailable; a bar item runs at once (`{result}`), `REFUSED` with the editor's reason when it needs a level and has none (`Open a level first`). `maps` opens the level picker for `shell.capture` or in a window; `account` answers `live.status`. `play-ways` opens Play's menu and `play-where` the box of places beside it (`{opened}`), for the next frame or `shell.capture`; `play-ways` with `pick` (`walk`, `round`, `watch`, `forge`) makes that way what Play does on this level and starts it. A place is picked with `device.target`, and only a person links a device. An unknown item is refused naming every valid id. |
| `ai.ask` | Receives `{prompt}` and returns `NOT_YET`: the benches' model reads are planned ([benches.md](../benches.md)). Conversations are the [assistant](../assistant.md)'s. |

`shell.panel {panel, pinned?, size?}` also operates the pane's pin and
grip. With either option present, pass a pane ID from `layout.get` after
drawing the page. The foot panes also accept their IDs before the first
frame. `pinned: true` docks the pane in front and `pinned: false` puts its
place away, on the next frame.

`size` sets the pane's width at the side or
height at the foot, in points, with an 80-point minimum. `size: null`
restores its usual size. The pane fits into the room available when drawn. A
locked layout refuses size changes.

The reply is `{panel, place, size, pin_queued}`, where
`pin_queued` is the requested boolean or null. Use `shell.capture` to draw
the next frame in serve mode and `layout.get` to read the resulting geometry.

For example, `command.list {"query":">shell.front"}` includes `method:shell.front`. Call `command.run {"query":">shell.front","id":"method:shell.front","params":{"tab":"home"}}` to show Home.

`ui.palette {query, run?}` provides indexed access to maps, tags, packages, items, voices, placements and editor commands. It returns `{entries, totals}` with at most 20 `{kind,label,detail}` entries per kind and untruncated totals. Pass a zero-based `run` index to execute an entry and receive `ran`; an invalid index returns `INVALID_PARAMS` and unsaved edits return `UNSAVED`.

## The design system

`ui.components` returns the catalogue of `content/ui/design.yaml`
(`ui_kit::components::catalogue_json`): `components` (each with `name`,
`role`, `font`, `colour`, `justify`, `variants` and its `specimen` page),
`layouts` (each `layout.<name>` page with its `kind` and `states`),
`palette` (`{name, rgb}`) and `fonts` (role to font index).

`ui.consistency {screen?}` checks our screens, or one, in every state
against the design system (`ui_kit::consistency::check`;
docs/extensions/game/ui-builder.md "Consistency") and returns
`{findings: [{screen, state, ids, rule, text}], checked}`: the findings
`consistency::ALLOWED` doesn't excuse, and how many screen states were
checked. A screen not in `NAMES` is `INVALID_PARAMS`.

Both read the kit
alone: no disc and no window state. The rules include the pattern rules
(`button`, `handled`, `arrows`) and the settings dialog's (`settings`,
drawn at every focus, and `help`; docs/extensions/game/ui-builder.md "The settings
dialog"). The `settings` component in `components` is the shared
settings dialog, its parts `settings.name`, `settings.about` and
`settings.help`.

`ui.widgets` answers `{widgets, findings: [{text, ids}], from_disc}` for
the picked screen in its state. The findings are
`ui_kit::findings::of_state`'s, the list `h2 ui preview` prints: each
line starts with its check (`check`, `content`, `layout`, `consistency`)
and covers the checks on what was drawn (`on_drawn`, `panel_shared`,
`covers_under`, `drawn_outside`; docs/extensions/game/ui-builder.md "The checks").

## UI Screens folders

`ui.screens` also returns `folders`: `ours` and `retail` are trees of
`{id, label, count, items: [{name, label}], folders: [...]}` (the
outliner's folders, from `app::ui_screens::browse`), and `browse` is the
grid the centre panel shows (`{root, folder, path}`, else `null`). Ours
group by the first dotted segment of the screen name (`design` and
`layout` are labelled "Design system" and "Layouts" and list first);
retail groups by tag path with the folders every tag shares stripped
(`retail.stripped`), and is `null` without a disc. A folder's text form is
`<root>/<id>`: `ours/forge`, `retail/game_shell/settings`.

`ui.select_folder {folder | root}` shows that folder's (or `ours` /
`retail`'s) grid of previews in the editor, as clicking it in the outliner
does, so `view.snapshot` of the window shows it. `folder` is the text form,
or an id under `root` when both are given. It answers `{browse, tiles,
states}`; an unknown folder is `INVALID_PARAMS`, retail without a disc
`FAILED`. `ui.pick` shows the picture again.

`ui.pick {screen, state?}` shows one of our screens in a state (default
its first); `ui.pick {retail, sample?}` shows a retail screen by tag
name, in its plain sample state or the sample variant `sample` names
(`variant:` in `content/ui/retail-samples/`, docs/extensions/game/ui-builder.md
"Retail screens in a believable state"). It answers `{pick, summary}`;
`pick` is `{screen, state}` or `{retail}`, with `sample` when one is
named. An unknown screen or state, a `sample` the screen has no variant
of (the message lists the ones it has), or a `sample` with `screen` is
`INVALID_PARAMS`.

`ui.pick {screen, title, rows}` on `kit.picker` or `kit.picker.game` shows
the picker with a script's own offer: `title` and `rows` (1 to 16 strings;
the labels `offer_pick` and `pick_row` give, as `rules::world::choice` opens
them) in place of the kit's sample count rows. The offer is for that pick
alone; `title` without `rows`, `rows` on another screen, no rows, more than
16 and a row that is no string are `INVALID_PARAMS`.

`ui.sheet {folder?, root?, states?, columns?, out?}` writes that grid to
one labelled contact-sheet PNG (default: the grid shown; `states` draws
every state of our screens, not only each one's first; `columns` defaults
to 4; `out` defaults to `studio/ui/sheet-<path>.png` and is refused in a
Git checkout). It answers `{path, width, height, tiles: [{pick, name, x,
y, w, h, findings, found, checked, error?}]}`: each tile's picture
rectangle in the PNG, its finding count and `found`, one line per finding
as `ui.widgets` gives them (`checked` is false for retail screens, which
are drawn but not checked), and why it did not draw. Cells are drawn on
the CPU like `ui.render`, with the same checks, and never disturb the page
shown.


## Pages

| Page | Holds |
|---|---|
| [agent-api-methods.md](agent-api-methods.md) | The method reference: every namespace, its params and what it answers, for tags, scenarios, sounds, shaders, curves and placements. |
| [agent-api-pairing.md](agent-api-pairing.md) | Pairing with a running game: playtest, live tag editing, the Game picture, the mirror, viewport layers, volumes, collision, navigation, renders, and content previews in the paired game. |
| [agent-api-live.md](agent-api-live.md) | `tune.*`: typed tag edits sent to the paired game in one call, with the refresh each needs (rungs), a wait until the game has shown them, and keep (edit-file lines) and drop. |
| [agent-api-workspace.md](agent-api-workspace.md) | The tag workspace, projects, the Browser, Forge variants, packages, problems and the package-building methods. |
| [agent-api-media.md](agent-api-media.md) | Image generation, reviews, content checks, the announcer and voice methods. |
| [agent-api-extensions.md](agent-api-extensions.md) | The tools that register providers behind the API: tags, strings, recordings, scripts, curves, colours, shaders, UI edits, HUDs, modeling, textures, AI ground, siege layouts, game setup (skulls, campaigns, Firefight and Siege), new maps, game type markers and block-out pieces. |
| [agent-api-models.md](agent-api-models.md) | `model.*`, model poses, and the planned `model.colors`, `model.emblem` and `custom.*`. |
| [agent-api-pose.md](agent-api-pose.md) | `pose.*`: the Pose page as calls (open a character, pose its bones, mirror, presets, the mouth, render). |
| [agent-api-sweep.md](agent-api-sweep.md) | `check.sweep`: one content check over many items as a job, a picture or a named failure each and a contact sheet (`held-weapons`). |

## Methods

Every namespace, its params and results: [agent-api-methods.md](agent-api-methods.md). `h2 studio methods` is the live list.

### Game picture

The Game panel's frames and the picture feed: [agent-api-pairing.md](agent-api-pairing.md) (the **Game picture** entry).

### Previewing in the session

Moved to [agent-api-pairing.md](agent-api-pairing.md#previewing-in-the-session) and [agent-api-pairing.md](agent-api-pairing.md#previewing-content-in-the-sessions-game).

### Generating images

Moved to [agent-api-media.md](agent-api-media.md#generating-images).

### Director

`director.incursion` runs
[adaptive Incursion](../director.md#incursion-api). Call `check` offline
or omit the action for `status`. Only the owner can `start` or `stop`.

On the owner socket, try [neural traversal](../incursion-neural.md)
offline with `{"action":"compose","seed":42,"signals":[[0.5,0.5,0,0,0,0]]}`.
Supply an unsigned 32-bit seed and 1–4 rows of six numbers in [0, 1].
The [six signals](../incursion-neural.md#what-informs-a-proposal) distinguish
travel along a fork road from a voluntary visit to the lookout or deck.

Replay each `journey` row with `geometry` using its `index` and
`plan.design`, including all eight `shape` bytes. Its `policy` reports
[layout selection](../incursion-neural.md#how-studio-chooses-a-layout).
Top-level `counts` sums patches and instances across the canyon and
accepted destinations, including gates before removal.

`{"action":"start","source":"neural","seed":42}` runs **active traversal**
on a paired private host with zero Clankers. Studio measures the signals
from play.

Status includes `seed`, `mode` and `traversal`. After publication,
`journey_counts` gives cumulative totals and `counts` holds the latest
host receipt. No Rush account, language model or native actors take part.
This source requires a seed and
refuses `observe_only: true` and `traversal: false`.

For live objectives without Clankers the other sources accept
`{"action":"start","source":"scripted","traversal":true}` or choose
`rush` as the source. These sources default to the historical opposing bot
pilot. Use `observe_only: true` alone to record proposals without publishing.

On the owner socket, `{"action":"geometry","index":0}` solves the canyon.
Indices 1–4 solve destinations and accept an optional `design` and exported
`model`. Geometry returns `report` and the full `patches` and `instances` wire
arrays without a game or file writes.

A short `check` returns the fallback's features. With `all: true`, `check`
covers the 48 fixed designs in each slot. Its `sweep` reports `slots`, `designs`,
`checked`, `joins` and the worst-case `max_patches`, `max_instances` and
`max_hulls` for a complete run.

The full check also trains the [offline environment scorer](../incursion-scorer.md).
Optional `preferences` replace the defaults for that call. Pass the returned
`neural.model` to destination geometry to replay a score.

The Rush match's private socket admits only
`director.incursion.obs` and `director.incursion.act`, each bound to
that run. These tools also work on the ordinary owner socket.

Plans accept
`sequence` (`single`, `relay` or `either`). Observations include voluntary
visit evidence, the current control, secured zones and any warned patrol
target. See [decisions and observations](../director.md#incursion-api).

`director.expedition {action?}` runs [Falls Road](../director.md#falls-road) on a paired Incursion game. Use `check` to build offline and `status` (default) for the current order and progress. Only the owner can `start` or `stop` the expedition.

The other `director.*` methods watch a paired Firefight game, apply actions through a gate, and trace and rate the run. The Firefight Director's socket admits `act`, `obs`, `terrain`, `site`, `places` and `templates` only. See [The Director](../director.md).

### Cinematics

The open map's cutscenes (`crates/apps/studio/src/api/cinematics.rs`) and its
package cinematics (`crates/apps/studio/src/api/cinematic_authored.rs`).
Shapes and every `cine.set` edit: [cinematics.md](../cinematics.md#interfaces).

| Method | Params | Answers |
|---|---|---|
| `cinematic.list` | `{}` | each cutscene's `ticks` and `open`, and the map's camera points, flags and titles; `authored`: each package cinematic's `name`, `title`, `ticks`, `saved` |
| `cinematic.read` | `{name}` | the timeline: each call's `tick`, `track`, `ticks?` and source `span`, `after_open` |
| `cinematic.play` | `{name}` | runs it in the paired game; `REFUSED` without one |
| `cinematic.stop` | `{name?}` | `{stopped, note}` |
| `cinematic.scrub` | `{name?, tick?, look_through?, in_game?, pause?, step?, restore?}` | the playhead and the camera there; with `in_game`, the held game's seek |
| `cinematic.point.set` | `{index or name, position?, orientation?, cinematic?}` | the point, `edited`, `live`; on a package cinematic (`cinematic`, or the shown one), its point and the document |
| `cinematic.undo` | `{redo?}` | `{changed}`; the document's last edit while a package cinematic is shown |
| `cinematic.skim` | `{tick?, game?}` | `{skim, game, playhead, camera}`: the viewport and the stage show `tick` while the playhead stays; no `tick` ends it; `game` lets a skim seek the own game (off by default; `game` alone leaves the skim) ([Skim](../cinematics.md#skim)) |
| `cinematic.markers` | none | `{name, markers: [{index, tick, name}]}` ([Markers](../cinematics.md#markers)) |
| `cinematic.marker.add` | `{tick?, name?}` | `{index, marker, markers}`; at the playhead by default, named `Marker N` |
| `cinematic.marker.set` | `{index, tick?, name?}` | `{index, markers}`; the list stays in tick order |
| `cinematic.marker.remove` | `{index}` | `{removed, markers}` |
| `cinematic.stage` | `{see?: shot\|level\|both, steer?, time?: timecode\|frames\|seconds}` | `{see, steer, time, tick, shown_time, setups: [{index, tick, end, point, lens}], active}` ([Live in a frame](../cinematics.md#live-in-a-frame)) |
| `cinematic.view` | `{from?, to?, all?, range?: [from, to] or null, snap?, speed?, curves?, guides?}` | the same names back, and `ticks`: the first and last tick in sight (`all` is all of it), the part that repeats, whether a drag catches on the ends of the others, how fast it plays here (0.1 to 4), every curve tall enough to work on, and the thirds and safe areas over the shot |
| `cinematic.point.add` | `{cinematic?, name?, position?, orientation?}` | `{index, cinematic}`: a camera point, at the World view by default |
| `cinematic.point.remove` | `{cinematic?, index or name}` | `{index, cinematic}`; `REFUSED` while a cut names it |
| `cinematic.flag.add` | `{cinematic?, name?, position?, facing?}` | `{index, cinematic}`: a cutscene flag, at the World view by default |
| `cinematic.flag.set` | `{cinematic?, index or name, position?, facing?}` | `{index, cinematic}` |
| `cinematic.flag.remove` | `{cinematic?, index or name}` | `{index, cinematic}`; `REFUSED` while an animation shot is anchored at it |
| `cinematic.title.set` | `{cinematic?, index?, name?, text?, tick?, seconds?}` | `{index, cinematic}`: no `index` adds a title |
| `cinematic.title.remove` | `{cinematic?, index}` | `{index, cinematic}` |
| `cine.read` | `{name?, tick?}` | the set piece: shots, actors, lines, calls, `tracks`, `studio`; `authored` for a package cinematic |
| `cine.set` | `{name?}` and one edit | `{landed, why?, piece}`; `landed: document` for a package cinematic |
| `cine.new` | `{title, template?, map?}` | `{name, cinematic}`: a package cinematic from `empty`, `establishing`, `two-shot` or `orbit`, shown and unsaved |
| `cine.save` | `{name?}` | `{name, package, source, saved, cinematic}`; with no edit target, Unsorted (`scratch`) |
| `cine.shot.import` | `{name?, file, node?, marker?, anchor?, after?}` | `{shot, ticks, frames, frame_rate, node, marker, conjugated, cinematic}`: a JMA's camera as a shot |
| `cine.timeline` | `{cinematic?}` | `{name, ticks, timeline, limits, world}`: the tracks and clips `cine.edit` changes, and what the game plays another way |
| `cine.edit` | `{cinematic?, changes: [{do, ...}]}` | `{made, cinematic}`: changes to the timeline, all or none, one undo step ([Changes](../../../tools/cine-edit/cinematic-timeline.md#changes)) |
| `cine.about` | `{cinematic?, title?, start?, player?, bars?}` | `{cinematic}`: its title, what starts it, the player and the black bars |
| `cine.fill` | `{cinematic?, template}` | `{cinematic}`: a template in an empty one; `REFUSED` once something is in it |
| `cine.pick` | `{clip?, track?, point?, flag?}` | `{picked}`: what the properties and the gizmo take; nothing given picks nothing |
| `cine.mine` | `{name?}` | `{name, cinematic}`: a copy of the level's own cutscene in the package |
| `cine.shot.here` | `{cinematic?, tick?}` | `{clip, cinematic}`: a shot from the World view, at the playhead by default |
| `cine.mouth` | `{cinematic?, clip}` | `{clip, actor, by_sound, cinematic}`: the mouth of whoever says the line `clip`, or of the Face clip `clip`, shaped by what is said; `by_sound` names the lines nobody has the words of ([A mouth on the timeline](../cinematics.md#a-mouth-on-the-timeline)) |
| `cine.people` | `{tick?}` | `{tick, reading, people: [{actor, object, position, drawn, mouth: {by, clip?, sound?, shapes}, notes}], light, notes}`: the cast as Studio's picture has them, and what moves each mouth: `face`, `sound` or `shut`. In one of the level's own, those who are there then; `light` is what its script lights them with (`primary` and `secondary` with `towards` and `colour`, `ambient`), and `notes` what the picture has not got. `reading` while a model is read ([People in the picture](../cinematics.md#people-in-the-picture)) |

Each package cinematic edit is one undo step of the cinematic's history.
`cinematic` (point, flag and title methods) and `name` (`cine.*`) name the
package cinematic; without one, the shown one. See
[cinematics.md](../cinematics.md#package-cinematics).

A Halo 2 cutscene is timed from the map: a camera or actor animation lasts
its frame count, and a sleep on `(camera_time)` or a global no script sets
is counted ([cinematics.md](../cinematics.md#halo-2s-own-cutscenes)).

### Guilty Spark

`spark.look`, `.show`, `.say`, `.state` and `.stop` point somebody at a control
([spark.md](../spark.md#the-api)). One searches the guide, and two change how he is:

| Method | Params | Answers |
|---|---|---|
| `spark.set` | `speaks`: `on` (hints and errors), `faults` (only when something is wrong) or `off` (put away, and quiet). `answers`: `guide` or `ai`, which is refused while no AI can answer. `place`: where he hovers, `[across, down]` of the window, each 0 to 1, or `corner`. Kept in `spark.json`, as the person's own choice | what `spark.state` does |
| `spark.find` | `question`, in plain words | `found`: at most five, each `title`, `says`, `does` (`walk` or `guide`) and `to`. No AI is asked |
| `spark.introduce` | none opens the box in which he says who he is: an ick with no window never opens it by itself. `state` and `who` open [one page of it](../spark.md#the-api) for a picture, in an ick with no window alone | what `spark.state` does |

`spark.state` has `speaks`, and `out`: whether the last frame had him out of
his place in the status bar. `here` is whether he is to be there at all.

### Reviews

`review.add`, `review.list`, `review.get`, `review.resolve` and `review.wait`, History's list: [agent-api-media.md](agent-api-media.md#reviews).

### The tag workspace

Moved to [agent-api-workspace.md](agent-api-workspace.md#the-tag-workspace).

### Projects and edit files

Moved to [agent-api-workspace.md](agent-api-workspace.md#projects-and-edit-files).

### The content stage

`stage.status`, `stage.open` and `stage.shoot`: [agent-api-workspace.md](agent-api-workspace.md#the-content-stage).

### The browser

Moved to [agent-api-workspace.md](agent-api-workspace.md#the-browser).

### Forge variants and items

Use `forge.tool {"tool":"links"}` to queue a monitor tool choice for the
own game running in Forge. The other tool values are `objects`, `nav` and
`ai`. The Forge Tools pane reports the confirmed choice.

Edit the open scenario as a map variant with `forge.mode`; turning it off brings the World tool forward, also when the variant stays open as a tab. Browse the Studio picker with `forge.palette`. Save and place selections with
`forge.prefab.save` and `forge.prefab.place`. See [Forge variants and items](agent-api-workspace.md#forge-variants-and-items).

### Live account

Studio signs in to the h2 Live service with a gamertag and its sign-in code,
the dashboard's flow ([accounts.md](../../../live/web/xdash/accounts.md),
"Sign in with a code"), and uploads the open Forge map variant to the
account's list. The code makes this computer a device of the account: its key is
kept in the macOS Keychain or Windows Credential Manager (`h2-studio-live`) and is in no file, log,
error or answer. Code: `app/live_account.rs`, `api/live_account.rs`,
`ui/shell/account.rs` (Tools > Live account), `ui/forge_variant.rs`. Live's routes are
[Map variants](../../../live/live-server/api/live-api-rules.md#map-variants).

| Method | Params | Answers |
|---|---|---|
| `live.status` | none | `{signed_in, gamertag?, xuid?, server?, admin, busy}`; `admin` is whether Live counts the account one of its admins |
| `live.sign_in` | `{gamertag, code, server?}` | the status; REFUSED with Live's reason (a wrong code, no such gamertag, Live unreachable) |
| `live.sign_out` | none | `{signed_in: false, busy}`; `admin` goes false; removes the key, and is no error when signed out |
| `forge.upload` | `{preview?}`: a PNG path, at most 512 KB | `{id, name, created, gamertag, document_url}` |

`forge.upload` sends the open variant in its play form (without the
session's kit) and the picture.

- It is REFUSED with one line when no variant is open, signed out, the
  document is not a map variant or is over 1 MiB, the picture is over 512 KB
  or not a PNG, or Live refuses it (its checks and moderation speak in the
  line).
- The same document uploaded twice answers `created: false`.
- The bar's **Live** menu shows the gamertag with **Sign out**, or the
  sign-in boxes (`LiveAction::{SignIn, SignOut}`). The Forge
  variant window holds **Preview**, which renders `view.snapshot` of the
  World camera (smaller until it is at most 512 KB) as the picture, and
  **Upload to Live**, which sends it; signed out, **Sign in to Live**
  opens the menu (`LiveAction::Menu`, `ForgeAction::{Preview, Upload}`). A click runs
  on a thread, except Preview, which draws on the UI thread; its line shows
  under the header.
- Whether the account is one of Live's admins is Live's `admin` on its
  account read (`GET /v1/accounts/{gamertag}`,
  [live-admin.md](../../../live/live-server/admin/live-admin.md#1-the-admin-role)),
  asked at sign-in and once a run for a sign-in the system keeps
  (`LiveAccount::is_admin`, `LiveAccount::admin_now`). A read Live cannot
  answer counts as not an admin.
- Playlists are a Live admin's tool. For an admin the Live menu holds
  **Playlists...**, which opens the Playlists page; nobody else sees the
  row, the command pane's `Open editor: Playlists` or its panels. Every
  `playlist.*` call by anyone else, and every other way in
  (`shell.open {page: "playlists"}`, `doc.open {playlists}`,
  `shell.panel` on a Playlists panel), is `REFUSED` with
  `data: {scope: "live", why: "not_admin", method}` (`api/playlists.rs`,
  `App::playlists_refusal`); `--hopper` and `--tool playlists` print the
  reason and open nothing.
- The owner signs in and out of Live; an agent signs in only with a code the
  owner gives it.

### Packages

Moved to [agent-api-workspace.md](agent-api-workspace.md#packages).

### Problems

Moved to [agent-api-workspace.md](agent-api-workspace.md#problems).

### Sounds into a package

Moved to [agent-api-workspace.md](agent-api-workspace.md#sounds-into-a-package).

### Models into a package

Moved to [agent-api-workspace.md](agent-api-workspace.md#models-into-a-package).

### Art into a material slot

Moved to [agent-api-workspace.md](agent-api-workspace.md#art-into-a-material-slot).

### Sound edits

Moved to [agent-api-workspace.md](agent-api-workspace.md#sound-edits).

### Pixels

`pixels.import`, `pixels.stroke`, `pixels.layer`, `pixels.mips`, `pixels.save`, `pixels.rename`, `pixels.keep`, `pixels.view`, `pixels.stripe`, `pixels.seen`, `pixels.levels`, `pixels.material` and `bitmap.preview`: moved to [agent-api-workspace.md](agent-api-workspace.md#pixels).

### Pictures into a package

Moved to [agent-api-workspace.md](agent-api-workspace.md#pictures-into-a-package).

### Extract

The Extract page as two calls (`crates/apps/studio/src/api/extract.rs`;
[extract.md](../extract.md)). Both work on the map in front: the open
level, or the map the Tags tool browses.

| Method | Params | Result |
|---|---|---|
| `extract.plan` | `{tags?, query?, kinds?, out?, options?}` | `{out, options, items: [{tag, kind, files, notes}], skipped: [{tag, why}], files}`. Writes nothing |
| `extract.run` | `extract.plan`'s, `wait?` (default `true`) and `show?` (default `false`, open Written with this run's selection, options and destination) | `{out, written: [{tag, kind, files, notes, error}], skipped, files, failed}`: every file is on disk before the answer. `wait: false` starts the window's run instead (a tag a frame, a structure on a thread, progress in the footer's activity) and answers `{out, started}`; `REFUSED` while a run is under way |

- **Picking.** `tags` lists names as the Tags tool writes them
  (`snd!:objects\weapons\rifle\fire`), bare paths or ids. Without
  `tags`, `query` (words of the path; a folder is its words) and
  `kinds` (`sound`, `model`, `bitmap`, `structure`, `strings`, `scenario`) filter
  every tag Extract writes. A tag of another group is in `skipped`, with
  why.
- **`out`.** A folder; the default is `<data>/extract/<map>`. Each tag
  writes under its own path there (`objects/weapons/rifle/rifle.glb`).
- **`options`.** The keys are in [extract.md](../extract.md#interfaces). An
  unknown key or word is `INVALID_PARAMS`, naming the keys.

```sh
h2 studio extract.plan '{"kinds":["model"],"query":"warthog"}'
h2 studio extract.run '{"tags":["bipd:objects\\characters\\masterchief\\masterchief"],"options":{"animations":["combat:rifle:idle"],"obj":true}}'
```

### Errors

Moved to [agent-api-workspace.md](agent-api-workspace.md#errors).

## Campaign Evolved imports

`campaign-evolved.import` starts a level import on a worker and immediately returns
`{"id": integer}`. Its parameters are `container` (the source `.utoc`),
`stem` (the level stem), optional `data` (the tag store root; defaults to
Studio’s data root), and optional `definitions` (the directory of public
Campaign Evolved definitions). When supplied, `data` also selects Studio’s data root for opening the result.

Studio remembers a supplied definitions path
for subsequent imports and saves it under the selected data root for later Studio sessions. Only `e10` is supported. With no definitions path set,
the method returns `REFUSED`.

`campaign-evolved.import.progress` takes `{"id": integer}` and returns `id`,
`status` (`running`, `done` or `failed`), `stage`, `done` and `total`
(stage counts), `losses` (reason to count), `error` (null or a message),
and `level`. Once tag writing finishes, `counts` also holds BSP, triangle,
collision-surface, placement and substitution counts. `cleanup_warning` is
present if removal of superseded files fails.

The stages are `read_scenario`, `write_tags`, `sweep`, `index`,
`store_scenario`, and `done`. An unknown id returns `REFUSED`. When done,
open the imported level with `imports.open {"game":"campaign-evolved","map":"e10"}`.

The provider tests in `crates/apps/studio/src/api/campaign_evolved_import.rs` cover
missing parameters and unknown job ids.

`campaign-evolved.content.import {container, definitions?, data?}` imports
the source assault rifle, magnum, shotgun, sniper, player and hands from
`pakchunk0-Windows.utoc` without rebuilding E10. It returns an asynchronous
job `id`. The shared progress method reports `read_objects`, `index` and
`done`.

At completion `content` contains `revision`, `objects`, `visuals`, `hud` and
`hud_layouts`. The latter reports source sensor/text placement plans with
`active: false`, or an explicit unsupported-layout error; it never activates
a source HUD or changes the host sensor model.

Each object names `group`, `path`, `source`, `donor`, `applied`, `gaps`,
`behavior_home`, `capabilities` and `variant`. Graphics dependencies are included
in `objects`, so automatic freshness checks cover them. `visuals` records
source world/FP/hands keys, component counts, bounds, appearance selections
and unconverted features. Source geometry, textures and Blam graphs use host
rendering and animation routes; independent weapon mechanics, Unreal material
effects and source HUD artwork remain explicit gaps.

Missing schemas,
missing donors and incompatible object topology fail explicitly. Only one
level or content import runs at a time. This reusable API is the content
installation path for agents and Studio, rather than a runtime debug hook.

## Sandbox content previews

`sandbox.preview {level, sandbox, out?, halo2?, open?, discard?}` builds an
installed store level through `workspace::level_sandbox::{target_of,build_file}`
and opens the resulting map for content inspection. `sandbox` is an installed
preset or a mixed-axis id. Saved game choices are unchanged and packages are
not enabled by this call. Uninstalled content is a named refusal.

`out` is a
`.map` path outside Git, defaulting to Studio's `sandbox` output directory.
`halo2` supplies the source disc for shared resources. `open` defaults to true;
opening observes the usual pending-edit refusal unless `discard` is explicit.

The result names `path`, `level`, resolved `sandbox`, `opened`, `tags`,
`players`, `swapped`, `zoom_huds`, `homes` and `formats`. Each zoom refit names
its weapon, generated HUD, base HUD, scope donor, piece count and replaced
label count. Use `model.render`, `hud.render` and `check.run` on the snapshot.

The snapshot is for inspection; runtime checks use the game's level-image
path, which carries its routing metadata. No game starts automatically.

This API covers repeated imported-content checks through the existing facet
builder instead of introducing a one-off runtime hook. Its refusal test is
in `crates/apps/studio/src/api/sandbox_preview.rs`.


## The Content tree

`assets.tree {path?, filter?, depth?}` answers the Content tree's model
(`crates/apps/studio/src/app/content_tree.rs`): one row per tag path under
the roots `levels`, `tags`, `rules`, `ui` and `voices`, with the folders as
the tag paths.

| Param | Meaning |
|---|---|
| `path` | a folder such as `tags/objects/weapons`; none is above the roots |
| `depth` | folder levels below `path` to list, default 1, at most 16 |
| `filter` | words that must all be in a row's path, group or package; folders above a match stay, counted by matches |

The result is `{path, filter, count, folders, rows, revision}`. A folder is
`{path, name, count, depth}`. A row, one of those directly in `path`, is
`{asset, name, group, origin, package, versions}`: `origin` is `disc`,
`project` (edited by the edit target) or `package` (added or edited by
`package`), and `versions` is the number of versions across the maps. The
filtered folders are built once per filter text and listing revision.

## Content checks

Moved to [agent-api-media.md](agent-api-media.md#content-checks).

## Announcer

Moved to [agent-api-media.md](agent-api-media.md#announcer).

## Voices

Moved to [agent-api-media.md](agent-api-media.md#voices).

## Sandbox and HUD Design

| Method and parameters | Result |
|---|---|
| `sandbox.mixer {sandbox?,mode?,row?,apply?}` | Opens the draft on the current map. Returns `sandbox` and `applied`. Only `apply:true` changes the Play setup. |
| `sandbox.try {sandbox?}` | Queues a one-off trial of that ID or the draft. Returns `queued` and `sandbox`. The game can still refuse the launch. |
| `sandbox.preview {level,sandbox,open?,out?,halo2?,discard?}` | Builds a local inspection map and opens it unless `open:false`. Each `weapon_icons` entry gives `weapon,hud,source,bitmap,size,drawn`. The source is the donor sheet. Each `weapon_picture_gaps` entry names the weapon, its kept panel if present, and why the picture could not be fitted. An open preview also lists the warnings in Problems under HUD. |
| `sandbox.library.save {package?,name,id?}` | Saves a mix under a name, over one of that name. With no `id` it is the mix the mixer shows, which is then the saved one. Returns `package,name,id`. |
| `sandbox.library.delete {package?,name}` | Deletes a saved mix and what Play uses it for. The mixer's Undo brings back one of the working package. Returns `package,deleted`. |
| `sandbox.library.list {package?}` | Returns `package` and `mixes` with name and ID. |
| `sandbox.library.bind {asset,name?}` | Sets a mix in the same package on `package:arena` or a variant or type such as `item:arena:0`. Omit name to clear. Returns the asset and name or null. |
| `sandbox.library.selected {package?,map_variant?,game_type?}` | Returns the applicable `id` or null. Variant precedes type, then package. Without arguments uses the current selection. |
| `hud.weapons {}` | Returns installed `weapons` with `game,path,name,review`. Use the full path as `weapon`. |
| `hud.design {game?,view?,picture_view?,follow?,hold?,weapon?,panel?,piece?,state?,size?,width?,position?,playback?,at?,out?}` | Opens the selected view and optionally writes the selected HUD to a PNG outside Git. Set `picture_view` to `now` for the draft or `before` for the opened HUD and weapon art. Design and Weapons also accept `game` and `difference`. Read `picture_state` without repeating `picture_view` while the capture runs. Design accepts `follow:true` to preview a paired player's shield and health. Set `hold:true` to send the preview values to the paired renderer and `hold:false` to release them. Use a returned panel name and piece ID, a unique widget name or `shield`. A piece is `dirty` while it has an edit that is not saved. `weapon` is a path or name of `hud.weapons`. The call answers once the HUDs are built, which takes several seconds the first time on a level. |
| `hud.design.set {piece?,field,value}` | Sets a field from the HUD editor tables. Supply its value as a string, for example `{"field":"x0","value":"-4"}`. |
| `hud.design.picture {fit?,png?,reset?}` | Edits the held weapon. A PNG path selects a local picture. Reset restores the model fitting. |
| `hud.design.copy {piece?,to,whole?}` | Copies the look or, with `whole:true`, the whole of `piece` (the selected one when left out) to the matching piece in another game. |
| `hud.design.history {redo?}` | Undoes one step in this view or redoes one with `redo:true`. |
| `hud.design.save {}` | Saves the local settings for subsequent store builds. |
| `hud.design.close {}` | Leaves the sandbox document. Returns `closed`. |

Use `multiplayer` or `campaign` for mode. The six row keys are
`gameplay`, `weapons`, `vehicles`, `bipeds`, `characters` and `hud`.
The [Play settings](agent-api-pairing.md) accept the same sandbox ID.
The game keys are `halo1`, `halo2` and `halo3`. Views are `design`,
`weapons` and `compare`. Design calls other than close return the view,
game, panel and panels, piece and pieces, weapon, fit, sampled state, undo,
redo, window size, width, position and playback.

| Field | Values |
|---|---|
| `size` | `480p`, `720p`, `1080p`, `21:9`, `phone`, `browser`, `headset` or `own`. The shape uses 480 lines before splitting the screen. |
| `width` | Whole pixels from 640 to 1600. Supplying a width selects `own`. The result gives the full window width. |
| `position` | `edges` or `centred`. At 4:3 they coincide. |
| `playback` | `hit` starts two hits over 2 seconds. `recharge` starts empty and reaches full shield at 1.6 seconds. Use `pause`, `resume` or `stop`. The result gives `clip` (null at rest), `playing`, `at` and `duration`. |
| `at` | Seconds into the current or requested clip. Seeking holds that frame, including in the PNG. Omit when resuming or stopping. |

All three previews use the same playhead. The last frame stays visible.
Stop returns to the manual inputs. A capture can hold the shield halfway
through its refill with `hud.design {"size":"21:9","position":"centred","playback":"recharge","at":0.95}`.
Use `hud.design {"playback":"stop"}` to leave the example.

A fit patch accepts `source` (`model`, `game` or `own`), `turn` in degrees
from -180 to 180, `size` from 1 to 100 percent, `place:[x,y]` in pixels,
`lines` from 0 to 100 and `same` for all three HUDs. Turn and lines apply
to the model. The import defaults are 0, 100, [0,0] and 50.

The state object also works with `hud.state`, `hud.read` and `hud.render`.
The latter returns the state it used. Besides the usual shield, body,
ammo and grenade fields, set `gate`, `spikes` and `firebombs` (0 to 255),
`grenade` (frag, plasma, spike or firebomb), `sight_stage` (0 to 2),
`charge` (0 to 1), `extra_shield` (0 to 3), `weapon_pass` (primary,
off_hand, backpack or null) and `clock_seconds` (0 to 65535 or null).

### Five views

Open an unedited multiplayer level from the local imports. Each line is a
method followed by its JSON parameters. Use `shell.capture {"size":[1440,900],"scale":2}`
after each view. Allow the mixer's background build to produce its picture.
The shell capture includes the controls and inset. The HUD PNG contains
only the rendered view.

```text
sandbox.mixer {"sandbox":"mix:hud=halo1,weapons=halo3,vehicles=halo2,bipeds=halo2,gameplay=halo2,campaign=halo2","mode":"multiplayer","row":"hud"}
hud.design {"game":"halo1","view":"design","piece":"shield","state":{"gate":true,"shield":0.45,"body":0.75,"weapon_pass":"primary"}}
hud.design {"game":"halo3","view":"design","piece":"shield","state":{"gate":true,"shield":0.45,"spikes":2,"firebombs":1,"grenade":"spike"}}
hud.design {"game":"halo2","view":"weapons","weapon":"halo3\\objects\\weapons\\rifle\\assault_rifle\\assault_rifle","state":{"gate":true,"weapon_pass":"primary","rounds_loaded":18,"magazine":32,"rounds_reserve":96}}
hud.design {"game":"halo2","view":"compare","piece":"shield","state":{"shield":0.45,"body":0.75}}
```

Compare keeps the weapon from the preceding call. Check
[the game boundary](../engine-needs.md) before treating a preview as a game frame.

## Extension points

Moved to [agent-api-extensions.md](agent-api-extensions.md#extension-points).

## AI ground

Moved to [agent-api-extensions.md](agent-api-extensions.md#ai-ground).

## Siege layouts

Moved to [agent-api-extensions.md](agent-api-extensions.md#siege-layouts).

## New maps

Moved to [agent-api-extensions.md](agent-api-extensions.md#new-maps).

## Game type markers

Moved to [agent-api-extensions.md](agent-api-extensions.md#game-type-markers).

## Block-out pieces

Moved to [agent-api-extensions.md](agent-api-extensions.md#block-out-pieces).

## Models and customisation

Moved to [agent-api-models.md](agent-api-models.md#models-and-customisation).

### `model.*`

Moved to [agent-api-models.md](agent-api-models.md#model).

### Model poses

Moved to [agent-api-models.md](agent-api-models.md#model-poses).

### `model.colors` and `model.emblem` (planned)

Moved to [agent-api-models.md](agent-api-models.md#modelcolors-and-modelemblem-planned).

### `custom.*`

Moved to [agent-api-models.md](agent-api-models.md#custom).

### Tests

Moved to [agent-api-models.md](agent-api-models.md#tests).

## Code

- `crates/apps/studio-proto`: method names, error codes, the socket path,
  the short forms and the client (`h2 studio`, `h2studio call`). No
  editor dependencies, so the `h2` CLI links it without wgpu.
- `crates/apps/studio/src/api/mod.rs`: `METHODS` (every method's shape and
  example), `Api::call` (shape check, providers, built-ins),
  `Api::pump` (the window's between-frames answer).
- `api/server.rs`: the socket. `api/{docs,scenario,tags,playlists,ui_screens,ui_browse,view}.rs`:
  the namespaces (`volume.*` is in `api/scenario.rs`, `collision.*` in `api/collision.rs`). `api/seams.rs`: providers; `api/tag_fields.rs`,
  `api/tag_io.rs`, `api/sound.rs`, `api/hud.rs` and `api/scripts.rs` the Tags,
  sound, HUD and Scripts tools', `api/geometry.rs` the Modeling tool's,
  `api/ui_edit.rs` the UI Screens tool's edits, `api/preview.rs` and
  `api/preview/run.rs` the previews in a paired game (tested in
  `api/preview/tests.rs` against the agent's real server with invented
  host methods). `api/sound_measure.rs` (with `sound_measure/meter.rs`,
  the verdict over the audio crate's meter), `api/ui_check.rs` and
  `api/checks.rs`: the content checks. `api/models.rs`: `model.*` (its
  renders through `scenario_edit::native_view::preview`).
  `api/markers.rs`: `markers.*`, over `scenario_edit::marker_view`.
  `api/anim.rs` and `api/anim/edit.rs`: `anim.*` over `app/anim.rs` and
  `app/anim/document.rs`, and `api/anim/view.rs`: `clip.view` and
  `clip.do` over `app/anim/bench.rs`. The Clip screen
  (`ui/screens/clip/`) draws the same poses and edits the same
  `anim-edit::AnimDoc` tracks. `api/lips.rs`: `lips.*` over
  `app/lips.rs`, which the Lips screen (`ui/screens/lips/`) works on too.
  `api/playtest.rs`: the playtest checks (`app/playtest_static.rs`) and
  the runner's methods (`app/playtest.rs`). `api/training.rs`: `train.*`
  over `app/training.rs`, which the Bots and training page draws. `api/workspace.rs` (with
  `app/workspace.rs`: the tree's root, the plan, the extraction thread,
  the sizes and prune): the tag workspace.
  host methods). `api/sound_measure.rs` (with `sound_measure/meter.rs`),
  `api/ui_check.rs` and `api/checks.rs`: the content checks. `api/voice.rs`
  (with `app/announcer.rs` and `src/voice*`): the Announcer.
  `api/voice_clone.rs` (with `app/voices.rs`, `voice/dataset.rs`,
  `voice/clone.rs` and `voice/sidecar.rs`):
  Voices, tested in `api/voice_clone/tests.rs` with a fake sidecar.
- `app/commands.rs`: the actions added for the API and the window
  (`SetField`, `EditSelection`, `MovePlacement`, `EditPlaylist`,
  `UndoIn`), `PlaylistEdit`, and `App::perform`. The viewport gizmo
  dispatches `GestureSet`, `GestureScale` and `EndGesture` (one undo step
  per drag); the playlist title and description fields write the typed
  text, and `PlaylistEdit`s refuse text past its room; the inspector dispatches `EditSelection`.

Tests (`api::tests`, on the scenario crate's invented map, the playlist
crate's sample file; outputs in the
system temp directory):

- every method in `session.methods` runs its own example on a fresh app
  (planned ones answer `NOT_YET` with their lane), and every example names
  only params its shape has;
- params are checked before anything runs;
- a headless editor on a socket opens a map, sets a field, diffs and saves,
  and the saved map differs from the source only in that field's bytes
  (and the header checksum); a notification gets no answer, a bad line a
  parse error; the socket is 0600 and goes with the listener;
- undo and redo through the API for the map and playlists;
- the window's path and the API's make identical documents, the gizmo's
  drag and `scenario.move` included (one undo step each), and the
  playlist text fields' edits and `playlist.set`;
- growth refused with its reason, unsaved edits never dropped without
  `discard`, outputs refused in a Git checkout or over the source;
- tags listed, read (raw and through the registry), referenced and
  followed; `tag.set` on a tag through the Tags tool, diffed, undone and
  redone as the `tags` document; a tag too short for its layout refused;
- a shared cache browsed (its tags listed and read, `tag.set` refused),
  back to the open map, a tag exported, edited and imported back over the
  edit as one undo step;
- the HUD tool through the API on `hud_edit`'s invented map: read, check,
  move (and in another mode), set, diff, undo and redo as the `hud`
  document, render (refused in a Git checkout), save as and re-open; and
  the window's actions and the API's make identical patches;
- a registered provider answers a planned method;
- the content checks on invented signals and layouts: a half-scale
  997 Hz sine reads -6.02 dBFS peak and -9.03 dBFS RMS and LUFS, a
  stereo one 3 dB louder, silence -120, a full-scale square every sample
  clipped, a WAV file against the invented map's sound `loud`
  (`api::sound_measure::tests`); a text past the title-safe area, one
  too long for its rect and two on each other named `ui.layout.unsafe`,
  `ui.layout.fit` and `ui.layout.text_overlap` (`api::ui_check::tests`);
  `check.run`'s order, counts and skips over invented checks
  (`api::checks::tests`);
- `view.layers` validates changes atomically, shares the Halo 1 menu switch,
  and changes the invented map’s snapshot pixels on a machine with a GPU;
- `volume.list` reads the invented map's two volumes, kill trigger and BSP
  switch, `volume.select` replaces the placements and frames the box, and
  the volume layers count the boxes and change the snapshot's pixels
  (`api::tests::volume_list_and_select_read_the_invented_volumes`); a
  click in the headless window selects a volume and brings its Scene row
  into view (`headless::tests::a_click_on_a_volume_selects_it`);
- `volume.set` moves, resizes and turns a box as one undo step each,
  `volume.remove` refuses the kill box naming its kill trigger and takes
  the kill trigger first, and `volume.add` with `kill` adds both entries
  and undoes as one step
  (`api::tests::volume_set_add_and_remove_edit_through_the_command_layer`);
- `collision.surfaces` reads the invented structure BSP's room, all
  collision only as nothing draws it, filtered and paged;
  `collision.at` finds the far wall by ray and by point with the layers
  hidden and selects it in place of the placements; `collision.select`
  frames a surface; the collision layers start hidden and count the
  surfaces (`api::tests::collision_surfaces_and_at_report_the_invented_rooms_walls`);
- `collision.surfaces` places the invented instance's quad and
  `collision.at` finds it; `collision.objects` places the invented
  scenery's `coll` cube on its second node and its `phmo` sphere on the
  root, and the layers count them
  (`api::tests::collision_objects_and_instances_report_the_invented_shapes`);
- `nav.pathfinding` reads the invented BSP's two sectors and its links,
  paged; `nav.pick` finds each sector by point and by ray, honours
  `shown` and `layer`, and selects and frames one; the Navigation layers
  start hidden, count the sectors, and change the snapshot's pixels
  (`api::tests::nav_pathfinding_and_pick_read_the_invented_sectors`);
- `nav.bots` reads an invented bot cache and its spots, verified,
  learned and ghosts files: links by kind, the drop one way, and each
  spot's state; `nav.pick` finds a spot and a polygon, and showing a bot
  layer loads the data again for a reopened map
  (`api::tests::nav_bots_reads_an_invented_cache_and_its_spot_files`);
  with no cache it builds the mesh in memory and writes nothing
  (`api::tests::nav_bots_builds_the_mesh_when_there_is_no_cache`);
- `playtest.static` over the invented map with sectors and an invented
  bots' mesh finds an off-mesh starting location, item and flag, an
  island (in `info`, not `problems`), two opposing starting locations in sight and the missing
  Capture the Flag flags; with both starts on the mesh Slayer is ready;
  a start moved onto the island cannot reach the other and the room's
  wall hides it
  (`api::tests::playtest_tests::playtest_static_finds_each_problem_on_the_invented_map`);
  the checks themselves on invented layouts: islands, slivers, one-way
  drops, sight through a wall and by team, each game type's needs
  (`app::playtest_static::tests`);
- `playtest.compare` and `view.layers {diff}` over a fake sim: the
  baseline, a second run on a new build compared with it, the problems
  gained and lost, other seeds refused, a difference refused with nothing
  to compare, and the layers counting and drawing the marks
  (`api::tests::playtest_tests`, `app::playtest::tests`,
  `sim::spatial::compare::tests`, `viewport::playtest::tests`);
- `playtest.run`, `status`, `result` and `cancel` over a fake sim: the
  files written and read back by `h2 sim`'s batch planner, the presets'
  matches and seeds, only ready game types run, partial and whole
  results with their refused measures, a failed match listed, a repeat
  answered from the cache, a newer run cancelling the old one, and the
  refusal with no runner (`api::tests::playtest_tests`); the runner
  itself, its stale mark on a new build key and its cache keys
  (`app::playtest::tests`);
- `train.*` over written rounds: a run set up, started, paused, gone on
  with, stopped and read; a clanker saved, compared and refused with no
  game to seat it in; a round watched (`api::tests::training_tests`);
- `view.stats` of an invented scene reports its BSP's lighting, its
  triangles by blend, its materials and its sky's sun and fog
  (`api::view::tests`);
- a filtered snapshot of two spawns verifies pixels, picks, tier and cluster
  totals and the draw count across hide, Solo and restore
  (`api::tests::markers_tests::filtered_snapshots_picks_and_tier_counts_agree`,
  requires a GPU).
- the window's loop answers a client between frames.

`studio-proto`'s tests cover the short forms and the wire round trip.

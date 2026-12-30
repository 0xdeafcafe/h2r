# The editor's agent API: workspace, browser and packages

Status: Built. Code: `crates/apps/studio/src/api`, `crates/apps/studio-proto/src`. Tests: in-source unit tests.
Switch: `H2_STUDIO` (the socket path).

The tag workspace, projects, the Browser, Forge variants, packages, problems and the package-building methods. The index is [agent-api.md](agent-api.md).

## Project history

[Project history](../project-history.md#agent-api) covers branches, switching,
recent commits, stage, unstage, diffs and restore. Read `history.status`
before editing and pass its state as `expect`. Save drafts before switching
to a different project revision.

## The tag workspace

The tags tree (docs/tools/workspace/tag-workspace.md): every tag of the disc as
loose files under the data root, what every map is built from.
`workspace.status` reports it: the root (the `tags_root` setting,
`<data>/tags/` unless set, saved with the window layout), the maps
extracted with their lossy and refused counts, the plan's stale parts,
an extraction in progress and what the last one did, the sizes of
everything the workspace holds (the tree, each layer under
`<data>/workspace/`, each project's build cache, each package under
`<data>/maps/`), and `start_page`, whether the first start's window is
showing. The sizes come from walking every file, 200,000 of a whole
disc's, so a thread does it (`app/workspace/upkeep.rs`): `sizes` is null
and `measuring` true until it is done.

`workspace.extract {disc}` runs the plan: `disc` is an image, a
`.map` file or a folder of maps (the recorded disc, `H2_DISC` or
`disc/halo2.iso` when not given), `maps` limits it to those, `verify`
reads every stored file back, and `root` sets the tree's root - refused
inside a Git checkout, for the tree is game data and never sits in a
repository. It answers at once with the maps it will read; the progress
is in `workspace.status` and the window's status line, and work
continues while the tree fills.

The Multiplayer Map Pack's maps are
extracted with the disc's when a pack is open, recorded, beside the disc or
installed (`tag-workspace.md`, "The Map Pack"): `workspace.status` gives its
`mappack` path, `tree.mappack_maps` and each planned map's `set`, and
`workspace.extract` answers with the `mappack` it reads. The `h2x/` folder
beside the disc is extracted too (`tag-workspace.md`, "The h2x maps"):
`tree.h2x_maps` counts its maps. An unchanged disc is a no-op, and a
later start of the editor runs the plan against the recorded disc in the
background.

`workspace.prune {dry_run}` removes raw resources no tag
file or manifest names, generated layers no project asks for and build
caches unused for a week - with `dry_run`, what would go; the outputs of
deleted projects are the projects' and are not pruned. The tree itself
is never pruned in part: it is deleted whole and extracted again. A thread
does it, the call is answered when it is done, other calls go on
meanwhile, and `workspace.extract` is refused until then.
`workspace.import` (planned) stores a map as an import layer (W9).

The window's first start - no tree, no source open other than a disc
image - is one step: choose the disc (`H2_DISC` and `disc/halo2.iso`
offered), see the size and the time, extract every map with the status
line's progress bar. It makes the same calls.

```sh
h2 studio workspace
h2 studio workspace.extract '{"disc":"/Volumes/halo2.iso"}'
h2 studio workspace
h2 studio workspace.prune '{"dry_run": true}'
```

The first start and the plan run headless on an invented map
(`app::workspace::tests`: a root inside a Git checkout refused, the
background plan extracting a changed disc, the sizes walked, prune
keeping what a tag file or a manifest names); the API's tests
(`api/tests.rs`) do the same through the dispatcher, and every method's
example runs in `every_method_in_methods_has_a_test`.

`workspace.status` also carries `index`, the state of the graph's Index
("The graph"): `none` (no tree), `building` with `maps_done` of
`maps_total`, `ready` with its counts of `maps`, `tags`, `files` and
`problems`, or `failed` with the `error`. Status starts the Index when
there is a tree and none yet; a finished extraction starts it again.

## The disc folder

What the [Games](../design/games.md) page reads: the disc folder's
sources by content, using the [shared import snapshot](../../cli/import.md#discovery-and-execution).
The code is `api/content.rs` over `app/content_sources.rs` and `app/content_library.rs`; the tests are
`api/tests/content_tests.rs`.

| Method | Params | Answers |
|---|---|---|
| `content.sources` | `{folder?, wait?}` | `folder`, `scanning` (true until the first look lands), `fingerprint` (`Scan::fingerprint`, 16 hex), `sources` and `unknown` (`{path, reason}` for each `.iso` and `.map` no kind matched), and `last_install` (`{source, ok, error}`). Each source: `id`, `kind` (`halo2`, `mappack`, `dlc`, `halo2-vista`, `halo1-xbox`, `halo1-pc`, `ce`, `halo3`, `halo3-dlc`), `label`, `game`, `path`, `bytes`, `maps` (lower-case stems), `state` (`new`, `stale`, `probe_failed`, `installed`, `installing`, `unsupported`), `opens` and `why_not` (whether Studio opens its maps), and while it installs `job` and `progress` (`{done, total, line}`). `folder` looks in another folder from now on; `wait` holds the call up to 10 s for the first look |
| `content.list` | `{section?, query?, wait?}` | The package lists (`app/content_library.rs`): `sections` (`{section, label, count}` for `my`, `official` and `downloaded`, each counting the cards `query` keeps) and `items`, the cards of `section` (every tab's when absent). Each card: `id`, `section`, `title`, `kind` (`Map`, `Package`, `Content package`, `Game type script`, `Converted Halo 1 map`), `game`, `mode`, `source` (the chip: `Halo 2 disc`, `ick`, `Edit target`, `Converted`, `Mod package`, `Opened file`), `detail`, `description`, `picture` (whether it has one), `modified` (Unix seconds or `null`), `opens` and `why_not`. `query` keeps the cards holding every word of it; `wait` holds the call up to 10 s for the first look at the disc folder. A `section` that is none of the three is `INVALID_PARAMS` |
| `content.install` | `{source}` | `{job, source}`: the background job `install-content` started (`job.log` has its lines). `source` is an `id`, or a kind when the folder holds one source of it. `REFUSED` while another install runs, for an unsupported source, for one installed and up to date, or for one the folder does not hold |

The folder is the one `H2_DISC` names (its folder when it names a file),
else the checkout's `disc/`. The scan runs on a worker at start and again
when the folder's fingerprint changes (checked every 5 s), so a new disc
image shows without a call. An install cannot be stopped part way:
`job.stop` on it is refused.

## Device builds

`device.build` shares the window's **File > Device builds** job in both
Studio and `h2studio --serve`. The [root recipes](../../cli/building.md)
run on the Studio computer. Studio looks for the checkout above the
working directory, then in the tree that built the editor.

| Request | Result |
|---|---|
| `{"op":"open","target":"quest"}` | Queues the target, selected in the Devices page's device list, and returns `{"opened":"quest"}`. Requires a Studio window to display. Starts nothing. |
| `{"op":"preview","target":"tvos","action":"install","device":"Living Room"}` | The exact `command` and `checkout`. Starts nothing. |
| `{"op":"start","target":"ios","action":"build"}` | Starts one local job and returns its status. A second concurrent start is refused. |
| `{"op":"status"}` | The current or last job with its output. A finished Apple data job has `outcome: "staged"`: the files are in the app's Incoming folder, and the app accepts them only when it next opens. |
| `{"op":"cancel","id":1}` | Stops that job's process group. A stale ID or a finished job is refused. |

### devices.list

`devices.list {refresh?, wait?}` returns what Device builds offers to pick:
`devices` (id, name, target, kind, os, state, simulator, available, why),
`content` (label, game, origin, path, carried_as, carry_iso, available, why,
levels, custom), `apple_listed` (devicectl answered) and `notes` for a lookup that
failed. The lookup runs on a worker (`device_discovery::Scan`): the first
call, or `refresh`, starts it, `scanning` is true until it lands and `wait`
holds the call up to 25 s. Devices are ordered hardware first, then by kind,
name and id, so a refresh keeps the order.

| Source | Lists |
|---|---|
| `xcrun devicectl list devices` | iPhone, iPad, Apple TV and Apple Vision hardware. `id` is the UDID (else devicectl's identifier), stable across renames. `available` follows `h2_device` in `scripts/just.sh`: paired and not `unavailable`. |
| `xcrun simctl list devices --json` | Simulators (`simulator: true`), always `available: false`: no device recipe installs on one. |
| `H2_XBOX` | The console Studio was started with. The repo has no network discovery for dev kits, and `device.build` accepts only this address. |
| Disc folder (`content.sources`) | Disc images. `carried_as` names the recipe argument one fills: `iso`, `mappack`, `halo1` or `halo3`. A folder of maps has `why`. |
| Tag store | Halo 1 and Halo 3 levels under `<data>/tags/<game>/levels`, as `origin: store`. When the disc image the store's `sources.txt` names is in the disc folder, `carried_as` is `halo1` or `halo3` and `carry_iso` is that image; otherwise `why` names the missing image. |
| `<data>/maps` | Custom maps, as `origin: map`. A package the pack step can carry has `carried_as: custom` and `custom` {name, map, files, lightmaps, bytes, mode}: `name` is the `custom` value, `mode` the `[package] mode` it is a variant for (`firefight`) or null, `files` the manifest and every file it names, `lightmaps` the newest bundle of each BSP, each with `bytes`. A stale package (a file changed since its manifest), one missing a named file or its manifest, and a loose `.map` file have `why` instead ([Device builds](../design/devices.md#signing)). |
| `<data>/packages` | Content packages, as `origin: package`, with `why`: they stay on this computer. |

`yours` has the person's own devices, a Quest among them, with `looks`, `runs`,
`live` and `not_found` beside it ([A person's devices](#a-persons-devices)).

### A person's devices

`device.*` plays on a device and follows the game there, as the
[Devices page](../design/devices.md) does (`api/devices.rs`). `device` is an id
of `yours` in `devices.list`; left out, it is where Play goes.

| Method | Does |
|---|---|
| `device.target {device?,view?}` | An id or `here` sets where Play goes. With `view` set to `game` or `performance`, a device id opens that view and leaves the Play destination unchanged. The reply always reports the Play destination. |
| `device.play {device?, what?, tag?}` | Builds, sends, starts and connects. Answers once that has begun; `runs` has how far it is |
| `device.open {device?}` | Brings the game to the device's screen as it is there and connects to it, for one whose `joins` is `background` |
| `device.stop`, `device.pause {paused?}`, `device.step` | Ends the game or a run; holds it; one tick of a held one |
| `device.debugger` | Opens the debugger on it, on the Studio computer's screen |
| `device.log {after?, level?, find?}` | Its log, 500 lines at most, each with a number to go on from |
| `device.picture {path}` | One picture as large as it draws, as a PNG: `NOT_YET` while it is on its way, then given out once |
| `device.crashes {id?}` | The times it ended by itself; with `id`, the call stack |
| `device.files {op?, items?, sure?}` | What is on it: `list`, `send`, `remove`, `bring` |
| `device.setup {op?, kind?}` | How a set-up stands; `open` shows it to the person, who does it |
| `device.pair {op?, device?, code?}` | Pairs an Apple TV that no computer paired: `start` has it show a code, `code` sends the one a person reads there, `stop` ends it, `status` says how it stands |

`device.files` refuses to remove a save that the Studio computer has no copy of
as new, unless `sure`.

An Apple TV that no computer paired is in `devices.list` with `reach` `untrusted`,
only while **Settings > Remotes and Devices > Remote App and Devices** is open on
it. After `device.pair {"op":"start","device":…}` ask for `status` until `asks`
is true, then send the `code`. A wrong one has `asks` true again, or
`set_up.trouble` says why it ended. The code is in no answer, log or error.

### device.signing

`device.signing {"op":"status"}` reports the Android debug key this machine
signs Quest APKs with, `~/.android/debug.keystore`: `path`, `state`
(`missing`, `present` or `unusable`), and for a present key the `from` and
`until` days and `fingerprint`, the lowercase SHA-256 of its certificate in
hex, which is the digest `apksigner verify --print-certs` prints for an
APK. An unusable file has `why`. A headset keeps an app's data only for
updates signed with the key that installed it, so before a machine updates an
app another machine installed, its key has to come across.

`device.signing {"op":"import","path":"/absolute/h2-quest-debug.keystore"}`
and `{"op":"export","path":"/absolute/file"}` ask for the key to move. The
call checks the file, a debug keystore to make this machine's or a
destination outside Git, and puts a `device_key` item to review
([Reviews](agent-api-media.md#reviews)): it answers the item's `review`
id, `state: "pending"` and the certificate's `fingerprint`, and nothing
moves. A relative path, a control character or an unknown field is
INVALID_PARAMS; a file that is no debug keystore and a destination inside
Git are REFUSED; a destination folder that is not there is FAILED. A
keystore that is this machine's key already answers
`{"op":"import","done":true}` and puts nothing up.

The verdict is the owner's, in History: `review.resolve` refuses
the item, and `review.wait {"id"}` reads it. Accept does the export or the
import on the file as it was checked; one that changed since is `REFUSED`
and the call is made again. Discard moves nothing, and
`device.signing {"op":"status"}` then shows the key; no call returns key
material. The Devices page's **Export key** and **Import key** do the same
without a review ([Android signing](../design/devices.md#signing)).

`device.build` uses the last look. For Apple run, debug, install, data and
reload, a blank `device` becomes the one available device's UDID, a name or
identifier becomes its UDID, and two available devices, an unavailable one
or one the look did not find is refused with why. Without a look, or when
devicectl did not answer, `device` goes to the recipe as given. `carry: true`
fills a blank `halo1` or `halo3` from the store levels `devices.list` can
carry (the carry step, `Options::carry`); it needs a look first and is
refused for a Separate ISO build. `custom` (a list of package names)
sends custom maps as `custom=` with the look's data root as `customdata=`
(`device_discovery::custom_picks`): it needs a look first, a name the look
did not find is refused as missing and one listed with `why` (stale,
incomplete) is refused with it. It is INVALID_PARAMS for a recipe that
takes no content and for a Separate ISO build.

An Apple data start needs an external app on the device
(`device_build::data_refusal`): a Bundled app reads only its bundle and
ignores transferred files. The mode is what a successful install from this
Studio built on that device, else `installed` (`bundled` or `external`);
an unknown or Bundled app is REFUSED. `installed` is INVALID_PARAMS on any
other recipe.

Targets are `ios` (iPhone and
iPad), `tvos`, `quest` (standalone), `quest-viewer` (streaming) and `xbox`.
Build creates an Apple app (unsigned unless `team` is supplied), a signed
Quest APK or a signed Xbox package. Install builds, signs, deploys and
launches. Without `team`, an Apple install uses `Local.xcconfig`.

For standalone Quest, Install succeeds when the game process is running
and its [launch report](../../h2host/quest.md#the-build-chain) confirms a
first frame. An unconfirmed launch leaves the installed app in place.
Check the job log, then use **Check Quest apps** with the headset awake.

Only the local user can start Setup from the panel or terminal. The API
can preview it. Quest builds and installs also prepare missing tools
automatically.

Xbox builds use the locally configured signing folder.
The API accepts neither a key folder nor credentials.

Run launches an installed app. Debug launches an installed Apple app with
its console, follows a running Quest app's log or reads Xbox diagnostics.
Cancel ends the local command. It cannot undo an installation.

| Argument | Applies to |
|---|---|
| `action` | `setup` (preview only for Apple and Quest), `build`, `install`, `run`, `debug`, `data` (Apple and standalone Quest) or `reload` (Apple and Xbox) |
| `device` | Optional for all actions except build and setup. Apple name or UDID, ADB serial or Xbox address. Omit for a single eligible device or the configured Xbox. |
| `iso` | Halo 2 ISO for build or install except the streaming viewer, or for Apple data transfer. Omit to use the root recipe's disc settings. |
| `mappack` | Optional Multiplayer Map Pack ISO or `off` for standalone Quest, Xbox and bundled Apple builds and installs, or Apple data transfers. |
| `halo1`, `halo3` | Optional absolute ISO paths. Same targets and actions as `mappack`. Omitted games are excluded. |
| `carry` | Optional `true`: fill blank `halo1` and `halo3` from the imported levels [`devices.list`](#deviceslist) can carry. |
| `custom` | Optional list of custom map package names [`devices.list`](#deviceslist) lists with `carried_as: custom`. Same targets and actions as `mappack`. |
| `team` | Optional 10-character uppercase Apple team ID for signed builds and installs. Overrides local configuration for this job only. |
| `external` | Apple build or install only. Set to `true` to package the app separately from the maps. Defaults to `false`. |
| `screen` | Required for reload only. One screen YAML path, absolute or relative to the checkout. |

For a smaller Apple app, start `{"op":"start","target":"ios","action":"install","external":true}`.
The build still needs the Halo 2 ISO to compile the game.

After install, start `{"op":"start","target":"ios","action":"data"}` on the same device.
This transfers disc content and any selected extra discs without executable
code. Use `tvos` for Apple TV.

On standalone Quest, `{"op":"start","target":"quest","action":"data"}`
copies the existing Quest pack over USB to the installed game. The only
optional argument is `device`. Use the pack built with that APK.

To try a saved screen in a running development build, use
`{"op":"start","target":"ios","action":"reload","screen":"content/ui/screens/skulls.yaml"}`.
API starts require a regular file directly under `content/ui/screens/`
in the Studio checkout. Studio rejects links, invalid screen documents
and payloads over 1 MiB including the screen name and its newline.

On Apple, a successful transfer stages the screen for the app to validate.
Check its console and reopen the screen in the game. Xbox uses the game
agent on a trusted network and requires `agent-on` enabled.

Xbox install, run and debug use Device Portal. The API refuses to start
any Xbox action except build unless Studio has `H2_XBOX` set and any supplied `device` matches it.
Preview accepts another address without connecting. To deploy to another
console, enter its address in the window.

Status reports `id` (zero before the first job), `target`, `action`,
`command`, `state`, `elapsed_s` and `log` (the last 200 lines in order).
States are `idle`, `running`, `cancelling`, `succeeded`, `failed` and
`cancelled`. Closing the panel keeps the job running.

## Games

What the [Games](../design/games.md) page lists, and what it does with one. The
code is `api/games.rs` over `app/games.rs`. Each answers the list as it is after
the call.

| Method | Params | Does |
|---|---|---|
| `games.list` | none | `{games, picked, adding, looking, found, waiting, time_left, taken_off, said}`. Each game: `id`, `game`, `kind`, `name`, `path`, `bytes`, `state` (`ready`, `in_game`, `new`, `part`, `converting`, `next`, `older`, `failed`, `stopped`, `unchecked`, `gone`, `kept`, `unread` or `missing`), what it `says`, what it needs `next`, `needs_you`, and `levels` (`{map, title, group, state, left_out, why}`). `waiting` are those converted after the one that runs, `time_left` how long that one still takes once two levels of it are done (`About 12 minutes left`), `adding` is the place being looked in, `looking` a folder whose games are listed next in `found` (`{folder, held: [{path, name, says, listed, off}]}`), `said` is what came of the last thing asked |
| `games.add` | `{path?, put_back?, look_in?, held?}` | Adds the disc image, the folder or the map file at `path`, or lists again what was taken off. `look_in` looks what a folder holds first, and `held` adds those paths of `found`, or none with `[]` ([how](../design/games.md#looking-in-a-folder)). Nothing is copied. It is looked at in the background. `REFUSED` for a path with nothing at it, and for one that `found` has not got or can't add |
| `games.take_off` | `{id}` | Takes a game off the list. Its disc, its converted levels and the packages stay. `REFUSED` while it is converted, and for one that is only open or only kept. |
| `games.convert` | `{id, levels?, force?}` | Converts what is left of a game, or only the `levels` named, by map name, which also tries again one that failed. With `force` it is done from the start though it is done. While another is converted it waits its turn. `REFUSED` for a game that needs no conversion |
| `games.leave_alone` | `{game, map, back?}` | Leaves a level that failed out of what needs somebody, or counts it again |
| `games.copy_in` | `{id, from}` | Finds the shared files the levels of a Custom Edition folder lack (`lacks` in `games.list`) at `from`, checks them, copies them in and tries the levels again. `copying` and `said` of `games.list` say how it goes |
| `games.keep` | `{in?, do?, found?}` | Moves everything ick converted to a folder made in `in`, or with `do` `home` back to the data root ([how](../design/games.md#keeping-converted-levels-elsewhere)). `do` `stop`, `go_on` and `leave` are of a move that was begun; `found` is where the folder is now. `kept` of `games.list` has `path`, `elsewhere`, `there` and `moving`. `REFUSED` while a game is converted, and for a folder that will not do |
| `games.room` | `{id, maps?}` | How much room comes free when the converted levels `maps` go, or all of them: `{bytes, working}`. `bytes` is null while it is worked out, and when it can't be told |
| `games.delete` | `{id, maps?, all?, for_good?}` | Deletes converted levels of Halo or Halo 3 ([what goes and what stays](../design/games.md#deleting-converted-levels)). They can come back until their room is needed; with `for_good` their files go at once. `REFUSED` for a level that is open or not converted, and while levels of that game are converted |
| `games.undo_delete` | `{id, maps?}` | Has back what was deleted last, or the `maps` named. `can_come_back` of a level in `games.list` says which can |
| `games.free_room` | `{id}` | Removes the files of the game's deleted levels for good. `making_room` of `games.list` says while it runs. `REFUSED` while a game is converted |
| `games.start_level` | `{id, map, name?}` | Makes a level of one's own that begins as this one, and opens it. Answers `{name, package, map_id, dir}` when it is written |

## Running game

| Method | Does |
|---|---|
| `engine.live {page, filter?, offset?, select?, hold?}` | a part of the running game's screen ([frame-world.md](../frame-world.md), "Engine pages"): `page` is `session`, `rendering` or `objects`; the read shows the page, so the game is read about once a second, one read at a time, keyed by the game session. Answers `state` (`offline`, `waiting`, `failed`, `ready`), `age_ms`, `loading` (the game was too busy with a level for the last read, or for part of it), `failures` (the raw reasons, a load's too), `absent`, and the page: `view` (Session), `gpu` (Rendering), `memory`, `pools`, `table` (`total`, `offset`, `truncated`, `empty`, `no_matches`, `current`, `rows`) and `selected` (`live`, `gone`, `waiting`) (Objects). `filter`, `offset`, `select` (null clears) and `hold` work the Objects page's controls; INVALID_PARAMS on another page |

## Imports

What was converted ([imports.md](../imports.md)): the Halo 1 and
Halo 3 maps of the disc folder and the tag store, each with its conversion
state and gaps, read from the store's files. The code is `api/imports.rs`
over `app/imports.rs`; the tests are `api/tests/imports_tests.rs`.

| Method | Params | Answers |
|---|---|---|
| `imports.list` | `{game?, state?, query?, all?, refresh?}` | `open`, `folder`, `converting` (`{source, job, done, total, line}` while an install runs), `last_install` and `games`: each `{game: halo1\|halo3\|campaign-evolved, label, converter, last_import_ms, log, counts: {converted, converting, failed, stale, not_converted, with_gaps, gaps: {errors, refused, left_out}}, sources: [{id, kind, label, state, install, maps, converted, job, progress}], maps: [{game, map, title, group, state, source, kind, gaps, errors, error_count, losses, loss_count, refused, error, gap_groups: [{kind, severity, count}]}]}`. A map's `state` is `converted`, `converting`, `failed`, `stale`, `deleted` or `not_converted`; as a filter it also takes `problem` (not converted, failed, out of date, or with errors or refused tags: a map that only left things out is not one). `title` is the game's name of the map, `group` is `campaign`, `multiplayer` or `other`. One source per kind: its `state` is from what the store holds (`converted` all of its `maps`, `partial`, `stale`, `converting`, `not_converted`; `converted` counts them), `install` is the installer's own state (`new`, `stale`, `probe_failed`, `installed`, `installing`). `open` is whether the Games page is in front. `errors` and `losses` list the first 8, all with `all`; `gap_groups` counts them by tag kind (`severity`: `error` or `left_out`). `refresh` reads the files again at once (otherwise a read within 2 s stands) |
| `imports.log` | `{game, map?, lines?}` | `{game, path, exists, map, lines, total}`: the last `lines` (default 200) of `<data>/tags/<game>/import.log`, or the lines under the map's `== <stem> ==`; `exists: false` when no conversion has run |
| `imports.convert` | `{game, map?, source?, force?}` | `{job, source, game, force}`: the background job `install-content` for the level `map` and no other, or all of `source` (an id or a kind), else the game's first source not up to date; `force` converts it again from the start. `REFUSED` while another install runs, for a source up to date without `force`, for a game the folder holds no source of |
| `imports.open` | `{game, map}` | `{opened, game}`: opens a converted map from the tag store. Only conversion needs the original source. `REFUSED` for a map not converted, failed or unknown |
| `imports.view` | `{open?, game?, problems?, query?, map?, log?}` | the Games page's state `{open, game, problems, query, map, mode}` (`open`: it is the page in front; `mode`: `overview`, `map` or `log`, a game, one of its levels or the log): `open: true` brings the page to the front, opening it in the strip the first time, `open: false` closes it; `game` picks the first of that game's discs and folders, `problems: true` lists only the games that need something, and `log: true` brings the last conversion's log to the front. The page is `shell.open {page: "games"}` too (body `page:games`) |

## Getting things ready

What ick makes of the disc in the background, as the
[Getting ready tab](../home.md#in-the-background) has it. Every method answers
the whole of `ready.status`. Code: `api/ready_work.rs`.

| Method | Does |
|---|---|
| `ready.status {}` | `line` (how fast it goes and why, empty with nothing left), `paused`, `when`, and `work` in the order it goes: `key`, `name`, `state` (`running`, `waiting`, `after`, `done`, `failed`), `done`, `total` (0 until counted), `now`, `left_out`, `why`, `first`, `wanted` |
| `ready.pause {on}` | Holds the work after the units under way, or lets it go on |
| `ready.first {key?}` | Puts one kind in front, with what it needs; with no key each has its own place again. REFUSED for a kind that is done or not there |
| `ready.when {when}` | `automatic`, `quiet` or `asked`: the person's setting, and kept |

`job.list`'s `activity` has the kind that is being done as `ready`.

## The graph

Everything that can be clicked is a node with one address
(`app/graph.rs`, `api/nodes.rs`):

| Address | Node |
|---|---|
| `map:lockout` | a level of the tree |
| `tag:weap:<path>` | a tag, in every map that holds it |
| `tag:weap:<path>@lockout` | one map's copy of the tag |
| `tag:bitm:<path>#image/0` | a part of a tag; named, not looked up (`part_checked: false`) |
| `raw:<sha256>` | a raw resource, once a tag holds it |
| `place:lockout/weapons/7` | a placement of the open level: its map, its list (the list's label as a word) and its index; read from the open map, not the Index (`indexed: false`) |
| `cine:lockout/c03_outro` | a cutscene of the open level (the Cinematics tool's rows) |
| `game:object/<handle>` | an object of the paired game's stream, as `mirror.objects` writes the handle |
| `script:`, `rules:`, `pkg:`, `patch:` | parse; not held yet (`indexed: false`) |

The Index is derived from the tags tree alone: each map's manifest says
which tag files the map reads, and each distinct tag file is read once for
the tags it references and the raw resources it holds. It is kept as
`<data>/workspace/index/index.txt`, stamped with the hash of the manifests
and `extract.toml`, and read again only when the tree changed; otherwise a
thread builds it (`workspace.status` `index`, per map). A build whose tree
changes under it (an extraction that finishes, another tree) stops at its
next map and writes nothing (`GraphState::reset`, `build_while`); the
build for the changed tree is the only one running.

In memory each
distinct tag key, variant name, map name and raw hash is held once in a
sorted table and everything else points at it by `u32` id
(`graph.rs` `Names`, `Builder`); the text file keeps names. While it is not
ready the three methods answer `NOT_YET` with `data.index`. A tag file that
does not decode is a line in the Index's problems and a node with no edges.

The edges the Index holds, each walked both ways:

| Edge | From > to | Read from |
|---|---|---|
| `uses` | tag > tag | the tag file's references |
| `holds` | tag > raw | the tag file's raw resources |
| `in` | tag > map | the manifests |

`node.resolve {address}` answers `{address, kind, exists, indexed}` with
the canonical address, and by kind: a map's `tags`, `set` and `scenario`; a
tag's `group`, `path`, `reach` and `variants` (`[{variant, hash, count, maps}]`: one per content, so
`count` maps share each; `variant` is the first file's name or null for the
main file and `hash` the asset of the store's catalogue when it is current,
else each file is a variant); `map` and `in_map` for
`@map`; a raw's `held_by`. A well formed address that is not in the tree
answers `exists: false`; text that is no address is `INVALID_PARAMS`.

`node.links {address, direction?, edge?, limit?}` answers `uses` (out) and
`used_by` (in) as `{edge: {type: {count, items}}}`: grouped by edge, then
by the type of the other end (a tag's group, `raw`, `map`), with the first
`limit` (default 50) addresses of each and the full `count`. A `@map`
address is that map's copy: its own file's edges, and only the referrers
the map holds. A map's `used_by.in` is its tags; a raw's `used_by.holds` is
the tags holding it. A node not in the tree is `REFUSED`.

`node.reach {address}` answers `{exists, maps, count, total}` and, for a
tag, `variants`: which maps hold it, by variant with the `count` of maps
sharing each. A map reaches itself; a raw reaches
the maps of the tags holding it.

```sh
h2 studio node.resolve '{"address":"tag:weap:objects\\weapons\\battle_rifle\\battle_rifle"}'
h2 studio node.links '{"address":"map:lockout","limit":5}'
h2 studio node.reach '{"address":"tag:bitm:objects\\pixels"}'
```

`node.peek {address, from?}` reads what a click would open
([frame.md](../frame.md)): the chip, `opens_in`, `in` (maps and variants),
`here` (`{map, holds}` for the open level, else null), `changed_by`, `edit`,
`edit_strip` (`{package, maps, scope, level_scoped, applies, of, text}`),
`actions`. `from` is `level` or `repository`; without it the chain's scope
(else the open level's) applies. It does not move the chain.

`chain.get` answers `{here, links, cursor, bench, can_back, can_forward,
global, layout}`: `layout` includes the viewport share (`here`), its source
(`here_by`), the Library of the page in front (`library`: `{open, width, scope}`; `scope` is `scenario`, `all`, `changed` or `favourites`), the pane at the foot (`drawer`), the World's
tool for the open level (`level_tab`) and the open map's tags (`tags`).
With no level open, `level_tab` is null.

Each link has its `chip`, `tab`, `selection` and `scope`; chips
have no reach while the Index builds. `chain.open {address, follow?, tab?,
selection?, scope?}` opens the address on a fresh chain, and with `follow`
is one hop from the bench in front. A tag of the open level opens at once; any
other address waits for the Index (`REFUSED` for an address not in the tree,
`INVALID_PARAMS` for a tab the node lacks); `chain.back {to?}` moves back
one link or to link `to` (`-1`: Here) and closes nothing, `REFUSED` at
Here; `chain.forward` returns along the links a hop has not dropped;
`chain.close {index}` drops link `index` and the links past it (`REFUSED`
for no such link or if the close would remove Home).

`chain.layout {here?, library?, drawer?, level_tab?, tags?}` sets the viewport share (75, 50 or 20),
opens, closes, sizes or scopes the Library, docks a pane at the foot or puts it away, or picks the World's tool
([frame.md](../frame.md#the-library)).

| Field | Values |
|---|---|
| `library` | `{open?, width?, scope?}`: `open` opens or closes the pane on the page in front, `width` is a positive number of points (`null` gives its usual one), `scope` is `scenario` (`REFUSED` with no level open), `all`, `changed` (the tags edited here or supplied by a package) or `favourites`. `home` is refused: the Library is a pane |
| `level_tab` | The tool's id or its label: `outliner`, `environment`, `geometry`, `playtest`, `scripts`, `cinematics`, `sky`. `tags` is refused: the scenario's tags are `library.scope`. Choosing a tool requires an open level and brings its page forward. A tag type is not a tool: a bitmap, model, animation or HUD tag opens with `chain.open` or `shell.open` |
| `drawer` | `problems`, `jobs` (Output), `changes`, `review`, `console` or `chat` docks that pane at the foot of the page in front. An empty string puts them away. Use `imports.view` for conversions on the Games page. |

Game types are not a tool: their editors open from the bar's **Game
types** menu. `chain.open` of the scenario with the lens `light`,
`environment`, `playtest`, `scripts`, `cinematics` or `sky` shows that tool.

`tags` narrows the open map's tags in the answer ([frame.md](../frame.md#map-tags)):

| Field | Meaning |
|---|---|
| `types` | The classes kept, by id: `bitmap`, `model`, `shader`, `biped`, `weapon`, `vehicle`, `equipment`, `projectile`, `scenery`, `effect`, `particle`, `sound`, `animation`, `collision`, `structure`. `[]` is All. An unknown id is `INVALID_PARAMS` |
| `text` | Path words or type names. Use `tag.search` for converted stores |
| `uses` | A tag of the open map (id or name, as `tag.*` takes them) whose referrers alone are listed; its placements are outlined, as `tag.uses {highlight}` does. `null` lists every tag again. `REFUSED` with no level open |

The same `tags` object sets how the Library arranges and narrows its tags
([frame.md](../frame.md#content)), the state its controls use:

| Field | Meaning |
|---|---|
| `maps` | The picked maps, by name; `[]` clears the filter. A name no map has lists nothing |
| `mode` | `only_in` (tags the picked maps hold and no other map does) or `shared_by` (tags every picked map holds) |
| `group_by` | `folders`, `type` or `objects`. Objects groups the Library by owner and part, with remaining tags by class |
| `results` | `list` (default) or `tree` for ordinary searches. Objects opens branches that contain matches and restores the folds when the search clears |
| `find` | Words for the Library's own search box, as typed. They are looked for when the pane next draws (`shell.capture` in a server with no window), and `found` then says what they found |

A bad `mode`, `group_by` or `results`, or a `maps` that is not an array of names, is
`INVALID_PARAMS` and changes nothing.

The answer's `tags` is `{types, text, uses, groups, shown, total, maps, mode, group_by, results, found}`
(`maps`, `mode`, `group_by` and `results` always present). `found` is what the
Library last listed: `{words, shown, total, first, ms}`, the first ten
and the milliseconds the search took, or null before it has drawn. With a
level open, `groups` lists `{group, label, count, first}` in the list's
order, `shown` counts the listed tags and `total` the map's.
`view` is the arrangement shown (`type`, `path`, `related` or `similar`) and
`anchor` the `group:path` Related and Similar are about; the call reads both and
sets neither. `groups` is the type grouping in every view.

`tags.side {folder?, clear?, limit?}` reads the [sidebar selection](../editor-tags.md#the-side)
and recent levels. Set `folder` to a path to select it, or `clear` to true
to clear the folder. The result includes `view` (`empty`, `folder` or
`tag`), `folder`, `tag`, `continue` and `gallery`.

For a folder, `gallery` lists its tags and cached picture states, up to
`limit` cards (default 200). It needs the index and returns `NOT_YET`
while the index builds.

```sh
h2 studio chain.open '{"address":"tag:bitm:objects\\pixels","tab":"bytes"}'
h2 studio chain.back '{}'
h2 studio chain.layout '{"level_tab":"environment","here":50}'
h2 studio chain.layout '{"library":{"open":true,"scope":"scenario"},"tags":{"types":["bitmap","shader"],"text":"rifle"}}'
h2 studio chain.layout '{"library":{"scope":"all","width":300},"drawer":"jobs"}'
h2 studio node.peek '{"address":"tag:weap:objects\\weapons\\rifle","from":"repository"}'
```

`node.resolve` and `chain.open` read a `place:`, `cine:` or `game:` address
from the open level and the paired game (`app/places.rs`): well formed and
absent (another level, an index past the list, no game) answers
`exists: false`, and `chain.open` refuses it.

### Layout

Panes stand round the page in front at four places, `left`, `right`, `below`
and `foot` ([frame.md](../frame.md#docking)). `layout.get` reads them and
`layout.set` moves, sizes, closes and puts them away, as their titles, the
gaps and the Window menu do. A page without a dedicated screen uses the
shared document screen. Read `panes` after drawing the page to find the
available pane ids. Both methods are in `api/layout.rs`.

`layout.get {}` answers:

| Field | Meaning |
|---|---|
| `workspace`, `locked` | The workspace in front (`map` or `repository`) and whether its layout is locked |
| `screen` | The saved layout key. Editable and raw levels share `world` |
| `panes` | `[{id, label, place, moves, open, docked, shown, rect, size}]`, every pane the page can have, in the order of their tabs. `moves` is false for the window's own, which stay at the foot. `open` is false once closed, `docked` false while its place is put away, `shown` whether the last frame drew it, at `rect`. `size` is its saved drawer width or height, or null |
| `pane_sizes` | `{left, right, below, foot}`: the size each was given, points; null follows the window |
| `put_away` | The places put away to the window's edge |
| `side`, `side_open`, `side_width` | Saved side settings. Use `panes` and `pane_sizes` to arrange the visible docks |
| `drawer` | The window's own pane docked at the foot. The IDs are `problems`, `jobs` (Output), `changes`, `review`, `console` and `chat`. The value is null with all six put away. |
| `drawer_height` | The requested height of the foot pane in front, or the shared setting if none is in front. Null uses its usual height |
| `world_mode` | The World's tool (`outliner`, `environment`, `geometry`, `encounters`, `firefight`, `siege`, `playtest`, `scripts`, `cinematics`, `sky`); null with no level open |
| `world_beside` | The Structure document's **World beside** switch. False removes the World pane |
| `library` | `{open, width, scope}` of the Library beside the page in front: whether it shows, the width it was given in points (null for its usual one), and `scenario`, `all`, `changed` or `favourites` |
| `regions` | `[{id: "library", "main", "side" or "drawer", panel, rect}]`: the panel each region showed in the last frame and its rectangle, null for a region that took no room |
| `panels` | Every panel: `{id, label, region, open, shown, rect}`. `shown` is whether the last frame drew it, `rect` its rectangle there |

The `regions` and `panels` fields describe saved panel state and recorded
rectangles. The current screen's `panes` list names the controls in Window.
Review opens in History and Game edits is a pane of the running game.

`layout.set {panes?, pane_sizes?, put_away?, library_open?, library_width?, side?, side_open?, side_width?, drawer?, drawer_height?, world_mode?, world_beside?}`
changes the layout and answers `layout.get`:

| Key | Result |
|---|---|
| `panes: {id: to}` | Each pane of the page in front to a place (`"left"`, `"right"`, `"below"`, `"foot"`), or `"open"` or `"closed"`. `INVALID_PARAMS` for a pane the page has not, naming those it has; `REFUSED` to move one of the window's own |
| `pane_sizes: {place: points}` | Replaces the saved sizes at a place with a shared width, or height for `below` and `foot`. Null restores usual sizes |
| `put_away: {place: true}` | Puts a place's panes away to the window's edge; `false` docks them again |
| `library_open` | `true` opens the Library beside the page in front, `false` closes it there |
| `library_width` | Positive width in points, the same as `pane_sizes` of the place it is at. `null` gives the usual one back |
| `side`, `side_open`, `side_width` | Store the side settings with the workspace |
| `drawer: id` or `null` | Docks that pane of the window's under the current page, or puts them away |
| `drawer_height: points` or `null` | Sets a shared height for the foot panes. Null restores their usual heights |
| `world_mode: id` | Picks a level tool. On a raw Halo 1 map, `encounters` opens Characters and `cinematics` opens Camera tracks. `REFUSED` with no level open |
| `world_beside: true`, `false` or `null` | Sets Structure's **World beside** switch |

Any other key is `INVALID_PARAMS` naming these, the old `preset`, `move`,
`open` and `close` among them; so is a bad value. A request with a bad part
changes nothing. A locked layout refuses `side`, `side_open: false`,
`side_width`, `library_width`, `drawer_height`, `pane_sizes` and a pane's move
with `REFUSED`. The same lock applies to `chain.layout` when setting `library.width`.
`chain.layout {drawer, level_tab, here}` sets the same pane, tool and
share.

`shell.panel {panel, pinned?, size?}` changes the pin and size of one pane
using its own title and grip's settings.

```sh
h2 studio layout.set '{"pane_sizes":{"left":420}}'
h2 studio layout.set '{"drawer":"problems","world_mode":"environment"}'
h2 studio layout.set '{"panes":{"library":"right"},"pane_sizes":{"right":340}}'
h2 studio layout.set '{"put_away":{"right":true}}'
h2 studio layout.get '{}'
```

## The test, read-only

These calls read the nodes above ([frame.md](../frame.md), "The test").
The Index-backed calls answer `NOT_YET` while it builds, with how far it is.
A client that asked for progress ([agent-api.md](agent-api.md), "A call that
takes long") is held instead, told `reading the tags of every level, 12 of
30`, and answered when it is ready; the calls after it go on
(`api/later.rs`). `tag.new_from` and `tag.take` are held for every client. A copy that
`tag.new_from` makes for the open level is a tag of it when the call answers
(`App::open_new_copy`): the next call finds it. When the reading
fails, what was held is answered with why.
`chain.open` on a tag of the open level needs no Index.
Node lookups
report an absent node as `exists: false`.

Use `library.object` to read one [object](../design/tags.md#objects)
independently of the Library's filters. Supply one tag address or one
exact name, ignoring ASCII case. A missing or ambiguous name gives
`INVALID_PARAMS`. Use the distinguishing suffix or an address for a
namesake. The scope defaults to `scenario` with a level open and `all`
otherwise. An explicit `scenario` needs an open level. With `show: true`
the Library opens to that object, clearing filters while keeping the page
in front. The default read leaves the Library and its recent objects alone.

```sh
h2 studio chain.layout '{"library":{"open":true},"tags":{"group_by":"objects"}}'
h2 studio library.object '{"name":"Sniper rifle","scope":"scenario","show":true}'
```

The answer gives the object's own tag at the top. Each part lists its
tags once. `owners` counts distinct objects using a part before filters.
A link to another object has `link: true` and zero owners. Its address
can be passed to another `library.object` call. `incomplete` indicates a
truncated reference walk or problems in the Index.

| Method | Answers |
|---|---|
| `node.column {address, limit?}` | the Links column: `groups: [{edge, type?, count, items}]`, `items` being chips. Edges: `is a`, `uses`, `holds`, `used by`, `held by`, `in maps`, `placed as`, `live`, `seen in`, `names` |
| `library.list {text?, type?, map?, origin?, changed?, limit?, offset?}` | every tag path once (not a row per map), in key order: `address, mark, type, name, group, path, opens_in, maps, variants, copies, in_maps, origin, changed_by, here, actions, chip`; `total` counts the matches. `copies` is `[{label, variant, hash, count, maps}]`, each variant A, B, ... with the maps that share it; `type` is a mark letter or a group, `origin` is `disc` or `map pack`, `changed` is `none` or `any` |
| `library.object {address?, name?, scope?, show?}` | `{address, name, kind, scope, incomplete, parts: [{name, count, tags: [{address, owners, link}]}]}` |
| `bench.live {address, limit?}` | the Live lens: `paired`, `tick`, `epoch`, `stale`, `count`, `objects` |
| `bench.timeline {address, place?}` | one cutscene by `tracks` of calls with ticks, `camera_points`, `titles`, `places` it names, and with `place` the calls that name it in `lit` |
| `bench.stage {view, tool?, doc?, out?, preview?, draft?, compare?}` | the stage's Draft, Game and Diff switch ([benches.md](../benches.md), "One shape"). `view` is `draft`, `game` or `diff`; Game and Diff need `preview`, the `game.preview` params, and share one capture of it: the first press for a preview starts one `game.preview` job (`started`, `job`), later presses start none, other `preview` params start one again. `diff` with `draft` (a PNG) also answers `diff`, `bench.compare`'s result for `compare` (`out`, `noise`, `parts`). `tool` (`vr_grip`) draws that tool's Draft now (for the grip, `model.grip_draft` of its weapon: pass `map` and the model params it takes), from its open document (`doc`, a tab id; default the first open), edits not yet saved included, writes the PNG (`out`) and answers it as `draft` `{path, width, height, covered, tool, asset}`; with `diff` and no `draft` it is the Draft compared. NO_DOCUMENT when the tool has no open document. REFUSED with no game paired (Game and Diff only) |
| `bench.compare {draft, game, out?, noise?, parts?}` | two PNGs of one size compared pixel by pixel: `differing`, `share`, `max_channel`, `mean` and `differs` for the whole picture and for each of `parts` (`[{id, rect: [x, y, width, height]}]`); `noise` (default 8) is the largest channel difference that does not count. With `out`, the difference picture is written |

One World and the Engine bench ([frame.md](../frame.md), "One World"):

| Method | Does |
|---|---|
| `world.get {}` | `asked` and `source` (`game` or `draft`), `why` no new game frame comes (the game is elsewhere, exited or not running), `bring`, `here`, `halo1` (the open Halo 1 map read from its source and the way to its live view, [frame-world.md](../frame-world.md#a-halo-1-map-read-from-its-source)), the game's `map` and `on_here`. Asked for the game, `source` is `game` wherever the game is |
| `world.tool {tool?, piece?, structure?, browse_structures?, inspect?, menu?, camera?, through?, frame_picture?, textures?, building_view?, floor?, tab?}` | the World's tool in hand, taken as the strip takes it: `tool` is an id of `tools` (`turn`, `size`, `piece` and `spline` are `rotate`, `scale`, `place` and `path`); `tab` has one of the Sky and weather pane's tabs in front (`mood`, `weather`, `clouds`, `sky`, `air`) and takes Sky; `piece` is what Place puts down (`tag:<class>:<path>` or `kind:<block>`) and takes Place; `structure` turns picking the ground, walls and built-in pieces on or off. `browse_structures: true` opens the Structures shelf with Place. `inspect` selects a structure pack key in Place. `menu` opens `perspective` or `show`. For a building in hand, `building_view` takes `outside`, `inside` or `cutaway`. The last two take an optional zero-based `floor`, a storey of `building.parts` or one of `hand.floors` of a building of single pieces, and default to the ground floor. The response includes the view and applicable floor. Send `textures` alone with `before`, `now` or `both` to open the texture sheet or switch the comparison. The reply includes `textures` while the sheet is open. With `tool` set to `camera`, the result lists `cameras` by level index with name and `opens`, any script `warning`, the selected `camera` and `through`. Supply `camera` to pick one, `through` to look through it or return, and `frame_picture` to open the picture frame through that camera. `view.camera` sets the preview lens. `{}` reads. Answers `{tool, piece, structure, tools: [{id, key, off}]}`, `off` saying why a tool cannot be taken; REFUSED with that reason when it is asked for |
| `world.pick {x?, y?, select?}` | the World's pick of anything the game drew ([world-pick.md](../world-pick.md)): `{x, y}` (fractions of the picture) asks the game's `world.pick` there at the next frame as the hover does, `select: true` as a click does (the first seen record is selected with its area and tag, objects first, the structure only while `world.tool {structure: true}`; it is shown in Properties); `{}` reads `pointer`, `pending`, `hover` (`at`, `hit`, `under`), `picked` (`record`, `label`, `area`, `tag`, `definition`, `under`) and `note`. REFUSED for a point with no game paired |
| `world.source {source}` | for tests: set `game` or `draft` for the World, which otherwise follows Play |
| `world.lighting {mode?}` | the lighting of Studio's own game: `retail` or `dynamic` (`evolved` reads as `dynamic`) (none reads `mode`, `paired` and the `modes`). Each choice sends `settings.set graphics.lighting` to the paired game, live. Kept for the session and applied to each game Studio starts; with no game it waits for the next start ([game view](../game-view.md), "Lighting") |
| `world.sun {time?, yaw?, pitch?, scale?, sweep?, reset?}` | the live sun of Studio's own game, the Sun strip shown under the Lighting menu's Evolve: `time` a fraction of the day (0 to 1, 0.5 noon), sent as `render.sun`'s `time` in clock hours so the game moves the sun and the moon on the map's world ([day-night.md](../../../engine/native-render/lighting/day-night.md)); `yaw` and `pitch` in degrees (pitch -90 to 90; either stops the time), `scale` (0 to 2), `sweep` (seconds a day takes, `true` for the menu's speed, `false` to stop; the time of day advances each frame; a yaw or pitch stops it), `reset` (the tag's sun at scale 1, first). None reads `shown` (Dynamic is chosen), `paired`, `tag`, `time`, `hours`, `by_time`, `yaw`, `pitch`, `scale`, `sweeping`, `seconds`. Sent to the paired game as one `render.sun` a frame while the lighting is Dynamic; kept for the session and sent again to each game Studio starts ([game view](../game-view.md), "Sun") |
| `world.move {address, to}` | the placement `address` moved to `[x, y, z]` in the open level, as the World's gizmo moves it: one undo step, saved with the level, no patch. Answers `{address, list, index, position, scope}`. REFUSED for another level's placement and one the level lacks |
| `clouds.params {}` | the volumetric clouds panel ([benches.md](../benches.md), G5): the paired game's cloud parameters, the `clouds.*` its `render.param` lists and no others, each `{name, field, value, set, about}` (`value` the set one, else the layer in force's from `render.clouds`), with the `map`, the layer's `source` and the layer in force as `yaml`. Read about every two seconds while it is read; empty with no game (`paired` false) |
| `clouds.set {name, value}` | one cloud parameter for the paired game, sent as `render.param` on `clouds.<field>` once a frame: `name` a field (`coverage`, `wind.x`) or its `clouds.` name, `value` a number or null (the map's `clds` tag's). The game holds it over the loaded layer across map loads until reset. REFUSED with no game paired; INVALID_PARAMS for a name the game does not list ([clouds.md](../../../engine/native-render/post/clouds.md), "Tuning live") |
| `clouds.save {write?, add?, remove?}` | saves the map's cloud layer, its `clds` tag ([light-lens.md](../light-lens.md), "Clouds and the world as tags"; [clouds.md](../../../engine/native-render/post/clouds.md), "The cloud tag"): the layer now (the open map's tag as edited, or the fields kept over the source while the open map holds none) into the source of the `content/sky` item that gives the map its tag, only the changed `fields` lines rewritten in place, read back before it is written. `add: true` on a map no item takes plans its own `tags/<map>.clds.yaml` (from the open map's tag, else the defaults) and an item naming it alone, last in `package.toml` (a source of that name no item names, one a `remove` left, is taken back as it is). `remove: true` plans the opposite: the item that gives the map its tag names it no more (an item of the map alone leaves `package.toml`, its source stays), so the map draws no clouds from its next build; written, the viewport draws no clouds at once: the renderer's layer, every `clouds.*` override over it and the open map's tag until its next build are all out of the picture (taken back by `add`). Without `write` it answers the plan (`map`, `file`, `new_item`, `changes`, `files` with `before` and `after`, `shared_with` the other maps the item takes); `write: true` writes it, refused when a file changed since. No game needed. REFUSED with no map, with no item (without `add`, or with `remove`), with one already (with `add`), with an item whose `maps` is a scope (with `remove`), with both `add` and `remove`, with nothing changed, or when the source would not read back |
| `clouds.style {name?}` | puts a cloud style on the map's `clds` tag, as a ready-made sky of the clouds' pane does ([clouds-editor.md](../clouds-editor.md), "Ready-made"): `name` one of `cumulus`, `cumulonimbus` (the card Nimbus), `torn`, `stratocumulus`, `altocumulus`, `cirrus`, `stratus`, `overcast`, `clear`. It sets the layer's shape, places the clouds by it and not by the painted sky (`own_place`), and keeps its light, wind, offset and reach, as one undo step: a tag edit (live on a paired game) while the open map holds the tag, else kept over the source. `clouds.save` writes it. Answers `{style, wrote: tag|draft, layer, styles}`; without `name`, only `styles`. REFUSED with no map or no `clds` tag; INVALID_PARAMS for another name |
| `clouds.render {path, size?, yaw?, pitch?, zoom?, style?}` | writes a 3D picture of the map's cloud layer as a PNG at `path` ([clouds-editor.md](../clouds-editor.md), "The pictures"): the game's cloud march over a plain sky, lit by the map's sun at the hour, from a camera that goes round the middle of the layer (`yaw`, `pitch` in degrees, `zoom` a share of the framing), settled. `style` draws a style over the layer without putting it on the tag. Answers `{path, width, height, sun, camera, style, cloud_share}`, `cloud_share` the share of pixels the clouds changed. NO_GPU with no renderer; REFUSED with no map or no `clds` tag; never into a Git checkout |
| `sky_light.save {write?}` | **Save to scenario** for the sky light: the atmosphere dials set this session (`sky.authored`, `sky.cloud`, `sky.repaint`, `atmo.rayleigh`, `atmo.mie`, `atmo.albedo`, `atmo.scale`, `fog.aerial`), at their values in force (`render.clouds`' `sky_light`), into the map's `sky-light` item of `content/sky`, by the rules of `clouds.save`; a new file is `<map>.light.yaml`. Without `write` it answers the plan; `write: true` writes it, refused when a file changed since. REFUSED with no game, before the game's item has every set in it, with no dial set or with no package ([light-lens.md](../light-lens.md)) |
| `light.params {}` | the Sky and the Light tool's dials: every parameter the paired game's `render.param` lists and no others, in `groups` (`sun`, drawn as the Sun strip; `lightmaps`, `atmosphere`, `clouds`, `other`), each `{name, label, value, set, about, control}` with `control` `{kind: slider, min, max}`, `switch` or `choice` (`choices`). Also `sun` (as `world.sun`), `lighting`, and `clouds` `{map, source, path, save}` (`save` why Save to scenario cannot run, null when it can). Read about every two seconds while it is read; empty with no game (`paired` false) |
| `light.set {name, value}` | any parameter the paired game lists (`lightmap.scale`, `nobake.sky`, `clouds.coverage`), as a dial sets it: `render.param` at the next frame, `value` a number or null (its default; a cloud field's is the map's item's). A second set before the frame replaces the first. REFUSED with no game paired; INVALID_PARAMS for a name the game does not list |
| `lighting.bake {map?, maps?, bsp?, all?, tier?, quality?, memory?, skip_up_to_date?, ask?, confirm?}` | the Light tool's **Bake**, of a custom map only ([light-bake-background.md](../light-bake-background.md#which-maps-bake)): `h2 lighting lightmaps <map> [--bsp N \| --all] --tier T --data <data root>` as the background job `bake-lightmaps`, answered at once with its `id`. `map` defaults to the open level's, else the paired game's; `bsp` (default 0) or `all`; `tier` `draft`, `standard` (default) or `final`. When it succeeds Studio sends `lighting.reload` to the paired game, if one is paired (`lighting.bake.result`'s `applied`). REFUSED while another bake or a queue runs ([light-lens.md](../light-lens.md#bake)), and for a map that is not custom (Halo 1, 2 and 3 maps and maps built from them keep their shipped lighting), `ask` included. With `maps` (a list of names, or `"all"`: every custom map under the data root) it starts the [Generate lightmaps](../light-lens.md#generate-lightmaps) queue instead, one job per map in order: `maps` and `map` together are INVALID_PARAMS, `bsp` takes a one-map list, `all` (default with `maps`) is every BSP, `memory` is `low`, `balanced` (default) or `high`, `skip_up_to_date` (default true) maps to `--resume`; it answers `{queued, maps, bsp, all, tier, queue}` with the queue as `lighting.bake.queue` reads it, REFUSED whole when any map is not custom, and with no custom map for `"all"` (`quality` is `tier` by another name: `draft`, `standard` or `final`.) The window's **Bake lightmaps** (View menu, Level → Lightmaps, command pane) is the same bake of every BSP of the open level, at the quality it picks. A bake that fails opens its log in Jobs. The tool's **Bake <map>** button asks first (a dialog: what bakes, **Bake**, **Not now**): `ask: true` is that click (the same params, nothing starts; answers `{asked, question, map, all, tier}`), then `confirm: true` starts the waiting bake (answers as a started bake does) and `confirm: false` drops it (`{dropped}`); `confirm` with none waiting is REFUSED. A call with neither bakes at once |
| `lighting.bake.queue {wait_ms?}` | the queue's state: `state` (`idle`, `running`, `done`, `cancelled`), `active`, `tier`, `memory`, `skip_up_to_date`, `percent` (all maps, weighted by BSPs), `counts` (`queued`, `running`, `done`, `kept`, `failed`, `cancelled`), `estimate_seconds` (6 s a BSP left), `summary`, and `items`: each `{map, bsp, all, state, percent, job, bsps_done, bsps_kept, bsps_expected, seconds, error}`. A failed map does not stop the rest. `wait_ms` (at most 60000) holds the call until the queue ends, and the window does not draw meanwhile |
| `lighting.bake.result {id?, wait_ms?}` | a bake read from its log: `state` (`running`, `success`, `failed`, `stopped`), `done`, `failed`, `error` (`cancelled` for one that was stopped), `seconds`, `outputs` (the `.h2lm` written) and `bsps`, each `{bsp, state, tier, seconds, bytes, memory, phases: [{name, seconds}], phases_line, transport_phases, bundle, error}` from its "baking at", "phases, memory" and "baked in" lines; `applied` is true once the paired game took the bundle (its swap answered), with `applied_at_ms` (unix ms; null before, and with no game paired the next game start reads it); `reload` is the paired game's (`idle`, `sending`, `done` with each BSP's `hash` and `bundle_hash`, `refused` with `why`). `lifecycle` keeps the bake's phases apart: `started_ms`, the first `panic {at_ms, text}` (also its `error`), `cleanup {at_ms, how}`, `output` and `reload {state: waiting, applied, skipped, not_applied}`; a reload only applies to its own map, so a game on another map is not asked and the bake reads `skipped` ([light-bake-background.md](../light-bake-background.md#a-bakes-phases)). `id` defaults to the last bake; `wait_ms` (at most 60000) holds the call until it ends, and the window does not draw meanwhile |
| `lighting.status {id?, wait_ms?}` | where the last (or `id`'s) bake stands: `progress` (the line the window shows), `percent`, `done`, `failed`, `error`, then the same result as `lighting.bake.result` (`bsps`, `outputs`, `reload`, `applied`, `applied_at_ms`). When a bake succeeds the World and a paired game on the baked map take its lightmaps at once |
| `lighting.bake.cancel {id?}` | stops the bake's process (`job.stop`); it reads `stopped`, and a BSP already written stays written. With no `id` while a queue runs it stops the queue instead: the running map's job, and the maps waiting are dropped (`{queue: "cancelled", dropped, state}`). Any cancel holds the background bake and, of a queue's bake, cancels the whole queue: nothing starts again until `lighting.bake` or `lighting.bake.auto {enabled: true}` |
| `lighting.bake.reload {}` | `lighting.reload` on the paired game at the next frame (the active BSP's world reloads, the map stays); the answer is the reload's state. REFUSED with no game paired |
| `lighting.view {open?, shading?}` | the lightmaps in the World ([light-lens.md](../light-lens.md#lightmaps)): `open: true` shows the Light tool's lightmaps section with the side panel (Baked light on a custom map, else How the baked light is drawn; `App::lightmaps_section`), as Level → Lightmaps does (`REFUSED` with no level open; `open: false` and `confirm` are `INVALID_PARAMS`: another World tool leaves the section, and the Bake confirm is `lighting.bake {ask}`); `shading` sets the World's look. Answers `{open, shading, shadings, game:{told, mode}}`: `open` is whether that section shows, `game` what the paired game was sent (`render.mode`), null with no game |
| `lighting.lightmaps {map?}` | lightmaps at a glance ([light-lens.md](../light-lens.md#lightmaps)): `custom` (Studio bakes the map) and `refused` (why not, else null); a map that is not custom answers no `bsps`, no `bake`, `auto` null and the `view` alone. Then `bsps` (each baked with its newest bundle `bundle`, `state` (the hash), `bytes`, `baked_ms` and `older_bundles`, or `baked: false` with the last bake's `state` and `error`), `baked`, `last_baked_ms`, `rebake_needed`, `stale` (why the bakes are out of date: the recipe, or edits to the level's geometry or lights not baked yet; null when current), `confirm` (the Bake confirm's question while one waits), `auto` (`enabled`, `phase`, `words`), `bake` (the running or last job: `state`, `running`, `percent`, `progress`, `seconds`, `error`, `applied`) or null, `queue_running`, and `view` (`shading`, every `shadings` `{id, label, debug}`, the game's `lighting` and `game_mode`). Reads only |
| `lighting.bake.status {rescan?}` | the level's lighting bake kept current in the background ([light-bake-background.md](../light-bake-background.md)): `phase` (`up_to_date`, `settling`, `waiting_for_save`, `baking`, `failed`, `no_level`, `not_custom`: the open map is not baked, with `refused` saying why), `words` (the foot line), `mode` (`background` or `on_save`), `areas_left`, `dirty` (`bsps`, `areas`, `causes`), the `queue` of pieces (`bsp`, or `pages` with their areas and pages), the piece `running` with its percent, `estimate_seconds`, `page_seam` (false while no area to page table is read, so a local edit bakes its BSP), `scan_error`. `rescan` reads the open map's bake inputs now |
| `lighting.bake.auto {enabled?, mode?, save?, ask?}` | steers it: `enabled` (default false: baking by itself is an opt-in; off, dirty work raises the World's "Lighting out of date" chip and nothing starts until `ask: "bake"`; `ask: "dismiss"` closes the chip), `mode` (`background`, `on_save`, `auto`: by the level's size), `save` (a level that bakes on save was saved). Answers `lighting.bake.status` |
| `lighting.recipe {map?}` | the map's lightmap recipe as the bake resolves it: `values` (`sun_radius_deg`, `shade_density`, `sky_gain`), every field in `recipe`, the `file` a save writes and its `package` (the last `lightmap` item that takes the map; `shared` when that item takes other maps too), `from`, and `rebake_needed` |
| `lighting.recipe.set {map?, values}` | writes the named fields into that file: only their lines change, comments stay, a field the file lacks is added; checked as the bake checks them. Answers as `lighting.recipe` with `written`, and `rebake_needed` until a bake started after it succeeds. INVALID_PARAMS for an unknown field, REFUSED for a value out of range, a file changed since it was read, or a map that is not custom |
| `light.sets {action?, name?, lighting?, slot?}` | the Light tool's named dial sets and A\|B ([light-lens.md](../light-lens.md), "A/B"), kept per map (the paired game's, else the level Here) through one store (`place`). `action`: `list` (default), `save {name}` (every dial set now, the lighting and the Sun strip's pose), `apply {name \| lighting}` (the set's dials, every other set dial back to its default, its lighting and sun), `delete {name}`, `slot {slot: a\|b, name \| lighting}`, `flip` (the other slot on, applied). Answers `map`, `place`, `sets`, `ab {a, b, on}`, and `applied {params, missing, lighting, sun}` or `saved`. Dials match by name; `missing` names the set's dials the game no longer lists. REFUSED with no game for save, a set's apply and a flip onto a set |
| `light.view {term?}` | a term view ([light-lens.md](../light-lens.md), "Term views"): `dynamic` (`lightmap.view` back to its default) or `ambient` (`lightmap.view` 5), with Lighting Evolve chosen. None reads the `term` the dials show (null for another) and each term's `off`. REFUSED with no game or when the game lists no view dial for the term |
| `light.inspect {pick?, index?, frame?}` | the per-light inspector ([light-lens.md](../light-lens.md), "Per-light inspector"): `lights` (`sim.lights`' lights then its glow lights: `index`, `handle`, `source`, `definition`, `position`, `radius`, `intensity`, `colour`, `colour_b`, `forward`, `cone`, `drawn`) and the `light` shown. `pick [x, y]` (fractions) asks `render.pick {lights: true}` and shows the strongest light, matched to the list by position; `index` shows a row; `frame` brings the World's camera round to it. Calls go out at the next frame (`pending`). REFUSED with no game for a pick or an index |
| `light.list {kind?, in_view?}` | the Lighting tool's list ([lighting-editor.md](../lighting-editor.md)): `rows` of every light of the open level, in groups `placed` (the open level's `light_fixtures`), `tag` (the map's `ligh` tags), `emitter` (the paired game's structure and object glow lights from `sim.lights`) and `sun` (each scenario sky's lights). Each row `{id, kind, name, source, tag, placement, colour, intensity, radius, falloff, cone, shape, gel, flare, flicker, position, aim, bake, live, in_view, bsp, placed, own_shape, to_come, read_only}`; `to_come` is a light whose tag an enabled package adds and the open map does not hold; `bake` is `baked`, `dynamic` or `both`; `live` names `light.inspect`'s rows of the game's lights of it. `groups` counts each kind; `kind` and `in_view` filter `rows`. `tool` is the tool's state (`selected`, `hidden`, `in_view`, `moving`, `solo`, `muted`, `waiting`, `said`). INVALID_PARAMS for an unknown kind |
| `light.edit {id, colour?, intensity?, radius?, falloff?, cone?, gel?, flare?, flicker?, bake?, position?, select?, frame?, switch?, rebake?}` | one light, as the tool's selected light: a light tag's look on its tag (live in the game); a placement's look on its tag (shared by `placed` placements), its `position`, its `bake` and, when it has one (`own_shape`), its own shape as edits of the open level, one undo step a call; the sun's `colour` and `intensity` on its sky tag. `cone` is degrees; `gel: null` takes the gel off and `flare: null` the lens flare; a moved placement keeps the way it points; `flicker: false` clears the brightness and colour animation. `frame` brings the World round to it; `switch` `solo`, `mute` or `all_on` switches the game's light passes (`render.toggle light.skip<N>`, the number read off a `render.pick` at the light, `tool.waiting` until it is); `rebake` bakes its BSP (draft) through the bake queue. Answers `{id, wrote: [{to: tag\|level, path, value}], light, tool, rebake?}`. INVALID_PARAMS with nothing asked and for a colour outside 0 to 1; REFUSED for a light the level lacks, an emitter's look, a field its kind does not take and a solo or mute with no game, each saying why |
| `light.place {action, id?, tag?, at?, to?}` | the tool's placement buttons and its World gizmo: `add {tag, at?}` (a light of `ligh` tag `tag` at `at`, default the camera's focus: a copy of one of its placements, else a new row, with its palette entry when it needs one), `duplicate {id}` (half a unit along x), `delete {id}` (the last row takes its place in the list), `move {id, to}`. Each is an edit of the open level and one undo step, in `light.list` at once, saved with the level and in the game when the level loads again. Answers `{id, rows, tool}`. INVALID_PARAMS for an unknown action or an id that is not `placed:<i>`; REFUSED for a placement the level lacks, a tag that is not a light tag of the map and a level with no room for another light |
| `light.new {at, toward?, preset?, kind?, tag?, name?, colour?, brightness?, reach?, falloff?, cone?, height?, near?, gel?, bake?, shadow?, flicker?, beam?}` | a light made and aimed ([level-lights.md](../level-lights.md#new-lights)): from a `preset`, or a plain one of `kind` (default a `frustum` with `toward`, else a `sphere`). `reach`, `falloff`, `near` and a beam's `length`, `start` and `end` are metres, `cone` degrees; `at` and `toward` are the level's units. `flicker` is a style's name or `{style, hertz, low, high}`, `beam` is `{length, start, end, strength, colour, like}`, and null takes a preset's off. One undo step of the level, with a light tag of its own in the level's package, in its folder; with `tag` only the row, whose shape and bake may be its own. Answers `{id, tag, package, files, beam, light, notes}`. INVALID_PARAMS for a preset, kind or style there is none of, a cone's param on a sphere, and a look given with `tag`; REFUSED with no level open, a cone with no `toward`, a sphere with one, a level with no package or no room, a taken `name`, a value the game could not use, and a gel or `beam.like` the map does not hold |
| `light.presets` | what `light.new` starts from: `{presets: [{name, label, place, kind, colour, brightness, reach, falloff, cone, height, near, bake, shadow, flicker, beam}], kinds, flickers, world_unit_m}` |
| `lighting.at {at? \| uv?, normal?, bsp?, wait?}` | what lights one spot of a surface ([level-lights.md](../level-lights.md)): the point `at`, or the surface under `uv` in the World's picture. Answers `{state: ready, bsp, point, normal, lights, suns, elsewhere, direct: {baked, live_only}, page, warnings}`. Each of `lights` and `suns` is `{id, name, tag, state, share, adds}` with `state` `lights`, `blocked` (with `blocked_by {at, shader}` and `would_add`), `out_of_reach`, `outside_cone`, `facing_away`, `not_modelled` or `unread` (with `why`), brightest first. `page` is the lightmaps' own value there, `retail` and `ours`. `{state: reading}` while the BSP is read: ask again, or `wait`. INVALID_PARAMS with neither or both of `at` and `uv`; REFUSED with no level open, for a point on no surface (without `normal`) and a point in no BSP |
| `env.get` | the map's time of day ([light-lens.md](../light-lens.md), "Time of day"), the Sky tool's bands and The day: `draft` (`cycle` static, cycle or scripted; `hour`, null for the sky's own sun; `sun`, a dragged sun's `{yaw, pitch}`; `period_minutes`; `start_hour`; `strength`; `clouds`, the cloud fields changed over the `clds` source), `saved`, `dirty` (the time of day only), `place`, the `hour` now with its `clock` and the Sun strip's `sun` pose (`yaw`, `pitch`, `light`), the map's `world` and `day_sun` (`yaw`, `pitch`, `on_path`, the `moon` when it casts, the viewport preview's `light` and `ambient` ratios; null with no sky sun), `custom_sun`, `playing`, `cloud_cover` (the `clds` tag's cover now; null with no cloud layer), `clouds` and `world_tag` (each tag's `map`, `tag` in the open map, `source`, `shared_with`, its `layer` or `world` now, the fields `changed` since the source, `problem`, `can_add`), `presets`, `speeds` (Real time the world's day), `cycle_declared`, each sub-panel's dials (`panels`) and the live `lights` count |
| `env.get` lighting | `shadows` reports the last coverage, age and pending request. `clusters` reports the camera or indexed cluster, its light choices, saved overrides and pending edits. Reads refresh on demand. |
| `env.set {night?, exposure?, save?}` | Edits the map’s [Environment](../light-lens.md). `night` accepts the names and ranges in `env.get` → `night.dials`. `exposure` takes `target`, `day_min`, `day_max`, `night_min`, `night_max` and `rate`. Omitted fields keep the draft. Null resets a field or section. The night range must enclose the day range. Set `save` to keep the draft for this map, for the edit target (with none, Unsorted, `scratch`). |
| `env.set {clusters}` | Send alone. Select with `at`, edit with `set` or `clear`, and use `save`, `load` or `reapply` for the [map file](../cluster-light.md). Read back until `pending` is empty. |
| `env.set {compare}` | `retail` or `dynamic` alone. Switches the lighting comparison, preserving the draft and clock. `env.get` reports `selected_lighting`. |
| `env.set {time?, cycle?, period_minutes?, start_hour?, strength?, cloud_cover?, world?, world_tag?, own_sun?, revert?, save?}` | changes the time of day (on a level with a sky of its own, `time`, `cycle`, `start_hour` and `period_minutes` change that sky's clock as one step of Undo, and `strength` is refused: it is the sky's `sun.strength`); Studio's viewport previews it at once and a paired game gets it at the next frame (`sent`: the `sun.time` and `sun.time.speed` params, the Sun strip's `render.sun`, Lighting Evolve when chosen; null with no game); `time` is a static sun's hour or a cycle's start, in hours, a clock (`18:30`, `6pm`) or a word (`env::TIME_WORDS`: dawn 6, sunrise 6.5, morning 9, noon 12, afternoon 15, sunset 17.5, evening 18.5, dusk 19.5, night 22, midnight 0), and drops a custom sun; `cloud_cover` 0 clear to 1 overcast, written into the map's `clds` tag with the light its weather moves (`sun_strength`, `sun_tint`, `ambient`; [light-lens.md](../light-lens.md), "The cover's weather"; null: the source's back); `world` `{kind?, latitude?, tilt?, day?, day_length_hours?, axis?, ring_width?, ring_shadow?}` written into its `wrld` tag, a value null clearing its `own_` bit; `world_tag` `add` gives the map its own `wrld` tag (the source a remove left taken back as it is) and `remove` takes it away (the item names the map no more: a planet whose noon sun is the sky's from its next build), not with `world` in the same call, `world_tag_said` saying what was written; `tags` says where each went (`tag`, live on a paired game at its next frame, or `draft`, kept over the source while the open map holds no such tag); `own_sun` the sky's own sun; `save` keeps the time of day through the store (`saved_to`), which the game loads the map at, for the edit target, which the file names as `package` (`saved_package`), and writes the tags' changes into their `content/sky` sources (`tags_saved`). With no edit target `save` goes to Unsorted (`scratch`). REFUSED with no map, for `time` on a scripted map, for a cycle on a game with no `sun.time.speed`, and for `cloud_cover` or `world` on a map with no such tag; INVALID_PARAMS out of range |
| `env.sun {yaw, pitch}` | the viewport's sun drag: on the map's day path (within 3 degrees) the day takes the hour there (`path_hour`); off it the sun stands as a custom sun, the cycle paused. Answers as `env.get` with `path_hour` and `sent` (`sun.time`, or the Sun strip's yaw and pitch). REFUSED with no map and on a scripted map; INVALID_PARAMS without both angles or a pitch outside -90 to 90 |
| `env.tab {tab?}` | a section of the World's Sky tool or its Light tool ([light-lens.md](../light-lens.md#sections)): `tab` takes the tool that has it and opens it there. `weather`, `sun`, `sky`, `clouds`, `fog`, `air` and `world` are Sky's; `bounce`, `bake` (a custom map only) and `more` are Light's. Without it reads. Answers `{tab, tabs}`, `tab` the section asked for last |
| `env.sky {choice?, preset?, seed?, body?, resurvey?, save?}` | the map's sky ([light-lens.md](../light-lens.md), "Original sky or 3D sky"). The sky is **one resolved selection**: a **pick** (a preset's name) and the **edits** the owner made over it, apart; the bodies are what the pick resolves to on this level plus the edits (`sky_light::preset::SkyPreset::resolve_with_edits`, the one resolution a map load, a pick and the game's `render.environment` end in). `choice` `original` (the level's sky as painted, untouched; the preset's air comes off with no reload) or `3d` (the first 3D choice on a map is the map's own preset when it resolves whole, else the level's sky read by the survey). `preset` picks a sky preset by name (a `sky-preset` item of `content/sky`) and clears the edits of the pick before. What the preset draws is part of the level: the art its bodies wear (the `sky ` tag its `seed` names, with its render model, shaders and bitmaps) and its far models are copied from the user's installed maps into the map's package as `3D sky:` take patches, and the play copy applies them. It is **refused**, with the reason and nothing written, when a source is missing, a part the preset requires is not in the level's sky (when the sky holds the art) or the preset cannot be drawn (`unavailable`). With the art held the bodies are resolved against the level's sky; otherwise the draft keeps none and the game places them from the copied sky at load. `body {index, yaw?, pitch?, size?, radius_km?, distance_km?, tilt?, colour?}` edits one body (a sphere's centre `yaw` and `pitch`, angular radius `size`, true radius `radius_km`, `distance_km` (setting it alone sets `radius_km` at the same `size`), bands' lean `tilt`; the ring's spin axis `yaw`, lean `tilt`, band width `size`, radius `distance_km`; degrees, km, colour linear 0 to 1); on a resolved sky it is recorded as an edit keyed by the part the body wears, so it follows the body across a reload. `resurvey` (Read again) reads the bodies from the level's sky and **clears the pick and the edits**. `seed {name, label?, write?, replace?}` writes a preset from the level's sky and answers `seeded {name, yaml, said, written, replaced}`; it is create-only (an existing file is refused unless `replace`), atomic, and checked (name, label, bodies, the YAML read back) before anything is written. `save` keeps the map's environment, as `env.set {save}`: a resolved sky saves `"sky": {"choice", "preset"}` and `"edits"` (never the bodies); a sky of bodies of its own saves `"bodies"`. **The whole request is checked before any of it is done**: a refusal (a pick that does not resolve whole, `choice` `original` with `preset` or `resurvey`, `preset` with `resurvey`, a body index or value out of range, a save the validator refuses) changes nothing in the draft, the renderer or a file. Studio's viewport draws each change at once; each distinct action is its own Cmd+Z step (a pick, a reset, a read, a choice; only one body control's drag merges). Answers `sky` (`choice`, `preset`, `edits`, `resolved` (the bodies are a view of the pick and edits, not saved), `presets` (`name`, `label`, `about`, `seed`, `family`, `own`, `bodies`, `layers`, `picked`, `unavailable`, `held`, `refused`), `bodies` each with `index`, `kind`, its fields, `source` and `ranges` (a sphere's `distance_km` range follows its pair, so a moon stops short of the planet); `dirty`; `drawn`), `survey` (`bodies` and `said`, or `error`), `seeded`, `said`, `saved_to`, `saved_package`. `env.get` carries the same `sky`. With no edit target `save` goes to Unsorted (`scratch`). REFUSED with no level open, a pick that is not whole or not drawable, `3d` on a level with nothing to draw, and a seed that would overwrite; INVALID_PARAMS for a field out of range or a body not there |
| `sky.list {query?, family?}` | every 3D sky preset Studio can wear ([sky-library.md](../sky-library.md)): the shipped `content/sky` package's and the local `sky-*` packages' under `<data>/packages/`, each as Studio reads it (its draft when one is held). `query` is the picker's search; `family` is `halo1`, `halo2`, `halo3`, `earth`, `space` or `other`. Each row: `name`, `family`, `label`, `about`, `bodies` (`kind`, `colour`, `yaw`, `pitch`, `size` as written), `layers`, `far`, `maps`, `seed`, `worn`, `fits` (`true` or `{refused}` for the open level, as `env.sky {preset}` judges it), `live` (wearing it needs no map load), `draft`, `local`, `package`, `overrides` (a local preset standing over a shipped one of its name). Answers `{skies, worn, dir, local_root, problems}` |
| `sky.get {name}` | one preset whole: `sky` (every preset key as JSON), `yaml`, `path`, `draft`, `local`, `package`, `overrides`, `worn`, `ranges` (each body's dials' ranges). REFUSED for an unknown name |
| `sky.set {name, label?, about?, atmosphere?, layers?, world?, body?, add_body?, remove_body?}` | edits the preset's draft, held in Studio by name; no file is written. `atmosphere`, `layers` and `body {index, ...}` merge key by key (null takes a key out; `art` is replaced whole); `remove_body`, then `add_body {kind, ...}`. Checked as its YAML read back (unknown keys, at most 3 bodies, each dial in range) before the draft changes. On the preset the open level wears the draft is drawn at once with the pick and the edits kept (`live`). Answers `sky.get`'s answer. INVALID_PARAMS for an edit that does not read or check |
| `sky.revert {name}` | drops the draft; the file's preset is back in force when worn (`live`). Answers `sky.get`'s answer with `reverted` |
| `sky.save {name}` | writes the draft and drops it. A shipped preset is never written: its first save copies it into its own local package `<data>/packages/sky-<name>/` (`_` as `-`), same name and `maps`, label gaining " (edited)"; later saves write that copy. The source's leading comment lines are kept. Answers `sky.get`'s answer with `saved_to`. REFUSED with no draft or a source changed on disk since the draft began |
| `sky.new {from, name, label, maps?}` | a copy of `from` (its draft when held) in a new local package `sky-<name>`, `maps` the open level when left out (`[]` for none). Create-only. Answers `sky.get`'s answer with `written`. REFUSED for an unknown `from` or a taken name; INVALID_PARAMS for a bad name, label or map |
| `view.pick {uv, select?, size?, cycle?}` | what a plain left click at `uv` (0 to 1 over the viewport's picture, x right, y down) picks ([light-lens.md](../light-lens.md), "Sky, clouds and sun in the viewport"), tested in the viewport's order: `sun` or `moon` (their handle within 14 points; not on a scripted map), `live`, `placement` (`block`, `index`), `volume` (a placement, volume or navigation pick behind the shown structure is not picked unless X-ray is on; `cycle: n` takes the nth thing behind the first, as Alt-click does), `nav` (`nav`, `index`), `structure` (`id`, a ready-made structure; `cycle: 1` takes what it is made of), `surface` (`index`), `none` (a shown surface with nothing on it: `point`), else open sky: `clouds` at 12 degrees up and higher while the map has a cloud layer (`has_clouds`), `sky` below. Also `ray`, `elevation`, `sun` (`[yaw, pitch]`, null with no sky sun) and `picked`. `select: true` does what the click does: sun, moon, sky and clouds set `picked` (the clouds' editor is not opened) (the inspector's Sky, Clouds and Sun panels), the sky and the clouds clearing the selection; anything else is selected as a click selects it. `size` is the picture in points (default the window's aspect, 540 high). NO_DOCUMENT with no map open; INVALID_PARAMS for a `uv` outside 0 to 1 |

## Pixels

The picture document and its 3D preview ([pixels.md](../pixels.md)). Code: `api/pixels.rs`. Tests: `api::tests::pixels_tests`.

| Method | Does |
|---|---|
| `pixels.import {tag, copy?, file?, layer?, package?}` | opens a bitmap tag in the bench (the package's saved layers, else image 0 of the open map's copy), or puts a PNG in as the image or, with `layer`, as a new paint layer. Answers the document's shape and `live` (strokes reach the paired game). `copy` 1 and up is a smaller copy, a document of its own over what the full size makes; `copies` says how many there are, the full size counted, and `copies_kept` how many of those the game has pixels of: a compressed picture has none under one block of 4 by 4 pixels, and one past them is refused. `note` says when the package has paint on such a one. `pixels.stroke` and `pixels.layer` take `copy` too, and `tag` without it is the full size |
| `pixels.stroke {op, ...}` | one edit, one undo step: `brush`, `erase`, `fill`, `pick`, `undo`, `redo`, `layer.add`, `layer.remove`, `layer.show`, `layer.hide`. `read` answers texels of the composite. `press` true has a brush stroke sink into the bumps of the material the picture is in too, on their layer Pressed in; the two are undone together. `piece` true keeps a `brush` or `erase` stroke inside the piece of the wrap its first point is in |
| `pixels.layer {op?, layer?, image?, ...}` | the layers whole: `read` them, `set` a layer's name, opacity, mix, lock, whether it paints the alpha, or whether it is `relief` (on a picture of bumps, `bumps` true, where a new layer is: white stands out, black sinks in), `move`, `duplicate`, `join` (into the one under it), `mask`, `unmask`, `clear`; `apart` says whether the picture's alpha is a channel of its own. `image` picks another image of the bitmap |
| `pixels.mips {size?, format?, level?}` | the composite's mip chain; `size` and `format` resize or reformat first (the patch reloads the map). What is painted after `size` is as fine as that, and the open map shows it at the size it had; a size the game takes no picture of is `INVALID_PARAMS` |
| `pixels.save {package?, maps?}` | the flattened PNG, the layers, the smaller copies that have paint and one `raw` patch into a local package. For a picture the package itself adds, its item is written instead: `patch` is null and `source` is the item's own. `source` and `files` say what the files are called: a second picture of one name has `-2` after it |
| `pixels.rename {name, tag?}` | another name for a picture a package adds itself: its item's tag, its PNG and layers, and every place its own package names it. `name` is the last part of the path or the whole of it. Answers `{tag, source, said}`; `said` names the other packages that still use the old name. `REFUSED` for a picture of the game, or a name the package has already |
| `pixels.keep {tag?, format?, copies?, usual?}` | how a picture a package adds itself is kept in the game: its format (`auto` is the smallest that holds it; `p8bump`, for bumps alone, is one byte a pixel into the game's list of directions, and `argb8888` keeps them whole) and whether it has smaller copies. With none of the three it is read. `usual` true goes back to the usual way. Written at once. Answers `{tag, asked, format, copies, bytes, usual}`, `format` being `argb8888` for bumps while no disc is open. `REFUSED` for a picture of the game, for `p8bump` on one that is not of bumps, and for a compressed format or copies on a side that is no power of two |
| `pixels.view {tag?, view?, sides?, look?, subject?, way?, player?, side?, yaw?, pitch?, zoom?}` | what the Picture page shows of the picture in front, for a `shell.capture` after it: `view` is `paint`, `wrap` (how what wears it lies on it) or `make`; `sides` is `flat` (the picture alone), `both` (what wears it beside it) or `model` (that alone), kept for `paint` and for `wrap` each on its own; `look` what the faces in Wrap show, `own`, `checker` or `stretch`; `subject` what wears it and `yaw`, `pitch`, `zoom` its camera, as in `bitmap.preview`; `way` and `player` one of the ways of `pixels.seen`; `side` one side of it, `front`, `back`, `left`, `right`, `top` or `three_quarter`. With no params it is read. `tag` opens the page on a bitmap of the open map. Answers `{tag, image, copy, view, sides, look, subject, way, side, yaw, pitch, zoom, in_front}`: `in_front` false says no window drew the page in the last frame |
| `pixels.stripe {op?, layer?, name?, subject?, around?, along?, bands?, at?, facing?, wide?, edge?, color?, wear?, skips?}` | bands of one colour across what wears the picture, cut and turned to fit every piece of the picture they meet, on a layer that stays a stripe until something else paints on it. `put` lays a new one over the active layer, `set` lays stripe layer `layer` again with what is given, `read` (the default) changes nothing. `along` (`longest`, `x`, `y`, `z` or a vector) is the way the bands follow one another, `bands` where their middles are, 0 to 1 from end to end; `at` is a pixel to put one on instead. `around`: `flat` (the side that looks the way `facing` does), `round`, `through` (that side and the far one). `wide` is in centimetres; `wear` is how much of the lowest layer's scratches and dirt shows in it; `skips` names parts to leave alone, of the answer's `parts`, or `piece <n>`. Answers the document's shape, `{subject, long, parts, stripe, faces, pieces}` |
| `pixels.seen {tag?, thing?, player?, paint_far?, size?, game?, seconds?, out?}` | the object that wears the picture, everywhere the game shows it: a weapon in `hands` (the first-person model, in the hands of `player`), `held` (in someone else's), on the `ground` and from `far` (the sections of the furthest distance); another object the last two. `out` writes them side by side as one PNG, each `size` large (default `[360, 240]`), with the paint that is not saved; with `game` those the game's renderer can draw are its own, `seconds` on the clock of what moves by itself. `paint_far` first puts what is painted on the small picture it has from far away too, in the layer `From <name>` there, as one step. `thing` first has another of `worn_by` on the page. Answers `{tag, object, models, pictures, players, ways, way, worn_by, why?, far?, file?}`: `worn_by` is `[{thing, name, surface, placed, on}]`, all of this level that wears the picture; one that only surfaces wear has no `ways`, and `why`; `far` is the picture that took it, for `pixels.save`; `ways` `[{way, title, faces, wears, picture?, size?, painted?, lacks?, set_up?, why?, at?, game?}]`, where `wears` is `same` (the picture in front), `other` (`picture`, `size` large) or `none`, `painted` whether a picture of its own from far has the paint (`no`, `behind`, `yes`; left out when nothing is painted), `lacks` why it is not just as in the game, `set_up` the list of the object's tag that has what it lacks for your hands (`first_person`), `why` why it is not seen that way, `at` where its picture starts in the file and `game` whether the game's renderer drew it; `players` `[{player, name, on}]` who can hold it: the players it has hands for, then, from 100, whoever this level gives it to. `INVALID_PARAMS` when no object wears it, or `paint_far` has no picture to go on |
| `pixels.levels {tag?, everywhere?}` | which levels the paint changes: the open one alone, with a copy of its own (`everywhere` false), or every level that has the picture. It holds for the saves after it, and the package's patches of the picture move with it at once. With no `everywhere` it is read. Answers `{tag, everywhere, level, levels}`: `levels` how many have the picture, null while the maps are being read; all null for a picture a package adds, which has no choice (`INVALID_PARAMS`, as with no level open) |
| `pixels.material {tag?, paint?, dark?, bright?, swing?, seconds?, put?}` | the material the picture is in, on what the page shows it on. `paint` (`colour`, `glow` or `bumps`) has that picture of the material in front in its place, in the same tab. `dark` and `bright` (`#rrggbb` or `[r, g, b]`) are the two colours the glow goes between, `bright` alone one that stands still; `swing` is `still`, `gently`, `evenly` or `jumps`; `seconds` how long it takes there and back; `put` `{slot, bitmap}` gives the material another picture in one of its places, or none (`null`). Each is a step of the shader's (`doc.undo`), and changes every thing with the material. Answers `{tag, material, paint, pictures, glow}`: `pictures` `[{is, on, slot, bitmap, layers}]`, where `is` says what each is to the material, `on` what `paint` calls it and `layers` how many of yours it has; `glow` `{colours, dark, bright, swing, seconds, by}`, null when it glows in the picture's own colours, `swing` `own` for a curve that is none of the others and `by` the object's value that moves it instead of time. `INVALID_PARAMS` when nothing in the level wears the picture, or the material has no such picture or no glow to change |
| `bitmap.preview {tag?, subject?, way?, player?, mode?, seconds?, look?, both?, at?, from?, yaw?, pitch?, zoom?, size?, out?}` | the bench's **In use** picture: the document, edits included, on an object of the shown map that draws the bitmap, or on a shape. `subject`: a user's tag (`group:path`), `sphere`, `cube`, `plane`, `first` (the first user, else the plane) or `auto` (the default: the user the bitmap was opened from, else the bench's last pick for it, else the first). `from` (a tag or a list, `group:path`, nearest first) stands in for the frame chain: an object, its render model or one of its shaders picks that user. `way` and `player` have the object as it is seen in one of the ways of `pixels.seen`. `mode`: `mapping` (the default: the draft's colour, lit from the eye) `shaded` (the draft in its slot, lit by a key light) or `game`, for one call: the game's own renderer on the open level's objects, the paint on them, in the light of `view.object_light`, `seconds` on the clock of what moves by itself. Where it cannot draw that, the bench's mode answers and `rendered.why` says why. `look`, for one call and not with `game`: `own`, `checker` (squares in its place) or `stretch` (each face red where the bitmap's pixels are wider than usual on it, blue where narrower). `both` true, for one call and not with `game`, is a picture of bumps on two balls that shine: by the game's list of 256 directions, and whole. `REFUSED` where it is not of bumps or no disc is open. The pick and the other modes are the bench's. `yaw` and `pitch` in radians, `zoom` times the framing distance, `size` `[w, h]` from 16 to 2048 (default `[480, 360]`), `out` a PNG path, refused inside a Git checkout. Answers `subject`, `why` (how an unpicked subject was chosen), `way`, `from`, `mode`, `look`, `both` (`across`, the numbers left, or `down`, the numbers above; null without), `lies` (`{faces, pieces, widest, narrowest, shared, at?}`: the faces that show it, the pieces they hang together in, and how wide its pixels get against the usual 1; `shared` `{faces, all, most, sides, words}` is what of it is worn in more places than one, `sides` when those are the two sides of a mirrored thing, null on ground it repeats over; with `at`, a pixel, `at` is `[{face, at}]`, every place that is worn, nine at most), `renderer` (`cpu-mapping`, `cpu-shaded`, `game`), `slot` (`{role: base\|detail\|bump\|other, usage, applied, how}`), `rendered` (`{available, why}`: whether the game's renderer draws it), `light`, `seconds` and `swing` (how long what moves takes to come round) with `game`, else null, `limits`, `users` (`{tag, group, name, model, materials, shaders, surface}`, the first 64; a surface of the level is the BSP's tag with its shader's path behind a `#`), `users_total`, `shapes`, `width`, `height`, `triangles`, `painted` (triangles of the materials that name the bitmap), `covered` (pixels the subject covers), `notes` and `sha` (FNV-1a of the pixels). `mapping` and `shaded` are drawn on the CPU: no GPU needed. NO_DOCUMENT with no document; INVALID_PARAMS for a subject that is not a user or a shape, a mode or a look it does not have, a `from` that is not tags, or a size out of range |

## Forge variants and items

The Browser's two Forge kinds, the map variant document and Forge mode
([studio-flow.md](../studio-flow.md), "Forge variants and items" and "Forge mode").
Code: `api/forge_variants.rs`.

| Method | Kind | Does |
|---|---|---|
| `forge.variant.list {query?, limit?}`, `forge.variant.read {asset?}` | read | the variants of every map, and one variant's things with the fields it writes |
| `forge.variant.set {target, field, value}` | act | a field the variant writes in one undo step. For `games`, use ascending distinct engine indices, at least one of 1, 2, 3, 4, 7, 8, 9. This selects the scenery object, crate or machine and appends its game property. `forge.variant.read` returns the effective `games` array on those objects and null elsewhere |
| `forge.variant.place {item, at, block?}` (the block the palette uses without one) or `{marker, at}` (a spawn or a goal), `forge.variant.move {target, at}`, `forge.variant.rotate {target, ypr}`, `forge.variant.delete {target}` | act | an op of the open variant; one undo step, sent to the own game in Forge |
| `forge.variant.save {package?}` | act | the open variant as a `map-variant` item of a package |
| `forge.mode {on?}` | act | the open scenario edited as a map variant. `on` true starts it (the open variant of that map, else a new one); false ends it with the scenario as it was and closes the Forge tab unless the variant has unsaved edits; no `on` reads `{on, variant, things}` (the open variant's name and how many things it holds). While on, a call that edits the scenario, its BSP, blocks, tags or scripts is refused `REFUSED` with `Forge mode: <reason>` |
| `forge.budget` | read | the open variant against the limits: `{on, map, asset, dirty, budget, pool, blocks, hidden}` (`blocks` is each limited block's `left` and `limit`, as the game's budget gives them; `pool` is `{known: true, used, limit}` from the paired game's `forge.capacity`, else `{known: false}` and only the blocks bind; `hidden` lists each area Forge mode does not offer, with its reason). The panel's folded Budget draws the blocks in use from the same counts |
| `forge.variant.picker {open?}` | act | shows or closes the Open variant dialog of the Forge document (searchable, grouped by map; `forge.variant.list` has its rows and `shell.open {asset}` picks one); `REFUSED` with no variant open; answers `{open}` |
| `forge.export {path}` | act | the open variant as a variant file at `path` (`.h2mapvariant` added to a path with no extension), after the variant checks and a read back |
| `forge.palette {category?, query?}`, `forge.items {query?, map?, custom?, limit?}` | read | `forge.palette` returns display `label` alongside canonical `name`, excludes debris and gib tags and accepts `weapons`, `vehicles`, `equipment`, `scenery`, `crates`, `machines`, `spawns`, `goals`, `blockout` (Structure), `natural` or `prefabs`. Omit `category` for all groups. The window opens on Weapons |
| `forge.prefab.place {name, at}`, `forge.prefab.save {name, targets?}` | act | a saved group of items: those selected, or `targets` |

`session.methods` gives each method's params and result.

## Projects and edit files

A project is a package's map item, resolved from the tag tree, its layers,
edit files and kits. [Projects](../../../tools/workspace/tag-workspace.md#projects)
and [edits](../../../tools/workspace/tag-workspace.md#edits-are-data) describe
the data; `api/projects.rs` implements the calls.

| Method | Does |
|---|---|
| `project.list`, `project.read {project, closure?}` | list projects and resolve one without building |
| `project.build {project}` | build the map package and receipt, then refresh Studio's map library |
| `project.play {project}` | build and load the result in the paired game; refuses without a game |
| `edits.list`, `edits.check {project}` | list edit files or check a project's edits over its layers |
| `edits.set {file, tag, path, value, project?}` | write a field edit; a project records the tag hash |

## The content stage

`stage.status` reports the stage package, game and loaded state. `stage.open`
builds and loads the stage on Studio's own game, and `stage.shoot` captures
its cameras. `stage.listen`, `stage.run`, `stage.golden`, `stage.act` and
`stage.camera` provide audio, checks, references and object controls.
See [the agent flow](../content-stage.md#the-agent-flow) for parameters,
refusals and checks, including those that cannot run yet. Code: `api/stage.rs`.

## The browser

`asset.list` lists tags, packages and their items, with filters and variants;
`asset.thumb` renders supported thumbnails. Assets use ids such as
`tag:<group>:<path>`, `package:<id>` and `item:<package>:<n>`.
`asset.drop` imports supported files into a package; `asset.copy`,
`asset.links`, `asset.where_used`, `asset.edits`, `asset.fork` and
`asset.revert` operate on browser assets. Code: `api/assets.rs` and
`app/assets/`; `session.methods` gives the current parameters.

## Packages

`package.list` and `package.read` inspect the package set and manifests;
`package.new`, `package.set` and `package.item.*` edit local packages.
`package.target` selects the edit target, and `package.enable`,
`package.order` and `package.stack` manage and inspect the loaded set.
A new tag goes in the package's own folder: a `tag` such as `effects\bang`
is made as `halo2\user\<name>-<id>\effects\bang`, and the answer has the
whole path, which is what later calls take
([package-paths.md](../../../formats/content/package-paths.md)).
`package.new` makes the folder's name, and `package.check` refuses a new tag
outside it.
`package.check`, `package.diff`, `package.build`, `package.play` and
`package.export` check, build and deliver content. `package.export` is
`REFUSED` for a package [built from the player's disc](../structure-pack.md#built-from-your-disc). Built-in packages are
read-only. Code: `api/packages.rs`; see `session.methods` for parameters.

| Method | Parameters | Answer |
| --- | --- | --- |
| `package.picture` | `{id, file? \| view? \| clear?}` | the package's `image`: a PNG or JPEG of at most 512 KB, or what the open map's view shows |
| `package.share.check` | `{id}` | `{ready, form, package_id, files, bytes, gamertag, said, file_findings}`, sending nothing. `file_findings` groups findings by source and each item finding carries its original manifest index, even if a view sorts or filters it; `said` lists every reason it stays here and everything worth knowing, in words, with what puts it right |
| `package.share` | `{id}` | `{id, package_id, name, created}` once Live has it; `REFUSED` with every reason, and when only its title, description, picture or credit changed |
| `package.share.words` | `{id}` | `{id, package_id, name, sent}` once Live has the title, description and picture that were newer here; `sent` names them. `REFUSED` when Live does not have the package as it is here |
| `package.shared` | `{id}` | what Live has of it: `nothing`, the `same` as here, the same contents with other `words` (`newer` names the parts), or only `older` ones |

`package.share` and `package.share.words` are the owner's: the assistant never has them. [Package](../design/package.md#sharing)
says what is checked, and where. Code: `app/package_share.rs`,
`app/live_account/send.rs`.

## Changes

A package's history is its journal ([package-journal.md](../../../tools/workspace/package-journal.md)):
each Save into a package, and each `package.set` or `package.item.*` that
changes its manifest, is one change (`c-0001`), named by Studio from what
changed, with a time and an author (`owner`, or the socket caller: `agent`,
`agent:<session>`, `chat`, `director`). `package` defaults to the package new
changes join (the edit target, else `scratch`). Code: `api/changes.rs`.

| Method | Params | Result |
|---|---|---|
| `change.list` | `{package?, by?, tag?}`: `by` an author, or `agents` for every author but `owner`; `tag` a `<group>:<path>` | `{package, changes: [{id, name, at, by, reverts?, moved_from?, moved_to?, keys, files, count}], total}`, newest first, no rows; none for a package with no journal |
| `change.read` | `{id, package?}` | `{package, change}`: the list's fields and `rows` |
| `change.rename` | `{id, name, package?}`: one line, at most 200 characters | `{package, change}` |
| `change.revert` | `{id, package?}`, or `{value, package?}` | `{package, reverted, change}`: the new change, `Reverted "<name>"`, whose `reverts` is `id`. With `value` (`p-0001/0`, from `change.page`) that one value is the game's own again, and the rest of its patch stays |

A row is one of:

| `kind` | Fields |
|---|---|
| `field` | `patch`, `key` (the tag), `field`, `maps`, `disc?` (the line's `from`), `before?` (absent: the package did not hold the line), `after?` (absent: the line was taken out) |
| `patch` | `patch`, `key`, `op` (`add`, `replace`, `remove`), `before?` and `after?`: the patch whole |
| `file` | `file`, `op`, `item?` (the manifest entry added or taken out), `before?` and `after?` (SHA-256 of the bytes, kept in the package), `size_before?`, `size_after?` |
| `header` | `field` (`name`, `credit.release`: the path `package.set` takes), `before?`, `after?` (absent: the manifest does not have it) |
| `item` | `op`, `at` (its place among the items), `before?` and `after?`: the manifest entry whole |

`change.revert` writes each row's `before` back through the Save path and
answers `REFUSED` with why when a later change wrote the same field, patch,
file or item (`c-0003 ("…") changed battle_rifle speed after c-0002: revert c-0003
first`), or the place no longer holds what the change left. `tag.save`
answers `change: {package, id, name}` for the change it recorded, null when
it wrote nothing.

### What was changed during play

The group of that name in the Changes tab
([what it holds](../studio-flow.md#what-was-changed-during-play)). These are
unsaved edits of the open level, not changes of a package's journal. Code:
`api/play_changes.rs`.

| Method | Params | Result |
|---|---|---|
| `change.during_play` | none | `{changes: [{id, name, steps, in_game, why, put_back, off, again_by}], others}`, newest first. `in_game` is `live`, `next_load`, `not_sent`, `refused`, or null with no game. `off` is why it can't be put back now. `again_by` is `undo` or `redo`: what brings it again once it is put back |
| `change.keep` | `{id}` or `{all: true}` | `{kept, left}` |
| `change.put_back` | `{id}` or `{all: true}` | `{put_back, failed: [{name, why}], left}`. One that can't go back is `REFUSED` with why; with `all` it is in `failed` |

### Changes on the package page

The [package page](../design/package.md#what-it-changes) and
[Saved entries](../design/history.md#saved-entries) have these calls
(`api/change_rows.rs`, `api/change_page.rs`). A row there is a patch
(`p-0001`) or an item no patch lowers to (`item:<source>`).

| Method | Params | Result |
|---|---|---|
| `change.rows` | `{package?}` | `{package, name, tags: [{tag, name, on, rows: [{row, what, reach, on}]}], items: [{row, kind, name, maps}]}`: the working package's rows, else `package`'s |
| `change.move` | `{from, to?, new_name?, rows}` | `{from, to, rows, patches, left: [{row, why}]}`: the rows leave `from` and join `to`, or a package made from `new_name` (`App::move_rows`); a row that cannot move is left with why, and the rest move. Both packages say the move in the Log |
| `change.timeline` | `{pick?, comparison?, find?}` | History entries, newest first. Pick an entry by `key` to close Saved entries, leave look-back mode, clear filters and show its comparison where available. Then optionally search. Comparison takes `line`, `beside` or `blink`. Never keeps, discards or undoes a change. |
| `change.page` | `{package?, view?, list?, find?, by?, pick?, thing?, entry?, comparison?}` | `comparison` takes `line`, `beside` or `blink` for the picture. What the page shows, after setting what is given: `view` is `changes`, `levels`, `history` (Saved entries in History), `files` or `sharing` (the last two on a package's own page alone), `list` rows in place of cards, `by` is `anyone`, `you` or `agents`, `pick` the rows picked, `thing` the card picked and `entry` the save that is open (`""` for none). While a package's own page is in front, that package is the one shown. `things` are the cards: `{thing, name, kind, rows, values: [{value, name, game, package, fixed}], picture}`, where `fixed` says why a value goes only with its change and `picture` is `none`, `coming`, `ready`, `same` or why there is none. Each row has what it `sets` (`{words, path, game, package}`), the packages that set the same field (`over`, `wins`), the levels that skip it with why (`skipped`) and whether it `waits` for a reload; `entries` is the history |
| `change.disc` | `{package?, level?}` | `{package, tree, off, errors, levels: [{level, fields, others, skipped}]}`: what each level gets of the package and what it skips. Without the tag tree (`tree` false) only the levels that are known are listed |


## Problems

`problems.list {source?, asset?, select?}` reads the Problems panel's findings and
counts, with the checks run and skipped. The footer counts errors and
warnings. **Notes** shows informational rows in the pane. Hover over
the skipped count to read why those checks could not run. The API always
returns all severities. With the source `xbox` the rows are those of the
check for the original console, while it is on ([xbox-export.md](../xbox-export.md)).
With the source `game` they are what the running game says is wrong with the
open level ([game-text.md](../game-text.md)). With no game running it, or one
that is paused, the source is under `skipped` with why.

A row of `game` has more: `kind` (`script`, `people`, `model`, `picture`,
`effect`, `structure`, `room`, `program`), `times`, how often the line was
read, and `said`, the game's own words. `first_seen` is the seconds into the
level it was first read at, `position` is where its subject is when one
placement has it, and `script` is `{name, line}` for a script that stopped.
Each is absent when it is not known.

Pass `select` with the full code or a code prefix to select the first matching
finding in the pane. The response includes that row as `selected`. This leaves
the current document and level selection alone. Open the pane with
`shell.panel {panel: "problems"}`. Asset-scoped reads are independent of pane
selection.

Rows identify their source,
severity and target, and may identify an asset, field or tool to open.
Code: `api/problems.rs`, `app/problems.rs`.

## Sounds into a package

`import.sound {file, package?, tag, class?}` adds a WAV as a sound item to
a local package. Without `package` it uses the edit target; with no target
it uses Unsorted (`scratch`). The reply describes the resulting sound and source
document. Code: `api/import.rs`, `app/sound_import.rs`.

## Models into a package

`import.model {file, package?, tag}` checks and imports a primitive model
YAML and its atlas into a local package. Without `package` it uses the edit
target. The reply identifies the model asset and source document.
Code: `api/import.rs`.

## Art into a material slot

`slot.preview {file?, donor?, tag, slot, on_screen?, mip?, out?}` shows the
existing image and the fitted PNG without writing a package. `import.slot
{file?, donor?, tag, slot, package?, id?, maps?}` adds the image and a scoped
shader edit to a local package; both items take the `maps` scope (an array
such as `["orphaned"]` for a map fork, default `"all"`). `donor: {map, bsp?,
bitmap}` in place of `file` takes the top mip of a bitmap from an installed
Halo 3 texture pack (`bsp` defaults to zero). Unsupported slots are refused
with a reason. See
[Art into a material slot](../../../tools/workspace/tag-workspace.md#art-into-a-material-slot).

## Sound edits

`sound.edit` changes a package sound's edit list without changing its source
WAV; `sound.render` renders and measures the result, optionally to a file.
`sound.permutation` manages its other permutations. The build writes the
source's own permutation; encoding the listed files into the sound tag is
not built. Code: `api/sound_edit.rs`.

## Pictures into a package

`import.bitmap {file, package, tag}` adds a PNG as a bitmap item in a local
package, compressed and with its smaller copies unless it is the interface's
(`pixels.keep` says otherwise). The new tag
reaches the game through a build and load. Code: `api/import.rs`,
`app/bitmap_import.rs`.

## Errors

JSON-RPC reports parse, invalid request, unknown method and invalid parameter
errors. Studio also reports `NO_DOCUMENT` (10), `REFUSED` (11), `UNSAVED`
(12), `NOT_YET` (13), `FAILED` (14) and `NO_GPU` (15). The error message
gives the reason; the definitions are in `studio-proto`. A write with no
package goes to Unsorted (`scratch`) and answers `package: "scratch"`.

## Isolated tour stand-ins

`tour.stand_in` is available only in `h2studio --serve --isolated`.
All fields are optional. A fixture lasts until it is replaced or cleared.
The method reports `stand_in: true` and the selected game state.

| Field | Values | Fixture |
| --- | --- | --- |
| `game` | `none`, `running`, `paused`, `playing`, `drive` | Running supplies a session, player, object table, selected Warthog, memory and render passes. Paused holds the session and tick for the capture. Playing adds four bots to the sample and Game roster and supplies two game edit receipts. Drive supplies a speed trace, body vitality, engine RPM, gear, steering and wheel contacts to the open Drive trial. |
| `drive_frame` | PNG path in the isolated data root | With `game: drive`, feeds an offscreen model still to the trial’s picture stream. |
| `memory` | `process`, `data-arrays`, `on-the-gpu` | Selects the Memory pane’s subtab during the capture. |
| `devices` | `none`, `empty`, `unlinked`, `untrusted`, `list`, `setup`, `debug`, `installing`, `failed` | Feeds the Devices board with an Apple TV, a phone, a headset and an Xbox. The TV can be playing or paused with storage, timings, log and crash data. A display-only Work Mac row sits under Other computers. Setup shows the phone at signing with a partial team ID and the setup log. Installing shows a level partway through transfer. Failed shows a run that stopped because the TV was locked. Unlinked is a TV found and never linked, untrusted a phone that has not agreed to this computer, and empty a look that found nothing. |
| `buttons` | `true`, `false` | Replaces the selected button symbol in the editable set and arms Pressed by. It reads no controller. |
| `vr` | `none`, `hold`, `comfort` | Hold opens a dirty Magnum grip, seats the stand-in and displays a local eye picture. Comfort holds the headset frame strip at frame 12784 against Seated, cable. Both supply the Headset pane’s stream status and head and hand tracking. |
| `history` | `entries`, `none` | Adds dated journal changes to Tour history (stand-in), including Evening light over the canyon with its local before and after frames. |
| `assistant` | `settings`, `conversation`, `empty`, `writing`, `conversations`, `starting`, `working`, `answering`, `answered`, `further`, `asking`, `question`, `stopped`, `lost`, `used-up`, `signed-out`, `nobody`, `opened`, `failed`, `none` | Settings shows the headless sign-in state with example skills and inactive servers. Conversation supplies messages, tool receipts, a change card with two local comparison frames and a question. The others are the panel in each state of its drawing: nothing said yet, three lines and a picture in the box, the list of conversations, just sent, four steps in with a message behind it, the first words of an answer, answered with a change to keep, read further up while two answers came, a yes that is asked for, a question with three answers, stopped with a change made, the connection lost, the plan used up, signed out, and nobody to answer. `opened` has the steps open over a yes that is asked for, and `failed` stopped with an error. Nobody is asked anything, and nothing goes by itself. |
| `assistant_scene` | `true` | With `assistant: conversation`, or a moment that shows a change, copies three existing scenery rocks in the open level, selects the copies and links the change card to their undo step. |
| `join` | `picking`, `first`, `words`, `making`, `options`, `short`, `kept`, `nobody`, `straight`, `none` | Puts the [Join tool](../whole-levels.md#join) at a state of its drawing, between two invented floors it stands in the open map. The map has to be one that New map made. The options are written in the stand-in. Assistants are shown as signed in, or as missing with `nobody` and `straight`. `none` and `clear` let the tool go of all of it; the floors stay until the map is opened again. |
| `jobs` | `true`, `false` | Adds successful, running and failed rows to the job list and their logs to the isolated data directory. |
| `job_state` | `running`, `failed`, `overflow` | With `jobs: true`, selects a 71% running job, a failed bake with its log, or enough failures for Home’s overflow action. |
| `profiler` | `true`, `false` | Selects a hitch in a 200-frame recording with system costs, call samples and counters, compared with Base. |
| `training` | `true`, `false` | Opens a completed Lockout run with its 24-step curve, step 20, a kept bot and four recorded stand-in rounds. |
| `extract` | `true`, `false` | Shows a completed Extract run and its written paths. |
| `extract_file` | Unique output file name | With `extract: true`, selects a row in Written. Unknown or ambiguous names are refused. |
| `captures` | `true`, `false` | Opens a paused stand-in film at 2:15 with a clip selected. Fills the capture library with film, still and clip records and supplies an invented frame through the ordinary picture reader. |
| `upscale` | `building`, `none` | Shows a fixed 4× queue at 5,220 of 8,420, with a picture in progress. |
| `picture` | `none`, `file`, `paint`, `empty`, `upscale`, `draft`, `running`, `results` | Opens a staged local image, a layered or empty picture, an upscale comparison, or a Picture AI draft with an optional running job or four finished alternatives. Paint uses the open bitmap document. Picture AI reads the launcher’s material from the local disc for its model preview, with generated stand-in alternatives and no image provider. |
| `catalogue` | `none`, `converting`, `compact`, `failed`, `states`, `new`, `done`, `unread`, `gone`, `no-room`, `older` | Feeds Games with nine sources and 103 levels. Compact shows seven sources at the narrow window width. Converting selects Narrows during the Halo 3 conversion and includes its Left out reasons. Failed selects Infinity and supplies its missing file and log. Each individual source state selects the affected row. |
| `home_query` | Text | Enters one line into Home’s recent-work search. |
| `home_session` | `interrupted`, `missing-disc` | Supplies a held session for Home’s recovery card during capture. |
| `home_disc` | `reading`, `refused` | Supplies first-run disc scan progress or a refused source path during capture. |
| `getting_ready` | `reading`, `failed`, `none` | Holds the tag library's build with 14 of 43 levels read, or stopped with a reason, for the Getting ready page. |
| `dialog` | `move`, `move-new`, `close-unsaved`, `duplicate-package`, `baking` | Opens the move picker for the History fixture’s saved entry, pretypes Night rifles for `move-new`, opens the level’s ordinary unsaved close confirmation, or shows the duplicate Lockout night name. The close confirmation requires an unsaved edit and duplicate-name validation requires the Lockout night package. Baking shows the Generate lightmaps queue at 27%. |
| `dirty` | `world` | Makes an ordinary unsaved nudge in the isolated level with the selected placement, or the first available placement. Undo or open the level again with discard to clear the draft. |
| `update` | `true`, `false` | Has a new ick wait: **Restart to update** in the title row, and its row under Needs you on Home. |
| `clear` | `true` | Removes the stand-ins. Send this on its own. |

These fixtures use the same records the pages read. They start no game,
conversion, device connection, AI worker or account session.

A tour sets the state, asks `shell.capture` for the frame, then clears the
stand-ins. The capture's `state.game` records the visible game status.

`tour.console {on: true}` enables an isolated stand-in for the Game
Console's reply history and completion names. Open it with
`shell.panel {panel: "console", query: "(object_get_"}`. The shown level
and replies are samples, and the Console cannot run a command with the
stand-in active. Pass `on: false` to clear it.

`tour.problem_start {index}` moves the indexed real player start into a
wall through `scenario.set` in isolated Studio. This creates an unsaved
edit and produces a real placement finding when the level is checked.

`tour.playlists {mode: "ready"}` makes the built-in playlist set a
read-only Live stand-in in isolated Studio. Open the set, select and edit
a playlist using `playlist.*`, and pass `mode: "compare"` to show the
ordinary comparison pane over that baseline. `mode: "off"` clears the
stand-in. Its sample identity stays in memory. All reads are local, and
the stand-in refuses publish.

## Tour example project

`tour.example {profile?}` builds the Canyon night example from the
loaded disc in an isolated serve process. It opens Coagulation, creates
the package, sets its edit target, replays a Warthog speed and seat edit,
places level objects, and makes example drafts through the editor APIs.
The sky uses its own simple moon and cloud settings. The example
includes a four-shot cinematic, layered paint, a menu edit, a HUD edit
and an Oddball change checked against its scenario. Generated and
extracted files go to the isolated data directory. The menu uses a
package string edit when available and an in-memory draft otherwise.

`profile: "project"` keeps the example tabs and gives World the front
tab. `profile: "workspace"` closes the seed tabs so a drawing recipe can
open its own. The response includes the package and asset handles,
current tab state and any refused optional edits under `issues`.

`tour.geometry {}` opens the headless geometry test's invented level as a
stand-in in isolated serve. It prepares a raised piece with the regular BSP
tools, gives the Geometry tool the Piece hand and answers the private map's
path and `bsp.whole.state`. The drawing's recipe cuts the piece and Studio
populates Checks from the result. Geometry writes are allowed for that
private fixture. The method reads no disc assets and starts no game.

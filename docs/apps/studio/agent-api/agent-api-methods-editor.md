# The editor's agent API: editor and World

Status: Built. Code: `crates/apps/studio/src/api`, `crates/apps/studio-proto/src`. Tests: in-source unit tests.
Switch: `H2_STUDIO` (the socket path).

[Method index](agent-api-methods.md).

| Namespace | Methods |
|---|---|
| `session` | `status`, `methods`, `log`, `bind {token}` (the agent socket only: [The agent socket](agent-api.md#the-agent-socket)) |
| `host` | `memory {report?}`, `memory.history {since_ms?}`, `memory.heap {top?}`, `memory.gpu`, `memory.diff {from_ms}`, `memory.postmortem {pid?}`: the editor process's watchdog and flight recorder, answered on the connection thread as the game answers them ([Finding a leak after the fact](../../../extensions/agent/agent-api-host.md#finding-a-leak-after-the-fact)) |
| `source` | `open {path}`, `maps` |
| `content` | `sources {folder?, wait?}`, `install {source}`: the disc folder's sources by contents and their installs ([The disc folder](agent-api-workspace.md#the-disc-folder)) |
| `workspace` | `status`, `extract {disc?, maps?, verify?, root?}`, `prune {dry_run?}` ([The tag workspace](agent-api-workspace.md#the-tag-workspace)); `import {map \| path, name}` (planned) |
| `project` | `list`, `read {project, closure?}`, `build {project}`: projects over the tree ([Projects and edit files](agent-api-workspace.md#projects-and-edit-files)) |
| `edits` | `list`, `check {project}`, `set {file, tag, path, value, project?}`: edit files over the tree ([Projects and edit files](agent-api-workspace.md#projects-and-edit-files)) |
| `doc` | `list`, `open {map \| path \| package \| variant \| playlists}` (`variant` is `{builtin}`, `{saved}`, `{new}` or `{script}`), `save {replace_map_variants?}`, `save_as {path, replace_map_variants?}`, `diff`, `undo`, `redo`, `close` (`undo`, `redo` and `close` also take a tag tab's id) |
| `look` | `values {}`, `set {name, value}`, `reset {name?}` ([Live values](#live-values)) |
| `profiler` | `status`, `show {recording?, against?, view?, by?, line_fps?, frame?, hitch?, hold?, sample?, page?}`, `watch {seconds}`, `frames`, `frame {frame}`, `costs {by?}`, `hitches`, `drawing {look?}`, `memory`, `record`, `stop`, `keep`, `recordings`, `open {path}`, `compare {recording, against, by?}`, `good`, `rename`, `delete`, `go {object, tag?}`: the running game's frame times and recordings of them ([Profiler](../design/profiler.md)) |
| `vr` | `status`, `show`, `watch {seconds}`, `frames`, `frame {n}`, `measure`, `keep`, `runs`, `rename`, `delete`, `compare {run, against}`, `pacing {set?, usual?}`, `hold`, `setting {key, value}`, `undo {redo?}`, `save`, `discard`: the headset's eye frames, how weapons are held and the stream's pacing ([VR page](agent-api-pairing.md)) |
| `shell` | `tabs`, `open {tag?, map?, discard?}`, `focus {doc}`, `close {doc, discard?}`: the document tabs ([Document tabs](agent-api.md#document-tabs)) |
| `scenario` | `blocks`, `list {block}`, `get` (with `shipped`: the map's own values, null for an added placement), `group {block: netgame_flags, index, select?}` (the flags sharing its type and identifier, what the identifier means, the next free one; `select` selects them: the Properties panel's Select all and Next free), `set {block, index, field, value}`, `add {block, like, position}` (or `add {block: "label", label, position, facing?, team?, phase?}`: a ground label, [AI ground](agent-api-extensions.md#ai-ground)), `move {block, index, position, ypr}`, `delete`, `duplicate`, `select` |
| `clipboard` | `get`, `copy {what, placements?, tag?, path?, names?, text?}` (`what: fields` copies `names` of the element at `path`), `cut {what, ...}`, `paste {to?, at?, tag?, path?, text?, review?}` (`to: fields` pastes copied fields onto the element at `path`; `review` edits nothing and returns the changes and skips), `duplicate {what, ...}`, `clear`: the one clipboard of placements, list elements, lists, field values, tag paths and text ([Interaction](../studio-redesign.md#interaction)) |
| `drop` | `check {payload, target}`, `apply {payload, target, discard?}`: a drag let go, a tag on a reference field, a list or the viewport, files on the window, a list element or a Scene row on another, placements on a layer; `check` answers what it would do or why it is refused ([Interaction](../studio-redesign.md#interaction)) |
| `director.incursion` | [Adaptive Incursion](../director.md#incursion-api) supports status, offline `check` (`all?, preferences?`, [train and rank](../incursion-scorer.md) with `all: true`), owner `compose` (`seed, signals`), `geometry` (`index, design?, model?`), `start` (`source, seed?, observe_only?, traversal?, population?`) and `stop`. [Neural play](../incursion-neural.md) requires a seed and accepts `population: "native"` on a prepared host. `director.incursion.obs {run}` reads visit evidence and encounter progress. `director.incursion.act` queues a plan with optional `sequence`, a warned redirect or a wait from the owner or match session. |
| `director` | `expedition {action?}` ([Falls Road](../director.md#falls-road) on Incursion, `check`, `status` (default), `start` and `stop` for the owner only), `status`, `plans`, `start {source, agent?, model?, effort?, plan?, max_turns?, cadence_s?, dry_run?, replies?}` (owner only), `stop`, `obs`, `decisions {since?, limit?}`, `act {run?, actions, why?}` (owner, and the Director's own socket), `rate {run?, good, feel?, note?}` (owner only), `runs {limit?}`, `replay {trace, out, video?, frames?, video_start_tick?, video_fps?}` (writes the replay page for a trace to `out`), `places {map?}` (the map's place bank; also the Director's own socket), `templates {id?, check?}` (the bank of place templates, whole places in local coordinates; read only, also the Director's own socket), `template {id, cell, z?, prefix?, apply?}` (owner only; stamps a template on the map), `terrain {spec, prefix?, apply?}` (owner, and the Director's own socket, where `apply` meets the place checks) and `site {spec, prefix?, apply?}` (owner, and the Director's own socket; live structures from a small spec): watch the paired Firefight game and nudge it, with `source: rush` through a Rush session on the owner's Codex or Claude; `status` carries `account` and `meter`, and the Director's session may call `act`, `obs`, `terrain`, `site`, `places` and `templates` only ([The Director](../director.md)) |
| `shortcut` | `list {context?}` returns bindings, contexts and clashes. Use `context: "data"` for [Tag data keys](../tag-editing.md#keys), including the row cursor, editing, reset, list actions, Jump to and the shortcut sheet. See [Interaction](../studio-redesign.md#interaction) |
| `volume` | `list {kind?}` (short form `volumes [kind]`), `select {index?, focus?}`, `set {index, origin?, center?, forward?, up?, size?}`, `add {kill?, center?, origin?, forward?, up?, size?}`, `remove {kind?, index}` |
| `names` | `list {kind?, query?}`, `set {kind, block?, index, name}`: what scripts call objects, trigger volumes, squads and squad groups ([agent-api-pairing.md](agent-api-pairing.md), "Names scripts use") |
| `tool` | `options {nudge?, angle_nudge?, max_slope?, gravity?, snap_markers?, snap_normal?, lean?, sink?, piece_size?, ground_align?, slide?, random?, readout?, seed?}`: reads the viewport's tool options, and sets any given ([Tool options](../../../tools/scenario-edit/scenario-editor.md#tool-options)) |
| `tool` | `nudge {key, local?}`: presses one nudge key on the selection, as the arrows, PgUp and PgDn do; one undo step. `REFUSED` past the max slope |
| `tool` | `drop {align?}`: rests every selected placement on the first surface below it, as one undo step (End, the Properties panel's Snap to ground), tilting it to the surface with `align` (default the `ground_align` option); answers the primary's position, the surface's slope and how many rest on it. `REFUSED` with nothing below any |
| `tool` | `face {at?}`: turns every selected placement to face `at` (default: the camera's eye) across the level's plane, as one undo step (Face camera); answers how many turned and the primary's yaw. `REFUSED` when none can turn |
| `tool` | `place {block, ray? \| at?, like?}` places a new entry. For a Library piece use `place {tag, ray? \| at?, turn?, keep_height?}` with its `tag:group:path`, extra turn in degrees and Shift click choice. Answers the block, index, position, turn and scale |
| `tool` | `readout {}`: the footer’s surface hit under the pointer, camera eye, fly speed, selection count and displayed viewport size in physical pixels. A missed hit, unavailable game camera or hidden viewport has a null value for that field |
| `place` | `scatter {item, area, count? \| density?, spacing?, yaw?, align?, scale_jitter?, ground?, avoid?, seed?, preview?}`: many entries of one palette item (`item: {block, palette?}`, or `{tag}`: the palette entry that lists the tag) over a box, circle, trigger volume or flag area, Poisson-spaced and resting on the ground, as one undo step; `preview` answers the points only. `items` and a `stroke` area lay it as [a brush](../editor-scenario.md#the-brush) does. `brush {item? \| items?, radius?, density?, slope?, height?, on?}`: puts a brush in the person's hand to [paint](../editor-scenario.md#painting) on the viewport, and places nothing itself. `slide {ids?, to? \| path? \| screen?, align?, grid?}`: slides the placements (`ids`, else the selection) along the ground as a drag of the move gizmo does, one undo step: `to` is the pointer's point (the surface below it), `path` several, `screen` a 0 to 1 position over the viewport; each keeps its height above the ground, `align` tilts it to the surface, `grid` rounds x and y; answers the primary's position and the surface the pointer last met ([Snap to ground and move along the ground](../editor-scenario.md#snap-to-ground-and-move-along-the-ground)). `launcher {block?, index, target, apex?, axis?, gravity?, preview?}`: solves the launch from a launcher to `target`, answers the arc and what it hits, and turns the launcher and writes its phantom's speed ([Scatter](../editor-scenario.md#scatter), [Launchers](../editor-scenario.md#launchers)) |
| `collision` | `surfaces {class?, bsp?, offset?, limit?}`, `at {origin, dir}` or `at {point, within?}` (with `select?`), `select {index?, focus?}`, `objects {block?, index?}` |
| `markers` | `list {kind?, layer?}`, `render {kind?, team?, area?, view?, size?, out?}`, `area.set {id, area}`, `area.convert {id}`: the game type markers of the open map, their areas, and the marker shapes drawn on a grid ([Game type markers](agent-api-extensions.md#game-type-markers)) |
| `nav` | `status`, `back`, `forward`, `go` (the inspector's history); `pathfinding {bsp?, offset?, limit?}`, `bots {wait?, polys?, links?, spots?, offset?, limit?}`, `pick {origin, dir}` or `pick {point, within?}` (with `layer?`, `shown?`, `select?`) or `pick {kind, index, focus?}` (the Navigation layers) |
| `ground` | `status {offset?, limit?}`, `build {wait?, offset?, limit?}`: the open map's AI ground ([AI ground](agent-api-extensions.md#ai-ground)) |
| `map` | `new {name, kind?, replace?}`: File > New scenario, a starter map built and opened ([New maps](agent-api-extensions.md#new-maps)); short form `new-map <name> [multiplayer\|campaign]`; `replaced {map?}`, `bring_back {map?, id?}`: the maps others took the place of, and one of them back |
| `playtest` | `static {wait?}`: the open map's static checks and each built-in game type's readiness ([playtest.md](../playtest.md#static-checks)); `run {preset?, game_types?, script?, seeds?, minutes?, bots?, films?, compare_to?}`, `status {run?}`, `result {run?, game_type?, measure?}`, `compare {a?, b?, game_type?}`, `matches {run?, match?}`, `watch {run?, match?, play?, at?, speed?, kill?, newest?, pace?, close?}`, `level {action?, ...}`, `kinds`, `cancel {run?}`: headless bot matches on the open map and their measures ([playtest.md](../playtest.md#what-a-run-is)) |
| `train` | `setup {maps?, rival?, rewards?, moves?, ...}`, `start`, `pause`, `stop`, `resume`, `status`, `step {step?, show?}`, `runs`, `open {run}`, `watch {step?, round?, play?, at?, speed?, kill?, close?}`, `save {name, step?}`, `models`, `compare {a?, b?, rounds?, stop?}`, `play {clanker, count?, team?}`: training clankers ([Clanker training](agent-api-extensions.md#clanker-training)) |
| `play` | `state`: `idle`, `booting`, `playing` or `warm` ([Play and the warm game](../game-view.md#play-and-the-warm-game)) |
| `game` | `status`, `list`, `connect {socket?}`, `disconnect {leave?}`, `start {variant?, script?, mode?, forge?}`, `stop`, `play {confirm?, prompt?}`, `edit {enabled}`, `control {action, ticks?}`, `settings {spawn?, pause_while_editing?, keep_game_loaded?, game_start?, warm_up?, live_world?, game_audio?}`, `need {for?}`, `cost`, `camera {mode, ...}`, `snapshot {out?}`, `preview {what, target?, ...}`, `audio {seconds?, every_ms?, call?}`, `result {id?}` ([The editor's agent API: the game session](agent-api-pairing.md)) |
| `tune` | `plan {edits}`, `apply {edits, refresh?, wait?, label?, file?, project?}`, `keep {id?, all?, file, project?}`, `drop {id?}` ([Live edits in one call](agent-api-live.md)) |
| `mirror` | `status`, `objects {kind?, near?, limit?, at_tick?}`, `pick {from? \| ray?}`, `aim_select {enabled?}`, `camera {mode?, target?}`, `player {to, facing?}`, `pending`, `apply {what, at?, peers?}` |
| `view` | `camera {yaw, pitch, distance, target, focus, all, from, fly_speed}`, `aim` (where the owner looks: [Where the owner looks](#where-the-owner-looks)), `snapshot {out, size, camera, projection?, axis?, span?, clip?, scale_bar?}`, `stats`, `layers {set?, preset?, solo?, transparent_geometry?, xray?, all_labels?, areas?, filter?, diff?}` ([Viewport layers and render stats](agent-api-pairing.md)) |

`view.camera {from: "outside"}` takes in the whole level with the sky over it,
and `"level"` goes back to where the picture was in it, or to a player start,
looking up ([the bar over the picture](../sky-weather.md#the-bar-over-the-picture)).

`view.camera` returns the pose (`yaw`, `pitch`, `distance`, `target`)
with the `eye` it gives, `fly_speed` in world units per second and `fov`,
the editor lens in horizontal degrees across 4:3 (the game's
`render.view` measure, default 70). Its optional `fly_speed` parameter
accepts values from 0.5 through 1000, and `fov` from 30 through 110. A
pose given leaves an authored camera (the level's opening camera, which
otherwise keeps the eye) and holds: the frames drawn next, a
`shell.capture`'s included, draw from it, and the level's opening camera
and fit no longer move it.

Notes on some:

- **Inspector navigation.** `scenario.select {"tag":"weap"}` makes
  a tag the inspector's selection and clears the placement selection.
  `nav.go {"tag":"hlmt","path":"render_model"}` focuses a tag and,
  optionally, one field by its registry path. It keeps the viewport
  selection. `nav.go {"block":"weapons","index":0}` selects a placement.
  `nav.go {"panel":"pending"}` opens the Pending tab. `nav.go {"tag":
  "weap", "element": "parts[1]"}` shows a list element alone in the Tags
  tool, as its **Open alone** does, and Back returns to it. These are also the
  target forms returned for placement and panel issues. `nav.status`,
  `nav.back` and `nav.forward` take no params. All `nav.*` methods
  return `{selected, volume, tag, path, element, breadcrumbs, can_back,
  can_forward}`; `element` is the list element shown alone, by field
  names, or null.
  `volume` is the selected trigger volume's index, or null.
  `selected` is a placement `{block,index}`, a tag `{tag}` or null.
  `tag` and `path` identify the focused tag and field, or are null.
  Breadcrumbs begin with the placement when selected, followed by tags
  as `{tag,group,name}`. Back and forward restore the tag and field.
  At either end of history the call returns the current state.
- **Placements.** `scenario.set` takes a number, `[x, y, z]`, or for a tag
  reference `{"id": "0x..."}` (or `null` for none). The scenario checks it
  first: read-only fields, integer ranges, finite floats, palette indices,
  tag groups. Angles are as the map has them: radians, and a decal's yaw
  and pitch a byte. `scenario.fix_flags {}` puts the netgame flags the game
  leaves out in play, in one undo step, and answers `{fixed: [index]}`;
  `problems.list` lists them under area `flags`.
  `scenario.add` and `.duplicate` are refused where the block

## Live values

Native debug Studio exposes the [component kit's live values](../component-kit.md#live-values)
on its ordinary socket. These methods use the Studio data directory and
work with no level open.

| Method | Params | Result |
|---|---|---|
| `look.values` | `{}` | `{file, ready, values: [{name, kind, built, value, overridden, ends}], problems, last_write}`. The current value is in `value`. Numeric `ends` give the inclusive range in points. Colour values carry four channels from 0 to 1 and have null `ends`. `ready` is true after the first read attempt. |
| `look.set` | `{name, value}`, for example `{"name":"size.BUTTON","value":24}` | `{queued}`, the ID of the queued write. |
| `look.reset` | `{name?}`. Omit the name to delete the override file. | `{queued}`, the ID of the queued write. |

The worker writes asynchronously. `look.values` reports the latest
completed write as `last_write: {id, ok, error}`, or null before a write
finishes. `error` is null on success. Unknown names, wrong types and
numbers outside the allowed range return `INVALID_PARAMS`. An
unavailable worker returns `REFUSED`. A malformed file line appears
with its line number in `problems`.

## Where the owner looks

`view.aim` (`api/aim.rs`) reads where the viewport looks, changing
nothing: what "here" means when the owner asks the [assistant](../assistant.md)
to place something.

| Field | What it is |
|---|---|
| `map` | The open level |
| `camera` | `eye`, the unit `forward` it looks along, `heading` (degrees round +z from +x), `pitch` (degrees, positive looking down), and `view.camera`'s `yaw`, `distance` and `target` |
| `aim` | `point` and `normal` where the ray through the view's centre meets the level (`on: surface`); with none, the ground under the orbit target (`ground`); with none, the target (`target`). `distance` from the eye |
| `selection` | `count`, and `items`: the first 16 selected placements with `block`, `index`, `label` and `position` |

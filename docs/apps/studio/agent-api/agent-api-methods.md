# The editor's agent API: methods

Status: Built. Code: `crates/apps/studio/src/api`, `crates/apps/studio-proto/src`. Tests: in-source unit tests.
Switch: `H2_STUDIO` (the socket path).

The method reference: every namespace, its params and what it answers, for tags, scenarios, sounds, shaders, curves and placements. The index is [agent-api.md](agent-api.md).

## Methods

`h2 studio methods` is the full list with shapes and an example per
method. A shape is a JSON object whose keys are the params (a trailing
`?` marks an optional one) and whose values name their type; a call with
a param the shape does not name, or without a required one, is refused
before anything runs (`INVALID_PARAMS`). Indices are 0-based throughout
(placements, playlists 0..15, entries).

| Namespace | Methods |
|---|---|
| `session` | `status`, `methods`, `log`, `bind {token}` (the agent socket only: [The agent socket](agent-api.md#the-agent-socket)) |
| `host` | `memory {report?}`, `memory.history {since_ms?}`, `memory.heap {top?}`, `memory.gpu`, `memory.diff {from_ms}`, `memory.postmortem {pid?}`: the editor process's watchdog and flight recorder, answered on the connection thread as the game answers them ([Finding a leak after the fact](../../../extensions/agent/agent-api-host.md#finding-a-leak-after-the-fact)) |
| `source` | `open {path}`, `maps` |
| `content` | `sources {folder?, wait?}`, `install {source}`: the disc folder's sources by contents and their installs ([The disc folder](agent-api-workspace.md#the-disc-folder)) |
| `workspace` | `status`, `extract {disc?, maps?, verify?, root?}`, `prune {dry_run?}` ([The tag workspace](agent-api-workspace.md#the-tag-workspace)); `import {map \| path, name}` (planned) |
| `project` | `list`, `read {project, closure?}`, `build {project}`: projects over the tree ([Projects and edit files](agent-api-workspace.md#projects-and-edit-files)) |
| `edits` | `list`, `check {project}`, `set {file, tag, path, value, project?}`: edit files over the tree ([Projects and edit files](agent-api-workspace.md#projects-and-edit-files)) |
| `doc` | `list`, `open {map \| path \| package \| variant \| playlists}` (`variant` is `{builtin}`, `{saved}`, `{new}` or `{script}`), `save`, `save_as {path}`, `diff`, `undo`, `redo`, `close` (`undo`, `redo` and `close` also take a tag tab's id) |
| `shell` | `tabs`, `open {tag?, map?, discard?}`, `focus {doc}`, `close {doc, discard?}`: the document tabs ([Document tabs](agent-api.md#document-tabs)) |
| `tag` | `list {group, name, query, path, limit, homes}`, `browse {map}`, `resources {tag}`, `export {tag, out, dependencies, resources}`, `import {path, tag, skip_missing}`, `read {tag, depth, elements, hex}`, `fields {tag, path?}`, `tree {root?, depth?}`, `refs {tag, limit?}`, `kinds {group?}`, `follow {tag, ref}`, `set {tag, path, value}`, `block.add`, `block.remove`, `block.duplicate`; `search {query, game?, type?, placeable?, limit?}`: tags by plain words across every game ([Finding content by name](#finding-content-by-name)) |
| `sound` | `read {tag, range?, permutation?, bins?}`, `play {tag, range?, permutation?, from_ms?}`, `stop`, `measure {tag \| clip \| path, range?, permutation?, class?, limit?}` ([Content checks](agent-api-media.md#content-checks)) |
| `scenario` | `blocks`, `list {block}`, `get` (with `shipped`: the map's own values, null for an added placement), `group {block: netgame_flags, index, select?}` (the flags sharing its type and identifier, what the identifier means, the next free one; `select` selects them: the Properties panel's Select all and Next free), `set {block, index, field, value}`, `add {block, like, position}` (or `add {block: "label", label, position, facing?, team?, phase?}`: a ground label, [AI ground](agent-api-extensions.md#ai-ground)), `move {block, index, position, ypr}`, `delete`, `duplicate`, `select` |
| `clipboard` | `get`, `copy {what, placements?, tag?, path?, names?, text?}` (`what: fields` copies `names` of the element at `path`), `cut {what, ...}`, `paste {to?, at?, tag?, path?, text?, review?}` (`to: fields` pastes copied fields onto the element at `path`; `review` edits nothing and returns the changes and skips), `duplicate {what, ...}`, `clear`: the one clipboard of placements, list elements, lists, field values, tag paths and text ([Interaction](../studio-redesign.md#interaction)) |
| `drop` | `check {payload, target}`, `apply {payload, target, discard?}`: a drag let go, a tag on a reference field, a list or the viewport, files on the window, a list element or a Scene row on another, placements on a layer; `check` answers what it would do or why it is refused ([Interaction](../studio-redesign.md#interaction)) |
| `director.incursion` | [Adaptive Incursion](../director.md#incursion-api) supports status, offline `check` (`all?, preferences?`, [train and rank](../incursion-scorer.md) with `all: true`), owner `compose` (`seed, signals`), `geometry` (`index, design?, model?`), `start` (`source, seed?, observe_only?, traversal?, population?`) and `stop`. [Neural play](../incursion-neural.md) requires a seed and accepts `population: "native"` on a prepared host. `director.incursion.obs {run}` reads visit evidence and encounter progress. `director.incursion.act` queues a plan with optional `sequence`, a warned redirect or a wait from the owner or match session. |
| `director` | `expedition {action?}` ([Falls Road](../director.md#falls-road) on Incursion, `check`, `status` (default), `start` and `stop` for the owner only), `status`, `plans`, `start {source, agent?, model?, effort?, plan?, max_turns?, cadence_s?, dry_run?, replies?}` (owner only), `stop`, `obs`, `decisions {since?, limit?}`, `act {run?, actions, why?}` (owner, and the Director's own socket), `rate {run?, good, feel?, note?}` (owner only), `runs {limit?}`, `replay {trace, out, video?, frames?, video_start_tick?, video_fps?}` (writes the replay page for a trace to `out`), `places {map?}` (the map's place bank; also the Director's own socket), `templates {id?, check?}` (the bank of place templates, whole places in local coordinates; read only, also the Director's own socket), `template {id, cell, z?, prefix?, apply?}` (owner only; stamps a template on the map), `terrain {spec, prefix?, apply?}` (owner, and the Director's own socket, where `apply` meets the place checks) and `site {spec, prefix?, apply?}` (owner, and the Director's own socket; live structures from a small spec): watch the paired Firefight game and nudge it, with `source: rush` through a Rush session on the owner's Codex or Claude; `status` carries `account` and `meter`, and the Director's session may call `act`, `obs`, `terrain`, `site`, `places` and `templates` only ([The Director](../director.md)) |
| `shortcut` | `list {context?}` returns bindings, contexts and clashes. Use `context: "data"` for [Tag data keys](../tag-editing.md#keys), including the row cursor, editing, reset, list actions, Jump to and the shortcut sheet. See [Interaction](../studio-redesign.md#interaction) |
| `volume` | `list {kind?}` (short form `volumes [kind]`), `select {index?, focus?}`, `set {index, origin?, center?, forward?, up?, size?}`, `add {kill?, center?, origin?, forward?, up?, size?}`, `remove {kind?, index}` |
| `tool` | `options {nudge?, angle_nudge?, max_slope?, gravity?, snap_markers?, snap_normal?, ground_align?, slide?, random?, readout?, seed?}`: reads the viewport's tool options, and sets any given ([Tool options](../../../tools/scenario-edit/scenario-editor.md#tool-options)) |
| `tool` | `nudge {key, local?}`: presses one nudge key on the selection, as the arrows, PgUp and PgDn do; one undo step. `REFUSED` past the max slope |
| `tool` | `drop {align?}`: rests every selected placement on the first surface below it, as one undo step (End, the Properties panel's Snap to ground), tilting it to the surface with `align` (default the `ground_align` option); answers the primary's position, the surface's slope and how many rest on it. `REFUSED` with nothing below any |
| `tool` | `face {at?}`: turns every selected placement to face `at` (default: the camera's eye) across the level's plane, as one undo step (Face camera); answers how many turned and the primary's yaw. `REFUSED` when none can turn |
| `tool` | `place {block, ray? \| at?, like?}`: places a new entry as a click on the level would, with the options applied; answers where it went and how it is turned |
| `tool` | `readout {}`: the footer’s surface hit under the pointer, camera eye, fly speed, selection count and displayed viewport size in physical pixels. A missed hit, unavailable game camera or hidden viewport has a null value for that field |
| `place` | `scatter {item, area, count? \| density?, spacing?, yaw?, align?, scale_jitter?, ground?, avoid?, seed?, preview?}`: many entries of one palette item (`item: {block, palette?}`, or `{tag}`: the palette entry that lists the tag) over a box, circle, trigger volume or flag area, Poisson-spaced and resting on the ground, as one undo step; `preview` answers the points only. `slide {ids?, to? \| path? \| screen?, align?, grid?}`: slides the placements (`ids`, else the selection) along the ground as a drag of the move gizmo does, one undo step: `to` is the pointer's point (the surface below it), `path` several, `screen` a 0 to 1 position over the viewport; each keeps its height above the ground, `align` tilts it to the surface, `grid` rounds x and y; answers the primary's position and the surface the pointer last met ([Snap to ground and move along the ground](../editor-scenario.md#snap-to-ground-and-move-along-the-ground)). `launcher {block?, index, target, apex?, axis?, gravity?, preview?}`: solves the launch from a launcher to `target`, answers the arc and what it hits, and turns the launcher and writes its phantom's speed ([Scatter](../editor-scenario.md#scatter), [Launchers](../editor-scenario.md#launchers)) |
| `collision` | `surfaces {class?, bsp?, offset?, limit?}`, `at {origin, dir}` or `at {point, within?}` (with `select?`), `select {index?, focus?}`, `objects {block?, index?}` |
| `markers` | `list {kind?, layer?}`, `render {kind?, team?, area?, view?, size?, out?}`, `area.set {id, area}`, `area.convert {id}`: the game type markers of the open map, their areas, and the marker shapes drawn on a grid ([Game type markers](agent-api-extensions.md#game-type-markers)) |
| `nav` | `status`, `back`, `forward`, `go` (the inspector's history); `pathfinding {bsp?, offset?, limit?}`, `bots {wait?, polys?, links?, spots?, offset?, limit?}`, `pick {origin, dir}` or `pick {point, within?}` (with `layer?`, `shown?`, `select?`) or `pick {kind, index, focus?}` (the Navigation layers) |
| `ground` | `status {offset?, limit?}`, `build {wait?, offset?, limit?}`: the open map's AI ground ([AI ground](agent-api-extensions.md#ai-ground)) |
| `map` | `new {name, kind?, replace?}`: File > New scenario, a starter map built and opened ([New maps](agent-api-extensions.md#new-maps)); short form `new-map <name> [multiplayer\|campaign]` |
| `playtest` | `static {wait?}`: the open map's static checks and each built-in game type's readiness ([playtest.md](../playtest.md#static-checks)); `run {preset?, game_types?, seeds?, minutes?, bots?, compare_to?}`, `status {run?}`, `result {run?, game_type?, measure?}`, `compare {a?, b?, game_type?}`, `cancel {run?}`: headless bot matches on the open map and their measures ([playtest.md](../playtest.md#what-a-run-is)) |
| `playlist` | A Live admin's: each is `REFUSED` with `data: {scope: "live", why: "not_admin", method}` unless the signed-in Live account is one of Live's admins (`live.status` `admin`; [Live account](agent-api.md#live-account)). `list` (with `unused` per playlist and the `templates`), `get {playlist}`, `set {playlist, title, description, template, clear, restore}` (a title or description past the file's room in UTF-8 bytes, 15 and 127, is `REFUSED` whole with the text it would fit as, never cut short; `template`: make the slot a playlist of that kind, or give a playlist another kind; `clear: true`: make it unused when the file is saved; `restore: true`: take back a clear before Save, the playlist as it was; [live-matchmaking.md §6.10](../../../live/live-hle/live-matchmaking.md)), `entry {playlist, op, entry, to, weight}`, `entry_variant {playlist, entry, script}` (the entry takes the variant record of a rules script: `open` for the script in the script editor, or a starter's name) |
| `ui` | `palette {query, run?}`, `screens`, `pick {screen, state \| retail}`, `press {input}`, `widgets`, `render {out}`, `select_folder {folder \| root}`, `sheet {folder?, root?, states?, columns?, out?}`; the shown screen's edits, of our screens or a retail one: `select {id?}`, `move {id, dx, dy}`, `set_rect {id, rect}`, `set_text {id, text}`, `revert {id?}`, `undo`, `redo`, `edits`, `save`, `animate {phase, frames?, out?}` ([ui-builder.md](../../../extensions/game/ui-builder.md#editing-in-the-editor)); `check {screen?, state?, aspect?}` ([Content checks](agent-api-media.md#content-checks)) |
| `play` | `state`: `idle`, `booting`, `playing` or `warm` ([Play and the warm game](../game-view.md#play-and-the-warm-game)) |
| `game` | `status`, `list`, `connect {socket?}`, `disconnect {leave?}`, `start {variant?, script?, mode?, forge?}`, `stop`, `play {confirm?, prompt?}`, `edit {enabled}`, `control {action, ticks?}`, `settings {spawn?, pause_while_editing?, keep_game_loaded?, live_world?, game_audio?}`, `camera {mode, ...}`, `snapshot {out?}`, `preview {what, target?, ...}`, `audio {seconds?, every_ms?, call?}`, `result {id?}` ([The editor's agent API: the game session](agent-api-pairing.md)) |
| `tune` | `plan {edits}`, `apply {edits, refresh?, wait?, label?, file?, project?}`, `keep {id?, all?, file, project?}`, `drop {id?}` ([Live edits in one call](agent-api-live.md)) |
| `mirror` | `status`, `objects {kind?, near?, limit?, at_tick?}`, `pick {from? \| ray?}`, `aim_select {enabled?}`, `camera {mode?, target?}`, `player {to, facing?}`, `pending`, `apply {what, at?, peers?}` |
| `view` | `camera {yaw, pitch, distance, target, focus, all, fly_speed}`, `aim` (where the owner looks: [Where the owner looks](#where-the-owner-looks)), `snapshot {out, size, camera, projection?, axis?, span?, clip?, scale_bar?}`, `stats`, `layers {set?, preset?, solo?, transparent_geometry?, xray?, all_labels?, filter?, diff?}` ([Viewport layers and render stats](agent-api-pairing.md)) |
| `card` | `list {store?}`, `render {level, camera?, out?, size?, store?, discard?}`: Halo 1 levels' menu pictures, built from the tag store and drawn from their card cameras at 880x828; `NO_GPU` with no renderer ([level-cards.md](../../../games/h1/level-cards.md)) |
| `script` | `list {filter?}`, `source {name?}`, `follow {name?, link}`, `uses {kind, name}`, `builtins {filter?, unnamed?}`, `doc {path}` ([rich-editors.md](../rich-editors.md#scripts)) |
| `recording` | `list`, `read {name, limit?, offset?}`: the open map's recorded animations and each stream, typed ([rich-editors.md](../rich-editors.md#recordings)) |
| `fx` | `read {tag}`: an `effe`, `prt3`, `deca`, `sky `, `lens` or `ligh` as its Studio tab shows it, each value with its `tag.set` path (an effect's events with `start` and `end`, parts, systems and emitters; a particle's curves and sprites; a sky's fog and lights with their direction), or a scenario's placed decals ([rich-editors.md](../rich-editors.md#effects-particles-decals-and-sky)) |
| `font` | `list {disc?, path?}`, `read {font?, units?, text?, out?}`, `glyph.set {unit, pixels? \| png?, advance?, x_offset?, y_offset?, kerning?}`, `import {ttf?, size?, range?, italic?}`, `save {out}`: Halo 2's packed fonts (files under `maps/fonts`, not tags), a glyph's pixels and metrics, the kerning table, a TTF or OTF import and the italic slant ([fonts.md](../fonts.md)) |
| `strings` | `list {tag?, language?, query?, limit?, offset?}`: every `unic` string of the open map by name and language, with the write target's overrides laid over; `set {id, language, text, package?}`, `reset {id, language, package?}`: override a string in a package's `strings` item, or take the override out ([rich-editors.md](../rich-editors.md#strings)) |
| `rules` | `open {path? \| starter? \| source?, discard?}`, `get {text?}`, `set {source}`, `save {path?, reload?}`, `format`, `reload {mode?}`: the game type script editor ([editor-guide.md](../guide/editor-guide.md#game-type-scripts)) |
| `hud` | `list {map \| package}`, `read {hud, state}`, `set {hud, widget, field, value, merge}`, `move {hud, widget, x, y, mode, merge}`, `render {hud, state, out}`, `check {hud, state}`, `save_as {path}` |
| `geometry` | `list {model?}`, `open {target}`, `close {target?}`, `read {target?}`, `check {target?}`, `survey {map?, bsp?, box?}` (each material's surface area and share, for the visual bible: [Reference cards](agent-api-media.md#reference-cards)) |
| `check` | `run {what?, target?}`: every content check in one list ([Content checks](agent-api-media.md#content-checks)); `sweep {kind, subject, over?, tier, views?, out?, workers?}`, `sweep.result {id, wait_ms?}`, `sweep.kinds`: one check over many items as a job ([agent-api-sweep.md](agent-api-sweep.md)) |
| `image` | `generate {prompt, references, bitmap?, image?, size?, alpha?, out?, from?, review?, brief?}`, `result {id?}`, `apply {id}`, `accept {id, save?}`, `discard {id}`: a picture made for a bitmap image from a prompt and the references the user picks ([Generating images](agent-api-media.md#generating-images)) |
| `review` | `add {kind, title, note, target, image_job?}`, `list {state?}`, `get {id, open?}`, `resolve {id, verdict, comment?}`, `wait {id \| any, after?, timeout_ms}`: work left for the owner's verdict in the Review panel ([Reviews](agent-api-media.md#reviews)) |
| `mesh` | `mode {mode}`, `select {ids, op \| all \| none \| invert}`, `transform {translate \| matrix, pivot?, merge?}`, `ops`, `apply {ops}`; each with `target?` |
| `reference` | `list {faction?, kind?, state?, use?, dir?}`, `read {id, dir?}`, `check {id?, dir?}`, `capture {id, only?, dir?}`, `sample {path, regions?, palette?, picks?}`, `measure {id, key, value, unit, source, method, capture?, region?, note?, dir?}`, `brief {for, cards?, plan?, budget?, allow_proposed?, faction?, index?, freeze?, dir?}`, `sources {query?, file?}` ([Reference cards](agent-api-media.md#reference-cards)) |
| `model` | `list {group?}`, `read {tag, variant?}`, `render {tag, view?, variant?, character?, biped?, pose?, hands?, size?, camera?, out?}`, `check {tag, variant?}`, each with `map?` and `pogo?` ([Models and customisation](agent-api-models.md#models-and-customisation)); `setup.read {tag}`, `setup.set {tag, ...}` ([The Model tab](agent-api-models.md#the-model-tab-setup-player-and-port)); `colors`, `emblem` (planned) |
| `anim` | `list {tag}`, `pose {tag, animation, frame?, overlay?, model?, size?, out?}`, `read`, `new`, `duplicate`, `key`, `nodes {doc, query?, filter?}`, `key_pose {doc, frame, nodes?, channels?, model?}`, `keys {doc, op, from, to?, by?, at?}`, `check`, `save`, `retarget`, `import` ([Model poses](agent-api-models.md#model-poses)); `play {tag, animation?, frame?, ...}`, `sample {tag, ...}`, `port {from, to, animations, map?, labels?, save?}` ([The Model tab](agent-api-models.md#the-model-tab-setup-player-and-port)) |
| `pose` | `open {character?}`, `get`, `set {node, rotation?, angles?, translation?, select?}`, `reset {node?}`, `mirror {node?}`, `undo {redo?}`, `presets`, `preset.save {name}`, `preset.apply {name}`, `mouth {weight}`, `lipsync {sound, at_ms}`, `render {path?, size?, view?, background?, light?, renderer?}`, `lights`, `light {preset?, ..., save_as?}`, `background {kind?, colour?, floor?, wall?, floor_shown?, shadow?, sky?, reset?}`, `skies {query?}` ([The Pose page](agent-api-pose.md)) |
| `custom` (planned) | `list`, `set` |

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

- **Scripts.** Every `script.*` call reads the open map's script tables
  with the source's `default.xbe`; without a map it is `NO_DOCUMENT`,
  and without the executable it is `REFUSED` with the tool's sentence
  and the paths it looked at. `script.source` shows the definition in
  the Inspector and gives each link's byte span in `source`, its kind
  (`script`, `global`, `object`, `volume`, `tag`), its `target` now
  (`{script}`, `{global}`, `{block, index}`, `{volume}`, `{tag}`) or
  `null` and `why`. `script.follow` does what a click on the link does
  and is `REFUSED` with the same `why` for a link that goes nowhere.
  `script.uses {kind: "recording"}` gives the scripts that name the
  recording (a value of type `cutscene_recording`, by name or index).
  `script.builtins` gives each builtin's `name` and `from` (`map`,
  `doc` or `null`), its `label` (the name or `#builtin:<index>`) and its
  call form. `script.doc {path}` names builtins from the user's script
  documentation listing, read from that path now and not stored
  (`null` drops it); its `doc` says how many entries read, agreed with
  the map's names, disagreed and named. `script.external` writes the
  working copy VS Code and Zed edit (`<data>/scripts/<map>/<map>.hsc`,
  with `h2hs.json`, the context `h2 hs lsp` reads, beside it; a copy
  holding edits is kept) and opens it in `editor` (`code`, `zed`, or
  `auto`, the default) at the definition `name` (default: the one
  shown). Its answer has the `path`, the `context` file, the 1-based
  `line`, the `commands` that open it (`{program, args, line}`) and
  `working`. `launch: false` starts nothing; launching with no such
  editor is `REFUSED`, and an unknown `name` is `INVALID_PARAMS`.
  `script.working` reads the copy now and answers which definitions
  differ from the map's (`changed`, `added`, `removed`), its `problems`
  against the context (`line`, `col` from 1, `severity`, `message`,
  `code`), and `stale` when the map's scripts changed while it held
  edits; `{open: false}` when none is open. It needs no map. It writes
  nothing into the map ([editor-guide.md, "Scripts in VS Code and
  Zed"](editor-guide.md#scripts-in-vs-code-and-zed)).
  `script.compile {source?, working?, name?, apply?}` compiles source into
  the map's script tables (`hs::compile`): a definition named as one the
  map has replaces it, any other is added, and only those definitions'
  nodes change. `source` is the text; `working: true` takes the working
  copy's changed and added definitions (it is `REFUSED` with no working
  copy or no edits; give one of the two, else `INVALID_PARAMS`); `name`
  requires the source to define it (`INVALID_PARAMS` otherwise). Without
  `apply` nothing changes and the answer says what would. Problems are
  an answer, not an error: `{ok: false, applied: false, errors: [{line,
  column, span: [start, end], code, text}]}` (a compile past the node
  limit has both counts in its `text`). Otherwise `{ok: true, applied,
  definitions: [{name, item}], nodes, freed, reused, grown, new_strings,
  grows, free_nodes, depth: {undo, redo}}`: nodes the definitions use,
  slots freed and reused, slots added, string bytes added, whether a
  table outgrows the map's (`grows`) and the free nodes left. With
  `apply` the compile is one undo step, the Scripts tab and the unsaved
  count follow, and a table that grows is `REFUSED` while **Allow growing
  full blocks** is off. With no executable it is `REFUSED` with the
  tool's sentence, and with no map `NO_DOCUMENT`. Names the map's scripts
  do not already use do not resolve (`name.unresolved`).
  `script.undo {redo?}` takes back (or redoes) the last applied compile:
  `{changed, free_nodes, depth}`.
  `script.eval {expression, type?}` sends an expression to the paired
  game's `hs.eval` ([runtime/agent-api.md](../../../extensions/agent/agent-api-input.md#hseval))
  and returns `{ok: true, type, type_index, value, bits}`. Problems in the
  text are an answer, as in `script.compile`: `{ok: false, errors: [{line,
  column, code, text}], error}`, counted in the expression; so is the
  evaluator's refusal, `{ok: false, error}`. `REFUSED` without a paired
  game, with the game paused (the call answers on its next tick) or with a
  game that does not list `hs.eval`. The Scripts tab's expression box sends
  the same call.
- **Game type scripts.** `rules.*` drive the one script the Game type
  script window shows (`app/rules_edit.rs`). Each answers its state:
  `title`, `path`, `dirty`, `problems` (each `line`, `col` from 1,
  `severity`, `message`, `code`; errors first), `check` (the
  [workbench](../../../formats/rules/rules-engine.md#workbench) report: `ok`, `hash`,
  `errors`, and `report` with the worst tick against the budget, the
  handlers, slots, IR size, capabilities, and the `settings` the
  script's block names and the `quick` rows it marks), `mode`, `reload_on_save`,
  `reload` and the `starters` `rules.open {starter}` takes (a built-in's
  or example's name, any case). `rules.get {text: true}` adds the text.
  `rules.open` is `UNSAVED` over unsaved edits without `discard`, and
  picks the window's tab. `rules.set` reaches the text widget even while
  someone is typing in it, and leaves the keyboard where it is.
  `rules.save` and `doc.save {doc: "rules"}` write a `rules` item in the
  edit target (with none, Unsorted, `scratch`). A `path` in
  `rules.save` exports a copy. For a package save, `reload` overrides
  the editor's Reload on save switch.
  `rules.reload` compiles and verifies the text here, queues the blob for
  the game link and answers `{queued: hash}`; the game's answer arrives as
  `rules.get`'s `reload`: `{state: sending}`, then `{state: done, mode:
  in_place | restarted, hash, tick, reasons}` or `{state: refused, why}`
  (not paired, a game without `rules.reload`, or the game's refusal;
  [Rules scripts](../../../extensions/agent/agent-api-modes.md#rules-scripts)).
  `rules.reload {path}` is an outside editor's save: when `path` is the
  open script's file it is read first (`UNSAVED` when Studio has other
  unsaved edits; the window then asks which to keep); another file is
  opened and watched, `UNSAVED` over unsaved edits without `discard`.
  `rules.external {editor?, line?, launch?}` saves the script to its
  file (or a new one under `<data>/scripts/`), watches it both ways and
  opens it in `editor` (`code`, `zed`, `auto`) at `line` (default: the
  cursor's); it answers `path`, `line`, `col`, `editor`, `commands` and
  `launched`, as `script.external` does. `rules.run {scenario, source?,
  path?, label?, trace?}` runs a script over a
  [scenario](../../../formats/rules/rules-engine.md#workbench) on the fake game, as `h2
  rules run` does: `scenario` is a file's path or the scenario object,
  and the script is `source`, else the file at `path`, else the open
  one. It answers `ok` (no script error), `result` (how the run ended),
  `text` (the printout), `ticks`, `calls` and `label`; a script that
  does not build is `REFUSED`. The VS Code and Zed commands call these
  ([rules-editors.md, "Commands that talk to Studio"](../../../formats/rules/rules-editors.md#commands-that-talk-to-studio)).
- **Rules web view.** `rules.view {}` reads the disposable editor in the
  window. `requested_bounds` and `actual_bounds` are separate
  `[x, y, width, height]` rectangles in logical points from the top left
  of the window's content area. A missing measurement is null. Compare
  them after placement settles, using `scale` for the display scale.
  `enabled`, `visible`, `reason` and `error` describe visibility and
  failures. Headless Studio reports `no_window` and a window using the
  native editor reports `disabled`. `focus_owner`, `composing`, `epoch`,
  `model_version` and `mirror_version` identify the responder and page
  state. `last_save` records the disposable target, epoch, confirmed
  version and cumulative Save count. `transitions` retains up to 64
  changed observations, oldest first, with increasing `seq` numbers.
  `lsp` is `off`. See the [Rules editor spike](../rules-editor.md#slices).
- **Tags.** A `tag` param is an id (`"0xe1230045"` or a number), a full
  name, `name.group`, or a group alone when the map has one tag of it
  (`"scnr"`, `"matg"`).
  `tag.read`, `tag.set` and `tag.block.*` are the Tags tool's
  (`api/tag_fields.rs` over `app::tag_api`, the registry
  `tags::registry`): every field by its label, paths from the root
  (`parts[1].speed`, `+0x14` for an unnamed field, and for each of two
  fields of one element that share a name, such as a weapon's Object and
  Item `flags`: the bare name is refused with both offsets, and
  `tag.read` keys and every row's path use the offset, `tag_api::step_name`),
  values as `tag.read`
  shows them (`"group:name"` for references), each edit one undo step on
  the `tags` document and a patch the map save writes. A `tag` may also be
  `group:name` as the Tags tool writes it. `tag.read {"raw": true}` gives
  the schema's structural view instead. The scenario tag's edits stay with
  the Scenario tool: `tag.set` paths `netgame_flags[0].position` and
  `tag.block.*` on `netgame_flags` run as the matching `scenario.*` calls.
- **Field rows.** `tag.data {tag, path?, unnamed?}` returns `{fields:
  [...]}` for the root or a block element such as `parts[1]`. Offsets
  such as `+0x8[1]` also select a block element. The rows are the field
  panel's (`fields::rows`, [tag-editing.md](../tag-editing.md)), in its
  order: the named rows, then the Unnamed fields group's (unnamed and
  reserved fields; padding is not a row);
  `unnamed: false` leaves those out. Each row has `name`, `offset` in
  bytes, `kind`, `size` in bytes, `value`, `description` (the
  definition's `doc` text, or null), `evidence` (its meaning text),
  `section`, and:
  - A fixed text field has `kind: "char[32]"` for a 32-byte slot,
    `type: "Text"` and a JSON string for `value` and any `file_value`.
    `tag.set` accepts up to 31 printable ASCII characters for that slot
    and fills the rest with NULs. A numeric byte array stays an array.
  - A flags value is a list of active names, including `bitN` for a
    bit without a name. For example, `weapon_flags` reads and writes
    a list of strings through `tag.data` and `tag.set`.
  - `label` (the name in words), `named`, `type` (the type in words:
    `Whole number`, `Decimal number`, `Angle`, `Colour`, `Range`,
    `Choice`, `Switches`, `Text`, `Name`, `Tag reference`, `List`, `Bytes`,
    `Internal value`, `Unnamed value`, `Padding`), `unit` (or null) and
    `view` (the definition's `view=` word, such as `rgb` or `function`,
    else null; [rich-editors.md](../rich-editors.md)); a `function` view's
    row also carries `function: {type, ranged, range, length}`, its
    curve's shape (null when the data is not a function blob, and the
    row says why); a colour row (a colour `view=` word, or three floats
    whose name says colour) carries `colour: {form, by, hex, rgba,
    intensity?}`: the stored form (`rgb`, `argb`, `rgb8`, `argb8`,
    `xrgb8`, `hdr_rgb`), `by` (`view` or `name`), the colour as
    `#aarrggbb`, its channels in 0 to 1, and an `hdr_rgb` colour's
    intensity (the hex and channels are at intensity 1);
  - `axes` for named array components, in stored order, including
    `min` and `max` for two-value bounds;
  - `editable`, and `read_only`, the reason as a sentence when not;
  - `edited` (the value differs from the loaded file) and `file_value`
    (the file's value when edited, else null);
  - `effect: {id, text, why}` (an id of the effect table in
    [live-mirror.md](../../live-mirror/live-mirror.md), "How an edit applies"), always
    given; `chip`, what the row shows at its right edge, null with no
    game connected (when a change takes effect, or for a changed field
    its state: `Waiting`, `Not sent`, `Waiting for reload`, `Sent · Not
    known`); `sending`, a changed field's state with a game connected
    (`sent`, `waiting`, `waiting_for_reload`, `not_sent`, else null);
    `live: {kind, text}`, a changed field's `mismatch` or `refused` mark
    with a game connected;
  - `path`, the `tag.set` path from the root by field names
    (`parts[1].value`, also for an offset path); `summary`, what the row
    shows on its line: `2 items` or `16 bytes` for a list or data, the
    value's name for a choice (`Value 7 (not named)` when none names
    it), `2 of 9 on: Loud, Quiet` for switches, and the kind and last
    path segment for a tag reference (`No tag` when it is empty);
  - `choices: [{value, name}]` for a choice, `bits: [{bit, name}]` for
    switches, `groups` for a tag reference, `count` and `capacity` for a
    list, and `show_as` (`decimal`, `whole_number` or `hex`) for an
    unnamed value.

  A colour field's `tag.set` value may also be `"#aarrggbb"`,
  `"#rrggbb"` or `{rgba: [r, g, b, a], intensity?}`, converted to the
  field's form as the colour picker writes it (a form without alpha drops
  it, a packed form without alpha keeps its top byte, an `hdr_rgb` field
  keeps its intensity unless one is given); channels outside 0 to 1, an
  intensity below 0 or on another form are `INVALID_PARAMS`.
  `tag.colours {tag}` lists every colour row of the tag, every element of
  every list walked as `tag.find` walks: `{colours: [{path, label, form,
  by, hex, rgba, intensity?}], truncated}`
  ([rich-editors.md](../rich-editors.md), "Colours"; `api/colours.rs`).

  An offset path in `tag.set` addresses the typed field that starts
  there. Its row gives the width accepted for an integer or enum value.
  A block's value is its element count.

  Scalar values follow
  `tag.read`. The rows use the open or browsed tag document and include
  its pending edits (`api/tag_fields.rs`).
- **Shaders.** `shader.read {tag, time?}` reads a `shad` as the Shader tab shows
  it ([rich-editors.md](../rich-editors.md), "Shaders"; `api/shader.rs`):
  the template, the level of detail shown (0) and how many there are, the
  bitmap, colour and vector slots of the compiled postprocess (each with
  its `tag.set` path, value, and `used_by`: the layer, pass,
  implementation and register or stage the template's binding puts it
  in), the animated properties (each with the `path` of its function
  curve, which `function.read`, `function.set` and `function.sample`
  take, the kinds of target it drives, a `refusal` when it drives a
  target the layer plan does not animate, and its `value` at `time` on
  the preview clock or `no_value` with the reason, such as a missing
  object function, an invalid period or a wave requiring an engine table), `time` and `clock_length`,
  the passes per layer, `names_known` (false until the template's parameter names are
  read), `read_only` and the bindings that did not read (`refusals`).
  `shader.set {tag, slot: {kind, index}, value}` writes one slot: the
  `tag.set` at the slot's path with the same value, one undo step,
  refused as `tag.set` refuses. Both methods return `REFUSED` when the
  slot's bytes lie outside the shader's own payload. Use
  [`asset.fork`](agent-api-workspace.md) with the slot's `path` to give the
  shader an independent, map-scoped edit. A slot past the shader's is
  `INVALID_PARAMS`. `shader.preview {tag, shape?, object?, rig?, tile?, size?, time?, out?}`
  draws the shader alone on a sphere (the default), a flat square
  (`quad`) or an object tag's model, unlit, to a PNG outside Git; it
  answers `passes_drawn`, each left-out layer in `refusals` with its pass
  count and reason, `base` when layer 3 draws nothing, and
  `covered`, the pixels that differ from the background. For an object,
  the shader is drawn only on the model's materials that are it, and
  `coverage {materials, painted, total, test_shape}` gives their indices
  and the triangles of the default variant drawn with the shader, out of
  all of them (`app::shader::Picture::coverage`). With no matching
  material, `materials` is empty, `test_shape` is true and the shader lies
  over every face. A matching material that draws no triangle is
  `REFUSED`. `coverage` is null for `sphere`, `quad` and a Halo 1 shader.
  `time` (0 to 86400 seconds, default 0) is the preview
  clock: the answer repeats it and lists each animated property's value
  there in `animation`. The drawn layer passes use the pixel constants,
  vertex constants and vertex defaults sampled at that time. A bitmap
  frame change or a missing texture-transform input appears in `refusals`.
  `rig: "neutral"` (with `shape: "quad"`, a square `size`, default 256 by
  256) draws the square square-on through an orthographic camera, lit by
  nothing (Flat), `tile` world units across (default 1), so swatches compare
  between cards; the answer adds `rig` (`id`, `lighting`, `projection`,
  `exposure`, `tile`), `texels_per_wu` (the base map's width in texels over
  `tile`; the base map is mapped once over the square, so the shader's own
  repeat scale is `shader.read`'s) and `sha256` of the PNG.
  With no renderer `png` is null and the counts
  still answer. A tag of one of Halo 1's nine shader groups answers with
  its family's look in `h1` (`group`, `family`, `placeholder`, `slot`, `sort`,
  `blend`, `fade`, `depth_write`) and no picture (`png` null): the level draws it in the
  world pass, and a group still on the placeholder is one `refusals` row
  ([h1-shaders.md](../../../engine/native-render/h1-shaders.md#checks)).
  `shader.code {tag, pass?, implementation?}` reads one pass's programs
  as text (`native_view::code`, the Shader tab's Code section): `pass`
  counts the passes across the layers of the first level of detail in
  layer order (default 0), `implementation` picks one of the pass's
  (default 0). The answer gives `passes`, `layer`, `pass_in_layer`,
  `pass_tag`, `implementations`, and for `vertex` (the world
  classification, `classification: "world"`) and `pixel` each
  `{listing, wgsl, warnings}`: the disassembly, the WGSL the translator
  makes of it and the translator's warnings. A state program has its
  listing, a null `wgsl` and the refusal in `warnings`; a program that
  does not decode has a null `listing` too. A pass or implementation the
  shader lacks, or a tag that is not a `shad`, is `REFUSED`. It reads
  with the document's edits and writes nothing.
  `shader.override {tag, pass?, implementation?, text?}` reads or edits the
  WGSL of a pass's program (slice S5; `app::shader_override`): `base` is the
  vertex and pixel programs linked into one module (`vs_main`, `fs_main`;
  default options), `text` the draft (a string sets it, null discards it),
  `check` the draft as the game parses it (`{ok: true}`, or `{ok: false,
  error, line, column}`; null with no draft), `edited` whether it differs
  from `base` and `pushed` the overrides sent from it, each
  `{program, file, state, why}` with `state` one of `queued`, `sent`,
  `loaded`, `refused` and `reverting`. `shader.push {tag, pass?,
  implementation?, program, dir?}` queues the draft as the override of the
  game program `program` (16 hex digits from `render.programs`): a missing
  or unparsable draft is `REFUSED` with its line; the link then writes
  `<program>_studio.wgsl` in `dir` (default the game's default override
  directory on this machine) and calls `render.reload {dir}` on the paired
  game. Not paired, or a game without `render.reload`, ends as `refused` and
  writes no file. `shader.revert {tag, pass?, implementation?, program?}`
  queues deleting the pass's pushed files (or the one `program`) and the
  same reload; a program with no override pushed from here is `REFUSED`.
  An override changes the game's renderer only; nothing is written into a
  map.
- **Effects.** `fx.read {tag}` reads an effects-family tag as its tab
  shows it ([rich-editors.md](../rich-editors.md#effects-particles-decals-and-sky);
  `api/fx.rs`). `fx.render {tag, map?, effect?, time?, size?, yaw?, pitch?, distance?, background?, out?}`
  draws an `effe` or a `prt3` as the tab's **Rendered** stage draws it, to
  a PNG outside Git (default `fx/<name>_<time>.png` in the output folder;
  `app/fx/render_picture.rs`):

  | Param | Meaning |
  |---|---|
  | `map` | none or the shown map: that map with the document's edits, `tag` as `fx.read` takes it; another map of the open source: as on disk, `tag` as `group:path` or `path.group` |
  | `time` | the effect's clock in seconds; default its first burst |
  | `effect` | for a `prt3`: an `effe` to play it in; without it the particle is drawn alone, eight births across one life, side on |
  | `yaw`, `pitch`, `distance` | the orbit in degrees and world units; default the tab's angles, the distance fitted to the particles |
  | `size`, `background` | `[w, h]` 16 to 2048 (default 480 by 320); `dark` (default) or `light` |

  The answer gives `png`, `width`, `height`, `sha256`, `covered` (pixels
  off the background), `tag`, `map`, `edited`, `kind`, `effect`, `time`,
  `length`, `first_burst`, `framing` (`orbit` or `alone`), `camera`
  (`yaw`, `pitch`, `distance`, `fitted`, `eye`, `fov`), `particles`,
  `systems` (each drawn `prt3`: `births`, `template`, `blend`, `bitmap`,
  `sprites`), `refused` (each the game's particle path would not draw,
  `why` in words with the game's name), `warnings` (no particles at that
  time, parts that are not particles, a capped count, a picture of the
  background alone) and `approximations`. Without a GPU `png` is null,
  the systems are still built and a warning says why. A group other than
  `effe` and `prt3` is `REFUSED`.
- **Curves.** `function.read {tag, path}` reads the function blob a
  `view=function` data field points at
  ([rich-editors.md](../rich-editors.md), "Curves"; `api/curves.rs`):
  the type word (`identity`, `constant`, `transition`, `periodic`,
  `linear`, `linear_key`, `multi_linear_key`, `spline`, `multi_spline`,
  `exponent`, `spline_2`, `unknown_<byte>`), whether it is ranged, the
  two sub-type bytes (set 0's and set 1's wave or shape), the output
  range, the blob's length, and `sets`: the two sets' typed values, the
  words the engine's evaluator reads named as the curve editor's
  handles (`shape`, `from`, `to` for a transition; `wave`,
  `frequency`, `phase`, `minimum`, `maximum` for a periodic; `slope`,
  `intercept`; `base` and three `keys` of `value`, `position`,
  `inverse_span`; `points` and `coefficients`; `minimum`, `maximum`,
  `power`; a constant's, type 6's and type 8's words as `words`; `{}`
  for identity), null for a type with no layout. `editable` is false
  and `read_only` says why for a type the game evaluates as 0 or a
  tag that may not be written. `function.set {tag, path, type?,
  ranged?, range?, stops?, sets?}` edits the curve as one undo step through the
  Tags tool's own command: `type` changes the type (any of `identity`,
  `constant`, `transition`, `periodic`, `linear`, `linear_key`,
  `spline`, `spline_2`, `exponent`), rebuilding the blob at the new
  type's `blob_len` with defaults (`Function::with_kind`: a transition
  from 0 to 1, a periodic cosine of one cycle, a line of slope 1, a
  ramp, a cubic that is `t`, an exponent that is `x`, a constant of 0,
  the flags, output range and unread header bytes kept) and writing it
  as a resize of the data, so a longer blob grows the tag only when
  growth is on and is refused by name when it is off; `sets` in the
  same call apply to the new type. `ranged` turns the second
  set on or off, `range` sets the output range, and each set object's
  keys present are written (its `shape` or `wave` writes the header
  byte, as the dialog's picker rows do); the answer is the new
  `function.read`. A change to a type the game evaluates as 0 (`multi_linear_key`,
  `multi_spline`, an unknown byte) is refused, and so is anything the
  Curves section refuses.
  For a direct-output colour property, `stops` supplies one hex value
  (`#aarrggbb` or opaque `#rrggbb`) per existing stop in
  `function.colours` order. A wrong count or invalid hex value rejects
  the entire edit. Direct-output modes refuse scalar `range` edits,
  and modes without packed stops refuse `stops`.
  `function.sample {tag, path, inputs, range_input?}` returns
  `{outputs}` from `Function::evaluate` itself (the ported engine
  evaluator) at each input, `range_input` blending the two sets of a
  ranged function (default 0, set 0); types the engine does not
  evaluate give 0. A path that is not a function curve field is
  `REFUSED`. `function.colours {tag, path, samples?}` reads the blob as a
  shader colour property (the engine's reader at `0x0013bc00`,
  `Function::output_colour` and `colour_stops`): `mode` (`grey`,
  `single`, `two`, `three`, `four`, `white`, from the flags' high
  nibble), `stops` as `#aarrggbb`, and `gradient`, `samples` (2 to 256,
  default 16) rows of `{at, colour}` over the input 0 to 1. The blob
  does not say it is a colour, so the caller picks the field.
- **The field panel.** `tag.view {tag?, path?, field?, search?,
  changed?, unnamed?, show_as?, tab?, view?, compare?, aside_folded?}` drives the Tags tool's panel and
  returns what it shows. `tag` selects a tag in the Tags tool. `path`,
  a list element (`parts[1]`, or by offset `+0x8[1]`), shows that
  element as the whole panel, as its **Open alone** does; empty shows
  the root. `field`, a `tag.set` path, focuses that field through the
  navigation (as `nav.go`), which opens its lists and its Unnamed
  fields group; on its own it is shown from the root, and it clears the
  filters. `search` sets the toolbar's **Find a field** (empty
  clears it) and `changed` sets the **Changed** chip; with either on, the
  hit list replaces the rows, as `tag.find` describes. `unnamed` sets
  the **Unnamed** chip. `compare` (`off`, `saved`, `disc`) sets the
  toolbar's **Compare**: a row whose value differs from that layer shows
  it after the unit, with a Revert. `show_as: {path, as}` sets how an unnamed
  value is shown (`decimal`, `whole_number`, `hex`, or null for the
  guess from its bits), kept for that field of every tag of the group
  and saved with the layout. `aside_folded` folds the tag page's side
  panel to its 28 pt rail, the body taking its width, or opens it: the
  user's setting for every tag, saved with the layout, as the panel's
  fold, its rail and Alt+Cmd+0 set it
  ([design-standards.md](../design-standards.md#the-tag-document-grid)).
  With no params it only reads. The result
  is `{tag, tabs, tab, view, default_tab, scope, state, read_only, path,
  breadcrumbs, field, search, changed, unnamed, rows, unnamed_hidden,
  header, aside_folded, compare, location}`: `tabs` is the page's tabs in order,
  `[{id, label, mark}]`, the kind tab first (`wave`, `shader`, `weapon`;
  none on a kind without one), then `data`, `bytes`, `live` and `changes`
  ([tag-editing.md](../tag-editing.md#tabs)); `mark` is
  `{kind: "unsaved", count}` on Changes while the draft holds unsaved
  changes, `{kind: "live"}` (or `"sending"`) on Live while a game takes
  the edits, else null. `tab` and `view` are the tab shown and the view
  inside it (a weapon's `overview`, `vr_poses`), `default_tab` the one the
  tag opens on. The `tab` param shows a tab and `view` a view of the kind
  tab (a view alone is the kind tab's), each refused naming the ones the
  tag has; the page in front takes the tab when it is the tag's, and the
  field sheet shows the kind tab's tag view or the form. `scope` is where
  the tag's saves go, `{package, label, reach, maps}`: `package` and `label`
  the head's package chip, `reach` where they apply (`every map (4)`, the
  Save receipt's **Applies to**), `maps` null while the index is not ready; `state` is
  `ready`, `missing` or `no_definition` (no layout: Bytes shows it);
  `read_only` the reason nothing here can be changed, null when it can.
  `path` is the element shown (by field
  names, empty for the root), `breadcrumbs` its crumbs as drawn
  (`weap: objects\test\blaster`, then `Parts 1 scope` per list step),
  `rows` the element's `tag.data` rows the panel shows - with a
  search or **Changed only** on, the hit list's rows, each a
  `tag.data` row of the field it found - `unnamed_hidden` the
  unnamed rows in a folded group (`unnamed: true` adds them to `rows`;
  0 with a filter on), `field` the focused path, `search` the panel's
  search text (empty when none) and `changed` its **Changed only**, and
  `header` the header's lines as drawn, without icons: the kind and
  name, the path with the unsaved count, any browsed, BSP, shared-map
  and read-only notes, how a change reaches the game (`Changes are
  saved with the map.` with no game), and the search budget's sentence
  last when the walk stopped. The datum and address are not in it.
  `location` is the tab's view of the tag (`app/tag_view.rs`), null for
  a tag no tab has shown: `{address, tab, selected, path_bar, top_row,
  scroll, class, own_first, drawer, widths, panes}`, `selected` the
  selected row's address `{tag, path, at, len}`, `path_bar` the path
  bar's crumbs as drawn (the kind name alone while nothing is selected),
  `top_row` the path of the form's topmost visible row, `scroll` each pane's (`form`, `outline`,
  `aside`), `class` the width class (`narrow`, `medium`, `wide`), and
  `panes` each pane's rectangle as last drawn (`path_bar`, `outline`,
  `form`, `aside`, `rail` while folded, `second`, `drawer`)
  ([tag-editing.md](../tag-editing.md#one-view-per-tab)).
- **The outline.** `tag.outline {tag?, at?, own_first?}` answers one
  level of the tag page's outline (`ui/tags/outline.rs`): with no `at`
  the sections, the type's own first while `own_first` (the tab's
  switch by default); with `at`, a node's `key` (`s:item`, `b:parts`,
  `el:parts`), its children: a section's blocks and its folded
  `Empty lists` and `Unnamed` nodes, a block's shown element, an
  element's own blocks. The result is `{tag, own_first, at, nodes}`,
  each node `{key, depth, kind, label, count, open, marked, path}`:
  `kind` one of `section`, `block`, `element`, `unnamed`, `empty`;
  `count` the fields of a section or the elements of a block; `marked`
  unsaved changes inside; `path` where a click takes the form. It only
  reads; a key not in the outline is refused.
- **Field search.** `tag.find {tag, query?, path?, changed?, unnamed?,
  ranked?, limit?}` returns the fields the panel's filter row finds
  (`fields::find`): `{hits: [{path, breadcrumbs, label, type, value,
  value_text, matched, on}], truncated, why}`. `query`'s words
  (case-insensitive) match the label, the name, the path, the
  description, the type words, the choice and switch names, and the
  value text (`value_text`: a number, a choice, the switches on, the
  referenced tag's row text, a list's size); a query that starts with
  `=` matches the value text only. Every word must match somewhere;
  `matched` is the best candidate that alone holds them all and `on`
  its class: `label`, `name` (the name or path), `value`, `text` (the
  description, type words, choice and switch names), or `spread` when
  the words are split (the label for an empty query and in **Changed
  only**). `ranked` orders the hits by `on` (an exact label first),
  the walk's order within a class; the command bar's field rows use
  it. The walk covers every element of every list from `path` (a
  list element to search within; the root by default), to 12 lists
  below it and 5,000 list items, in the panel's order; reaching the
  budget sets `truncated` with the sentence in `why`. `changed` keeps
  only the fields that differ from the loaded file, lists included
  (with `query`, both must hold). `unnamed` leaves the unnamed rows
  out; `limit` cuts the hits and sets `truncated`, with `why` only for
  the budget. A `path` that names no element is refused with
  `INVALID_PARAMS`. `mode` asks as the tag page's search does
  ([tag-editing.md](../tag-editing.md#finding-a-field)): `names` adds
  `fields: [{label, pattern, path, lists, elements, on}]`, each field of
  the schema once with how many elements hold it; `values` (or `refs`,
  references only) walks `budget` list elements (default 5,000) from
  `from` (default 0) and adds `searched`, `total` and `next` (the `from`
  that continues, null past the last element); `changed` adds
  `changes: [{path, words, draft, state, why}]` from the change records.
- **Names.** `tag.names {group?}` returns `{groups: [{group, title,
  named, unnamed, reserved, described, with_unit, with_effect}]}`, one line per tag
  group (`api/tag_names.rs`): the fields the definitions name, the typed
  or unknown fields they do not (padding is excluded), the subset of named
  fields preserved as read-only storage (`reserved`), and how many
  fields have a description, a `unit=` and an `applies=`. A block's
  element is counted once. With `group` (a group code) the one line also
  has `unnamed_fields: [{path, type, size}]`, the largest first, with each
  path from the root (`+0x14`, `parts[].+0x6`). The group also includes
  `reserved_fields: [{path, offset, type, size, evidence}]` in layout
  order. Offsets are relative to the containing element. A code that is not a
  group is refused with `INVALID_PARAMS`.
- **List elements.** `tag.elements {tag, path, filter?, offset?, limit?}`
  returns a list's elements as the panel's rows show them (`1  scope`):
  `{count, capacity, elements: [{index, title, path}], truncated}`. The
  title is the value of the block's `title=` field, else of its first
  named name or tag reference, else null (the row shows the index
  alone; `fields::row::element_title`). `filter` keeps the elements whose
  row words have every word of it, as the list's filter box does (a list
  of more than 12 elements has one); `offset` and `limit` page the hits
  and `truncated` says more follow. `path` that is not a list is refused
  with `INVALID_PARAMS`.
- **The form.** The Tags tool's one-page form
  ([editor-tags.md](../editor-tags.md), "The form") has five methods of its
  own; Add, Duplicate and Delete are `tag.block.add`, `.duplicate` and
  `.remove`. `tag.block.remove` takes a chunk in place of `index`:
  `indices` (in any order) or the range `from` to `to`, removed as one
  undo step, all of it or none, and answers `{count, removed}`.

  | Method | Params | Result |
  |---|---|---|
  | `tag.block.insert` | `{tag, path, index}` | `{count, index}`: a blank element at `index`, the later ones moved up; `index` equal to the count appends |
  | `tag.block.clear` | `{tag, path}` | `{count, removed}`: every element removed in one undo step |
  | `tag.block.move` | `{tag, path, from, to}` | `{count, index}`: element `from` takes slot `to`, the ones between moved one slot towards where it was; one undo step |
  | `tag.reference` | `{tag, path, clear?}` | `{target: {id, group, name}\|null, missing, text, kinds, buttons: {pick, open, import, clear}, cleared?}` |
  | `tag.form` | `{tag, path?, open?, close?, all?, element?}` | `{tag, path, in_project, blocks, notes}` |
  | `tag.table` | `{tag, path, columns?, filter?, changed?, sort?, from?, count?, at?, compare?}` | `{count, capacity, matched, opens, columns, rows, head, destination, full, commands, index_fields, compare?}` |

  `tag.block.insert`, `tag.block.clear` and `tag.block.move` are refused
  with the reason (`REFUSED`) on a full block while growth is off, past
  the count, on an empty block, where a moved element already is, and on
  the scenario's placement lists, which `scenario.add` and
  `scenario.delete` change. A refused call changes nothing (a step made
  before the refusal is taken back, `App::roll_back_tags`). A list's adds,
  moves and removes are the tag's `block` lines at Save; a change no edit
  line can say is done and answered as done, and the log's notice says it
  needs Export map (`App::notice`).

  `tag.block.add`, `.insert`, `.duplicate`, `.clear`, `.move` and
  `.remove` with `index` run as one list command
  (`app::tag_structure`): one undo step, the same refusals as the
  form's list commands. Duplicate copies the element's nested lists and data
  as new storage; the reply's `copied` is `{lists, elements, data}`
  when it copied any. A delete, insert or move renumbers the fields
  whose definition note says `index into <list>`; `renumbered` lists
  their paths when any changed.

  `tag.table` reads a page of the element table
  ([editor-tags.md](../editor-tags.md), "The form") without drawing
  it. `filter` matches the row words, or `=value` a cell's value.
  `changed: true` keeps the changed elements. `columns` are field names
  of the element, by default its first four scalar or fixed text fields.

  `sort` is `index`, `title` or a column name, with `-` first for descending.
  Rows keep their real `index`. `from` and `count` (default 50) page
  the matched rows.

  Each row is `{index, title, changed, cells}`. A title falls back to
  the index as text. Fixed strings appear as text in `cells`.

  `opens` is `empty`, `element`, `chips` or `table` by the count.
  `head` gives the count and room (`893 of 2,048`, or `2,049 elements`
  after growth). `destination` is `package` or `export_map`. `full` means
  the list is at capacity with no room to grow.

  `commands` gives each list command's refusal or null
  (`{add, insert, duplicate, delete}`, the last three on element `at`,
  0 by default). `index_fields` lists the fields that index this list
  as `[{path, value}]`.

  `compare: [a, b]` adds `{differing, rows}` for
  those two elements, each row `{field, label, left, right, differs}`.
  A bad column, sort or index is `INVALID_PARAMS`. `tag.form`'s blocks
  carry `opens` too.

  The element menu's clipboard commands are
  `clipboard.copy` and `clipboard.cut` with `what: element` (`path:
  parts[1]`) or `what: elements` (a chunk: `path` the list, `indices` or
  `from` and `to`; the clip is a block of them in the list's order), and
  `clipboard.paste` with `to: element` (before `path`), `to: after`,
  `to: over` (the element at `path` and the ones after it take the
  copied values and keep their own nested lists; nothing is added) or
  `to: field` (the list's end). Copied elements paste into any list of
  the same element, in this tag or another.

  `tag.reference` reads a reference row. Each entry in `buttons` is null
  when the action is available and otherwise gives the reason. The arrow
  in the well opens the target and the row menu holds **Clear**.
  `clear: true` keeps the kind and `cleared` reports an undo step.

  `tag.form` reads the page of the element at `path` (the root by default) after
  the changes asked: `open` and `close` are list paths of that element,
  `all` is `open` or `closed`, and `element` is `{path, index}`, the
  drop-down's pick, which also opens the bar. Each of `blocks` is
  `{path, label, count, capacity, open, element, element_text, position,
  buttons: {add, insert, duplicate, delete, delete_all}}`; `notes` is
  `[{section, title, text}]`; `in_project` is whether the first edit has
  brought the tag into the project and `chip` the chip the page shows
  for it. A path that is not a list of the element, or an index past
  the list, is `INVALID_PARAMS`.
- **Draft and Save.** Tag edits are the map's draft until Save
  ([editor-tags.md](../editor-tags.md), "The document"; `api/tag_draft.rs`
  over `app/edit_target.rs` and `app/tag_checkpoint.rs`). `tag.set` takes
  `<field>#data` for a data reference's payload (hex, any length) and
  `shared: "both"`, the tab's answer **Edit both**, for a write into data
  another tag holds (refused naming it otherwise).

  | Method | Params | Result |
  |---|---|---|
  | `tag.changes` | `{tag?, state?, saved?}` | `{changes: [{tag, path, words, at, len, disc, saved, draft, state, why, package, patch, owners}], counts: {unsaved, saved, skipped, needs_export, off, failed}, unsaved}`: the draft's changes against Saved, then (`saved`, default true) the lines the enabled local packages give the map; `unsaved` is the write chip's count |
  | `tag.owners` | `{tag, path}` | `{path, at, len, owners, shared, world, read_only, edit_both}`: the tags whose bytes the field's are |
  | `tag.save` | `{tag, package?, reach?}` | `{package, reach, applied, skipped, needs_export, failed, elsewhere, clean, line, change}`: one tag's draft filed in `package` (else the write target, else `scratch`), checked in the package's build receipt for the map; `reach` is `"all"` or a list of maps (else the bench's); `change` is `{package, id, name}` of the change the Save recorded in the package's journal (`change.read`), null when it wrote nothing |
  | `tag.copy_changes` | `{tag, from, to}` | the receipt `tag.save` answers, for the tag's saved patches written to `to` and checked there; `from` keeps them |
  | `tag.checkpoint.add` | `{tag, name}` | `{name, tag, at, changed}`: the tag's draft named |
  | `tag.checkpoint.list` | `{tag?}` | `{checkpoints: [{name, tag, at, changed}]}`, oldest first |
  | `tag.checkpoint.restore` | `{tag, name}` | `{changed}`: the draft put back to the checkpoint, one undo step |

  A value of a payload in `tag.changes` is `{length, sha256}`; a list
  element's is `{element: "added"|"removed"}` or `{index}` for a move.
  States: `unsaved` (the draft differs from Saved), `saved`, `skipped`
  (the build skips the line on the map: why), `needs_export` (no line can
  say it), `off` (its patch is off) and `failed` (Save could not write
  it). `tag.save` and `tag.copy_changes` write packages: the owner's while
  a request waits for review.

- **Pick lists.** `tag.choices {tag, path, query?, kind?, limit?}`
  returns the options available to the field at
  `path` (`fields::picker`). A choice gives `{values: [{value, name}]}`,
  its named values. Switches give `{bits: [{bit, name, label, on}]}`,
  every bit of the word, `name` null for a bit nothing names. A tag
  reference gives `{kinds: [{group, name}], tags: [{id, group, name}],
  truncated}`: the kinds of the map's tags it takes, and every such tag
  with no cap. `kind`, a group code, narrows the tags as the dialog's
  Kind row does; `limit` cuts them and sets `truncated`. An unnamed value
  gives `{views: [{id, name}], shown}`, the **Show as** choices and the
  one in use. `query` narrows values and tags by matching every word in the name, or in `group:name` for a tag. A string ID
  gives `{strings: [{text, value, added, close}], total, truncated,
  exact, new}`: the strings matching `query` as the field's box lists
  them (near misses first, `close`), at most `limit` (default 50);
  `exact` the value of `query` as typed or null; `new` null, or
  `{text, value}` when `tag.set` would add it, or `{text, refused}` with
  why it cannot (docs/apps/studio/string-ids.md). Any
  other field is refused with `INVALID_PARAMS`.
- **Bytes and reset.** `tag.bytes {tag, path?, offset?, len?, structure?,
  at?, big?, find?, find_as?}` returns the bytes of an element (the root
  by default, or a block element such as `parts[1]`), of one field, or of
  a range from the tag's start (`offset`, `len`; to the tag's end by
  default, at most 64 KiB; `path` and `offset` are not taken together):
  `{address, offset, size, hex, file_hex, spans: [{offset, size, name,
  named}], changed: [{offset, len}]}`. `offset` is `address` from the
  tag's start. `hex` is the bytes now and `file_hex` the loaded file's,
  null when the file has none; `changed` is the runs that differ. The
  spans are the element's fields at offsets from `address` and tile it,
  or the one field; a range has none. `structure: true` adds `fields:
  [{offset, len, path, tone, type, value, target?, tag?}]`, the fields
  over the bytes as the Bytes lens tints them (`tone` one of `number`,
  `choice`, `string_id`, `reference`, `pointer`, `payload`, `pad`,
  `unknown`; `target` a block's or data's `{offset, count}`; `tag` a
  reference's `group:name`), at most 2000, and `fields_truncated`. `at`
  (an offset from the tag's start) adds `readings: {at, big, field,
  values}`, the bytes there as `i8`, `u8`, `i16`, `u16`, `i32`, `u32`,
  `i64`, `u64`, `f32`, `angle`, `string_id`, `tag_ref`, `tag_id`,
  `fourcc` and `string`, big-endian with `big: true`. `find` adds `find:
  {hits, truncated}`, every offset in the tag where it is, read as
  `find_as` (`hex` by default, `text`, `i32`, `u32`, `f32`, `string_id`,
  `tag_ref`, `tag_id`), at most 1000. A bad range, offset or query is
  `INVALID_PARAMS` ([bytes-lens.md](../bytes-lens.md)).
  `tag.reset {tag, path}` puts a field back to its value in the loaded
  file, as **Reset to file value** does: one undo step, and none when it
  already has that value. The value is the one the field's own element
  had in the file, wherever list inserts and removals since moved it
  (`TagDoc::element_origin`). It returns `{value}`. Lists, data and a
  field of an element the edits made are refused with `INVALID_PARAMS`, and the scenario's fields and a browsed
  map's are refused with `REFUSED`.
- **Scenario tree.** `tag.tree {"root":"scenario","depth":2}` reads the
  open scenario and returns `{root, unreachable, incomplete, truncated}`.
  The root's children are Structure (BSPs with their lightmaps), Skies,
  Objects (grouped by palette), Globals and Other references.
  Each row has `label`, `tag` (ID), `group`, `name`, `placed` (the
  count for a palette entry), `via`, `cycle`, `edited`, `cache` and
  `children`. Section labels can include a count. `root` defaults to
  `"scenario"`. `depth` limits references below palette entries
  (default 3, maximum 8). `unreachable` uses the full walk from the
  scenario and globals, including BSP-region links and unsaved
  scenario reference edits. `incomplete` marks a partial reachability
  walk and leaves `unreachable` empty. `truncated` indicates that an
  object chain hit its display walk budget.
- **Kinds.** `tag.kinds {group?}` reads the kind registry
  ([live-editors.md](../live-editors.md), "The registry";
  `app::kinds::KINDS`). It returns `{kinds, default, groups, target}`:
  `kinds` has one row per kind with `label`, `groups`, `editor`
  (`tag_data_panel`, `scenario`, `modeling`, `textures`, `audition`,
  `hud`, `ui_screens`, `scripts`, `animation`), `preview` (`none`, `viewport`,
  `model_render`, `thumbnails`, `waveform`, `tool`, `reports`),
  `subject` (`none`, `level`, `placement`, `swatch`, `loop`, `play`),
  `classes` (`field`, `raw`, `shape`, `host`) and `missing`; `default`
  is the row a group without one gets (the field panel, no preview,
  `field` and `shape`); `groups` lists every group the registry or the
  open map has, each with `group`, `kind`, `default`, `editor`,
  `preview`, `subject` and `classes`; `target` is where the game view's
  changes go now (`off`, `own`, `attached`, `attached_edit`). With
  `group` (up to four characters, as `tag.list` writes it) the reply is
  that group's line alone; a group no row names gets the default. It
  needs no open map.
- **Subject.** `tag.open {tag, bay?, pad?, yaw?, tab?, view?}` opens the tag in the editor its kind
  gets (as `shell.open` does) and makes it the subject
  ([live-editors.md](../live-editors.md), "The subject"). On the content
  stage `bay` (`flat`, `day`, `dark`: the lighting), `pad` (0 the subject
  pad, 1 to 8 the numbered row) and `yaw` (degrees from +x, default facing
  the player's spawn) say where it stands; a bay or pad the layout lacks
  is `INVALID_PARAMS`, and an object already standing is taken off and
  made again where asked. A `tag.open` without them clears the choice
  ([content-stage.md](../content-stage.md), "Looking at one object"). `tab` opens the
  page on one of its tabs and `view` on a view of its kind tab, as
  `tag.view` takes them; without them the page opens where its last visit
  left it, else on its kind tab. It returns `tag`, `group`, `name`,
  `kind`, `editor`, `preview`, `front`, `tab`, `view` (the tab shown) and
  `subject`,
  the place the subject has in the scene Studio's play last saw:
  `{rule, show, scene, at, yaw, note}`. `scene` is `level` (an own game
  runs the open level; `at` is the viewport camera's focus), `stage` (the
  own game runs the content stage; `at` is its flat bay's subject pad and
  `yaw` faces the spawn) or `nowhere`; `show` is `object`, `swatch`,
  `loop`, `play` or `nothing`; `note` says what is missing. The own game
  stands an object subject at its next frame and plays a sound subject.
  `tag.subject` reads what the own game holds: `own`, `tag`, `place`,
  `object` (the standing object's id), `owed` (`respawn`, `retrigger`:
  follow-ups waiting for the write's batch), `unread` (fields written
  that no definition says when the game reads), `refusal` (why no object
  stands), `failure` (the last call the game refused), `busy` (the call
  in flight) and `calls` (the spawns, deletes, respawns and retriggers
  made). With no own game `own` is false and the rest is the registry's.
- **References.** `tag.refs {tag, limit?}` lists direct links in the
  open map, including in-memory tag edits and current scenario-owned
  reference fields. Each result has `to` (the target ID),
  `via` (the field path or scanned tag offset),
  and `found` (`"field"` or `"scan"`), alongside `path`, `id`, `group`,
  `name` and `missing` when the target is absent. The aligned scan covers
  a group without a layout and supplements the scenario's structural
  schema. Tags whose payload lives in a separate BSP region use the
  source schema. `tag.follow` accepts a result's offset path
  (`"0x98[0].0x0"`), `via`, or its position in the list. The list has
  a default limit of 500.
- **Tag chains.** `tag.chain {"block":"weapons","index":0}` follows a
  placement's palette or item reference in the open map.
  `tag.chain {"tag":"weap","depth":2}` starts at a tag in the document
  shown by the Tags tool. Both read current tag edits. `depth` counts
  references below the root (default 3, maximum 8). The response is
  `{root, truncated}`, with a null root for a placement without a tag.
  Each node has `tag` (ID), `group`, `name`, `via` (the field path),
  `label` (a named shortcut, or null), `where` (`here` or `shared`),
  `cache` (the shared cache name, or null), `variant` (model variant
  name or ID, if known), `cycle`, `uses` (the placements and tags that
  use it, as `tag.uses` counts them) and `children`. A missing target
  keeps its ID and path with null tag metadata. Cycles stop the current
  branch.
  `truncated` means a traversal limit beyond the requested depth cuts
  the result short. Live handles belong to the [click-to-edit design](../click-to-edit.md).
- **Where a tag is used.** `tag.uses {tag, highlight?}` answers from the
  reverse reference index of the open map's tags, cached in the document
  (a reference edit rebuilds it): `{tags, placements, objects}`. `tags`
  are the tags that refer to it, transitively, so the object tags whose
  chains run through it are named, in the map's tag order, each with
  `via`, the field path one step closer to it (the scenario's own
  references are not a tag's; they are the placements'). `placements`
  are the placements whose palette entry reaches it, in block-name order
  then index. `objects`, the live objects whose definition reaches it,
  is empty until a game is paired (the click-to-edit design, C5).
  `highlight: true` outlines the placements in the viewport (a square on
  the ground each) until the next highlight or selection;
  `highlight: false` clears them. `tag.chain`'s nodes carry the count as
  `uses: {placements, tags}`.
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
- **Disc catalogue.** `disc.search` applies a fuzzy query and grouping to the
  Disc browser. `disc.values` searches the decoded fields of all source maps.
  Both return map-qualified tags for `disc.open`. `disc.references` returns
  incoming and outgoing links. `disc.unreferenced` scans for tags without
  known incoming links. `disc.favourite` pins or unpins a tag, and
  `disc.saved` lists favourites and recent visits. [Tag browsing](../editor-tags.md)
- **Other maps and tag bundles.** `tag.browse {"map": "shared"}` shows
  another map of the source in the Tags tool (`shared`,
  `single_player_shared`, `mainmenu`, any level); `tag.browse {}` goes
  back to the open map. `tag.list`, `tag.read`, `tag.set`, `tag.reset`,
  `tag.block.*`, `tag.reference {clear}`, `tag.changes`, `tag.save`,
  `tag.resources` and `tag.export` then work on the browsed map: its
  edits are a draft of its own, and `doc.save` (File > Save) files them
  in the edit target (else `scratch`) as patches over that map alone,
  never into its file ([editor-tags.md](../editor-tags.md#browsing-other-maps-and-where-tags-live));
  `tag.tree`, `tag.refs` and `tag.read {"raw": true}` use the open map.
  `tag.list` searches the inspected map (`query`: words each in
  `group:name`; `path`: a folder) and marks each tag with `elsewhere`
  (the shared cache that has the data of a tag with none here) and, with
  `homes`, its raw pointers counted by file. `tag.resources` lists the
  data references and raw pointers, and a bitmap's images or a sound's
  permutations. `tag.export` writes a tag bundle (`.h2tag`,
  [editor.md](../editor.md#tag-bundles)) to `out`, else under
  `<data>/tag-bundles/`, refused in a Git checkout; `tag.import`
  replaces the open map's tags with a bundle's as one undo step of the
  `tags` document. It does not add tags: one the map lacks refuses the
  import unless `skip_missing`.
- **Sounds.** `sound.read` lists a `snd!` tag of the map the Tags tool
  shows: its header (`flags`, `class`, `class_name`, and `fields`: the
  playback row's `gain_db`, `gain_range_db`, `pitch_cents` and `distance`,
  null when the gestalt has none), every pitch range with its permutations
  (`encoded_bytes`, `chunks`, `gain_db`, `skip_fraction`), and for the permutation asked for (range 0,
  permutation 0 by default) its decoded `channels`, `rate`, `frames`,
  `duration_ms` and `bins` waveform columns of `[low, high]` 16-bit
  peaks, and its `mouth` curve. A permutation that cannot be decoded
  gives `refusal` in place of those (a codec stream without the game's
  executable says `This sound needs the game's executable to decode.`)
  or `error` (a bad length, a missing resource file); `mouth` is given
  either way, because the curve needs no executable. It also gives
  `playback`: whether something plays, which, `position_ms` and the
  `output`. `sound.play` plays a permutation from `from_ms` through the
  host's default audio output, opened on the first call, and returns at
  once; a refusal is `REFUSED`, no device or an unreadable resource
  `FAILED`. With `loop` (true, or `[start_ms, end_ms]`) it repeats the
  permutation or that part until stopped; with `replacement` it plays the
  last `sound.replace` of the permutation. With `package` and `source`
  instead of `tag`, it renders and plays the package WAV's current edit
  list; `permutation` selects an additional permutation and `loop: true`
  repeats it. A `sound.edit` or `sound.permutation` change refreshes an
  active draft loop from the beginning; a one-shot stops. Playback starts
  only on an explicit play call. `sound.stop` stops it. Audio already
  queued at the device can remain audible for under 60 ms.
  `sound.replace` puts a WAV or FLAC `file` (from `start_ms` to `end_ms`)
  in a permutation's place as a package patch (`package`, else the write
  target, else `scratch`): each permutation's WAV, a sidecar with
  `replace: true`, and a `raw` patch of the tag, which the package build
  writes over the sound in place as Xbox ADPCM. It answers `package`,
  `patch`, `files`, `permutations`, `duration_ms` and `mouth_ticks` (the
  new curve of a voiced permutation). A sound of more than one pitch range,
  or one whose other permutations do not decode here, is `REFUSED` by
  name (rich-editors.md, "Replace a permutation"). `sound.mouth` reads one permutation's
  mouth curve from the sound's extra-info resource in the map's `ugh!`:
  `{ticks, curve}` with one aperture value, 0 to 1, per 30 Hz tick, or
  `curve: null` for an unvoiced permutation (the sound has no extra
  info, its descriptor index is negative, or the mouth entry is
  zero-length). With `curve` (one value 0 to 1 per tick, exactly the
  stored count), `from_sound` (`{gain?, smoothing?}`: the curve of the
  sound's own loudness), `revert` or `undo` (the last redraw of the shown
  map; no `tag` needed; the reply's `undone` names it or is null)
  `sound.mouth` redraws the curve in place: one undo step, shown by every
  read at once (`edited` is true while it differs from the file), saved
  with the map as a patch of those bytes in the raw data, the checksum
  aside. `written` is `{ticks, changed, edited}`. It is `REFUSED`, by
  name, for a sound whose data is in a shared cache, a permutation that
  is a split chain, an unvoiced one, a curve of another length and a
  browsed map; `INVALID_PARAMS` for a value outside 0 to 1 or more than
  one of `curve`, `from_sound` and `revert`. The window's Sound window
  draws the same curve under the waveform, draws with a drag on it and
  calls the same `App::sound_*` methods. `sound.face`
  is the face preview: the weight the curve gives `at_ms` into a
  permutation (the byte of that 30 Hz tick over 255, 0 past the end;
  the playhead by default while that permutation plays), or a `weight`
  given in place of the sound, and with `on` (an object, a biped) the
  object posed with its graph's `talk` overlay at that weight over its
  `idle`, answered as `anim.pose` answers and drawn to a PNG outside
  Git. `overlay` names another of the graph's animations in place of
  `talk`; a graph with no `talk` at `combat:any:any` or `any:any:any`
  is `REFUSED` by name. The
  executable comes from the source: the disc's `default.xbe`, or the one
  beside a loose map or folder (`H2_XBE` names another).
- **Lipsync.** `lipsync.read` gives a voiced permutation's mouth curve as
  `keys` (`[{tick, value}]`: the fewest points whose lines redraw it
  within `tolerance`, default 0.02), the `shapes` each tick draws as
  (`closed`, `narrow`, `mid`, `open`), `ticks`, `hz` (30) and `edited`.
  `lipsync.set` redraws the curve from `keys` (the whole list) or one of
  `add` `{tick, value}`, `remove` (an index) and `move`
  `{index, tick, value}`; the write is `sound.mouth`'s, with its undo step
  and refusals, and the reply adds `written`. `lipsync.auto` draws the
  curve from audio with our own method: the permutation's (default), a
  WAV or FLAC `file`, or a said `line` of the Voices batch. It takes
  `gain`, `smoothing` and `phonemes` (default true; under 8 kHz, energy
  alone), and adds `method` (`phonemes` or `energy`) and the ticks per
  class (`silence`, `vowel`, `fricative`, `closure`). An unvoiced
  permutation is `REFUSED`; more than one edit, or a key outside 0 to 1,
  is `INVALID_PARAMS`. `lipsync.read` and `lipsync.set` take `actor` (a
  biped whose face the Sound window shows for the sound; null or `""`
  goes back to the default) and answer `actor` `{tag, source}`, source
  `chosen`, `dialogue` (a `udlg` naming the sound that the biped's
  `dialogue_variants` name) or `path` (its name in the sound's path);
  `lipsync.read` lists `actors` (bipeds, and characters whose `unit` is
  one); `lipsync.set` with `actor` alone only chooses.
  `lipsync.face` writes the actor's head close up to a PNG outside Git:
  the mouth at the weight the curve gives at `tick` (or `at_ms`, default
  the playhead), or at a `weight` in place of the sound; `actor` (else the
  sound's), `overlay` (in place of `talk`), `yaw` and `pitch` (degrees,
  0 0 by default), `zoom`, `size` (default 1080 by 1080, drawn at twice that
  and filtered down), `cpu` (grey on the CPU), `out`. It answers `png`,
  `width`, `height`, `drawn`, `renderer` (`gpu` or `cpu`), `covered`,
  `actor`, `weight`, `tick`, `ticks`, `byte`, `voiced`, `drive`
  `{kind: talk|overlay|jaw|none, what, schematic}`, `base`, `framing`
  `{by: head_vertices|head_node|top, node}` and `notes`. The mouth moves
  over the rest pose. A separate hat or helmet is hidden when the selected
  head has its own geometry. A missing actor or a sound with no mouth
  ticks returns `REFUSED`. Combining `tag` with `weight`, a weight outside 0 to 1 or a zoom of 0
  or less is `INVALID_PARAMS`.
- **Music.** `lsnd.read` gives an `lsnd` tag as the Music window draws
  it: its `tracks`, each with its flags (and `flag_names`), gain, fades,
  alternate crossfade, `muted` and `soloed`, and its seven `pieces` in
  the engine's segment order. Each piece has its `sound`, `length_ms`
  and `source`: `decoded`, `swap`, or `schematic` with `why` (timed by
  `max_play_time`, silent in a play). The reply also has `details`, the
  `plan` and `spans`: every sound the engine would start under the plan,
  with `track`, `piece`, `start_ms`, `length_ms`, `overlay` and `fade`
  `[at_ms, over_ms]`. `alternate_at_ms` and `stop_at_ms` (default 30000,
  at most 180000) set the plan for the read. `lsnd.set` changes a
  track's `field` (`flags`, `gain`, `fade_in`, `fade_out`,
  `alternate_crossfade`, `alternate_fade_out`, or a piece set to a `snd!`
  path or null) as a tag write with an undo step. It also takes the
  remix: `swap` `{track, piece, file, start_ms?, end_ms?, crossfade_ms?,
  snap?}`, `unswap` `{track, piece}`, `mute` and `solo` (one boolean per
  track) and `plan`, and answers as `lsnd.read`. `lsnd.play` mixes the
  plan as the engine sequences it and plays it, answering `output`,
  `rate`, `length_ms`, `sounds` and the `silent` pieces. `lsnd.save`
  writes the remix to a package: `raw` patches of the swapped pieces'
  sounds and `set` patches of the changed fields (rich-editors.md,
  "Music: looping sounds").
- **Placements.** `scenario.set` takes a number, `[x, y, z]`, or for a tag
  reference `{"id": "0x..."}` (or `null` for none). The scenario checks it
  first: read-only fields, integer ranges, finite floats, palette indices,
  tag groups. `scenario.add` and `.duplicate` are refused where the block

## Where the owner looks

`view.aim` (`api/aim.rs`) reads where the viewport looks, changing
nothing: what "here" means when the owner asks the [Chat](../studio-chat.md)
to place something.

| Field | What it is |
|---|---|
| `map` | The open level |
| `camera` | `eye`, the unit `forward` it looks along, `heading` (degrees round +z from +x), `pitch` (degrees, positive looking down), and `view.camera`'s `yaw`, `distance` and `target` |
| `aim` | `point` and `normal` where the ray through the view's centre meets the level (`on: surface`); with none, the ground under the orbit target (`ground`); with none, the target (`target`). `distance` from the eye |
| `selection` | `count`, and `items`: the first 16 selected placements with `block`, `index`, `label` and `position` |

## Finding content by name

`tag.search {query, game?, type?, placeable?, limit?}`
(`api/tag_search.rs`) finds tags by plain words across every game
Studio holds: the open level's tags, every mounted map's (the Disc
index), the tags tree and the converted Halo 1 and Halo 3 levels, whose
tags sit under `halo1\` and `halo3\` (`app/cross_game.rs`, `Converted`,
read from each game's `index`, `levels/` and `errors.txt` in the tags
tree, [asset-store.md](../../../games/h1/asset-store.md)).

| Word | Read as |
|---|---|
| `halo 1`, `h1`, `ce`, `halo 2`, `h2`, `halo 3`, `h3` | The game (`game` says the same) |
| biped, weapon, gun, vehicle, scenery, equipment, powerup, machine, device, sound, bitmap, texture, shader, model, effect (and plurals) | The group (`type` says the same, or names a group: `bipd`) |
| Numbers, and place, put, add, some, around, here and the like | Nothing |
| Any other | A term: each must match the tag's last path part, a whole part of its path or any of it, best in that order; a plural matches its singular |

Hits rank by their terms, then objects (bipeds, weapons, vehicles,
scenery, equipment, machines) above models, bitmaps and sounds, then a
tag the open level places now, then the shorter path. Each hit is
`{tag, group, path, name, game, maps, map_count, here, palette,
availability, reason, provenance, score}`:
`tag` is `tag:<group>:<path>`, what `place.scatter`'s `item.tag`,
`drop.apply` and `doc.open` take; `here` says the open level holds it;
`palette` is `{block, index}`, the palette entry that places it
(`App::palette_slot`), or null when this level cannot place it yet.
`placeable` keeps only hits with a palette. `limit` defaults to 10, at
most 50. A source that cannot be read (no tags tree) is a line in
`problems`, not a refusal. A query naming Halo 1 or Halo 3 reads only
the open level's tags and the converted stores, not the Halo 2 manifests
or mounted maps, so their problems are not listed.

A converted level is in `maps` as the game and stem (`halo3_guardian`),
and `provenance` lists the converted levels holding the tag as `{game,
map, source, variant, converter}`. `availability` and its `reason` say
whether the tag can be used:

| `availability` | Means |
|---|---|
| `in_scenario` | The open level holds it |
| `available` | An extracted Halo 2 map holds it as main content; `tag.take`'s preflight counts what it brings |
| `check_required` | A converted level holds it cleanly; `tag.take`'s preflight checks it against the map, and its write takes it ([Taking from a converted map](#taking-from-a-converted-map)) |
| `blocked` | The reason: the converter's named error or refusal for that level, a level with no entry, only variants in the extracted maps, or not in the extracted tree |

The window's pickers read the same list (`App::cross_search`). Tests:
`api::tag_search::tests`, `app::cross_game::tests`.

## Taking from a converted map

`tag.take {tag, from?, maps?, preflight?, label?}` takes a `halo1\` or
`halo3\` tag from the converted level that holds it as it takes any tag:
the same preview, the same write, one patch
([tag-workspace.md](../../../tools/workspace/tag-workspace.md#taking-from-a-converted-level)).
`from` is the level's map name (`halo3_guardian`) or its stem
(`guardian`); with none, a Halo 2 map that holds the tag as main content,
else the converted level that holds it cleanly. The patch's `from` is the
map name. The reply is the take's preview with `donor`: `{game, map,
map_name, source, variant, converter, copy, sandbox, revision, label}`,
where `copy` is the variant the level reads (null for the main file) and
`label` is the patch's label unless `label` is given.

The closure is the level's own copies over the tags each destination
holds. Each of these blocks the write, named: a conversion error or
refusal of the tag, or of a tag the closure adds (the store's
`errors.txt`), a converted key the destination holds at another copy, and
a variant file that is not there. A Halo 2 tag the destination keeps where
the level reads its own variant, and a level converted for another
sandbox, are `notes` of the closure.

A converted level is never a destination: `maps` naming one lacks the
tag. A write after the converted store's revision moved is refused (count
again). `ok` says the take can be written, not that the tag behaves or
looks as in its game: check it on a game.

Code: `app/patch_store/bring.rs`, `app/cross_game.rs`
(`Converted::donors`, `clean_donor`, `closure_problems`, `Donation`),
`workspace::donor`. Tests: `api::tests::bring_tests`. The edit strip's
**Bring into** takes the same path.

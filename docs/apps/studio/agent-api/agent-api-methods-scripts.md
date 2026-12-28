# The editor's agent API: scripts and game types

Status: Built. Code: `crates/apps/studio/src/api`, `crates/apps/studio-proto/src`. Tests: in-source unit tests.
Switch: `H2_STUDIO` (the socket path).

[Method index](agent-api-methods.md).

| Namespace | Methods |
|---|---|
| `playlist` | `list`, `get`, `set`, `entry`, `entry_variant`, `live.open`, `live.changes`, `live.publish`, `live.restore`: [Playlists](#playlists) |
| `script` | `list {filter?}`, `source {name?}`, `text {name?}`, `replace {name?, start, end, source, was?}`, `at {name?, line, col}`, `follow {name?, link}`, `uses {kind, name}`, `builtins {filter?, unnamed?}`, `doc {path}` ([rich-editors.md](../rich-editors.md#scripts)) |
| `recording` | `list`, `read {name, limit?, offset?}`: the open map's recorded animations and each stream, typed ([rich-editors.md](../rich-editors.md#recordings)) |
| `rules` | `open {path? \| starter? \| source?, discard?}`, `get {text?}`, `set {source, start?, end?, was?, line?}`, `save {path?, reload?}`, `format`, `reload {mode?}`, `options`, `option.set {name, value}`, `setting.set {name, value}`, `scenarios`, `scenarios.run {name?}`, `scenarios.keep {name?, seed?}`, `at {line, col}`, `rename {line, col, name}`, `fix {line, col, fix?}`: the Game types screen's script ([game-types.md](../design/game-types.md)) |

## Playlists

A Live admin's: each is `REFUSED` with
`data: {scope: "live", why: "not_admin", method}` unless the signed-in
Live account is one of Live's admins (`live.status` `admin`;
[Live account](agent-api.md#live-account)). A playlist is 0 to 15, an entry
counts from 0, and each call is one undo step an edit. The page is
[Playlists](../design/playlists.md).

| Method | Params | What it does |
|---|---|---|
| `playlist.list` | `{}` | the 16 `playlists`, and what one can be given: `templates` (kinds), `maps`, `game_types` (`usable: false` for one the game would reject) and `presets`; `errors` is what Save and Live would refuse |
| `playlist.get` | `{playlist}` | its text, `players` (`{teams, fewest, most, words}`, null for an unused slot), and its entries with their `level`, `weight`, `chance`, `variant` and `map_variant` |
| `playlist.set` | `{playlist, title?, description?, players?, template?}` | any of these in one call. A title holds 15 UTF-8 bytes and a description 127: longer is `REFUSED` with the text it would fit as |
| | `{playlist, preset}` | fills it from an old Halo 2 playlist |
| | `{playlist, clear: true}`, `{playlist, restore: true}` | takes it off when the file is saved; takes that back before Save |
| `playlist.entry` | `{playlist, op, entry?, to?, weight?, map?, map_variant?}` | `op` is `show` (focus this playlist without changing it), `add`, `duplicate`, `remove`, `move`, `weight` (1 to 1000), `map` (a map id, a name or a file) or `map_variant` (an asset of `forge.variant.list`, or the id `get` answers; none for the map plain) |
| `playlist.entry_variant` | `{playlist, entry, variant}` or `{playlist, entry, script}` | the game type: one of `game_types`, or a rules script's record (`open`, or a starter's name) |
| `playlist.live.open` | `{}` | opens what Live serves; `REFUSED` over unsaved playlists |
| `playlist.live.changes` | `{}` | reads what Live serves and says what the open ones would change, a sentence each; `seen` names what was read. It sends nothing |
| `playlist.live.publish` | `{seen}` | serves the open ones. `REFUSED` when `seen` is not what `changes` answered last, when Live has others by now, and for every entry of `errors` |
| `playlist.live.restore` | `{}` | serves the ones the last publish from this computer replaced |

`playlist.set` and `playlist.entry` are refused whole: when one part would
not take, nothing changes. A change of `players` carries the start waits
and the party sizes with it, without which the game starts no match of that
size. Halo 2 has no voting: it draws an entry at random by weight, so
`chance` is the entry's weight over the sum. `playlist.live.publish` and
`playlist.live.restore` are the owner's: the assistant never has them.

## Edit source in Studio

| | Level script or global | Game type script |
|---|---|---|
| Read live text and problems | `script.text {name?}` | `rules.get {text: true}` |
| Replace a range | `script.replace {name?, start, end, source, was?}` | `rules.set {start, end, source, was?}` |
| Read problems and completions at a place | `script.at {name?, line, col, source?, jump?}` | `rules.at {line, col, jump?}` |

For level scripts, omit `name` to use the definition shown in Scripts.
`script.text` returns the draft's `text`, `name`, `item` (`script` or
`global`), `dirty` when the text differs from the level, and `conflict`
when the level's definition also changed since the draft started.
`script.replace` selects the edited definition and returns `name`, `item`,
`dirty` and `changed`. Use the Scripts page's Save to compile the draft
into the open level.

A range uses zero-based UTF-8 byte offsets, with an exclusive `end`.
Use equal offsets to insert and empty `source` to delete. Each changed
range is one step in the editor's undo history. Replacing a range with its
current text adds no step.

An optional `was` compares the exact text at the range before editing. A mismatch
returns `REFUSED`, and an invalid or split byte boundary returns
`INVALID_PARAMS`.

The two `at` calls take one-based `line` and UTF-16 `col`. Both answer
`hover` (Markdown), `signature`, `completions` (each with `label` and
`detail`) and `problems` touching the caret. Each problem has `line`,
`col`, `span` (the UTF-8 byte range), `severity` and `message`. Rules
problems also have `code`.

When the token names a level entry, `map_name` gives its name, kind, detail
and target. Typed level completions carry the same field. `jump: true`
opens that target. Rules can also jump to a local declaration.

`script.at` accepts a `source` override for inspecting an edited definition
before it is applied to the draft.

## Notes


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
  `script.builtins` gives each builtin's `name` and `from` (`map`, `disc`,
  `host`, `halo1`, `doc`, `code` or `null`:
  [haloscript.md](../../../formats/hs/haloscript.md#where-a-name-comes-from)),
  the `map` whose scripts name it when that is another one, the `group` it is
  for, its `label` (the name or `#builtin:<index>`) and its
  call form; `reading` says how far the disc's other maps are read for names,
  or why they were not. `script.doc {path}` names builtins from the user's script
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
  nothing into the map ([external-editors.md, "Level
  scripts"](../external-editors.md#level-scripts)).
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
  `script.undo {redo?}` takes back (or redoes) the last step of the
  scripts, an applied compile, a rename or a Replace all:
  `{changed, free_nodes, depth}`. It is `REFUSED`, naming the script, when a
  text the step wrote in changed after it.
  `script.replace_all {find, with, case?, whole?}` puts `with` in every
  place `find` stands in the scripts as they are being written, one step
  over all of them, and answers `{places, scripts}`. `script.rename {name?,
  to, apply?}` gives a script or a global another name in the level's
  tables and in the drafts, one step, and answers `{name, item, applied,
  uses, scripts, level: {squads, orders, triggers}}`; without `apply`
  nothing changes. `level` counts what of the level names the script and
  takes the new name in the same step. `script.undo` takes it back.
  `script.eval {expression, type?}` sends an expression to the paired
  game's `hs.eval` ([runtime/agent-api.md](../../../extensions/agent/agent-api-input.md#hseval))
  and returns `{ok: true, type, type_index, value, bits}`. Problems in the
  text are an answer, as in `script.compile`: `{ok: false, errors: [{line,
  column, code, text}], error}`, counted in the expression; so is the
  evaluator's refusal, `{ok: false, error}`. `REFUSED` without a paired
  game, with the game paused (the call answers on its next tick) or with a
  game that does not list `hs.eval`. The Scripts tab's expression box sends
  the same call.
  `script.swap {source?, threads?, run_finished?}` puts a script into
  Studio's own running level without loading it, through the game's
  `hs.swap` ([agent-api-input.md](../../../extensions/agent/agent-api-input.md#hsswap)).
  The text (default: the one being edited) is compiled here first with the
  level's names; problems are an answer, `{ok: false, errors}`. It answers
  `{ok: true, queued: true}`, and `script.live`'s `went` has the game's
  answer or its reason for refusing. `REFUSED` with no running test of the
  level. `script.live {when?, threads?}` reads or sets when a script goes in
  by itself (`asked`, `on_save`, `as_typed`) and what a running one does with
  its new text (`start_again`, `finish`).
  `script.run {name?}` starts a script from its top in that level as it is
  typed, finished or not. `script.stops {name?, line?}` lists the stops of a
  script, by line within its own text, and with `line` sets or takes off the
  one there; `held` says which scripts a stop holds and where. `script.step
  {how}` lets a held one go `on`, `over`, `in` or `out`. Run and step are
  `REFUSED` with no running test and with nothing held.
- **Game type scripts.** `rules.*` drive the one script the Game types
  screen shows (`app/rules_edit.rs`). Each answers its state:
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
  someone is typing in it. `rules.set {source}` supplies the whole text.
  With `{line, was, source}`, only the given one-based line changes.
  Its trimmed text must equal `was`. The replacement keeps indentation
  and the line ending, and the cursor goes to that line.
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
  `rules.live {on_save?, as_typed?, mode?}` reads or sets how the script goes
  into the match by itself. Its answer has what the last update `did` and
  `why`, `runs` (the match has this script or an earlier text of it),
  `waits` (why what is typed is not in yet) and `lit`: the lines the match's
  handlers left off at in the last ten seconds, while it has this very text.
  `lines` is what the match did with each line of that text: `line`, `ran`,
  the `value` of a `let` or a loop, and what the line `did` in the game.
  `sides` is the score: a row a team, or a row a player without teams.
  While it runs, `rules.option.set` changes the option in the match at once.
  `rules.get`'s `game` is what the game says of the script it plays:
  `state`, its own `rules.state` as it last answered, and `why` when it
  could not. Each `rules.get` has Studio ask the game again, at most once
  a second, so read it a moment after a reload.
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
  one. It answers `ok` (no script error, and all the scenario's `expect`
  asks for), `misses` (each `words` and the script's `line`), `result`
  (how the run ended),
  `text` (the printout), `ticks`, `calls` and `label`; a script that
  does not build is `REFUSED`. The VS Code and Zed commands call these
  ([rules-editors.md, "Commands that talk to Studio"](../../../formats/rules/rules-editors.md#commands-that-talk-to-studio)).
- **What a game type script holds.** `rules.options {}` answers its
  `options` (`name`, `label`, `about`, `holds`: number, time, switch or
  choice, `default`, `words`, `unit`, `lo`, `hi`, a choice's `names`) and
  `light`, the three settings of the match's light: `time_of_day`,
  `day_night` and `day_length`, `value` null while the script leaves one to
  the map. `rules.option.set {name, value}` changes what an option starts
  at, and `rules.setting.set {name, value}` a line of the `settings` block
  (null takes it out): each rewrites one value of the text, answers as
  `rules.options` does, and is a step Undo takes back. A value out of range
  or a script that does not compile is `REFUSED`. `rules.scenarios {}`
  lists the script's scenarios (a built-in's own, and `scenarios/<script
  name>_*.json` beside its file) with each one's last `run`: `passed`,
  `expects`, `misses`, `refused`, `ended`, and `current` (false once the
  text changed). `rules.scenarios.run {name?}` runs one or all and opens Scenarios. A recognised award miss selects its score call.
  `rules.scenarios.keep {name?, seed?}` plays a generated match and keeps
  it as a scenario that expects what it came to.
- **A place in the script.** `rules.at {line, col}` also answers
  `declared`, `uses` and the `fixes`' titles.
  `rules.rename {line, col, name}` renames the name there everywhere;
  `rules.fix {line, col, fix?}` makes fix number `fix`, the first by
  default.
- **A handler as steps.** `rules.steps {line?, col?}` reads the handler or
  function there, or at the cursor: `{name, handlers, steps, gaps}`. A step
  has `step` (its number, from 0), `verb`, `says`, `depth`, `line` and its
  `places`, each with `place`, `text`, `kind` and, when nothing is picked,
  what it `asks`. `rules.step {do, step, ...}` changes one, as one step of
  the script's undo, and answers the steps as they are after: `set` with
  `place` and `value`, `add` with `kind` (`score`, `hud`, `call`, `set`,
  `if`, `players`) and `inside?`, or `remove`. What starts a handler is not
  taken out (`REFUSED`).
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

# The editor's agent API: scripts and game types

Status: Built. Code: `crates/apps/studio/src/api`, `crates/apps/studio-proto/src`. Tests: in-source unit tests.
Switch: `H2_STUDIO` (the socket path).

[Method index](agent-api-methods.md).

| Namespace | Methods |
|---|---|
| `playlist` | A Live admin's: each is `REFUSED` with `data: {scope: "live", why: "not_admin", method}` unless the signed-in Live account is one of Live's admins (`live.status` `admin`; [Live account](agent-api.md#live-account)). `list` (with `unused` per playlist and the `templates`), `get {playlist}`, `set {playlist, title, description, template, clear, restore}` (a title or description past the file's room in UTF-8 bytes, 15 and 127, is `REFUSED` whole with the text it would fit as, never cut short; `template`: make the slot a playlist of that kind, or give a playlist another kind; `clear: true`: make it unused when the file is saved; `restore: true`: take back a clear before Save, the playlist as it was; [live-matchmaking.md §6.10](../../../live/live-hle/live-matchmaking.md)), `entry {playlist, op, entry, to, weight, map_variant}` (`op` `map_variant` has the entry play its map as a Forge map variant: an asset of `forge.variant.list`, or the map id `get` answers; without `map_variant`, the map plain; a variant of another map is refused by name), `entry_variant {playlist, entry, script}` (the entry takes the variant record of a rules script: `open` for the script in the script editor, or a starter's name) |
| `script` | `list {filter?}`, `source {name?}`, `follow {name?, link}`, `uses {kind, name}`, `builtins {filter?, unnamed?}`, `doc {path}` ([rich-editors.md](../rich-editors.md#scripts)) |
| `recording` | `list`, `read {name, limit?, offset?}`: the open map's recorded animations and each stream, typed ([rich-editors.md](../rich-editors.md#recordings)) |
| `rules` | `open {path? \| starter? \| source?, discard?}`, `get {text?}`, `set {source}`, `save {path?, reload?}`, `format`, `reload {mode?}`, `options`, `option.set {name, value}`, `setting.set {name, value}`, `scenarios`, `scenarios.run {name?}`, `scenarios.keep {name?, seed?}`, `at {line, col}`, `rename {line, col, name}`, `fix {line, col, fix?}`: the Game types screen's script ([game-types.md](../design/game-types.md)) |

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
  Zed"](../guide/editor-guide.md#scripts-in-vs-code-and-zed)).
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
  text changed). `rules.scenarios.run {name?}` runs one or all;
  `rules.scenarios.keep {name?, seed?}` plays a generated match and keeps
  it as a scenario that expects what it came to.
- **A place in the script.** `rules.at {line, col}`, both from 1, answers
  what the language server would: `hover` (markdown), `signature`,
  `completions`, `declared`, `uses` and the `fixes`' titles.
  `rules.rename {line, col, name}` renames the name there everywhere;
  `rules.fix {line, col, fix?}` makes fix number `fix`, the first by
  default.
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

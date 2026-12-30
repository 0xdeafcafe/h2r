# The editor's agent API: extension points

Status: Built. Code: `crates/apps/studio/src/api`, `crates/apps/studio-proto/src`. Tests: in-source unit tests.
Switch: `H2_STUDIO` (the socket path).

The tools that register providers behind the API: tags, strings, recordings, scripts, curves, colours, shaders, UI edits, HUDs, modeling, textures, AI ground, siege layouts, game setup (skulls, campaigns, Firefight and Siege), new maps, game type markers and block-out pieces. The index is [agent-api.md](agent-api.md).

## Extension points

`crates/apps/studio/src/api/seams.rs`. A tool implements `api::Provider`:

```rust
pub trait Provider {
    fn methods(&self) -> Vec<MethodDef>;
    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply>;
}
```

and adds one line to `seams::register`. A provider answers ahead of the
built-in methods and the planned stubs (`None` falls through to them); its
`methods()` replace the table's entries of the same name, so a planned
method lists as `ready` once its definition has `planned: None` (until
then it answers `NOT_YET` whatever its params). Params
reach it already checked against its shape. Its edits go through the
tool's own actions and `App::perform`, as the built-in namespaces do, so
the window and the API stay one path.

- **Tags (studio-tags, landed).** `api/tag_fields.rs` is the first
  provider: `tag.read` through `tag_api::read_tag`, `tag.set` through
  `tag_api::set_field`, `tag.block.*` through `tag_api::block`, applied as
  `Action::Tag` with `App::perform`; it returns `None` for the scenario
  tag's edits and for `tag.read {"raw": true}`. `api/tag_io.rs`
  (`TagIo`, after it) answers `tag.list` (replacing the built-in one),
  `tag.browse`, `tag.resources`, `tag.export` and `tag.import` through
  `Action::BrowseTags`, `Action::TagExport` and `Action::TagImport`.
  `api/tags.rs` registers `TagGraph` for `tag.tree`, `tag.refs` and
  `tag.kinds` (over `crates/tools/tag-document/src/kinds.rs`), `tag.open` and `tag.subject` (over
  `app/subject.rs` and `play/subject.rs`).
  The tree and `tag.follow` share the reference reader with `tag.refs`.
- **Strings (rich editors N1).** `api/strings.rs` registers `Strings` for
  `strings.list`, a read of `tags::Localization` over the open map's
  `unic` tags. It returns `{languages, tags, total, offset, limit,
  truncated, strings, problems}`. `languages` lists the nine codes (`en`,
  `ja`, `de`, `fr`, `es`, `it`, `ko`, `zh`, `pt`). `tags` has one row per
  `unic` tag, `{tag, name, counts}`, with the number of strings each
  language's span holds. `strings` has one row per string key of a tag,
  `{tag, tag_name, id, name, texts}`: `id` is the packed string ID in hex,
  `name` the identifier it resolves to (`null` when the map's name list
  has none), and `texts` maps a language code to the text in that
  language's span (a language without the key is absent). `tag` picks one
  `unic` tag (an ID or name; another group is refused), `language` shows
  one language's strings only, and `query` keeps the keys whose name, ID
  or shown text contains it, case-insensitively. `limit` (default 200,
  at most 5000) and `offset` page the rows; `truncated` says more follow.
  A span that falls outside its table is named in `problems` and its
  language is left out of that tag. A map with no readable locale tables
  answers with no rows and `unavailable` giving the reason. `map` names
  the map the listing read (the open scenario). The write
  target's overrides are laid over the rows: `package` names the write
  target, `texts` hold what the game will show, `overridden` lists the
  languages of a row that are the package's, and `originals` the map's own
  text of each. `shared` lists the other `unic` tags that hold the row's key
  in the languages shown, `[{tag, tag_name}]` (empty for a key one tag
  holds alone), whatever the query or page: `strings.set` changes it in
  each.
  `strings.set {id, language, text, package?, map?}` overrides one string of the
  open map in one language. A `map` (the listing's) that is not the open
  map is `REFUSED`: the row was another map's. It writes a line of `strings/<map>.yaml` in the
  package (the write target, `scratch` when none is chosen) as a `strings`
  item whose `maps` is that map (`workspace::strings`); the map's build lays
  it over the locale table, so the game shows it from the map's next load
  and the bar counts it among the changes that wait on a reload. `id` is
  the hex `strings.list` gives or a number; `text` is up to 255 UTF-16
  units (the game's UI buffer) and holds the game's icons as private-use
  characters (U+E000 to U+F8FF). Every row of the key in that language
  changes. A key the map lacks in that language is `REFUSED`, and a
  strings file that does not read is `REFUSED` and left as it is. It
  answers `{package, file, map, id, language, text, changed}`.
  A write is a step of the strings' history: `doc.undo {"doc": "strings"}`,
  or Undo with the Strings page in front, brings what was there before back
  as a draft, which `strings.draft.save` writes.
  `strings.reset {id, language, package?, map?}` takes the line out (the last
  one takes the file and the item) and answers `{..., removed}`; a string
  with no override is `removed: false`.
  Unsaved text is the app's, not the Strings page's (`app/string_drafts.rs`):
  a draft is keyed by map, language, string id and package, and no switch
  of map, language or package drops it. `strings.set {..., stage: true}`
  checks the text and the key as a write does, then only drafts it: nothing
  is written, and it answers `{..., staged: true, drafts}` (`drafts` is how
  many the app holds). Omit `id` when staging the string selected by
  `menus.set` in the open level and requested language. In the Screens view,
  `menus.set {query, string_index}` selects the result at that zero-based
  position in `strings.list` for the search and language. A write or a reset
  of the same key spends its draft.
  `strings.draft.list {map?, language?, id?, package?}` answers
  `{count, drafts: [{map, language, id, package, file, text}]}`.
  `strings.draft.save` and `strings.draft.discard` take the same filters, or
  `all: true` (a call with neither is `INVALID_PARAMS`). Save writes each
  draft to its own package as `strings.set` would (a text over 255 UTF-16
  units, which the Strings page drafts as it is typed, fails with the
  `strings.set` reason) and answers
  `{saved: [{..., changed}], failed: [{..., error}], remaining}`; a draft
  that did not write stays. Discard answers `{discarded, remaining}`. A
  draft typed on the Strings page is in the same store, so `strings.draft.list`
  reads it. Each call that drafts or discards is one undo step of that page. Quit, Restart and a map change hold for the drafts in Studio's
  one unsaved-edits list ([studio-flow.md](../studio-flow.md), "Unsaved
  edits at every exit"), and an action the API runs is refused over them
  unless it discards.
- **Recordings (rich editors K1).** `api/recordings.rs` registers
  `Recordings` for `recording.list` and `recording.read`, over
  `hs::recording` and `app/recordings.rs`; both are reads and need a
  map (`NO_DOCUMENT` without one). `recording.list` answers
  `{recordings}`, one row per element of the scenario's recorded
  animations: `name`, `ticks`, `version`, `control_version`,
  `stream_bytes`, `events` (the count, `null` when the stream does not
  read, with `problem` saying why and at which offset) and `played_by`
  (`[{name, item, count}]` of the scripts that name it, `null` when the
  scripts do not read, with `played_by_unavailable` giving the reason).
  An empty block answers `note: "This level has no recordings."`.
  `recording.read {name}` (case-insensitive) answers the stream as
  Halo 2's player reads it: `initial.fields` (the unit control state the
  stream starts from, by field) and `initial.trailer` (the twelve bytes
  copied as they are, hex), then `events`: `tick` (since the start),
  `at` (the header's offset in the stream), `delay`, `kind`, `name`,
  `fields` and `payload` (hex). `limit` (default 1000, at most 20000)
  and `offset` page the events and `truncated` says more follow;
  `walked_ticks` is the stream's own length, `ticks` the element's. A
  stream that does not read, or whose version is not 4, is `REFUSED`
  with the reason; an unknown name is `INVALID_PARAMS`.
  **Playing (rich editors K2).** `recording.play {name, unit?, mode?}`
  asks the paired game to play the recording on `unit` (`player.<n>`,
  default `player.0`; `mode` `play`, `delete` or `hover`) through the
  game's [`recording.play`](../../../extensions/agent/agent-api-input.md#recordingplay), on a
  connection of its own, and starts the path: the unit's position from
  each streamed tick (`play::recording_path`), which the Scene viewport
  draws. It is `REFUSED` with no pairing, a paused game, a game that
  does not list the method, or the game's own refusal (its reason in
  the message); an unknown name, a unit that is no `player.<n>` and a
  bad mode are `INVALID_PARAMS`. `recording.path {clear?, limit?}` reads
  the path (`recording`, `player`, `count`, the last `limit` `points`,
  `truncated`) and with `clear` drops it.
  `recording.check {name, unit?}` starts the game capturing the unit
  (`unit.capture.start`) and plays the recording on it as
  `recording.play` does; `{name, stop: true}` ends the capture and lines
  it up with the open map's stream (`app::recording_check::compare`),
  answering `matches`, `lead`, `compared` and each channel's `max` and
  `first_off` ([cinematics.md](../cinematics.md#checks-against-the-game)).
  **Writing (rich editors K3).** `recording.write {name, initial?,
  trailer?, events?}` edits one stream, all or nothing, as one undo
  step: `initial` sets unit control fields by the names `recording.read`
  gives (integers, or an array of reals), `trailer` the twelve bytes
  (hex), and `events` is a list applied in order of `{op: "set", index,
  delay?, payload?}` (move the event, the later ones keep their ticks,
  and/or replace its payload), `{op: "insert", index, kind, delay?,
  payload?|fields?}` (before event `index`, the end event included) and
  `{op: "remove", index}`; `fields` names a payload's values as
  `recording.read` does (`value`, or `a` and `b`). It answers `{name,
  ticks, stream_bytes, events, grows}`; `grows` says the stream is longer
  than the source's, which saves as an appended copy and needs **Allow
  growing full blocks** (`REFUSED` otherwise, as it is for a stream that
  does not read or is not version 4). An edit that does not fit (an event
  that is not there, a value past its width, the end event removed) is
  `INVALID_PARAMS` with the number of the failing edit. The result is an
  unsaved change of the map (`session.status`). `recording.remove {name}`
  answers `{removed, recordings}` and is `REFUSED` while a script plays
  the recording or a later one, and when the scripts do not read.
  `recording.undo {redo?}` answers `{changed}`, and is `REFUSED` when a
  script plays the recording it would take away or move.
- **Encounters.** `api/encounters.rs` registers `Encounters` for
  `encounters.list`, `select`, `edit`, `check` and `live`, over
  `app/encounters.rs` and `app/encounters_live.rs`
  ([encounters.md](../encounters.md), "Interfaces"). Every edit is
  `Action::Encounter` through the same commands as the Squad tool's
  panes, presses and handles, and one undo step of the map.
  `check` reads the cached findings of `App::encounter_findings`;
  `live` reads the paired game on its own thread, never the window's.
- **Creatures.** `api/creatures.rs` registers `Creatures` for
  `creature.list`, `kinds`, `select`, `edit` and `tool`, over
  `app/creatures.rs` ([creatures.md](../creatures.md), "Interfaces").
  Every edit is `CreatureAction` through the same command as the Creature
  tool's panes, presses and handles, and one undo step of the map.
- **Events.** `api/events.rs` registers `Events` for `events.list`,
  `select`, `edit` and `try`, over `app/events.rs`
  ([events.md](../events.md), "Interfaces"). The events are a block of the
  script `rules.get` answers with, so an edit shows in both. Every edit is
  one undo step of the map; `try` is `REFUSED` without a paired game.
- **Cinematics.** `api/cinematics.rs` registers `Cinematics` for
  `cinematic.list`, `read`, `play`, `stop`, `scrub`, `point.set` and
  `undo`, over `app/cinematics.rs`
  ([cinematics.md](../cinematics.md), "Interfaces"). `play`, `stop` and the
  live half of `point.set` call the paired game's methods of the same
  names on a connection of their own (`api::cinematics::game_call`) and
  are `REFUSED` without a paired, running game that lists them. A point
  edit is `Action::Cinematic` through the same commands as the panel and
  the viewport's gizmo, and an unsaved change of the map.
  The same provider answers `cine.read {name?, tick?}` (a cutscene as a
  set piece: shots, actors, lines and calls, `app/cinematics/set_piece.rs`)
  and `cine.set {name?, shot+ticks | add_shot | point | undo}`, whose shot
  edits are source edits compiled through `script.compile`'s path, or kept
  as the cutscene's draft, with why, where the recompile fails
  ([cinematics.md](../cinematics.md), "Set pieces").
- **Camera tracks.** `api/camera_track.rs` registers `CameraTracks` for
  `camera_track.read`, `.set`, `.new`, `.import`, `.check`, `.assign`,
  `.select`, `.scrub` and `.preview`, over `app/assets/camera_track.rs`
  ([camera-tracks.md](../camera-tracks.md), "Interfaces"). `set`, `select`
  and `scrub` are the editor's list, side view and World handles: one
  selection, one undo, one pitch. `preview` writes through `tune.plan` and
  `tune.apply` and is `REFUSED` without a paired game that takes edits.
- **Captures.** `api/films.rs` registers `Films` for
  `films.page`, `films.list`, `screenshots.list`, `film.open` and `film.control`, over
  `app/films.rs` ([films.md](../films.md), "Interfaces"). The lists read
  every data root that exists (or the one `root` names) and take `search`
  and `sort`; `films.page` reads and sets what the Captures page shows and
  has picked. `film.open {path, replace?}` starts the theater player as
  Studio's game session (`pair::Request::Film`) and requires the window or
  `--serve`. It refuses to stop a running Studio game unless `replace` is
  true. An external game must be disconnected first.

  `film.control {op}` takes `play`, `pause`, `seek {tick |
  seconds}`, `speed {speed}` (0.25 to 8), `step {ticks?}`, `camera {mode,
  player?, look?, movement?}`, `screenshot`, `state` and `close`, and
  answers with the player: phase, tick, length, speed, camera and, while a
  jump back restarts the film's game, `seeking {target, progress, line}`.
  `films.clips.list`, `.open`, `.add`, `.rename`, `.trim` and `.delete` read and
  edit Theater's saved clips (`<root>/films/theater-clips.json`), each
  found by its film and tick range. `.open` plays the film from the
  clip's in and pauses it at the out ([films.md](../films.md), "Clips").
- **Main menu.** `api/menu.rs` registers `Menu` for `menu.read`,
  `menu.set` and `menu.scene` over `app/ui_screens/menu.rs` and
  `scene.rs` ([main-menu.md](../main-menu.md), "Interfaces"): a retail
  screen of `mainmenu.map`, or an in-game one of the open level or
  `shared.map`, as elements, model scenes and background, an
  element's edits as the UI Screens tool's `Action::UiEdit` steps, and the
  menu's level and characters drawn into the picture. All are `REFUSED`
  without a disc image.
- **Scripts (rich editors H1).** `api/scripts.rs` registers `Scripts`
  for `script.*`, over `app/scripts.rs`'s `Loaded`; `script.source`,
  `script.follow` and `script.doc` are `Action::Script` through
  `App::perform`.
- **Curves (rich editors F1).** `api/curves.rs` registers `Curves` for
  `function.read`, `function.set`, `function.sample` and
  `function.colours`, over
  `tags::effects::function` (`Set`, `Function::set_values`,
  `Function::write_set`) and the curve editor's own helpers
  (`fields/curve.rs`); `function.set` is a `TagAction::Write` of the
  same length at the data's start through `App::perform`, or, for a
  type change, a `TagAction::ResizeData` (rich editors F2), one undo
  step, exactly as the dialog's drags and type picker write.
- **Colours (rich editors C1).** `api/colours.rs` registers `Colours`
  for `tag.colours`, over the field panel's rows (`fields::find`) and
  the field's helpers (`fields/colour.rs`); a colour's `tag.set`
  is `app::tag_api::set_field` with `fields::colour::from_json`, a
  `TagAction::Write` of the field's own length, as the picker writes.
  `api/colour_sets.rs` registers `colour.*` over `app::colours`
  ([colour.md](../design/colour.md#for-agents)).
- **Shaders (rich editors S1, S2).** `api/shader.rs` registers `Shader` for
  `shader.read`, `shader.set`, `shader.preview`, `shader.code`,
  `shader.override`, `shader.push` and `shader.revert` (S5; the link sends
  the queued push in `play::send_shader_overrides`), over
  `app/shader.rs` (the Material screen's read, on the shown map with the
  document's edits), `native_view::preview::material_at` (the preview clock),
  `native_view::animate` (the properties' values at a time) and
  `native_view::code::pass_code` (S4); `shader.set` is `tag.set` at the
  slot's path (`SlotKind::path`) through `tag_fields::perform`, one undo
  step.
- **Game type scripts.** `api/game_script.rs` registers `GameScript` for
  `rules.*`, over `App::rules` (`app/rules_edit.rs`), the state the
  window draws; `rules.reload` leaves the blob in its outbox and
  `play.rs` sends it on the game link.
- **UI screen edits.** `api/ui_edit.rs` registers `UiEdit` for the
  `ui.*` edit methods over `Action::UiEdit` (`app/ui_screens/edit.rs`),
  the same edits the canvas makes. Our screens' edits change their YAML
  docs and `ui.save` writes the sources named in the checkout’s UI package (text typed into
  the window's field and not entered, which `ui.edits` reports as `typed`, is made an edit
  first); a retail screen's
  are tag writes on the open `mainmenu` map, undone with it and saved by
  `doc.save`. Each edit answers with the widget and the checks' findings
  on the edited view; `ui.animate` writes a transition's filmstrip PNG
  (docs/extensions/game/ui-builder.md "Editing in the editor").
- **Retail tag edits.** `api/ui_retail.rs` registers `UiRetail` for
  `ui.hide {id}`, `ui.duplicate {id, rect?, grow?}`, `ui.set_string
  {id, string, shows?}`, `ui.set_skin {skin}` and `ui.set_image {id,
  image}` (a bitmap block's image index), over the same `Action::UiEdit`
  (`app/ui_screens/edit/retail_tag.rs`). They edit the retail screen
  `ui.pick {retail}` shows, in the open `mainmenu` map's tag document:
  `ui.hide` parks a text or bitmap block off screen, `ui.duplicate`
  appends a copy of a text, button or bitmap block to the end of its
  block and answers its id as `copy` (a `rect` of another size than a
  bitmap's image is refused, with nothing copied), and `ui.set_string` sets the
  string ID of the title, a text or a button to a string by name, added
  to the map when it has none. `shows` is the stand-in text the picture
  draws for a string the game's code answers at run time; it is the
  tool's and is not saved. `ui.set_skin` sets the list skin (an index
  into the shared UI globals' skins) of the shown screen's list in every
  pane that has one, which moves the list's scroll arrows. `grow: true` turns on Edit > Allow growing
  full blocks first, which a copy into a full block needs.
  `ui.apply_edits {file, art?}` makes a whole retail edit file
  (`content/ui/retail-edits/`) on the shown screen's pane 0 through the
  same actions, after putting the screen back to the loaded map: `ui.render`
  then draws the package's design. It draws the file's `shows` text for
  each string it names, sets the visible count with `set_list_rows`,
  moves the first list's vertical anchor with `set_list_y` and
  draws the PNG `art` gives for an appended image index
  (`app/ui_screens.rs` `show_image`); it needs the `mainmenu` map open.
  A screen of
  ours, a button to hide, and a widget with no string ID answer
  `REFUSED` with the owner. `ui.edits` lists the blocks added and edited
  (`retail_blocks`) and the stand-ins (`stand_ins`); `ui.revert` puts a
  block back as the loaded map has it and removes a copy
  (docs/extensions/game/ui-builder.md "Retail tag edits").
- **Retail edits as data.** `api/ui_export.rs` registers `UiExport` for
  `ui.export_edits {path, screen?}`: the open map's retail screen edits
  (the tag document's writes to each screen tag's panes and header, as
  loaded against as edited) written as retail edit files, one per edited
  pane, into the directory `path` (`boot::ui_kit::retail_edits::diff_pane`,
  `to_yaml`). It answers `{map, written: [{path, screen, pane, edits}],
  skipped}`; `skipped` names each change the format cannot hold. No map
  open is `NO_DOCUMENT`, and a `screen` the map lacks `INVALID_PARAMS`.
  The files are ours, so `path` may be the checkout's
  `content/ui/retail-edits/`. The game applies files named by
  `screen-edits` items in the UI package at boot
  (docs/extensions/game/ui-in-maps.md "Retail edits as data").
- **Setting rows.** `api/ui_setting.rs` registers `UiSetting` for
  `ui.setting.add {page, key, title, feed, options, help?, default?,
  number?, page_id?}`: it writes (or replaces the row `key` of)
  `content/ui/settings/<page>.yaml` in the checkout
  (`boot::ui_kit::inject::settings::SettingsDoc`) and lists the page as a
  `settings` item in `content/ui/package.toml`. A new page takes the next
  free `page_id` and a new row the next free setting number from 4096.
  It answers `{path, page, page_id, number, replaced, item_added}`. A
  number under 4096 or taken by another page, a default that is not an
  option, or no checkout is `REFUSED`; options that are not a list of
  `{value, label}` are `INVALID_PARAMS`
  (docs/extensions/game/adding-ui.md "Add a setting row").
  `ui.setting.list {page, key, source, max, choices, title?, number?,
  page_id?}` (same file) writes or replaces the `lists:` entry `key`:
  `max` slots from the next free number, each of `choices` options a feed
  fills from the game's list `source`. It answers `{path, page, page_id,
  number, slots, replaced, item_added}`; a list the build refuses (no
  slots, one choice, more than 64 slots or 16 choices) is `REFUSED`.
- **The Screen bench (benches.md, "2. Screen").** `api/ui_rules.rs`
  registers `UiRules`: `ui.screen.new {name, title?, actions}` makes a
  screen of ours that draws from its doc alone, a floating menu
  (`layout: moved`, `backing: none`) with `actions` of `{text, open}` or
  `{text, act}`; it writes `content/ui/screens/<name>.yaml`, lists the
  file in the `screens` item of `content/ui/package.toml` and puts the
  screen in `ui.screens`, so `ui.pick` and `ui.render` show it. A taken
  name, an action with both or neither of `open` and `act`, or a doc the
  build refuses is `REFUSED`. `ui.flow {screen}` answers `{opens,
  opened_by, over}` from the screens' docs (the checkout's files over the
  baked ones). `ui.rule.check {screen?, rule?}` holds the owner's three
  rules: `ui.rule.arrows` (a row of kind `value`, or text drawn with
  arrows), `ui.rule.icon` (an `art/icon-*.png` that is not one white
  colour on alpha) and `ui.rule.copy` (a doubled, leading, trailing or
  missing space); every finding is an error with the screen, the row or
  file and the path. `ui.rule.fix {rule, screen, row?}` makes a value
  row a picker (`kind: pick`, which opens the value picker dialog) or
  tidies a screen's spaces, and writes the file; an icon is regenerated
  or opened in Pixels, so its fix is `REFUSED`.
- **How the screens link (design/menu-flow.md).** `api/ui_flow.rs`
  registers `UiFlow`. `flow.graph {area?}` lists every screen and every
  link of the game's and ours with how it is known (`code`, `tag`, `rust`,
  `file`, `guess`), in `fixed` why it can't be set, and in `was` where the
  game sends a button of its own that a package sends elsewhere. `flow.path {from,
  to, most?}` answers the ways between two, the shortest first.
  `flow.check` answers the findings and their counts. `flow.link {from,
  button, to}` sends a button of ours to another screen of ours in the
  screen's file, or in `content/ui/links.yaml` for a button on a screen of
  the game; `coop:guest` is what the button `coop` opens for a guest. Seven
  buttons of the game's own menus (`game:6 row.2`) are kept in the
  `links.yaml` of the package edits go to
  ([ui-game-buttons.md](../../../extensions/game/ui-game-buttons.md)), which
  `unsaved` calls `game-links`; `to` as the link's `was` takes one out again.
  `{from, button, new}` sends it to a screen made for it by its title, from
  the samples and from other made ones. `ui.undo` takes it back and
  `ui.save` writes it. A link that no file holds, and a screen the game
  can't open from there, are `REFUSED` with the reason. `flow.open {screen}`
  opens a screen on the main menu of the paired game with its file as it is
  edited here (the game's `ui.reload`, then `ui.open`; its title, legend and
  row labels are the edited ones) and answers `asked`;
  without `screen` it says how the last one went: `open`, or `refused` with
  `why`.
- **Menus and HUD.** `api/menus.rs`: the page as a whole
  ([hud-ui.md](../design/hud-ui.md#calls)). `menus.set` picks a screen and says what
  everything is drawn at, `menus.render` writes the large picture so, and
  `menus.checks` finds what is wrong there and in every other size and language.
  A screen is `menu:<tag>`, `ours:<name>`, `hud:<tag>` or `package:<HUD>`.
- **[Sandbox and HUD Design](agent-api.md#sandbox-and-hud-design).** The mixer,
  saved bindings, trial, held picture, shared state and cross-game copies
  use `api/sandbox_design.rs` and `sandbox_library/api.rs`.
- **HUDs.** `api/hud.rs`: `hud.list` opens a map of
  the source (or a package) on the HUD page and lists its `nhdt` tags
  and who names them; `hud.read` shows one and gives its widgets
  (`bitmap:<i>`, `text:<i>`, or a name), every field by its key in
  `hud_edit::layout`'s tables, and where each lands at the HUD state;
  `hud.set` and `hud.move` are `Action::HudSet` and `Action::HudMove`
  (one undo step; `merge` joins a drag), a `mode` first setting the
  state's screen mode; `hud.anchor` holds a widget to another corner and
  leaves it where it is, `hud.revert` puts it back as its map has it and
  `hud.select` picks it on the
  page [Menus and HUD](../design/hud-ui.md). An optional `with` array of
  HUD tag names sets the read-only companions in drawing order through
  `Action::HudWith`. Omit it to keep the companions or pass `[]` to clear
  them. The reply lists the companions beside the selected widget.
  `hud.render` and `hud.check` draw at a `state`
  (mode, shield, body, grenade, frags, plasmas, rounds, heat, battery,
  zoomed, gate, words, inputs; `Action::HudState`) and give the PNG and
  the checks' findings, `hud.render` with `before` without the edits, and with `shapes` in every shape of
  the window and of the split screen at once, as `hud.kit.render` does for a package's and `ui.render` for a menu.
  While that screen shows a HUD of the open document, an edit is the
  document's, with its undo and its patches. Any other HUD's is a patch
  of the write target: after
  `hud.set`, `hud.move`, a field panel write, an undo or a redo,
  `App::hud_sync_patches` makes the `set` patches (label `HUD`, over the
  tag's default maps, `from` the map's value) for each field that differs
  from the map, and a field back at the map's value has none; a drag
  waits for its last step. No method writes a map, and `hud.save_as` is
  gone (`doc.save` and `doc.save_as` of the HUD are `REFUSED`, pointing at
  `patches.list`). `doc.*` with `"doc": "hud"` undoes, redoes and diffs
  (patches by widget and field) the same session. `hud.state {state?}`
  reads or sets the state the picture draws at, with no map open. String
  IDs are the Tags tool's to edit (`REFUSED`).
- **The HUD bench's kit elements (benches.md, "1. HUD").** `api/hud_kit.rs`
  registers `HudKit`, by `app/hud_kit.rs`, over the checkout's `content/<package>/huds/*.hud.yaml`:
  `hud.kit.list` (name, package, file, elements, a file's reading error),
  `hud.kit.read {hud}` (each element's place, art, `why` and `differs`, the
  fields that depart from the retail widget its art copies: anchor and
  registration, read from the kit's synthetic map), `hud.kit.set {hud,
  element, field, value}` (a dotted path as `at.full` or `why`; the file is
  read as a kit HUD before it is written, so a value the kit refuses is
  `REFUSED` and the file stays; every other line and
  every comment stays), `hud.kit.revert {hud, element}` (the
  element as it was when Studio opened its HUD), `hud.kit.new {hud, id, template?,
  kind?, at?, package?}` (an `icon` or a `meter` made from the template
  `<hud>:<widget>`, copying its anchor, offsets and registration, so no picture
  is blank; or a `text`, `message`, `prompt`, `banner`, `training`, `navpoint` or
  `bar`, which take no template; a new HUD needs `package` and is listed as a
  `hud` item of its manifest), `hud.kit.copy {hud, elements, to?, at?}` (with
  their lines and comments, into the same HUD or another; a taken id is
  numbered), `hud.kit.delete {hud, elements}`, `hud.kit.move {hud, elements, at}`
  (the order they are drawn in) and
  `hud.kit.render {hud, state?, mode?, layout?, out?}` (the Draft PNG
  outside Git). `layout` accepts `halo1`, `halo2` (default) or `halo3`.
  Each element reports the translated offset for the selected mode,
  anchor, rectangle, text and visibility. A HUD over the score plate
  (`firefight`) is drawn with a stand-in of the plate under it, its second
  score row and time left faint (`hud_kit_core::plate`). The page Menus and HUD
  ([hud-ui.md](../design/hud-ui.md), "A package's HUD") shows the same named states,
  and every one of these writes is a step of its Undo: `doc.undo` takes it back while
  the HUD is in front. Use `base` with
  `superbounce` for records or `superbounce-all` with `3-primed-targets`
  for the combined fullscreen guide. The synthetic preview translates
  added fields and keeps its reference backdrop. The game supplies its
  loaded sensor positions and actual map artwork. `check.run` uses the
  checkout layouts with each registered HUD's sample states and the
  built-in layout where there is no file. Invalid files produce
  `hud.kit.invalid`. The check adds `hud.kit.differs` for a departure of a checkout HUD with no `why:`
  (the HUDs the build carries are checked against the disc by `h2 hud
  sheet`).
- **Modeling (studio-modeling, landed in part).** `api/geometry.rs`:
  `geometry.list` gives the open map's structure clusters and instanced
  definitions, every `coll` BSP (`coll_bsp:…`) and, with `model`, a render
  model's sections as target ids `kind:tag:index` (`cluster:e1000004:0`); `geometry.open` enters edit
  mode on one, after which a `target` param may be left out.
  `geometry.read` gives the mesh (positions by vertex id, faces, the
  selection); `mesh.*` are `Action::Model(ModelAction::Apply)`, one undo
  step each (`mesh.transform` with a `merge` key joins a drag), and
  `mesh.apply` replays a `mesh.ops` log as one step. `mesh.select`
  takes a `mode` first, then `ids` or a world `box` with `op`, or `grow`
  (more, less, linked). `mesh.open {tag, section?}`,
  `mesh.op {op, ...}`, `mesh.stats` and `mesh.save {package?}` open a
  render model by name, apply its ops by name, read the live counts and
  save into the edit target as a `map-patch` item
  (docs/apps/studio/model-editor.md, "Agent API"). `mesh.sculpt
  {brush, centre | points, radius, strength?, falloff?, height?, axis?,
  detail?}` is one brush stroke (`raise`, `lower`, `smooth`, `flatten`,
  `cut`) as one step and one `sculpt` op: it subdivides where the brush
  needs vertices, rewrites the target's collision with it (a `coll`
  BSP; a cluster's level collision, portals and pathfinding), and
  answers `class`, `moved`, `verts` and `faces`; a stroke the kernel or
  the rebuild refuses is `REFUSED` with the reason, and nothing is kept
  (docs/tools/mesh-edit/modeling.md, "Sculpting"). While a target is in
  edit mode, `doc.undo` and `doc.redo` with `"doc": "map"` are its undo.
  `geometry.check` gives each open target's write class and
  `save_refusal`, why a save would be refused (Allow unverified geometry
  writes off, `allow_unverified`, or an edit that changes a count).
  No method turns that switch on, and a program that runs its menu row
  (`command.run`, `shell.menu`) is refused: a person does it in Tools >
  Write rules. `mesh.stats`, `bsp.mesh.state` and `bsp.whole.state` answer
  `allow_unverified` too.
  `geometry.lower_lods {target?, on?}` is **Use for lower LODs** on an
  open model section (`Action::Model(ModelAction::UseForLowerLods)`, one
  undo step; `on` defaults to true) and answers `changed`; any other
  target is refused. With `auto` (`true` or a list of ratios) it fills
  the sections the lower levels name with the section simplified
  (`ModelAction::AutoLowerLods`, one undo step) and answers `auto`, each
  `{target, ratio, faces}`. `mesh.retopo {faces | edge_length}` and
  `mesh.uv.unwrap {angle?, margin?}` remesh and unwrap the selected faces,
  or every face when none is selected (docs/tools/mesh-edit/modeling.md,
  "Retopology, unwrap and LODs"). `model.collision_from_render` runs Modeling's
  **From render** action and records a replayable `replace_polygons` op.
  `geometry.collision.add_box {structure, lo, hi, material?}` adds a
  closed box solid inside `[lo, hi]` to a structure's level collision
  (`structure` its tag id), onto the boxes added before, as
  `Action::Model(ModelAction::AddCollisionBox)`, and answers its counts
  (`surfaces`, `planes`, `leaves`, `file_surfaces`); a box with no volume,
  outside the level's open space or on a tag that is not a structure is
  refused with the reason. `geometry.collision.clear {structure}` drops the
  structure's boxes (`cleared` whether it had any). Adding a box and
  clearing a nonempty set each record one geometry undo step. A paired game gets
  both live as the `collision` row; the save writes the boxes;
  docs/tools/mesh-edit/modeling.md, "Interfaces".
- **Interaction.** `api/interact.rs`: `clipboard.*`, `drop.check`,
  `drop.apply`, `shortcut.list` and `shortcut.show`, with the payload and target forms, in
  [studio-redesign.md](../studio-redesign.md#interaction-over-the-api).
- **BSP areas.** `api/areas.rs`: `area.list` gives `structure`, the rooms,
  openings and materials of the Level pane's Structure rows, and each BSP with its
  clusters and instanced geometry (friendly name, face count, selected,
  hovered, `geometry`), the click mode and the hovered or selected area's
  chip; `area.select {target?}` selects and frames an area (none clears;
  in the geometry mode it opens the area); `area.mode {mode?,
  collision_view?}` reads or sets `objects` or `geometry`, and the
  collision view (`off`, `over`, `alone`); `area.hover {origin, dir}` is
  the hover a ray makes, with its `geometry` and `label`. Each state
  answer has `geometry` and `hover_geometry` (`render`, `collision`,
  `both`, or null) and `collision_view`. `area.rendered {}` gives Studio's
  `current` index, `why` (game, cinematic, selected, camera or picked),
  `follow`, `bsps` in scenario order and the game's own `rendered` and
  `loading`. Each BSP reports its tag `name`, displayed `label` and the
  shared state of `picture` (row crop) and `map` (overhead layer).
  `plan` means the wall cut, `ready` a textured picture and `failed` a
  draw failure. Read `picture_error` on a failed BSP for its reason and
  at the top level for the first failure or cache warning. The game's
  `rendered` flag is independent of these pictures.
  `area.map {"out":"…/plan.png"}` writes the 720 × 720 picture with the
  camera arrow and hover to a PNG outside Git and returns `picture_error`
  with the path and dimensions. Use `shell.capture` for
  the menu's clickable names and rows. Both structure calls
  (`area.rendered`, `area.render`) accept `{"at":{"point":[x,y,z]}}` to look up
  `at` without moving. `area.render {"bsp":1}` frames and holds by
  index or name. `area.render {"follow":true}` resumes following.
  A pick takes precedence when both fields are supplied. The Level
  filter is `only`, set with `area.render {"only":true}`. Open or close
  the World bar menu on the next frame with `area.render {"menu":true}`
  or `{"menu":false}`. A request such as `area.render {"bsp":0,"menu":true}`
  opens the picker even when BSP 0 is current. Successive `shell.capture`
  calls on World preserve the open picker. A single structure has no
  menu or filter.
  `failure` is the reason a switch failed, or null. Only a held game
  switches in the background
  ([bsp-editing.md](../bsp-editing.md#the-rendered-bsp)).
  docs/tools/mesh-edit/modeling.md, "Picking an area";
  [bsp-editing.md](../bsp-editing.md#visual-or-collision).
- **BSP geometry.** `api/bsp_mesh.rs`: the Geometry tool's edit mode on the
  level's own geometry. `bsp.mesh.pick {origin, dir, mode?, extend?}` is a
  click in the World (it opens the cluster it meets); `bsp.mesh.select`
  takes `mode?` and one of `ids` (with `op`), `all`, `none`, `invert`,
  `coplanar` (`angle?`, `distance?`) or `box {lo, hi}`; `bsp.mesh.op` runs
  `move {translate}`, `extrude {distance | offset}`, `delete {what?}`,
  `merge {at?}`, `dissolve`, `flip` or a list of `ops`, one undo step with
  the level collision rebuilt (REFUSED with the reason when it cannot
  be); `bsp.mesh.undo {redo?}`; `bsp.mesh.save {package?}` writes a
  `map-patch` item. `bsp.mesh.rebuild_collision {}` rebuilds stale level
  collision for the open area or whole BSP in one undo step and returns
  `bsp` (hex) and `collision {state, removed, added}`. A refusal keeps
  the mesh and history intact. `bsp.mesh.state` reports the area, its
  `geometry` (`both` in step, else `render`), mode, counts, `collision` (`file`, `in_step`, `pending`, `stale`),
  `lightmap_stale`, `needs_rebake`, `save_refusal`, `sealed` (`{sealed,
  open, non_manifold}`) and `instance` (the picked snipped placement).
  docs/apps/studio/bsp-editing.md.
- **Whole BSP.** `api/bsp_whole.rs`: every cluster of a structure as one
  mesh. `bsp.whole.open {bsp?, instances?}`, `bsp.whole.close`,
  `bsp.whole.state`; `bsp.whole.pick {origin, dir, mode?, extend?}` clicks
  across clusters (`mode` `piece` takes the whole piece); `bsp.whole.select` takes `all`, `none`, `invert`,
  `linked`, `grow`, `shrink`, `room` (a cluster's number), `normal {dir?, angle?, linked?}`,
  `sphere {centre, radius, add?, remove?}`, `box {lo, hi, op?, mode?}` or
  `screen {shape, aspect?, op?, mode?, facing?}` (a box or lasso on the
  session camera's picture); `bsp.whole.op {op | ops, merge?}` runs a
  `bsp.mesh.op` op (and `subdivide {cuts?}`, `set_material {material |
  shader}`) on every selected cluster as one undo step;
  `bsp.whole.key {key, origin?, dir?}` is the Blender keymap (extrude,
  inset, bevel, loop cut, merge...) on the whole selection;
  `bsp.whole.build {op, ...}` is one of the Geometry tool's operations
  (`pull`, `inset`, `bevel`, `cut`, `divide`, `slice`, `bridge`, `fill`,
  `mirror`, `copy_half`, `weld`, `delete`) with its numbers, one undo step,
  or with `try` one frame of a live try that `bsp.whole.drag_end` ends;
  `bsp.whole.check` says whether the game takes the level as edited (edges
  opened, limits, refusals);
  `bsp.whole.shape {kind}` is `soft`, `raise`, `flatten`, `smooth`, `round_off`, `dab`
  or `transform {matrix}` with `radius?` and `falloff?`;
  `bsp.whole.drag` takes the same params as one frame of a live drag
  (each frame made from where the drag began, one undo step) and
  `bsp.whole.drag_end {cancel?}` keeps or takes it back;
  `bsp.whole.materials` lists the shaders, their base maps and face
  counts; `bsp.whole.paint` (`origin` and `dir`, or `end`; the brush's
  `size`, `color`, `opacity`, `hardness`) paints the base map under a ray
  (saved by `bitmap.save`).
  Undo and save are `bsp.mesh.undo` and `bsp.mesh.save`. Each edit answers
  the whole BSP's state (`clusters`, `faces`, `selected`, `edited`,
  `collision`, `lightmap_stale`, `needs_rebake`, `save_refusal`).
  docs/apps/studio/bsp-editing.md, "The whole BSP".
- **BSP surgery.** `api/bsp_mesh.rs`: a piece of the level snipped, moved
  or copied with the structure kept sealed.
  `bsp.mesh.select_connected {angle?, concave?, material?}` grows the
  selected faces to the piece; `bsp.mesh.select {lasso: {eye, points}}`
  takes the faces seen inside a lasso; `bsp.mesh.snip {to?, translate?,
  rotate?, copy?, role?, landmark?}` snips the selection to a new instance (default) or
  within the structure. With `to:"instance", copy:true`, Studio checks the
  closed piece and builds its collision while leaving the source intact.
  The instance is one until a save, or `bsp.mesh.settle`.
  `bsp.mesh.transform {translate?, rotate?, copy?, instance?}` moves or copies the selected piece within the structure,
  or a snipped instance's placement; `bsp.mesh.settle` makes the instances
  part of the rooms they were cut from, as a save does; `bsp.mesh.sealed` gives the open and
  non-manifold edges, the edges the last refused step would have opened
  (`refused`) and the snipped instances with their placements, pivot-local
  `bounds` (`min`, `max`), `materials`, generated `caps` and [sources](../bsp-surgery.md).
  `bsp.mesh.join {first, first_cap, second, second_cap}` takes definition
  and cap indices. It snaps two single placements in one BSP together and
  welds the rims. `bsp.mesh.sealed` reports `crossing` on the result for
  sampled foot clearance and floor support at the seam. A step
  that would not leave the structure sealed is REFUSED with the reason
  and changes nothing. docs/apps/studio/bsp-surgery.md.
- **Textures (studio-modeling slices 5 and 6).** `api/bitmaps.rs`:
  `bitmap.list {name?}` gives the map's bitmap tags and their images;
  `bitmap.read` one bitmap's images (size, format, mips, write class)
  and its sequences (label, first image, count, sprites), with `grown`
  saying a save writes the whole tag again and `movable` null or why the
  bitmap cannot gain an image;
  `bitmap.pixels {bitmap, image?, rect}` the RGBA of a rectangle (at most
  65,536 pixels); `bitmap.paint`, `bitmap.fill`, `bitmap.adjust`
  (invert, levels, hsv, brightness_contrast, tint, blur, sharpen),
  `bitmap.move` (a rectangle's pixels moved or copied),
  `bitmap.channel_copy`, `bitmap.turn` and
  `bitmap.import` (a PNG, resampled to the rectangle) are
  `Action::Bitmap`, one undo step each; `bitmap.adjust.preview` shows an
  adjustment on the window's canvas without editing, and `bitmap.save`
  writes an image into a package as a PNG and a `raw` patch
  ([texture-editor.md](../texture-editor.md#agent-api));
  `bitmap.recolour` keeps recipes for the level's pictures in other
  colours, written at once
  ([level-colours.md](../../../tools/workspace/level-colours.md)); `bitmap.export
  {bitmap, image?, mip?, out}` writes a PNG and is refused inside a Git
  checkout. `bitmap.paint {bitmap, image?, points, color, size, ...}`
  stamps at every point and at most `spacing` apart between them, so two
  points are a line; with `source` ([x, y]) it is a clone stroke, each
  stamp the pixels at the offset from `source` to the first point, read
  from the layer `from` (`{image?, face?, slice?}`; the layer painted
  without it) as it was when the stroke began, and `color` is not
  needed. `bitmap.channel_copy {bitmap, image?, from, to, rect?}` writes
  a channel (`r`, `g`, `b`, `a`, `luma`) into the channels `to` (letters
  of rgba); `bitmap.turn {bitmap, image?, by, rect?}` is
  `flip_horizontal`, `flip_vertical`, `quarter`, `half` or
  `three_quarters` of the rectangle, in place (a quarter turn needs a
  square). An edit that changes no pixel is no undo step. A bitmap is
  named by hex tag id, path, `\key` path tail or a
  unique substring. `bitmap.reshape {bitmap, image?, width?, height?,
  format?}` and `bitmap.image.resize {bitmap, image?, size? | width?,
  height?, format?}` ask for a new size and/or format (`dxt1`,
  `argb8888`, ...) for an image, or `auto` (the format it has when that
  holds the painted alpha, else `dxt1` or `dxt5`, or a linear format at a
  size DXT refuses; bumps are `p8bump`, one byte a pixel into the game's
  list of directions, or `argb8888` where they cannot be), refused at once
  when a save would refuse it, as `p8bump` is for a picture of colour;
  `bitmap.image.add {bitmap, from?, size?, format?}` appends an image
  after the bitmap's last, its record copied from image `from` (default
  0; a 2D image) at `size` and `format` or the source's, its pixels
  transparent black until painted, imported or generated into; it
  answers the new index;
  `bitmap.sequence.add {bitmap, first, count?, label?}` appends a
  sequence entry over `count` images from `first`, labelled `label`,
  shaped like the bitmap's first sequence;
  `bitmap.sequence.set {bitmap, sequence, label?, first?, count?}`
  changes a sequence (its own or an added one), keeping its sprites;
  `bitmap.sprites {bitmap, sequence?}` lists each sequence's sprites
  (`image`, `left`, `right`, `top`, `bottom` as fractions of the image,
  `registration` `[x, y]`); `bitmap.sprite.add {bitmap, sequence, image?,
  bounds?, registration?}` appends one (a copy of the last, or over all of
  the first image), `bitmap.sprite.set {bitmap, sequence, sprite, ...}`
  changes one and `bitmap.sprite.remove {bitmap, sequence, sprite}` drops
  one; an inverted or non-finite bound, an image the bitmap lacks or a
  sprite that is not there is refused and changes nothing;
  each of these is one undo step, and any edit to a sequence makes the
  bitmap `grown` (a save moves the tag);
  `bitmap.spans {bitmap, image?, face?, slice?, rect?}` gives the stored
  bytes the edits change (per LOD: offset, length, hex) without writing
  anything: the spans a save patches in place and a live push sends. Edits
  stay in the editor until a save. `doc.save_as` (and `doc.save`, for a map
  with a save target) with `"doc": "bitmaps"` (alias `textures`) is the
  map's save: it encodes every edited image and writes it with the rest,
  by the write class `bitmap.read` names for the image: `in_place`
  (bytes patched in the map's own raw blocks), `appended` (a LOD in a
  shared cache is copied into the map as a new raw block, or the image has
  a reshape), `new` (an added image: the whole tag is written again at
  the end of the metadata and the tag's index entry pointed at the copy,
  the other tags keeping their bytes), or `none` for P8, V8U8 and G8B8,
  which are read only. A P8Bump image is painted as the directions its
  numbers stand for, and is read only while the game's executable, which
  has them, is not open.
  A save the map cannot take (a new raw block where the metadata does not
  end the file) is `REFUSED` with the reason. `doc.diff` lists the edited
  layers by tile and the pending reshapes; `doc.list` says the doc is
  `dirty` until its edits have been saved. `doc.undo`, `doc.redo` work on
  that doc (a reshape, an added image, an added sequence and a sequence or sprite
  edit are one undo step each). docs/tools/mesh-edit/modeling.md, "Texture editing" and "Interfaces".
- **Models.** `api/models.rs`: `model.list`, `model.read`,
  `model.attachments`, `model.parts`, `model.render` and `model.check`, read-only over a map of their own
  (no actions, no undo); see "Models and customisation" below.
  `model.colors`, `model.emblem` and `custom.*` are planned there.
  `api/geometry/physics.rs` serves the open map’s `model.physics.*`.
- **Image generation.** `api/image_gen.rs` registers `ImageGenApi`:
  `image.generate`, `image.result`, `image.apply`, `image.accept`,
  `image.stop`, `image.refit` and `image.discard` over the jobs on the app (`App::imagegen`, shared with
  the Picture screen's Make). Apply, accept and discard write through the
  bitmap's own `BitmapAction`s ([Generating images](agent-api-media.md#generating-images)).
- **Reviews.** `api/review.rs` registers `ReviewApi`: `review.*` over
  `App::reviews`, History's list; a verdict runs the command
  `Action::Review` runs ([Reviews](agent-api-media.md#reviews)).

## AI ground

`ground.*` (`api/ground.rs`, a provider over `app/ground.rs`) is the agent's
view of the AI ground of the open map
([game-types-without-carriers.md](../../../formats/rules/game-types-without-carriers.md),
"In Studio"): the labels placed on it, **Build AI ground** and what the
build made. Nothing builds at open or while placing.

- **Labels.** `scenario.add {block: "label", label, position?, facing?,
  team?, phase?}` places a ground label (`ff_drop`, `ff_base`, `ff_cover`,
  `siege_site`, `siege_goal` or `siege_line`) as one netgame flag of a
  type the game reads no marker for, with the label attached, in one undo
  step; `facing` is radians, `team` 0 (red) or 1 (blue; a base and a siege
  line read it), `phase` a siege line's. It answers `{index}`, the flag's.
  The Scene tab's **AI and objectives** group and its **Place new with the
  mouse** place by the same action (`Action::PlaceLabelAt`), so a label
  placed in the window and one placed here are one document. The label
  belongs to its flag, as an area does, so a swap-removal moves it with the
  flag and an undo brings it back.
- `nav.build {dir, anchor:[x,y,z], title?}` saves a separate inactive package
  for an open derived campaign map. Give a new directory name and a point
  on the desired floor in world units. Set `title` to distinguish variants
  in Custom Maps. The default adds ` (navigation)` to the source title.
  The map needs one structure with
  one collision BSP, no instanced geometry and no existing pathfinding.
  Studio keeps the walkable surfaces connected to the anchor by shared
  edges. It reads back the result, binds every firing position and refuses
  the export on a missed position or encounter error. The source stays open.
  The reply includes `dir`, `map`, `map_id` and `ground` with collision
  surface count `surfaces`, candidate sector count `generated`, retained
  `sectors` and `links`, and newly `bound` and already correct (`kept`)
  positions. Open the copy by package directory to inspect it with
  `nav.pathfinding`. Static floor connectivity alone does not account
  for placed scenery, water depth or jumps.
- `ground.status {offset?, limit?}` answers `{state, stale, job, error,
  labels, built, shown, matching, sectors}`. `state` is `no_map`, `never`
  (not built for this map), `building`, `current`, `stale` or `failed`;
  `stale` says why: `labels` (one was placed, moved or removed),
  `collision` (a placed solid object or a Modeling write changed),
  `recipe` or `kit_version`. A move of a spawn, a rename or a script edit
  leaves the ground current. `labels` counts the placed ones by label and
  in `total`. `built` is `{zones, squads, sectors, links, problems,
  costs, headroom: {tag_growth, available, fits}, bases}` for the last
  build, and `problems` are the labels the build could not honour
  (`{label, index, position, reason}`). `sectors` lists the built ground's
  pathfinding sectors as `nav.pathfinding` does (`matching` is how many),
  empty until a build.
- `ground.build {wait?, offset?, limit?}` builds over the open map as
  edited (`firefight_kit::ground::build`) on its own thread and answers
  `{job, status}` at once, or when it is done with `wait`. A build
  already running is `REFUSED`; a failed one is in `status.error` and in
  Problems. The built ground's pathfinding then draws in the Navigation
  layers and `nav.pathfinding` reads it in place of the map's own.

- `ground.save {name?}` writes the labels placed on the open map to the edit
  target (with none, Unsorted, `scratch`) as a `map` item and its ground file
  (`maps/<name>/map.toml` and `maps/<name>/ground.yaml`;
  `workspace::GroundFile`) and answers `{package, name, item, file, labels,
  changed}`. The map is `onto` over the open map and served as `name`
  (default `<map>-ai`: letters, digits, `_` and `-`, not the open map's name,
  else `REFUSED`); the target's `edits` items for the open map take the new
  name as well, so the new map is the open one as edited. Saving the same
  labels again changes nothing (`changed` false) and keeps the one item.
  Nothing is built and the built ground is not saved: the game builds the
  ground over the map the item makes when it prepares its maps
  (`boot::map_ground`). `NO_DOCUMENT` with no map open.

The built ground lives in the open session; the labels are written by
`ground.save`.

The tests are `app/ground_tests.rs` (the window's placing and
`scenario.add` make one document, a build on the kit's invented court
lists its sectors, the stale rule, a failed build in Problems, the ground
file and `ground.save`) and
`scenario-edit/src/ground_tests.rs`.

## Siege layouts

`siege.layout {attack?, per_side?, barriers?, out?}` (`api/siege.rs`)
plans a Siege layout over the open map as edited, with the recipe
`h2 siege layout` runs (`forge_doc::siege_layout`;
[rules-engine.md](../../../formats/rules/rules-engine.md), "Siege layouts"): the attack
line from the attackers' CTF flag stand (`attack` `red`, the default, or
`blue`) to the defenders', the territories between them as the sites, two
a phase, the defenders' stand as the `siege_goal`, and each phase's
starting locations labelled `siege_attack` and `siege_defend` (`per_side`
a side, default 6). `barriers` are strings `<block>:<index>=<phase>`
(`crates:22=2`). It answers `{sites, goal, attack, defend, barriers,
phases, document, written}`, `document` the labels-only layout, and with
`out` writes it there.

The open map is not changed. A bad `attack` or
barrier is `INVALID_PARAMS`, a map without both stands or a start for a
side is `REFUSED`, no map `NO_DOCUMENT`. Tests: `api/tests/siege_tests.rs`.

## Game setup

`api/game_setup.rs` covers the Skulls and Campaigns pages, Game content, the game type page and its presets, and the
Firefight and Siege tools ([game-setup.md](../game-setup.md)). A save
goes to `package`, or else to the edit target, or else to Unsorted
(`scratch`). It answers `{package, path}`. A refused edit changes
nothing, even when the call made several.

| Method | Params | Does |
|---|---|---|
| `skulls.list` | | every skull's card (`index`, `key`, `name`, `effect`, `level`, `tier`, `ours`, `multiplayer`, `on`, `dials`), the open set and the saved `sets` |
| `skulls.set` | `skull?` (key or index), `on?`, `dials?` `{key: number}`, `name?` | edits the open set and answers the skull's card |
| `skulls.open` | `package` and `path`, or `new` | opens a saved set or starts a new one |
| `skulls.save` | `package?`, `replace?` | writes `skulls/<slug>.skulls.toml`, or the set's own path when it was opened from or saved to that package; when the file holds a different set, `REFUSED` naming it, unless `replace` chooses as the page does: `true` overwrites it, `false` saves a copy under a free name (`Winter-Storm 2`) |
| `game_content.list` | `objects?` (boolean), `search?`, `origin?` (`built-in`, `example`, `package`) | Game content, a row per game type's `.rules` file: `shown`, `focus` and `rows` (`id`, `origin`, `title`, `source`, `presets` (names), `about` (the script's `about` line, else what its type is), `type`, `handlers`, `ok`, `checks`, `used_by` (the open playlist file's entries naming one of its presets), `game_type`, `map_mode`, `actions`); the search matches the title, source and preset names |
| `game_content.list` with `objects: true` | `search?` | The displayed map's objects, each with a decimal tag ID string, name, path, group and placements (name, position and facing in degrees). Search matches name, group and path. |
| `game_content.open` | `objects?` (boolean), `object?` (unique name, path or decimal tag ID), `angle?` (degrees), `placement?` (zero-based), `id?`, `action?` (`open`, `playtest`, `map-setup`, `reveal`), `lens?` (`rules`, `presets`, `map-setup`), `discard?` | with no `id` shows Game content. `objects` selects Objects when true or Game types when false. `object` picks a model with optional yaw `angle` or opens its `placement` in the level preview. With `id` runs the action (default `open`, on `lens`, default `rules`); `UNSAVED` when it would replace a changed script, unless `discard`; answers `{said, front, game_type, lens}` |
| `game_type.status` | | the game type page: `key`, `title`, `retail_type`, `map_mode`, `lens`, `lenses` (`lens`, `offered`: every lens on every view, Map setup saying so where `map_mode` is null, `dirty`, `save_refused`), its `presets` (`name`, `values`) and `pending_replace` |
| `game_type.lens` | `lens` (`rules`, `presets`, `map-setup`) | shows that lens; answers as `game_type.status` |
| `game_type.save` | `lens`, `package?` | `rules` and `presets` save the one file, rules and presets together, to `package` or the edit target; `map-setup` the open map's map variant; `REFUSED` with the lens's `save_refused`; answers `{lens, package, path}` |
| `game_type.preset.list` | | the open game type's presets in source order (`name`, `values`, `about`), the `selected` one, `problem` (the first error when the file does not build), `dirty`, `can_undo`, `can_redo`; `REFUSED` with no game type open |
| `game_type.preset.open` | `name` | shows it in the Presets lens and answers its form: `name`, `about`, `values`, `refused`, `issues`, `pages` (`title`, `settings`: `id`, `title`, `value`, `text`, `set` (the preset sets it), `default` (the game type's own value), `choices`) and the script's `options` (`index`, `name`, `label`, `value`, `text`, `default`, `set`) |
| `game_type.preset.set` | `name?`, `settings?` `{id, script name or title: number, bool, choice label, or null for the game type's own value}`, `options?` `{name: value}`, `about?` | edits the shown preset (`name` shows it first); each change is written into the script's text as one step of the lens's history; every change or none; answers the form |
| `game_type.preset.new` | `name?`, `duplicate?` | a new preset under a free name with nothing set, or a copy of the shown one; `REFUSED` past 32 presets or when the file does not build; answers as `game_type.preset.list` |
| `game_type.preset.rename` | `name`, `to` | renames it; `REFUSED` for a name taken or one the language refuses |
| `game_type.preset.delete` | `name` | takes it out of the file; the lens shows the next one; Undo brings it back |
| `game_type.preset.export` | `name?`, `path` | writes the preset (default the shown one) as a `.h2variant`, the script's source with it; answers `{path}` |
| `game_type.preset.import` | `path` | a preset of this file from a `.h2variant`: the values that differ from the defaults, under its name or a free one; `REFUSED` for a variant of another game type; answers `said` and the list |
| `game_type.preset.playtest` | `name?` | writes the preset to Studio's cache and starts it in Launch on the open level; `REFUSED` with none open |
| `campaign.status` | | the open campaign, its `missions`, `dirty` (a new campaign nobody has touched is clean), `refusal`, `removed` (`{map, at}` of the mission Undo Remove puts back, or null), and the saved `campaigns` |
| `campaign.levels` | | the levels a mission may be, from the catalogue a level opens from (the scanned folder and the disc or map opened by hand): `{game, map, name, state, why}`: `state` `ready`, `needs import` (its source is to import first), `importing` (it opens when the import ends), `unsupported` (its source is one Studio cannot open) or `missing`; `why` the catalogue's reason, null when ready |
| `campaign.edit` | `new?`, `info?`, `add?` `{game, map, name?, at?}`, `remove?`, `undo_remove?`, `move?` `{from, to}`, `mission?` with `set?` | edits, applied in that order; an `add` with no `name` takes the level's title; `undo_remove` is the page's Undo Remove, the last removed mission back in place with its settings (`REFUSED` with none); `set` merges mission fields and `null` clears one |
| `campaign.open` | `package`, `path` | opens `campaigns/<key>/campaign.toml` |
| `campaign.save` | `package?`, `replace?` | writes it; `REFUSED` with no mission or a bad manifest; with a different campaign saved under the key, `REFUSED` naming it, unless `replace`: `true` overwrites it, `false` saves a copy under a free key (`tour_2`) |
| `campaign.play` | `mission` | opens the mission's level (`started` false), or with it open starts the editor's game on its settings (`started` and `settings_sent` true). Where Play goes to a device it is played there, and `on` is that device's name |
| `firefight.status` | | `places`, `supplies`, `home`, `waves`, `round`, `problems`, `dirty`, `checklist` (label, done, note, blocks), `blocked` (why the open level cannot take Firefight, else null) |
| `firefight.place` | `label` (`ff_drop`, `ff_base`, `ff_cover`), `position?`, `facing?`, `team?` | adds a labelled flag and answers `{flag}` |
| `firefight.set` | `home?`, `pool_start?`, `per_round_bonus?`, `endless?`, `scale?`, `set_skulls?`, `round?`, `overlay?`, `playtest?` | sets the team, lives, endless play (off drops the scale and set skulls), the growth a set (0 to 500 thousandths, endless only), set skulls (an endless set's only), table round and overlay; `playtest` then boots the map as a Forge session holding the setup as it is now (Test my waves), answered as the sentence `playtest`; the game's `forge.waves.test` runs the set |
| `firefight.waves` | `def?` or `reset?` | replaces the wave set or goes back to Holdout |
| `firefight.round` | `round?`, `add?`, `remove?`, `skulls?`, `wave?` with `gap_ticks` | adds, removes or sets a round's skulls, or sets the gap before a wave (30 ticks a second, at most 9,000); a round keeps its five waves, the fifth the boss |
| `firefight.squad` | `round`, `wave`, `squad?`, `set?`, `remove?` | merges a squad's fields, adds one, or removes one |
| `firefight.supply` | `index?`, `kind?`, `item?`, `position?`, `facing?`, `remove?` | places, moves or removes a crate |
| `firefight.save` | `package?` | writes `map-variants/<map>/firefight.h2mapvariant`; `REFUSED` with no drop |
| `siege.status` | `walk?` | sites, goal, spawns and gates with their positions, the `timeline`, `refusal`, `dirty`, `checklist` (label, done, note, blocks), `blocked`, and the last Walk phases as `walk` (`won`, `outcome`, `stale`, a row a phase, the script's `lines`; `{refused}` when the layout cannot be walked); `walk` runs it first, on the fake game, with no game launched |
| `siege.plan` | `attack?`, `per_side?`, `barriers?` | Plan from map, with `siege.layout`'s recipe |
| `siege.set` | `phase?`, `site?` `{flag, phase}`, `goal?`, `start?` `{start, side, phase}`, `gate?` `{block, index, phase}`, `overlay?` | edits the layout; a `null` phase takes the entry out |
| `siege.save` | `package?` | writes `map-variants/<map>/siege.h2mapvariant` |

These errors apply to every method in the table:

- A bad param, or an entry the map lacks, is `INVALID_PARAMS`.
- An edit the validator refuses is `REFUSED`.
- A Firefight or Siege call with no map open is `NO_DOCUMENT`.

The tests are in `api/tests/game_setup_tests.rs`.

## New maps

`maps.custom {}` (`api/new_map.rs`) lists the data directory's Custom
Maps: each package under `maps/` whose manifest says Studio made it
(`[package] tool = "studio"`), as `{maps_dir, maps: [{dir, name, map,
map_id, derived}]}`. The game lists the same packages under Custom Maps
in Select Map, and its `maps.list` names the same `map_id`s under
`custom` ([map-select.md](../../../extensions/game/map-select.md#custom-maps)).
After each map package Studio writes (File > New scenario, `blockout.build`,
an opened package saved again) it calls `maps.rescan` on the paired game,
so the map is listed at once; a game without a pairing finds it with its
watcher.

`map.templates {}` lists the starters with what a map made from each holds
(`spawns`, `modes`, flags, equipment, the base tags kept as `keep` and the
ground `roles` with their shaders; the campaign start, squad and firing
positions) and its `volume`, `{min, max}` in world units for a starter whose
ground is laid live outside its built faces and null for the others
([editor-scenario.md](../editor-scenario.md#the-play-volume)). Every starter holds its spawns, so a new map is playable as
built. `map.new`'s answer adds `template`, `holds` (the same) and `next`, the
steps from there to a block-out and a play-test.

`map.new {name, kind?, template?, replace?, discard?}` (`api/new_map.rs`) is the Level choice in File > New > New...
([editor.md](../editor.md), "New maps"). It builds a starter map over the open
Halo 2 source and writes it as a derived package, waits for the build, then
opens the map. The level's own tags are in a folder of its own,
`halo2\user\<name>-<id>\...` ([package-paths.md](../../../formats/content/package-paths.md)).

| Param | Value |
|---|---|
| `name` | the title; the map name is its lowercase form, `_` for spaces (`Big Yard` is `big_yard`) |
| `kind` | `multiplayer` (default) or `campaign` |
| `template` | `ground` (default: hills of grass under a clear day, [ground.md](../ground.md#in-the-built-map)), `empty` (a floor plate), `courtyard`, `range` (the weapon range for `h2 vr --range`) or `incursion` (a start pad in a play volume for live terrain patches): a template of `content/new-map`; its `structure` is the block-out document built into the level, its `pieces` are placed crates |
| `replace` | make it in the place of the map of that name, which is kept aside. The new one has nothing of it ([editor-scenario.md](../editor-scenario.md#in-place-of-another-map)) |
| `discard` | open the new map over changes that are not saved, which are lost once it is built. Without it they refuse the call |

It answers `{custom, name, kind, dir, map_id, scenario, opened, replaced}`.
`replaced` is the number of the map it took the place of, else null.
`custom` is true: the package says Studio made it, so the game lists it
under Custom Maps. Pass `map_id` to the game's `maps.load`.

| Code | When |
|---|---|
| `INVALID_PARAMS` | `kind` is not one of the two |
| `REFUSED` | no source is open, the source lacks the base map, the name is not a map name, a build is running, the package exists without `replace`, the map to be replaced is open with unsaved edits, the data directory is in a Git checkout |
| `UNSAVED` | the open level has changes that are not saved, and `discard` is not true. Nothing is built |
| `FAILED` | the build failed; the message names the step and the tag |

Boot check for a multiplayer map, on the game's agent API:

```sh
h2 studio map.new '{"name":"Hills"}'          # answers map_id
h2 agent maps.load '{"map_id":"<map_id>"}'    # a Slayer game on it
```

The block-out document is saved as `sources/<map>/blockout.yaml`, a ground as
`terrain.json` and a sky as `sky.json` beside it.

| Method | Answers | What it does |
|---|---|---|
| `map.replaced {map?}` | `{maps: [{map, replaced: [{id, title, holds, same_level}]}], kept}` | The replaced maps of one name or of every name, the last one first. `holds` is what each has beside its level; `same_level` is true for the level that is there as it was before its structure was replaced; `kept` how many of a name are kept, of each of the two |
| `map.bring_back {map?, id?}` | `{map, back, replaced, left, folder}` | Swaps replaced map `id` (default the last) with the map that has the name (default the open one) and opens it. `replaced` is the number of the one that went. `left` is what a package could not take back because something else has its place, still in `folder`. It is an entry in [History](../design/history.md) |

`map.bring_back` is `NO_DOCUMENT` when no map of the name was replaced, and
`REFUSED` while a map is built, shared or opened, and when the map that would go
is open with unsaved edits.

The Level form in New opens with `shell.dialog {id: "new-map",
fields: {name?, kind?, starter?, replace?}}` and closes with `open: false`
([agent-api.md](agent-api.md#dialogs)); `map.new` builds with the starter's default game types. A map
built from the dialog opens with the Ground tool in hand when it has ground,
else in block-out with the Plan tool on, and the status line names the next step ([editor-scenario.md](../editor-scenario.md#new-maps)).

`map.fork {base, name, package?, items?}` (`api/new_map.rs`) creates a
local project over a named retail map in the open source. `name` sets the
title and the new map's directory and cache names. `package` defaults to the edit
target. The optional `items` array names the existing package item indices
whose map scopes are replaced with the fork's name.

Use the returned `project` selector with `project.build` to write the
derived Custom Maps package, then open it with `doc.open {package: "<map name>"}`.
The project keeps the base scenario and structure BSP.

`map.share {map?}` (`api/new_map.rs`) makes the copy of a `map.new` map that
others can have ([shared-recipes.md](../shared-recipes.md)), as it is saved,
and waits for its build. Answers `{map, dir, map_id, recipe, bytes, left_out}`:
the copy's folder, the recipe's SHA-256 and length, and what the map has that
the copy does not. Nothing is sent: `h2 live maps publish <dir>` is the
owner's step. `NO_DOCUMENT` with no package open; `REFUSED` for a map
`map.new` did not make, unsaved edits, ground or structures that are not built
in yet, no Halo 2 disc at hand or a build that is running; `FAILED` when the
build fails.

`map.check {target?}` (`api/xbox.rs`) makes the open level's file for the
original Xbox, unsaved edits too, and answers what that file is, with nothing
written: `{target, map, fits, of_disc, rows, gauges}`. A row is `{fate, what,
why, asset, field}` with a `fate` of `stops`, `left_out`, `turned_into` or
`kept`; a gauge is `{what, used, most, unit, over}`. `NO_DOCUMENT` with no
level open, `REFUSED` for a level of another Halo.

`map.export {target, path}` writes the open level's map as File > Export
does, for `this` game or for `xbox`
([xbox-export.md](../xbox-export.md)), and waits for it. Answers `{target,
file, bytes, beside, check}`; `beside` is the words written with an Xbox file
and `check` is `map.check`'s answer. `REFUSED`, with nothing written, when a
row stops it, or for `this` when the map holds geometry of the maker's own
disc.

```sh
h2 studio map.check
h2 studio map.export '{"target": "xbox", "path": "/tmp/hills_xbox.map"}'
h2 studio game.preview '{"as": "xbox"}'
```

`scenery.place {project, from, tag, placements, collision?}`
(`api/scenery.rs`) adds scenery from an extracted map `from` to a named
local project in `onto` mode. Use `from: "halo3:guardian"` for scenery
in the installed Guardian import. `tag` is a `scen:<path>` key.

Each
placement has `position: [x,y,z]` in world units, optional
`rotation: [yaw,pitch,roll]` in radians and optional positive `scale`.
The default rotation is zero and scale is one. `collision: "none"`
(the default) uses a decorative copy and checks that it has no collision,
physics or attached objects. `"keep"` preserves the donor's setup.

The call validates the candidate project build before it saves the
fork-scoped tag and scenario items. It returns the palette index and the
new placement indices. Use `project.build` to write the revised map.

Scenario edit recipes can set the scenery placement's `unique_id`,
`origin_bsp_index`, `object_type`, `source` and `editor_folder_index` fields.
Use a distinct ID for each added row and object type 6 for scenery.

### Block-out

Provider `api/blockout_doc.rs` (feature `blockout-build`). Tests: `api/tests/blockout_doc_tests.rs`.

| Method | Answers |
|---|---|
| `blockout.gauges {at?}` | the figures read from the base map's biped and vehicles (jump velocity, stand and crouch height, radius, slope, max speed), what jump and Warthog sizes they allow, and the overlay at `at`; gravity, step and vehicle width, height and turn are null with `needs` until `blockout.measure` is given them |
| `blockout.measure {...}` | records measured gravity, step and vehicle sizes for the session |
| `blockout.get` | the open map's block-out document |
| `blockout.build {doc?}` | builds the document to a brushed structure and collision and answers the report (faces, buried faces, problems) |
| `blockout.mode {on?, map?, select?}` | turns block-out mode on or off, picks a brush, and answers the mode, the package, the brush count, the grid, whether the gauges are read and the Draft preview of the last build; while it is on the window's Undo and Redo take the document's steps |
| `blockout.add {kind \| shape, size?, at, yaw?, form?, faces?, group?, param?, id?}` | adds a brush at the end of the document (`kind`: box, floor, wall, ramp, stairs, platform, cover, pillar, arch, rock, water; the `water` kind is `form: water` unless a form is given; `form` structure, piece, clip, cut or water; `faces` roles floor, wall, ceiling, trim and water); answers `{id, name, brush, verdicts, preview, waits}` |
| `blockout.set {id, ...}`, `blockout.remove {id \| group}` | changes a brush, or removes one or a group; answers the brush or the ids removed, with `preview` and `waits` |
| `blockout.place {tool, from, to?}`, `blockout.group {ids, group?}`, `blockout.move {id \| group, by, whole?}` | a brush tool's gesture (what the pointer makes; snaps apply), brushes put in or out of a group, a brush or group moved; each one undo step, answered with `preview` and `waits` |

Each of `add`, `set` and `remove` is one undo step, writes `blockout.yaml` before it counts, and rebuilds the Draft preview (`blockout_build::build`); the map is rebuilt by `blockout.build`. Provider `api/blockout_edit.rs`; tests `api/tests/blockout_edit_tests.rs`.

A bad document is `INVALID_PARAMS`, an unpicked `starter/<name>` material or no source is `REFUSED`, no map `NO_DOCUMENT`, a failed build `FAILED`.

### Structure

A mesh file in as a map's structure, and a structure BSP out as a GLB ([structure-import.md](../structure-import.md)). Provider `api/structure.rs`; tests `api/tests/structure_tests.rs`.

| Method | What it does |
|---|---|
| `structure.import {file, title?, base_environment?, map?, placements?, kind?, template?, scale?, up?, max_picture?, replace?, bake?}` | builds a map whose structure is the `.glb`, `.gltf` or `.obj` `file` (metres, one cluster of at most 65,535 drawn vertices); a material takes the base map's shader of its name, else the file's picture, else the dev ruler with a row in `imported.problems`. For a new map, `base_environment: true` retains the first sky and scenery palette of the base without its placements. With `map` (made by `map.new`) the package's structure is replaced and its scenario kept (`placements`: `keep`, the default) (the level as it was is kept whole as `before`, for `map.bring_back`: the window asks first, the call does not), or the package is built again from its template (`template`) in the place of the old one, which is kept (`replaced`, `map.bring_back`); the level is lit flat, and with `bake` (default true) Studio's GPU bake of BSP 0 starts at the Bake button's tier; waits for the build, not the bake, and answers `{map, dir, map_id, scenario, opened, imported, bake, replaced, before, seconds, timings}`, `seconds` the wall time with the file read in it, `timings` a row `{stage, seconds, count}` a stage (Timings in [structure-import.md](../structure-import.md#timings)) and `bake` being `{job}` (read it with `lighting.bake.result`) or `{skipped: "<why>"}` (not asked, the bake gate refuses the map, a bake is running, or no `h2` runs the job); a skipped bake leaves the import standing |
| `structure.get {map?}` | the package's `sources/<map>/structure.yaml` as `document`, and `imported`, the report's import section |
| `structure.export {file, bsp?, collision?, portals?}` | writes structure BSP `bsp` (default 0) of the open map, as saved on disk, to a `.glb`: metres, Y up, each distinct shader a material named by its tag path with its base map as the picture; `collision` and `portals` (default true) leave the collision geometry and the portals out when false, and a non-boolean is `INVALID_PARAMS`; answers `{file, bsp, meshes, triangles, drawn_triangles, collision_triangles, portals, materials, pictures, bytes, notes, seconds, timings}`, `triangles` the scene's total and the three counts what the export carried; `timings` has `read`, `export`, `write` and `total` |
| `structure.pack {}` | the structures of the [player's own pack](../structure-pack.md), built by `h2 structures pack`: `{dir, structures: [{key, name, from, part_of, style, kind, tags, state, size, triangles, holes_left, joints, things, missing, picture}]}`. Cuts of a whole level are left out: `structure.levels` has those |
| `structure.placed {map?}` | the structures that stand in a package: `{map, path, structures: [{id, key, name, file, at, turn, played, cuts, things}], waiting, built}`, `file` a building's own file, `waiting` the same list as moved in the window and not built yet, or null, `built` what the last build brought and left out |
| `structure.place {map?, add?, move?, remove?, renew?, bake?}` | adds (`[{key, at, turn?, played?}]`), moves (`[{id, at?, turn?, played?}]`) and removes (`[id]`) structures in one build of the package's map, or changes nothing; `renew` takes the pack's cut of those that stand there; answers as `structure.import` does, with `added` (the new ids) and `built`. The built map is marked [built from the player's disc](../structure-pack.md#built-from-your-disc). What is more than a map can hold stands there and is not built: `built` is null and `over` has each limit that is passed |
| `structure.levels {}` | the [whole levels](../whole-levels.md) that can be placed, a row for each structure BSP: `{levels: [{key, name, level, game, bsp, in_pack}], reading, notes}`. While `reading` is true more rows follow: ask again. `notes` says which levels did not open |
| `structure.slice {ids, plane, preview?}` | cuts what stands in the open map along `plane` (`{at, normal}`) into two things each, in one undo step: `{map, parts: [[id, id]], missed, sides, stage}`. The first of a pair is in front and keeps its number. `preview` cuts nothing and gives `sides`, the triangles in front and behind |
| `structure.edges {id}` | the [open edges](../whole-levels.md#open-edges) of a thing, the largest first: `{map, id, edges: [{edge, at, size, near}]}`, `near` the open edge it would be bridged to (`{id, edge, apart, up}`) or null. `edge` is good until the map changes |
| `structure.join {id, edge, fill?, preview?}` | bridges that edge to the one it is near, or with `fill` closes it, as a small thing of its own in one undo step: `{map, name, between, faces, materials, made, stage}`. `preview` makes nothing and `made` is null |
| `structure.limits {map?}` | what the map would take, counted without building it: `{map, fits, triangles, limits: [{key, what, value, max, over, said}], said}` |

`building.*` makes buildings out of the disc's whole structures, changes one in hand and stands it in the open map: [building-tool.md](../building-tool.md#in-studio). Provider `api/building.rs`; tests `api/tests/building_tests.rs`.

`structure.pack` is `NO_DOCUMENT` with no pack, and so is `structure.place` when it adds a structure of one. `structure.slice` is `INVALID_PARAMS` for an id that is not there or a plane that is none, and `REFUSED` when the plane meets none of them or the shape of one does not read. `structure.edges` and `structure.join` are `INVALID_PARAMS` for an id that is not there, and `structure.join` is `REFUSED` for an edge that is not open or has nothing near it to be bridged to. `structure.place` is `INVALID_PARAMS` for a key or an id that is not there, and `REFUSED` for a package with unsaved edits or one `map.new` did not make, a pack with a structure cut another way than the map has it, no open source or a build that is running.

`structure.import` is `REFUSED` when no source is open, the package was not made by `map.new`, the open package has unsaved edits, a build is running or a package of that name exists; `INVALID_PARAMS` for a file that cannot be read or a bad param; `FAILED` when the build fails. `structure.get` and `structure.export` are `NO_DOCUMENT` with no `structure.yaml` or no open map. `structure.export` is `REFUSED` for a map that holds something [built from the player's disc](../structure-pack.md#built-from-your-disc).

### Join

What goes between two things of the open map ([whole-levels.md](../whole-levels.md#join)). Provider `api/join.rs`; tests `api/tests/join_tests.rs`. A side is a rough area, `{id?, points?, within?, faces?}`: `id` of `structure.placed`, or without it the level's own structure. `id` alone is all of that thing.

| Method | What it does |
|---|---|
| `join.look {from, to}` | what the two are joined at: `{from, to, frame, counts, materials, with}`. `frame` is what shapes are given in, `counts` how many points would be sent, `with` the program that would be asked and who receives it |
| `join.straight {from, to}` | what goes straight across with no model asked, as `option` |
| `join.check {from, to, answer}` | checks `answer` (`{name, shapes: [{what, from, to, size, slope, material}]}`) as a model's is checked, as `option`: `ends` says what is left at each side |
| `join.make {from, to, words, send?, with?, confirm?}` | asks the person's own Claude, Codex or Ollama for four, and answers `{run}` at once. A tool call of the assistant waits for the person, as other paid ones do |
| `join.result {}` | the last four, whoever asked: `{run, working, with, options: [{state, name?, shapes?, ends?, why?}]}` |
| `join.stop {}` | ends those that are not in |
| `join.keep {option}`, `{from, to, straight: true}` or `{from, to, answer}` | stands one in the map as one thing, one undo step: `{id, name, stage}` |

`join.look`, `.straight` and `.check` change nothing. A side that holds no face, two that meet already, an `id` that is not there and a second `join.make` while four are made are `INVALID_PARAMS`. Shapes that do not pass, and an option that is not in, are `REFUSED` with the reason. `join.make` is `REFUSED` with `data.error: "ai.disc_upload"` when a side is of a disc or `send.picture` is true.

### Water

The World's Water tool on any open level ([water.md](../water.md)): the pointer and these calls are the same functions (`app::water`).

| Method | Does |
|---|---|
| `water.tool {on?, picker?, look?, select?, style?, new_style?, built_in_style?, shore?, level_shore?}` | `shore` (`kind`, `foam`, `reach`, `clear`) is how the selected water meets its bank, `level_shore` how all of it does ([The shore](../water.md#the-shore)). `on` toggles the tool, `picker` opens or closes the look dialog, `look` sets the look for new water and the selected placed surface. `select` picks a placed or built-in id, or `""` clears selection. `style` applies to the selected surface. Use `new_style` separately for future rectangles or `built_in_style` separately for all listed built-in parts in a single undo step. Each accepts `original`, `halo1`, `halo2` or `halo3`. `built_in_style` also accepts `freshwater` for depth-dependent clarity with the level’s own textures. Each `built_in` row says its `style`, `original` with none in the package. Returns the state. |
| `water.list {}` | `surfaces` (`{id, rect [x0, y0, x1, y1], height, look, style}`, world units), `built_in` (`{id, look, centre, style, loaded_style}`, read from the level's tags, or listed by a running game for the area it is in; with package style and the last style reported by the game, null without one), `selected` (placed), `builtin_selected`, `source` (`placed`, `built_in` or null), `style` (the picked water's), `new_style` (future rectangles), `looks`, `look`, `package`, `file`, `reload`, `off` (why water cannot be placed now), `can_undo`, `can_redo` |
| `water.add {rect, height, look?, id?, style?}` | Places the rectangle and saves its style in one undo step. The style defaults to `new_style`. The package write precedes the game reload. |
| `water.set {id, rect?, height?, look?}`, `water.remove {id}` | change or delete a surface, one undo step each |
| `water.looks {}` | the level's own water looks, then `plain`; `current` is the look new water takes |
| `water.apply {}` | asks the game to load the world again now |

No level open is `NO_DOCUMENT` with the Water row's words; a rectangle under 0.05 world units a side, a number out of range, a repeated id, a look, surface or built-in water the level lacks, a selected style with nothing picked, or a bulk style with no listed built-in surfaces, is `INVALID_PARAMS`; a package that cannot be written is `REFUSED`. The game's side is `water.state` and `water.reload` ([agent-api.md](../../../extensions/agent/agent-api.md), "water").

### Path

The World's Path tool on any open level ([studio-path-tool.md](../../../tools/path-array/studio-path-tool.md)): the pointer, the panel and these calls are the same functions (`app::path_tool`). Provider `api/path.rs`; tests `api/tests/path_tests.rs`.

| Method | Does |
|---|---|
| `path.tool {on?, select?, point?, through?, smooth?, recipe?, pieces?}` | `on` takes the tool or puts it away, `select` picks a placed path by id (`""` picks none), `point` picks a control point. `through`, `recipe` and `pieces` change the path in hand: a new one waits for **Place**, a picked one is written at once as one undo step. Returns the state, with `off` saying why the path cannot be placed. |
| `path.list {}` | `paths`: each path's `id`, `recipe`, `pieces`, `placed` (`{block, index}`, in order along the curve) and `missing` (pieces deleted by hand) |
| `path.preview {id?, through?, smooth?, recipe?, pieces?}` | fits a path and writes nothing: `count`, `length`, `placements`, `budget` a block and `off` |
| `path.add {id?, through?, smooth?, recipe?, pieces}` | places the pieces along the curve, one undo step |
| `path.set {id, through?, smooth?, recipe?, pieces?}` | changes the fields given and places the pieces again, one undo step |
| `path.remove {id}` | removes the path and its pieces, one undo step |
| `path.bake {id}` | forgets the recipe and keeps the pieces. The scenario does not change, so Undo does not bring the recipe back. A recipe already in the map's file leaves the map unsaved until `doc.save` |

`through` is `[[x, y, z]]`, a smooth curve through the points (`smooth: false` for straight lines); `recipe.points` gives the handles, tilt and scale as well, and the two are not given together. A piece is `{block, palette?, length?}` or `{tag, block?, length?}`, an item of the level's palettes; `length` defaults to the model's.

No level open is `NO_DOCUMENT`. A recipe that cannot be fitted, an unknown field, path, point or piece, and a taken id are `INVALID_PARAMS`. A write is `REFUSED` in Forge mode, when nothing fits on the path, or when a block cannot grow or hold as many; the level and the path stay as they were.

### Ground and Paint

The World's Ground and Paint on any open level ([ground.md](../ground.md), "In the editor"): the pointer, the panes and these calls are the same functions (`app::terrain`). Provider `api/terrain.rs`; tests `api/tests/terrain_tests.rs`.

| Method | Does |
|---|---|
| `terrain.state {offers?}` | `ground` (`{at, blocks, size, of, z, water, layers, steps, last, holes, cannot_climb, counted, in_map}`, `in_map` whether the built map has it as it is), null where the level has no sheet; `plate`, the floor plate a ground can take the place of; `opening` and `running`, how far a file, weather or new ground is; `problem`, `game_refused`, `built_stays` (why the running game still draws the ground its map was built with); the tool in hand. `offers` adds what a ground can be made of (`{material, title, kind, from}`, `from` the level it is of) by the names Paint takes |
| `terrain.at {at, radius?}` | `z`, `normal`, `slope` in degrees, `layer`, and the `shape` within `radius` (6) |
| `terrain.new {at?, blocks?, z?, look?, replace?, take_plate?}` | lays a level sheet: `at` the lattice cell of its south-west block, a block 32 units. With nothing given it goes under all of the level. It wears `look`, `grass_and_rock` unless given; `none` leaves it plain. `replace` throws an old sheet away, which Undo does not bring back. `take_plate` puts it in the floor plate's place |
| `terrain.take_plate {}` | takes the floor plate away from under a ground that is there, and stands what was on it on the ground ([ground.md](../ground.md#what-stands-on-it)): `{taken}` |
| `terrain.build {}` | builds the ground into the open map and opens it again, the scenario as saved. `NO_DOCUMENT` when the map is not one `map.new` made, `REFUSED` with unsaved edits (`doc.save` first: what the ground carried along is an edit) |
| `terrain.do {ops, name?, things?, swap_teams?, volumes?, squads?}` | 1 to 64 changes ([ground.md](../ground.md#operations)) as one undo step: all go in or none. An `erode` or `regenerate` goes alone and runs a step a frame. `name` is what Undo calls the step, a run's too. With `things`, a `mirror` stands what is on the kept half on the other half as well ([ground.md](../ground.md#mirror)), red and blue changed over unless `swap_teams` is false, and trigger volumes and squads with `volumes` and `squads`. The reply's `things` counts what was `copied`, `taken` off the other half, `left_out` (hills), `flocks_left_out` and `kept` (volumes and squads a script may name), the same of `water`, `buildings` and `brushes`, and `stays` says what does not go along and why. `caves_left_out` names caves with no room on the other half |
| `terrain.look {look}` | `grass_and_rock`, `island`, `sand`, `desert`, `snow` or `forerunner_floor`, of the ground and cliffs the disc's levels have ([ground.md](../ground.md#what-it-is-made-of)); `missing` is what it would use as well |
| `terrain.cave {path?, width?, height?, end?, room?, deeper?, rough?, id?, fill?}` | digs a cave along `path`, from its opening inwards ([ground.md](../ground.md#caves)), ending in a `chamber`, a `wall` or another `opening`; `id` digs that one anew. With `fill` it fills in what is near `path`, or all of `id`. `ground.caves` of the reply: `{id, width, height, room, length, openings, lets_in, roof_gone, in_map}`, `lets_in` for the player and each vehicle, null where that is not known |
| `terrain.adjust {handle, to}` | drags a handle of the last step to a place ([ground.md](../ground.md#handles)): `start`, `end`, `start_height`, `end_height`, `place`, `turn` or `height`, and of a cave `point_1` and on, `width`, `depth` and `room`. `terrain.state` lists the `handles` there are and where. It stays one step |
| `terrain.resize {west?, east?, south?, north?, dry_run?}` | adds so many blocks of ground at each side, or below 0 takes them away ([ground.md](../ground.md#larger-and-smaller)): `{at, blocks, size, loses, running}`. `loses` is what goes: `blocks`, `caves` and `openings` by name, and how many `things` would stand over nothing. With `dry_run` it only says so |
| `terrain.again {}` | what the last step made, from the next seed and in its place: new ground, weather, a cave's rock, a noise or cliff stroke. It stays one step |
| `terrain.undo {redo?}`, `terrain.stop {keep?}` | takes a step back or does it again; ends weather or new ground there, keeping what is done unless `keep` is false |
| `terrain.tool {hand?, tool?, size?, strength?, soft?, layer?, things?, picked?}` | what the pointer holds and how it is set, for Ground or Paint. A refusal changes nothing |

No level open is `NO_DOCUMENT`. A change that does not read or that the ground cannot take, and a place off the sheet, are `INVALID_PARAMS`. No sheet, a sheet already there, and something else under way are `REFUSED`.

### Sky and water of a level

The sky and the water the open level has of its own ([water-and-sky.md](../water-and-sky.md#in-the-editor)). Providers `api/level_sky.rs` and `api/level_water.rs` (state `app/environment/`); tests `api/tests/level_sky_tests.rs`, `api/tests/level_water_tests.rs`.

| Method | Does |
|---|---|
| `level_sky.state {hour?, dials?}` | `sky`, null on a level with none; `built` (`given` for a level of the disc whose package has it, `never` for one with no sky tag, `yes`, `no`, `drawing`); the `light` at `hour`; `notes` of what a build leaves out, `missing` pictures, and `shows`, how far the game draws each part. `looks` and the `look` the level has. `before` is the weather and hour before the last change, and `dry` what stays dry under roofs while something falls. `dials` lists every number and colour by name |
| `level_sky.start {preset?, look?}` | gives the level a sky, from a preset or plain; or a ready-made look: a sky with its clouds, and mist, as one undo step ([the looks](../design/skybox.md#ready-made-looks)) |
| `level_sky.do {ops}` | 1 to 64 changes as one undo step: all go in or none |
| `level_sky.weather {weather?, amount?, hour?, words?, locked?}` | a weather in one undo step: clouds, sun, sky light, fog, wind, rain, snow or ash, lightning, sound and hour ([weather in one pick](../sky-weather.md)). `words` such as "raining at dusk" say it instead; answers what the level `is`, the `rows` that changed and `notes` with the words it did not know |
| `level_mood.list {}` | `moods`, twelve looks for a whole level, and the `rows` one sets, each with how an original Xbox has it ([moods](../level-mood.md)) |
| `level_mood.state {}` | the `mood` the level has, null for none, how `strong`, the `mix`, and each of the `rows`: what it `says`, whether it is `locked` or was `changed` by hand, and why it is `off` |
| `level_mood.set {mood?, strong?, mix?, share?, locked?}` | a mood in one undo step: hour, sun, sky light, clouds, fog, weather, wind, water, sound and picture. The level keeps its own sky. `mood: null` takes it off; without `mood` the one there is takes the other values |
| `level_mood.words {words}` | the same by words, such as "moody at dusk with a rough sea" |
| `level_mood.adjust {tint?, temperature?, brightness?, lamps?, contrast?, colour?}` | how the mood treats the level's own sky, its lamps and its picture, by hand |
| `level_mood.keep {name?}` | keeps how the level looks as a [mood of the person's own](../level-mood.md#your-own). Answers its `mood` and `name`; `level_mood.list` has it in `own` |
| `level_mood.rename {mood, name}`, `level_mood.remove {mood}` | names one of those or takes it away, with no level open too |
| `level_mood.give {give?}` | has the level's mood wait for the level opened next, or no more. `waits` of the state says which does |
| `level_sky.picture {file}` | puts a PNG or JPEG in the package and answers the `name` the sky calls it by |
| `level_sky.drop {}` | takes the sky away; its pictures stay |
| `level_sky.undo {redo?}` | the last change of the sky, the water or the light |
| `level_water.state {}` | `water`, the ground's `level`, the `bodies` as they lie with their size, depth and notes, `needs_ground` (lakes and rivers with no sheet to lie on), `looks`, `shows` |
| `level_water.do {ops}` | 1 to 64 changes as one undo step. The height of the level is the ground's: `terrain.do` |
| `level_water.of {of?}` | whose all of the level's water is, and the water made next: `halo1`, `halo2` or `halo3`, in one undo step ([Water of](../water-and-sky.md#water-of)). Without `of` it reads. Answers `all`, `next`, `listed` and what was `said` |
| `level_water.look {id?, look?, all?, strong?, mix?, share?, words?, locked?, with_mood?}` | how the level's own water looks, as the [Water pane](../water-and-sky.md#how-it-looks) sets it: a look, how strong it is and a second one mixed in as one undo step, or `words` such as "rough and dark". `locked` names the parts a look leaves alone, `with_mood` whether it goes with the level's mood. With only `id` it reads. Answers the `look`, `strong`, `mix`, `mood`, `changed`, `locked`, `with_mood` and why it is `off` |
| `level_water.select {id?}` | Pick a named body in the Water inspector or omit `id` to clear the selection. Returns `selected`. |

No level open is `NO_DOCUMENT`. A change that does not read, or that the document cannot take, is `INVALID_PARAMS`. A level with no sky, and a document whose file does not read, are `REFUSED`.

### Fog and mist of a level

The air of the open level and the mist over it ([design/fog.md](../design/fog.md)). Provider `api/fog.rs` (state `app/level_fog.rs`); tests `api/tests/fog_tests.rs`. Colours are 0 to 1 as a screen shows them, distances are world units.

| Method | Does |
|---|---|
| `fog.state {}` | `air`: whose it is (`level`, `document` or `sky`), its fogs `near` and `beyond`, and the `sight`; the `mist`, and the `mist_hour` it is shown at; the `places` mist stands in, and the `picked` one; whether it `mist_waits_for_build`; the package it is `kept_in`; `like`, what sheets can look like; the `ground`; `presets`; and why the air, the mist or its `body` cannot be changed (`air_refused`, `mist_refused`, `volumes_refused`), and what a game leaves out of the `places` on this level (`places_in_game`, null where it draws them); how much of the fog the picture has (`view`, `view_shown`, `game_view_refused`) |
| `fog.preset {name}` | a preset's air and mist, one undo step |
| `fog.air {near?, beyond?, sight?, as_it_came?}` | changes what is given of either fog, `false` takes one away; `sight` scales both so that one sees so far; `as_it_came` gives the level its own again |
| `fog.mist {height?, colour?, sight?, amount?, at?, hidden?, deep?, thickest?, sheets?, body?, off?}` | lays mist or changes what is given of it; `off` takes it away. The first four are one value or `{keys: [{at, value}]}`; with `at` a value is a key at that hour |
| `fog.place {name, shape?, floor?, ceiling?, on_ground?, edge?, soft?, colour?, sight?, amount?, at?, body?, keeps_out?, hidden?, near?, rename?, off?}` | puts mist in one place or changes what is given of it. A new `name` takes a `shape`, `{rectangle: {at, size, turn}}`, `{round: …}` or `{outline: {points}}`. `keeps_out` keeps the other mist out of it. `rename` and `off` go with nothing else |
| `fog.fill {at, near?}` | fills the low place `at` [x, y] is in up to its brim, and picks it |
| `fog.brush {dabs, size?, name?, thin?, near?}` | paints on the mist `name`, or new mist with none; `thin` paints it away, or with no `name` a place that keeps mist out. 2048 dabs at most |

| `fog.order {name, row}` | puts a mist at `row` of the list, counted from 0 at the top. It changes the list alone: mists that meet add up |
| `fog.view {view?, way?}` | sets how much fog the picture has (`all`, `game` or `off`) or takes a Fog toolbar action (`air`, `box`, `round`, `draw` or `hollow`). `fog.state` answers `view`, `view_shown` and `way`. `game` is `REFUSED` where the game shows all of it, with the words of `game_view_refused` |

Undo is `doc.undo`, and `level_sky.undo` for the air of a map made here by itself. Save (`doc.save`) puts it in the package. A map made here keeps its mist as it is changed, as it does its sky.

No level open is `NO_DOCUMENT`. A level saved as a file of its own, sheets on a level with no drifting fog, and `body`, `fog.place`, `fog.fill` and `fog.brush` under Retail's lighting, which draws no volumes are `REFUSED`.

### Skybox

The pieces of a level's sky, and the game's own skies to take them from ([design/skybox.md](../design/skybox.md)). The document is `level_sky.*`'s: its numbers change with `level_sky.do` and its steps go back with `level_sky.undo`. Providers `api/skybox.rs`, `api/skybox_list.rs` and `api/skybox_place.rs` (state `app/sky_scene.rs`, `app/sky_list.rs` and `app/sky_place.rs`); tests `api/tests/skybox_tests.rs`.

| Method | Does |
|---|---|
| `skybox.library {map?, sort?, find?}` | the disc's `maps`; with one, its `skies` and every piece of them as `{cut, name, sort, triangles, bits, size, at, adds, moves, picture}` |
| `skybox.open {map?, sky?}` | one of the game's skies as a document of pieces, and `notes` of what did not come across; nothing changes |
| `skybox.take {to, map?, sky?, keep?, light?, fog?, name?}` | that sky, or its layers `keep` with or without its light and its fog, for the `level` in place of its own, `over` what is there, or among `mine` as `name` |
| `skybox.mine {do?, name?}` | the maker's own skies, for any level: list, keep the level's, wear one, remove one; `files` are what each names |
| `skybox.view {from?, look?, across?, orbit?, far?, stand?, hand?, pane?, day_below?, window?}` | what the Skybox screen shows, for `shell.capture`: from the level or from outside and which way, the hand, the pane in front and the window of the game's skies. Set `pane` to `layers`, `picked`, `sky`, `history`, `day` or `pieces`. History shows the Sky tool's Undo and Redo steps. Set `day_below` to show The day under the right pane alongside the pieces library at the foot. With nothing it is only read |
| `skybox.pieces {hour?}` | the level's pieces in the order they are drawn: where each is seen, how far off, how wide, how strong, or why it is `missing` |
| `skybox.add {cut? \| mesh? \| retail?, azimuth?, up?, distance?, order?, id?}` | puts a piece in as one undo step and answers its `id`. `retail: {map, sort?, find?}` takes the first matching disc piece in `skybox.library` order |
| `skybox.split {id}` | makes a piece one for each of its separate bits, one undo step; answers their `ids` |
| `skybox.mesh {file}` | puts a `.glb` in the package and answers the `name` a piece calls it by |
| `skybox.render {azimuth?, up?, across?, eye?, size?, hour?, marked?, out?}` | the sky as a PNG, as the game draws one |
| `skybox.pick {at, azimuth?, up?, across?, eye?, size?, hour?}` | the pieces at a pixel of such a picture, the nearest first |
| `skybox.list {}` | all that is in the sky, the nearest first, with what is hidden, picked and left out; the clouds of the level's `clds` tag, on a level whose sky has none of its own, are first and have no `id` |
| `skybox.select {ids?, depth?, show?}` | picks layers, `depth` those of the level's `clds` tag; `show` brings the Skybox screen with the list in view |
| `skybox.arrange {do, ids?, row?, name?}` | nearer, further, to, hide, show, only, show_all, duplicate, remove, rename or other_side, one undo step |
| `skybox.turn {what, round?, up?, ids?}` | turns the sun, the whole sky or what is picked, as a drag over it does |
| `skybox.copy {ids?}` | layers as the `text` Copy puts on the clipboard |
| `skybox.paste {text}` | puts them in this level's sky, before what is picked |
| `skybox.layer {id}` | where one layer is seen (`azimuth`, `up`, `away`), how `wide` and `tall`, and in `in_game` what a built sky does not do of it |
| `skybox.put {id, azimuth?, up?, away?}` | puts it there; what is left out stays |
| `skybox.size {id, wide?, tall?, times?}` | makes it so large, or so many times as large; with one of `wide` and `tall` it keeps its shape |
| `skybox.face {id, on}` | has a piece turn to the eye wherever it is put |
| `skybox.check {}` | whether it `fits` in a sky the game draws, or `refused` and why, and `notes` of what a build leaves out |

No level open is `NO_DOCUMENT`, but for `skybox.library`, which needs a disc and no level. No disc, no sky of the level's own, and a map, a piece or a file that is not there are `REFUSED`.

### Palettes

What a level can be filled with, from every map on the owner's disc ([level-palettes.md](../level-palettes.md)): `palettes.list`, `palettes.similar`, `palettes.favourite`, `palettes.saved` and `palettes.read`. The first call reads the disc in the background: `reading` `{done, total, map}` says how far it is, and is null once the catalogue is kept. An entry's `id` is an item's `tag` in `place.scatter`, which brings in what another map holds ([editor-scenario.md](../editor-scenario.md), "The brush" and "From another map"). Providers `api/palettes.rs` and `api/place.rs`; tests `api/tests/palettes_tests.rs`, `place_tests.rs` and `place_bring_tests.rs`.

### Halo 1 and Halo 3

What the other games have to place, off the owner's own discs ([other-games.md](../other-games.md)). `place.scatter` and `place.brush` place a ready one by its `id` with `bring: true`.

| Method | Answers |
|---|---|
| `other_games.list {game, kind?, state?, text?, offset?, limit?}` | the things, each `ready`, `on_disc` or `broken` with why; every kind's count; `missing`, why there is nothing; `converting`, how far the disc is. `reading` is true while the first read runs |
| `other_games.take {game, id}` | `took`: `in_hand`, `brought` (a character, into the package) or `converting` (its source first, then in hand) |

### A level's picture

The picture, the name and the description the game lists the open level by ([level-picture.md](../design/level-picture.md)). Provider `api/level_picture.rs` (state `app/map_picture.rs`); tests `api/tests/level_picture_tests.rs`. All but `render` answer what `get` does.

| Method | Answers |
|---|---|
| `level.picture.get {}` | `name`, `description`, whether the picture is its `own`, its `size`, the `package` changes go in, whether there is an `older` one to put back, why it is `fixed`, and the `frame` |
| `level.picture.frame {on?, at?, tall?}` | the frame over the World, put up, placed or put away. `frame.wait` is null once `set {view: true}` can take what is in it |
| `level.picture.set {view? \| file? \| back? \| clear?}` | the picture from the frame, from a file, the older one, or none. One undo step |
| `level.picture.words {name?, description?}` | the words, `REFUSED` over 31 and 127 characters. One undo step |
| `level.picture.render {shape?, out?}` | the game's `select` and `lobby` screens with the level on them, as PNGs. `REFUSED` with no disc image open |

### Plan

A block-out's plan, `sources/<map>/plan.yaml`, the Plan bench's draft (a calibrated sketch and marks staged over it, [concepts.md](../concepts.md#flow-1-sketch-to-block-out)), and the proposals the generator makes of either ([blockout.md](../blockout.md#the-first-cut)). Provider `api/plan.rs` (state `app/blockout_plan.rs` and `app/plan_draft.rs`, generator and calibration `plan_gen`); tests `api/tests/plan_tests.rs` and `api/tests/plan_draft_tests.rs`.

| Method | Answers |
|---|---|
| `plan.get {map?}` | the plan, or null, and its path |
| `plan.set {plan, map?}` | writes the plan (an object or its YAML text); answers the marks it `makes`, `unsupported` and `unread` |
| `plan.check {plan?, map?}` | `ok`, or `refused` naming the mark and field; the marks it would leave and the brushes it would change; keeps nothing |
| `plan.underlay {image?, scale, origin?, turn?, draft?, map?}` | sets the package's draft's sketch: a PNG or JPEG of at most 4096 pixels a side, staged as a PNG under `<data>/workspace/plan/<map>/`, and its calibration (below); answers the draft |
| `plan.sketch {draft, grid?}` | the gridded sheet an agent reads: the sketch with a labelled line every `grid` world units (default 1); its path, `image_digest`, the `transform` and the sketch's world `corners` |
| `plan.draft {draft?, plan?, map?}` | the package's draft, made when it has none; `plan` stages its marks. Answers `{draft, digest, lineage, approved, review, underlay, plan, makes, unsupported, unread, undo, redo}` (`undo`, `redo`: the draft's marks steps) |
| `plan.place {op?, kind?, tip?, from?, to?, outline?, points?, at?, id?, handle?, draft?, map?}` | one edit of the draft's marks, the operation a Plan tool gesture makes (`app/plan_marks.rs`): `op` `add` (default) a `region` (`from`, `to` a rectangle's corners, or an `outline`), a `path` (`points`) or a `point` (`at`) with `tip` and `id?`; `move` handle `handle` of mark `id` `to`; `tip`; `remove`. Points land on hundredths; the frame grows to hold the marks; a new cover, high-ground or footpath mark takes the study's sizes. Answers the draft and `mark` |
| `plan.generate {seed?, only?, draft?, map?}` | `{id, state}` at once, from the package's plan or the draft's marks; nothing is written |
| `plan.result {id?}` | the proposal (default the latest): `state`, its `draft` and `draft_digest`, `counts`, `changed` and those `brushes`, `unsupported`, `unread`, `conflicts`, the `receipt`, `check` (the candidate's build), `will_write`; or `refused` |
| `plan.accept {id}`, `plan.discard {id}` | writes the candidate to `blockout.yaml` with its receipt, `plan.receipt.json`, and for a draft's proposal its `plan.yaml` and, with a sketch, `sketch.png` and `sketch.yaml`, all as one undo step (answers `written`, `changed`, `preview`, `waits`), or drops it |

**Calibration.** `scale` is `{from: [column, row], to: [column, row], is}`: two distinct pixel centres inside the picture, row 0 at the top, and the world units between them. The lower-left pixel's centre sits on `origin` (default `[0, 0]`), image Y runs north, then the picture turns `turn` quarter turns anticlockwise about `origin` (`plan_gen::sketch`). A picture that does not decode or is too large, a pixel outside it, one pixel twice, a length that is not positive or a turn past 3 is `INVALID_PARAMS`.

**The read.** A draft the socket has touched is an agent's read (`lineage: agent`): `plan.generate {draft}` is `REFUSED` until the owner approves its digest (sketch, calibration and marks together) through `review.add {kind: "plan_read", target: {draft}}` and History. Any edit of the draft takes the approval away, a hand edit in the window included; `review.resolve` cannot give it. A draft drawn only in the window is hand-drawn and needs none. The draft, the sheet and the approval write no package file.

Accept is `REFUSED` when the proposal was refused, is already accepted or discarded, the block-out has changed since it was generated, or its draft has changed or lost its approval. A write that fails puts every file back; Undo and Redo restore all of them, and a file changed outside Studio since stops the step. A brush its mark made at the last Accept and a person has since changed or removed is never overwritten: the next proposal lists it in `conflicts`. An unknown proposal id is `INVALID_PARAMS`; no block-out document, plan or proposal is `NO_DOCUMENT`.

```sh
h2 studio plan.set '{"map":"boarding-lock","plan":"<plan.yaml text>"}'
h2 studio plan.generate '{}'                   # {"id":1,"state":"ready"}
h2 studio plan.result '{"id":1}'               # changed, unsupported, unread, check
h2 studio plan.accept '{"id":1}'               # then blockout.build

h2 studio plan.underlay '{"map":"boarding-lock","image":"/tmp/sheet.jpg","scale":{"from":[0,129],"to":[199,129],"is":19.9},"origin":[-10,-6.5]}'
h2 studio plan.sketch '{"draft":1,"grid":1}'   # the sheet to read
h2 studio plan.draft '{"draft":1,"plan":"<plan.yaml text>"}'
h2 studio review.add '{"kind":"plan_read","title":"Sketch read","note":"7 marks","target":{"draft":1}}'
h2 studio review.wait '{"id":1,"timeout_ms":600000}'
h2 studio plan.generate '{"draft":1}'
```

Tests: `starter-map/src/tests.rs` (the template, the coverage of every
mode, each piece's collision, the placements on an invented map, the
campaign AI) and `studio-proto/src/tests.rs` (the short form).

## Clanker training

`api/training.rs` over `app/training.rs` ([training.md](../design/training.md)).
The calls and the Bots and training page work on one state. Nothing plays
before `train.start`, `train.resume` or `train.compare`, and the rounds wait by
themselves while a game is played on the machine: `state` is then `held` and
`why` says so.

| Method | Input and result |
|---|---|
| `train.setup {maps?, game_type?, minutes?, bots?, side?, learner?, rival?, rewards?, moves?, tries?, rounds?, steps?, at_once?, name?, seed?}` | Reads or sets what the next run is asked to be. Answers the whole of it, `problems` that stop it, `rounds_a_step`, and `choices`: the maps, game types, rewards and numbers there are. All of a call is taken or none of it |
| `train.start` | Starts a run of it, as a job at the lowest priority. `REFUSED` while another trains |
| `train.pause`, `train.resume`, `train.stop` | Stops the rounds and keeps those that ended; goes on from them; ends the run at its last finished step |
| `train.status` | `{state, why, run, name, step, steps, of, rounds: {done, of}, under_way: {rounds, seconds}, rounds_an_hour, curve: [{step, reward, within, win}], moved, compare, watching}` |
| `train.step {step?, show?}` | A finished step: the clanker as it began, each try with its numbers and what it came to, the clanker it left, and the rounds to watch. `show` selects it and brings Numbers and Test match forward on Training |
| `train.runs`, `train.open {run}` | The runs on this machine, and one opened as it was left. `last` is the newest |
| `train.watch {step?, round?, play?, at?, speed?, kill?, close?}` | A round in the World: opened, played, held, gone to a second or to the `next` or `last` kill, closed |
| `train.save {name, step?}`, `train.models` | Keeps a step's clanker under `models/`, and lists those kept |
| `train.undo` | Undoes the last Keep or Setup change. A kept bot’s folder moves aside |
| `train.compare {a?, b?, rounds?, stop?}` | A player can be a skill, a kept bot ID or `step:20` for the bot after step 20. A step uses the open run’s settings. Other pairs use Setup. Each seed plays both sides. With no arguments this returns status and the frozen players, run, setup, seeds and result |
| `train.play {clanker, count?, team?}` | Seats a kept clanker in the paired game, by its `bots.add` |

`rewards` is `{reward: weight}` from -10 to 10 and changes only those named.
`rival` is a skill, a kept clanker or `itself`. A saved clanker is named by its
folder, `clanker-rusty`.

```sh
h2 studio train.setup '{"maps":["lockout"],"rival":"heroic","rewards":{"kills":0.5}}'
h2 studio train.start
h2 studio train.status
```

## Game type markers

`markers.*` (`api/markers.rs`, a provider) is the agent's view of the
shapes Studio draws for a game type's parts
([gametype-markers.md](../../../formats/game-markers/gametype-markers.md)): player spawns, the
netgame flags the game reads (flag, bomb, ball, teleporter, territory,
hill), item spawners and trigger volumes, all from the shared
`game_markers` set through `scenario_edit::marker_view`.

- `markers.list {kind?, layer?}`: every marker of the open map, whatever
  the layers show, as `{id, kind, layer, team, icon, use, position, facing,
  label, number, area, area_from, material, members, bounds, lines,
  triangles, colour}`, with `counts` by kind. `colour` is the marker's in the open
  map's palette: its multiplayer globals' team colours
  (`viewport::gameplay::map_palette`), the shared stand-ins where the map
  has none. `icon` names the drawing on the marker's plate
  (`respawn`, `crown`, ...; `null` for a volume) and `use` is a spawn's
  `respawn` or `start` (`null` for any other kind); `bounds`, `lines`
  and `triangles` describe the compact resting mesh in world space. `id` is the placement as `scenario.*` names it
  (`netgame_flags[3]`), or `volume[2]` for a trigger volume (one row a
  kind it draws as: trigger, kill, BSP switch); a hill of three or more
  corner flags is one row, `id` its first corner, `members` all of them,
  `area` the path of their hull and `area_from: "corners"`. `area` is
  written as the document writes it (floats as hex bits) and `area_from:
  "default"` marks a flag with no shaped area; `flags` is a goal sized by
  its identifier-1 flags, `rules` a race checkpoint and `scenario` a spawn
  zone, whose `id` is `respawn_zones[n]` or `initial_spawn_zones[n]`.
  `material` is `{shader, source, height, colour, note}` for an area: the open
  map's hill shader (`null` when it holds none), `game` where Halo 2 draws
  that boundary itself, in the game's own `colour`, and `nearest` where it
  stands in, and both in words, with what else an author should know: a goal
  flag no flag or bomb rule uses, a spawn zone whose height is the
  multiplayer globals'. `kind` is a name of
  `markers.render`'s `kinds`; `layer` one of `spawn_points`, `flags`,
  `netgame_items`, `trigger_volumes`, `kill_volumes`, `bsp_switches`. A
  name that is neither is `INVALID_PARAMS`. A flag of a type the game
  does not read has no row. `NO_DOCUMENT` with no map open.
- `markers.render {kind?, team?, teams?, form?, areas?, state?, use?, area?, view?, background?, size?, out?}`:
  the shapes drawn offscreen through the viewport's renderer on a floor
  grid, to a PNG under the cache directory's `studio/markers/`, never into
  a Git checkout (`REFUSED`). It needs no map and no disc. With no `kind`
  it is the contact sheet of every kind in red, blue and neutral (a kind
  of one fixed colour once); `team` (0 to 7) draws one, and `teams: "all"`
  draws all eight and neutral (the two together are `INVALID_PARAMS`).
  The edit form carries the team pips, team n drawing n + 1.
  `background` is `dark` (default) or `bright`, the floor a marker must
  read on. `form` is `edit`
  or `play` and draws that form alone; with none, the sheet has a block
  of rows a form, edit then play, and a kind with no play form (a spawn,
  an item spawner, a drop, a base, cover, a line) is an empty cell. The
  play form of a flag return is its capture plate. `use` (`respawn` or
  `start`) keeps one use of a spawn and is `INVALID_PARAMS` when no kind
  drawn is a spawn. Every plate turns about the upright to face the
  camera and grows past 8 world units of distance
  (`marker_view::mesh_turned`). `area` (`{radius, below?, above?}`,
  `{box: {half: [x, y]}, below?, above?}`, `{sphere: radius}` or
  `{path: [[x, y], ...], below?, above?}`, plain numbers; a sphere takes
  no `below` or `above`) replaces the area of a flag return, bomb goal,
  hill, territory, siege site or siege goal, and a refused area gives
  `Area::validate`'s sentence. A spawn is on the sheet twice, a respawn
  point and a starting location (`SpawnUse`). `areas` (`in_game` or
  `simple`) draws the kinds that cover ground as the level view draws them
  in that style (`gameplay_view::pack_dressed`), in place of the forms:
  `in_game` with the hill shader of the open map, and `material` is then
  `{shader, why}`, the shader's name or why the map lends none and an upright
  glow stands in. `state` is `rest`, `hover`, `selected`, `filtered` or
  `active`; with none, the sheet has a block of rows for each of the first
  three. `areas` with `form`, with a `kind` that covers no ground, or
  `state` without `areas` is `INVALID_PARAMS`. `view` is `angled`
  (default), `top` or `front`, +x to the right; `size` defaults to
  `[1280, 720]`. The answer is `{path, width, height, view, background,
  forms, areas, states, material, covered, kinds}`: `covered` counts the
  pixels that are not the corner's background, and each of `kinds` has its
  `form` or `state`, `icon`, `cell`, its
  `center` in pixels and its mesh's `lines`, `triangles` and `bounds`
  (`null` for an empty cell), and `pixels`, the pixels inside its
  projected box that differ from the same view drawn with no markers, so
  a picture is read against the list and a marker that does not show on a
  background is a number.
  `NO_GPU` where there is no adapter.
- `markers.area.set {id, area}`: sets the area of the netgame flag `id`
  (`netgame_flags[3]`) from `{radius, below?, above?}`, `{box: {half: [x,
  y]}, below?, above?}` (half lengths along the flag's own axes),
  `{sphere: radius}` (no `below` or `above`) or `{path: [[x, y], ...],
  below?, above?}` in plain numbers, or clears it with `null`
  (a missing `area` is `INVALID_PARAMS`). One undo step. Answers `{id,
  area}` as stored. `Area::validate`'s sentence is `REFUSED` and leaves
  the document as it was.
- `markers.area.convert {id}`: a retail hill's corner flag `id` becomes
  one flag with `Area::of_corners`' path, the other corners removed, in
  one undo step. Answers `{id, area, position}` of the kept flag; a flag
  that is not a hill's corner, or a hull `Area::validate` refuses, is
  `REFUSED`.

`view.layers` shows the markers' layers (`spawn_points`, `flags`,
`netgame_items`, the volume layers) and `view.snapshot` draws them.
The snapshot shows loaded item models over their spawn pads. Both
`markers.render` and the standalone viewport show spawn direction on the
pad and interpolate zone walls from their brighter foot to their faint
upper rim. The paired game's Forge view draws the player-biped hologram.

Studio's viewport draws the same handles on the selected flag's area as
the game's Edit area does (gametype-markers.md, "Studio"): a box has one
on each corner and one on each side, on the flag's axes; a sphere one on
its equator and one on its pole. A corner drag writes one area op with a
box, merged into one undo step.
`api/tests/markers_tests.rs` runs the list over the invented cache (each
block's kind, team, icon and use, a hill of corners, the volumes), the
refusals, the sheet with every kind in both forms, a box and a sphere
through `markers.area.set`, and a snapshot whose spawn pixels all lie in the
spawns' projected boxes.

## Block-out pieces

`blockout.*` is the content render and check of the Forge block-out
shapes ([forge-blockout.md](../../../extensions/forge/forge-blockout.md)); it is in
`api/blockout.rs`. Both methods need no map and no disc, and every
material is `Dev`. A definition is a canonical `name` (with its digest,
checked against a Dev definition's, or without it as
`<shape>_<x>x<y>x<z>_<param>`) or `shape`, `size` (`[x, y, z]` in
units) and `param` (steps, sides, voussoirs or seed); both refuse a
definition `PieceDef::validate` refuses with `INVALID_PARAMS`, the
sentence led by the param it is about (`shape`, `size`, `param`,
`name`).

- `blockout.render {name?, shape?, size?, param?, view?, pixels?, plates?,
  fit?, out?}`: the definition generated, built into the kit's render
  mesh in the dev view (`content_kit::blockout::mesh::build`) and drawn offscreen
  through the viewport's renderer to a PNG under the cache directory's
  `studio/blockout/` (never into a Git checkout: `REFUSED`). Each face is
  in its role's family colour (`dev_texture::Family`), its shell edges are
  dark lines, and each plate is drawn as the kit cuts it: a quad a run of
  texels of the glyph's cell in `dev_texture::font::font`. The ground
  is a floor with a grid every 64 units and a heavier line every 256,
  from the world's origin. `view` is `angled` (default: three-quarter,
  from the front and the +x side, from above), `top`, `front` or `side`.
  `pixels` is `[w, h]` (a piece 960 by 720, the sheet 3200 by 2000).
  `plates` false draws each plate's cells as the face's flat colour, so
  two renders differ only where a plate projects. The answer is `{path,
  width, height, view, name, shape, size, param, covered, piece_pixels,
  vertices, triangles, plates, grid_units}`: `covered` counts the pixels
  that are not the corner's colour, `piece_pixels` those that differ
  from the same picture with no piece, and each of `plates` has its
  `face`, `role`, `width` and `height` in units, the cell size `h`, its
  three rows of `text`, whether the viewer `visible` faces it, and its
  `center` and `bounds` in pixels. With no `name` or `shape`, the
  contact sheet: every structural piece of `forge_shapes::starter()` (a
  structural shape at each size the starter has), then three seeds of
  each natural shape, each family from the start of its own row. Each
  cell is its own picture at one camera angle, with the label under it:
  the canonical name without its digest, then the family and the digest.
  `fit` is `sheet` (default: one floor and one distance for every cell,
  so a size reads against the grid at the same scale in each) or `shape`
  (one scale a shape, so a small block is not a speck). The sheet's
  answer has the same fields summed, and `cells`: each cell's `name`,
  `family`, `shape`, `size`, `param`, `cell` (column, row), `rect` and
  `center` in pixels, `covered`, `piece_pixels`, `vertices`, `triangles`
  and `plates`. A sheet that leaves a cell under 96 by 132 pixels is
  `INVALID_PARAMS`. `NO_GPU` where there is no adapter.
- `blockout.describe {name?, shape?, size?, param?}`: the definition as
  text: `name`, `tag_path`, `digest`, `family` (`structural` or
  `natural`), `label` (the name a plate prints, in capitals with spaces),
  the shell's `faces`, `hulls`, `hull_points`, `volume` and `bounds` (world
  units), the dev mesh's `vertices` and `triangles` and its `parts` (a
  paint each: `tile:<role>` and `font`), and the `plates`: for each
  rectangular face the kit cuts one in, the face's `width` and `height`
  in units, its `role`, the cell `h` and the three rows of `text` that
  `dev_texture::label::layout` gives, with `metres` its second and third
  rows. `unplated` counts the faces with none (too small, not a rectangle,
  or a rock). The kit's `Cost` is not in it: it needs a map to lay the tags
  out in.

`api/tests/blockout_tests.rs` runs describe against `label::layout` and
the kit's mesh, the refusals, the sheet's items (every shape of every
family), and, where there is a GPU, a block whose two renders differ only
where its plates project and a sheet with every definition drawn.

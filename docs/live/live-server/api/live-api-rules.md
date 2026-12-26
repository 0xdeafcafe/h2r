# Live API: game types and game variants

Status: contract. Split from [live-api-content.md](live-api-content.md); the server is `crates/live/live-server`, in both homes.

## Game types

A game type is one `.rules` file: its rules, its `settings` and its
presets ([rules-presets.md](../../../formats/rules/rules-presets.md)), with
the files it `use`s. The workbench's tools sit under the same route
([rules-engine.md, "Workbench"](../../../formats/rules/rules-engine.md#workbench)).
The server compiles, verifies and runs them with the `rules` crate, in
both homes (`crates/live/live-server/src/rule_scripts.rs`, wire types in
`crates/live/live-proto/src/rules.rs`).

```text
POST /v1/game-types {source, modules, visibility}
  |                                        one game type, by IR hash
  |                                        (presets are not in the IR)
  +-- GET /v1/game-types/{hash}            source, modules, presets as variants
  +-- GET /v1/game-types/{hash}/h2variant  its own variant (from_script)
  +-- GET /v1/game-types/{hash}/presets/{name}/h2variant
  |                                        a preset's variant (from_preset)
  +-- DELETE /v1/game-types/{hash}         its author takes it down, presets too

POST /v1/game-types/h2variant {source, modules, preset}
                                           a file of a game type not published
```

| endpoint | authentication | result |
|---|---|---|
| `POST /v1/game-types/check` | none; rate-limited per client address | `{ok, hash, name, version, errors: [{line, col, message}], warnings?, report}` |
| `POST /v1/game-types/run` | as check | a trace, or `{ok: false, errors}` when the script does not build |
| `POST /v1/game-types/simulate` | as check | generated matches: `{ok, teams, summary, rows, match}`, or `{ok: false, errors}` when the script does not build |
| `POST /v1/game-types/ide` | none; rate-limited per client address, in a bucket of its own | one editor operation's answer, in LSP's field names (below) |
| `GET /v1/game-types/ide/legend` | none | `{legend: [...]}`, the semantic token types by index |
| `GET /v1/game-types/builtin` | a read | `{items: [{name, engine, source, hash, example, key?}]}`: the engine ports (`rules::builtin::ALL`, `example: false`), then the example scripts (`rules::builtin::examples`, `example: true`, with their `key` and their carrier as `engine`) |
| `POST /v1/game-types/h2variant` | none; rate-limited as check | `{id, file_name, bundle}`: a preset's `.h2variant`, or the script's own variant, of a game type not published |
| `POST /v1/game-types` | an account's token, `lxm: content.write` | 201 `{ok, saved: true, script}` for a new hash; 200 `{saved: true, script}` when its author publishes it again with another file or visibility; 200 `{saved: false, script}` when nothing changed |
| `GET /v1/game-types/{hash}` | a read | `{hash, name, version, author, gamertag, saved_at, position, presets, visibility, source, modules?, eligible, variants}`, unlisted ones too |
| `DELETE /v1/game-types/{hash}` | `content.write`, its author or an admin | `{ok: true, hash}` |
| `GET /v1/game-types/{hash}/h2variant` | a read | the script's own variant as a `.h2variant` (`application/json`, an attachment named after the script), of a published game type or a built-in; the game fetches it for a game type with no presets |
| `GET /v1/game-types/{hash}/presets/{name}/h2variant` | a read | the preset's `.h2variant` (`application/json`, an attachment named after the preset), of a published game type or a built-in |
| `GET /v1/game-types?author=` | a read; a `read` bearer names the caller | `{items: [...]}`, the author's game types newest first, each with its `presets` and `visibility`; `author` is a gamertag or xuid |

- From a terminal, `h2 rules publish FILE [--unlisted] [--server URL]
  [--as GAMERTAG]` makes this publish as a local account, and `h2 rules
  unpublish HASH` the delete
  ([rules-engine-security.md](../../../formats/rules/rules-engine-security.md)).
- A publish is `{source, modules?, visibility?}`: `modules` maps each file the source
  `use`s to its text, with the source at most 256 KiB in all (413 over
  it), and `visibility` is `public` (the default) or `unlisted`; an
  unknown field is 400. The other bodies are JSON with `source`, at most
  256 KiB. Check, run, simulate and `h2variant` share a bucket of 20 tokens per client address,
  refilled at 2 a second (`rule_scripts::RATE`); an empty bucket is 429.
  A check, a run, a file or one generated match costs 1 token; a batch costs 2,
  and 1 more for each further 25 matches (`sim_cost`).
- `ok` on a check means the script compiled, verified, fits the 100,000-op
  tick budget and the 256 KiB IR cap. `hash` is the IR's SHA-256, present
  whenever it compiled. `errors` lists every error the compile finds
  (`rules::diagnose`), in source order, not only the first. An error with
  line and column 0 is about the whole script: a verifier refusal, the
  budget or the IR size. `warnings` (`[{line, col, message}]`, omitted
  when there are none) are the compile's warnings; they leave `ok` alone.
- A check that is `ok` also lists the script's `options` (`[{name,
  label, description, kind, lo, hi, default, values?}]`, omitted when it
  declares none), for the workbench's preset form ([Game
  variants](#game-variants)).
- A check that is `ok` also says what a variant of the script starts
  from: `scoring` (`script`, or `carrier` for a script with a `uses`
  line, whose built-in game scores), `about` (the script's description; omitted when it
  has none), `settings` (`[{name, label, value}]`, the `settings` block
  in table order, `value` as text: `15`, `Magnum`, `On`, `5 minutes`;
  omitted when empty) and `quick` (`[{kind, name, label}]`, the Quick
  Options marks in the script's order, `kind` `setting` or `option`;
  omitted when empty). Both homes serve the same fields from the same
  code (`game_variants::script_settings`, `quick_views`), and the parity
  suite runs the check on each (`tests/support/variant_scripts.rs`).
- `report` holds `worst_tick_ops` and `budget`, `fits`, `costliest`,
  `handlers: [{event, worst_ops}]`, `slots: [{scope, used, limit}]` (global,
  player, team, object), `ir_bytes` and `ir_limit`, `capabilities: [{name,
  words, grantable, known}]` with the lobby's plain words, and
  `unhostable`: the entries the script calls that no host can make yet on
  the script's carrier, `labels` and `minimal`. `labels` is what a map
  needs, one line for each label the script declares, in its table's order:
  `{text, kind: "object" | "zone" | "spawn", min, max?, single, numbered,
  range?: [lo, hi], per_team, needs}`, with `max` absent when the label
  states no limit and `needs` the requirement in Forge's words (`exactly 1
  zone labelled "goal"`). `minimal` is the smallest map that passes, as a
  scenario's `map` lists things (`{label, object, number?, team?, class}`,
  handles from 256); a page that merges it into a map gives the things
  handles of its own.
- A run's `scenario` is `{players: [{slot, team, lives, unit?}], teams,
  variant, map: [{label, object, number?, placement?, team?, class?}],
  options,
  seed, round_time, ticks, start, timeline: [{tick, events}]}`. `unit` is
  the object that is the player's unit, so `enter` and `leave` find its
  player; `map` (`labelled` is its older name) lists the things `objects
  labelled` visits, each with the `team` that `o.team` reads when it has
  one and a `class` (`object`, `flag`, `volume` or `spawn`; the one its
  label's kind suggests when absent). Without a `map` the run is played
  on the script's minimal map; with one, the script's labels check it
  first, and a run it fails answers `{ok: false, errors: [], map:
  ["the map has no zone labelled \"territory\"; Siege needs at least 1", ...]}`
  and runs nothing. A `variant` field left out reads the stock record of the script's
  carrier. An event is `{type, ...}` with the handler's event name:
  `kill {victim, killer}`, `spawn`, `death`, `join`, `quit {player}`,
  `pickup`, `drop`, `press`, `edit {player, object}`, `bounce {player,
  object, chain, monster}` (`chain` 1 and `monster` false when absent),
  `bounced {player}`, `enter`, `leave {zone, object}`, `squad_dead
  {squad}`, `actor_kill {killer, class}`, `actor_assist {killer, assist,
  class}`, `round_start`,
  `round_end`, `init`. A run steps the fake game `h2 rules run` steps
  (`rules::scenario::step`). `start` (default true) fires `init`
  and `round_start` at tick 0; `ticks` is the last tick run, at most
  36,000; a scenario lists at most 4,096 events. A bad scenario is 400.
- The trace is `{ok, hash, options, ticks, last_tick, error, round_ended,
  round_winner, limit, cut, ops, worst_tick_ops, handlers_ran, scores:
  [{slot, score}]}`. `limit` is `"score"` or `"time"` when a `score_limit` or
  `time_limit` the scenario's `variant` sets ended the game, and `round_winner` the
  team `end_round` named. Each entry of `ticks` is a tick in
  which something happened: `{tick, ran, calls: [{entry, args}], ops,
  warnings, globals: [{name, value}], players: [{slot, team, alive, score,
  lives, vars}], error}`. A run stops at a script error, after the tick
  that calls `end_round`, at a limit, or past 12,000,000 ops (`cut` says
  so), and keeps at most 2,000 ticks.
- A simulate body is `{source, players, teams, seed, matches, length,
  score_limit}`: `players` 1 to 16 (default 8), `teams` 0 to 8 (0 or 1
  is no team play; a carrier that needs teams gets them), `seed`
  (default 1), `matches` 1 to 100 (default 1), and optionally `length`
  in seconds (at most 1,200; absent, 300) and `score_limit`. An unknown
  field or a value out of range is 400. Match `i` of a batch plays seed
  `seed + i`; the same body gives the same answer
  (`rules::sim`; [rules-engine.md, "Workbench"](../../../formats/rules/rules-engine.md#workbench)).
- A simulate answer's `match` is the first seed's match in full:
  `{seed, end, why, winner, top_score, scenario, trace}`, with `scenario`
  in the run's shape (posting it to `/v1/game-types/run` gives the same
  scores) and `trace` a run's trace holding the ticks in which an event
  fired. `end` is `script`, `score_limit`, `time_limit`, `error` or
  `cap` (the match never ended), and `winner` is `{kind, index}` with
  `kind` `player`, `team`, `draw` or `nobody`. `teams` is the team count
  played. With one match `summary` is null and `rows` empty. A batch's
  `rows` are `[{seed, end, winner, ticks, top_score, ops,
  worst_tick_ops}]` and its `summary` is `{asked, ran, wins: [{winner,
  matches}], ends: [{end, matches}], avg_score, max_score, avg_ticks,
  max_ticks, worst_tick_ops, worst_tick_seed, budget, errors: [{seed,
  message}], flags: [{kind, text, seed, matches}], stopped}`. A flag's
  `kind` is `never_ends`, `nobody_scores`, `negative_score`, `never_ran`
  or `clock`, and its `seed` a match that shows it. A batch starts no
  match past 24,000,000 ops or 400,000 ticks; `ran` is how many it
  played and `stopped` says why it played fewer.
- An editor request is `{source, op, line, character, end_line?,
  end_character?, new_name?}`: `line` (0-based) and `character` (UTF-16
  units) are the place, required by `complete`, `hover`, `signature`,
  `definition`, `references`, `actions` and `rename`. Each op answers
  from `rules::ide` (`ide_answer` in `rule_scripts.rs`;
  [rules-engine.md, "Tooling"](../../../formats/rules/rules-engine.md#security-and-usability)).
  A position is `{line, character}` and a range `{start, end}`. An
  unknown op, a missing place or an unknown field is 400; the source cap
  and the rate (20, refilled at 2 a second, in a bucket apart from check
  and run) are the workbench's.
  - `complete`: `[{label, kind, detail, documentation: {kind: "markdown",
    value}, insertText, insertTextFormat}]`, with LSP's
    `CompletionItemKind` numbers and `insertTextFormat` 1 (plain) or 2
    (snippet).
  - `hover`: `{contents: {kind: "markdown", value}, range}`, or `null`.
  - `signature`: `{signatures: [{label, documentation, parameters:
    [{label}]}], activeSignature, activeParameter}`, or `null` outside a
    call.
  - `definition` and `references`: `[{range}]`; references list the
    declaration first.
  - `tokens`: `{legend, data: [{line, start, length, type, typeName}]}`,
    absolute and in source order; `type` is the index in `legend`.
  - `symbols`: LSP's `DocumentSymbol`s, `[{name, detail, kind, range,
    selectionRange, children}]`.
  - `format`: `{text}`, or `{error, line, col}` for source that does not
    parse (`error` is `line:col: message`).
  - `diagnostics`: `[{range, severity, message, code, source, fixes?}]`,
    every one the source has. `code` is the checker's (`label.unknown`,
    `null.use`, ...; [rules-language-types.md, "Diagnostics and the
    editor"](../../../formats/rules/rules-language-types.md#diagnostics-and-the-editor)),
    or `syntax`, `limit`, `verify`, `unused` and `unhostable`. `fixes`
    (omitted when there are none) is `[{title, edits: [{range,
    newText}]}]`, each fix's edits in source order.
  - `actions`: the fixes of the diagnostics at a range, as LSP's quick
    fix code actions without the document: `[{title, kind: "quickfix",
    diagnostic, edits: [{range, newText}]}]`. The range runs from the
    place to `end_line` and `end_character`, both or neither (the place
    alone).
  - `rename`: `{edits: [{range, newText}]}`, the edits that rename the
    name at the place to `new_name` and every use of it. A label keeps
    its map text (`label finish: zone = "goal"`). A missing `new_name`, a
    name that is not an identifier or is a keyword, one the script
    declares already, or no name at the place is 400.
- A publish writes a server-signed `RulesSaved` event (`{hash, name,
  version, author, source, modules?, visibility}`) on `rules-<hash>`. The
  presets are not in the IR, so the hash names the script whatever
  presets the file holds. The first publish of a hash makes its publisher
  the author; the author's publish of another file of the same hash
  (other presets, modules or visibility) appends at the stream's next
  version and replaces it, and anyone else's publish of the hash is 200
  `saved: false` with the author's game type. Only game types that build
  (`rules::ship_files`) and whose every preset makes a record the game
  keeps (`variants::game_type::record_for_preset`; 400 `preset "<name>":
  <why>`) are published, so one over the tick budget or the IR cap is
  400; an account keeps at most 200 (409 past it). Nobody posts the
  event by hand.
- Lists show public game types, and unlisted ones only to their author
  (a `read` bearer). Any game type, unlisted too, is readable by hash.
  Visibility is the game type's: its presets have none of their own.
- A delete writes a server-signed `RulesDeleted` event (`{hash, by}`) on
  the same stream; the game type and its presets' files are gone from
  every route (a built-in of the same hash keeps its presets), it no
  longer counts to its author's 200, and the hash is anyone's to publish
  again. A preset has no delete of its own: its author publishes the
  game type without it. Each append expects the stream's next version.
- `GET /v1/game-types/{hash}` adds `eligible` and `variants`. `eligible`
  lists the kinds of game its variants may play in, by the script policy
  ([rules-engine.md, "Roles, powers and capabilities"](../../../formats/rules/rules-engine.md#roles-powers-and-capabilities)):
  `custom`, `hopper` and `ranked`, in that order, those its
  capabilities allow (a script with a `forge.*` capability is not
  `ranked`). Publishing is open whatever it says. `variants` is each
  preset as the variant it makes, in the file's order: `{name,
  description, settings: [{label, value}], bundle_url}`. `description`
  is the preset's `about`, else the script's; `settings` is the record's
  settings in words (each setting of its game type we have a name for,
  then the extension options in one row); `bundle_url` is the preset's
  file, its name percent-encoded (`live_proto::rules::preset_path`).
- A preset's `.h2variant` is made on each read
  (`variants::game_type::from_preset`): the record of the preset, the
  script with its source and modules, and the game type's author written
  in (none for a built-in). Its `name` in the path matches regardless of
  case; a game type with no such preset is 404. It is not cached, as its
  author may publish other presets. `GET /v1/game-types/{hash}/h2variant`
  is the script's own variant made the same way
  (`variants::portable::from_script`, default options, the author
  written in).
- `POST /v1/game-types/h2variant` takes `{source, modules?, preset?}`
  and makes the file a published game type would give, with no author:
  the preset named `preset` (any case; 400 when the file has none of
  that name), else the script's own variant
  (`variants::portable::from_script`, default options). The script must
  build as a publish's must. `id` is the SHA-256 of the file's canonical
  bytes. It is the workbench's download, for a script not saved and a
  player not signed in.

## Game variants

A game variant is a whole version-2 `.h2variant` file
([variants.md, "Portable files"](../../../formats/variants/variants.md#portable-files)):
name, description, author, the 0x130-byte record and, when the record
names a rules script, the script's IR and source. On Live every game
variant is a preset of a published game type: Live keeps no variant of
its own, and derives each preset's file (and a game type's own variant)
when it is read ([Game
types](#game-types)).

```text
a game type (rules-<hash>)          its variants
  preset "Pro"    ------------>  GET /v1/game-types/{hash}/presets/Pro/h2variant
  preset "Quick"  ------------>  GET /v1/game-types/{hash}/presets/Quick/h2variant
  visibility, delete             the game type's, for every preset
```

| A player wants | Route |
|---|---|
| a new variant | a `preset` block in the file, then `POST /v1/game-types` |
| another variant's settings | the preset edited, then the same publish |
| a variant gone | the file published without the preset |
| every variant gone | `DELETE /v1/game-types/{hash}` |
| a variant unlisted | `POST /v1/game-types` with `visibility: unlisted` |
| an author's variants | `GET /v1/game-types?author=`: each game type's `presets` |
| a variant in words | `GET /v1/game-types/{hash}`: `variants` |
| a file without publishing | `POST /v1/game-types/h2variant` |

- A player's page lists their game types and each one's presets under
  Game Types ([web-app-pages.md](../../web/web-app-pages.md#game-types)).
- The game's custom-game list reads the signed-in account's game types
  (`GET /v1/game-types?author=<xuid>` with a `read` token, so its
  unlisted ones too) and each preset's file, or the own variant of a game
  type with no presets (`live-hle`'s `game_variants`; [rules-engine.md, "Live game variants in the
  game"](../../../formats/rules/rules-engine.md#live-game-variants-in-the-game)).
- A preset's name follows the variant name rules (1 to 31 characters,
  no `|`) and its `about` is at most 150 characters
  ([rules-presets.md](../../../formats/rules/rules-presets.md)). A
  playlist or a package names one as `<game type>/<preset>`
  (`slayer/SWAT`; [rules-presets.md, "Preset
  references"](../../../formats/rules/rules-presets.md#preset-references)).

## Map variants

Forge map variants players publish
([forge-map-variants-files.md, "Live"](../../../extensions/forge/forge-map-variants-files.md#live)).
A map variant is a Forge document at the variant tier: scenario edits
only, as `forge_doc::ForgeDoc::check_variant` judges it. Both homes serve
these routes (`crates/live/live-server/src/map_variants.rs`, wire types in
`crates/live/live-proto/src/map_variants.rs`).

| endpoint | authentication | result |
|---|---|---|
| `POST /v1/map-variants` | an account's token, `lxm: content.write` | 201 `MapVariant`; 200 when that document is published already |
| `GET /v1/map-variants` | a read | `{items: [MapVariant]}`, the listed variants of every map, newest first, at most 500; `?map=<name>` keeps one base map's by name (without case), `?base=<sha256>` by hash (400 when it is not one) |
| `GET /v1/map-variants/by-map/{map_id}` | a read | the `MapVariant` that builds that `MapId`, listed or not: how a session's or a playlist entry's map is looked up. 404 when none is published here, 410 "<name> is not available." when it was deleted |
| `GET /v1/map-variants/{id}` | a read | `MapVariant` |
| `GET /v1/map-variants/{id}/document` | a read | the canonical document (`application/json`) |
| `GET /v1/accounts/{who}/map-variants` | a read | `{items: [MapVariant]}` of an account (a gamertag or a 16-digit XUID), its own newest first, then the ones it saved, the last saved first: the list the game fetches into `live/` at sign-in. Its unlisted ones are there only for its own `read` token |
| `PUT /v1/map-variants/{id}/saved` | `content.write` | puts another account's listed variant in the caller's list (the site's **Download**); at most 200 (409 past it) |
| `DELETE /v1/map-variants/{id}/saved` | `content.write` | takes it out of the list |
| `DELETE /v1/map-variants/{id}` | `content.write`, its author or an admin | `{ok: true, id}` |

- `POST` takes `{document, preview?, unlisted?}`: the document as an object or a
  string of it, and the content hash of a preview picture uploaded with
  `PUT /v1/content/{sha256}` first. The document is at most 1 MiB (413
  past it) and must pass `forge-doc`'s validator and its variant tier
  (400 with the reason: a Forge map with a recipe, an import or a source
  map is not a variant). The name (the document's title, 1 to 16
  characters) and the description are screened as player text: nothing
  that does not show on screen (zero-width and direction-changing
  characters) and no link. The preview is stored content, a PNG or JPEG
  of at most 512 KB.
- An `unlisted` variant is one a host uploads so that its lobby's members
  can fetch it: it answers by id and by `MapId` and is in no list but its
  author's own, read with their token, which is where they delete it. Published
  again without `unlisted`, it is listed; a listed one stays listed.
- `MapVariant` is `{id, map_id, name, description, author: {xuid, gamertag},
  base_map, base, tier, counts, created, document_url, preview_url?,
  unlisted?}`. `map_id` is the map it builds.
  `id` is the document's own SHA-256 id (the one `forge.variant.list`
  shows), so the same document published again answers 200 with the same
  variant. `base` is the SHA-256 of the base map's retail file, `counts` what
  the document adds by block and its entry and Forge edits.
- A publish writes a server-signed `ForgePublished` event (`{id, author,
  base_map, base, name, description, tier, counts, document, preview?,
  unlisted?}`, the document as canonical JSON) on `forge-<id>`. A delete writes
  `ForgeDeleted`, a save `ForgeSaved` and its removal `ForgeUnsaved`
  (each `{id, by}`) on the same stream. A variant its author deleted may be
  published again; one an admin deleted is a 410 to everyone but an admin,
  a lobby's upload included. Each append expects the
  stream's next version. An account keeps at most 200 map variants, listed
  and unlisted (409 past it), and an admin who switched an account's
  uploads off stops its publishing. Nobody posts these events by hand.

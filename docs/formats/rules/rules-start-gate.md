# Rules start gate: a map must satisfy the script's labels

Status: Design, with the check (`rules::labels::check`), both census builders, the host's gate (slice 3), the lobby's gate (slice 7) and Live's hopper gate (slice 9) built; the workbench, `h2 rules run` and the match generator call the check.
Code: `crates/extensions/game-rules/src/rules/` (the host runtime), `crates/extensions/game-core/src/lobby_mode.rs` (the lobby's start state), `crates/live/live-server/src/admin.rs` (the hopper builder: `check_pairs`, `blocked_pairs`, `blocked_by_census`), `crates/live/live-proto/src/map_census.rs` (the census event), `crates/apps/cmd-live/src/live_maps.rs` (`census`). Tests: `crates/formats/forge-doc/tests/census.rs`, `crates/extensions/game-rules/src/rules/runtime/tests/gate.rs`, `crates/extensions/game-core/src/lobby_mode/tests.rs` (`mod gate`), `crates/live/live-server/tests/hopper_gate.rs`, `a_pair_is_held_to_the_maps_census` in `admin.rs`; the other slices in [rules-language-types.md](rules-language-types.md#implementation-plan) name theirs.
Switch: none.

A rules script declares the Forge labels its map must hold
([rules-language-types.md](rules-language-types.md#labels)). A map that
lacks or breaks a requirement blocks the game: it does not start, and it
does not fall back to the carrier engine's rules. The lobby says why
before Start Game, the host decides at the game's start, and Live keeps
blocked pairs out of its hoppers. The rule that must hold: no script
runs on a map the check has not passed on the host. Every other refusal
of a script ([rules-engine.md](rules-engine.md#the-host-runtime)) keeps
that page's rule, the carrier's own rules.

Everything not marked **Code** is **Design**
([docs-style.md](../../meta/docs-style.md)).

Change Map checks each installed map against the selected script's label and tag
requirements. For Siege the map must provide a site (a Siege site or a territory)
or a final stand (a Siege goal or the defending team's flag stand). Start Game
applies the same check when the party changes variants after choosing a map.

## The check

**Code**, `crates/formats/rules/src/labels.rs`.
`rules::labels::check(ir, census, teams)` (pure)
compares the IR's label table and tag table with a census of the map
(`labels::Census`: for each label text, its members' class, number and
team; and the object type of each tag the map holds) for the teams in
play. It returns every problem (`labels::Problem`: a `ProblemKind` and
its text), labels in table order, then tags:

| Case | Text |
|---|---|
| none of a required label | `the map has no zone labelled "goal"; Siege needs exactly 1` |
| too many or too few | `the map has 3 objects labelled "core"; Siege needs exactly 1` |
| wrong class | `"goal" on this map is an object; Siege needs a zone (a trigger volume or a flag)` |
| a missing number | `no zone labelled "zone" has the number 1; Siege needs 0 and 1` |
| a number outside the range | `a zone labelled "zone" has the number 3; Siege needs only 0 and 1` |
| an unnumbered member | `a zone labelled "hill_corner" has no number; King of the Hill needs every one numbered` |
| a team without one | `team 1 has no zone labelled "ctf_flag_spawn"` |
| a tag of the wrong group | `"<path>" on this map is a vehicle; Siege gives it as a weapon` |

A label reads the members of its own text, and a label with a default
(`siege_site`, whose default is the map's `territory` flags, and
`race_checkpoint`, whose default is its `hill_corner` flags) reads the
default's while the map holds none of its own (`labels::reads`), so a
census with only territories satisfies a `siege_site` requirement. The
problem text names the script's own label.

A member whose class does not satisfy the label is reported once per
label and is not counted; a label with no member of its class reports
the class alone. A stated `max` blocks a map over it; a label of `max`
256 states none. `labels::minimal(ir, teams)` is the smallest census
the check accepts.

**Code.** A census has two builders with the one result type, in
`crates/formats/forge-doc/src/labels.rs`, on the trait `CensusOf`
(the `Census` type is the `rules` crate's): `Census::of_file` from a map
file's netgame flag and starting-location blocks
(`crates/formats/map/src/scenario_layout.rs`, read by `rows_of_file`),
its tag paths and the lobby's Forge document, and `Census::of_game` from
the rows the game reads of the loaded scenario in guest memory
(`game::rules::census::rows`) and the session's document. Both go
through `forge_doc::labelled`: a flag takes its own label from the
document, else its type's built-in one. A flag, bomb or goal that no
setting of its game type uses has no built-in one
(`map::scenario_layout::flag_rules::left_out`, asked by
`forge_doc::FlagRow::of` and by Studio's Problems and readiness), so the
lobby, the starting game and Studio agree. A starting location or an object
placement is labelled only by the document; the document's placement ops
are replayed over the flag and starting-location rows. A member's team
is its placement's team field as a designator, 0 to 7; neutral and none
are no team. The game holds no tag paths, so the host's census has no
tags; no entry a host makes takes a tag. A test builds both from one
fixture and asserts they are equal.

**Code.** A script's `tag_int` and `tag_fixed` reads are checked beside
the labels: `Runtime::start` and `Runtime::swap` run
`rules::fields::check` against the loaded map's tag index
(`world::map_tags`, read from the map's served bytes before `GAME_ACTIVATE`), and a
tag or field the map or our definitions lack is a problem of the same
block ([rules-world-api.md](rules-world-api.md#advanced-data)). The lobby's
and Live's checks do not run it.

## Where it runs

| Where | Function or hook | Census | On a problem |
|---|---|---|---|
| The lobby, when the map, the Forge map or the variant changes (**Code**) | `rules::gate::refresh` (`crates/extensions/game-core/src/rules_gate.rs`), called from the `party-lobby` feature's `before` on `LOBBY_VARIANT_PANEL` (`lobby_mode.rs`) after `gate::read` reads the lobby with guest memory held. Its key (`gate::Key`) is the lobby's map (`h1_options_row::LOBBY_MAP`), `lobby_start::forge_map()` in Forge mode, and the script prefix, engine and team play of the panel's variant record, whose block is the store bundle's that `game_variants::inject::apply_block` writes at activation (`inject::bundle_block`), else the record's own. A changed key runs the check once and keeps the verdict; while the map's level is not ready (`Sources::ready`, which asks the VFS level worker for it), or a saved Forge map's base is not hashed (`Sources::hashed`), there is no check and no verdict, and the next refresh checks again |
 `of_file` through the VFS (`gate::InGame`), with the map variant's document (`forge::files::variants::load`, against the installed map's hash) in Forge mode | the verdict is `Blocked(problems)` |
| The lobby, at Start (**Code**) | the `after` on `LOBBY_START_STATE` in `lobby_mode.rs`: `lobby_mode::start_state` answers `REFUSED_STATE` in place of ready when `lobby_mode::start_refused` reads `gate::blocked()`, the path a Forge lobby with a remote member takes. Start Game acts only on ready, so no countdown runs | the kept verdict | Start Game does nothing |
| The host, at the game's start: the final authority | `Runtime::start` (`rules/runtime.rs`), from the `rules` feature's `on_start` observer after a successful `GAME_ACTIVATE` (`rules/feature.rs`), after `verify::load` and `verify::unhostable` and before `runtime::host_refusal` | `of_game` | `Status::Blocked`, and the game is ended (below) |
| Live, when a hopper is edited | `admin::check_pairs`, called by `admin::put_hopper` after `admin::apply_patch` (`crates/live/live-server/src/admin.rs`) | the map's census on Live | the edit is refused |
| The workbench | `workbench::run` (rules-language-types.md, "The workbench") | the scenario's map (`scenario::resolve_map`) | `RunError::Map` with the problems, and no run |

The lobby's check is a courtesy to the player; only the host's decides.
It runs on the machine that starts the game (not networked, or the
party's leader, `gate::leads`), and a guest runs neither check: a guest
runs no script. **Code:** what the lobby cannot decide leaves its
verdict clear and the host decides at the start: a script that is
neither compiled in nor in the game-variant store
(`rules::feature::local_blob`), a blob that does not verify, a script for
another retail engine, a script with no labels or tags, and a map file whose
census cannot be read (logged as
`rules: the lobby's map census could not be read, ...`). The census
never waits on a level resolve on the game thread
(`vfs::level_map::as_background_reader`): a map whose level is not
ready is checked once it is, and a script's map filter
(`gate::map_filter`) offers such a map without a census. Tests:
`the_gate_reads_no_census_until_the_map_is_ready`,
`the_map_filter_offers_a_map_not_ready_without_a_census`.
 Without the
`rules` feature no script runs, so the lobby checks nothing. In a team
game the lobby checks `per team` labels for teams 0 and 1, since it does
not know which teams its players will be on; none otherwise. Joining a lobby or a game is not gated by
labels. The gate for a guest whose build lacks a capability is the one
rules-engine.md's "Versioning" leaves open. On the script index, the lobby
checks the labels and tags of the script referenced by the record.

## What a blocked start shows

**The lobby shows the reason (Code)** on the custom lobby's status line:
`lobby_status::custom_game_text` answers the gate's text
(`lobby_mode::gate_text_id`) while `gate::blocked()` holds, after the
mode strip's notice and before the Forge refusal. The text is the first
problem, with ` (and 2 more)` when there are more
(`lobby_mode::gate_text`), written through `ui_kit::screen::SlotTexts`
as the Forge map's help line is. `rules.state` (the agent API) lists
every problem, in the lobby (`gate::annotate`, when no script runs and
the runtime holds no block of its own) and in a game, as `blocked`. A
guest's status line shows retail's text. Leaving the party
(`PARTY_LEAVE`) and loading a snapshot clear the lobby's verdict, and
the next panel update checks again.

**When the host blocks a start (Code).** The start gets past the lobby when no
lobby ran (a level boot, the light host's `Start` in `host_lobby.rs`, a
matchmade game), when the Forge document changed after the lobby's
check, or when the file's census and the game's differ. `Runtime::start`
then keeps `Status::Blocked { hash, problems }`, logs
`rules: blocked, the game does not start: <problems>`, and queues one
`Call::End`. The tick hook's first `pre_tick` makes it
(`firefight::guest::end_game`, the call `end_round` uses), so the game
ends in its first tick and the players return where a game's end returns
them: the lobby they started from. No VM is made and no handler runs.
`gate` keeps the problems as the lobby's verdict (`rules::feature::blocked`,
adopted once at the lobby's next refresh), so the status line names them
until the map, the Forge map or the variant changes. A Live host puts no
script hash on its session (`Hle::set_session_rules(None)`).

**A Forge session is not blocked (Code).** In the lobby's Forge mode
(`lobby_start::Mode::Forge`) the map is what is being built, so the gate
does not hold Start Game or end the game. The script is refused with the
same problems, which `rules.state` lists, and no script runs until the
map satisfies it. The check runs at the game's start, when the session
has no document yet, and is not run again as the map is edited: the
script stays refused for that game.

## Hoppers, System Link, offline and Theater

**Live hoppers.** **Code.** A hopper entry is a map id and a variant
record (`live_proto::hopper::Record`, `hopper::variant::VariantRecord`).
`admin::check_pairs` takes each entry of each hopper the patch names
whose record's block names a script, finds the blob by its prefix (a
built-in, else a saved script: `Live::slot_script_ir`), and runs
`labels::check` with the map's census and the teams the record's team
setting gives: team play with the record's team count (0, the map's own,
is taken as 2), none without team play. A problem refuses the whole edit
with `invalid`, naming the playlist, the entry, the map and the
problem's text, so the published file never holds a blocked pair and
matchmaking never picks one. An entry whose script Live cannot find, or
whose script declares a label or a tag and whose map has no census on
Live, is refused the same way, by name; a script that declares neither
needs no census. `admin::put_hopper` calls it after `check_scripts`
(the context policy, which checks the script alone).

Live holds no map bytes: a census reaches it as
`PUT /v1/maps/{map_id}/census` (admin or operator, `lxm:
content.moderate`; `null` clears it), a server-signed `MapCensusSet`
event on the stream `mapcensus-<map_id>` (`live_proto::map_census`)
that `content::CatalogState` projects, so both homes (the native
server and the Worker, which runs the same projection and routes) apply
it alike. The key is the level id a hopper entry names, not a package's
`MapId`. `h2 live maps census <map>` writes it from the admin's own
copy of the map (`Census::of_file`), as `h2 live maps analyze` writes a
package's contents report. A new census for a map re-checks the
published hopper file (`admin::blocked_by_census`) and the answer lists
each entry on that map it blocks (`blocked`); the census is kept
either way, so an admin fixes or removes those entries. The host's
check still runs on a matchmade game.

**System Link and offline.** Both checks need only this machine: the
script is a built-in or the store's (a System Link game takes no other),
and the census is the local map's. Split screen and a System Link host
run the lobby check and the host check exactly as a Live host does.

**Theater never runs the check.** Playback replays a game that passed
it on its host; the blob, the options and the seed are replay inputs.
The `rules` feature is installed with `film`, as Firefight's is
(`firefight::feature::install`), and `Runtime::start` skips the check
when it is set. It is set in every replay and while a film named with
`--film` records. A session's
[default recording](../../live/film/film-format.md#recording-every-game) runs the check.

## Rules and limits

- The gate blocks on label and tag-group problems only.
- The host answers the label reads (**Code**, `rules/census.rs`):
  `objects labelled`, `o.number`, `zone.label`, `zone.id` and `o.team`.
- A trigger volume is in the census by its name in lowercase, on both
  builders (`forge_doc::add_volumes`). A flag, an object or a starting
  location of the same label wins over it, so a label finds what it found
  on a map whose volumes have no names. On a host whose map file did not
  read it is missing, and a script that needs it is blocked. A census Live
  holds has the volumes that the build which wrote it read.
- The teams `per team` reads on the host are the roster's teams when the
  variant is a team game, and none otherwise.
- The lobby's verdict is this machine's. A guest's status line shows
  retail's text, and a guest learns of a host block only by the game's
  end.

## Not verified

- Whether a netgame flag's team field is the designator the per-team
  check should compare with the game's teams: the census takes the field
  as the team, and the game maps designators to teams at `E+0x10`.
- Whether the roster holds every player's team when `GAME_ACTIVATE`
  returns, for `per team`.

- That a census from a map file equals the loaded game's on every map:
  whether the game adds or drops netgame flags at load.
- What the postgame screen, the Live game report and the film recorder
  do with a game the host's gate ends in its first tick, and whether
  ending it there returns a matchmade party to its lobby.
- Whether a `before` on `GAME_ACTIVATE` that answers failure returns the
  session to the lobby cleanly. If it does, the host's check belongs
  there, with the file census, and no map loads.
- How many characters the lobby's status line shows.
- That `LOBBY_VARIANT_PANEL`'s variant argument is a whole variant record
  with the options record's layout (name at `+4`, engine at `+0x44`,
  flags at `+0x48`, the block at `+0x10c`), which `gate::read` assumes.
- That the slot path `map_select::selected_path` gives resolves through
  `Vfs::file_source` for every lobby map, and how long reading a map
  file's census takes on the game thread at a key change.
- The teams a hopper entry's game has, from its record alone, for
  `per team` in `check_pairs`: a record's team count 0 means the map's
  own (up to 8), which the check takes as 2, so a map with a team short
  of a member passes Live's check and is blocked at the host.
- A census for a package's modded map: the census is keyed by the level
  id a hopper entry names, so a package published over a retail map
  shares that map's census.

## Related

- [rules-language-types.md](rules-language-types.md): label declarations, the IR's label table, and the slices that build the gate (3, 7 and 9).
- [rules-engine.md](rules-engine.md): the host runtime and its other refusals.
- [forge-firefight-ui.md](../../extensions/forge/forge-firefight-ui.md): the lobby's modes and its start state.
- [live-matchmaking.md](../../live/live-hle/live-matchmaking.md): the hopper file and its builder.

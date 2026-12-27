# Halo 1 campaign scripts to Halo 2

`crates/games/h1-campaign` (`src/scripts/`) reads Halo 1's compiled scripts from a
scenario tag, decompiles them to HSC text, maps Halo 1's builtins and types to
Halo 2's, and compiles the result to Halo 2 syntax nodes and scenario tables.
It is step 6 of [campaign.md](campaign.md) (the scripts row of §2). Halo 2's
side is [haloscript.md](../../../formats/hs/haloscript.md) (`crates/formats/hs`);
builtins Halo 2 lacks are candidates for the Rust VM ([hs_vm.md](../../../formats/hs/hs_vm.md)).

```
scnr tables ─▶ decompile ─▶ translate ─▶ compile ─▶ hooks resolved ─▶ install into Halo 2 scnr
 (Halo 1)      Step 1       Step 2       Step 3     Step 4
```

No script text, table or value from either disc is in the repository: the
crate reads `disc/halo1.iso` and `disc/halo2.iso` at run time, and unit tests
use invented builtins and scripts.

Evidence key: **E** an instruction or table in Halo 1's XBE (guest VAs in the
retail `default.xbe`, title `4D530004`); **D** checked on all ten campaign maps;
**V** verified on retail Halo 2 maps; **S** from Halo 1's scripting reference.

## Halo 1's script tables in the scenario

The `scnr` tag holds syntax data (`+0x474`), string data (`+0x488`), scripts (`+0x49c`), globals (`+0x4a8`) and references (`+0x4b4`); a syntax slot is a 20-byte node with Halo 2's layout and flag bits, and a few call heads sit one index behind their call (the call is authoritative). Field table and evidence: [reference](notes/2026-12-05-scripts-reference.md#halo-1s-script-tables-in-the-scenario).

## Halo 1's builtin, type and script type tables (XBE)

`Catalog::from_xbe` names all 418 builtins from the retail XBE (function table `0x0022dd80`), 49 value types (`0x0021c4e0`) and 5 script types (`0x0021c260`) after checking the title ID. Table evidence and the definition layout: [reference](notes/2026-12-05-scripts-reference.md#halo-1s-builtin-type-and-script-type-tables-xbe).

## Step 1: decompile

`decompile::decompile(&Tables, &Catalog)` writes `(global ...)` and `(script
...)` forms and checks every reached node: salted links, builtin index in range,
head token equal to the XBE name at the call's index, script-call index naming
the token's script (no arguments), global index naming the token's global, and
for fixed-signature calls the argument count and types. Return and global types
must be known.

Proof: the ignored `h1-campaign` disc tests decompile every script on all ten maps with every live node reached and no unknown builtin. Per-map counts: [reference](notes/2026-12-05-scripts-reference.md#step-1-proof).


## Step 2: translate

Halo 2's descriptors have no names; `crates/formats/hs` names a builtin only when
a retail Halo 2 script calls it (390 of 911). `translate::Target` is built from
an `hs::Catalog` that has observed every Halo 2 map plus the engine globals its
scripts name. A Halo 1 builtin is **missing** when no retail Halo 2 script calls
one of that name. Value types map by name; Halo 2 lacks `actor_variant` and
`ai_default_state`. Object, AI, device, trigger volume, cutscene, tag, enum and
string ID values keep their Halo 1 token and become hooks (Step 3).

`translate::Table::build` classifies each Halo 1 builtin:

| Class | Rule |
|---|---|
| **Direct** | same name; same mapped types, or a special form on both sides |
| **Renamed** (`RENAMES`) | `ai_magically_see_encounter` to `ai_magically_see`; `game_save_totally_unsafe` to `game_save_immediate`; `ai_exit_vehicle` to `ai_vehicle_exit`; `object_pvs_set_object` to `pvs_set_object`; `object_pvs_clear` to `pvs_clear`; `sound_impulse_time` to `sound_impulse_language_time`; `ai_attach` to `ai_attach_units` (also a cast, so an adapter) |
| **Named by position** | Halo 2 builtins no retail script calls, named from the XBE (below) |
| **`ai_status`** | no same-scale Halo 2 counterpart; see below |
| **Adapter** | `Coerce` when arity matches and types differ (arguments take Halo 2's parameter types and casts; a marker-name string becomes a `string_id`; a string the interpreter can't cast becomes a hook of the expected type); or one of `ADAPTERS` |
| **Missing** | no name match, different arity, a special form on one side only, or a parameter type Halo 2 lacks |

In `ADAPTERS`, `ai_place` keeps Halo 1's one argument. Halo 2's count is
optional (`OmitOptional`). Retail omits it in 1,309 of 2,100 calls and never
passes 0 (survey `ai_place_counts`). `device_group_set` gains `none` as its
device and `!=` becomes `(not (= a b))`.

`unit_exit_vehicle` gains a `short` mode 0. Halo 1's `0xf37e0` calls
`0x428f0`, which reads the seat's exit animation from unit slot 8.
Halo 2's `0x11af90` selects action `0x1d` in mode 0, requesting the seat's
`exit` clip at `0xeaad0`. Mode 1 selects action `0x20` and detaches the
rider immediately at `0xeb3c0`.

See [script-builtins.md](../../h1-runtime/script-builtins.md)
for other aliases, the equipment adapter and converted-campaign hooks.

**Renamed: `sound_impulse_time`.** Halo 2's builtin 602 (`0x002a9fe0`) returns the ticks a playing impulse has left, as Halo 1's does, so dialogue waits keep working. **`ai_status`.** Halo 1's 0-to-6 scale compiles against Halo 2's `ai_combat_status` through `compile::STATUS_LADDER`, as one comparison when the use compares with a number. Evidence and the ladder: [reference](notes/2026-12-05-scripts-reference.md#step-2-renames-and-ai_status).


### Builtins named by position

`translate::Target::from_catalog` also names builtins when the installed
scenarios omit their calls. The importer checks the descriptor index and
signature in `hs::identified::IDENTIFIED`, the table
[Studio's names](../../../formats/hs/haloscript.md#where-a-name-comes-from)
come from too. For `a10`,
`c10` and `d20`, it identifies `cs_grenade` at slot 407 only when the
evaluator is `0x002a7850` and the signature is `void(point reference, short)`.
An existing scenario name takes precedence.

See the [positional identifications](notes/2026-12-05-scripts-reference.md#builtins-named-by-position).


The unnamed sound descriptor at 600 has only positional evidence. The
[builtin notes](../../h1-runtime/script-builtins.md) list the
other retail descriptors, evaluator evidence and runtime slot assignments.

The [encounter control pass](../../h1-runtime/ai-control.md) binds
the counted `ai_place` overload and Halo 2's `ai_living_fraction`, and lowers
scenario-specific controls into native orders and migrations. It binds Halo 1's
global switch `ai` to Halo 2's unnamed 278, whose evaluator writes the AI
globals byte `ai_update` checks. A scan of all 23 retail Halo 1 maps found no
other called builtin without a binding, rename, adapter or lowering.

**Coverage** of the original translation (`translation_coverage`, before the
conversation, command-list and HUD work below): of 33,737 builtin calls, 82.0%
direct, 0.4% renamed, 6.1% adapter, 11.5% missing (139 builtins). The gaps group
into recordings, command lists, conversations, HUD help and objective text,
encounter-level AI control (`ai_magically_see_players`, `ai_follow_target_*`,
`ai_retreat`, `ai_attack`, `ai_defend`, `ai_maneuver*`, `ai_vehicle_encounter`,
`ai_link_activation`), unit doors and seats, and `sound_impulse_time`.

The legacy HUD builtins, including d40's countdown, use the real evaluators
identified by address in `h1_campaign::scripts::hud`; component display and blink
calls use slots 657 to 663, whose boolean arguments the native VM evaluates
before the boot hook changes component state ([text.md](text.md)).

## Step 3: compile

`compile::compile(tables, h1_catalog, table, target, policy, reference_names)`
builds Halo 2 tables: every node live and reached, salts `0x8000 | slot`, one
interned string blob, scripts and globals in Halo 1's order (indices carry over;
script types 0 to 4 are Halo 2's). Argument nodes take the Halo 2 parameter type
as their node type, as the retail compiler writes them; literals keep their
source type.

- **Hooks.** An atom of a symbolic type (object/unit names, AI, trigger
  volumes, cutscene flags and points, device groups, tags, enums, string IDs,
  adapter defaults) holds `none` (`0xffffffff`), keeps its token and is listed in
  `Compiled::hooks` (slot, Halo 2 type, Halo 1 type). `Compiled::resolve_hooks`
  writes the converter's values in.
- **Seat names.** The string argument of `unit_enter_vehicle` and `unit_set_seat` becomes a `compile::SEAT_NAME` hook; the converter writes the string ID of the rebuilt vehicle's seat label.
- **String ID atoms keep their text.** Each string ID hook's atom also names its text (`Compiled::name_string`), and `Compiled::install` writes it as a string-ID fixup on the node's data word. A store level's sandbox image interns the map's strings again, in its own order, so a bare word would name the converter's ID, not the one the tags use: b30's `unit_enter_vehicle (player0) insertion_pelican_1 "P-riderLF"` asked for `0x0d000f5c` where the image's Pelican seat 1 was `0x0d001086`, found no seat, and left the player on the beach while the Pelicans flew in. Evidence and examples: [reference](notes/2026-12-05-scripts-reference.md#seat-names).
- **Casts.** Halo 2 casts every value to its node's type through a table with no null check (`hs::castable`); a string literal stays a string only where that cast exists, else it becomes a hook of the expected type. Evidence: [reference](notes/2026-12-05-scripts-reference.md#casts).
- **Missing builtins** follow `Missing`: `Stub` replaces the call with the
  expected type's zero (`false`, `0`, `none`, void); `Extension` keeps the call
  with opcode `0x8000 + Halo 1 index` for the Rust VM to bind (the retail
  interpreter can't run it). Both list calls in `Compiled::missing`. Engine
  globals Halo 2's scripts never name become the type's zero and are listed in
  `missing_globals` (4 across the campaign). A `set` of such a global is
  dropped and listed in `dropped_stores` (its value still runs when it is a
  call): as a zero literal the
  target would make the interpreter's `set` (`0x00208070`) store into scenario
  global 0. b30's one is `(set cheat_deathless_player true)` in
  `extraction_build`, the invulnerability Halo 1 gives the player for the
  closing Pelican flight.
- **Command lists.** `ai_command_list` starts a generated command script with
  `cs_run_command_script`; the by-unit form resolves the actor with
  `object_get_ai`; a command-list literal becomes a typed `ai_command_script`.
  Advance calls signal each addressed actor. Status returns the highest state in
  the object list: idle 0, recently finished 1, waiting for advance 2, running 3;
  completion lasts through tick 150 after removal. State belongs to the salted
  unit and command instance in checkpointed HS globals. Engine write-back is
  `0x20a490`, command removal `0x258540`
  ([command scripts](../ai/ai-conversion.md#command-scripts)).
- **Sleeping forever.** Halo 1's `(sleep -1)` sleeps until a `wake`; Halo 2's `sleep` treats a negative duration as no sleep, so a negative literal compiles as `sleep_forever` (`Compiled::forever`, 312 calls on the ten levels). Evidence and per-level counts: [reference](notes/2026-12-05-scripts-reference.md#sleeping-forever).
- **Animation names.** A string literal right after an animation graph literal
  (`custom_animation`, `scenery_animation_start`, ...) is hooked with `h1_type`
  `compile::ANIMATION_NAME` and token `<graph>|<animation>`, so the converter
  writes the converted animation's string ID.
- **Indexed values.** A cutscene flag, camera point, title or device group atom is an index the engine reads unchecked, so a call naming one that doesn't resolve compiles as its type's zero (`Compiled::unindexed`). Evidence: [reference](notes/2026-12-05-scripts-reference.md#indexed-values).
- **Units the engine does not check for none.** `unit_open` (194) and `unit_close` (195) read an unchecked object index, so a call naming an unplaced object is stubbed and every other call is guarded with `(if (> (list_count x) 0) ..)` (`Compiled::guarded`). Addresses and tests: [reference](notes/2026-12-05-scripts-reference.md#units-the-engine-does-not-check-for-none).
- **Cutscenes.** `compile_with(.., Cutscenes::Skip, ..)` compiles every call of
  the level's `cinematic_skip_start` as `false` (Halo 1's path after a skip) and
  wakes a10's `fast_setup` where it wakes `tutorial_setup`;
  `Cutscenes::PlayShortPaths` keeps the cinematics and takes the short path;
  `compile` keeps `Cutscenes::Play`. See [campaign-levels.md](campaign-levels.md#cutscenes-on-all-ten-levels).
- **References** are Halo 1 group and tag-name pairs; the converter maps them.

`Compiled::install(&mut scnr_block, resolve_reference)` adds `map::build`
fixups to a Halo 2 scenario block: syntax nodes `+0x238`, string data `+0x1b0`,
scripts `+0x1b8`, globals `+0x1c0`, references `+0x1c8` (group plus a `TagId`
fixup). `Compiled::scenario_bytes(base)` lays the tables out as a minimal
scenario payload for `hs::Scenario::decode`.

Proof (`every_campaign_script_compiles_and_round_trips`): under both policies all ten maps compile and `hs::Scenario::decode` reads the tables back symmetric; under `Stub` they also pass `Scenario::validate`. Per-map node, hook and stub counts: [reference](notes/2026-12-05-scripts-reference.md#step-3-proof).

## Step 4: hooks in a converted level

`h1-campaign` resolves hooks with the encodings retail Halo 2 scripts use (**V**:
every atom of these types in `05a_deltaapproach` and `03a_oldmombasa`, printed by
the `ai_and_name_literal_encoding` survey):

| Type | Value |
|---|---|
| object, unit, vehicle names; `short`; `team`; `game_difficulty` | `0xffff0000 \| index` |
| trigger volumes, cutscene flags | bare index |
| `sound` | the tag's datum |
| `ai` squad | index |
| `ai` squad group | `0x40000000 \| index` |
| `ai` squad starting location | `0xc0000000 \| squad << 16 \| location` |

Adapter defaults arrive as `<builtin>:<value>` tokens. Counts for a30:
[campaign-levels.md](campaign-levels.md). Level data the scripts name and
scripted dialogue: [scripts-levels.md](scripts-levels.md).

## Level data the scripts name

See [Halo 1 scripts: level data and dialogue](scripts-levels.md#level-data-the-scripts-name).

## In the game's script runtime

Every Halo 2 builtin the converted b30 scripts call has a body in the
game's script runtime (`level_report::campaign_level_scripts_and_ai_resolve`
lists any that falls to a named gap). The ones only the converted levels
reach, each read against its retail evaluator
([hs_vm.md](../../../formats/hs/hs_vm.md#builtins-in-rust)):

| Builtins (index) | Evaluator | Body |
|---|---|---|
| `recording_play`, `_and_delete`, `_and_hover` (138-140) | `0x2a2ce0`, `0x2a2d40`, `0x2a2da0` | guest call: the recording player `0x1fb360` with the flag 0, 8 or `0x10` |
| `recording_kill` (141) | `0x2a2e00` | `natives::cinematic` marks the first live playback for the matching unit. The next playback tick handles reset, delete or hover and frees the entry. |
| `recording_time` (142) | `0x2a2e50` | guest call `0x1fb4c0` |
| `unit_enter_vehicle` (216), `unit_open` (194), `unit_close` (195), `vehicle_hover` (621) | `0x2a3ad0`, `0x2a32a0`, `0x2a32e0`, `0x2aa480` | guest calls `0x11ade0`, `0x11a8c0`, `0x11a910`, `0xf0fd0` |
| `object_beautify` (93), `scenery_animation_start` (184), `game_all_quiet` (587) | `0x2a2190`, `0x2a2fd0`, `0x2a9c10` | guest calls `0xbc100`, `0x10a660`, `0x225fe0` |
| `hud_set_help_text`, `hud_set_objective_text` (665, 666) | `0x2aae40`, `0x2aae90` | guest calls `0x24c831`, `0x24c878` |
| `unit_custom_animation_at_frame` (206) | `0x2a3740` | guest call `0x11b4a0` (`sim_script::natives::hand_calls`) |
| `unit_set_seat` (234) | `0x2a41a0` | Rust: the mode word stored in the unit body (`natives::unit`) |
| `show_hud`, `show_hud_help_text` (625, 626), `player_effect_set_max_translation` (651) | `0x2aa5e0`, `0x2aa640`, `0x2aac10` | Rust: the HUD bytes and the player effect reals (`natives::world`) |

The guest calls are `sim_script::natives::guest_calls`, generated by
`cargo xtask gen hs-gen`; none of these evaluators is hooked by a boot feature
(`engine::hs_runtime::builtins::HOOKED`, `h1_contract::unit_builtins::RUNTIME_SLOTS`).

## Checking

```sh
H1_ISO=disc/halo1.iso H2_DISC=disc/halo2.iso   # then the ignored h1-campaign disc tests
cargo xtask test -p h1-campaign
```

## What's left

| Item | State | Where |
|---|---|---|
| String literal fixup | Halo 2 fixes string literals up at load from `+0xc`; compiled string atoms put the same offset in the data word; untested in the engine | `compile.rs` |
| Salt sequence | `0x8000 \| slot`; the engine rebuilds occupancy from salts; whether it needs a particular sequence isn't established | `compile.rs` |
| Halo 2's 521 unnamed builtins | may cover some "missing" Halo 1 names; aligning the tables by signature between named anchors isn't attempted | `translate.rs` |
| Unnamed sound descriptor 600 | positional evidence only | `hs::identified` |
| Missing builtins stubbed per level | counts in the table above; waits left are tutorials | [campaign-levels.md](campaign-levels.md), "Waits on stubs" |

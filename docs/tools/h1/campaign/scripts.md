# Halo 1 campaign scripts to Halo 2

`crates/tools/h1campaign` (`src/scripts/`) reads Halo 1's compiled scripts from a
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

Offsets from the start of the `scnr` tag, same layout as the PC scenario (the
BSP block at `0x5a4`: [map-format.md](../assets/map-format.md)). Data references
are 20 bytes: size `+0`, address `+0xc`.

| Field | Layout | Evidence |
|---|---|---|
| `+0x474` syntax data | data array | **D**: header name `script node`, element size 20, signature `d@t@` |
| `+0x488` string data | NUL-terminated tokens | **D**: every head, global and symbol token resolves inside it |
| `+0x49c` scripts | `0x5c` each: name[32], u16 type `+0x20`, u16 return type `+0x22`, root datum `+0x24` | **D**: roots resolve with salt; names match call tokens |
| `+0x4a8` globals | `0x5c` each: name[32], u16 type `+0x20`, root datum `+0x28` | **D** |
| `+0x4b4` references | `0x28` each: tag reference at `+0x18` | **D**: read through `h1map` |

The syntax array has a `0x38`-byte header (max count u16 `+0x20`, element size
u16 `+0x22`, signature `+0x28`, count to the highest live slot u16 `+0x2e`)
then **every** slot up to max count (19,001 on retail). A slot is 20 bytes with
**the same layout and flag bits as Halo 2's node** (`hs::Node`): salt (zero is
free), opcode, type, flags, next, string offset, data. A call's child is a
function-name atom (type 2) whose sibling chain is the arguments. Flag bit 1
makes the opcode a script index; bit 2 makes an atom a global (bit 15 of the
index selects an engine global). As in Halo 2, numeric atoms keep string offsets
of discarded source that can point past the string data, so literals decode from
their bits by source type; only strings and symbols read their token.

**Head indices one behind the call.** On a30 (172 calls) and b30 (99), some
function-name atoms hold the index one below their call's (first found: a call
to `player_effect_set_max_translation` 371 whose head says 370,
`structure_lens_flares_place`). The call's index matches the XBE table every
time, so the call is authoritative; the heads came from a table one entry
shorter (inference). The decompiler counts these (`Stats::stale_heads`) and
rejects any other difference.

## Halo 1's builtin, type and script type tables (XBE)

Halo 1 function definitions carry names, so every builtin is named from the
executable. `Catalog::from_xbe` checks the title ID and the count instruction:

| Table | Evidence |
|---|---|
| Function pointer table `0x0022dd80`, 418 entries | **E**: `0x000f1d40` dispatches `mov eax, [eax*4+0x22dd80]` with definition `+0x1a` as parameter types; the loop at `0x000ec21f` stops at `cmp si, 0x1a2` (`0x000ec271`) |
| Value type names `0x0021c4e0`, 49 pointers | **E**: read at `0x000e9fdc`, `0x000ea350`, `0x000ead4c`, `0x000eade0`; the 50th word is the integer 5. **D**: every node type is below 49 |
| Script type names `0x0021c260`, 5 pointers | startup, dormant, continuous, static, stub |

A function definition: u16 return type `+0`, name pointer `+4`, parse `+8`,
evaluate `+0xc`, documentation `+0x10`, parameter help `+0x14`, u16 parameter
count `+0x18`, u16 parameter types from `+0x1a`; no flags word. 391
definitions share one parser (fixed signatures); the other 27 (`begin`, `!=`,
...) have their own.

## Step 1: decompile

`decompile::decompile(&Tables, &Catalog)` writes `(global ...)` and `(script
...)` forms and checks every reached node: salted links, builtin index in range,
head token equal to the XBE name at the call's index, script-call index naming
the token's script (no arguments), global index naming the token's global, and
for fixed-signature calls the argument count and types. Return and global types
must be known.

Proof: the ignored `h1campaign` disc tests. Every script on all ten maps
decompiles, every live node is reached from a root, no unknown builtin. No node
is shared (emitted = reached on every map).

| Map | Scripts | Globals | Live nodes | Builtin calls | Builtins used |
|---|---|---|---|---|---|
| a10 | 185 | 84 | 17,516 | 5,302 | 195 |
| a30 | 139 | 108 | 12,195 | 3,938 | 148 |
| a50 | 209 | 128 | 14,980 | 4,786 | 162 |
| b30 | 85 | 74 | 4,557 | 1,451 | 122 |
| b40 | 225 | 45 | 10,436 | 3,430 | 145 |
| c10 | 198 | 70 | 9,311 | 2,948 | 140 |
| c20 | 232 | 50 | 8,791 | 2,933 | 115 |
| c40 | 179 | 41 | 7,841 | 2,448 | 126 |
| d20 | 189 | 58 | 7,648 | 2,442 | 140 |
| d40 | 297 | 65 | 13,320 | 4,059 | 160 |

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

`ADAPTERS`: `ai_place` keeps Halo 1's one argument (`OmitOptional`: Halo 2's
count is optional; retail omits it in 1,309 of 2,100 calls and never passes 0,
survey `ai_place_counts`); `unit_exit_vehicle` gains a `short` mode 1 (what
every retail call passes); `device_group_set` gains `none` as its device; `!=`
becomes `(not (= a b))`. Other aliases, the equipment adapter and converted-campaign hooks:
[script-builtins.md](../../../extensions/h1-runtime/script-builtins.md).

**Renamed: `sound_impulse_time`.** Both are the ticks a playing impulse has
left, 0 once it ends: a10 waits `(sleep (sound_impulse_time line))` after a line
and `(sleep_until (= 0 (sound_impulse_time line)))` for one to finish. **E:**
Halo 2's evaluator `0x002a9fe0` (builtin 602, `(sound) -> long`) finds the sound
among the 16 script impulses (`0x0018a240`) and returns its permutation's length
less the time played, times 30. A stub would end every such wait at once and
dialogue would play over itself. Test: `sound_impulse_time_waits_on_the_playing_sound`.

**`ai_status`.** Halo 1's scale (**E**, XBE help text): 0 inactive, 1
noncombat, 2 guarding, 3 search/suspicious, 4 definite enemy, 5 visible enemy, 6
engaging. Halo 2's scripts compare `ai_combat_status` with engine globals in
ascending order. `compile::STATUS_LADDER` pairs them: status `k` is reached when
Halo 2's reaches the global for `k` (6 visible, 5 certain, 4 uninspected, 3
active, 2 alert, 1 idle; a visible enemy counts as engaging). All 35 uses in the
ten levels (a50, b30, b40) compare with a number and compile as one comparison:
`(> (ai_status x) 3)` as `(>= (ai_combat_status x) ai_combat_status_uninspected)`,
`<` and `<=` with `<`, `=` as an `and` of both, an off-scale threshold as
`true`/`false`. Any other use compiles as the full ladder (about 54 nodes a use;
as a ladder everywhere b40 grew by 1,188 nodes and no longer fit its tag memory).

### Builtins named by position

`translate::Target::from_catalog` names 25 Halo 2 builtins no retail script
calls (`h1campaign::scripts::identified::IDENTIFIED`). Halo 2's table keeps
Halo 1's order with entries inserted between, so each is the only unnamed Halo 2
builtin between the named ones around it whose signature (by type name) is
Halo 1's.

| Builtins | Index | Evidence |
|---|---|---|
| recordings | 138 to 142 | between `physics_disable_character_ground_adhesion_forces` 129 and `texture_camera_set_object_marker` 144; **E**: evaluators of 138, 139, 140 call `0x001fb360` with play flags 0, 8, `0x10`, which reads the scenario's recorded animations (streams rewritten by `h1campaign::recordings`) |
| `object_set_facing` | 106 | position |
| `scenery_animation_start`, `_at_frame` | 184, 188 | position |
| `unit_open`, `unit_close` | 194, 195 | position |
| `custom_animation_list`, `unit_custom_animation_at_frame`, `unit_is_playing_custom_animation` | 205, 206, 207 | position |
| `unit_enter_vehicle`, `unit_set_emotion`, `unit_suspended` | 216, 218, 249 | position |
| `camera_set_relative`, `_set_animation`, `_set_first_person`, `_set_dead` (an object in Halo 2) | 451, 452, 456, 457 | position |
| `object_pvs_set_camera`, `cinematic_set_title_delayed`, `vehicle_hover` | 471, 561, 621 | position |
| `show_hud` | 625 | first of three boolean-to-boolean builtins after `hud_cinematic_fade`; the weakest |
| `device_get_power` | 255 | `(device) -> real` between `device_set_power` 254 and `device_set_position` 256; **E**: evaluator `0x002a4780` returns the float at `+0x134`; d40's control rooms wait on it |
| `unit_has_weapon_readied` | 243 | `(unit object_definition) -> boolean` after `unit_has_weapon` 242; a30's sniper tutorial |

The unnamed sound descriptor at 600 has only positional evidence. The
[builtin notes](../../../extensions/h1-runtime/script-builtins.md) list the
other retail descriptors, evaluator evidence and runtime slot assignments.

The [encounter control pass](../../../extensions/h1-runtime/ai-control.md) binds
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
identified by address in `h1campaign::scripts::hud`; component display and blink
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
- **Seat names.** The string argument of `unit_enter_vehicle` and
  `unit_set_seat` becomes a hook of `h1_type` `compile::SEAT_NAME`. Halo 2
  matches a seat label string ID exactly (**E** `0x11ade0`: label at `vehi+0x1cc`
  element `+4`, compared equal), and a rebuilt vehicle labels each seat with the
  rider's mode (`h1objects::rebuild::seat_names`). The converter writes the
  string ID of the label the Halo 1 text names (`h1_assets::models::names::mode_name`,
  the `MODES` table in any case, else the label lower-cased with `-` as `_`):
  a30's `"w-gunner"` becomes `warthog_g`; a10's `ct-driver` becomes
  `c_turret_ap_d`. `vehicle_load_magic`/`vehicle_unload` take a
  `unit_seat_mapping` instead (table in [scripts-levels.md](scripts-levels.md#level-data-the-scripts-name)).
- **Casts.** Halo 2's interpreter casts every value to its node's type through a
  table with no null check (`hs::castable`, [haloscript.md](../../../formats/hs/haloscript.md)).
  A string literal stays a string only where that cast exists; elsewhere it
  becomes a hook of the expected type. A seat name where Halo 2 wants a
  `unit_seat_mapping` (`count << 16 | first`; retail `0x10004`) is written 0, an
  empty mapping, until the converter builds the table (b30's first fault was
  such a string cast through a null entry). The disc test
  `every_level_s_scripts_run_on_the_retail_interpreter` checks every reached
  node against the cast rules and builtin table; `hs`'s `casts_disc` checks the
  rules on all 30 retail scenarios (295,322 reached nodes).
- **Missing builtins** follow `Missing`: `Stub` replaces the call with the
  expected type's zero (`false`, `0`, `none`, void); `Extension` keeps the call
  with opcode `0x8000 + Halo 1 index` for the Rust VM to bind (the retail
  interpreter can't run it). Both list calls in `Compiled::missing`. Engine
  globals Halo 2's scripts never name become the type's zero and are listed in
  `missing_globals` (4 across the campaign).
- **Command lists.** `ai_command_list` starts a generated command script with
  `cs_run_command_script`; the by-unit form resolves the actor with
  `object_get_ai`; a command-list literal becomes a typed `ai_command_script`.
  Advance calls signal each addressed actor. Status returns the highest state in
  the object list: idle 0, recently finished 1, waiting for advance 2, running 3;
  completion lasts through tick 150 after removal. State belongs to the salted
  unit and command instance in checkpointed HS globals. Engine write-back is
  `0x20a490`, command removal `0x258540`
  ([command scripts](../ai/ai-conversion.md#command-scripts)).
- **Sleeping forever.** Halo 1's `(sleep -1)` sleeps until a `wake`, and `(sleep
  -1 <script>)` puts another script to sleep that way (**S**; a10's continuous
  `dialog_flavor_captain` is eight lines with `(sleep -1)` between them, and
  a50's, b40's and c10's `kill_all_continuous` is one `(sleep -1 <script>)` per
  continuous script). Halo 2's `sleep` takes a negative duration as no sleep
  (**E** `0x002087e0`, [hs_vm.md](../../../formats/hs/hs_vm.md)), so a plain
  mapping would restart every such continuous script each tick. A negative
  literal duration compiles as `sleep_forever` (builtin 20, **E** `0x00208750`:
  wake -2 on this thread or the named script; `wake` resumes), argument kept
  (`Compiled::forever`). 312 calls on the ten levels (a10 35, a30 16, a50 52, b30
  2, b40 27, c10 22, c20 58, c40 7, d20 42, d40 51;
  `negative_sleeps_sleep_forever_on_every_level`).
- **Animation names.** A string literal right after an animation graph literal
  (`custom_animation`, `scenery_animation_start`, ...) is hooked with `h1_type`
  `compile::ANIMATION_NAME` and token `<graph>|<animation>`, so the converter
  writes the converted animation's string ID.
- **Indexed values.** A cutscene flag, camera point, title or device group atom
  is an index the engine reads unchecked (b40 faulted at `0x002a003f` in
  `object_teleport` on flag -1). `compile_with`'s `resolves(type, token)` says
  which get a value; a builtin call with a direct argument of one of these types
  (`compile::INDEXED`) that won't is compiled as its type's zero and listed in
  `Compiled::unindexed`. Names resolve without case, as HaloScript does (b30's
  `shaftA_control_teleflag`, d40's `enc7_7_L1`).
- **Units the engine does not check for none.** Halo 2's `unit_open` (194) and
  `unit_close` (195) send their unit a message (`0x000e6900`, types 0x17, 0x18)
  whose handlers walk the object by index with no `none` check, reading object
  header 0xffff's null pointer at `0x00113eae`. A call of one of these
  (`compile::NONE_UNSAFE`) whose direct argument is an object name
  (`compile::OBJECT_NAME_TYPES`) that `resolves` says has no placement is stubbed
  and listed in `Compiled::unindexed`; a10's `fast_setup` opens and closes
  `cryotube_1`, which is built from the `vehi` definition and placed
  ([rebuild.md](../objects/rebuild.md), "Vehicles with no template"), so a10
  stubs none. Every other call is guarded, since a placed name is still `none`
  when its object was never created: `(if (> (list_count x) 0) (unit_open x))`
  (`Compiled::guarded`). The unit casts to an object list (`0x0020a130` for a
  name, `0x0020a170` for an object; `none` stays `none`) and `list_count`
  (`0x002a1060`) counts a `none` list as 0. A bare `(if (list_count x) ..)` fails:
  the retail short-to-boolean cast (`0x0020a020`) is `sete`, true for 0. Of the
  79 builtins with a unit or vehicle parameter, only these two reach an object
  unchecked. A cryotube with no physics model is placed but never created
  (`vehicle_new` `0x000eeb80` refuses; [campaign-levels.md](campaign-levels.md),
  "Engine caps and unchecked indices").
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

Proof (`every_campaign_script_compiles_and_round_trips`): under both policies
all ten maps compile, `hs::Scenario::decode` reads the tables back byte-for-byte
symmetric, and every node is reached. Under `Stub` they also pass
`Scenario::validate` against Halo 2's XBE catalogue (fixed-signature arity and
types equal Halo 2's descriptor) and `hs` decompiles them with a matching node
count.

| Map | Halo 2 nodes | Builtin calls | Hooks | Stubbed calls |
|---|---|---|---|---|
| a10 | 15,473 | 4,439 | 2,817 | 830 |
| a30 | 10,832 | 3,350 | 1,419 | 583 |
| a50 | 13,891 | 4,304 | 1,873 | 466 |
| b30 | 4,212 | 1,295 | 540 | 156 |
| b40 | 9,560 | 2,987 | 1,544 | 409 |
| c10 | 8,813 | 2,679 | 1,427 | 278 |
| c20 | 8,213 | 2,642 | 920 | 284 |
| c40 | 7,311 | 2,214 | 1,152 | 234 |
| d20 | 7,207 | 2,226 | 938 | 204 |
| d40 | 12,287 | 3,635 | 1,904 | 430 |

Stubbed calls count outermost missing calls; a missing call's arguments go with
it, so Halo 2 node counts are below Halo 1's. The table is the translation
without command lists, unit builtins and AI controls, which compile calls that
were stubbed here and add generated scripts: with them a10 needs more than
retail's `0x9000` nodes ([scripts-levels.md](scripts-levels.md), "Syntax storage").

## Step 4: hooks in a converted level

`h1campaign` resolves hooks with the encodings retail Halo 2 scripts use (**V**:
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

## Checking

```sh
H1_ISO=disc/halo1.iso H2_DISC=disc/halo2.iso   # then the ignored h1campaign disc tests
cargo xtask test -p h1campaign
```

## What's left

| Item | State | Where |
|---|---|---|
| `unit_exit_vehicle` mode 1 default | not checked against Halo 2's evaluator (it is a hook, so the converter can change it) | `compile::ADAPTERS` |
| String literal fixup | Halo 2 fixes string literals up at load from `+0xc`; compiled string atoms put the same offset in the data word; untested in the engine | `compile.rs` |
| Salt sequence | `0x8000 \| slot`; the engine rebuilds occupancy from salts; whether it needs a particular sequence isn't established | `compile.rs` |
| Halo 2's 521 unnamed builtins | may cover some "missing" Halo 1 names; aligning the tables by signature between named anchors isn't attempted | `translate.rs` |
| Unnamed sound descriptor 600 | positional evidence only | `identified.rs` |
| Missing builtins stubbed per level | counts in the table above; waits left are tutorials | [campaign-levels.md](campaign-levels.md), "Waits on stubs" |

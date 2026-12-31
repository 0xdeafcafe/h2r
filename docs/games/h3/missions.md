# Halo 3 missions, translated whole

Status: Partly built. Scripts, squads, zones, points and AI objectives are translated. Vignettes are stubs.
Code: `crates/games/h3-mission`. The import calls it from `crates/games/h3-import/src/h3_store_mission.rs`.
Tests: `crates/games/h3-mission/src/tests.rs`; `tests/disc.rs` beside it reads the discs.
Switch: none. It needs Halo 2's `default.xbe` at `<data>/disc/default.xbe`.

`h3_mission::write` takes the scenario [`h3-convert`](campaign.md) makes of a mission's structures and objects, and writes the mission's own scripts, squads and places into it. Every mission goes by the same rules. Without Halo 2's program, or when a translation fails, the import keeps the encounters `h3-convert` links by hand and records why.

```
scnr ─▶ Program ─▶ Translator ─▶ source ─▶ hs::compile ─▶ script tables ─┐
     ├▶ Cast (squads) ───── names ───▲                                   ├▶ Halo 2 scnr
     └▶ Points, zones, objectives ─────┘                                 ┘
```

No mission text is in the repository. The rules name builtins; the scripts come from the player's disc.

## Scripts

`script.rs` turns each expression into Halo 2's source, and `hs::compile` compiles all of it into an empty scenario. The builtins' names come from the exported Halo 2 scenarios (`h1_campaign::exported_scripts`) and the identified rows of [`hs`](../../formats/hs/haloscript.md#where-a-name-comes-from).

| A call | Becomes |
|---|---|
| Halo 2 has it by that name, with as many arguments | itself |
| `calls::RENAMED`, `SHORTER` | Halo 2's name, or its first arguments |
| `calls::rewrite` | other calls that do the same: `volume_test_players` tests the list of players, a folder is each object in it, an effect on a point goes to a flag that stands there |
| `calls::ANSWERED` | a fixed answer |
| Anything else, `calls::DROPPED` too | a stub of the type wanted, counted by name in the losses |

| Rule | Why |
|---|---|
| A statement that does nothing is left out, then a script of none, then the calls of it | A mission has more syntax than Halo 2's 65,535 slots, most of it films and the developers' own text |
| A wait on a stub alone passes, or sleeps its timeout. In an `and` or `or` the stub is left out | It could never end |
| A film's scripts keep no pause and no fade | They end at once, and the script around them gives the player back |
| `(sleep n)` below zero is `sleep_forever` | Halo 2 takes it for no pause |
| A script that takes arguments is written where it is called | Halo 2's take none |
| A startup script first waits for a player | It asks how many there are on its first tick |
| A global that no script sets is its number | The developers' switches settle their branches |
| A script another asks about sets a global as it starts and ends | Halo 2 has no `script_started` |
| `unit_open` and `unit_close` run on a unit that is there | They read one that is none as if it were |
| A call that names what the level does not have is a stub | The engine reads such an index unchecked |

A definition the compiler refuses is left empty and named in the losses. The rest still compile.

## Squads

`cast.rs` writes every squad group, squad and start, whatever script places them. A Halo 3 squad holds fireteams, each with its own count. Each fireteam is a Halo 2 squad, and a squad of several is also a group of its own name, so an `ai` name reaches all of them.

| Halo 3 | Halo 2 |
|---|---|
| A fireteam for some difficulties | its `ai_place` runs on those |
| `(ai_place squad n)` | `n` shared over the fireteams in order, each up to its own count |
| A start's or fireteam's placement script | the start's, by the compiled script's index |
| A squad placed as the level starts | a startup script places it |
| A start whose character or vehicle did not convert | left out, and named |

The import converts every character of the mission's palette with its parents and promotions (`characters::ai::palette`). One Halo 2 has no behaviour for takes its nearest parent's.

## Places

| Block | Rule |
|---|---|
| Script points | each set after the player starts' own, in the first structure that holds all of the set's |
| Zones | in the mission's order, in the structure most of their firing positions are in. One a task uses is written again for each other structure it can be walked in A position's cluster and sector are the joined structure's |
| Flags, trigger volumes | as `h3-convert` writes them. Flags that stand on points follow |
| Cameras | the same rows |
| Chapter titles | the text the import wrote, in Halo 2's own title area |
| Seats | each name is the run of rows Halo 3 compiled it to, for the vehicles that converted |

## Zone sets

A zone set is the structure, or structures, `h3-convert` made of it. `zones.rs` generates `h3_zone_set`, which answers the loaded set's number, and a script for each set that loads its first structure unless one of them is loaded.

Halo 2's switch rows are always on. A volume that `zone_set_trigger_volume_enable` names leaves the rows, and the generated `h3_zone_volumes` watches it while its global is on. A volume that leads to a converted set and has no row is watched too.

## Objectives

`orders.rs` reads each AI objective's tree of tasks. A task that holds squads is a Halo 2 order: its areas, whom it follows, and the flags both games have. The engine passes over a zone whose structure is not loaded (`0x262180`), so an order names an area in every copy of its zone.

`tasks.rs` generates the scripts that hand the orders out.

```
h3_objectives (continuous) ─▶ h3_objective_O ─▶ for each task, by priority:
   every 15 ticks, or the         1. is it open?   its gates, its condition script, latch, deaths
   tick after squads come         2. h3_fill_L     first the squads that hold it, then free ones
                                  3. ai_set_orders to each squad that is new to it
```

| Halo 3 | Here |
|---|---|
| A squad's objective and task | two globals, so a save keeps them. The squad and group rows give the first objective |
| A squad of several fireteams | moves whole |
| `capacity` | the most bodies a task takes, but for a first squad larger than that. The least must be free for it to start |
| `maximum_body_count`, `lifetime_count`, `minimum_strength` | the task is given up when that many have died, or less than that part is left |
| `latch_on`; `latch_off`, `single_use` | stays open once open; stays shut once shut |
| `filter`, `squad_group_filter_index` | settled at import by the squad's characters, vehicles, team and group. A filter on what an actor is doing takes anyone |
| Entry and exhaustion scripts | called by the generated script, unless they can sleep |
| A task's command script | run by each squad that comes to it |
| `ai_task_count` | the living at the task. Squads that have just come count as one until they are placed |
| `ai_task_status` | 0 never held, 1 held, 2 empty, 3 shut, 4 given up, or held once with nobody of the objective left |
| `ai_set_task_condition` | goes over the condition from then on |
| Any other call on an objective or a task | the call on each squad in it |

The generated scripts share registers in globals. An objective is gone over in one tick, so no other script sees them half set.

## What is not translated

| Part | State |
|---|---|
| Vignettes (`vs_*`) | stubs |
| Dialogue | stubs that take no time |
| Films | skipped |
| Equipment, postures, training text, scoring | left out, counted by name |

## Checking

```sh
H3_ISO=disc/halo3.iso H2_DISC=disc/halo2.iso   # then the ignored h3-mission disc test
cargo xtask test -p h3-mission
```

The disc test translates the nine missions, compiles and validates each, and prints what `Report` counts. An import records the same lines under the scenario's `objects` key.

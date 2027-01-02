# Halo 3 missions, translated whole

Status: Partly built. Scripts, squads, zones, points, AI objectives, vignettes, lines and films are translated. Sierra 117's last film and the first of "Crow's Nest" have been watched in the game, without the picture on its screens.
Code: `crates/games/h3-mission`. The import calls it from `crates/games/h3-import/src/h3_store_mission.rs`.
Tests: `crates/games/h3-mission/src/tests.rs`; `tests/disc.rs` beside it reads the discs.
Switch: none. It needs Halo 2's `default.xbe` at `<data>/disc/default.xbe`.

`h3_mission::write` takes the scenario [`h3-convert`](campaign.md) makes of a mission's structures and objects, and writes the mission's own scripts, squads and places into it. Every mission goes by the same rules. Without Halo 2's program, or when a translation fails, the import keeps the encounters `h3-convert` links by hand and records why.

```
scnr ─▶ Program ─▶ Translator ─▶ source ─▶ hs::compile ─▶ script tables ─┐
     ├▶ Cast (squads) ───── names ───▲                                   ├▶ Halo 2 scnr
     └▶ Points, zones, objectives ──┘                                   ┘
```

No mission text is in the repository. The rules name builtins; the scripts come from the player's disc.

## Scripts

`script.rs` turns each expression into Halo 2's source, and `hs::compile` compiles all of it into an empty scenario. The builtins' names come from the exported Halo 2 scenarios (`h1_campaign::exported_scripts`) and the identified rows of [`hs`](../../formats/hs/haloscript.md#where-a-name-comes-from).

| A call | Becomes |
|---|---|
| Halo 2 has it by that name, with as many arguments | itself |
| `calls::RENAMED`, `SHORTER` | Halo 2's name, or its first arguments |
| `calls::rewrite` | other calls that do the same: `volume_test_players` tests the list of players, a folder is each object in it (the nameless ones have names the import made, `scenario::folder_mark`, and are reached by how those start), an effect on a point goes to a flag that stands there |
| `calls::ANSWERED` | a fixed answer |
| Anything else, `calls::DROPPED` too | a stub of the type wanted, counted by name in the losses |

| Rule | Why |
|---|---|
| A statement that does nothing is left out, then a script of none, then the calls of it | A mission has more syntax than Halo 2's 65,535 slots, most of it films and the developers' own text |
| Past the slots all the same, a part that is written again takes the slots of the first (`compiler/share.rs`) | "Halo" would need 93,889. The interpreter only reads a slot, so many callers can stand in one |
| A wait on a stub alone passes, or sleeps its timeout. In an `and` or `or` the stub is left out | It could never end |
| Past them still, what goes is the scripts nothing runs, then the vignettes, then the films (`LeftOut`) | The mission can be played without any of them |
| A film that is not played keeps no pause and no fade | Its scripts end at once, and the script around them gives the player back |
| `(sleep n)` below zero is `sleep_forever` | Halo 2 takes it for no pause |
| A script that takes arguments is written where it is called | Halo 2's take none |
| A startup script first waits for a player | It asks how many there are on its first tick |
| A global that no script sets is its number | The developers' switches settle their branches |
| A script another asks about sets a global as it starts and ends | Halo 2 has no `script_started` |
| `unit_open` and `unit_close` run on a unit that is there | They read one that is none as if it were |
| An animation graph only a script names is converted by the import (`h3_mission::graphs`) | No object of the level brings a vignette's own |
| A call that names what the level does not have is a stub | The engine reads such an index unchecked |

A definition the compiler refuses is left empty and named in the losses. The rest still compile.

## Squads

`cast.rs` writes every squad group, squad and start, whatever script places them. A Halo 3 squad holds fireteams, each with its own count. Each fireteam is a Halo 2 squad, and a squad of several is also a group of its own name, so an `ai` name reaches all of them.

| Halo 3 | Halo 2 |
|---|---|
| A fireteam for some difficulties | its `ai_place` runs on those |
| `(ai_place squad n)` | `n` shared over the fireteams in order, each up to its own count; what is left goes to those with starts for more |
| A start's or fireteam's placement script | the start's, by the compiled script's index |
| A squad placed as the level starts | a startup script places it |
| A start whose character or vehicle did not convert | left out, and named |
| A start on an object of the level (`reference_frame_index`: an island of Halo's run, a watchtower) | where that object is placed (`squad_starts::stands`); one on a Scarab is left out |
| A start with a vehicle and no character | Halo 2 places nothing there (`0x00203780`), so the vehicle is an object of the level, named by `squad_starts::ride_name`; `ai_place` makes it, and a script that asks for the start's vehicle gets it |
| A body Halo 2 has none of its own for | over the unit most like it (`characters::MORE_ACTORS`): ODSTs and workers are Marines, a Jump Pack Brute is a Brute who walks, the tank form is the Juggernaut |

The import converts every character of the mission's palette with its parents and promotions (`characters::ai::palette`). One Halo 2 has no behaviour for takes its nearest parent's.

A mission's door that opens by itself (a machine of type door whose placement does not say otherwise) and has no position group gets one of its own (`campaign_objects::write`). Halo 2's door update (`0x00115571`) opens a door for a unit in its radius by setting that group, and does nothing for a door with none.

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

A mission has every zone set it is played in ([geometry.md](geometry.md#the-zone-sets-of-a-mission)). Each is the structure, or structures, `h3-convert` made of it. `zones.rs` generates `h3_zone_set`, which answers the loaded set's number, and a script for each set that loads it unless it is loaded. Of several structures that is the first that has most of the rooms the player can be in whole.

Zone sets that share their structures have a global, `h3_zone_of_N`, that says which of them is loaded. The script that loads one sets it.

Halo 2's switch rows are always on. A volume that `zone_set_trigger_volume_enable` names leaves the rows, and the generated `h3_zone_volumes` watches it while its global is on. A volume that leads to a converted set and has no row is watched too, and so is one that leads to a set with shared structures. Where the level has rows for a watched volume, the script changes structure as they would.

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
| `priority` | the highest number is offered squads first. Each of the 3,197 tasks of the nine missions is linked to one of its own number (373) or a lower one (1,594), never a higher |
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

## Vignettes

A script plays a scene with actors it takes off the mission's squads. Halo 2 has no `vs_*`: it steers an actor from a command script that runs on him. `vignettes.rs` makes each thing a scene tells an actor a command script, and the scene runs it on him.

```
(vs_go_to X true p)  ─▶  on X, in a queue:                  the scene:
                         1 h3_vs_do_N   settings, cs_go_to    waits while 1 is queued,
                         2 h3_vs_do_M   settings, stays       60 seconds at most
                         3 h3_vignette_S  lets him go
```

The third, the tether, says the actor is still in scene `S`. One who died, was cut short or was given another command script has it no longer. Every call asks for it first, so the scene goes on without him.

| Halo 3 | Here |
|---|---|
| `vs_cast` | each line named is a role. It gets the living actor of the squads nearest a player that no scene has, or only one of a lower priority. The scene waits 3 seconds at most, and a role nobody fills is no one |
| `vs_role` | the actor of that role in the last cast |
| `vs_enable_*`, `vs_look*`, `vs_aim*`, `vs_face*`, `vs_shoot*`, `vs_crouch`, `vs_movement_mode`, `vs_vehicle_speed`, `vs_force_combat_status` | a setting: the `cs_` of the same name, said again in each of his command scripts from then on |
| `vs_abort_on_*` | the same. An actor who aborts leaves the scene, and the scene goes on |
| `vs_go_to*`, `vs_fly_to*`, `vs_swarm_to`, `vs_approach*`, `vs_move_in_direction`, `vs_go_to_vehicle`, `vs_grenade`, `vs_jump` | the `cs_` of the same name, and a wait for its end when it blocks |
| `vs_custom_animation` | `cs_custom_animation`. The `_loop` is `custom_animation_loop` on his unit, and after the `_death` he is killed |
| `vs_teleport`, `vs_stop_custom_animation` | waited for, since the next thing he is told would replace them |
| `vs_running_atom*` | whether his last order is still queued |
| A squad's or a group's name | every actor the scene cast from it |
| An actor the scene did not cast, `vs_reserve` | taken into the scene, or steered in the one that has him |
| `vs_release`, `vs_release_all`, the end of the script, `sleep_forever` on it | he goes back to his squad |
| `vs_set_cleanup_script` | not run: a scene always reaches its own end |

Settings are followed through a script as it is written: one set in a branch counts as set after it. Of several calls to an actor in one tick only the last is run, with all that is set by then.

All scenes together hold 12 actors. A mission whose scripts do not fit with the scenes in them, and without the scripts nothing runs, is compiled without the scenes. The losses say so.

## Lines

Both games keep a mission's lines in a dialogue tag the scenario names (`mdlg`): a line has takes, one for each voice that can say it, and a script plays the line by name. Each take is a sound the import converts with the rest ([sound.md](sound.md)). `lines.rs` plays the takes the scripts say, and writes a dialogue tag of those alone.

```
(vs_play_line X true "l")  ─▶  a take of "l", by X's voice  ─▶  (sleep (if X lives
                                                                   (ai_play_line_on_object X's body "l")
                                                                   0))
```

Halo 2's `ai_play_line` (`0x291ea0`) is silent for an actor whose voice has no take of the line, and a converted actor has no voice. Its `ai_play_line_on_object` (`0x292080`) plays the first take from any object, or to everyone from none, and answers the ticks it lasts. So each line is that call, and a take that is not its line's first is written as a line of its own (`name@take`).

| Halo 3 | Here |
|---|---|
| `ai_play_line`, `ai_play_line_at_player` | from the actor's body. One who is dead, or was never cast, says nothing and takes no time. He does not turn to the player |
| `ai_play_line_on_object` | from the object. On none, or on one the level does not have, everyone hears it |
| An actor whose squad did not convert | everyone hears him |
| `ai_play_line_on_point_set` | everyone hears it: Halo 2 has no line from several places |
| `vs_play_line` | from the actor. The scene waits when it blocks, and he goes on with what he does |
| `vs_running_atom`, `vs_running_atom_dialogue` | also whether his last line is still heard (`sound_impulse_language_time`) |
| `cs_play_line` | from the actor. His command script waits for the end |
| `cs_play_sound`, `vs_stop_sound` | the sound alone |
| Which take | the one most starts of the speaker's squad have the voice for, by their characters' variants. Else the first |
| A line in a variable | its first take, without its words |
| The sound effect | by Halo 3's name. Halo 2 has `radio_default` and `radio_3d`; `cortana_mission`, `radio`, `mission` and `object` name nothing and the take is heard clean |
| The words | `cinematic_subtitle`, for a take the mission's subtitle list has. It has the films' lines and a few others. The player's subtitle setting decides whether they show |

A script waits for a line only where it does in Halo 3: most calls stand in a `sleep`.

A take is mono Xbox ADPCM at 44,100 Hz, 24.8 KB a second, and is in the level once however often it is said. The import's losses give each mission's count and seconds.

| Mission | Lines | Seconds | MiB |
|---|---|---|---|
| `010_jungle` | 120 | 235 | 5.9 |
| `020_base` | 256 | 593 | 14.1 |
| `030_outskirts` | 129 | 288 | 6.8 |
| `040_voi` | 127 | 258 | 6.1 |
| `050_floodvoi` | 62 | 167 | 6.3 |
| `070_waste` | 242 | 549 | 13.0 |
| `100_citadel` | 111 | 269 | 6.4 |
| `110_hc` | 62 | 204 | 7.2 |
| `120_halo` | 74 | 181 | 4.3 |

## Screens

A screen shows what a second camera sees: Miranda and Truth in "Crow's Nest" stand in sets of their own, out of the player's sight. Both games have that camera, and the scripts aim it ([texture-camera.md](../../engine/native-render/world/texture-camera.md)). [Screens](material-inputs.md#screens) has the materials.

```
(texture_camera_set_object_marker "gift_cam" "marker" 40)
   ─▶ (set h3_screen 1) (pvs_set_object "gift_cam") and the call itself
h3_screens (continuous) ─▶ the same call each tick while h3_screen is 1
(texture_camera_off) ─▶ (pvs_clear) if one was on, (set h3_screen 0), the call
```

| Halo 3 | Here |
|---|---|
| The camera stays on until a script turns it off | Halo 2 turns it off after every frame outside a cinematic (`0x00025820`), so `screens.rs` generates the script that aims it each tick |
| What the camera sees moves | the camera is the one place `pvs_set_object` keeps awake. It is let go with the camera |
| `texture_camera_on` | left out: the next call says at what |
| A camera on an actor of a film | left out: it makes the reflection in his visor |
| `texture_camera_exposure`, `_near_plane`, `_enable_dynamic_lights` | left out, counted by name |

## Films

Halo 3 keeps a film as data: a `cine` tag lists its scenes, and each scene's `cisc` tag lists who is in it and its shots. A shot has a camera for every tick, and its lines, music and effects. The mission's scripts say when each thing happens and name all of it by its place in the tags. `h3_map::campaign::films` reads both.

Halo 2's own films are a camera animation and the actors' animations, played from one anchor. The import makes the same tags of Halo 3's data (`h3_convert::films`), and `films.rs` says each script call in Halo 2's words.

```
cine ─▶ cisc ─┬─ shots' cameras ─▶ one jmad a film, a clip a shot ──┐
              ├─ objects ────────▶ scen + hlmt, one a look ─────────┼─▶ scenario: a name and a placement
              └─ their graphs ───▶ jmad on the model's bones ───────┘   each, made only by a script
mission's scripts ───────────────────────────────────────────────────▶ Halo 2's film calls
```

An actor is scenery, whatever it is in Halo 3. A film moves every bone of it, so it needs no mind and no physics, and a body only a film has converts like any other. One who is in many scenes has one object name.

| Halo 3 | Here |
|---|---|
| `camera_set_cinematic_scene` | `camera_set_animation_relative` on the shot's clip, from the scene's flag |
| The shot's lens | `camera_set_field_of_view` at the first tick's angle, then straight to the last tick's over the shot. The angle is the frame's focal length on the globals' film width (`matg + 0x1a4`, `+0x10`, 76 mm), across a 4:3 picture as Halo 2's is. The angle stored in the frame is for 36 mm and Halo 3 never reads it (`0x82291a38`). A lens that strays more than 2 degrees from that is a loss |
| `cinematic_scripting_create_and_animate_cinematic_object` | `object_create_anew` in the first shot the actor is in, and `scenery_animation_start_relative` from the anchor in each |
| The anchor | Halo 3's own anchor object, made at the scene's flag with the first actor |
| `cinematic_object_get*` | the actor's object name |
| `object_hide` | once. An actor who is hidden already, or not there yet, is left alone, and one who plays again is shown |
| `cinematic_scripting_start_dialogue` | `sound_impulse_start` from the actor, and his words by `cinematic_subtitle` |
| `cinematic_scripting_start_music` | the sound or the loop from everywhere, or its end |
| `cinematic_scripting_start_effect` | `effect_new_on_object_marker` on the actor the data names |
| `cinematic_scripting_fade_out`, `cinematic_show_letterbox_immediate` | `fade_out`, `cinematic_show_letterbox` |
| `cinematic_destroy` | Halo 2's usual lens again, 70 degrees, the screens' camera off and the exposure the level's |
| A scene's extra camera of type `texture` (`cisc + 0x54`) | the camera of the film's screens: Halo 3's own camera object, made in each shot that has it on, plays its frames as a clip from the scene's anchor, and the [texture camera](#screens) looks from it with the lens of its first tick |
| Waits, `fade_in`, `object_set_function_variable`, `cinematic_start` and `cinematic_stop` | the same calls |

### Mouths in a film

A film's clips leave the mouth shut, and the words are in its lines. Each line names its speaker and the tick of the shot it starts at. `h3_mission::films::said` finds the clip the scripts give that actor in each shot, and when the line starts for it: a line goes on over the clips of the shots after its own. `h3_convert::films::actor` then lays the line's shapes over the clip ([animation.md](animation.md#faces)).

Lord Hood's voice comes from a speaker in the room. A silent line of his own, `..._lipsync`, moves his mouth at the same tick.

### Lights

Each shot gives its actors a look (`nclt`): the share of the level's light an actor keeps, and lamps of his own. A lamp has a colour, a strength and two angles from the shot's first camera.

| Part | What it is |
|---|---|
| `direction`, `front_back` | towards the lamp: `-(cos b ahead + sin a sin b left - cos a sin b up)`, `a` and `b` in degrees (`0x82300d90`). `b` 0 is from the camera, and `a` 0 from above |
| `intensity`, `color` | a white surface facing it shows `color (2^intensity - 1)` (`0x822b9110`), as a directional light of three SH bands (`0x823008e8`) |
| `level_light` | the share of the level's SH he keeps (`0x8257f0c8`) |
| `environment_darken` of the shot | all but the lamps is eight stops darker for each 1 of it (`0x8244d778`) |
| `lights` | `ligh` tags that hang near him and light the others too: left out, counted. An actor with no lamps keeps all of the level's light, where Halo 3 leaves him to these |

The import works out each lamp's side and colour (`films::Lamp`). The mission's script gives them to the actors by the host builtins `film_lights_set`, `film_light_keep` and `film_light_add`, and `h3_render::probe::lit_by_a_film` mixes them into the object's probe.

An actor wider than 2.5 is a room, as the bridge behind Lord Hood is. Halo 3 shades it by the light each of its vertices can see (its PRT), which is not drawn, so it keeps the level's light.

### What a film leaves out

| Part | State |
|---|---|
| `render_exposure`, `render_exposure_fade_out` | the host builtins of the same names ([haloscript.md](../../formats/hs/haloscript.md#host-builtins)) |
| `cinematic_lights_initialize_for_shot`, `cinematic_lights_destroy` | the lamps of each actor in the shot ([Lights](#lights)) |
| Its clip planes and depth of field | left out, counted by name |
| A face's mood | left out: a mouth makes its neutral shapes, whatever the brows do |
| The screens of `030la`, `040lb` and `120la`, and the wall hanging of `100lc` | show what they do with no camera: of the missions whose films ask for one only "Crow's Nest" has the camera object |
| What an actor wears or holds by his look, and the player's own colours | left off. A weapon the film lists as an actor is there |
| A zone set only a film at the end of the mission loads | not converted, so the film is played before whatever is loaded |
| An effect on no actor, and Cortana's effects on the screen | left out |
| An actor the game itself brings, or whose model does not convert | missing, and named |
| A film the reader or the compiler refuses | skipped, and named |

`cargo run -p h3-map --example h3_films -- DISC.iso 010_jungle` prints each scene's anchor, first camera, lens, actors and shot lengths.

## What is not translated

| Part | State |
|---|---|
| Gestures (`vs_action`, `cs_action`), stowing and drawing a weapon, walking, a secondary trigger, activities | stubs: Halo 2's command scripts have none of them |
| An animation played from a point | played where the actor stands |
| Films | see [what a film leaves out](#what-a-film-leaves-out) |
| Lines | he does not turn to whom he speaks |
| An objective's text on the HUD | shown as a title, where Halo 2 shows its own |
| Equipment, postures, training text, scoring | left out, counted by name |

## Checking

```sh
H3_ISO=disc/halo3.iso H2_DISC=disc/halo2.iso   # then the ignored h3-mission disc test
cargo xtask test -p h3-mission
```

The disc test translates the nine missions, compiles and validates each, and prints what `Report` counts. An import records the same lines under the scenario's `objects` key.

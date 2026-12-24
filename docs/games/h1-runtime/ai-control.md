# Halo 1 encounter script controls

Status: Built. Static disc analysis and synthetic guest tests cover it; behaviour in a game run is not verified.
Code: `crates/games/h1-campaign/src/scripts/aicontrol.rs` (bindings by opcode, signature and XBE address), `crates/games/h1-campaign/src/ai/control.rs` (orders and migration destinations), `crates/games/h1-runtime/src/h1_ai_control.rs` and `h1_ai_control/` (runtime), `crates/games/h1-tags/src/ai_slots.rs` (slot claims). Tests: see "Tests".
Switch: none.

```text
 Halo 1 scenario + scripts              converter (h1-campaign)                   Halo 2 runtime (h1-runtime)
 ─────────────────────────              ──────────────────────                   ────────────────────────
 encounters, platoons, squads ───────►  ai::control: orders, destinations  ───►  squads, orders, seat map
 ai_* script calls ──────────────────►  scripts::aicontrol: opcode binds  ────►  Halo 2 interpreter evaluators
                                        (slot 300 marker, slot 241 mark)         + h1_ai_control hooks
```

The converter plans orders and migration destinations from the original
Halo 1 references before it strips empty squads. The compiled map runs on
Halo 2's interpreter, squads, orders and seat mapping table. Addresses are
from the owner's retail Xbox executables; Halo 1 addresses are labelled, bare
ones are Halo 2.

## Controls

| Halo 1 control | Binding and evidence |
|---|---|
| `ai_magically_see_encounter` | Halo 2 `ai_magically_see` (304). Evaluator `0x002a5360` calls `0x00273ac0`, which updates the matching perception records. |
| `ai_magically_see_unit` | `ai_magically_see_object` (305). Callee `0x00273d30` takes a bare squad index; `h1_ai_control` enumerates member squads of a converted encounter and calls it for each. |
| `ai_magically_see_players` | Halo 1 `0x00141f10` reads each player unit at `+0x34`. Converted scripts use descriptor 300 (a discarded `(ai) -> void` entry unused in the Halo 2 map survey). The hook evaluates the argument through `0x00209d50`, walks occupied player records and sends live player units to the routine behind 305. |
| `ai_attack`, `ai_defend` | Halo 1 `0x0013eee0` resolves an encounter to its platoons and a squad to its own. The compiler picks each member's attacking or defending order with `ai_set_orders` (333) from the firing position groups at Halo 1 squad `+0x54` and `+0x60`. Halo 2 `0x00275cb0` dispatches the order. |
| `ai_retreat`, `ai_maneuver`, `ai_maneuver_enable` | The explicit requests share Halo 1 callee `0x001404e0` and arm the same persistent latch as the tag trigger. The enable switch gates movement independently (`0x00140460`). The converter keeps destinations at squad `+0x4e` ahead of other empty squads and snapshots actors before moving them. |
| Automatic platoon triggers | Source conditions at platoon `+0x30` and `+0x3c`. A continuous script reads native squad counts and vitality against the nine thresholds of Halo 1 `0x0013af30`, per platoon or whole encounter. The maneuver latches before the combat-state check (`0x0013b080`). Native order dispatch applies the opposite of the initial combat order. |
| `ai_follow_target_players`, `_ai`, `_unit`, `_disable` | The registry stores the target apart from combat orders, as Halo 1 `0x000efd90`-`0x000eff19` do. It resolves a live target each tick (also outside the encounter) and refreshes Halo 2's area set (`0x00204450`). The collector uses squad `+0x80` as the target object; the area iterator at `0x00205039` reads it and keeps the current combat order. Retained empty squads get a starting order wherever the source gives them firing-position areas. |
| `ai_follow_distance` | Evaluated by the VM on each set; applies to the next area calculation and to automatic migration. Halo 1 uses 2 m when the distance is nonpositive (`0x0013cf2a`-`0x0013cf45`). |
| `ai_automatic_migration_target` | Keeps Halo 1 squad flag `0x20` and the separately enabled destination bit (setter `0x00140014`). The follow tick scores the original firing coordinates and the union of the three masks for the platoon's posture (`0x0013caa0`, `0x0013cd80`), uses the farthest occupied destination for hysteresis (`0x0013cf45`) and moves participants through `0x001e3400`. Scoring runs across BSPs, so an empty native area set does not block selection. An encounter with no authored firing positions has no automatic destination. Disabling a destination lets its actors move elsewhere. |
| `ai_migrate` | Halo 2 308 takes encounter sources and bare squad destinations and rejects group destinations (`0x002a54cc`). The converter resolves literal encounter and platoon destinations per source squad, preferring compatible variants and character types as Halo 1 `0x001402a0` does; platoon sources expand to member squads. |
| `ai_migrate_and_speak` | Moves the actors and requests the combat vocalisation `0x0020ba60` per changed actor. Halo 1 picks advance or retreat in `0x00141fc0` and speaks after moving (`0x00141d0c`). Halo 2 `adlg` events 111 and 114 resolve through the index at `+0x1c` to patterns 138 (`newordr_advance`) and 144 (`newordr_retreat`); the native system picks a voice line and applies its gate. |
| `ai_migrate_by_unit` | Evaluates the object list, collects actors of its units and vehicle riders, migrates each with `0x001e3400`. Group destinations prefer a squad of the same actor type. |
| `ai_free`, `ai_free_units` | `0x001e3400` with no destination: unlinks the squad (`0x00203ed0`), puts the actor on the free list (`0x00203f60`). A unit-list argument is traversed through the native list pool. |
| `ai_attach_free` | Compiles the variant token to a rebuilt `char` at the original tag path (source `actr` perception, `actv` vitality and weapon tuning fill the Halo 2 character). Hook: `0x001e0160` with no squad; `0x001e0d98` replaces a previous actor. Halo 1 allocator and free-list: `0x0014b810`, `0x0013bdd0`. |
| `ai_teleport_to_starting_location` and its unsupported-only form | Halo 1 `0x00141510` skips seated actors in the conditional form and casts a 2 m ray down from 0.4 m above the unit. Halo 2 `0x001697c0` tests front-facing BSP geometry, `0x000b7430` sets the transform, `0x000b7360` wakes physics. Authored required starts go first; the ordinary pool resets only on exhaustion (`0x0013b270`, `0x0013b500`). The spawn selector `0x002039d0` shares these reservations and honours the wave's exclusions; explicit starts consume the same bits (`0x00203780`). Both forms use slot 300 markers 38 and 39. |
| `ai_grenades` | Native 280. Halo 2 `0x002a4da1` writes AI globals `+0x340`, read at `0x001ae48b` and `0x001e2d69`. Halo 1 `0x000f086d`. |
| `ai` | Halo 2's unnamed 278 (`0x002a4d00`, `(boolean) -> void`, unused by retail scripts). Halo 1 283 (`0x000f08c0`) stores the boolean at `[0x002fa248]+0` (`0x000f08ed`); 278 stores it at `[0x004f55d0]+0` (`0x002a4d31`) and 279 (`0x002a4d40`) reads it back. Both `ai_update` loops (Halo 1 `0x0014a162`, Halo 2 `0x001c83c0`) check `+1`, then run actors only while `+0` is set; the first tick after it clears runs a teardown once (`0x0014bfc0`, `0x001e3240`) and clears `+2`. a30 and b30 call it. Test: `ai_binds_halo2_s_global_ai_switch`. |
| `ai_spawn_actor` | Two-argument `ai_place` (291, `0x002a5010`) with count 1; a literal platoon's first member is chosen as Halo 1 `0x001422c0` does. Plain `ai_place` is 290. |
| `ai_go_to_vehicle`, `_override` | Halo 2 pathing and seat assignment `0x00274a50`. Normal entry skips actors already queued to board (Halo 1 `0x00141819`). Override uses 343, which writes the transport command into slot 1 via `0x001a80e0` and invalidates the commands it replaces. The [seat mapping](../h1/objects/models.md#animation-names) keeps the requested passenger row and side. |
| `ai_vehicle_encounter`, `ai_vehicle_enterable_*`, `ai_going_to_vehicle` | Salted vehicle handles and persistent script globals hold the registry (96 vehicle records on maps using the setters). Halo 1 `0x00140e70` assigns the vehicle and moves occupants; `0x0013f2d0` defaults boarding distance to 8 m, and the setters add team, actor-type or squad criteria. Seats come from `0x00274a50`, riders move with `0x001e3400`. The count reads queued type `0x4c` commands and their vehicle dwords (`0x00274d47`, copied to the actor queue at `0x001a81de`). |
| `ai_link_activation` | A continuous call reads each squad's active bit (`0x00203ca4`), follows links from active encounters and calls the activator `0x00203bf0` for linked squads. Halo 1 setter `0x0013a680` allows three links per source. |
| `ai_try_to_fight`, `_player`, `_nothing` | A salted actor handle owns the preference (Halo 1 `0x0013f710`-`0x0013f7c9`). It adds the stock 10-point preferred-target bonus in the scorer `0x00265d30`; clearing it restores ordinary selection. |
| `ai_playfight` | Halo 1's 0.3 outgoing damage multiplier (`0x001475f5`, applied for the damage owner at `0x0009575c`) lives in the actor damage modifier `0x001c8440`. Burst setup `0x001fe620` applies the 0.6 duration multiplier and doubles angular spread plus one degree (`0x00162436`, `0x00162492`); the pause `0x001fed70` uses 1.7 (`0x001616ea`). Native firing and hit processing stay. |
| `ai_timer_expire` | Literal platoons compile to members; computed selections are accepted. Halo 1 `0x0013bcfa` truncates delays to 30 Hz ticks; the encounter index picks its phase every 15 ticks (`0x0013eae0`); the first update with an alerted actor above baseline latches the countdown (`0x0013db0c`), later updates subtract 15. Bit 3 holds the timer until explicit expiry or combat level 5 (`0x00167bff`); bit 4 reveals players on expiry (`0x0013e200`). Rebuilt maps use the Halo 1 awareness table on the focused prop, with alert reports and heard shots forcing the release level (below). The hold zeroes the throttle (`0x001e4403`) and skips the behaviour update (`0x001a7cc0`). |
| `ai_status` | The combat-status ladder and comparison lowering stay in `h1_campaign::scripts::compile`. Status 6 maps to Halo 2 visible status ([scripts.md](../h1/campaign/scripts.md)). |
| `ai_living_fraction` | Halo 2 327: `0x002a59a0` divides living by spawned actors from `0x00273f30`. |
| `ai_detach`, `ai_braindead_by_unit` | Native 288 (`0x002a4f20`) detaches the unit's actor; 312 (`0x002a55f0`) calls `0x00274f30` for the object list and its attached units. |
| `ai_force_active`, `_by_unit`, `ai_allow_dormant` | 317 and 318 (callees `0x00275a50`, `0x00275ad0`) set the activation overrides. Halo 1 `0x0013ff90` writes the inverse to the squad override, so the adapter calls 317 with `not allow`. |
| `ai_allegiance_remove`, `_broken`, `ai_set_team` | 310 (`0x002a5540`), 332 (`0x002a5b70`), 322 (`0x002a5850`, writes the actor team). |
| `ai_dialogue_triggers` | `ai_dialogue_enable` (281) writes the Halo 2 gate at `0x002a4df1`; Halo 1's gate is `0x000f08ad`. |
| `ai_reconnect` | Halo 1 `0x000ed620` returns void immediately; the compiler keeps that. |

The scenario order fields `+0x4c` and `+0x4e` are distinct: `0x00202abe`
indexes the static script block by `+0x4c` and `0x00204f11` indexes the
runtime squad table by `+0x4e`. `h1_campaign::ai::h2::Order` exposes both and
the converter writes them at those offsets.

## Builtin slot claims

`h1_tags::ai_slots::CLAIMS` lists the slots the campaign hooks.
The [script VM](../../formats/hs/hs_vm.md) reads the `h1_ai_control` token
and marker before evaluating the arguments.

On a10, `mission_bridge`
attaches an actor to Keyes with a unit and a character tag index.
Both values reach the hook in the parked guest frame. Other calls
sharing the evaluator keep their own signatures.

The evaluators of slots 300 (`0x002ab6c0`) and 241 (`0x002a4310`) stay on the guest (`engine::hs_runtime::builtins::HOOKED`): a `sim_script::natives` body there would answer before the hook and let the lift prune the entry, and the feature is then off at install (test `no_hooked_evaluator_has_a_rust_body`).

| Slot | Retail descriptor | Use in converted maps |
|---|---|---|
| 241 | `(unit) -> short`, `0x002a4310` | A marked `ai_going_to_vehicle` call counts pending boarders; unmarked calls count the unit's grenades. |
| 300 | `(ai) -> void`, discard evaluator `0x002ab6c0` | A function-head data word starting `0x4831` selects the operation and argument types; an unmarked call gives player awareness. |
| 305 | `(ai, object) -> void`, `0x002a53b0` | Group-aware object awareness. |

## Task-specific squad areas

The scenario supplies the tactics independently of the character palette.
Attack and defence each select a native order. Its primary areas are the
ordinary positions for that posture. Two actors can use different lists
on the same tick without changing the squad's order or its migration state.

| Active Halo 2 behaviour | Area list |
|---|---|
| Guard (5) | Guard for the current posture |
| Presearch (27, 28), search, uncover, investigate (34–36), postsearch, cover-me investigate (39, 40) | Search for the current posture |
| Pursuit sync or pursuit (37, 38) | Pursuit for either posture |
| Other behaviour or no distinct, usable list | Current order |

The behaviour is the top frame at actor `+0x90 + 0x40 × top`, with the
stack's top the `i16` at `+0x190`, as `world.ai` reads it. The names come
from the Halo 2 table at `0x0046f0c8`.

An area's flag bit 0 (`+0x20`) must equal whether the actor has a target
reference (`+0x26c` not none), as `0x00262180` and `0x00262590` test it.
Nothing more of the bit is known, so the code calls it `flag0`.

`crates/engine/sim-ai/src/order_areas.rs` holds the selection rules once,
for both places an actor's areas are walked:

| Path | Candidates (`0x00261ec0`) | Held position (`0x00262590`) |
|---|---|---|
| Native AI row | `props::third` walk, from `0x002605d0` through `0x00261d20` | `props::third::firing_position_valid` |
| Guest callers | hook `AI_ORDER_AREAS`, reached from `0x001bcfd0` through `0x00261d20` | hook `AI_ORDER_CONTAINS`, reached from `0x001b1f70` |

The guest hooks are the `ai-order-areas` feature
(`crates/extensions/game-core/src/order_areas.rs`, re-exported in
`game`). They take the rules through
`sim_bridge::sim_ai_host::order_areas`.

Natively, the selected order's primary list replaces the current order's
in the same walk. The guest hook calls `0x00262180` for each selected
area. Either way Halo 2 still expands each area, checks sectors, scores
positions and finds routes.

Explicit runtime areas, secondary lists, linked orders and unmarked orders
keep the ordinary walk. So do a walk of another squad's order, active
command scripts, behaviours with no task, and any row out of range. The
rules refuse an unmarked order before they read the actor, so ordinary
orders cost the native walk no extra actor read. They validate the whole
selected list before any area is placed.

`crates/formats/tags/src/order_areas.rs` defines the optional fields on
each 124-byte order (`sim_tags::order_areas` re-exports it). Word `+0x22`
is `0x5a00` with bits 0, 1 and 2 for search, guard and pursuit. Word
`+0x2a` indexes the first appended order.

The selected bits name consecutive primary lists in that order. Empty and
equal lists need no extra row. Unmarked native orders and invalid
descriptors use the original functions.

The behaviour mapping is an approximation. Halo 1 `0x0015df10` reads
seven masks at squad `+0x54`. Mode 5 uses pursuit, 4 uses the posture's
guard mask and 1 uses defending guard. Other requests use the posture
and the actor's search flag at `+0x98`, with explicit overrides.

Halo 1 `0x00160bbc` can also combine ordinary and search masks and
prefer one subset. Halo 2 uses its own ranking and retries.

## Playfight and uncover

| Part | Behaviour |
|---|---|
| Playfight | Halo 1 `0x00163c8c` skips the actor definition's time and vitality tests, then checks restrictions. Presearch `0x001b44d0` skips its character prerequisite during playfight and keeps the live-target and safety checks. Halo 2's rank `0x001b84a0` has no matching time or vitality test. |
| Platoon flag `0x1` | Requests uncover once per actor migration (Halo 1 queues at `0x0014ff6d`, consumes at `0x001673d0`). Halo 2 behaviour 35 uses installer `0x001a80e0` and the record at `0x0047e908`. Halo 1 passes target `NONE` to its point selector (`0x0016e070`), so the marked record uses the non-targeted planner `0x001b1f70`: it searches the active squad areas (`0x002605d0`), installs the path (`0x002626b0`) and continues through `0x001b8c60`. The native point picker and pathfinder stay. |
| Ordinary uncover | Time and recent body damage come from source `actr` `+0x2d8` and `+0x324`. Condition `0x00163c50` ignores a nonpositive requirement; a positive time requirement blocks at combat level 7, else needs a full interval since the last recognition. Damage must meet the authored fraction. Palette characters with different requirements get distinct guest tag IDs over the same retail payload; the aliases keep the unit reads at `0x00200d11` and inherited properties, and scenario script references carry the IDs through relocation. |
| Callbacks | Rank `0x001b84a0`, presearch `0x001b44d0` and entry `0x001b8540` apply the requirements; forced maneuvers and playfights keep the Halo 1 threshold exception. The damage packet stores applied normalised damage at `0x000d8e5e`; the accumulator caps at 1 and decays by 1/60 from age 60 source ticks (Halo 1 `0x000951cb`, `0x000966e6`). The recognition timestamp `0x00265006` stands in for Halo 1 `0x0015582e`; the focus hook `0x00266640` keeps it across lost sight and clears it on a target change (`0x00152e76`). |
| Rebuilt timers | Use the source focused-prop awareness decision (`0x0015080c`, combat table `0x001f025c`) with the interest from `0x00267798`: raw relation, recognition, visibility probe, recent threat, memory and target vitality, authored guard baselines and an actor-local alert latch. A map without the `h1_ai_perception_state` marker (`h1_tags::ai_slots::PERCEPTION_STATE`) keeps plain timer logic. |

## Alert reports and forced combat levels

Halo 1 keeps both on the unit. The alert-report copy (Halo 1 `0x0014e200`,
Halo 2 `0x0014e8a0`) moves the alert bits at unit `+0xc0` and the sighting
timestamps at `+0xb8`, `+0x3e4`, `+0x3e8` between linked units of an
encounter. The event-report path (Halo 1 `0x001505f0`, run from the queue
`0x0014d3a0`; Halo 2 `0x001506e7`) sets or clears forced-combat bit 30 of
unit `+0x134`. Halo 2 selects no interest for such an actor, so
`h1_ai_control::reports` rebuilds both:

| Event | Native replacement |
|---|---|
| Alert copy | The timer tick spreads the strongest alarmed contact of an encounter to its members (level, alert latch, sighting sample). |
| Shot report | A muzzle report at the native weapon-fire point forces the release level for 3 s. The converted `firing_noise` decides whether a shot reports (the silent end of Halo 1's trigger `+0x2e` enum); each hearing actor's reach is 3 times the weapon's authored loudness plus the hearing unit's radius (Halo 1 `0x0014e379`). The perception table's weapon rows carry the loudness from `weap +0x270`; a missing row contributes zero. |

Both feed the timer tick and the movement hold. Script references resolve
by group and name (`h1_campaign::scenario::reference_group`: Halo 1 `antr`,
`mod2` and shader groups are Halo 2 `jmad`, `mode` and `shad`). A converted
weapon shares its path with its model and animation graph, so the weapon
rows sit at the end of the references and an unresolved weapon row is a
conversion error ("script AI weapon reference", `scenario.rs`): dropping it
would shift every row after it. References added after the script compile
(c10's video bitmaps, `cutscenes::install_video`) go in front of the
perception rows.

**The hold at behaviour sites.** Halo 1 checks the combat-timer hold at each
behaviour call site, so a held actor does not advance while its squad counts
down. `AI_UPDATE_BEHAVIORS` (`0x001a7cc0`, the walk over the 0x40-stride
records at actor `+0x90` dispatched through `0x46eeb8`) runs in Rust.
`h1_ai_control::behaviour_held` registers through `BEHAVIOUR_HELD` for
both the World row and the guest entry. It stops an actor whose squad
timer is active and unreleased. The throttle written
by `AI_SUBMIT_UNIT_CONTROL` uses the same predicate
(`h1_ai_control::timers::held`).

**Substitute major upgrades.** A substitute character promotes through its
`char` tag's major reference (`+0x24`). A Halo 2-only major no Halo 1 variant
names would have no perception row, so
`h1_campaign::ai_control_characters::inherit_majors` copies each registered
character's thresholds onto its major (built fixups, pinned bytes and alias
payloads alike), keeping a major's own rule when a variant supplies one.

- One major cannot carry two authored sets, because the runtime finds a
  promoted actor's row by character (b30 and c40 promote differently tuned
  elites to `elite_major`).
- A palette character whose thresholds differ from its major's is rebuilt as
  `h1_ai\promoted_N`, which promotes to `h1_ai\promoted_N_major`, a child of
  the major. Both carry the variant's thresholds and the palette entry names
  the child.
- A child inherits its parent's property blocks and carries its flags, unit,
  creature and style (squad setup reads the unit at `0x00200d11`).
- A conflicting character no palette entry names is a conversion error.
- A donor-map character holds its references as remapped datums in its bytes
  with no fixups (`tags::schema::transplant`); the major reader takes a
  fixup, else the datum when it names a tag in the set.

Tests: `a_conflicting_promotion_gets_its_own_rebuilt_major`,
`a_transplanted_characters_major_is_read_from_its_bytes`.

## Roster and storage

`h1_campaign::squad_roster::prepare` builds the roster for script-created
starts; the campaign storage feature (`h1_squad_storage.rs`) reserves the
squad rows and the actor-state table from the engine's AI pools, which the
retail maker `0x00200930` allocates in the game-state block
([ai-pools.md](../../engine/sim-ai/ai-pools.md#the-reservation)).

| Part | Value |
|---|---|
| Squad array | 386 records of `0x98` bytes plus a bitmap (`engine::ai_pools::squads::LIMIT`, `SQUAD_SIZE`). On a50, 384 squads have authored starts or direct references; the maneuver destinations `grav_mus_hall_covenant/grav_mus_manuever` and `control_covenant/squad_all` need two more. The extra records and bitmap word add 308 bytes. |
| Group array | 100 retail records, at its startup address. |
| Squad header capacity | Set for the loaded scenario before `0x00200b30`; the count the array was made with (335 at retail's counts) is the minimum. |
| Alert state | `0x1c` bytes after the group array for each slot of the native actor array (`0x001dfae0`; 7 KiB at its retail 256): salted alert, recognition, injury and report state. The row count is the actor array header's capacity, read when the squads are allocated (the actors are made first, `0x001c7804` before `0x001c7813`) and on each lookup (`engine::ai_pools::squads::actors`), so a wider actor array widens the table. Part of the native checkpoint layout. |
| Destinations | b40's named destinations get independent squad indices (16 vehicle assignments and two infantry beyond a 344-slot partition); ordinals stay distinct when Halo 2 truncates names. Priority: live squads, maneuver destinations, explicit migration targets; the rest use reusable squad orders with their source order and masks. Slot 300 marker 40 passes the data's offset in the scenario script section. |

Conversations and command lists are in [ai.md](../h1/ai/ai.md).

## Passengers

A Halo 1 rider leaves a vehicle only when a script, its seat or a flip
lets it out. Halo 2's behaviour 91 (`0x1bbf40`, descriptor `0x47ea3c`)
also lets a passenger out on its own: when the vehicle has no one in
charge (`0x1b8d40` answers none) it counts `actor+0x2f4` down, then asks
to leave (`0xe68c0`, action `0x1d`, at `0x1bc288`). Halo 2's Pelicans
carry a pilot, so it does not fire there. Halo 1's Pelicans fly from a
recording with the driver seat empty.

```text
 b30 insertion            tick   Halo 2 rule on        h1-passengers on
 vehicle_load_magic        60    9 seated              9 seated
 Pelicans land            371    all 9 step out        9 seated
 vehicle_unload          1051    (already out)         5 + 4 step out
```

The `h1-passengers` feature (`crates/games/h1-runtime/src/h1_passengers.rs`,
point `AI_PASSENGER_DISMOUNT`) answers `0x1bbf40` on a converted Halo 1
level as its first early-out does (`0x1bbf70` to `0x1bc28f`): AX the word
at `0x46fbe4`, `ret 8`, nothing else written, for an actor with no exit order (`actor+0x268`). An ordered actor runs the behaviour: `vehicle_unload` (`0x11b2b0`) requests each rider's exit through `0xe6900`, and `0x1bbfc8` and `0x1bc173` count down to the exit only for an ordered actor.

Seen in a windowed b30 run: the two unloads answer 5 and 4 and all nine riders leave. The behaviour's other
callers and Halo 2 levels are unchanged. Measured on b30 with
`guest.watch` on `0xe68c0` (the return address names the caller).

## Recorded animations at once

Retail Halo 2 allocates one recorded-animation playback
(`0x1fb2f0`, capacity 1 at `0x1fb318`, the array at `[0x4f5724]`). A second
`recording_play` while one plays finds no slot and answers false
(`0x1fb360`). Halo 1 runs several: b30's insertion starts both Pelicans'
recordings on tick 60, so the second answered false and that Pelican hovered
where it was placed.

The `h1-recordings` feature (`crates/games/h1-runtime/src/h1_recordings.rs`,
point `RECORDINGS_ALLOCATE`) answers `0x1fb2f0`: it allocates the array from
the game-state allocator (`[0x510c2c]`) with `PLAYBACKS` (16) slots, lays it
out as `0x16b5f0` does, sets the contiguous flag and stores the pointer.
`playback_bytes` gives the size (`0xf0` for retail's one). The native
playback phase (`engine::tick_phases::recording_playback`) and the AI store
read the capacity from the array's header. The array is made once at game
start, so Halo 2 levels get the same slots; their scripts never start a
second recording.

## Tests

Run with `cargo xtask test -p <crate>`: `h1-tags` (`ai_slots`); `h1-campaign`
(`tests/ai/convert.rs`, `actor_control`, `squad_roster`,
`ai_control_characters`, the `scripts::aicontrol` tests); `h1-runtime`
(`h1_ai_control`, `h1_squad_storage`); `engine` (`ai_pools`,
`points`). Order areas: `tags` (`order_areas`), `sim-ai` (`order_areas`,
`props::third`) and `game-core` (`order_areas`) cover sparse references,
independent actors, command priority, the native walk and membership, and
native area placement from the guest hooks.

Ignored disc tests need `H1_ISO=disc/halo1.iso` and `H2_DISC=disc/halo2.iso`:

| Test | Crate, file |
|---|---|
| `firing_noise_census_pins_the_audibility_classes` | `h1-objects`, `tests/weapon_rebuild_disc.rs` |
| `encounter_controls_emit_live_evaluators_and_native_orders`, `ai_binds_halo2_s_global_ai_switch` | `h1-campaign`, `tests/scripts/disc.rs` |
| `migration_speech_events_use_retail_order_patterns`, `retail_ai_control_hooks_match_spawn_follow_and_uncover_paths`, `retail_uncover_and_combat_timer_contact_rules` | `h1-campaign`, `tests/disc.rs` |
| `campaign_scripts_keep_their_squad_targets_and_fit_the_pools` | `h1-campaign`, `squad_roster.rs` |

## What's left

| Item | State | Where |
|---|---|---|
| Behaviour in a game run | unverified; only static disc analysis and synthetic guest tests exist | all of the above |
| Halo 1's exact firing-position ranking and retry sequence against the native Halo 2 point picker | not compared in play | "Playfight and uncover", `0x001b1f70` |
| A disc check that reads each weapon row's reference group | none; the conversion error is the only guard | `crates/games/h1-campaign/src/scenario.rs` |
| Squad pool is a fixed 386 records | a map with more squads needs `LIMIT` raised | `crates/engine/engine/src/ai_pools/squads.rs` |

# Halo 3 campaign scenarios

Status: Partly built. The importer links the encounters and automatic changes described here. Each mission still has gaps in progression or presentation.
Code: `crates/games/h3-map/src/campaign/` reads the source. `crates/games/h3-convert/src/scenario/campaign.rs` writes the scenario. Tests: `crates/games/h3-convert/src/tests/campaign_starts.rs`.
Switch: none.

Campaign and multiplayer use the same [scenario builder](scenario.md). The campaign reader resolves the insertion, its active geometry and its script dependencies against the supplied disc. The converter writes a fresh scenario whose placements and scripts address the exported Halo 2 tags.

## Campaign insertions

`scenario::campaign::convert_with_source` uses every original structure in the opening mask, in scenario order. A single member retains its original identifiers. `convert_slots` checks member spans and collision coverage against the source, then writes the appropriate [structure switches](geometry.md#active-campaign-zones).

Scripted teleports use the named flags. Vehicle arrivals retain the pre-boarding positions. The converter keeps moving trigger frames and their original object name indices.

## The two film levels

Arrival (`005_intro`) and Epilogue (`130_epilogue`) hold a film and nothing to play. The film is not converted. Each level can be opened in Studio, started and walked, and its cutscene does not play: the import records that as a loss on every run. They get everything else a mission gets that their scenario has.

No script puts a player in them, so the import works out where the player starts. `h3_map::campaign::cutscene` reads the places the scenario names and chooses the zone. `h3_convert::structure::floors` stands four players on the converted collision of the first structure slot.

| Order | Start | Taken when |
|---|---|---|
| 1 | The scenario's own starting locations | One stands within 10 world units over a floor |
| 2 | A cutscene camera point or flag | The floor under it has room for a player. The one on the largest floor wins, then the first in the file |
| 3 | The middle of the largest floor | The nearest place to it with room for a player |

| Part | Rule |
|---|---|
| Zone | One that holds a starting location if any does, then the one with the most structures, then one with structure 0, then the first |
| Floor | A collision face within 45 degrees of level, in open space of a structure that is whole in slot 0 |
| Room | 0.9 clear overhead, 0.3 clear on four sides and floor under each |
| View | The place's own direction when 2 world units ahead are clear, else the most open direction. Studio's camera opens on the first start too |
| Other seats | Beside the first start, or on it when there is no room |
| Nothing to stand on | The first named place, or the middle of the bounds. The import report says the player falls |

The import's detail lines name the start that was used. `scenario/campaign/film.rs` writes a startup that waits for a player and fades the level in, since Halo 2 enters a campaign level faded out. A scenario with no starting profile gets an unarmed one, and so does a profile whose weapon does not convert.

The import converts both after the missions. If one lacks the Chief or the player globals, the copy a mission wrote is used and the loss is named. With no mission imported the level is refused.

A film level never ends by itself. The [campaign list](../h1-runtime/campaign-picker.md) shows the two first and last and passes them over: a new game starts at Sierra 117, Resume after Arrival goes there too, and Halo is the last mission.

What the disc's two scenarios name is not recorded here: `disc_film_levels_name_places_to_stand` prints it.

## Floodgate campaign opening

`campaign_workertown.rs` links the Workertown display transition, volume waits, objective control assignments and five save requests. The script test exercises trigger order and serialized VM state.

The importer links the Arbiter and the two distance-scene squads, then the roof and alley groups, Marine reinforcements and infection swarm as their character graphs permit. Each selection checks the source predicates and exported keys before replacing the squad and script tables together. The loss report identifies any omitted waves.

Alternate fireteam starts share a squad. The infection wave uses the source dialogue timeout. At objective two, the Marines arrive first and the distance Flood follow after 240 ticks.

After ten more ticks, the script polls each tick until at most two of those Flood remain. It requests four more from that squad only if Marines in the distance scene survive. `squads_distance.rs` verifies that both tasks select isolated groups with one squad each. `campaign_workertown_waves.rs` uses their live Halo 2 counts. The fire effect, movement commands and dialogue remain unlinked.

The final Workertown infection wave wakes `sc_wt_disperse`. The exit prompt waits for five or fewer members of the main Flood group, polling every five ticks. If Warehouse control stays at zero for 600 more ticks, Halo 2 shows its default team marker 0.55 units above `nav_workertown_end` until a player comes within one unit or Warehouse starts.

The surviving Workertown Flood keep their squads. `campaign/warehouse_order.rs` projects the seven common areas of the normal and assault Room A tasks into one Halo 2 order. It repacks 143 firing positions against the joined navigation graph.

After waking the marker, the script waits for the Warehouse structure. It issues `ai_set_orders` once to the original group only in section 1 while Warehouse control is at most 3. A missing sector span omits the order and records a loss. Individual task priorities, goal preferences and reassignment to later rooms remain unlinked.

The Workertown corridor uses the activation commands from `gs_door_positions` for `door_sm_wt01` and `door_sm_wh01` alongside the shared door in `gs_lock_doors`. The [navigation graph](geometry.md#active-campaign-zones) keeps these crossings in the joined section. The lock thread closes the shared door on retirement.

A continuous Warehouse entry retains Workertown and adds structures 1, 2 and 7. Volumes 3 and 4 link the opening to this second section. Volumes 5 and 6 then switch to the third section, which releases structure 0 and keeps structures 1, 2 and 7. Scripted door changes run when the destination section becomes active.

The mission wakes the Warehouse thread on its own encounter trigger. Warehouse sets control values 1 through 13, with either `tv_wh_13a` or `tv_wh_13b` satisfying the final wait. It requests saves at 1, 3, 5, 7, 9, 11, 12 and 13.

The independent `gs_disposable_ai` thread marks the Workertown Flood and Marines disposable after Warehouse control becomes positive. The first positive controls in Lakebed B, Factory Arm B, Lakebed A and Floodship mark the preceding Flood groups in turn. Factory targets `gr_lb_flood`, distinct from `gr_lb_flood_init`. `squads_disposal.rs` verifies the source bindings and `warehouse_actors.rs` emits Halo 2 `ai_disposable` calls for the installed sections.

At `tv_enc_warehouse`, `campaign/warehouse_actors.rs` wakes the first Room A placement thread independently of the objective waits. It shares Workertown’s character and equipment palettes, using the Marines’ default teams and explicit Flood team 4. The source places nine squads over four ticks on Heroic and Legendary. The other difficulties omit two infection swarms.

The linker checks every required tag and installs the combined squad and script tables together. If a Room A dependency is absent, the loss report records the omission and Workertown can still run. The script test restores between the Marine and Flood arrivals.

The same thread advances Transition A through seven player-volume waits. Both loading and activation door sequences use the active Halo 2 section, in source order.

Lakebed B retains structure 2 and adds structures 3 and 4. Volumes 7 and 8 activate section 3. The second box overlaps the final Transition A gates. The mission independently wakes `enc_lakebed_b` at `tv_enc_lakebed_b`, which overlaps `tv_ta_06` and `tv_ta_07`.

Lakebed B requests a save on entry, then advances `g_lb_obj_control` from 1 to 10. Objectives 1, 3, 5, 7, 9 and 10 each request another save. The VM test restores at the entry checkpoint while the final Transition A gate and the first Lakebed B gate are both pending.

The lock thread retires Workertown placements on entering section 2 and Warehouse placements on entering section 3. It resolves source identifiers even for crates converted to scenery. At Lakebed B the two closing commands precede Warehouse cleanup. The three activation commands follow it.

Factory Arm B starts when the mission sees `tv_enc_factory_arm_b`. Each of its seven objectives requests a save. At five and seven, the source wakes a navigation prompt and a spawn thread respectively before the save. The converter checks those wakes and leaves those two threads unlinked.

Lakebed A starts at either `tv_enc_lakebed_a_01` or `tv_enc_lakebed_a_02`. Any of the three `tv_la_01` volumes advances the first objective. Objectives two and six each wake a separate thread that polls `game_safe_to_save` before requesting a save. The VM test restores both pending requests while the encounter continues through objective nine.

The lock thread closes the Lakebed B entrance and retires Transition A placements when Factory Arm B loads. Loading Lakebed A closes the first large door and retires the Lakebed B placements. Activation then opens the second large door to 0.65.

`squads_floodgate.rs` checks the following placement runs against the source script operands, waits and active structures. Each fireteam in these runs gets a separate Halo 2 squad row so its requested count draws from its own starting locations.

The first row keeps the squad name. Later rows add `_ft1`, `_ft2` and so on. The linker reports missing dependencies separately for each run.

| Source event | Placement |
|---|---|
| Warehouse entry | Room B waits for Warehouse objective 6, places the carrier and waits one tick before the doomed squad and Marine |
| Transition A objective 1 | Two Flood squads inline in the Warehouse thread |
| Lakebed B entry | Three combat squads and an infection swarm over two ticks |
| Factory Arm B entry | Five combat squads over three ticks |
| Factory objective 7, before the save | Five Pure Form and three combat squads over five ticks, independent of Lakebed A entry |

At Lakebed A objectives 2, 4 and 5, `sc_la_flood_spawn` tests `obj_la_flood/pure_gate` once. With six or fewer Pure Forms it places one, one and three squads respectively. An over-limit test skips that batch even if the count falls later.

`squads_pure.rs` checks the exclusive Pure Form filter, an uncapped path to a task with areas, every squad and starting-location character, and the script transfers. Only after the task and the `gr_la_pureforms` subtree match does the linker emit the Halo 2 living count for that group, including both child groups.

At Factory control 4, two squads arrive once at most four Flood remain. Three more arrive once at most one remains.

Lakebed A entry transfers the surviving Flood into its objective. Controls 1, 2 and 4 each release a squad once the combat form count drops to six or fewer.

`squads_combat.rs` checks the task filters, uncapped paths, group ancestry and placement order. `campaign/flood_combat.rs` records which single-placement Halo 2 combat squads have survivors at the transfer in checkpointed script globals. Both counters use current living counts. Casualties reduce the count, and squads arriving in Factory after the transfer stay there with their original identity.

The remaining task gates, placement command scripts, Marine infection, swarm commands, elite insertion pods, Phantom flights, tactical orders, dialogue, music, navigation prompts and later insertion points remain unlinked.

### Floodship completion

Volume 18 carries the player from Lakebed A into the Floodship. The two ship sections retain structure 7 and share the crossing between structures 5 and 6. Cluster triggers 121 and 122 switch to the section that holds the full destination. The final lock closes machine 31 and retires the 50 Factory Arm B crates.

For a route with the Floodship installed, `transition_floodship.rs` checks the last dispatch in `mission_floodvoi` and the direct calls through `end_mission`. `scenario/campaign/floodship.rs` links the following Halo 2 threads.

| Trigger | Result |
|---|---|
| Player enters `tv_enc_floodship` | `enc_floodship` wakes `050_floodvoi_mission_won`, sets `g_fs_obj_control` to one and requests a checkpoint |
| `device_group_get dg_cortana` is positive | Finish objectives through index one, fade to black, erase AI and run the retail exit through `cinematic_stop`, camera release and `game_won` |

The converter checks the source control tag and the converted `sw_cortana` placement, palette and position group. The group starts at zero and can change once. The wait has no timeout. Restoring the checkpoint resumes the waiter.

The script VM test supplies the group value and checks that mission completion occurs only after activation. Physical control interaction and loading the next map need an in-game check.

The exit omits the H3 films, cinematic zone switch, beacon and light cleanup, telemetry, achievements and playtest questionnaire.

## Crow's Nest campaign opening

`h3-map/src/campaign/scripts/crows_nest.rs` follows insertion zero in `mission_base`. `h3-convert/src/scenario/campaign/crows_nest.rs` uses four authored player flags, waits for a player, clears objectives, closes the cinematic door and runs the camera handoff. `crows_nest/attack.rs` requires three sections and the local actor and vehicle tags to arm the return. It omits Marine encounters and orders, the crane Pelican, pilot physics and shadow toggles, recycling, music and dialogue. Loop 1 stops at the first return checkpoint.

| Trigger | Halo 2 script action |
|---|---|
| Camera handoff finishes | Set `g_insertion_index` to 1, wake `020_command_center_start`, close the cinematic door, set `base_obj_control` to 10 and request a save. `020_title1` separately requests its checkpoint after the title waits. Entry into `command_center_intro_marines` starts a 270-tick delay before objective slot 0 appears |
| Player enters `cave_a_start_trig` | Request a save, set control to 20 and wait for `cave_a_marine_1` on the Cave A thread |
| Section 1 active and player enters `highway_a_start_trig` | Request a save and set control to 30. Volume 154 prepares `020_00_01_encounter` and 153 activates it |
| Player enters `hangar_a_start_trig` (one-tick poll) | Wake `020_04_hangar_a`, poll section 2 every five ticks, set control to 40 and sleep one tick. Volume 156 prepares `020_01_03_encounter` and either 155 or 207 activates it |
| `hangar_a_entrance_trig`, then `hangar_a_door_entrance_trig`, `hangar_a_var02`, `hangar_a_var03` at five-tick polls | Request a save, regroup partners at `hangar_a_coop_flag` and close `020_03_d2` at the entrance. The next three volumes set `var_hangar_a_pos` to 1, 2 and 3 |
| After the pilot signals, either the assault group is empty or position exceeds 1 | Phantom 01_5 drops a captain with three Grunts, then two Jackals. Pilot 01 follows with a captain and three Grunts |
| Pilot 01 ready and fewer than six reinforcements remain | Pilot 02 drops the 02 squads through Normal. Heroic and Legendary save and use the 03 squads |
| Pilot 02 signals `covenant_losing` and fewer than four Hangar A Covenant remain | Save and set position 4. On Heroic and Legendary, wait for pilot 03 to drop squads A, C and B and signal departure |
| Hangar A Covenant cleared | Set `hangar_a_done`, open `020_03_d2` and arm crossing 196 to retained section 1. Independently, `loop01_return_start_trig` sets control to 50. Wait for `cortana_exit_run_trig`, one tick and `cave_a_hwy_marines00_trig` before saving |

## Tsavo Highway campaign opening

The direct start keeps the four player positions in the damaged elevator. The mission waits for a player before it starts the elevator encounter. The title runs independently, releases movement after the slow fade and requests its own save.

| Player route | Halo 2 script action |
|---|---|
| `tv_elev_oc1` | Advance elevator control and request a save |
| `tv_elev_oc2` | Wake the cavern thread independently of the elevator thread |
| `tv_elev_oc3` | Follow the on-foot lineup delays. If the entrance is closed, wait for everyone to leave `tv_elev_nokill` before pressing the button |
| `tv_cav_oc1` and `tv_cav_oc5` | Advance cavern control and request a save at each gate |
| `tv_cav_oc4` | Set the cavern exit position immediately to 0.63 |
| `tv_cav_oc7` | Cut power to the entrance and shut it |
| `tv_cav_oc8` | Set cavern control to 8 |

The direct route skips the cinematic input lock, explosion, dialogue and AI vehicle boarding. The mounted shortcut and the encounter scripts after the cavern remain unlinked. `disc_campaign_source_scenarios` checks the manual and scripted door paths, the player exclusion volume and a VM restore inside the cavern.

### Highway crossings

`campaign::transition::opening_switches` binds the forward route from `ab` through `de`. The source prepares the next zone before committing it. The Halo 2 scenario already holds its descriptors. Only commit volumes change the active structure.

| Crossing | Prepare volume | Commit volumes | Shared source BSP | Halo 2 slots |
|---|---|---|---|---|
| `ab` → `bc` | 97 | 0, 1 | 1 | 0 → 1 |
| `bc` → `cd` | 98 | 2, 3 | 2 | 1 or 2 → 3 |
| `cd` → `de` | 99 | 4 | 3 | 3 or 4 → 5 |

Each destination has two collision slots. Generated switches use cluster membership alone.
Their extents and radius are zero because Halo 2 treats every outgoing switch box as
a placement exclusion at `0x14e61c`.

Entering `cd` retires the origin of the `bc` rows, as the source disables those boxes.
The automatic route excludes the reverse `ab` box, onward `ef` and the final `f` change.

The source requests vehicle transfer at every crossing. The two zones
share the same collision member, so the switch preserves world coordinates.
`campaign_slots.rs` qualifies each original box with that member’s cluster
range in the outgoing structure. The destination keeps the entire member.

`players_seam/volumes.rs` tests the vehicle’s centre for a mounted
player and the unit’s centre on foot. Any player can enter the box.
A player outside the shared structure would lose collision, so the
transfer waits until all controlled players occupy the shared member.
Forced catch-up for separated vehicles remains unsupported.

`disc_tsavo_forward_vehicle_transfers` checks the disc rows.
`disc_tsavo_highway` checks both collision trees at the boxes, the
lighting associations, navigation, stored geometry and switch indices.

## The Storm campaign opening

`h3-map/src/campaign/scripts/storm.rs` reads the first insertion in `mission_voi`. `h3-convert/src/scenario/campaign/storm.rs` places the players at their pre-boarding positions. The mission waits for a player, sets `g_insertion_index` to 1 and starts `intro` at wave 1.

| Source condition | Halo 2 script action |
|---|---|
| Camera handoff finishes | Wake `040_title1` and check all four player slots for vehicle occupants |
| All players are on foot | Request a save, then wait for the active section to reach 1 before requesting the next save |
| Title waits finish | Request the separate title save, even if a player is still in a vehicle |
| Section 1 is active | Wake `factory_a_start` independently of the intro saves |
| A player enters `vol_tank_room_a_start` | Set wave 2 and wait for `factory_a_entry` to open |
| The entrance door starts opening | Place both Grunt squads and both Jackal squads |
| A player reaches `vol_faa` or occupies the lead Warthog gunner seat | Wake `faa_saves`, the closer and the independent middle-switch watcher |
| All four infantry squads have spawned and have no living members | Request the Factory A checkpoint |
| Either middle switch moves | Set `factory_a_entry02_switch` to 1 through its position group |
| 330 ticks elapse and a player reaches `vol_tank_room_a_exit` | Release the group latch, request closure and poll the entry door every five ticks |
| Entry door reaches zero | Move each player still in volume 151 to their own backup flag and allow preparation |
| A player enters prepare volume 134 | Wait 300 ticks, power the lake switch and arm commit volume 121 |
| A player occupies the armed commit volume | Request section 2 and wait for it to become active before waking `lakebed_a_start` |

Source volume 130 prepares `intro_faa` and volume 38 commits it. The starting section alone retains the on-foot and title saves. With all three sections present, `campaign/storm/factory.rs` checks the controls, door groups and landing, disables `kill_all_lakebed_a` during startup and keeps only the intro crossing in the automatic switch table.

Halo 2 has no transient zone index for the loading state. The closer tests the armed prepare box at the source polling interval and holds the delay in the script thread across saves.

### Storm combat and convoy

`h3-map/src/campaign/squads_storm.rs` reads the four convoy branches. `h3-convert/src/scenario/campaign/storm/combat.rs` links the squads and scripts together after export. The convoy places three Warthogs, the two named Marines and six, five, four or three additional Marines for one through four players.

The linked conversion reads the authored boarding order, one-tick pauses and seat masks from the scenario. `campaign/storm/convoy.rs` remaps the masks to the exported Warthog, troop bed and chaingun tags.

Halo 2 retains mounted actors in the Marine squad list, so successive transfers use successive list entries. Four players leave three extra Marines for four scripted requests. A missing driver receives no order.

The three vehicles approach the centre of the `intro_tunnel_obj/advance` vehicle goal using Halo 2 command scripts. This represents the source objective with one destination. It omits the formation solver.

The lead vehicle entering `vol_intro_start` and the troop carriers entering `vol_drive_intro_end` independently dispatch their parking orders. The lead vehicle unloads passengers and the troop carriers reserve and unload all seats.

After all players dismount, the intro wakes a separate cleanup script and requests a save. That script unloads and reserves the rear carrier, waits the authored random interval of 10 to 40 ticks and repeats for the second carrier.

The lead driver advances on the factory entry trigger and the door position checks through `factory_arm_a/gauss03`. The H2 scripts resolve the current driver before each order.

Vehicle exit during an order does not reproduce the source abort flag. The next command requires the complete Factory A enemy objective. Tank room reinforcements, that final order and Lake A driver task selection remain unlinked.

The lake waits for `vol_lakebed_a_start` and the opening of `lakebed_a_entry_door`. The `anti_air` Wraith and the two groups named `init_chopper` use their source vehicle palette entries. Both latter groups use Ghosts. After the three one-tick pauses the script requests a save and places the centre Captain separately from the four-of-six Grunt pool.

The lake door closer waits for `vol_lake_a_doorcheck`, releases the group 8 latch and closes `factory_a_middle02`. The Wraith task selects group 9, which places only the first anti-air crew. The script checks each crew member’s current vehicle and both `wraith_d` and `wraith_g` seats. A surviving dismounted Brute leaves the task.

The checkpoint requires both crew spawns and an observed occupied seat or a dead crew. Once neither member occupies a Wraith and the platform is clear, the script closes `lakebed_a_entry_door` and waits 90 ticks before requesting a save. The Phantom drops, optional Banshees, objective text and Factory B dispatch remain unlinked.

`disc_campaign_source_scenarios` covers one through four players, failed and late placement, either crew member holding the gate, platform occupancy and VM restores during the landing and save waits.

## The Ark campaign opening

`h3-map/src/campaign/scripts/ark.rs` reads insertion zero and the landing-zone scripts. `h3-convert/src/scenario/campaign/ark.rs` uses the four pre-boarding positions in `070_000`. The mission waits for a player and releases the camera, input and movement before either Pelican wait.

| Thread | Condition | Action |
|---|---|---|
| `landing_zone` | Either Pelican arrives, polled every 30 ticks, or 1,800 ticks pass | Wake `lz_player_progression` |
| `md_lz_exit_pelican_0` | Pelican 0 arrives, polled every 10 ticks, or 1,800 ticks pass | Wake `070_chapter_installation` |
| `070_chapter_installation` | Chapter and gameplay delays finish | Request a save and show objective slot 0 |

The route checks `vol_lz_exit_intro`, `vol_lz_middle_explore`, `vol_lz_end` and `vol_lz_near_cave` in order. Each gate polls the players every 10 ticks and sets `s_lz_progression` to 10, 20, 30 or 40. Only visits during an active wait count.

The on-foot path keeps the six directed player, human and Covenant alliances. Neither 1,800-tick timeout marks a Pelican as landed. The mission checks `vol_b1_cave_0` and the two arrival flags independently of both timed waits.

`h3-map/src/campaign/scripts/ark/flights.rs` reads both pilot fireteams and their command scripts. `campaign/ark_flights.rs` creates named vehicles at the pilot starts and binds the vignette graph to the two model-free cinematic anchors. The graph and clip IDs are relocated when the Halo 2 map is built. The co-op clip names come from the source string IDs.

Each flight requires a successful relative animation start and live playback. The 570- and 690-tick landing polls can set their individual flags only after the corresponding intro has advanced to its landing frame. Each flight waits for the end of the intro before looping idle.

The exit thread uses the dialogue delays, the current animation time and the authored exit clip. It removes the aircraft after playback ends. A missing dependency leaves both flights unscheduled and records the loss.

`h3-map/src/campaign/scripts/ark/bowl.rs` reads both bowls from the mission, encounter and player scripts. `h3-convert/src/scenario/campaign/ark/bowl.rs` appends each pair of dormant threads after the optional flights. From insertion zero the mission polls every tick for a player inside the cave and a real arrival from either Pelican. The source insertion comparison also releases the wait at index 2 or later and suppresses the wake above 2.

The player thread polls every ten ticks. Cave 0 or restored progress sets `s_b1_progression` to 10. Cave 1 sets 20, then left, down and middle set 30, 32 and 35. The rear volume satisfies each of those three alternatives and sets 40.

The encounter waits for Bowl 1 progress 10, then polls every five ticks for landing-zone progress 30 before requesting its first save. The flight installation also links the seven initial `ai_place` calls through `cov_b1_watchtower` when their character and gear tags resolve. A failed squad import reports the missing dependency and preserves the flights.

`h3-map/src/campaign/squads_ark.rs` checks the calls, intervening one-tick sleeps, group ancestry, objective and placement commands. The eight Halo 2 squad rows retain 20 starts in BSP 0, including the three-of-five Grunt pool. The second sniper's separate row shares the first sniper's tick on Heroic and Legendary. The seven calls request 17 actors on Easy and Normal and 18 on the higher difficulties.

After the initial orders the combat thread sleeps 30 ticks. It polls every 15 ticks for active combat in any initial squad, an empty first squad or progress above 30, with a 3,600-tick limit. The second sniper fireteam counts toward the same combat test.

The rear route sets `b_b1_combat_started`, waits for control 40, then checks the live `gr_cov_b1` subtree including its snipers and watchtower. The wait for at most one survivor has no timeout. Only the final wait for zero has a 1,800-tick limit, polling every 30 ticks before setting `b_b1_finished`.

The alternative before rear control requires live membership of `obj_b1_cov/front` and placement of `cov_b1_wave_1`. It remains unlinked, as do patrols, wake and hold commands, turret boarding, allied migration and objective orders.

The mission polls `vol_b2_cave_0` each tick, even with surviving Bowl 1 defenders. Insertion 3 also releases the wait and higher indices suppress the wake. Bowl 2 requests a save and polls its three caves, middle, ramp base and ramps every ten ticks, setting `s_b2_progression` to 10, 20, 25, 26, 27, 30 and 40. The first ramp also satisfies middle and ramp base.

`h3-map/src/campaign/squads_ark_second.rs` binds three snipers at the cave save, four Grunts from nine starts and their Captain at tick three, then two Jackals at tick four. At tick one the Phantom boards three Grunts and a Captain in front, two Brutes from three starts in back and two more Brutes on Heroic or Legendary. After control 20 or reduced passenger strength, its pilot checks control 25 and player sight within 30 degrees every 30 ticks for up to 300 ticks. Rear passengers unload first and front passengers follow 15 ticks later.

At tick five the encounter protects `b2_bfg` and blinds the Jackals and passengers until combat, control 26, primary input or grenade input. Either pack fireteam reaching active status, both fireteams dying or control 40 starts combat. `h3-map/src/campaign/squads_ark_transport.rs` checks the entire `gr_cov_b2_initial` group before linking the ten-tick poll for seven or fewer survivors, then a second wait for six or fewer or both named Captains dead. Control 27 satisfies either wait and completing both sets `b_b2_elites_charge`.

`h3-map/src/campaign/squads_ark_hunters.rs` binds the Hunter transport after the charge. It protects the carrier and pilot, requests a save after a safe window or 450 ticks, and waits for the hover point or a lost carrier. At the hover point the pilot waits 30 ticks, then boards and unloads each Hunter separately through the four centre seats. All three Phantom departures check the four players in `vol_b2_kill_players` after p1 and erase only their own squad after p3.

At tick two the cargo Phantom creates `b2_bfg_neck`, attaches it at `large_cargo` and `gun_joint`, and flies p7 and p8 at speed 0.3 until control 20 and combat release it to drop the crate at p6 at full speed. After the tick-five wake the reinforcement thread polls for zone one every ten ticks before placing four of six Grunts with a Captain and three separate Grunts. Each squad holds until it takes damage, control reaches 27 or both Hunters die.

After 300 ticks the encounter waits for at most one Hunter, then none, before requesting a save with a 150-tick safety limit. `h3-map/src/campaign/squads_ark_clear.rs` checks the whole `gr_cov_b2` subtree before linking the unbounded wait for at most two survivors. Only the zero-survivor wait has a 28,800-tick limit, polling every 30 ticks before setting `b_b2_finished`. An absent cargo crate or zone commit leaves the Hunter orders intact. Remaining gaps include turret orders, allied migration, music, the Legendary crystal puzzle, onward dispatch and the Pelican pilots, passengers, seat transfers, shunts, passenger cleanup, dialogue and localised chapter artwork.

`disc_campaign_source_scenarios` runs the timeout path and tests each arrival signal separately. It rewinds the serialised Halo 2 VM to the chapter save request and compares the remaining route on every tick.

### Verify Bowl 1 on Normal

Use a settings-enabled game with a fresh campaign. The first command loads The Ark directly. The second operates the Cortana switch on Floodgate and continues into the same Ark check after the game changes maps.

```sh
scripts/agent-drive h3-mp-check --ark-bowl --captures "$RUSH_KEEP" "$H2_AGENT" halo1:halo3/070_waste
scripts/agent-drive h3-mp-check --floodgate-exit --ark-bowl --captures "$RUSH_KEEP" "$H2_AGENT" halo1:halo3/050_floodvoi
```

The check reads both flight starts, live playback at the landing markers, arrival flags and the completed chapter save. It places player zero over ten navigation sectors and traces the active floor at each one.

The first cave visit precedes landing-zone control 20. The first Bowl 1 save and seven placement calls must follow control 30. The check requires 17 distinct live defenders, a newly completed checkpoint and the six player controls through 40.

Only the player moves by API request. The scripts own each trigger test, assignment, spawn and save.

The sandbox-prefixed `ark-bowl.json` records the samples, calls and completion status. Captures show the chapter, defenders and rear.

This checks the player route and opening placements. Clearing combat and reaching Bowl 2 require separate evidence. Run `go test -run ArkBowl ./...` in `scripts/agentdrive` for the isolated verifier fixtures (`mpcheck_ark_test.go`).

## Cortana campaign opening

The insertion uses the four Intro Halls flags and clears objectives before the fade. After the fade, the title, objective and Intro Halls encounter run independently. The title releases movement and requests a save. The objective script reveals slot 0 after 270 ticks.

| Source condition | Halo 2 script action |
|---|---|
| Enter Intro Halls | Request a save and wait for either `tv_ih_01a` or `tv_ih_01b` |
| Reach Intro Halls gates 2 through 5 | Advance `g_ih_obj_control` at each gate and request saves at 2 and 5 |
| Enter `tv_enc_pelican_hill` | Wake Pelican Hill independently of Intro Halls and request its entry save |
| Enter `tv_ph_01` or `tv_ph_02` | Set `g_ph_obj_control` to 1 and request a save |
| Reach Pelican Hill gates 2 through 9 | Test `tv_ph_02` again, then advance in order and request a save at each gate |

Pelican Hill requires the destination geometry and all three entry volumes (1, 2 and 3) in the switch table. Its mission trigger is a player volume and can fire while Intro Halls is active. The opening alone retains four save requests. Linking Pelican Hill adds ten.

The outbound route continues through Bridge, Prisoner and Reactor. The source prepare volumes are 4, 6 and 8 or 9. Commit volumes 5, 7 and 10 each switch from every slot of the preceding zone into a slot containing the full crossing member.

The mission wakes the following encounters on separate player volumes. Each encounter requests a save on entry and runs its own sequence of objective gates, even while earlier encounters remain active.

| Encounter | Dispatch volume | Objective gates | Save after gate |
|---|---|---|---|
| Halls A and B | 30 | 1 through 6 | 1, 4, 5 and 6 |
| Bridge | 37 | 1 through 5 | All |
| Hall C | 42 | 1 through 6 | All |
| Prisoner | 48 | 1 through 4 | All |
| Hall D | 52 | 1 | 1 |
| Reactor | 55 | 1 through 6 | All |
| Inner Sanctum | 67 | 1 | 1 |

Prisoner gate 4 writes `g_hd_obj_control`, the counter that Hall D sets to 1 at its own gate. Reactor gate 3 accepts `tv_re_03` or `tv_re_04`, then tests `tv_re_04` again. The complete outbound route requests 48 saves including the opening.

The Inner Sanctum entry save wakes the prison script before `tv_is_01`. Insertion zero waits for `object_get_shield cortana_prison` to reach zero. A missing object returns −1 and cannot satisfy the gate. The converter requires the bound scenery, both controls and all eight player flags in the destination scenario.

The script destroys the switch and sets `g_stasis_field_destroyed`. After 20 ticks it protects the players, fades to black and transfers each present player to their own staging flag. It removes the field, returns each player to their own `return_player` flag and sets `g_cortana_rescued`. The second title releases control and requests a checkpoint while `objective_1_clear` finishes objective 0.

The mission waits for both `g_cortana_rescued` and a player in `tv_enc_reactor_return`. The Reactor Return encounter requests its entry save and powers the pylon control after two two-tick delays. Reactor Return stays in the Reactor zone.

The single-use `pylons` group controls three machines. Once all three reach position 1, the script replaces them with their [difficulty-specific targets](objects.md#crates). It requires three live targets before accepting their destruction.

After 210 ticks the mission finishes objective 1, requests a checkpoint, opens the escape door and waits for the door to reach position 1 before cutting its power. Objective 2 appears on a separate 30-tick delay.

The main route requests 51 saves through the escape door. Per-pylon effects, debris and the separate area-clear saves are outside this count.

`disc_campaign_source_scenarios` checks both routes through the gates, a missing or charged shield, early return volume entry, pylon activation on three difficulties and restoring the Halo 2 VM during the rescue and the overload. `disc_cortana` checks the composed structures and switch destinations.

The rescue enables both return zones after the players reach their staging flags. A dormant script waits for volume 13 before switching to Bridge Return. Pelican Hill Return uses automatic rows at volume 15 with origins restricted to Bridge Return.

The mission dispatches the escape encounters in order. Hall C Return follows Reactor Return directly. The other three dispatches also require `reactor_blown`. Their waits run independently of the individual encounter threads.

| Encounter | Player volume | Scripted progression |
|---|---|---|
| Hall C Return | 78 | Wait one tick, then save at 45, 44 and 43 while advancing `g_hcr_obj_control` |
| Bridge Return | 79 | Save on entry and at 177, 80, 81 and 82. Remove the screen and create the blockage. A separate thread opens the escape door at counter 3 and cuts power at position 1. |
| Halls A and B Return | 83 | Request the entry save |
| Pelican Hill Return | 85 | Request the entry save and wake `110_hc_mission_won` before the encounter’s AI wait |

The screen `big_screen` (127) and the blockage `blockage_03` (85), like the reactor's `blockage_01` and `blockage_02`, are scenery with physics in the source, which the object conversion writes as crates ([objects.md](objects.md#crates)). Their bindings accept a scenery or crate name row whose placement in that block names it back, and refuse any other type, a missing placement row and a broken back-reference (`opening_threads::require_scenery_or_crate`). The script's generic `object_destroy` and `object_create_anew` take either.

The complete route requests 61 saves. The two Halls A and B saves that depend on an AI count or a hallway volume remain unlinked. They do not guard the next dispatch.

Extraction requires the original Pelican machine `ptest5` and a player in `vol_inside_pelican` (93), polled every five ticks. The approach volumes do not satisfy the wait. Boarding finishes objective 2 and runs the fade, actor cleanup and non-playtest `end_mission` shared with Floodgate.

The handoff omits film playback, dialogue and their durations. Localised text, music, AI waves, scripted object folders, route markers, bridge panel effects and return door closures remain unlinked. The final fade and five-tick wait precede `cinematic_stop`, camera release and `game_won`.

## Halo campaign opening

The opening zone `120_00_01_02` spans three collision slots. Player volumes dispatch the encounters independently of the slot holding the players. The insertion wakes `cin_halo_intro` before setting `g_insertion_index` to 1.

The title wakes the first objective before the fade. The title requests a save after releasing movement. The objective script reveals slot 0 after 270 ticks.

| Encounter | Trigger and action |
|---|---|
| Crash Site | Poll for intro completion every five ticks, set `halo_obj_control` to 10 and request a save |
| Crash Site dialogue | Four player volumes advance control to 11, 14, 16 and 18 |
| Drop Down | `120_02_drop_down_start` sets control to 20. Dialogue volumes advance it to 21, 23 and 25 |
| Valley Floor | `120_03_valley_floor_start` sets control to 30. `120_03_flood_attack` requests a save |

The fade sets a completion flag after its final wait. `disc_campaign_source_scenarios` restores the Halo 2 VM during the fade, after the Crash Site checkpoint and while Drop Down and Valley Floor are both active.

### Ziggurat and control room

Either Ziggurat entry volume requests a save and sets control to 40. The climb starts on either `third_right_trig` or `ziggurat_start_trig`. It requests saves at `third_right_pure_trig` and `second_left_pure_trig`, with the centre and corner gates in between.

The summit volume sets control to 50 and stops any unfinished climb. Spark’s scene keeps its speaker timeout, fixed waits and checkpoint.

`schedule_summit` binds 45 squads after checking the exported characters and gear. The left and right waves each request 13 combat forms and five pure forms. They use `random_range(15, 45)` for delays, poll the total nonswarm count twice and request a save.

Above Normal, the centre wave adds nine combat forms alongside the five pure forms placed on every difficulty. Alternating pools of authored points prevent consecutive spawns on one side from sharing a point. The loss report lists smart-point scoring, meteor effects, straggler scripts, orders, equipment and unsupported grenades.

The summit polls all three combat groups every 30 ticks for up to 900 ticks. It enables the final kill volume and polls again with pure forms included for up to 1800 ticks. Cleanup precedes setting `wave_num` to 7.

| Linked zone | Prepare and commit volumes | Action |
|---|---|---|
| `120_01_02_03` | 1 and 205 | After wave 7, request the arrival slot explicitly. Wait for the destination to become active, wake the entrance thread and save |
| `120_03_05` | 204 and 216 | Close the entrance on activation. After activation, `control_room_trig` requests a save, sets control to 60 and opens the control room |

The entrance thread waits for `ziggurat_final_trig` and the three door delays. The converter moves each linked door name into an unused Xbox name slot, checks both names for attached triggers and updates the machine placement.

`disc_campaign_source_scenarios` varies population counts, difficulty and active slot in the VM. It checks both climb paths, normal clearance, timeouts, save restoration and the guarded entrance. With the second destination linked, `squads_control.rs` checks the two scene squads, both item references and all three damage predicates on the disc. `campaign/halo/control.rs` binds the machines and waits for the active destination before moving each present player to the corresponding control room flag. The objective thread finishes objective zero and shows objective one after 30 ticks.

The carrier moves through three position checks. Players must approach Johnson or cross `tv_boss_past_johnson`. Both equipment checks accept either authored variant or the volume and retain their 180 tick limits. The intermediate volume check has a 90 tick limit.

The carrier must have a charged shield before each of three depletions below 0.2. A negative read means the carrier is missing. Neither a missing carrier nor a timeout advances the fight.

After two resets and the third hit, the activation handoff restores `post_spark_fight` at the exit flags. `squads_escape.rs` checks the activation branch and mission dispatch. `campaign/halo/control/escape.rs` restores the team allegiances and closes the control room. Solo places the protected Arbiter at `arbiter_trench/actor` in BSP 3. The other start in BSP 7 belongs to the trench. Co-op powers door 03 immediately.

After 120 ticks the revival thread runs alongside the mission wait. Solo powers door 03 after the fixed waits of 120, 10 and 10 ticks. The activation tail supplies `cin_johnson_dead` for the opening route. The live count checks squad 218 (`343_spark_combat`) independently of boss squad 260, without spawning a second Monitor.

When the count reaches zero, the escape requests a save and sets `halo_obj_control` to 70. It waits for the room door to close before opening and locking doors 01 and 02, scheduling the objective change from one to two after 30 ticks and commanding door 03 to open. Power cuts only at full travel. The next zone triggers, hallway encounters and Arbiter orders are unlinked.

The conversion omits cinematics, localised objective text, dialogue audio and its durations, character poses, scripted targeting, player damage effects and meteor events. Johnson’s scripted damage uses the H2 kill command. `disc_control_room_requires_three_real_depletions_and_both_recharges` checks solo and co-op, a missing carrier, an uncharged shield, both recharges, the exit handoff and VM restoration during the escape waits.

## The Covenant campaign opening

`h3-map/src/campaign/scripts/covenant.rs` follows insertion zero through `ins_beach`, `intro_start` and `beach_pelican_setup`. `h3-convert/src/scenario/campaign/covenant.rs` uses the four pre-boarding flags as player starts. Source zone 1, `set_beach_cin`, covers three structures. Both Halo 2 collision slots belong to that zone. Slot zero owns the starts.

| Script | Direct on-foot action |
|---|---|
| `mission_citadel` | Wait for players and the insertion index, then wake the introduction |
| `intro_start` | Wake objective slot 0 and the camera handoff, then create the linked capital ship scenery and two named Warthogs |
| `cinematic_fade_to_gameplay` | Release camera, input and movement, then request a normal save |
| `beach_pelican_setup` | Wait 20 ticks, run the four authored random unload delays, wait 30 ticks and request an immediate save |

The ship and both Warthogs must resolve to distinct placements. The linker checks each name, object type, placement back-reference and creation flags, including the third tower crash objects and all six debris placements. An unresolved scripted object fails assembly with its name. The tower linker replaces the beach scripts only after all dependencies bind.

The six pieces in the `flood_chunks` folder are scenery in the source. The converter writes moving pieces as crates. `covenant/tower/aftermath.rs` resolves each generated name against its converted scenery or crate placement and checks that the script can create it.

The route in `h3-map/src/campaign/transition_citadel.rs` follows the beach through the first tower, back to the beach, across the waterfront and into the third tower. The mission disables the return preparation boxes 33 and 34 before selecting the insertion. The vehicle flag on the remaining preparation boxes does not mark a change as a vehicle transfer.

| Source change | Commit volumes | Halo 2 destination |
|---|---|---|
| `set_beach_cin` → `set_beach` | 170 or 213 | Slot 0 to 2 and slot 1 to 3. The same three structures remain active. |
| `set_beach` → `set_cell_a_int` | 1 | Slot 2 or 3 to 4, retaining BSP 2 and loading the two tower structures. |
| `set_cell_a_int` → `set_cell_a_int02` | 171 | Retain both tower structures on the lift. |
| `set_cell_a_int02` → `set_cell_a_int` | 1 | After the generator switch, descend to the same lower tower slot. |
| `set_cell_a_int` → `set_beach` | 170 | Return to the beach slot that owns BSP 2. |
| `set_beach` → `set_waterfront` | 172 | Retain BSPs 0 and 1, release BSP 2 and load BSP 5. The crossing lies in BSP 1. |
| `set_waterfront` → `set_cell_c_int` | 183 | Retain BSP 5 and load BSPs 6 and 7. Only the preparation box 51 carries the vehicle flag. |
| `set_cell_c_int` → `set_cell_c_int02` | 40 | Volume 188 prepares the lift crossing. Retain BSPs 6 and 7, release BSP 5 and load BSP 9. The crossing lies in BSP 7. |
| `set_cell_c_int02` → `set_cell_c_exit` | 165 | Volume 189 prepares the descent. The destination reuses the lower tower’s BSP 6 collision home. |

Volume 170 touches both collision homes. For equal structure masks, `campaign_slots.rs` preserves the current partition only after comparing the full and resident members, seam crossings, collision trees and leaf assignments. Each beach zone has its own internal switches.

The upper tower zone `set_cell_a_int02` includes BSP 9. Its separate [navigation tree](geometry.md#campaign-navigation) survives the join without a Halo 2 surface binding. The upper room and lower floor share the lift.

`schedule_tower` in `h3-convert/src/scenario/campaign/covenant/tower.rs` checks all seven device placements and the single-use lift group. It attaches the indicator to the elevator marker and runs the source lift control loop in Halo 2 script. An empty lift can return without clearing the objective.

The upper encounter places the two squads assigned to `lock_a02_cov_obj`. They share a single squad group. The switch and hologram power up only after the group has had living actors and the count reaches zero. Activating the switch completes the objective and allows the return trip.

The linker replaces the two automatic tower changes with one-shot scripted transfers. This keeps the return disabled until activation and prevents re-entry after the beach transfer. The entrance door closes after the departure volumes and the beach arrival.

The waterfront branch originates in the same beach slots as the first departure. Volume 69 prepares the change with the vehicle flag. Volume 172 commits it without that flag. Both boxes retain their source shapes without a vehicle transfer qualifier.

`transition_citadel_flight.rs` validates the separate encounter conditions. After `g_tower1`, the mission wakes `cellb_start`. The tower thread waits for the beach to become fully active before waking `spawn_air_forces`.

The Hornet scripts in `h3-convert/src/scenario/campaign/covenant/tower/hornets.rs` use the original squad starts and the driver mask from the mission. Both pilots wait for `vol_cell_b_start`, fly to the beach, reserve their driver seats and unload. Solo play adds the escort. The third and fourth players each add a pilotless aircraft.

A player must occupy `hornet_d` on one of the four pickup craft. The flight thread waits for `vol_cell_b_objectives`, releases the escort and waits for a waterfront slot. A solo game requests a save there. In co-op the pilots wait for all players to enter the objective volume before reboarding, and the waterfront thread releases seats on either craft left at the pickup.

The pilot role inherits from the Marine and retains its source model variant. Halo 2 supplies Marine behaviour and stores yaw and pitch for aircraft starts. Storm and The Covenant share the command point writer in `campaign/points.rs`.

The main script dispatches `cellc_start` on waterfront activation and `lockc_start` on third tower activation. These waits run independently of Hornet occupancy after the first generator. The flight thread recognises only waterfront slots.

`h3-map/src/campaign/squads_cell_c.rs` resolves the four shore batteries, their vehicle variants and three Brute groups. `campaign/covenant/tower/cell_c.rs` waits for `vol_cell_c_init` and the authored 60 ticks. The next two groups and save require the reinforcement volume or living Elites in either of the two landing squads. The Phantom drops remain unlinked, so neither landing squad spawns automatically.

The lower hall starts the Hunters and three Drone groups one tick apart. The Halo 2 starts retain initial movement distance and flying mode. Either entrance volume releases the two lower Brute squads. The recurring hall save requires the save volume and `game_safe_to_save`, then sleeps for 2,700 ticks.

The third lift shares the first lift’s control translator. `h3-map/src/campaign/squads_third.rs` verifies the six devices, the lift group, the hall dispatch and the upper objective. `campaign/covenant/tower/generator.rs` creates the lift and attaches its indicator at the lower entrance. The empty lift can descend. An occupied lift waits for `g_tower3`.

The upper trigger stops the recurring hall save and starts a safe-save wait in the upper room. The three squads on `lock_c02_cov_obj` place one Chieftain and four Stalkers. The zero-count bodyguard team contributes no starts. The command enables targeting, waits for 80% lift travel and applies the source random delay before alerting the defenders.

Other squads share the same parent group. The generator therefore counts the three squads individually. Each must have live actors before a zero count for all three powers the switch and hologram.

The switch press resets the hologram. Its separate positive position check completes the objective and sets `g_tower3`.

The converter omits first tower ground-floor and departure squads, pilot task conditions, Pelican escort, other air forces, respawns, dialogue and cinematics. The Stalkers retain their source model variant and omit equipment unsupported by Halo 2 squad starts.

`h3-map/src/campaign/squads_crash.rs` checks the two crash branches against each other. `campaign/covenant/tower/aftermath.rs` follows the mission’s branch with cinematics off. The generator powers down three beams and starts the fade. There is no movie or player teleport on this path.

The crash creates the Flood squads, six pieces of debris and the broken window state. One squad places three infection starts. The other keeps its two human, one Brute and one Elite quotas in separate Halo 2 squads. The zero-count carrier pool contributes no starts.

The exit becomes eligible after the shield removal. The exit and the lower hall have identical BSP and lightmap references. One-shot script waits at volumes 40 and 165 prevent another ascent through the same slots. The new objective appears after 30 ticks.

A separate wait starts 90 ticks after the immediate save. Lift descent or zero living non-swarm members of the upper objective releases the wait. On re-entering `vol_lock_c02_init`, the script marks the upper squads disposable, saves and places the first lower Flood wave.

The lower hall reinforcement starts independently of the exterior wave. After 120 ticks it places two Elite combat forms. The carrier team in that squad has a quota of zero. Volume 48 in the exit corridor releases the exterior wave as soon as BSP 5 is resident, with separate quotas for two Brute combat forms, three human combat forms and two carriers.

`squads_crash_return.rs` verifies both conditions after the 220-tick pause. The script waits until `lock_c04_flood_obj/init` has at most 20 actors, then repeats only if `lock_c_marines_obj/init` still has actors. The latter is one of 13 tasks, and survivors transfer between objectives. The linker stops the reinforcement thread at this boundary because Halo 2 squad counts cannot distinguish those memberships.

Vehicle cleanup, Marine reassignment and soft ceiling changes remain unlinked. The lift, combat, crash effects and return crossing need a game check.

The recurring beach save requires a live `beach_pelican`, a player in `vol_beach_saves` and a safe save. Path A requires the beach combat tasks to clear. Its vehicle save also requires a mounted player in `vol_beach_banshee_fight`.

The separate HUD prompt waits for a player in `vol_patha_choppers` or both a live Path A Pelican and a mounted player. The localised HUD message and the later generators remain outside the opening.

`disc_campaign_source_scenarios` checks the vehicle predicates and rewinds the VM and random seed to the first save request. `disc_the_covenant` repeats the script check on the two-slot scenario and checks shared navigation points on the outward and return crossings. Its VM test covers the upper switch, a missing encounter and the ordered return requests.

## Sierra 117 campaign opening

The [automatic transitions](import.md#campaign-reader) follow the eight changes from Chief’s Crater through the dam. Brute Ambush uses `set_path_c`, as in the source insertion. The unused `set_brute_ambush` zone has no automatic commit trigger. The mission thread wakes Grunt Camp on `tv_enc_grunt_camp` even if the earlier encounters are still running.

The encounter saves at entry and after each objective. Its first gate accepts a player in `tv_gc_01` or a Covenant combat status of four or more.
Each fork checks the volumes again after waking. If both are clear, the first fork takes control 2 and the second takes 5.

Objective 6 accepts any of three approaches. Objective 7 accepts either ledge. The control value and the Jackal counter live in checkpointed script globals.

Path A waits for the encounter trigger and saves at entry. Its nine player volumes advance the checkpointed control in order. The first three advances save the game, with the upper wave following the third save. The two waves share eight source squads and 26 starting positions.

Substation wakes independently on `tv_enc_substation`. Its ten triggers from `tv_ss_01` to `tv_ss_10` update the saved control. Entry and every trigger except the third request a checkpoint. The eighth save precedes the Heroic and Legendary sniper on the Path B ridge.

`campaign_squads_substation.rs` links the dock Marines and two Covenant threads. The initial wave staggers three squads five ticks apart in two groups. It adds the five Jackal squads on Heroic and Legendary, with one or two snipers in the first squad. The first trigger releases the initial protection flags.

Before the airlift, the objective has an exclusive Phantom task and an unrestricted infantry root. The latter includes the live Covenant ground squads and nested Jackals. The first ground reinforcements wait for control 2, then for at most six infantry or control 4.

Path B starts at `tv_enc_path_b` in the retained seventh zone set. Entry saves and wakes two Jackal pools. Seven triggers advance `g_pb_obj_control`, saving after 1, 3, 5 and 7. The Grunt Camp shuffle in `campaign_squads_path_b.rs` uses separate checkpointed counters for each pool.

The first pool draws 1, 1, 3 or 5 times from Easy through Legendary and skips 02–04 below Heroic. The second draws 4, 4, 5 or 6 times. Jackals 06, 07 and 13 use separate lower and upper difficulty starts. Jackal 14 spends one attempt when drawn at any difficulty, but starts only on Heroic and Legendary.

The mission thread wakes Brute Ambush at `tv_enc_brute_ambush` independently of Path B’s control. Five groups of overlapping volumes each request a save before assigning the next Ambush objective. The four Transition B gates on the same thread save after assignments two and four.

`campaign_squads_ambush.rs` places the first captain and its Grunts, two more squads on Heroic and Legendary, and a Grunt squad with another on Easy and Normal. The fixed high-difficulty Jackal sits outside the eight-way draw of 2, 2, 4 or 6 other Jackals.

Brute Ambush omits the Johnson vignette, `sq_ba_cov_02`, the four-from-three `sq_ba_grunt_03` placement, Phantom and task-based reinforcements. The sleeper’s perception commands, Brute slam, tactical orders, Substation flights and their dependent waves, target preferences, grenade permission, crates, later encounters and Pelican extraction remain unlinked.

Use ``scripts/agent-drive h3-mp-check` --sierra-dam main` or `--sierra-dam alternate` with `--captures`, the game socket and a case such as `halo1:halo3/010_jungle`. The check places the player above shared floors and records each automatic change, floor height, player contact, script faults and a frame. The two paths end at volumes 19 and 21 or 162 and 22. This checks zone changes independently of combat and scripted progression.

The `--sierra-route` check uses the navigation sector inside Jungle Walk 02 because the centre of the volume can refuse the player. It records the requested position and the script control after each placement.

Add `--grunt-camp` to check the initial three Grunt squads and both objective forks on the way. The check records the live actors, save calls and checkpoint state after each placement.

Use `--path-b` to include Substation and both Jackal pools. The route checks for surviving members of each pool at entry, follows the first six controls before volume 17, then checks the seventh on the far side.

Use `--substation` with either dam route to include Grunt Camp, both Path A waves and the Substation ground squads. The final two pairs of Substation volumes overlap on walkable ground. Each pair must reach its second control in one placement.

`scenario::campaign::convert_with_source` in `crates/games/h3-convert/src/scenario/campaign.rs` builds a fresh type-0 scenario.
The [campaign reader](import.md#campaign-reader) supplies Sierra's opening, including its four starts and both members of `set_chief_crater`.
The caller supplies the converted BSPs in zone order and resolves direct loose tags. A missing structure or profile weapon fails conversion.

| Halo 2 field | Campaign data |
|---|---|
| `+0x100` starts | Position, yaw, remapped BSP section and campaign player type for each original slot. The multiplayer type and spawn fields stay empty. |
| `+0xf8` profiles | Source order and names, starting damage, direct `weap` references, loaded and total rounds and grenade counts. Solo and cooperative profiles remain distinct. |
| `+0x1d8` scripting data | The Xbox record occupies `0x80` bytes. A point set for the four authored poses retains pitch alongside yaw. The player start record holds only yaw. |
| `+0x1c0` globals and `+0x238` syntax | The `g_player_start_pitch` short occupies slot zero. The linked encounter adds `debug`, `g_cc_obj_control` and `g_jw_obj_control`. The insertion script still needs to apply pitch after teleport. |
| `+0x1b0` string data and `+0x1b8` scripts | The linked startup wakes the crater encounter, which wakes the display transition. |
| `+0x108` volumes, `+0x230` kill triggers and `+0x1e0` flags | Original indices, names, coordinate frames and flag angles. |
| `+0x48` object names and placement blocks | Names retain script indices. Selected placements link back to their names and use direct palettes. Unselected names have no placement. |
| `+0x210` structures and `+0x290` cluster data | Two independent `sbsp` and `ltmp` pairs with their own section fixups, centroids and checksums. The scenario merges their ambient palettes and remaps each cluster's indices. |

`campaign_objects.rs` checks the placement policy and BSP mask. Both scripted weapon placements belong to the zone despite an origin of −1.

The converter preserves placement restrictions, including `never_placed`, `create_at_rest` and the difficulty flags. Seven turbine and turbine room sounds keep `not_on_hard`.
The opening has no netgame flags, collections or synthesized respawn points.

`convert_composed` accepts both original references and the geometry built by `structure::zone::compose`.
It checks the member identities, cluster and instance ranges, source centroids and output keys before writing a single descriptor for `zone_1`.
Starts, scripting points and object origins from either member address section 0. Unbound object origins stay unbound.

For each member, composition keeps the instance definitions still referenced after baking scaled collision shapes. It remaps each placement to its retained definition. Placement order stays fixed for lighting, navigation and cluster queries. The separate source BSP exports keep their original tables.

The opt-in `disc_sierra_117_campaign_scenario` and `disc_sierra_117_composed_scenario` tests check the two representations and their loose tag references.
The latter rejects swapped members and overlapping or incomplete cluster ranges.
AI orders, navigation and zone switching require further conversion.

### Opening display transition

Halo 2 enters a campaign with a held fade. The direct start in `scenario/campaign_fade.rs` runs the visual portion of `md_cc_fade_in` once. When the importer links the [opening squads](#opening-ally-squads), this script becomes dormant and `enc_chief_crater` wakes it. Without a linked encounter the visual transition runs alone at startup.

| Source | H2 Xbox operation and descriptor index |
|---|---|
| `md_cc_fade_in`, then `cinematic_fade_to_title` | `begin` (0), two `sleep` (19) calls of 15 ticks each |
| `cinematic_fade_to_title` | `cinematic_stop` (555) clears the cinematic and letterbox flags. `camera_control false` (449) returns the camera to the player. |
| Same script | Two one-tick waits, `fade_in` (552) from black over 15 ticks, then a 15-tick wait |

The exporter checks the call chain and reads the durations and colour from the source. The title's temporary bars and the later release through `md_cc_johnson_move_out → chapter_walk → cinematic_title_to_gameplay` stay together outside this direct start. The transition does not advance objectives, trigger dialogue or request a save.

The opt-in test `disc_sierra_camera_release_and_fade_run_once_on_the_h2_vm` checks the emitted tables against the Halo 2 disc's executable and records the calls from the H2 VM.

### Opening ally squads

`scenario::campaign::squads::required` lists the five direct `char` and four `weap` keys for the [campaign reader](import.md#campaign-reader)'s opening allies.
`squads::write` takes the exact set of exported tags and extends the loose scenario only when every dependency is present.
A `bipd` or another game's character with the same name cannot fill a missing `char`.

Squads with the default team inherit the source biped's `unit.default_team`.
In Sierra, Marines belong to human (2), the Arbiter to covenant (3), and
Grunts and Brutes to prophet (7).

Before waking the crater encounter,
the startup thread runs the directed `ai_allegiance` calls from
`mission_jungle` in source order. These ally player (1), human and
covenant in both directions. The enemy squads remain outside the alliance.

| Halo 2 block | Source and remap |
|---|---|
| `+0x158` squad groups | Five groups with remapped parent indices. |
| `+0x160` squads | One row per script operand in placement order. The Johnson group, Arbiter and Marine squad have four, one and four starts respectively. |
| Squad `+0x36` character | The common character palette index after applying starting location overrides and difficulty masks. Mixed squads keep −1. |
| Squad `+0x48` starting locations | Each of the six fireteams places all its starts. Both difficulty counts use the sum. Each location carries its effective character and two weapon indices, name, variants, flags, position, yaw and pitch. |
| `+0x178` characters and `+0x98` weapons | Direct references under `halo3\`. Existing weapon placements keep their indices. |

The returned bindings retain the source expressions, solo and player-count conditions, activities, roll and AI objective references alongside the remapped indices.

The importer exports the actor bodies and character definitions before it installs these blocks. Any missing dependency leaves the opening without squads and records the reason. H2 AI zones and orders remain unset.

`scenario::campaign::schedule_crater` links the scripts against the destination squad and trigger tables. An invalid binding keeps the visual startup intact and records an import error. The direct start fixes the insertion point at zero.

| Thread | Behaviour |
|---|---|
| `mission_jungle` | Poll the player list once per tick until a player exists, then wake `enc_chief_crater` once. Wait independently for `tv_enc_jungle_walk` and wake `enc_jungle_walk`. |
| `enc_chief_crater` | Request Johnson’s squad, the Arbiter in solo play and the Marines with at most two players. Wake the fade while waiting for the first trigger. |
| `md_cc_fade_in` | Release the camera and fade in independently of player movement. |
| `enc_jungle_walk` | Request a regular save on entry. Follow `tv_jw_01` through `tv_jw_03`, updating `g_jw_obj_control` at each gate. |

`scenario/campaign_checkpoint.rs` polls `tv_cc_01`, sets `g_cc_obj_control` to one, requests a regular save and waits for `tv_cc_02`. The same thread advances through `tv_cc_11` and requests its second save at `tv_cc_10`. The game decides when to accept each save.

After `tv_jw_03`, `squads::combine_ground` links the upper Covenant group and its reinforcements. Two H2 squad rows represent the mutually exclusive Brute starts. The difficulty test selects one, places the common Grunts, and adds the extra Grunts on Heroic and Legendary.

The ground encounter waits one tick after placement and continues through `tv_jw_08`. The wait at 05 uses the default interval. Either 06a or 06b advances the objective. Gates 04, 06 and 07 request saves.

The script omits the dead Brute assignment, Phantom disregard, input scaling and segment markers.

The importer commits the extended squad palette and script table together. A missing dependency keeps the crater branch and records the cause. The pilot and Grunt command scripts, Phantom flights, AI orders, ally migration, dialogue and music remain unlinked.

The two disc scenario tests check loose tag references with expected keys only. They never install tags or run a mission.

## Evidence

The [gameplay checks](sandbox-audit.md#spawn-and-movement-check) use the agent API to inspect live players, objectives, checkpoints and automatic structure changes. A controlled placement checks a particular trigger and its consequences. Walking an entire mission and reverting a checkpoint require separate checks.

## Not verified

The opening and encounter tests cover selected paths. Full campaign completion across all three sandboxes remains unverified.

## Related

[Campaign reader](import.md#campaign-reader) · [Active campaign zones](geometry.md#active-campaign-zones) · [Bipeds](bipeds.md)

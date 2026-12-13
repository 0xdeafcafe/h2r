# Halo 3 scenario as a Halo 2 level

Status: Built (slice 6 of [import.md](import.md)). `h2 import halo3` writes the scenario as a Halo 2 `scnr` under `halo3\` and enters the level in `<store>/halo3/levels/<stem>.toml`. Guardian builds and plays under the `halo1` and `halo2` sandboxes (spawns, Slayer, items, HUD); scoring an objective and a respawn are not recorded as checked. Disc tier not run in full.
Code: `crates/games/h3-convert/src/scenario.rs` (`read`, `convert`), `crates/apps/cmd-h1/src/h3_store_level.rs` (`level`). Tests: `h3-convert/src/scenario_tests.rs`, `cmd-h1/src/{h3_store_level_tests,h3_store_import_tests}.rs` (list: [notes/2026-12-05-scenario-evidence.md](notes/2026-12-05-scenario-evidence.md)).
Switch: none. The level takes the `game.sandbox` setting like a Halo 1 level ([asset-store.md](../h1/asset-store.md)).

The multiplayer level's native sandbox is `halo2`. Items are Halo 2 tags spawned through multiplayer collections, and a `halo1` build swaps them by role. The gameplay tags come from the exported multiplayer set. Each placement or field omitted during multiplayer conversion is a named error under its Halo 3 tag's key.

```mermaid
flowchart LR
  scnr[Halo 3 scnr] --> read[scenario::read: starts, placements + palette tag + mp fields]
  read --> convert[scenario::convert]
  rows[sandbox rows: halo3 -> role -> halo2] --> colls[Halo 2 tag -> multiplayer collection]
  colls --> convert
  layout[Halo 2 record layouts] --> convert
  fog[content/halo3/levels/stem.toml fog] --> convert
  objects[object step: scenery, devices, crates, sky] --> convert
  bsps[structure step: sbsp, ltmp, centroids] --> convert
  convert --> put[halo3\ scnr in the store]
  convert --> errors[unmapped: named errors]
  put --> entry[halo3/levels/stem.toml, sandbox halo2, converted tag variants]
```

## Campaign insertions

`scenario::campaign::convert_with_source` uses every original structure in the opening mask, in scenario order. A single member retains its original identifiers. `convert_slots` checks member spans and collision coverage against the source, then writes the appropriate [structure switches](geometry.md#active-campaign-zones).

Scripted teleports use the named flags. Vehicle arrivals retain the pre-boarding positions. The converter keeps moving trigger frames and their original object name indices.

On Floodgate, `campaign_workertown.rs` links the Workertown display transition, volume waits, objective control assignments and five save requests. The script test exercises trigger order and serialized VM state.

The importer links the Arbiter and the two distance-scene squads, then the roof and alley groups, Marine reinforcements and infection swarm as their character graphs permit. Each selection checks the source predicates and exported keys before replacing the squad and script tables together. The loss report identifies any omitted waves.

Alternate fireteam starts share a squad. The infection wave uses the source dialogue timeout. The distance-scene command scripts, AI tasks and dialogue still need bindings.

A continuous Warehouse entry retains Workertown and adds structures 1, 2 and 7. Volumes 3 and 4 link the opening to this second section. Volumes 5 and 6 then switch to the third section, which releases structure 0 and keeps structures 1, 2 and 7. Scripted door changes run when the destination section becomes active.

The mission wakes the Warehouse thread on its own encounter trigger. Warehouse sets control values 1 through 13, with either `tv_wh_13a` or `tv_wh_13b` satisfying the final wait. It requests saves at 1, 3, 5, 7, 9, 11, 12 and 13.

At `tv_enc_warehouse`, `campaign/warehouse_actors.rs` wakes the first Room A placement thread independently of the objective waits. It shares Workertown’s character and equipment palettes, using the Marines’ default teams and explicit Flood team 4. The source places nine squads over four ticks on Heroic and Legendary. The other difficulties omit two infection swarms.

The linker checks every required tag and installs the combined squad and script tables together. If a Room A dependency is absent, the loss report records the omission and Workertown can still run. The script test restores between the Marine and Flood arrivals.

The same thread advances Transition A through seven player-volume waits. Both loading and activation door sequences use the active Halo 2 section, in source order.

Lakebed B retains structure 2 and adds structures 3 and 4. Volumes 7 and 8 activate section 3. The second box overlaps the final Transition A gates. The mission independently wakes `enc_lakebed_b` at `tv_enc_lakebed_b`, which overlaps `tv_ta_06` and `tv_ta_07`.

Lakebed B requests a save on entry, then advances `g_lb_obj_control` from 1 to 10. Objectives 1, 3, 5, 7, 9 and 10 each request another save. The VM test restores at the entry checkpoint while the final Transition A gate and the first Lakebed B gate are both pending.

The lock thread retires Workertown placements on entering section 2 and Warehouse placements on entering section 3. It resolves source identifiers even for crates converted to scenery. At Lakebed B the two closing commands precede Warehouse cleanup. The three activation commands follow it.

Factory Arm B starts when the mission sees `tv_enc_factory_arm_b`. Each of its seven objectives requests a save. At five and seven, the source wakes a navigation prompt and a spawn thread respectively before the save. The converter checks those wakes and leaves those two threads unlinked.

Lakebed A starts at either `tv_enc_lakebed_a_01` or `tv_enc_lakebed_a_02`. Any of the three `tv_la_01` volumes advances the first objective. Objectives two and six each wake a separate thread that polls `game_safe_to_save` before requesting a save. The VM test restores both pending requests while the encounter continues through objective nine.

The lock thread closes the Lakebed B entrance and retires Transition A placements when Factory Arm B loads. Loading Lakebed A closes the first large door and retires the Lakebed B placements. Activation then opens the second large door to 0.65.

Room A reinforcements depend on the population of the Flood objective task. These reinforcements, the scripted Marine infection, swarm commands, AI placement in Room B, Factory Arm B and both lakebeds, task transfers, dialogue, music, navigation prompts and later insertion points remain unlinked.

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

`h3-map/src/campaign/scripts/crows_nest.rs` follows insertion zero from `mission_base` to the command centre. `h3-convert/src/scenario/campaign/crows_nest.rs` uses the four authored player flags. The mission waits for a player, clears objective state, closes the cinematic door and runs the camera handoff. The title and initial objective have independent threads.

| Trigger | Halo 2 script action |
|---|---|
| Camera handoff finishes | Set `g_insertion_index` to 1, wake `020_command_center_start`, close the cinematic door, set `base_obj_control` to 10 and request a save |
| Title waits finish | Request the separate `020_title1` checkpoint |
| Player enters `command_center_intro_marines` | Wait 270 ticks and show objective slot 0 |
| Player enters `cave_a_start_trig` | Request a save, set control to 20 and wait for `cave_a_marine_1` on the Cave A thread |
| Section 1 is active and a player enters `highway_a_start_trig` | Request a save and set control to 30 |

The Highway A thread requires the complete `020_00_01_encounter` destination and its switch row. Source volume 154 prepares the zone and volume 153 activates it. The mission checks the active section separately from the Cave A encounter.

The objective slot follows the player-volume branch. Miranda's dialogue branch, localized objective text, cutscene and encounter AI are outside this conversion. `disc_campaign_source_scenarios` runs the serialized script tables in the Halo 2 VM with controlled player, volume and active-section inputs and restores a save taken in Cave A.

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

`campaign::transition::opening_switches` binds the forward route from
`ab` through `de`. The source prepares the next zone before committing
it. The Halo 2 scenario already holds its descriptors. Only commit
volumes change the active structure.

| Crossing | Prepare volume | Commit volumes | Shared source BSP | Halo 2 slots |
|---|---|---|---|---|
| `ab` → `bc` | 97 | 0, 1 | 1 | 0 → 1 |
| `bc` → `cd` | 98 | 2, 3 | 2 | 1 or 2 → 3 |
| `cd` → `de` | 99 | 4 | 3 | 3 or 4 → 5 |

Each destination has two collision slots. Cluster switches connect
the pair in both directions. Entering `cd` retires the origin of the
`bc` rows, in line with the source disabling those boxes. The automatic
route excludes the reverse `ab` box, onward `ef` and the final `f` change.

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

`h3-map/src/campaign/scripts/storm.rs` reads the first insertion in `mission_voi`. `h3-convert/src/scenario/campaign/storm.rs` starts the players on foot at their pre-boarding positions. The mission waits for a player, sets `g_insertion_index` to 1 and starts `intro` at wave 1.

| Source condition | Halo 2 script action |
|---|---|
| Camera handoff finishes | Wake `040_title1` and check all four player slots for vehicle occupants |
| All players are on foot | Request a save, then wait for the active section to reach 1 before requesting the next save |
| Title waits finish | Request the separate title save, even if a player is still in a vehicle |
| Section 1 is active | Wake `factory_a_start` independently of the intro saves |
| A player enters `vol_tank_room_a_start` | Set wave 2 and wait for `factory_a_entry` to open |

Source volume 130 prepares `intro_faa` and volume 38 commits it. The section waits and factory thread require the linked destination and its switch row. The starting section alone retains the on-foot and title saves.

The convoy command scripts wake `intro_move_hud` after unloading. The on-foot start omits the convoy, its first HUD prompt and the later combat saves. `disc_campaign_source_scenarios` exercises the separate threads and restores the Halo 2 VM while a co-op player is aboard.

## The Ark campaign opening

`h3-map/src/campaign/scripts/ark.rs` reads insertion zero and the landing-zone scripts. `h3-convert/src/scenario/campaign/ark.rs` uses the four pre-boarding positions in `070_000`. The mission waits for a player and releases the camera, input and movement before either Pelican wait.

| Thread | Condition | Action |
|---|---|---|
| `landing_zone` | Either Pelican arrives, polled every 30 ticks, or 1,800 ticks pass | Wake `lz_player_progression` |
| `md_lz_exit_pelican_0` | Pelican 0 arrives, polled every 10 ticks, or 1,800 ticks pass | Wake `070_chapter_installation` |
| `070_chapter_installation` | Chapter and gameplay delays finish | Request a save and show objective slot 0 |

The route checks `vol_lz_exit_intro`, `vol_lz_middle_explore`, `vol_lz_end` and `vol_lz_near_cave` in order. Each gate polls the players every 10 ticks and sets `s_lz_progression` to 10, 20, 30 or 40. Only visits during an active wait count.

The on-foot path keeps the six directed player, human and Covenant alliances. Neither 1,800-tick timeout marks a Pelican as landed. Bowl 1 needs a genuine arrival and a player inside `vol_b1_cave_0`.

`h3-map/src/campaign/scripts/ark/flights.rs` reads both pilot fireteams and their command scripts. `campaign/ark_flights.rs` creates named vehicles at the pilot starts and binds the vignette graph to the two model-free cinematic anchors. The graph and clip IDs are relocated when the Halo 2 map is built. The co-op clip names come from the source string IDs.

Each flight requires a successful relative animation start and live playback. The 570- and 690-tick landing polls can set their individual flags only after the corresponding intro has advanced to its landing frame. Each flight waits for the end of the intro before looping idle.

The exit thread uses the dialogue delays, the current animation time and the authored exit clip. It removes the aircraft after playback ends. A missing dependency leaves both flights unscheduled and records the loss.

The players start on foot. Pilot actors, passengers, seat transfers, shunts, the passenger kill volume, dialogue and localised chapter artwork remain outside the opening.

`disc_campaign_source_scenarios` runs the timeout path and tests each arrival signal separately. It rewinds the serialised Halo 2 VM to the chapter save request and compares the remaining route on every tick.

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

`disc_campaign_source_scenarios` checks both routes through each first gate and restores the Halo 2 VM with both encounters active. The arrival cinematic, localised text, AI, scripted object folders and subsequent encounter remain unlinked.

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

After two resets and the third hit, the activation handoff restores `post_spark_fight` at the exit flags. The next Arbiter branch and escape are unlinked. The conversion omits cinematics, localised objective text, dialogue audio, character poses, scripted targeting, player damage effects and meteor events. Johnson’s scripted damage uses the H2 kill command. `disc_control_room_requires_three_real_depletions_and_both_recharges` checks two players, a missing carrier, an uncharged shield, both recharges and the exit handoff in the VM.

## The Covenant campaign opening

`h3-map/src/campaign/scripts/covenant.rs` follows insertion zero through `ins_beach`, `intro_start` and `beach_pelican_setup`. `h3-convert/src/scenario/campaign/covenant.rs` uses the four pre-boarding flags as player starts. Source zone 1, `set_beach_cin`, covers three structures. Both Halo 2 collision slots belong to that zone. Slot zero owns the starts.

| Script | Direct on-foot action |
|---|---|
| `mission_citadel` | Wait for players and the insertion index, then wake the introduction |
| `intro_start` | Wake objective slot 0 and the camera handoff, then create the linked capital ship scenery and two named Warthogs |
| `cinematic_fade_to_gameplay` | Release camera, input and movement, then request a normal save |
| `beach_pelican_setup` | Wait 20 ticks, run the four authored random unload delays, wait 30 ticks and request an immediate save |

The transport seats and flight scripts remain unlinked. The recurring beach save requires a live `beach_pelican`, a player in `vol_beach_saves` and a safe save. Path A requires the beach combat tasks to clear. Its vehicle save also requires a mounted player in `vol_beach_banshee_fight`.

The separate HUD prompt waits for a player in `vol_patha_choppers` or both a live Path A Pelican and a mounted player. The localised HUD message and the later generator completion remain outside the opening.

`disc_campaign_source_scenarios` checks the vehicle predicates and rewinds the VM and random seed to the first save request. `disc_the_covenant` repeats the script check on the two-slot scenario and checks that both collision switches use appended triggers.

## Sierra 117 campaign opening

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
The converter preserves the flag that prevents automatic placement.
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

## What a placement becomes

`scenario::read` takes each placement with its palette tag and multiplayer fields (`game_engine_flags`, team, spawn order and time, abandonment time, boundary shape, teleporter channel) and each `player_starting_profile`. `convert` writes a fresh root (`scenario::fresh_root`, type 1) and:

| Halo 3 | Halo 2 | Written |
|---|---|---|
| `player_starting_locations` | starting location `+0x100` | position, facing, BSP; team neutral |
| scenery `objects\multi\...\respawn_point`, `respawn_point_invisible` | starting location | position, facing, team, BSP; teams 0 to 7 and neutral are kept, by colour (below) |
| scenery `<mode>_initial_spawn_point` | starting location | as above; the mode's game type; initial spawn only |
| crate `ctf_flag_spawn_point`, `ctf_flag_return_area` | netgame flag `+0x118` type 0, 1 | position, facing, team |
| crate `assault_bomb_spawn_point`, `assault_bomb_goal_area` | flag type 2, 3 | same |
| crate `oddball_ball_spawn_point` | flag type 4 | same |
| crate `territory_static` | flag type 10 | identifier = spawn order |
| crate `koth_hill_static` | flag type 11 + hill (0 to 7), one per corner | box 4 corners; round hill 8 on its radius |
| weapon, equipment, vehicle | netgame equipment `+0x120` | game-type slots from mode bits (`item_slots`), respawn and abandon time, pose, the item's collection |
| scenery, crates outside `objects\multi\`; machines, controls | scenery `+0x50`, crates `+0x328`, machines `+0xa8`, with palettes | the converted object ([objects.md](objects.md), "Placements") |
| each structure BSP's `environment_objects` (`scenario::read_environment_objects`, `h3_store_level::environment_objects`) | scenery, crates, machines or controls, by the palette definition's group | as the scenario's own; the quaternion becomes yaw, pitch and roll (`scenario::euler_of`); any other group (a weapon, a vehicle) is a named loss |
| sound scenery | sound scenery `+0xd8`, palette `+0xe0` | the converted `ssce`; volume, height, distance and cone bounds by Halo 3's override rule ([sound.md](sound.md), "Sound scenery") |
| `skies` | skies `+0x08` | the converted `sky ` ([objects.md](objects.md), "The sky") |
| first `player_starting_profile` | starting equipment `+0x128`, one entry | all 12 game-type slots; primary collection `+0x3c`, secondary `+0x44`, other three a null `itmc` (`scenario::starting`); none when neither weapon has a collection |

Starts, flags and items start as zeroed records of the size in `map::scenario_layout`. The converter writes the scenario's positions, directions and teams. Each item's collection determines its equipment class at `+0x14`.

Guardian's red CTF flag spawn is a team 0 crate with palette `objects\multi\ctf\ctf_flag_spawn_point`; it becomes a type 0, team 0 netgame flag at its position and yaw.

Teams: Halo 3 numbers its teams red, blue, green, orange, purple, yellow, brown, pink and neutral (8); Halo 2's starting locations and netgame flags take red, blue, yellow, green, purple, orange, brown, pink and neutral (8). `scenario::h2_team` keeps each team's colour (green 2 to 3, orange 3 to 5, yellow 5 to 2; the rest the same number), so a free-for-all level's eight initial spawns, a territory's teams 2 and 3 and the like are kept. Only a number past 8 is a named error. The order is the repo's Halo 2 team order ([gametype-markers.md](../../formats/game-markers/gametype-markers.md), "Colours"); it has not been read off a retail scenario.

### Items: the sandbox rows

| Step | File |
|---|---|
| Halo 3 tag to role | `content/halo3/sandboxes/halo3.sandbox.yaml` (full `halo3\` path; `also` covers a second tag, the SMG under the automatic rifle) |
| role to Halo 2 tag placed | `content/core/sandboxes/halo2.sandbox.yaml` (`Sandbox::role_row`) |
| Halo 2 tag to Halo 1 tag (`halo1` build) | `content/halo1/sandboxes/halo1.sandbox.yaml`, first Halo 2 row naming it (`workspace::sandbox::resolve`) |

The tag placed is a collection (`itmc`; `vehc` for a vehicle): the netgame equipment spawner `0x0015aad0` places only when the reference at `+0x58` is an `itmc` or `vehc` (E `0x0015ab03` to `0x0015ab46`, as `h1_convert::convert::halo1`), and starting equipment rolls collections (E `0x0019ef40`; retail Lockout's names `multiplayer\single_weapons\smg`). `h3_store_level::Collections` indexes the store's one-entry `multiplayer\` collections by entry tag; an item names the one holding its Halo 2 tag alone:

| Halo 2 tag | Collection |
|---|---|
| `objects\weapons\rifle\smg\smg` | `multiplayer\single_weapons\smg` |
| `objects\weapons\grenade\frag_grenade\frag_grenade` | `multiplayer\single_weapons\frag_grenades` |
| `objects\powerups\over_shield\over_shield` | `multiplayer\powerups\powerup_super_shield` |
| `objects\powerups\active_camouflage\active_camouflage` | `multiplayer\powerups\powerup_invisibility` |

Several collections can hold one tag when their entry's variant differs (the warthog: `single_vehicles\warthog` with no variant, `warthog_gauss` with `gauss`): `Collections::of` takes the sandbox row's variant (`Rows::halo2_variant`; the rocket warthog row names `gauss`) and picks the collection whose entry carries it, with no variant the one with none, else the one named for the tag's folder. The chaingun and troop warthogs place `single_vehicles\warthog` (the troop role is an alias of the warthog row), the gauss warthog `warthog_gauss`. A tag no collection holds, or several still hold after that, is a named error and the item is not placed.

A `halo1` build swaps each collection's entry by role, the entry's variant picking the role among those naming its tag (`workspace::sandbox_source` `swap_collection`, `Resolved::object_variant`), so the gauss collection's entry becomes Halo 1's rocket warthog and the plain warthog's the plain one; the swapped entry takes the Halo 1 row's variant, none. The import prints a `row` per item tag: role, Halo 2 tag, Halo 1 tag (the flamethrower maps to the shotgun). The `halo3` package offers the Halo 3 file as a sandbox: the import converts its weapons, equipment and vehicles, and a `halo3` build swaps each collection's entry to them by role ([weapons.md](weapons.md), [vehicles.md](vehicles.md)).

| Halo 3 role Halo 2 lacks | Halo 3 tag | Under `halo2` and `halo1` |
|---|---|---|
| `weapon.mauler`, `.spiker`, `.gravity.hammer`, `.spartan.laser` | `excavator`, `spike_rifle`, `gravity_hammer`, `spartan_laser` | shotgun, plasma rifle, energy sword, rocket launcher |
| `equipment.grenade.spike`, `.firebomb` | `claymore_grenade`, `firebomb_grenade` | plasma grenade; the item step converts each as a grenade pickup of slot 2 or 3 (powerup type 6, grenade type 2 or 3, [weapon-sim.md](weapon-sim.md) choice 4) with a one-entry collection (`halo3\multiplayer\equipment\<leaf>`) the level names, which a `halo2` or `halo1` build swaps back to the plasma grenade and a `halo3` build places |
| `equipment.custom.powerup` | `powerup_yellow` | overshield (converted with kind 9, [equipment.md](equipment.md)) |
| `equipment.bubble.shield`, `.trip.mine`, `.power.drain`, `.instant.cover`, `.grav.lift`, `.flare`, `.jammer`, `.regenerator` | `objects\equipment\*_equipment` | `none`: a `halo2` or `halo1` build drops the placement; the level names the one-entry collection the import wrote (`halo3\multiplayer\equipment\<leaf>`, [equipment.md](equipment.md)) and a `halo3` build places it |
| `vehicle.turret.defender` | Snowbound's `cov_defender` | alias: `vehicle.turret.shade` |
| `vehicle.turret.shrine` | Shrine's `shrine_defender` | alias: `vehicle.turret.shade` |
| `vehicle.camera.security` | Cyberdyne's `security_camera` | `none` |

A vehicle whose Halo 2 tag no retail collection holds alone (the Covenant turret `c_turret_ap`, which every turret role resolves to) is placed through a one-entry `vehc` the import writes at `halo3\multiplayer\vehicles\<leaf>` (`arsenal::vehicle_collection`, called from `h3_store_level` before the collections are read).

### Characters

A `char` describes an AI unit and its behaviour. A squad references the character palette through fireteam defaults or individual starting locations. Sierra’s [opening squads](#opening-ally-squads) use the mission’s converted character definitions.

The `characters` rows of `halo3.sandbox.yaml` supply [converted bipeds](animation.md#campaign-units) to other campaigns. Their existing squads keep their AI.

Multiplayer keeps the palette references and squad counts in `CharacterUse`. The converter reports each unplaced character under its own key through `scenario::character_loss`. Creature flocks use a separate palette.

### Creatures and flocks

A `crea` is an AI-free creature: a sentinel, a bird, a butterfly or a fish. A flock (`flocks`) releases boids of one (`creature_palette_index`, an entry of `creatures_palette`) from its `sources` toward its `sinks`, steered by a `flck` tag (`flock_palette_index`). Halo 3 holds a flock in three tags; Halo 2 holds it in the scenario's `flocks` element alone (`scnr+0x350`, `0x84` bytes), which carries the `flck`'s numbers itself and names a `crea`. The scenario's `creatures` block places a creature too, by palette index.

| Part | Read | Becomes |
|---|---|---|
| `flocks` element + its `flck` | `Flock`, `Params` (`flocks.rs`) | one Halo 2 flock element ([`flocks::element`](../../../crates/games/h3-convert/src/flocks.rs)) |
| `creatures_palette` entry (`crea`) a flock names | `CreatureUse`, then `Creature` | a Halo 2 `crea` at its path, through `objects::convert_object_with` (`flocks::apply_creature`) |
| `trigger_volumes` a flock names | `Volume` | the same element in Halo 2's `trigger_volumes` (`+0x108`, same `0x44` layout), reindexed |
| `creatures` block | its count (the first word of the raw span `creatures_block` in `scnr.txt`) | one named loss when the count is not zero (`scenario::creature_placements_loss`) |

The Halo 2 flock element (the retail campaign's 31 flocks, in 03a, 03b, 04b, 05a, 05b, 06a, 06b and 07a, were read for it; `tag-defs-data` names only `+0x0`, `+0x1c` and `+0x32`, which the flock step reads, E `0x293b82`, `0x293b30`, `0x293bc0`):

| `+` | Field | From |
|---|---|---|
| `0x00` | `i16` structure BSP; the flock step runs a flock only when it equals the loaded BSP's index | `bsp_index` when it names a converted BSP, else 0 (`flocks::bsp_index`; a named loss) |
| `0x04` | `i16` bounding trigger volume | `bounding_trigger_volume_index`, the volume rewritten at its new index; `-1` when it names none |
| `0x06` | `u16` flags | Halo 3's `hard_boundaries_on_volume` (bit 1) as bit 0 and `flock_initially_stopped` (bit 2) as bit 1 (`flocks::halo2_flags`): Halo 2's two flags carry these names, and the retail values 0, 1 and 2 are the two bits; not proved by a read of the flock step |
| `0x08` | `f32` ecology margin | `ecology_margin` |
| `0x0c` | sources, `0x1c` each: position, yaw, pitch, radius, weight | `sources` |
| `0x14` | sinks, `0x10` each: position, radius | `sinks` |
| `0x1c` | `f32` production frequency | mean of `production_frequency_bounds` |
| `0x20` | two `f32` scale | `scale` |
| `0x28` | `crea` reference | the creature's converted `crea` |
| `0x30` | two `i16` boid count; the second is the most objects | `boid_count` |
| `0x34` | 19 `f32` of steering: neighbourhood radius, avoidance radius, forward scale, alignment scale, avoidance scale, leveling force scale, sink scale, perception angle, average throttle, maximum throttle, position scale, position minimum radius, position maximum radius, movement weight threshold, danger radius, danger scale, random offset scale, random offset period (two) | the `flck` (`Params::halo2`) |
| `0x80` | string ID name | `name` |

The roles of the `0x34` numbers are named from the order of the same parameters in Halo 3's `flck` and by the retail values (the perception angle 2.094 at `+0x50`, throttles at most 1, a neighbourhood radius `0` on the sentinel flocks which Halo 3 says makes a flock cheap, a minimum position radius under the maximum, the recommended random offset 0.2 and period 1 to 3). The flock step that reads them is lifted retail code and is not read here, so they are named, not proved. The `crea` and `flck` layouts (`h3-map` `defs/crea.txt`, `flck.txt`) come from Assembly's Halo 3 plugins and are not proved on retail by a read beyond the disc test below.

A Halo 3 `crea` becomes a Halo 2 `crea` the way a scenery's chain does (`hlmt`, `mode`, `coll`, graph: [objects.md](objects.md)), its header object type 12, and `flocks::apply_creature` writes its body: flags and physics flags (the same bits in both games, `0x4c` and `0x33` on every retail flyer), team, motion sensor blip, turning, autoaim width, heights, radius, mass, the 12 ground and 11 flying numbers (same order, `+0x10c` and `+0x13c`), destroy-after-death time, and the living and dead global material by name with the index from the global materials. A spherical creature gets the sphere shapes every retail flyer holds (6 of 6): two living of the radius, three dead of 1, 1.35 and 1.7 times it, in the shape's `0x80` bytes with the runtime pointers zero.

The runtime runs flocks: `sim-ai` steps each flock of the scenario (`flocks::f293b30`, spawn rate at `+0x1c`, most objects at `+0x32`) and the guest functions behind it make and steer the boids.

Named losses, each under the tag or scenario it comes from (`h2 h1 store errors`):

- A flock whose creature did not convert, or whose `flck` did not read, is left out, naming the reason; the creature's own loss names why it did not convert.
- Flock flags `not_initially_created`, `flock_initially_perched`, `one_creature_per_source` and `scared_by_ai` (Halo 2's two flags are the ones above); `production_frequency_bounds` when its two ends differ (the mean is written); `enemy_flock_index`, `source_scale_to_0_radius`, `sink_scale_to_0_radius`, a source's `ground_source` flag, `bsp_index` and `cluster_index` (Halo 2's source has none).
- A flock's `bsp_index` that names no structure BSP of the converted level (negative, or past the last): written 0, because Halo 2's flock step skips a flock whose BSP is not the loaded one, so it would never spawn.
- A `flck`'s target numbers (`target_scale`, `target_distance`, `target_delay_time`, `target_kill_chance`) when set: Halo 2's flock has no target to chase.
- A trigger volume attached to an object (`object_name_index`, an `object_names` element whose type and placement index find the placement) is written in world space: its forward, up and position composed with the placement's position and yaw, pitch and roll (`flocks::ObjectFrame`, `Source::object_frame`), which is where it is while the object stays put. Named: an object of a kind that moves (biped, vehicle, weapon, equipment, machine, control); a volume on a node (the node's offset in the model is not applied); a tilted object (the yaw, pitch, roll order is not proved on a tilted placement); an object name that names no placement (the stored frame is written as it is). An object name of -1 is no attachment: the volume is in the world as stored, whatever node it names, and nothing is named. A volume index that names none is written `-1`.
- A `crea`'s team above Halo 2's sentinel (heretic, prophet, guilty), the suppress-ground-planes physics flag, flying flags, `climb_inflection_angle`, `airborne_reaction_time_scale`, `gravity_scale` (other than 1), impact damage, the metagame bucket, a material name that names no global material, and the shapes of a creature that is not spherical (Halo 3's pills).
- The `creatures` block's placements: its element layout is in neither our definition nor Assembly's plugin (three raw words) and no disc map has an element in it.

`scenario::read` (`read_creatures`) keeps the palettes with their uses, the flocks and the volumes; `read_flock_params` reads each `flck`; `convert` (`flock_blocks`) writes the flocks. The disc's flock maps: Construct (8 flocks of `fly_to_sink`, sentinels), Cyberdyne (4, cockatoo and other birds), Deadlock (1, elephantnose fish), Guardian (6, quadwing, glowbug, glowfly), Isolation (5, sentinels), Riverworld (6, butterflies, fish), Salvation (3, quadwing) and Zanzibar (5, seagulls); the other multiplayer maps have none. Disc test: `disc_creatures_and_flocks_are_read_and_named` (`h3-convert`, ignored, `$H3_ISO`) reads every `crea` and `flck` and writes it back to its bytes, then converts each map's flocks.

Whether the converted flocks fly in a Halo 2 build is not checked here; the flock step (`sim-ai` `flocks::f293b30`) spawns only when the flock's BSP is the loaded one, its definition has a spawn rate and a most-objects count, and a spawn timer and room allow it, and `flock_start`/`flock_stop` (script builtins) toggle the record's running byte. Halo 3's flags for a flock not initially created, perched, one creature per source and scared by AI are not mapped, so every flock is created. The jmad `z_position` loss is the skeleton node's Halo 3 pose helper and does not stop a bird from moving.

### Unmapped entries

Each is recorded under its Halo 3 tag's key and the level's stem (`h2 h1 store errors` lists them); the level does not reach those keys, so they refuse nothing. The list: [notes/2026-12-05-scenario-evidence.md](notes/2026-12-05-scenario-evidence.md), "Unmapped entries".

### By-design differences

A zone, field or mode Halo 2's game has no concept of leaves nothing it draws or plays out. These are losses (in `losses.txt`, in `--verbose`) and not errors: not in `errors.txt`, not in the console summary (`h3_store_losses::is_by_design`, applied in `h3_store_level` and `h3_store_import::say_losses`).

| Halo 3 | Why Halo 2 has none |
|---|---|
| respawn zone (`*_respawn_zone`, a spawn influence volume) | the spawn chooser weighs starting locations by position |
| `symmetric_placement`, and the asymmetric-only objectives | one objective set, the symmetric one |
| Juggernaut destination, VIP destination, Infection haven (`*_destination_static`, `infection_haven_static`) | no netgame flag type is mapped for them |
| starting grenade counts of the first `player_starting_profile` | starting equipment holds no counts |
| `production_frequency_bounds` of a flock | one rate; the mean is written |
| `placement_flags` bits past bit 0 (difficulty, environment locks, `create_at_rest`, `startup`), `spawn_flags` `unique_spawn` | no such fields |
| `objects\multi\box_*` and `wall_*` (sizes `m` to `xxxl`): `an invisible multiplayer area marker (...)` | invisible boxes and walls Halo 3's game types attach rules to; no object or flag (`scenario::area_marker`) |
| a projectile's physics model | it flies as a point |
| a skeleton node's `z_position` (`jmad`), a mesh's PRT stream (`Halo 2 has no PRT lighting`) | no Halo 2 animation reads a node's z; Halo 2's lightmaps are baked |
| a flock's target numbers, a flock source's `bsp_index` and `cluster_index` | Halo 2's flock has no target, and a source's position finds its BSP and cluster |
| a sound scenery `pill` volume | placed as a sphere, Halo 2's nearest |
| a placement that names no tag | an empty placement |
| a machine's dynamic rigid bodies, a creature's physics model | a machine moves by its device and its animation, a creature's body is its `crea` spheres |
| a beam's thickness or alpha along its length, a cross or n-gon profile | a contrail point's width and alpha follow its age; a viewer-facing ribbon shows the same from every side |
| a contrail's or beam's profile fields (self acceleration, offset, rotation, secondary alpha, black point, palette gradient, intensity, fades, level of detail, functions of age), the beam's second location, a blend with no Halo 2 form (`add_src_times_dstalpha`, `inv_alpha_blend`, `pre_multiplied_alpha`) | Halo 2's `cont` has no such fields and its effect part names one location and a projectile to trail; its framebuffer blends are the eight of `cont.txt` |
| a biped's physics model | the biped ragdolls and dies on Halo 2's physics model, built from its collision model |
| a physics model's spring or position motors and powered chains (a plant's sway) | Halo 2's physics model has no motor |
| a phantom's flag bits and orbit terms | Halo 2's phantom type has none |
| `remapping_policy`, and a netgame flag's `game_engine_flags` | no such field; a netgame flag's type decides the modes that use it |
| a sandbox role the sandbox file lists as `none` (`vehicle.elephant`, `vehicle.camera.security`, the deployable equipment, the detached turrets) | the file says why beside each row |
| a muffin, a leaf system | Halo 2 has no model attachment that grows from a marker and no leaf system |
| an effect scenery's marker | Halo 3's effect scenery is a null object with no marker of that name, so its effect plays at the origin there too |
| an effect authored with no part and no particle system | it plays nothing in Halo 3 either |
| the water values a vehicle or object keeps in the engine extension | kept, nothing lost: Halo 2's tag has no water fields |
| a texture-pack image no map of the disc holds pixels for | the retail game finds the pixels in no map either ([bitmaps.md](bitmaps.md), "Empty resource rows") |

Not by design, so still errors: `game_engine_flags` of an object (it is placed in modes Halo 3 left it out of), effect scenery whose effect has no part Halo 2 plays, units, a crate or object that did not convert.

### Gameplay tags

The store keeps one main file per key. A menu copy may be a stub, so the builder selects the multiplayer variants of the exported Halo 2 tags with `TagRepo::gameplay_manifest`. The scenario entry records its own converted variants. Those take priority when the builder resolves a reference.

The build starts from the scenario and globals. It includes the sound gestalt because a sound header names rows by index. External resources in shared caches keep their offsets (`h1_assets::sounds::gestalt`).

### Fog and the structure

Fog is authored or Halo 3's: `content/halo3/levels/<stem>.toml` may give `[fog]` (`color`, `density`, `start`, `opaque`), gives `[sky]` (`fallback_color`, object-lighting colour), and may give `[clouds]`: the level's volumetric cloud layer, the fields of a `sky-clouds` document ([clouds.md](../../engine/native-render/post/clouds.md), "The content item"). The entry also carries the level's `[info]`: its names and descriptions from the disc and its teams per game type from this conversion ([level-info.md](level-info.md)). The level step writes that layer beside the level's entry (`h1_store::CLOUDS_FILE`, `h3_store_level::clouds_document`) with its fallback sun set to the sun the sky names ([dynamic-lighting.md](dynamic-lighting.md#the-sun)); a level with no `[clouds]` has no layer (Guardian).

An authored `[fog]` becomes atmosphere element 0 (`h1_assets::sky::atmosphere::element`, `<stem>_authored_fog`), named by every cluster at `+0x6f` (`h3_convert::structure::ATMOSPHERE_ELEMENT`), and Halo 2's fog screen pass draws it. Without `[fog]` the scenario has no atmosphere block and every cluster names none (`0xff`, `structure::NO_ATMOSPHERE`; `Converted::fogged`, which the import sets from the content before it converts the BSPs): the converted sky has no fog, so Halo 2 draws none, and the level's surfaces draw under their materials' Halo 3 atmosphere ([materials.md](materials.md), "The atmosphere"). A level without `[fog]` whose structure BSPs' atmosphere palettes name several settings writes one marked element per camera atmosphere slot instead (`BspRef::camera_slots`), and each cluster names its slot (`Converted::cluster_atmospheres`, `h3_convert::atmosphere::cluster_slot`).

| Level | `[fog]` | Its surfaces under |
|---|---|---|
| Guardian, Valhalla (`riverworld`), The Pit (`cyberdyne`), Sandtrap (`shrine`) | authored | Halo 2's fog |
| a level whose content drops `[fog]` | none | Halo 3's atmosphere (setting 0: Guardian's `forest_base`, Valhalla's `haze_level`) |
 BSP descriptors, cluster data and BSP points take one element per BSP as the Halo 1 campaign writes them, one centroid per cluster (middle of its bounds) and the BSP checksum. Cluster background sound and environment (cluster data `+0x08`, `+0x10`) and palettes (`+0x250`, `+0x258`) come from [sound.md](sound.md), "Clusters".

#### Why the camera atmosphere stays Halo 3's

Halo 2's atmosphere element cannot carry a `skya` setting, so the camera-cluster path (`h3_render::camera_atmosphere`, `atmosphere.wgsl` `h3_scatter`) stays part of the Halo 3 look. What an element holds (`h1_assets::sky::atmosphere::layout`, `crates/games/h1-assets/src/sky/atmosphere.rs`) against what `h3_scatter` reads:

| Halo 3 setting | Halo 2 element field |
|---|---|
| distance bias, max thickness (`c233.w`, `c234.w`) | none exact: the ramp's start (`FOG_START`) and opaque distance (`FOG_OPAQUE`) are the nearest, and a linear ramp is not `exp2(-tau)` |
| fog colour | one colour (`FOG_COLOR`); Halo 3 has a colour per channel in the extinction (`beta_m`, `beta_p`) and a separate inscatter colour (the sun's colour times the phase terms) |
| density | `FOG_DENSITY`, a cap on the ramp, not a rate per unit distance |
| Rayleigh and Mie height falloff (`c236.w`, `c237.w`, `c238.w`: sea level, two scale heights, Valhalla 150 and 6 units) | none: the element has no height term |
| sun direction and phase (`c233.xyz`, `c15.x`, `c235.w`) | none: Halo 2's fog does not depend on the view direction |
| fog on a sky part | not an element: the sky stage draws its material's setting either way |
| a draw's own setting (`shader_flags`, `custom_fog_setting_index`) | none: an element is per cluster, not per material |

One setting fitted to a colour, start and opaque distance would lose the height falloff, the sun-facing haze and the per-channel extinction, which are the look: Valhalla's `haze_level` is a 6-unit Mie layer under a 150-unit Rayleigh one. Halo 2's own fog block is already what picks the slot (the marked elements above), so the selection is Halo 2's and only the maths is Halo 3's. Nothing is written differently; `[fog]` stays the way to give a level Halo 2's fog.

Halo 3's `skya` is read for each material's atmosphere ([objects.md](objects.md), "The sky's atmosphere"). Guardian's and Valhalla's clusters name no atmosphere, so retail draws every surface without its own setting under setting 0 (Guardian's `forest_base`, Valhalla's `haze_level`), as a level without `[fog]` does here. A change to `[fog]` takes `h2 import halo3 --force`: the import skips a map whose disc bytes and converter are unchanged.

## The import's level step

`h3_store_level::level` runs after the structure step, per map:

| # | Step |
|---|---|
| 1 | Read the scenario (`halo3\<scenario path>.scnr`), level content, three sandbox files, the store's multiplayer collections. Halo 2 must be extracted (`h2 tags extract`) |
| 2 | Convert and put every object a scenery, machine or control placement names, and the sky ([objects.md](objects.md)); then each weapon and equipment row of `halo3.sandbox.yaml` the map holds (`item_step`, [weapons.md](weapons.md)), its losses under `halo3\<scenario path>\items.scnr` (`items_key`) |
| 3 | Put the stored shader or a copy of `shaders\invalid` under each material key the BSPs and render models name (`halo3\<render method path>.shad`; [materials.md](materials.md), "The stored material") |
| 4 | Convert and put the scenario; record unmapped entries. A key the object step put goes under `halo3\<scenario path>\objects.scnr` (`losses_key`) since the level reaches it |
| 5 | Enter the level (`Store::add_level`, sandbox `halo2`) with the import's variants. A missing or errored key stops the build and appears in the report |

A step that cannot run refuses the level with a named error under the scenario's key. Discovery reads every game's folder (`level_store::LevelEntry::{find, list}`, `Game::ALL`), so `workspace::level_sandbox::level_ref`, `game_core::sandbox::store_levels` and custom map packages find a Halo 3 level; an image records the Halo 3 store's revision (`level_sandbox::revision_of`).

## Tests

[notes/2026-12-05-scenario-evidence.md](notes/2026-12-05-scenario-evidence.md) lists each test and tier.

## Not verified

Rolled up in [import.md](import.md), "What's left".

- A full round in each sandbox: spawn, pick up a mapped weapon, score, respawn. A headless boot of a hand-made equivalent reaches gameplay: biped, HUD (142 widgets, 2 HUDs), rules running, 13 weapons and 10 equipment ([notes/2026-12-05-guardian-game-start.md](notes/2026-12-05-guardian-game-start.md)).
- What Guardian's `player_starting_profile` holds, so whether a starting equipment entry is written.
- An unmapped guest read at pc `0x00318c10` (and `0x001ee43d` under `halo1`) reading `0xd3`; cause unknown.

## Related

[import.md](import.md), [geometry.md](geometry.md), [asset-store.md](../h1/asset-store.md), [asset-store-levels.md](../h1/asset-store-levels.md).

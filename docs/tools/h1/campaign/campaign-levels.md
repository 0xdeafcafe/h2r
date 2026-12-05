# Halo 1 campaign: the ten levels

The ten levels on a pinned base, split from [campaign.md](campaign.md).

## 9. The ten levels on a pinned base (**Built**, tests only)

`h2 import halo1` converts each level (`h1campaign::convert_set`, then
`h1convert::level::to_loose`) into the tag store as loose tags plus a level
entry `<data>/tags/halo1/levels/<stem>.toml`
([asset-store-levels.md](../asset-store-levels.md)). The game opens it as
`maps\<stem>.map` (the scenario's basename); the vfs level backend builds the
map on open. The scenario path is `scenarios\solo\<level>\<level>`, as the
start record names it. The picker lists a level when the store has it
(`game_core::campaigns::installed`).

### Built from scratch

Nothing of the base's scenario is copied, and the map is assembled from an
empty set, not pruned from 05a.

**1. Own scenario.** `scenario::fresh_root` starts from an empty `0x3e0`
root (surveys `survey_base_scenario_fields`, `survey_base_scenario_elements`
in `tests/fresh.rs`, V on 05a, 03a, Coagulation):

| Field | 05a | Fresh |
|---|---|---|
| `+0x00`, `+0x1f8`, `+0x208`, `+0x320` null refs (`sbsp`, `unic`, `hmt `, `sfx+`) | group, -1 | same (`FRESH_NULL_REFS`) |
| `+0xe8`/`+0xf0` light volumes, palette | its own | empty |
| `+0xf8` player starting profiles | Halo 2 weapons | Halo 1's (`h1campaign::profiles`) |
| `+0x100` starting locations | template element | Halo 1's on a zeroed element |
| `+0x108` trigger volumes | 121, parked | Halo 1's only (hooks index from 0) |
| `+0x138`/`+0x140` decals, palette; `+0x150` AI styles; `+0x170` mission scenes; `+0x218` resources; `+0x230` kill triggers; `+0x248` AI triggers; `+0x250`..`+0x260` sound/weather palettes; `+0x318` spawn data; `+0x348`/`+0x350` fog, flocks; `+0x378`/`+0x380` decorators; `+0x398` level data; `+0x3b0` mission dialogue | its own | empty |
| `+0x200` chapter titles | 05a's | converted Halo 1 help-text list |
| `+0x358`, `+0x3b8` subtitles, objectives | 05a's | null |
| `+0x210` BSP descriptors | template elements | zeroed elements, region and `sbsp`/`ltmp` written |
| `+0x298` object salts | 05a's counts | zero |
| `+0x3d8` simulation table (446) | its tags | every kept object, projectile and damage tag in index order (`write_simulation_table`) |

**2. Tags by path** (`h1campaign::scratch`, on `tags::repo`). `LevelSource`
is one `TagSource` over two maps: the conversion's tags, and retail 05a for the
rest. Roots are `matg`, the keep list and every datum the written scenario and
BSPs name; `tags::repo::closure` follows references and `to_tag_set` lays the
tags out with a dense index (no empty slots). Scenario, BSPs and lightmaps are
the conversion's blocks: datum words renamed, raw blobs copied, BSP sections
made anew (`Transfer`), then the simulation table written for the new index.
Equal blocks are shared across tags as retail does, except `bitm` and `ugh!`
(`scratch::SELF_CONTAINED`). Three 05a words outside every schema field read
as pointers but are data (`fresh::DATA_WORDS`). Core: `h1convert::scratch`
(multiplayer uses it too).

A tag the extractor can't take whole fails the build.

So does a reference to a
tag no source holds: the error names the map, naming tag, field offsets and
missing tag. Tests: `a_reference_no_source_holds_fails_the_build_naming_the_field`,
`a_datum_the_new_set_lacks_is_an_error_naming_the_field`.

**3. No fallback.** A level that can't build fails with the reason
(`h1campaign::Error::Scratch`, naming the level and tags); over tag memory or
the campaign slot it fails as `Error::TagMemory` / `Error::FileSize`. Nothing
pruned is written. The grown globals keep the damage-table arrays the cyborg
scales replace (`h1objects::player_damage`) unreferenced;
`map::build::GrownTag::replaced` and `MapSource::add_replaced` account for
them. A from-scratch d40 is 258,213,376 bytes, under the native slot's
`0x20800000` (`map::writer::NATIVE_CAMPAIGN_FILE_LIMIT`; `game::campaign_cache`
grows the slots to it).

**Locale raw extents.** The retail base's ninth locale has zero rows and text
bytes (`matg +0x270`, `+0x274`) with nonzero offsets (`+0x278`, `+0x27c`); the
generic raw walk would size it at `0x464be00`, over the reader's 64 MiB limit
(`Unpinner::copy_raw`). Both fresh paths size the nine locale indices as
`count * 8` and blobs as the descriptor's byte count, as the loader at
`0x1a01e0` does ([localisation.md](../../../formats/tags/localization.md)).
Test: `matg_locales_use_descriptor_lengths_across_a_large_raw_gap`.

**Sizes.** Per-level numbers: [notes/campaign.md](../notes/campaign.md)
(`every_level_converts_fresh`). The tag memory bound is `0xc24000` (base alone
`0xaed000`); every level fits, b40 exactly. On every level: one index slot per
tag, no tag from `scenarios\solo\05a_deltaapproach\` or `scenarios\multi\`,
every script atom naming an object, sound, effect, damage effect or graph
resolves to a tag with data, and the scripts' reference block reads back
(`hs::Scenario::read`).

**Player starting profiles** (`h1campaign::profiles`). Halo 1's block `scnr
+0x348` (`0x68` each) becomes Halo 2's `+0xf8` (`0x44` each, V on 05a, 03a):
name, health and shield modifiers, each weapon as its converted tag with
rounds loaded and total, and grenade counts. `h1_starting_profiles_read`
checks all ten levels (a30's first: assault rifle 60/120, pistol 12/64).

**Keep list** (`KEEP`; multiplayer's is `fresh::MULTIPLAYER`): `matg`, `scnr`,
`ugh!`, `unic`, `mulg`, `stem`, `spas`, `vrtx`, `pmov`, `sncl`, `snmx` and every
tag under `shaders\` or `rasterizer\`. HUD, interface and AI globals, dialogue,
the player's character and sound classes are reached from `matg`. No scenario
palette is nulled.

**Sound gestalt cut** (`h1convert::compact`). A new gestalt is built from
nothing, each kept `snd!` in index order taking its entries across
(`h1_assets::sounds::merge::merge_sound`, with native promotion rules, timers
and rebuilt pitch ranges). Raw no kept chunk names is emptied; each kept sound
names the same entries, import names and chunk bytes as in the source
(`compact::map_entries`). A gestalt the cut can't read stays whole
(`ScratchReport::gestalt_whole`).

### Base: `05a_deltaapproach` for all ten (`h1campaign::base_for`)

Surveys `base_memory_and_vehicles`, `survey_bases`.

- It is the only campaign map with every vehicle template Halo 1 uses:
  warthog, ghost, scorpion, banshee, pelican, phantom (the dropship), wraith,
  `c_turret_ap`. 03b lacks `c_turret_ap`; 05b, 04a, 07b lack the warthog,
  ghost and scorpion.
- It has Halo 2's marine, elite, grunt, jackal, drone and Chief bipeds and the
  retail characters a30 uses. Hunter, flood and monitor are `characters` rows
  of the sandbox table.

**Tag memory.** The bound is `map::writer::max_metadata_size` (index, BSP
space, ordinary metadata). `Report` (`groups`, `appended`, `Error::TagMemory`)
accounts for it. Two things keep a50 and b40 inside:

1. The base scenario is relocated as a block tree
   (`tags::schema::Relocator::to_built_emptied`) with replaced fields emptied
   first (`scenario::replaced_fields`); only arrays other tags keep in its old
   range stay (`Relocator::pointed_into`, `0x32` bytes on 05a). The old range
   is a hole the new scenario fits in.
2. Built tags are placed largest first (`TagSet::largest_built_first`) so small
   ones don't split the hole and the sound gestalt's.

With b40's repeated firing positions shared ([ai.md](../ai/ai.md), "Spawning")
all ten fit. Each extra BSP adds only its lightmap `bitm` and scenario
elements; only the largest region must fit the base's BSP space (`0x394000`).
b40 with 13 BSPs, the hunter and Halo 1 textures reaches the bound exactly.
b40, a50 and c10 append their scenario; the rest grow nothing past the base.

### What each layer writes

| Layer | Written | Left out |
|---|---|---|
| Structure | Every Halo 1 BSP in order: into the base's slot of the same index, past the base's three into new `sbsp`/`ltmp` tags named as Halo 1's, via `h1convert::structure` (collision, render geometry, materials drawing Halo 1 textures on shader copies (`h1convert::textures`), lightmap as a new `bitm`, MOPP, audibility, sound clusters with Halo 1's background sound and environment ([multiplayer.md](../multiplayer/multiplayer.md), "Ambient sound")); pathfinding generated at `sbsp+0xc4` | |
| Sky | Halo 1's skies (`h1_assets::sky`), scaled to stay behind the level ([sky.md](../assets/sky.md), "The model scale"), every cluster on the first; materials name copies of the base's sky shaders with Halo 1's bitmaps and scale (sky.md, "The model's shaders"), else the base sky's shader, never NONE (`0x1bbf0` draws NONE, a null read in `0x16b90`) | |
| Scenario | The base `scnr` relocated, replaced fields emptied. One BSP descriptor per Halo 1 BSP (`FixupKind::Bsp`), so `switch_bsp`, zone and placement BSP indices keep Halo 1's meaning. Per-BSP root blocks (survey `per_bsp_scenario_blocks`): cluster data `+0x290` (per cluster background sound, sound environment, centroid, the BSP's checksum `sbsp+0x08`) and `+0x388`. BSP switch volumes `+0x130` from Halo 1's `scnr+0x39c` (8 bytes, survey `h1_bsp_switch_volumes`) on converted volumes | The base's switch volumes |
| Player | Starting locations on the base's first element. The cyborg is the campaign players' unit (`matg +0x138` elements 0 and 1, `h1convert::globals::set_player_unit`); health follows the map name (`game::health`) | |
| Objects | Every base placement removed. Weapons, equipment, vehicles, scenery, placed bipeds, devices from the level's palettes via `h1objects` (palettes keep Halo 1's order, null for a non-converting entry; [objects.md](../objects/objects.md)), IDs `0x4831xxxx`, origin BSP -1, source 1. Names are Halo 1's. Halo 1 "not placed automatically" (bit 0 of the `u16` at `+4`) becomes Halo 2 "not at start" (bit 0 of the `u32` at `+4`), so cast and props wait for scripts (a10: 67 of 107 bipeds, 51 of 56 vehicles, 92 of 274 scenery). Overshield and camo as native `eqip`, b30's falling box as a dynamic `bloc`, a10's Halo ring as `scen`; cryotube and chairs keep the stationary seats a10's scripts use; fighter-bomber and lifepods use their source vehicle types; the entry pod carries reentry fire on its `burn` marker ([objects-build.md](../objects/objects-build.md#native-pickups-and-scripted-props)). Machines, controls and light fixtures (as machines) carry power and position device groups and flags; a solid device gets a physics model, a body per moving node, so a closed door blocks; fixtures carry their lights on the original markers | |
| Trigger volumes | The base's parked (`h1convert::convert::PARKED`, name -1), then the level's | |
| Characters | Each character `h1campaign::ai`'s table names is a `characters` row; the build puts the `char` the actors become with the level (`level_made`) | Crew and Sentinels use the source level's units and graphs |
| AI | `h1campaign::ai`: squad groups, squads, zones, orders, character palette. A character with no row falls back to the marine (marine kinds) or the folder's first. Crew and Sentinel variants, firing positions, scripted spawns, migration targets ([ai.md](../ai/ai.md)) | |
| Scripts | `h1campaign::scripts`, `Missing::Stub`, the level's cutscene policy; `ai_place` with one argument; startup script `h1_initial_encounters` places load-time encounters. Hooks: object/unit/vehicle names, `short`, team, difficulty as `0xffff0000 \| index`; trigger volumes as the index; squads as the index, groups as `0x40000000 \| index`; string IDs interned; sounds as the converted tag's datum (V on 05a's and 03a's scripts). Cutscene flags, camera points, titles, device groups in Halo 1's order (`h1campaign::scripts::level`); seat table `+0x228` from seat labels (`scripts::seats`); navpoints `default`; looping sounds, effects, damage, graphs by tag name. Script-named squads keep their indices ([scripts.md](scripts.md), "Level data the scripts name") | Effects, damage effects, graphs, object definitions with no converted tag: `none` |
| Sounds | Every source looping sound, its tracks and details, and each referenced sound rebuilt in the level's gestalt; script sounds, attachments, BSP background palettes and environments resolve by tag; a30's entry pod plays its lifeboat track ([sounds.md](../assets/sounds.md#campaign-loops-and-cache-slots-built)) | End-to-end disc audit and playback |
| Text | The base's English table stays first; level string lists, HUD messages and object prompts added after (`h1_assets::text::scenario::LevelText::install` into `Locales::from_map(base)`, [text.md](text.md)) | |

**Empty object placements.** The XBE returns the null handle when a
placement's signed palette index is -1 (`0x90320..0x90332`) or the 0x30-byte
palette entry's tag datum at `+0xc` is null (`0x90376..0x90391`), bypassing
creation at `0x903d4`; callers `0x91231` (automatic loop), `0x9044d`
(scripted). The BSP placement pass checks the same at `0x90cc1..0x90cc5`,
`0x90cec..0x90cff` before `0x90de7`, recording the result at `0x90f11`.
Campaign and multiplayer objects honor both sentinels; other out-of-palette
indices are a conversion error naming the map and placement. Of 11,624 retail
placements, four scenery rows have index -1 (a10, a30, b40, c40).

### Cutscenes on all ten levels

The default policy is `Cutscenes::Play`. The compiler keeps Halo 1's skip
guards (including a deliberate skip) and a10 wakes its cryo tutorial; look
latches, controller layout and pitch come from the converted unit builtins.
`Options::cutscenes` can select shorter diagnostic paths.

Capacity: the fresh writer keeps the reachable base tags and resources;
generated AI and cinematic globals share identical scalar initializer nodes
(20 bytes saved each) with independent checkpointed cells; a full fresh
scripted conversion reports a capacity error rather than dropping content, and
fits b40 at `0x966000` of `0xc24000` ([notes](../notes/campaign.md)). Graphs
converted for an object are shared with scripts. d40 relies on the native
campaign cache expansion (slots 4 and 5, up to the 520 MiB header ceiling).

x50 and c40 actor movement runs through rebuilt command scripts; the disc
readback compares each cinematic's command-list targets in order with the
emitted `cs_run_command_script` calls (c10: ten by-unit commands including
Mendoza's and Johnson's looks; c40: twenty, including the Monitor's flight and
four sentinels).

What a cutscene needs (survey `cutscene_survey`, `tests/cutscenes.rs`):

| Need | How it is met |
|---|---|
| Custom animations | `custom_animation` (animation name cast to string ID). Other animation builtins found by table position ([scripts.md](scripts.md#builtins-named-by-position)): `scenery_animation_start` 184, `_at_frame` 188, `custom_animation_list` 205, `unit_custom_animation_at_frame` 206, `unit_is_playing_custom_animation` 207. Every named graph is in the level; `h1campaign::cutscenes::install_graphs` converts those no object brought (`h1_assets::models::graph_from_map`, under the Halo 1 name, so the `animation_graph` hook resolves by name); animation names resolve through `h1_assets::models::jmad::animation_names` (`ANIMATION_NAME` hooks carry `<graph>\|<animation>`). Cutscene characters keep their own Halo 1 model and graph. 9 graphs on a10, 2 to 9 elsewhere |
| Recorded animations | Halo 2's player at `0x1fb360` bounds the index by `scnr +0x110`; rows are `0x34` bytes (stream version `+0x20`, unit control version `+0x22`, duration `+0x24`, event-stream pointer `+0x30`). The writer reads Halo 1 rows at `scnr +0x36c` (stride `0x40`), builds rows from the `recorded_animation` definition, keeps script ordering, gives each stream a relocatable data reference, and includes the block without scripts and throughout the lean ladder |
| Control streams | 349 version-4 streams, unit control versions 0, 3, 4. The Xbox decoder loops (H1 `0x119910`, H2 `0x29f0c0`) agree on event types and delays; initial layouts differ and a flag event grows from two payload bytes to four. Reading the original encoding loses framing on 189 streams, so the encoder rebuilds initial state, translates flags and keeps each delay, control delta and end event. An unsupported stream fails conversion with its name; H1 control bits 2, 3, 14, 15 are unused and rejected |
| Timed state changes | All 73 keep their tick. Halo 2's type-2 handler (`0x29ec30`) sign-extends one byte, so a stream carries the target mode's low byte, expanded to its string ID by the playback adapter. Only recording-player calls (`0x1fb630`) carrying both single-weapon markers take this path; the adapter also resolves inventory generation and the other hand's slot (H1 slot -1 keeps the weapon: H1 `0x3b3d3`, H2 `0xc6e2b`) |
| Playback | Crouch, jump, throttle, facing, aim, triggers and reload go through the native unit control reader; held-facing and forced-alert overrides apply to a private copy of the tick; grenade and seat-exit use the Halo 2 unit actions (`0x14fe58`, `0x14fb55`); the decoder keeps state across ticks |
| Recording calls | Signature-checked translations pick the native play, play-and-delete, play-and-hover, kill and time builtins (138-142) and vehicle hover (621) ([scripts.md](scripts.md#builtins-named-by-position)) |
| Camera | `camera_set`, `camera_control`, `camera_time` direct; `camera_set_relative` 451, `camera_set_first_person` 456, `camera_set_dead` 457 (an object in Halo 2), `camera_set_animation` 452 (no level calls it) by position. Camera points are level data |
| Dialogue | `sound_impulse_start` direct. `sound_impulse_time` (493 calls; scripts wait `(= 0 (sound_impulse_time line))`) is `sound_impulse_language_time`: ticks left, 0 at the end ([scripts.md](scripts.md), "Renamed"). A constant length would never reach 0, so no length hook |
| Flags, fades, titles | `cinematic_start`/`stop`, `_show_letterbox`, `_set_title`, `fade_in`/`out`, `player_enable_input`, `player_camera_control`, `switch_bsp`, `object_teleport` direct; by position: `cinematic_set_title_delayed` 561, `object_set_facing` 106, `object_pvs_set_camera` 471, `show_hud` 625, `unit_open`/`unit_close` 194/195, `unit_set_emotion` 218, `unit_suspended` 249, `unit_enter_vehicle` 216 |

The [unit builtin mappings](../../../extensions/h1-runtime/script-builtins.md)
cover object beautification and PVS activation, emotion and animation modes,
seat labels, near clip, dynamic lights, BSP object spawn suppression and camera
shake, plus screen effects, model reflection tint, light-cache invalidation
and co-op tick authority.

**a10's opening (`x10`).** It calls `autumn_glory_1`, `autumn_glory_2` (space,
`a10_space`), `bridge` (BSP 1), then `hangar_1`, `hangar_2`, `cryo`
(`x10hangar`). Its fades, camera moves, letterbox, BSP switches and sounds are
Halo 2 builtins of the same name and parameter types, so durations stay ticks
(`cinematic_calls_keep_halo1_s_ticks`). The hangar toggles dynamic lights, the
space scene invalidates cached lighting, the bridge updates PVS, clip distance
and screen effect; extra cinematic ticks go through the native simulation
batch. `dialog_flavor_captain` sleeps between lines until woken (scripts.md,
"Sleeping forever").

Placed objects Halo 1 leaves to scripts are not created at load (a10's x10
crew in the space BSP, Keyes and the bridge crew, the hangar marines); the
cinematics create them.

**Proof.** Unit tests `skipped_cutscenes_take_halo1_s_skip_path`,
`an_animation_name_is_hooked_with_its_graph`; disc tests
`skipped_cutscenes_on_every_level`, `cutscenes_convert_and_read_back` (per
level: converts, reopens, `scnr +0x110` holds the recording rows in order with
re-encoded streams, every converted graph is a `jmad` under its name),
`every_level_s_scripts_run_on_the_retail_interpreter`,
`a30_converts_onto_its_base_and_reads_back` (placement flags against Halo 1's);
surveys `h1_placement_flags`, `h1_initial_encounters`.

### Waits on stubs

`waits_on_stubs` (h1campaign disc test) counts per level the `sleep_until` and
`if` conditions reading a stubbed builtin that nothing handles (excluding
`ai_status` and builtins whose zero is already done: `recording_time`,
`ai_going_to_vehicle`). Counts: [notes/campaign.md](../notes/campaign.md). What
is left sits in tutorials (a10 cryo, a30 night vision and joystick help) and two
branch conditions. Stubs read:

| Stub | Reads |
|---|---|
| `ai_status` | `ai_combat_status` on Halo 1's scale ([scripts.md](scripts.md), Step 2) |
| `ai_conversation_status` | live status from the generated dialogue worker |
| `ai_command_list_status` | done value 2 |
| `game_all_quiet` | retail threat query (587) |
| `ai_living_fraction` | `ai_strength` |
| `device_get_power` | unnamed builtin 255 (`IDENTIFIED`) |
| `player0_joystick_set_is_normal` | local look-stick layout (722) |
| `game_time` | current tick (888) |
| `game_safe_to_speak` | dialogue safety query (586) |
| `ai_going_to_vehicle` | `0` |
| `sound_impulse_time` | `sound_impulse_language_time` |
| `hud_get_timer_ticks` | native countdown's remaining ticks ([text.md](text.md)) |
| `ai_conversation_line` | current line, or 999 when inactive |

`ai_living_count`, `ai_strength`, `unit_get_health`, `volume_test_objects` and
`objects_can_see_object`/`_flag` translate directly.

The lean ladder (`h1campaign::Lean`) drops cutscene graphs (`CutsceneData`)
after the music and before the level data: a level over the campaign cache
file size is converted again with less music, then without background sounds,
then without graphs (Engine caps, "Music, ambience and the map file"). A fresh
build drops the base's unreachable tags, which gives b40's level data and
graphs their room.

### Engine caps and unchecked indices

- **Squads.** Retail arrays hold 335 squads and 100 groups. On levels over the
  cap the converter omits unreferenced squads in deferred-creation encounters
  that no placement call reaches; script-named migration targets keep their
  indices. The campaign allocator reserves 386 squad records and 100 groups;
  before `0x00200b30` populates them the runtime exposes the scenario's
  required count (335 minimum). The group array keeps its address across
  loads ([ai-control.md](../../../extensions/h1-runtime/ai-control.md)).
- **Flags, camera points, titles, device groups.** The engine indexes them
  unchecked (b40 faulted at `0x002a003f` in `object_teleport` on flag -1), so
  a call naming one that doesn't resolve is stubbed (scripts.md, "Indexed
  values"). `every_level_s_scripts_run_on_the_retail_interpreter` checks every
  reached atom against its converted block. Names resolve without case (b30
  and d40 lost 3 and 9 flags and a device group to case). The a30 disc test
  reads each chapter's English string from the final map
  ([scripts.md](scripts-levels.md#level-data-the-scripts-name)).
- **Units opened or closed.** `unit_open`/`unit_close` don't check for `none`
  (`0x00113eae` reads `+0x33e` through object header 0xffff), so a call naming
  an unplaced object is stubbed (scripts.md, "Units the engine does not check
  for none"). a10's `fast_setup` opens `cryotube_1`, so the cryotube is built
  from its definition ([tag-definitions.md](../../../formats/tags/tag-definitions.md),
  "Vehicles with no template"). `vehicle_new` (`0x000eeb80`) returns false
  when the definition's model (`hlmt`, object `+0x38`) has no physics model
  (`hlmt +0x20`, `cmp [edx+24h],-1` at `0x000eebcb`); `object_new`
  (`0x000b7b40`) then deletes the object and the name stays `none`. Every
  retail vehicle has one. A vehicle built from its definition (cryotube,
  chairs, fighterbomber, Halo ring), or templated with physics reaching past
  the converted nodes (fresh a10's `lifepod_atmosphere_entry`), gets Halo
  polyhedra built from Halo 1's collision (tag-definitions.md, "Physics models
  from Halo 1"). Every `unit_open`/`unit_close` runs inside `(if (> (list_count
  x) 0) ..)`. Tests: `a10_opens_and_closes_only_placed_units`,
  `a10_cryotubes_are_placed_and_built_from_their_definition`,
  `a10_scripted_vehicles_can_be_created`.
- **Music, ambience and the map file.** All 548 source loop definitions have
  explicit roots with local raw chunks. Native campaign slots 4 and 5 grow for
  installed Halo 1 maps up to 520 MiB; a level over reports its size
  ([sounds.md](../assets/sounds.md#campaign-loops-and-cache-slots-built)).

**Device change-colour relocation.** The holo control a30 borrows from b30
points `+0xb0` at the change-colour array at `obje +0xac`, covered for `ctrl`
and `mach` by the shared object definition. All ten levels' devices use the
same builder; a30 is checked for the holo control's palette reference and four
colour slots.

### Proof

The ignored disc tests in `crates/tools/h1campaign/tests/disc.rs` read both
discs: set `H1_ISO=disc/halo1.iso` and `H2_DISC=disc/halo2.iso`, run them with
`--ignored --nocapture` (`H1_LEVELS=a30,b40` narrows).

| Test | Checks |
|---|---|
| `every_campaign_level_converts` | all ten on their base: checksum, object sweep, every BSP (`check_bsps`: 69 BSPs, a10's 9, b40's 13) and BSP switch volumes (each on a converted volume between BSPs it has) |
| `every_level_s_scripts_run_on_the_retail_interpreter` | no unrunnable cast or builtin; every `switch_bsp` names a BSP the scenario has |
| `a30_converts_onto_its_base_and_reads_back` (`H1_LAYERS`) | reopens with `map::Map`: checksum, name, scenario path; every scenario tag reference names a tag of its group; one descriptor, cluster data and `+0x388` element per BSP; each BSP's regions don't overlap and its collision, audibility, sound clusters, pathfinding decode and validate; first start stands on a generated sector; sky is a `sky `; globals players 0 and 1 are the cyborg; every palette entry is a tag of its group; AI reads with `ScenarioAi::read`; startup `ai_place` calls take one argument; every sound resolves through the gestalt; `campaign.toml` lists a30 |
| object sweep (also `object_sweep_is_clean_on_the_retail_base`) | palette entries and AI characters resolve with data; each `hlmt` covers its render and physics model nodes; no root block retail always fills is empty |

Surveys: `tests/survey.rs`. Per-level counts: [notes/campaign.md](../notes/campaign.md).
The hunter is used on a50, b30, b40, c40, d20, d40; flood forms, carrier,
infection and monitor on c10, c20, c40, d20, d40.

## What's left

| Item | State | Where |
|---|---|---|
| Every level but a30 loading; a30 loading with relocated scenario, scenery, bipeds | unproven in game | disc tests only |
| The player as the cyborg with Halo 1 health | unproven | `h1objects`, `game::health` |
| AI spawning (startup script, one-argument `ai_place`), actors on generated pathfinding | unproven | `h1campaign::ai` |
| Scenery from the `scen` definition: draw at distance, lit, blocking via `coll` BSP physics | unproven | [tag-definitions.md](../../../formats/tags/tag-definitions.md) |
| Pelican, phantom-for-dropship, wraith, turret templates under Halo 1 models | unproven | `h1objects` |
| BSPs past the third reached by `switch_bsp` and Halo 1's switch volumes | unproven | `h1convert::structure` |
| Copied characters (hunter, flood, monitor), their sounds, lifepods flown by a30 recordings | unproven | `h1campaign::ai` |
| Placement tail (`+0x34` on): zeros except the head | unproven | `h1campaign::scenario` |
| Halo 2 decoders playing Halo 1 version-4 event streams; `custom_animation` binding a converted graph (node counts must match, E `0x001cb0d0`; [models-animation.md](../objects/models-animation.md), "Inheritance"); identified builtins' behaviour; dialogue sleeps lining up | unproven | cutscene disc tests |
| End-to-end sound disc audit and playback | pending | [sounds.md](../assets/sounds.md) |
| Waits left on stubs (tutorials, two branch conditions) | open | "Waits on stubs" |
| Scorpion/Ghost draw partly depends on view angle | being fixed (2026-12-05 play test) | [objects/](../objects/) |
| Ghost seat has no entry marker, so entry is the vehicle origin under Halo 2's 60 degree / 1.25 m limits (Halo 1 boards from the side) | open | [multiplayer-vehicles.md](../multiplayer/multiplayer-vehicles.md) |
| Island solve "LIFO block does not fit" | open | `crates/rewrites/sim-havok` |
| Weapons lie detached in the world while their unit is seated | open | [multiplayer-vehicles.md](../multiplayer/multiplayer-vehicles.md) |

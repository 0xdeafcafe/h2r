# 2026-12-15 E10 tag payload evidence

Supports [Campaign Evolved tags](../tags.md).

## 2026-12-15 · E10 scenario and structure BSPs

Repository baseline `5e6a1d763a`. Source data came from
`Meteorite/Content/Paks/pakchunk510-Windows.{utoc,ucas}`. The asset names
came from `h2 campaign-evolved list`, and `h2 campaign-evolved extract` extracted the
scenario and eleven BSP payloads by `.ubulk` package name.

A scratch walker followed the
embedded section lengths, resolved fields and types through their indexed
tables, then verified that each child-chunk walk ended at the declared
boundary. The [external class registry](https://github.com/camden-smallwood/definitions/tree/main/haloce_evolved)
provided the expected class versions and inline struct sizes.

| Sample | Payload bytes | `tadb` offset | Root inline bytes |
|---|---:|---:|---:|
| E10 scenario | 3,933,076 | `0x1237d` | 1,780 |
| BSP 9 Lift Room | 10,950,353 | `0xa96f` | 776 |

For an offset spot check, extract the scenario and BSP 9 siblings and
run `xxd -s 0x1237d -l 64` and `xxd -s 0xa96f -l 64` on them,
respectively. Both contain a root `lbgt` with count one. The scenario
root's first `tsgt` follows its inline bytes at `0x12a91`.

The `structure bsps` chunk contains eleven 96-byte records followed by
eleven `tsgt` chunks. The first element's `tsgt` at `0x12f58`
contains four `frgt` chunks, two empty and two holding the BSP and its
lighting reference.

The scenario's `*rts` body is 37,361 bytes and BSP 9's is 21,191
bytes. Their `x+zs` headers start at `0x92ad` and `0x5383`
respectively. The first two offsets in the scenario's `x+zs` body
point to the first two scenario type names in `*rts`.

The scenario's 123 option-list rows span all 668 offsets. BSP 9's 53
rows span all 317 offsets. The first list in each resolves to six
scenario types and two BSP flag labels respectively.

Each scenario BSP reference matches one extracted BSP asset by the last
path component, ignoring ASCII case and the asset suffix. The reference
order is 4, 8, 6, 11, 1, 7, 2, 9, 3, 5, 10.

The scenario's type byte is zero, which selects the first enum member,
solo. All 32 player start
positions fall inside at least one of the eleven scenario BSP bounds
boxes. The scenario has 5 zone sets, 162 trigger volumes and 878 object
names. Its ten `adgt` chunks hold 343,849 bytes in total.

Each BSP has one cluster, thirteen seam identifiers and three empty
pageable resource chunks. The instance counts in BSP order 1 through 11
are 1,852, 83, 1,768, 92, 468, 106, 332, 938, 378, 128 and 84. Several
instance positions extend outside their BSP's root world bounds.

The decoder's install test uses the same container and the two external
class definitions. Run it from the repository with both paths set.

```sh
CAMPAIGN_EVOLVED_PAKS=/path/to/Meteorite/Content/Paks CAMPAIGN_EVOLVED_DEFINITIONS=/path/to/haloce_evolved CARGO_INCREMENTAL=0 scripts/agent-build cargo xtask test -p campaign-evolved-tags
```

## 2026-12-15 · E10 and shared pool class coverage

Repository baseline `a2b9e09780`. The breadth test pairs `.uasset`
and `.ubulk` entries in both containers' `Tags/` trees, then selects the
smallest bulk by class suffix, breaking ties by package name.


Run the command above with `NEXTEST_SUCCESS_OUTPUT=final` to print the
`BREADTH` rows. The [external class registry](https://github.com/camden-smallwood/definitions/tree/main/haloce_evolved)
supplies definitions at runtime. The two containers have derived device
classes including control, machine and terminal, with no plain device asset.

In the table, **custom** is an unnamed zero-width custom metadata slot.
**Empty resource** preserves an eight-byte inline slot and a twelve-byte
empty child header. None means the sample has no raw fields.

| Pool | Class | Group | Version | Payload bytes | Exact boundary | Raw fields |
|---|---|---|---:|---:|---|---|
| 510 | `scenario` | `scnr` | 2 | 3933076 | yes | custom |
| 510 | `scenario_structure_bsp` | `sbsp` | 5 | 1198948 | yes | custom, api resource (empty resource), cache_file_resources (empty resource), tag_resources (empty resource) |
| 510 | `scenario_structure_lighting_info` | `stli` | 1 | 2984 | yes | None |
| 510 | `structure_design` | `sddt` | 1 | 12854 | yes | custom |
| 510 | `structure_seams` | `stse` | 1 | 19161 | yes | custom |
| 0 | `achievements` | `achi` | 1 | 10490 | yes | None |
| 0 | `ai_dialogue_globals` | `adlg` | 1 | 113843 | yes | custom |
| 0 | `ai_globals` | `aigl` | 1 | 59216 | yes | custom |
| 0 | `ai_mission_dialogue` | `mdlg` | 1 | 5382 | yes | None |
| 0 | `biped` | `bipd` | 3 | 37362 | yes | custom |
| 0 | `breakable_surface` | `bsdt` | 0 | 870 | yes | custom |
| 0 | `camera_fx_settings` | `cfxs` | 1 | 4029 | yes | custom |
| 0 | `camera_shake` | `csdt` | 1 | 2248 | yes | custom |
| 0 | `camera_track` | `trak` | 2 | 1005 | yes | None |
| 0 | `camo` | `cmoe` | 1 | 1298 | yes | custom |
| 0 | `character` | `char` | 1 | 37888 | yes | custom |
| 0 | `chud_animation_definition` | `chad` | 1 | 3656 | yes | custom |
| 0 | `chud_definition` | `chdt` | 1 | 27267 | yes | custom |
| 0 | `chud_globals_definition` | `chgd` | 1 | 131068 | yes | custom |
| 0 | `chud_widget_animation_data_template` | `wadt` | 1 | 1583 | yes | custom |
| 0 | `chud_widget_placement_data_template` | `wpdt` | 1 | 2313 | yes | None |
| 0 | `chud_widget_render_data_template` | `wrdt` | 1 | 3859 | yes | custom |
| 0 | `chud_widget_state_data_template` | `wsdt` | 1 | 10478 | yes | custom |
| 0 | `cinematic` | `cine` | 1 | 1536 | yes | custom |
| 0 | `cinematic_transition` | `citr` | 1 | 5239 | yes | custom |
| 0 | `collision_damage` | `cddf` | 1 | 1510 | yes | custom |
| 0 | `collision_model` | `coll` | 10 | 9573 | yes | None |
| 0 | `color_table` | `colo` | 1 | 704 | yes | None |
| 0 | `coop_spawning_globals_definition` | `coop` | 1 | 1841 | yes | custom |
| 0 | `crate` | `bloc` | 1 | 11112 | yes | custom |
| 0 | `creature` | `crea` | 1 | 19441 | yes | custom |
| 0 | `damage_effect` | `jpt!` | 6 | 4761 | yes | custom |
| 0 | `damage_response_definition` | `drdf` | 1 | 3075 | yes | None |
| 0 | `death_program_selector` | `bdpd` | 0 | 3308 | yes | custom |
| 0 | `device_control` | `ctrl` | 1 | 11329 | yes | custom |
| 0 | `device_machine` | `mach` | 1 | 11465 | yes | custom |
| 0 | `device_terminal` | `term` | 1 | 11318 | yes | custom |
| 0 | `dialogue` | `udlg` | 1 | 26208 | yes | None |
| 0 | `effect` | `effe` | 4 | 6243 | yes | None |
| 0 | `effect_globals` | `effg` | 1 | 5589 | yes | custom |
| 0 | `effect_scenery` | `efsc` | 1 | 9978 | yes | custom |
| 0 | `encounter_remix` | `remx` | 1 | 18336 | yes | custom |
| 0 | `equipment` | `eqip` | 2 | 31025 | yes | custom |
| 0 | `formation` | `form` | 1 | 1356 | yes | custom |
| 0 | `frame_event_list` | `frms` | 0 | 4627 | yes | custom |
| 0 | `game_engine_globals` | `gegl` | 1 | 141616 | yes | custom |
| 0 | `game_engine_settings_definition` | `wezr` | 1 | 41765 | yes | custom |
| 0 | `game_medal_globals` | `gmeg` | 1 | 12706 | yes | None |
| 0 | `game_performance_throttle` | `gptd` | 1 | 1165 | yes | None |
| 0 | `giant` | `gint` | 1 | 25653 | yes | custom |
| 0 | `globals` | `matg` | 3 | 1091877 | yes | custom |
| 0 | `grounded_friction` | `grfr` | 0 | 1130 | yes | custom |
| 0 | `havok_collision_filter` | `hcfd` | 1 | 3665 | yes | custom |
| 0 | `incident_global_properties_definition` | `igpd` | 1 | 8087 | yes | custom |
| 0 | `incident_globals_definition` | `ingd` | 1 | 7183 | yes | custom |
| 0 | `material_effects` | `foot` | 1 | 2932 | yes | None |
| 0 | `megalo_string_id_table` | `msit` | 1 | 2936 | yes | None |
| 0 | `megalogamengine_sounds` | `mgls` | 1 | 5753 | yes | None |
| 0 | `model` | `hlmt` | 1 | 20586 | yes | custom |
| 0 | `model_animation_graph` | `jmad` | 1 | 26757 | yes | custom |
| 0 | `multilingual_unicode_string_list` | `unic` | 2 | 3645 | yes | custom |
| 0 | `multiplayer_globals` | `mulg` | 1 | 17893 | yes | custom |
| 0 | `multiplayer_object_type_list` | `motl` | 1 | 5101 | yes | custom |
| 0 | `multiplayer_variant_settings_interface_definition` | `goof` | 1 | 14409 | yes | None |
| 0 | `performance_template` | `pfmc` | 1 | 5788 | yes | None |
| 0 | `physics_model` | `phmo` | 2 | 19283 | yes | None |
| 0 | `player_model_customization_globals` | `pmcg` | 1 | 40858 | yes | None |
| 0 | `projectile` | `proj` | 5 | 18325 | yes | custom |
| 0 | `rain_definition` | `rain` | 1 | 709 | yes | custom |
| 0 | `rumble` | `rmbl` | 1 | 1408 | yes | custom |
| 0 | `scenario_required_resource` | `sdzg` | 1 | 5740 | yes | None |
| 0 | `scenery` | `scen` | 1 | 10216 | yes | custom |
| 0 | `shader` | `rmsh` | 1 | 5400 | yes | constant buffer resource (empty resource) |
| 0 | `shield_impact` | `shit` | 1 | 3860 | yes | custom |
| 0 | `simulated_input` | `sidt` | 1 | 2244 | yes | custom |
| 0 | `simulation_globals` | `simg` | 0 | 2701 | yes | custom |
| 0 | `simulation_interpolation` | `siin` | 0 | 2455 | yes | custom |
| 0 | `skeleton_model` | `skel` | 1 | 2412 | yes | None |
| 0 | `skull_globals` | `skug` | 0 | 13946 | yes | custom |
| 0 | `sound` | `snd!` | 4 | 4572 | yes | custom |
| 0 | `sound_classes` | `sncl` | 1 | 4497 | yes | custom |
| 0 | `sound_combiner` | `scmb` | 0 | 879 | yes | None |
| 0 | `sound_dialogue_constants` | `spk!` | 1 | 713 | yes | custom |
| 0 | `sound_effect_collection` | `sfx+` | 1 | 7836 | yes | custom |
| 0 | `sound_global_propagation` | `sgp!` | 1 | 537 | yes | None |
| 0 | `sound_looping` | `lsnd` | 3 | 4773 | yes | None |
| 0 | `sound_mix` | `snmx` | 1 | 507 | yes | None |
| 0 | `sound_radio_settings` | `srad` | 1 | 1693 | yes | custom |
| 0 | `sound_scenery` | `ssce` | 1 | 10084 | yes | custom |
| 0 | `spring_acceleration` | `sadt` | 1 | 1642 | yes | custom |
| 0 | `squad_template` | `sqtm` | 1 | 2439 | yes | None |
| 0 | `style` | `styl` | 1 | 13333 | yes | custom |
| 0 | `survival_mode_globals` | `smdt` | 1 | 10343 | yes | None |
| 0 | `text_value_pair_definition` | `sily` | 1 | 53556 | yes | None |
| 0 | `user_interface_globals_definition` | `wgtz` | 3 | 1267 | yes | custom |
| 0 | `user_interface_shared_globals_definition` | `wigl` | 1 | 71958 | yes | custom |
| 0 | `vehicle` | `vehi` | 1 | 44948 | yes | custom |
| 0 | `water_physics_drag_properties` | `wpdp` | 1 | 1313 | yes | custom |
| 0 | `wave_template` | `wave` | 1 | 1731 | yes | custom |
| 0 | `weapon` | `weap` | 2 | 27599 | yes | custom |
| 0 | `weather_globals` | `wxcg` | 1 | 595 | yes | None |

## 2026-12-15 · Pageable resource and Unreal mesh bulk

Extract from `pakchunk0-Windows.utoc` the bulk
`Meteorite/Content/Tags/objects/vehicles/human/scorpion/scorpion-model_animation_graph.ubulk`
(1,772,636 bytes). At `0x14bd8` a bounded 196-byte hex view shows
the first `crgt` (1,261,720 body bytes), the 12-byte `tdgt` body at
`0x14be4 + 12`, and the `tsgt` at `0x14bfc`. Its only block starts
at `0x14c08` and contains five members. The first member's
`animation_data` child at `0x14e28` has 299,668 data bytes.


The resource row at index zero names `model_animation_tag_resource`
and selects struct 80 `model_animation_tag_resource_struct`.
All ten resources in that tag follow the same framing and end at their
declared boundaries. The remaining nine each contain one member.

Each of the eleven E10 BSP tags has three zero-body resource children.
BSP 9 has inline resource slots at `0xac5f`, `0xac7f` and `0xac87`,
with their children at `0x1a1657`, `0xa716b9` and `0xa716c5`.
In the level TOC, BSP 9's two chunks (entries 23 and 124) share package
ID `5773879cd6d35bcc` and have chunk types 1 and 2. Its UE export's
imported package names list seven shader tags.

In `pakchunk510-Windows.utoc`, extract
`Levels/Halo1/Solo/Extra/E10/E10/_Generated_/7EMHOIOC58NR7XS4NAU3W9TOV.umap`.
The imported package-name batch starts at `0x8730`. The name at
`0x913f` is
`/Game/Env/HS/Cov/BOA/DoubleGravLift/COV_BOA_Int_Ship_DoubleGravLift_Floor_w23i4_d17_h1i7_A/SM_COV_BOA_Int_Ship_DoubleGravLift_Floor_w23i4_d17_h1i7_A`.


Replace `/Game/` with `Meteorite/Content/` and append `.uasset`
to find TOC entry 95956 in `pakchunk0-Windows.utoc`. The sibling
`.ubulk` is entry 51934. Both use package ID `2798499d78b4a2e4`.


The bulk is 1,185,628 bytes and begins `4e 46 39 00 06 00 12 00`.
It has no Halo tag header. This path follows a map package import,
independent of the BSP's empty API resource field.

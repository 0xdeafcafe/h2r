# Halo 3 game variant settings, read from the disc

Supports [halo3-game-types.md](../halo3-game-types.md). Recorded 2026-12-06, on the tree that added `scripts/h3-gametype-settings.py` and the scripts of `content/halo3/rules/`.

Source and method: `maps/mainmenu.map` on `disc/halo3.iso` holds 141 `sily` tags under `multiplayer\game_variant_settings\`, one per editor setting, each with its option list. Reproduce with `python3 -I scripts/h3-gametype-settings.py disc/halo3.iso > settings.tsv` (add a path part to filter, `vip_`). "Default" is the option whose flag bit 0 is set; a setting with no such option shows `none marked` (the suicide and betrayal respawn penalties: the tag marks none). Option names are the string ids the tag names; the localised help text was not read. The retail game's per-type default variants are code in the XEX and were not traced: these defaults are the tags' own.

Layout read from the bytes (no `sily` definition is in `crates/games/h3-map` yet): `+0` setting number, `+4` title string id, `+8` help string id, `+0xc` option count, `+0x10` option block; an option is `0x14` bytes: `+0` flags (bit 0 default), `+4` value (i32), `+0xc` name string id, `+0x10` help string id. The `goof` tags beside them group the settings into pages.

### koth

| Setting tag | No. | Default | Options |
|---|---|---|---|
| `koth_teams` | 0 | disabled | disabled, enabled |
| `koth_score_to_win` | 333 | 50 | 1, 3, 5, 10, 15, 20, 25, 50, 75, 100, 150, 200, 250, 0 |
| `koth_team_scoring` | 334 | koth_team_scoring_default | scoring_sum, scoring_min, scoring_max, koth_team_scoring_default |
| `koth_moving_hill` | 335 | koth_moving_hill_none | koth_moving_hill_none, time_seconds_10, time_seconds_15, time_seconds_30, time_minutes_1, time_minutes_2, time_minutes_3, time_minutes_4, time_minutes_5 |
| `koth_moving_hill_order` | 336 | random | random, sequence |
| `koth_scoring_inside_hill` | 337 | 1 | -10 to 10 |
| `koth_scoring_outside_hill` | 338 | 0 | -10 to 10 |
| `koth_scoring_uncontested_hill` | 339 | 0 | -10 to 10 |
| `koth_scoring_kill` | 340 | 0 | -10 to 10 |

### oddball

| Setting tag | No. | Default | Options |
|---|---|---|---|
| `oddball_teams` | 0 | disabled | disabled, enabled |
| `oddball_auto_pickup` | 171 | disabled | disabled, enabled |
| `oddball_team_scoring` | 173 | scoring_sum | scoring_sum, scoring_min, scoring_max |
| `oddball_score_to_win` | 175 | 50 | 1, 3, 5, 10, 15, 20, 25, 50, 75, 100, 150, 200, 250, -1 |
| `oddball_scoring_carrying` | 176 | 1 | -10 to 10 |
| `oddball_scoring_kill` | 177 | 0 | -10 to 10 |
| `oddball_scoring_ball_kill` | 178 | 0 | -10 to 10 |
| `oddball_scoring_carrier_kill` | 179 | 0 | -10 to 10 |
| `oddball_ball_count` | 180 | 1 | 1 to 3 |
| `oddball_spawn_delay` | 181 | 3 | none, time_seconds_3, time_seconds_5, time_seconds_10, time_seconds_15, time_seconds_30 |
| `oddball_respawn_delay` | 182 | 30 | 5, 10, 15, 20, 25, 30, 45, 60, 90, 120 |

### slayer

| Setting tag | No. | Default | Options |
|---|---|---|---|
| `slayer_teams` | 0 | disabled | disabled, enabled |
| `slayer_team_scoring` | 135 | scoring_sum | scoring_sum, scoring_min, scoring_max |
| `slayer_score_to_win` | 136 | 15 | 1, 3, 5, 10, 15, 20, 25, 50, 75, 100, 150, 200, 250, -1 |
| `slayer_points_kill` | 137 | 1 | -10 to 10 |
| `slayer_points_assist` | 138 | 0 | -10 to 10 |
| `slayer_points_death` | 139 | 0 | -10 to 10 |
| `slayer_points_suicide` | 140 | -1 | -10 to 10 |
| `slayer_points_betrayal` | 141 | -1 | -10 to 10 |
| `slayer_points_leader` | 142 | 0 | -10 to 10 |
| `slayer_points_elimination` | 143 | 0 | -10 to 10 |
| `slayer_points_assassination` | 144 | 0 | -10 to 10 |
| `slayer_points_headshot` | 145 | 0 | -10 to 10 |
| `slayer_points_beatdown` | 146 | 0 | -10 to 10 |
| `slayer_points_sticky` | 147 | 0 | -10 to 10 |
| `slayer_points_splatter` | 148 | 0 | -10 to 10 |
| `slayer_points_spree` | 149 | 0 | -10 to 10 |

### global_options

| Setting tag | No. | Default | Options |
|---|---|---|---|
| `round_time_limit` | 2 | 0 | 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 12, 15, 20, 30, 45, 60, 0 |
| `round_limit` | 3 | 1 | 1 to 10 |

### respawn_options

| Setting tag | No. | Default | Options |
|---|---|---|---|
| `inherit_respawn_timer` | 5 | disabled | disabled, enabled |
| `respawn_on_kill` | 8 | disabled | disabled, enabled |
| `lives_per_round` | 9 | unlimited | 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10 |
| `respawn_time` | 11 | 5 | 3, 4, 5, 10, 15, 20, 25, 30, 45, 60, 90, 120, 180 |
| `suicide_penalty` | 12 | none marked | none, time_seconds_3, time_seconds_5, time_seconds_10, time_seconds_15, time_seconds_20, time_seconds_30, time_seconds_60, time_minutes_2, time_minutes_3 |
| `betrayal_penalty` | 13 | none marked | none, time_seconds_3, time_seconds_5, time_seconds_10, time_seconds_15, time_seconds_20, time_seconds_30, time_seconds_60, time_minutes_2, time_minutes_3 |
| `respawn_growth` | 14 | disabled | disabled, time_seconds_2, time_seconds_3, time_seconds_5, time_seconds_10, time_seconds_15 |
| `respawn_traits_duration` | 15 | 2 | none, time_seconds_1, time_seconds_2, time_seconds_3, time_seconds_4, time_seconds_5, time_seconds_10, time_seconds_15, time_seconds_30, time_seconds_60 |

### social_options

| Setting tag | No. | Default | Options |
|---|---|---|---|
| `team_changing` | 38 | allowed | not_allowed, allowed |
| `friendly_fire` | 39 | enabled | disabled, enabled |
| `betrayal_booting` | 40 | enabled | disabled, enabled |

### map_overrides

| Setting tag | No. | Default | Options |
|---|---|---|---|
| `grenades_on_map` | 44 | map_overrides_grenades_on_map_default | map_overrides_grenades_on_map_none, map_overrides_grenades_on_map_default |
| `indestructible_vehicles` | 45 | disabled | disabled, enabled |
| `traits_weapons_initial_primary_untemplated` | 52 | unchanged | unchanged, map_default, traits_weapons_assault_rifle, traits_weapons_battle_rifle, traits_weapons_brute_shot, traits_weapons_gravity_hammer, traits_weapons_magnum, traits_weapons_needler, traits_weapons_plasma_pistol, traits_weapons_rocket_launcher, traits_weapons_shotgun, traits_weapons_smg, traits_weapons_sniper_rifle, traits_weapons_laser, traits_weapons_sword, traits_weapons_random |
| `traits_weapons_initial_secondary_untemplated` | 53 | unchanged | unchanged, map_default, traits_weapons_assault_rifle, traits_weapons_battle_rifle, traits_weapons_brute_shot, traits_weapons_gravity_hammer, traits_weapons_magnum, traits_weapons_needler, traits_weapons_plasma_pistol, traits_weapons_rocket_launcher, traits_weapons_shotgun, traits_weapons_smg, traits_weapons_sniper_rifle, traits_weapons_laser, traits_weapons_sword, traits_weapons_random, none |
| `weapon_set` | 67 | map_default | map_default, map_overrides_weapon_set_assault_rifles, map_overrides_weapon_set_duals, map_overrides_weapon_set_hammers, map_overrides_weapon_set_lasers, map_overrides_weapon_set_rockets, map_overrides_weapon_set_shotguns, map_overrides_weapon_set_sniper_rifles, map_overrides_weapon_set_swords, map_overrides_weapon_set_random, map_overrides_weapon_set_no_power_weapons, map_overrides_weapon_set_no_snipers, map_overrides_weapon_set_none |
| `vehicle_set` | 68 | map_default | map_default, map_overrides_vehicle_set_all, map_overrides_vehicle_set_no_flying, map_overrides_vehicle_set_no_tanks, map_overrides_vehicle_set_no_light_ground, map_overrides_vehicle_set_only_flying, map_overrides_vehicle_set_only_tanks, map_overrides_vehicle_set_light_ground, map_overrides_vehicle_set_only_mongoose, map_overrides_vehicle_set_none |
| `map_overrides_powerup_traits_yellow_duration` | 134 | 15 | none, time_seconds_3, time_seconds_4, time_seconds_5, time_seconds_10, time_seconds_15, time_seconds_30, time_seconds_60, time_seconds_90 |

### ctf

| Setting tag | No. | Default | Options |
|---|---|---|---|
| `ctf_touch_return` | 204 | disabled | disabled, time_instant, time_seconds_3, time_seconds_5, time_seconds_10, time_seconds_15, time_seconds_30 |
| `ctf_flag_at_home` | 205 | disabled | disabled, enabled |
| `ctf_one_flag` | 209 | ctf_mode_multiflag | ctf_mode_multiflag, ctf_mode_one_flag |
| `ctf_score_to_win` | 211 | 15 | 1, 3, 5, 10, 15, 20, 25, 50, 0 |
| `ctf_sudden_death` | 212 | -1 | disabled, time_seconds_15, time_seconds_30, time_seconds_45, time_minutes_1, time_minutes_2, time_no_limit |
| `ctf_idle_return` | 213 | 30 | disabled, time_seconds_5, time_seconds_10, time_seconds_15, time_seconds_30, time_minutes_1, time_minutes_2 |

### infection

| Setting tag | No. | Default | Options |
|---|---|---|---|
| `infection_next_zombie` | 239 | infection_next_zombie_winner | infection_next_zombie_winner, infection_next_zombie_chump, infection_next_zombie_unchanged, infection_next_zombie_random |
| `infection_inital_count` | 240 | 0 | 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16 |
| `infection_scoring_kill` | 242 | 1 | -10 to 10 |
| `infection_scoring_infection` | 243 | 1 | -10 to 10 |
| `infection_scoring_suicide` | 245 | -1 | -10 to 10 |
| `infection_scoring_betrayal` | 246 | -1 | -10 to 10 |
| `infection_scoring_last_man` | 247 | 0 | -10 to 10 |

### territories

| Setting tag | No. | Default | Options |
|---|---|---|---|
| `territories_capture_time` | 362 | 30 | 0, 3, 5, 10, 15, 20, 30, 45, 60, 120 |
| `territories_one_sided` | 363 | disabled | disabled, enabled |
| `territories_lock_after_capture` | 364 | enabled | disabled, enabled |
| `territories_sudden_death` | 365 | -1 | disabled, time_seconds_15, time_seconds_30, time_seconds_45, time_minutes_1, time_minutes_2, time_no_limit |
| `territories_respawn_on_capture` | 366 | disabled | disabled, territories_respawn_on_capture_ally, territories_respawn_on_capture_enemy, territories_respawn_on_capture_all |

### vip

| Setting tag | No. | Default | Options |
|---|---|---|---|
| `vip_score_to_win` | 409 | 10 | 1, 3, 5, 10, 15, 20, 25, 50 |
| `vip_single_vip` | 410 | vip_single_vip_disabled | vip_single_vip_disabled, vip_single_vip_enabled |
| `vip_zones_count` | 411 | disabled | disabled, enabled |
| `vip_round_end_on_death` | 412 | disabled | disabled, enabled |
| `vip_scoring_kill` | 413 | 0 | -10 to 10 |
| `vip_scoring_takedown` | 414 | 1 | -10 to 10 |
| `vip_scoring_vip_kill` | 415 | 0 | -10 to 10 |
| `vip_scoring_death` | 416 | 0 | -10 to 10 |
| `vip_scoring_arrival` | 417 | 1 | -10 to 10 |
| `vip_scoring_suicide` | 418 | 0 | -10 to 10 |
| `vip_scoring_vip_betrayal` | 419 | -1 | -10 to 10 |
| `vip_scoring_betrayal` | 420 | 0 | -10 to 10 |
| `vip_selection` | 421 | vip_selection_unchanged | vip_selection_random, vip_selection_next_kill, vip_selection_unchanged |
| `vip_zones_movement` | 422 | vip_zones_movement_none | vip_zones_movement_none, time_seconds_10, time_seconds_15, time_seconds_30, time_minutes_1, time_minutes_2, time_minutes_3, time_minutes_4, time_minutes_5, vip_zones_movement_on_arrival, vip_zones_movement_on_switch |
| `vip_zones_order` | 423 | random | random, sequence |
| `vip_traits_influence_radius` | 424 | disabled | disabled, range_10m, range_15m, range_25m, range_30m, range_40m, range_50m |

### juggernaut

| Setting tag | No. | Default | Options |
|---|---|---|---|
| `juggernaut_score_to_win` | 488 | 10 | 1, 3, 5, 10, 15, 20, 25, 50, 75, 100, 150, 200, 250, 0 |
| `juggernaut_scoring_kill` | 489 | 0 | -10 to 10 |
| `juggernaut_scoring_jugg_kill` | 490 | 1 | -10 to 10 |
| `juggernaut_scoring_kill_as_jugg` | 491 | 1 | -10 to 10 |
| `juggernaut_scoring_arrival` | 492 | 0 | -10 to 10 |
| `juggernaut_scoring_suicide` | 493 | -1 | -10 to 10 |
| `juggernaut_scoring_betrayal` | 494 | -1 | -10 to 10 |
| `juggernaut_selection_initial` | 495 | juggernaut_selection_initial_random | juggernaut_selection_initial_random, juggernaut_selection_initial_first_kill, juggernaut_selection_initial_first_death |
| `juggernaut_selection_next` | 496 | juggernaut_selection_next_killer | juggernaut_selection_next_killer, juggernaut_selection_next_killed_by, juggernaut_selection_next_unchanged, juggernaut_selection_next_random |
| `juggernaut_allied_against` | 497 | enabled | disabled, enabled |
| `juggernaut_next_delay` | 498 | 3 | juggernaut_next_delay_none, time_seconds_3, time_seconds_4, time_seconds_5, time_seconds_10 |
| `juggernaut_zones_enabled` | 499 | disabled | disabled, enabled |
| `juggernaut_zones_movement` | 500 | juggernaut_zones_movement_none | juggernaut_zones_movement_none, time_seconds_10, time_seconds_15, time_seconds_30, time_minutes_1, time_minutes_2, time_minutes_3, time_minutes_4, time_minutes_5, juggernaut_zones_movement_on_arrival, juggernaut_zones_movement_on_switch |
| `juggernaut_zones_order` | 501 | random | random, sequence |
| `juggernaut_respawn` | 502 | enabled | disabled, enabled |

### assault

| Setting tag | No. | Default | Options |
|---|---|---|---|
| `assault_arming_time` | 545 | 0 | 0, 3, 5, 10, 15, 30 |
| `assault_disarm_time` | 546 | 5 | 3, 5, 10, 15, 30 |
| `assault_fuse_time` | 547 | 15 | 0, 3, 5, 10, 15, 30 |
| `assault_reset_time` | 548 | 60 | 3, 5, 10, 15, 30, 60 |
| `assault_mode` | 571 | assault_mode_multi | assault_mode_multi, assault_mode_single, assault_mode_neutral |
| `assault_reset_on_disarm` | 572 | enabled | disabled, enabled |
| `assault_score_to_win` | 574 | 15 | 1, 3, 5, 10, 15, 20, 25, 50, 0 |
| `assault_sudden_death` | 575 | -1 | disabled, time_seconds_15, time_seconds_30, time_seconds_45, time_minutes_1, time_minutes_2, time_no_limit |

### sandbox

| Setting tag | No. | Default | Options |
|---|---|---|---|
| `sandbox_enter_edit_mode` | 577 | sandbox_enter_edit_mode_all | sandbox_enter_edit_mode_all, sandbox_enter_edit_mode_leader |
| `editor_traits_shields_damage_resistance` | 579 | unchanged | unchanged, percent_10, percent_50, percent_90, traits_health_damage_resistance_normal, percent_110, percent_150, percent_200, percent_300, percent_500, percent_1000, percent_2000, traits_health_damage_resistance_invulnerable |
| `editor_traits_shields_multiplier` | 580 | unchanged | unchanged, traits_health_shields_0x, traits_health_shields_1x, traits_health_shields_2x, traits_health_shields_3x, traits_health_shields_4x |
| `editor_traits_shields_recharge_rate` | 581 | unchanged | unchanged, traits_health_shield_recharge_decay_25, traits_health_shield_recharge_decay_10, traits_health_shield_recharge_decay_5, traits_health_shield_recharge_0, traits_health_shield_recharge_50, traits_health_shield_recharge_90, traits_health_shield_recharge_100, traits_health_shield_recharge_110, traits_health_shield_recharge_200 |
| `editor_traits_sensors_motion_tracker` | 594 | unchanged | unchanged, traits_sensors_motion_off, traits_sensors_motion_friends, traits_sensors_motion_normal, traits_sensors_motion_all |
| `editor_traits_sensors_motion_tracker_range` | 595 | 3 | unchanged, range_10m, range_25m, range_75m, range_150m |
| `editor_traits_appearance_waypoints` | 596 | unchanged | unchanged, traits_appearance_waypoints_none, traits_appearance_waypoints_allies, traits_appearance_waypoints_all |
| `editor_traits_appearance_active_camo` | 597 | unchanged | unchanged, traits_appearance_active_camo_off, traits_appearance_active_camo_poor, traits_appearance_active_camo_good |

### player_traits_template

| Setting tag | No. | Default | Options |
|---|---|---|---|
| `traits_shields_damage_resistance` | 600 | unchanged | unchanged, percent_10, percent_50, percent_90, traits_health_damage_resistance_normal, percent_110, percent_150, percent_200, percent_300, percent_500, percent_1000, percent_2000, traits_health_damage_resistance_invulnerable |
| `traits_shields_multiplier` | 601 | unchanged | unchanged, traits_health_shields_0x, traits_health_shields_1x, traits_health_shields_2x, traits_health_shields_3x, traits_health_shields_4x |
| `traits_shields_recharge_rate` | 602 | unchanged | unchanged, traits_health_shield_recharge_decay_25, traits_health_shield_recharge_decay_10, traits_health_shield_recharge_decay_5, traits_health_shield_recharge_0, traits_health_shield_recharge_50, traits_health_shield_recharge_90, traits_health_shield_recharge_100, traits_health_shield_recharge_110, traits_health_shield_recharge_200 |
| `traits_shields_headshot_immunity` | 603 | unchanged | unchanged, enabled, disabled |
| `traits_shields_vampirism` | 604 | unchanged | unchanged, disabled, traits_health_vampirism_10, traits_health_vampirism_25, traits_health_vampirism_50, traits_health_vampirism_100 |
| `traits_weapons_damage_modifier` | 605 | unchanged | unchanged, percent_0, percent_25, percent_50, percent_75, percent_90, percent_100, percent_110, percent_125, percent_150, percent_200, percent_300, traits_weapons_damage_modifier_fatal |
| `traits_weapons_initial_primary` | 606 | unchanged | unchanged, map_default, traits_weapons_assault_rifle, traits_weapons_battle_rifle, traits_weapons_brute_shot, traits_weapons_gravity_hammer, traits_weapons_magnum, traits_weapons_needler, traits_weapons_plasma_pistol, traits_weapons_rocket_launcher, traits_weapons_shotgun, traits_weapons_smg, traits_weapons_sniper_rifle, traits_weapons_laser, traits_weapons_sword, traits_weapons_random |
| `traits_weapons_initial_secondary` | 607 | unchanged | unchanged, map_default, traits_weapons_assault_rifle, traits_weapons_battle_rifle, traits_weapons_brute_shot, traits_weapons_gravity_hammer, traits_weapons_magnum, traits_weapons_needler, traits_weapons_plasma_pistol, traits_weapons_rocket_launcher, traits_weapons_shotgun, traits_weapons_smg, traits_weapons_sniper_rifle, traits_weapons_laser, traits_weapons_sword, traits_weapons_random, none |
| `traits_weapons_initial_grenade_count` | 608 | unchanged | unchanged, map_default, none |
| `traits_weapons_recharging_grenades` | 609 | unchanged | unchanged, disabled, enabled |
| `traits_weapons_infinite_ammo` | 610 | unchanged | unchanged, disabled, enabled |
| `traits_weapons_pickup` | 611 | unchanged | unchanged, enabled, disabled |
| `traits_movement_walking_speed` | 612 | unchanged | unchanged, percent_25, percent_50, percent_75, percent_90, percent_100, percent_110, percent_125, percent_150, percent_200, percent_300 |
| `traits_movement_personal_gravity` | 613 | unchanged | unchanged, percent_50, percent_75, percent_100, percent_150, percent_200 |
| `traits_movement_vehicle_useage` | 614 | unchanged | unchanged, traits_movement_vehicle_use_none, traits_movement_vehicle_use_passenger, traits_movement_vehicle_use_full |
| `traits_sensors_motion_tracker` | 615 | unchanged | unchanged, traits_sensors_motion_off, traits_sensors_motion_friends, traits_sensors_motion_normal, traits_sensors_motion_all |
| `traits_sensors_motion_tracker_range` | 616 | 3 | unchanged, range_10m, range_25m, range_75m, range_150m |
| `traits_appearance_waypoints` | 617 | unchanged | unchanged, traits_appearance_waypoints_none, traits_appearance_waypoints_allies, traits_appearance_waypoints_all |
| `traits_appearance_active_camo` | 618 | unchanged | unchanged, traits_appearance_active_camo_off, traits_appearance_active_camo_poor, traits_appearance_active_camo_good |
| `traits_appearance_forced_change_colors` | 620 | unchanged | unchanged, traits_appearance_forced_change_color_off, traits_appearance_forced_change_color0, traits_appearance_forced_change_color1, traits_appearance_forced_change_color2, traits_appearance_forced_change_color3, traits_appearance_forced_change_color4, traits_appearance_forced_change_color5, traits_appearance_forced_change_color6, traits_appearance_forced_change_color7, traits_appearance_forced_change_color8, traits_appearance_forced_change_color9, traits_appearance_forced_change_color10 |

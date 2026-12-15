# 2026-12-15 E10 scenario preview evidence

Supports [Campaign Evolved import](../import.md).

Repository commit `95442b14e0`. Import `pakchunk510-Windows.utoc` from the
Campaign Evolved Paks folder into an isolated copy of the extracted Halo 2
store with Halo 1 objects installed. Supply the Campaign Evolved definitions
directory.

```sh
h2 import evolved e10 --container "$EVOLVED_UTOC" --definitions "$EVOLVED_DEFINITIONS" --data "$H2_DATA"
```

The published campaign entry selected a scenario variant with 11 diagnostic
floor BSPs, 22 render triangles, and 11 collision surfaces. The scenario has
32 starts, 161 box volumes, and one immediate kill trigger at source volume
98.

Sector volume 70 is omitted. Five zone sets and eight zone-set switches
are omitted. The start positions and yaw are preserved, with insertion and
player-slot semantics omitted for 31 records.

The source has eight insertion points, 526 scripts, 44,235 script-string
bytes, one scripting data row, one mission-dialogue row, four cinematics,
and 191 squads.

## Object placements

| Source class | Matched | Omitted |
|---|---:|---:|
| bipeds | 5 | 0 |
| controls | 0 | 7 |
| crates | 0 | 436 |
| effect scenery | 0 | 8 |
| equipment | 145 | 0 |
| machines | 0 | 81 |
| scenery | 0 | 56 |
| sound scenery | 0 | 2 |
| terminals | 0 | 1 |
| vehicles | 10 | 0 |
| weapons | 58 | 69 |
| Total  | 218 | 660 |

## Unresolved source paths

| Class | Placements | Source tag path |
|---|---:|---|
| controls | 7 | `objects\levels\shared\device_controls\switches\cov_banana_switch_no_panel` |
| crates | 1 | `objects\levels\halo1\solo\e10\glr_gravlift_up\glr_gravlift_up` |
| crates | 1 | `objects\levels\halo1\solo\e10\gravity_lift_a\e10_gravity_lift_a` |
| crates | 1 | `objects\levels\halo1\solo\e10\gravity_lift_down_d\e10_gravity_lift_down_d` |
| crates | 1 | `objects\levels\halo1\solo\e10\gravity_lift_e\e10_gravity_lift_e` |
| crates | 1 | `objects\levels\halo1\solo\e10\gravity_lift_f\e10_gravity_lift_f` |
| crates | 2 | `objects\levels\halo1\solo\e10\gravty_bridge\e10_gravity_bridge` |
| crates | 7 | `objects\levels\halo1\solo\e10\training_dummy\training_dummy` |
| crates | 80 | `objects\props\covenant\cov_crate_small_a\cov_crate_small_a` |
| crates | 65 | `objects\props\covenant\cov_crate_small_a\cov_crate_small_a_sac` |
| crates | 7 | `objects\props\covenant\cov_crate_small_door_a\cov_crate_small_door_a` |
| crates | 7 | `objects\props\covenant\cov_crate_small_door_a\cov_crate_small_door_a_sac` |
| crates | 12 | `objects\props\covenant\cov_crate_small_door_b\cov_crate_small_door_b` |
| crates | 6 | `objects\props\covenant\cov_crate_small_door_b\cov_crate_small_door_b_sac` |
| crates | 29 | `objects\props\covenant\cov_crate_small_no_door_a\cov_crate_small_no_door_a` |
| crates | 27 | `objects\props\covenant\cov_crate_small_no_door_a\cov_crate_small_no_door_a_sac` |
| crates | 1 | `objects\props\covenant\crate_comm_a\crate_comm_a` |
| crates | 6 | `objects\props\covenant\crate_comm_b\crate_comm_b` |
| crates | 42 | `objects\props\covenant\crate_comm_c\crate_comm_c` |
| crates | 3 | `objects\props\covenant\crate_comm_c\crate_comm_c_sac` |
| crates | 8 | `objects\props\covenant\crate_small\crate_small` |
| crates | 1 | `objects\props\covenant\crate_small\crate_small_sac` |
| crates | 82 | `objects\props\covenant\crate_space_a\crate_space_a` |
| crates | 41 | `objects\props\covenant\crate_space_a\crate_space_a_sac` |
| crates | 3 | `objects\props\unsc\unsc_gen_prop_crate_e\unsc_gen_prop_crate_e` |
| crates | 1 | `objects\props\unsc\unsc_gen_prop_crate_f\unsc_gen_prop_crate_f` |
| crates | 1 | `objects\props\unsc\unsc_gen_prop_crate_g\unsc_gen_prop_crate_g` |
| effect scenery | 8 | `fx\fx_library\ambient\fire\fire_large\no_fire_large` |
| machines | 44 | `objects\levels\halo1\solo\a50\cov_corridor_door_a\cov_corridor_door_a` |
| machines | 21 | `objects\levels\halo1\solo\a50\cov_corridor_door_a\cov_san_corridor_door_a` |
| machines | 2 | `objects\levels\halo1\solo\a50\cov_prison_door\cov_prison_door` |
| machines | 2 | `objects\levels\halo1\solo\e10\johnson_window\cov_johnson_window` |
| machines | 2 | `objects\levels\shared\doors\cov_door_a\cov_door_a` |
| machines | 10 | `objects\levels\shared\vignettes\vignette_shared` |
| scenery | 53 | `objects\props\covenant\cov_portable_shield\cov_portable_shield` |
| scenery | 1 | `objects\props\unsc\unsc_hacking_device\unsc_hacking_device` |
| scenery | 2 | `objects\vehicles\covenant\tuning_fork\tuning_fork` |
| sound scenery | 2 | `sound\vignettes\vignette_sfx` |
| terminals | 1 | `objects\levels\halo1\solo\b30\terminal\unsc_terminal` |
| weapons | 3 | `objects\weapons\multiplayer\skull\skull` |
| weapons | 9 | `objects\weapons\rifle\assault_rifle\smg` |
| weapons | 13 | `objects\weapons\rifle\battle_rifle\battle_rifle` |
| weapons | 7 | `objects\weapons\rifle\beam_rifle\beam_rifle` |
| weapons | 16 | `objects\weapons\rifle\needle_rifle\needle_rifle` |
| weapons | 4 | `objects\weapons\rifle\plasma_rifle_red\plasma_rifle_red` |
| weapons | 7 | `objects\weapons\rifle\spike_rifle\spike_rifle` |
| weapons | 10 | `objects\weapons\support_high\flak_cannon\flak_cannon` |

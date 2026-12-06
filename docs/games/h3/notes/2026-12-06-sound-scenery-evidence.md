# Sound scenery evidence

Evidence for [sound.md](../sound.md), "Sound scenery" and "Clusters". Nothing here states what the code does; the design page does.

## 2026-12-06

Method: reads of `riverworld.map` and `guardian.map` on the owner's `halo3.iso` and of every retail Halo 2 map on the owner's `halo2.iso`, by script; Halo 3's `default.xex` (Ghidra project `h3`) and Halo 2's `default.xbe` (Ghidra knowledge project) read by hand. At `87654d8475`. Reproduce the Valhalla counts: `cargo xtask test --disc -p h3-convert` (`sound_scenery::tests::disc_valhalla_s_sound_scenery_each_attach_their_looping_sound`).

### Valhalla's sound scenery

| | |
|---|---|
| Placements | 77 on 12 `ssce`: `water_creek` 27, `water_brook` 19, `water_against_surface` 14, `inside_waterfall` 5, `rapids` 3, `generator_flood` 2, `flood_lamp` 2, `waterfall_far`, `open_breeze`, `backward_eagle` and two more 1 each |
| `ssce` | each `0x108` bytes, object type 9, no model, one attachment: the `lsnd` of its own path; cone bounds π, π |
| Overrides | e.g. creek 6 to 12, `waterfall_far` 50 to 120, `open_breeze` 67 to 77 |
| Looping sounds | track gains -20 to -5 dB; three carry flag `0x40` (fake spatialization with distance); `backward_eagle` has a detail sound (period 8 to 15 s, gain -8 dB) |
| Guardian | no sound scenery |

### Halo 3

| Fact | Label | Source |
|---|---|---|
| `ssce` = `scen`'s object header (`+0x00`..`+0xf7`), `distance_bounds` `+0xf8`, `cone_angle_bounds` `+0x100` | V | all 12 Valhalla tags |
| The placement callback copies placement `+0x54`..`+0x6c` into the object (`+0x160`..`+0x178`) | E | `0x82577950` |
| For type 9: min = object `+0x168` if above 0, else tag `+0xf8`; max likewise from `+0x16c` / `+0xfc`; max at least min; radius = scale × max | E | `0x8231e8c0` |
| A `snd!` playback distance of 0 takes its sound class's | S | Valhalla's `snd!`; the class block (`0x98` each, distances at `+0x3c`) |
| How the loop is attenuated between the bounds; the cone | not traced | |

### Halo 2

| Fact | Label | Source |
|---|---|---|
| Sound scenery descriptor: body `0x148`, placements `+0xd8` (`0x50`), palette `+0xe0`; placement callback `0x207bc0` copies placement `+0x34`..`+0x4f` into the object at `+0x12c` | E | `0x004680b8`, `0x00207bc0`, `0x00108b10` |
| Placement `+0x34` volume type (0 sphere, 1 vertical cylinder), `+0x38` height, `+0x3c`/`+0x40` min/max distance (used above 0), `+0x44`/`+0x48` cone angles in radians (above 0), `+0x4c` outer cone gain in dB (below 0) | E | `0x0018cbc0`, `0x00188790`, `0x002195f0` |
| A cylinder: listener height above the base must be within [0, height], else silent; then the horizontal distance | E | `0x00127e20` |
| Without an override: the loop's audibility from `lsnd` `+0xc`/`+0x10`; each track sound's from its class or playback | E | `0x0021a250`, `0x00127d00`, `0x00124fc0`, `0x00125010` |
| An attached `lsnd` starts as a loop on the object; no marker or model needed; it runs while the primary scale function is non-zero (retail's are all none) | E | `0x000bed0e` → `0x00188f90`; `0x0018a7b0` |
| Retail `ssce` (all 148): null model, one `lsnd` attachment, no marker, change colour 0, no scales; `+0xbc`/`+0xc0` equal the `lsnd`'s distances, `+0xc4`/`+0xc8` π, π; no run-time reader found | V; E (none found) | all retail maps |
| Retail placements (756): source 1, editor folder -1; 10 cylinders | V | all retail maps |
| Cluster ambience reads the active `sbsp`'s palettes (`+0xd4`, `+0xdc`) and cluster `+0x72`, `+0x74`; `scnr +0x250`, `+0x258`, `+0x290` mirror them and are not read | E; V | `0x0018d730`, `0x0018dc90`, `0x0018bb80`; Coagulation, Zanzibar, Old Mombasa |
| Background `+0x58` is a fade time: step = frame time / value; under `1e-4` → 2 s | E | `0x0018ae80` |
| Background `+0x28` is a second `lsnd`, started as its own loop at 0 dB while the listener is in a cluster of the entry | E; V | `0x0018ae80`; Old Mombasa's `ocean_loop` entry names `monopoint_seagulls` |
| A neighbour's background counts within its cutoff (`+0x44`) of the portal, weight `3t² − 2t³` | E | `0x0018d730`, `0x0018ae80` |

# Sound evidence

Evidence and measurements for [sound.md](../sound.md). Nothing here states what the code does; the design page does.

## 2026-12-05

Method: reads of `guardian.map` on the owner's `halo3.iso`, by script and by the disc-tier tests. Reproduce: `cargo xtask test --disc -p h3-map -p h3-assets -p h3-convert` (the rows that name a `disc_*` test), or the script named in the row.

### Guardian's sounds

| Sound | Channels | Permutations | Source samples (all permutations) | Longest |
|---|---|---|---|---|
| `gaurdian\front_speakers\loop`, `rear_speakers\loop` | stereo, 44.1 kHz | 6 each | 1,526,912 (34.6 s) | 7,862 ms |
| `gaurdian_half_inside\front_speakers\loop`, `rear_speakers\loop` | stereo, 44.1 kHz | 4 each | 975,360 (22.1 s) | 9,949 ms |
| `gaurdian_quad_details` | four channels (stored stereo) | 17 | | 11,721 ms |
| `howl_details`, `gaurdian_birds`, `buggers_in_the_distance` | mono | 9, 18, 6 | | |
| `frog_stereo_huge` | stereo | 6 | | 11,486 ms |

At 72 bytes per stereo 64-frame block, a loop sound stores about 1.7 MB (`gaurdian`) and 1.1 MB (`gaurdian_half_inside`) of ADPCM. Both looping sounds have tracks at -18 dB (outdoor) and -6 dB (inside), on the front and rear speakers.

### Evidence

| Fact | Label | Source |
|---|---|---|
| The `snd!`, `ugh!`, `lsnd`, `snde` layouts | S | Assembly's Halo 3 layouts, with its u16 chunk size and u16 pitch range halves corrected; `defs/*.txt` |
| Pitch range `+8`: first permutation bits 0-19, count 20-25, required 26-31 | S | every Guardian range: first plus count stays inside the gestalt's 7,139 permutations |
| Chunk size word: size in the low 24 bits, flags in the top byte (0xa0 first, 0x80 middle, 0xc0 last, 0xe0 alone; 0x08 and 0x10 also seen) | S | Guardian's 8,110 chunks |
| Halo 2's playback and scale are Halo 3's from `+0xc` | S | the Assembly Halo 2 `ugh!` plugin beside the Halo 3 one |
| Halo 3's `snde` is Halo 2's `0x48` layout | S | the same plugins |
| Guardian's cluster assignment and palette fields | V | read from guardian.map by script; `disc_guardian_s_clusters_are_outdoor_or_inside` |
| Conversion on invented sounds | Test | `sounds_tests.rs`, `acoustics_tests.rs`, `scenario_tests.rs` |

### Guardian's palette entries

| Entry | Name | Background `lsnd` | Environment | Clusters |
|---|---|---|---|---|
| 0 | `gaurdian` | `sound\levels\gaurdian\gaurdian\gaurdian` | `cpaul_jungle4` | 11 (0-5, 7-9, 21, 25) |
| 1 | `gaurdian_inside` | `sound\levels\gaurdian\gaurdian_half_inside\gaurdian_half_inside` | `jay_hallway` | 15 (6, 10-20, 22-24) |

Both entries: environment cutoff 1.0, interpolation speed 0.2; background cutoff 3.0, interpolation time 0.5 s (speed 2.0), no scale flags. Both looping sounds have tracks at -18 dB (outdoor) and -6 dB (inside), on the front and rear speakers.

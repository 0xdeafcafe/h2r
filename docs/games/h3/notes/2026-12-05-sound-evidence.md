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

## Mouths, 2027-01-01

Method: a read-only probe of `020_base.map` and `010_jungle.map` on the owner's `halo3.iso` and of every map on the owner's `halo2.iso`, from `4d8333e75d`. It printed the extra infos of 200 sounds whole or in part, the clips of every film actor with a head, and the first 40 frames of each face clip. The probe is not in the repository: `h3_map::mouth::read` and `h3_convert::faces::read` read the same bytes.

### The lines

| | |
|---|---|
| Extra infos in `020_base` | 7,103, of which 1,644 have no section; the others have one, with a face row for each take, 1 to 31 |
| Takes with a curve and no sequence | the first takes of 6 of the 200: the death cries of Jackals and of Brute chieftains |
| Phonemes named | 0 to 15, three a key |
| Weights | 0 to 127; 107 is the usual whole consonant or vowel, 127 a silence |
| A sequence's first and last key | its first and last second, to the millisecond |
| Classes | 19, 46, 47, 48 |

### Which frame is which phoneme

The overlay's 200 frames name no phoneme. That phoneme `p` is frame `4 + p` is worked out, not read:

| Sign | Measured on 73 lines |
|---|---|
| The jaw curve while a phoneme leads | 7 to 22 of 255 for phoneme 0; 91 to 194 for 1 to 5, the highest; 53 to 101 for 6 to 8 |
| The jaw in the frames | frame 4 shuts it, 2.7 degrees on a marine and 4.9 on Lord Hood; 5 to 9 open it 4.6 to 8.1, a marine's widest; 11 to 13 leave a marine's shut |
| The pattern | frames 0 to 3 are the base's own four (none, a shut mouth, the same with the brows, a blink); frame 20 is frame 4 again and 24 to 39 are like 4 to 19 with other strengths, so a mood is 20 frames |

Frames 40 to 199 were not looked at. No line's words were set beside its phonemes, so a phoneme's sound is not named here.

### The film clips

| Graph, in `020la_secret_base` | Clips | The jaw turns under half a degree |
|---|---|---|
| Lord Hood | 631 | 620 |
| Miranda | 651 | 635 |
| Marines and Johnson | 166 | 146 |
| The Arbiter | 36 | 32 |

Most of Lord Hood's and Miranda's clips are the marine's, inherited.

### Halo 2

`0x10dbc0` looks a speaker's clips up by the names `phonemes` (23 frames) and `mouth_closed` (3 or 4 frames). The Arbiter, Elite, Brute, Prophet, marine, Miranda, Lord Hood and Cortana have `phonemes` in the retail maps. The `talk` overlay is skipped for a graph that has `phonemes` (`crates/engine/engine/src/sim_native/unit/layers.rs`).

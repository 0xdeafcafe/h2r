# Mouths evidence

Evidence for [sound.md](../sound.md), "Mouths", and [animation.md](../animation.md), "Faces". Nothing here states what the code does; the design pages do.

## 2027-01-01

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

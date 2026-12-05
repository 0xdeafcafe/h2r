# Halo 3 ambient sound in the Halo 2 engine

Status: Partly built (slice 9 of [import.md](import.md)). Guardian's acoustics palette converts (two background loops, their sounds, two sound environments) and each cluster names its entry. Not yet heard in game.
Code: `crates/tools/h3map/src/sound.rs` (`snd!` through `ugh!`), `crates/tools/h3-assets/src/sounds.rs` (decode, encode, store), `crates/tools/h3convert/src/acoustics.rs` (palettes and clusters), `sounds()` in `crates/apps/cmd-h1/src/h3_store_import.rs`. Tests: `crates/tools/h3map/src/sound_tests.rs`, `crates/tools/h3-assets/src/sounds_tests.rs`, `crates/tools/h3convert/src/acoustics_tests.rs`, `scenario_tests.rs`.
Switch: none.

`h2 import halo3` converts the background sounds and sound environments a level's acoustics palette names, and every sound they name, into Halo 2 tags under `halo3\`. Each sound's XMA2 is decoded by our own decoder ([xma.md](../../formats/xma/xma.md)) and stored as Xbox ADPCM, the way the Halo 1 import stores sounds. The structure and scenario then name the palettes, and each cluster names the entry Halo 3 gives it, so the indoor and outdoor ambience changes where Halo 3 changes it. LGPL code stays in `crates/formats/xma`; the callers use `xma::decode`.

## How it works

```mermaid
flowchart LR
  sbsp[sbsp acoustics_palette] --> lsnd[lsnd] --> snd[snd!] --> ugh[ugh! codec, pitch range, permutations, chunks]
  ugh --> res[zone resource: segment parts in play pages]
  res --> xma[xma::decode] --> pcm[f32 PCM] --> adpcm[mix, resample, Xbox ADPCM]
  adpcm --> store[halo3\ snd! + H1SD payload]
  sbsp --> pal[h3convert::acoustics] --> h2[sbsp +0xd4/+0xdc, scnr +0x250/+0x258, cluster +0x72/+0x74]
```

| Step | Code | What it does |
|---|---|---|
| Read the palette | `h3convert::acoustics::read` | per entry: name, `snde` with cutoff and interpolation speed, `lsnd`, inside cluster `lsnd`, the background's cutoff, scale flags, scales, interpolation time; per cluster its `acoustics_index` |
| Read a sound | `Gestalt::sound` | the `snd!`'s codec, playback, scale, pitch ranges, permutations and chunks from the map's one `ugh!` |
| Its bytes | `resource_bytes`, `MapSet::segment_bytes` | the resource the `snd!`'s datum names, which must be the `snd!`'s own: the segment's primary part then its secondary part, each bounded by the `play` sizes table |
| A permutation | `Sound::permutation_bytes` | its chunks cut from the resource and joined: one XMA2 stream |
| Decode | `h3_assets::sounds::convert` | compression 7 (XMA2) only; `xma::decode` per permutation |
| Encode | `from_pcm` | four channels mixed to stereo (front and rear of each side averaged), 48 kHz resampled to 44.1 kHz, Xbox ADPCM, cut into `CHUNK_LEN` chunks |
| Store a sound | `sound_to_store` | the `snd!` header and its gestalt rows as the H1SD payload, as `h1_assets::sounds` stores Halo 1's; the build joins the rows to the map's gestalt (`h1_assets::sounds::store::place`) |
| Store a loop | `looping_to_store` | each sound once, then the `lsnd` naming them |
| Store an environment | `environment_to_store` | the `snde`, words swapped |
| Palettes and clusters | `h3convert::acoustics::convert` | an entry becomes a background element and an environment element; a cluster names its entry's; an extra cluster its spill parent's |

### Sound fields

| Halo 2 `snd!` | From Halo 3 |
|---|---|
| flags | bit 0 (fit to ADPCM block size) kept; the class distance bits set when the playback distance is 0; no-cone when the cones are full or there is no playback |
| class | the same number when Halo 2 has the class; else a named error |
| sample rate | 22,050 and 32,000 Hz kept; 44,100 and 48,000 Hz stored at 44,100 |
| encoding | stereo for stereo and four channels, mono for mono; 5.1 is a named error |
| compression | 1, Xbox ADPCM |
| playback (`0x38`) | Halo 3's playback from its `+0xc`, field for field |
| scale | the same layout; a skip fraction modifier of 0 becomes 1 |
| pitch range | one per Halo 3 range with its permutations; parameters from Halo 3's (10 bytes in Halo 2) |
| max play time | the longest permutation, milliseconds |

### Looping sounds

| Halo 2 `lsnd` | From Halo 3 |
|---|---|
| flags | bits 0-7, the same eight |
| min and max distance (`+0xc`, `+0x10`) | the same |
| track: flags, gain, fades, in, loop, out, alternate loop, alternate out | the same (flags bits 0-4) |
| track output effect (`+0x3c`) | the same: front speakers 1, rear speakers 2 |
| detail: sound, period, gain, flags, yaw, pitch, distance | the same (flags bits 0-2) |

A track sound that does not convert is left null; a detail whose sound does not convert is left out. Both are named, with the continuous damage effect, the alternate transition sounds and crossfade, and detail flag bits Halo 2 lacks.

### Loops

A loop sound is whole permutations, each converted whole, with no loop points of its own; which permutation follows which is the engine's choice. Guardian's loop sounds carry flag bit 0 (fit to ADPCM block size), and each permutation's sample size is a whole number of 64-frame blocks, so its ADPCM takes no padding and the seam is the permutation's own end. The disc test checks that no loop permutation pads.

## Clusters

| Halo 2 | From |
|---|---|
| background element (`0x64`): name, `lsnd` `+0x20`, cutoff `+0x44`, scale flags `+0x48`, interior, portal, exterior scale `+0x4c`..`+0x54`, interpolation speed `+0x58` | the entry's name, `background_sound`, `cutoff_distance_3c`, `scale_flags` bits 0-3, the scales, 1 / `interpolation_time` |
| environment element (`0x48`): name, `snde` `+0x20`, cutoff `+0x28`, interpolation speed `+0x2c` | the entry's name, `sound_environment`, `cutoff_distance`, `interpolation_speed` |
| `sbsp +0xd4`, `+0xdc` | the palettes (`acoustics::put_structure_palettes`, in place of the Halo 1 writer's) |
| `scnr +0x250`, `+0x258` | the first BSP's palettes; a second BSP with another palette is an error (Halo 2 has one per scenario) |
| cluster `+0x72`, `+0x74` | the cluster's entry's background and environment element (-1 none) |
| scenario cluster data `+0x08`, `+0x10` | the same, the first `i16` of 4 bytes per cluster |

The engine plays the listener's cluster's background sound and sound environment (cluster `+0x72`, `+0x74` index `sbsp +0xd4`, `+0xdc`; `h1convert::structure::Sound`). Guardian's 26 clusters:

| Entry | Name | Background `lsnd` | Environment | Clusters |
|---|---|---|---|---|
| 0 | `gaurdian` | `sound\levels\gaurdian\gaurdian\gaurdian` | `cpaul_jungle4` | 11 (0-5, 7-9, 21, 25) |
| 1 | `gaurdian_inside` | `sound\levels\gaurdian\gaurdian_half_inside\gaurdian_half_inside` | `jay_hallway` | 15 (6, 10-20, 22-24) |

Both entries: environment cutoff 1.0, interpolation speed 0.2; background cutoff 3.0, interpolation time 0.5 s (speed 2.0), no scale flags.

Guardian's sounds (permutation counts, sample counts, ADPCM sizes): [notes/2026-12-05-sound-evidence.md](notes/2026-12-05-sound-evidence.md).

## Rules and limits

- More than 64 palette entries (the engine's arrays), a cluster naming an entry past the palette, a codec other than XMA2, 5.1 sound and a class Halo 2 lacks are named errors.
- A background sound or environment that does not store is left out of the palettes and its clusters name none, so the level still enters (`Acoustics::keeping`).
- What a sound loses (a mix-down, a resample, detail flag bit 4, an inside cluster sound) is printed by the import, not recorded: the level reaches those tags, and an error on them would refuse it.
- Only sounds the acoustics palettes reach convert; the map's other 2,000-odd sounds do not.

## Evidence

Each claim with its label (V verified against the file, E engine code, S suspected, Test) and the test that checks it: [notes/2026-12-05-sound-evidence.md](notes/2026-12-05-sound-evidence.md).

## Not verified

Rolled up in [import.md](import.md), "What's left".

- Heard in game: the loop seam and the indoor change.
- Where XMA playback starts (the decoded length against the sample size; [xma.md](../../formats/xma/xma.md), "Not verified").
- That Halo 2's background interpolation speed is the inverse of Halo 3's interpolation time.
- The detail sounds' mix-down of four channels to stereo against Halo 3's quad playback.

## Related

- [xma.md](../../formats/xma/xma.md): the decoder and where a sound's bytes sit.
- [scenario.md](scenario.md): the scenario the palettes go into.
- [sound.md](../../formats/tags/sound.md): Halo 2's sound tags.

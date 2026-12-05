# Halo 3 ambient sound in the Halo 2 engine

Status: Partly built (slice 9 of [import.md](import.md)). Guardian's acoustics palette converts (two background loops, their sounds, two sound environments) and each cluster names its entry. Not yet heard in game.
Code: `crates/tools/h3map/src/sound.rs` (`snd!` through `ugh!`), `crates/tools/h3-assets/src/sounds.rs` (decode, encode, store), `crates/tools/h3convert/src/acoustics.rs` (palettes, clusters), `sounds()` in `crates/apps/cmd-h1/src/h3_store_import.rs`. Tests: `h3map/src/sound_tests.rs`, `h3-assets/src/sounds_tests.rs`, `h3convert/src/{acoustics_tests,scenario_tests}.rs`.
Switch: none. Evidence and Guardian's sound survey: [notes/2026-12-05-sound-evidence.md](notes/2026-12-05-sound-evidence.md).

`h2 import halo3` converts the background sounds and environments a level's acoustics palette names, and every sound they name, into Halo 2 tags under `halo3\`. Each XMA2 is decoded by `xma::decode` ([xma.md](../../formats/xma/xma.md); the LGPL code stays in `crates/formats/xma`) and stored as Xbox ADPCM as the Halo 1 import stores sounds. Each cluster names the entry Halo 3 gives it, so the indoor and outdoor ambience changes where Halo 3's does.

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
| Read the palette | `h3convert::acoustics::read` | per entry: name, `snde` with cutoff and interpolation speed, `lsnd`, inside cluster `lsnd`, cutoff, scale flags, scales, interpolation time; per cluster `acoustics_index` |
| Read a sound | `Gestalt::sound` | codec, playback, scale, pitch ranges, permutations, chunks from the map's one `ugh!` |
| Its bytes | `resource_bytes`, `MapSet::segment_bytes` | the `snd!`'s own resource: primary part then secondary, each bounded by the `play` sizes table |
| A permutation | `Sound::permutation_bytes` | its chunks joined: one XMA2 stream |
| Decode | `h3_assets::sounds::convert` | compression 7 (XMA2) only; `xma::decode` per permutation |
| Encode | `from_pcm` | four channels mixed to stereo (front, rear of each side averaged), 48 kHz to 44.1 kHz, Xbox ADPCM, `CHUNK_LEN` chunks |
| Store a sound | `sound_to_store` | `snd!` header and gestalt rows as H1SD payload; the build joins rows to the gestalt (`h1_assets::sounds::store::place`) |
| Store a loop | `looping_to_store` | each sound once, then the `lsnd` |
| Store an environment | `environment_to_store` | the `snde`, words swapped |
| Palettes, clusters | `h3convert::acoustics::convert` | an entry is a background and an environment element; a cluster names its entry's; an extra cluster its spill parent's |

### Sound fields

| Halo 2 `snd!` | From Halo 3 |
|---|---|
| flags | bit 0 (fit to ADPCM block size) kept; class distance bits set when playback distance is 0; no-cone when cones are full or no playback |
| class | same number if Halo 2 has it; else a named error |
| sample rate | 22,050 and 32,000 kept; 44,100 and 48,000 stored at 44,100 |
| encoding | stereo for stereo and four channels, mono for mono; 5.1 a named error |
| compression | 1, Xbox ADPCM |
| playback (`0x38`) | Halo 3's from `+0xc`, field for field |
| scale | same layout; skip fraction modifier 0 becomes 1 |
| pitch range | one per Halo 3 range with its permutations; parameters from Halo 3's (10 bytes in Halo 2) |
| max play time | the longest permutation, ms |

| Halo 2 `lsnd` | From Halo 3 |
|---|---|
| flags | bits 0-7, same eight |
| min and max distance (`+0xc`, `+0x10`) | same |
| track: flags, gain, fades, in, loop, out, alternate loop, alternate out | same (flags bits 0-4) |
| track output effect (`+0x3c`) | same: front 1, rear 2 |
| detail: sound, period, gain, flags, yaw, pitch, distance | same (flags bits 0-2) |

A track sound that does not convert is left null; a detail whose sound does not convert is left out. Both are named, with the continuous damage effect, the alternate transition sounds and crossfade, and detail flag bits Halo 2 lacks.

A loop sound is whole permutations with no loop points; which follows which is the engine's choice. Guardian's loops carry flag bit 0 and each permutation is a whole number of 64-frame blocks, so ADPCM takes no padding and the seam is the permutation's own end (the disc test checks none pads).

## Clusters

| Halo 2 | From |
|---|---|
| background element (`0x64`): name, `lsnd` `+0x20`, cutoff `+0x44`, scale flags `+0x48`, interior, portal, exterior scale `+0x4c`..`+0x54`, interpolation speed `+0x58` | entry name, `background_sound`, `cutoff_distance_3c`, `scale_flags` bits 0-3, the scales, 1 / `interpolation_time` |
| environment element (`0x48`): name, `snde` `+0x20`, cutoff `+0x28`, interpolation speed `+0x2c` | entry name, `sound_environment`, `cutoff_distance`, `interpolation_speed` |
| `sbsp +0xd4`, `+0xdc` | the palettes (`acoustics::put_structure_palettes`) |
| `scnr +0x250`, `+0x258` | the first BSP's palettes; a second BSP with another palette is an error (Halo 2 has one per scenario) |
| cluster `+0x72`, `+0x74` | the entry's background and environment element (-1 none) |
| scenario cluster data `+0x08`, `+0x10` | same, first `i16` of 4 bytes a cluster |

The engine plays the listener's cluster's background sound and environment (`h1convert::structure::Sound`). Guardian has two entries over 26 clusters (outdoor 11, inside 15); the entries, their loops and Guardian's sounds are in the evidence note.

## Rules and limits

- More than 64 palette entries, a cluster naming a missing entry, a codec other than XMA2, 5.1 sound and an unknown class are named errors.
- A background sound or environment that does not store is left out and its clusters name none, so the level still enters (`Acoustics::keeping`).
- What a sound loses (mix-down, resample, detail flag bit 4, an inside cluster sound) is printed by the import, not recorded: an error would refuse the level.
- Only sounds the acoustics palettes reach convert; the map's other 2,000-odd do not.

## Evidence

[notes/2026-12-05-sound-evidence.md](notes/2026-12-05-sound-evidence.md): each claim with its label and test.

## Not verified

Rolled up in [import.md](import.md), "What's left".

- Heard in game: the loop seam and the indoor change.
- Where XMA playback starts ([xma.md](../../formats/xma/xma.md), "Not verified").
- That Halo 2's background interpolation speed is the inverse of Halo 3's interpolation time.
- The four-channel detail mix-down against Halo 3's quad playback.

## Related

[xma.md](../../formats/xma/xma.md) (decoder, where a sound's bytes sit), [scenario.md](scenario.md), [sound.md](../../formats/tags/sound.md) (Halo 2's sound tags).

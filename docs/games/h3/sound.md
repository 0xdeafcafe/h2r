# Halo 3 ambient sound in the Halo 2 engine

Status: Partly built (slice 9 of [import.md](import.md)). The acoustics palette (background loops, inside cluster loops, sound environments) and every sound scenery (Valhalla's 77) convert and are placed. Not yet heard in game.
Code: `crates/games/h3-map/src/sound.rs` (`snd!` through `ugh!`), `crates/games/h3-map/src/mouth.rs` (a line's mouth), `crates/games/h3-assets/src/sounds.rs` (decode, encode, store), `crates/games/h3-convert/src/acoustics.rs` (palettes, clusters), `crates/games/h3-convert/src/sound_scenery.rs` (`ssce`), `sound_placement` in `crates/games/h3-convert/src/scenario.rs`, `sounds()` in `crates/games/h3-import/src/h3_store_import.rs`, `sound_scenery_step` in `crates/games/h3-import/src/h3_store_level.rs`. Tests: `h3-map/src/{sound_tests,mouth_tests}.rs`, `h3-assets/src/sounds_tests.rs`, `h3-convert/src/{acoustics_tests,sound_scenery_tests,scenario_tests}.rs`.
Switch: none. Evidence: [notes/2026-12-05-sound-evidence.md](notes/2026-12-05-sound-evidence.md) (Guardian's sounds), [notes/2026-12-06-sound-scenery-evidence.md](notes/2026-12-06-sound-scenery-evidence.md) (sound scenery, Halo 2's cluster ambience), [notes/2026-12-05-sound-evidence.md#mouths-2027-01-01](notes/2026-12-05-sound-evidence.md#mouths-2027-01-01) (mouths).

`h2 import halo3` visits every `snd!`, `lsnd` and `snde` in each source. It exports a loop's tracks once and visits the remaining standalone sounds independently of the scenario. Each failed conversion is recorded by key.

The importer schedules each sound once per source. A loop’s tracks and details precede the first loop that uses them. Remaining sounds follow in tag order.

The importer reads compressed samples on the calling thread and uses `h1_import::workers::ordered` for up to four concurrent conversions. Each worker decodes, mixes, resamples, encodes and packs one sound. The caller writes tags and records variants and errors in source order, so each loop can reference only the sounds already written successfully.

The run keeps up to 8,192 successful conversions as hashes and report totals, without retaining any audio. A SHA-256 digest covers the converter version, tag path, flags, class, codec, playback and scale, ranges, permutations, chunk metadata and resolved sample bytes. The digest excludes the resource datum because each map assigns its own.

On a match, `Store::decide` checks the output hash for the current source and returns the correct variant. Changed input or an unknown output hash sends the sound through the full conversion.

Objects, effects, palettes and sound scenery resolve references against the successful exports of that source. The map builder includes only sounds reached by the selected scenario and sandbox.

Each XMA2 is decoded by `xma::decode` ([xma.md](../../formats/xma/xma.md); the LGPL code stays in `crates/formats/xma`) and stored as Xbox ADPCM as the Halo 1 import stores sounds. Each cluster names the entry Halo 3 gives it, so the indoor and outdoor ambience changes where Halo 3's does.

```mermaid
flowchart LR
  sbsp[sbsp acoustics_palette] --> lsnd[lsnd] --> snd[snd!] --> ugh[ugh! codec, pitch range, permutations, chunks]
  ugh --> res[zone resource: segment parts in play pages]
  res --> xma[xma::decode] --> pcm[f32 PCM] --> adpcm[mix, resample, Xbox ADPCM]
  adpcm --> store[halo3\ snd! + H1SD payload]
  sbsp --> pal[h3_convert::acoustics] --> h2[sbsp +0xd4/+0xdc, scnr +0x250/+0x258, cluster +0x72/+0x74]
```

| Step | Code | What it does |
|---|---|---|
| Read the palette | `h3_convert::acoustics::read` | per entry: name, `snde` with cutoff and interpolation speed, `lsnd`, inside cluster `lsnd`, cutoff, scale flags, scales, interpolation time; per cluster `acoustics_index` |
| Read a sound | `Gestalt::sound` | codec, playback, scale, pitch ranges, permutations, chunks from the map's one `ugh!` |
| Its bytes | `resource_bytes`, `MapSet::segment_bytes` | the `snd!`'s own resource: primary part then secondary, each bounded by the `play` sizes table |
| A permutation | `Sound::permutation_bytes` | its chunks joined: one XMA2 stream |
| Decode | `h3_assets::sounds::convert` | compression 7 (XMA2) only. Mono 22,050 Hz uses the 44,100 Hz scale-factor grid and the single chunk’s playback start. The decoded frame count must equal the declared sample span. Playback stays at 22,050 Hz without resampling. Other rates and layouts use the bitstream trims |
| Encode | `from_pcm` | four channels mixed to stereo (front, rear of each side averaged), 5.1 by the standard downmix (L + 0.707 C + 0.707 Ls, LFE dropped), 48 kHz to 44.1 kHz, Xbox ADPCM, `CHUNK_LEN` chunks |
| Store a sound | `SoundSource::read`, `SoundSource::convert`, `PreparedSound::store` | `snd!` header and gestalt rows as H1SD payload, each take's [mouth](#mouths) with it. At map build, `tag_writers::sounds::payload::SamplePool::place` keeps each chunk row and shares storage for byte-identical chunks within the map |
| Store a loop | `LoopSource::read`, `LoopSource::store` | write the `lsnd` after its sound outcomes are known |
| Store an environment | `environment_to_store` | the `snde`, words swapped |
| Palettes, clusters | `h3_convert::acoustics::convert` | an entry is a background and an environment element; a cluster names its entry's |

### Sound fields

| Halo 2 `snd!` | From Halo 3 |
|---|---|
| flags | bit 0 (fit to ADPCM block size) kept; class distance bits set when playback distance is 0; no-cone when cones are full or no playback |
| class | same number if Halo 2 has it; a Halo 3-only number below Halo 2's last takes the nearest class of its family (`h2_class_nearest`: 35 `ambient_stationary` to `ambient_machinery`, 3 to `projectile_detonation`, 39 to 44 to `game_event`, other gaps the named class below); a number past 53 is a named error |
| sample rate | 22,050 and 32,000 kept; 44,100 and 48,000 stored at 44,100 |
| encoding | stereo for stereo and four channels, mono for mono; 5.1 mixed to stereo |
| compression | 1, Xbox ADPCM |
| playback (`0x38`) | Halo 3's from `+0xc`, field for field |
| scale | same layout; skip fraction modifier 0 becomes 1 |
| pitch range | one per Halo 3 range with its permutations; parameters from Halo 3's (10 bytes in Halo 2) |
| max play time | the longest permutation, ms |

| Halo 2 `lsnd` | From Halo 3 |
|---|---|
| flags | bits 0-7, same eight |
| min and max distance (`+0xc`, `+0x10`) | same |
| track: flags, gain, fades, in, loop, out, alternate loop, alternate out | same (flags bits 0-4); the engine adds the track's gain (dB) to each of its sounds' gain (`sim_sound::looping::TrackTag::gain`), so Guardian's -18 dB outdoor and -6 dB inside loops play under their samples |
| track output effect (`+0x3c`) | same: front 1, rear 2 |
| detail: sound, period, gain, flags, yaw, pitch, distance | same (flags bits 0-2); detail flag bits above 2 (the `0x10` the import names: inherit scale, stop with loop) have no Halo 2 bit and stay a named loss; the detail's gain is written but Halo 2's engine path does not apply it (untraced, so a detail plays at its sound's own gain) |

A track sound that does not convert is left null; a detail whose sound does not convert is left out. Both are named, with the continuous damage effect, the alternate transition sounds and crossfade, and detail flag bits Halo 2 lacks.

A loop sound is whole permutations with no loop points; which follows which is the engine's choice. Guardian's loops carry flag bit 0 and each permutation is a whole number of 64-frame blocks, so ADPCM takes no padding and the seam is the permutation's own end (the disc test checks none pads).

The export indexes populated sample resources on the disc alongside bitmap pages (`disc::resource_index`). `sound::samples` consults this index for a blank zone slot or a sound that owns an explicitly empty segment. The latter has the sound resource type, flags 2 and all six `play` fields set to −1, including both size indices. A conflicting owner or damaged local segment stays on the local validation path.

The index requires the same sound path, codec, pitch ranges, permutations and chunk layout. One chunk flag, `0x08`, is a map's own and is not compared (`same_takes`): 005_intro leaves it clear on 15 marine sounds whose every other field is the other missions'. Each chunk must fit the assembled resource and all matching copies must agree byte for byte. A missing index, malformed resource, incompatible layout or conflicting copy remains an error. `disc_campaign_empty_sound_segments_require_exact_indexed_samples` checks the campaign rows and compares the jail door sound to a direct disc read.

A sound with no populated row under its own path takes the bytes of one under another path, when codec, ranges, takes and chunks are all the same by that rule and every such copy agrees byte for byte: Riverworld's menu loops are the campaign's human base loops.

105 of the disc's and map packs' 12,860 sounds have no bytes anywhere: mostly the Elite's pistol and Wraith moves, the Flood's and Grunts' boarding moves and some first person idles. Their zone row is blank in every map that names them, so Halo 3 plays nothing for them either. `cargo run -p h3-map --example h3_sound_where -- ISO MAP [FOLDER]` shows it: no page of any map, `shared.map` or `campaign.map` is without an owner, and no stretch of 2 KiB in one is.

The importer uses `sound::available_samples` to distinguish a fully vacant slot or explicitly empty segment with no populated copy anywhere on the indexed disc. It omits that sound and records its key and local slot in `import.log`. The strict `sound::samples` reader still reports missing samples.

An Xbox ADPCM sound with zero play time and only zero-sample permutations, each with one null chunk, also produces a note. A populated unsupported codec remains an error.

`disc_narrows_blank_sounds_require_their_own_takes` checks the indexed samples for Narrows and two ambiguous matches. The flag melee variants share their chunk layout but have different take names. The Elite and Master Chief Wraith driver entries share take names but have different sample counts. Neither permits substituting another sound.

## Mouths

A line of dialogue says what the speaker's mouth does, for each of its takes. `h3_map::mouth` reads it from the `ugh!`'s extra infos, which a `snd!` names by `extra_info_index` and a take by `encoded_permutation_info_index`. `Gestalt::voice` gives each take its own; a line flagged `dont_use_lipsync_data` has none.

| What | In Halo 3 | In Halo 2 |
|---|---|---|
| The curve | how open the jaw is, a byte a tick, 30 a second | the same bytes, `PermutationOut::mouth` |
| The face | keys of a time in milliseconds and up to three of 16 phonemes with a weight each (127 is whole), with the seconds it starts, ends, fades in and fades out | a facial sequence of 16 tracks, one a phoneme (`facial_sequence`), `PermutationOut::facial` |

Halo 2 moves a speaking unit's mouth itself ([sound-instances.md](../../engine/sim-sound/sound-instances.md), "The unit mouth"). A track is a frame of the speaker's `phonemes` clip, which a converted character has ([animation.md](animation.md#faces)). A graph with that clip ignores the curve, and one without it opens its `talk` overlay by the curve. So a line with a curve alone, such as a Brute chieftain's death cry, gets a track that opens the widest phoneme by it (`Mouth::shapes`).

A sound with a face is stored as version 2 of the H1SD payload. Every other sound keeps version 1, so Halo 1's stored sounds are read as they are. A sound whose mouths can't be read, or with more than 128 takes, is stored without them and a note says so.

## Sound scenery

A Halo 3 `ssce` (`0x108`: `scen`'s object header, then `distance_bounds` `+0xf8` and `cone_angle_bounds` `+0x100`) has no model and one attachment, the `lsnd` of its own path. It becomes a Halo 2 `ssce` that attaches the converted `lsnd`; each placement becomes a Halo 2 sound scenery placement (`scnr +0xd8`, `0x50`).

| Halo 2 | From |
|---|---|
| `ssce`: object type 10, bounding sphere, null model | the same |
| `ssce +0x94` attachment: `lsnd`, marker, change colour -1, no scales | each `lsnd` attachment (a scale function is named: Halo 2's sound scenery has none, and a loop scaled by a missing function is off) |
| `ssce +0xbc`, `+0xc4` distance and cone bounds | the same (Halo 2 reads neither at run time) |
| placement `+0x00`..`+0x33` | the object head, as scenery's |
| placement `+0x34` volume type, `+0x38` height | sphere and vertical cylinder the same; a pill as a sphere, named |
| placement `+0x3c`, `+0x40` min, max distance | per bound, the placement's override when above 0, else the `ssce`'s |
| placement `+0x44`, `+0x48` inner, outer cone angle | the same rule |
| placement `+0x4c` outer cone gain (dB) | the override |

Halo 3 takes each distance bound from the placement's override when above 0, else from the `ssce` (E `0x8231e8c0`). Halo 2 takes it from the placement when above 0, else from the looping sound and its sounds (E `0x0018cbc0`, `0x0021a250`, `0x00124fc0`). So the placement holds the bound Halo 3 plays at, whichever one Halo 3 took it from, and Halo 2 plays the loop at Halo 3's distances.

A Halo 2 cylinder is silent below its base and above its top (E `0x00127e20`); a Halo 3 pill is placed as a sphere, which is never silent. A placement's scale stretches Halo 3's reach (radius = scale × max); Halo 2's does not, and a scale other than 1 is named.

## Clusters

Halo 2 plays the active structure's palettes and cluster indices (E `0x0018d730`, `0x0018dc90`); the scenario's copies mirror them as retail's do and are not read.

| Halo 2 | From |
|---|---|
| background element (`0x64`): name, `lsnd` `+0x20`, inside cluster `lsnd` `+0x28`, cutoff `+0x44`, scale flags `+0x48`, interior, portal, exterior scale `+0x4c`..`+0x54`, fade time `+0x58` | entry name, `background_sound`, `inside_cluster_sound`, `cutoff_distance_3c`, `scale_flags` bits 0-3, the scales, `interpolation_time` (at least `1e-4`: Halo 2 takes less as 2 s) |
| environment element (`0x48`): name, `snde` `+0x20`, cutoff `+0x28`, interpolation speed `+0x2c` | entry name, `sound_environment`, `cutoff_distance`, `interpolation_speed` |
| `sbsp +0xd4`, `+0xdc` | the palettes (`acoustics::put_structure_palettes`) |
| `scnr +0x250`, `+0x258` | the first BSP's palettes; a second BSP with another palette is an error (Halo 2 has one per scenario) |
| cluster `+0x72`, `+0x74` | the entry's background and environment element (-1 none) |
| scenario cluster data `+0x08`, `+0x10` | same, first `i16` of 4 bytes a cluster |

The engine plays the listener's cluster's background sound and environment (`h1_convert::structure::Sound`). A neighbouring cluster's background counts while the listener is within its cutoff of the portal, weighted `3t² − 2t³` (E `0x0018d730`). The inside cluster sound plays as a loop of its own, at 0 dB, while the listener stands in a cluster of the entry (E `0x0018ae80`); an entry with only an inside sound gets a background element with a null background, so it still plays. Guardian has two entries over 26 clusters (outdoor 11, inside 15); the entries, their loops and Guardian's sounds are in the evidence note.

## Animation sounds

A Halo 3 `jmad` lists `snd!` references (`sound_references`: sound, flags) and each animation names the ones it plays with a frame and an attachment marker (`sound_events`). `characters::graph_out_modes` stores each referenced sound through the import's sound store (`arsenal::Sounds`, the one items and effects use), and `animation::convert_with` writes Halo 2's `jmad +0x14` references (the sound, the same six flag bits at `+8`) and each animation's events at `+0x54` (reference index, frame, marker string ID). Every graph a weapon, vehicle, object, projectile or the player converts takes its sounds this way, so the first-person reloads, the world models' and the Spartan's sounds play when the animation reaches the frame.

| Case | Result |
|---|---|
| a sound that stores | its reference and every event that plays it |
| a sound that does not store | no reference; its events are left out, counted on the graph with the sounds' reasons (`unheard_sounds`: "N sound events left out: their sounds are not stored (...)") |
| an event with sound index -1 | nothing: Halo 3 plays no sound for it (every retail one has no marker: an authoring leftover), so it is neither written nor a loss (`animation::sound_event_kind`) |
| an event past the graph's references | left out, counted as "sound events naming no sound reference" |
| an inherited animation (flattened from a parent graph) | its events keep their sounds: the parent's references join this graph's list once each |
| no sound store given | every event is a named loss |

No Halo 2 sound stands in for an animation's sound that does not store: Halo 3's names (`foley\...`) have no Halo 2 counterpart to pick by name, so the event is left out rather than guessed.

Tests: `h3-convert/src/animation_tests.rs` (`sound_events_keep_the_stored_references_and_drop_the_rest`, `an_inherited_animation_brings_its_sounds_along`), `xma/src/packet.rs` (`skips_the_orphan_tail_of_a_stream_cut_mid_frame`).

## Rules and limits

- More than 64 palette entries, a cluster naming a missing entry, a codec other than XMA2, a channel count other than 1, 2, 4 and 6 and a class past 53 are named errors.
- A background sound or environment that does not store is left out and its clusters name none, so the level still enters (`Acoustics::keeping`).
- What a sound loses (mix-down, resample, detail flag bit 4) is printed by the import, not recorded: an error would refuse the level. What a sound scenery or its placement loses is recorded under the scenario's `objects` key.
- A sound scenery whose looping sound did not store is not converted, and its placements are named, not placed.
- Only sounds the acoustics palettes, the sound scenery, the items and effects and the animation graphs reach convert; the map's other 2,000-odd do not.
- A permutation whose first XMA2 packet carries a frame tail with no start in the buffer (the footsteps' `chest_step`, `shallow_jump`, `knee_land`, `knee_shuffle` and the vehicle crashes' `hum_crash_hard`, `cov_crash_large`) decodes from its first whole frame; the tail is skipped ([xma.md](../../formats/xma/xma.md), "Rules and limits").

## Evidence

[notes/2026-12-05-sound-evidence.md](notes/2026-12-05-sound-evidence.md): each claim with its label and test.

## Not verified

Rolled up in [import.md](import.md), "What's left".

- Heard in game: the loop seam, the indoor change, the sound scenery.
- How Halo 3 itself attenuates a sound scenery's loop between the bounds, and its cone (Halo 3's are π, π on Valhalla's tags): the bounds and the override rule are E, the curve is Halo 2's.
- How Halo 3 plays its inside cluster sound (Halo 2: a flat 0 dB loop in the entry's clusters).
- Where XMA playback starts ([xma.md](../../formats/xma/xma.md), "Not verified").
- That Halo 3's interpolation time fades as Halo 2's fade time does (both seconds).
- The four-channel detail mix-down against Halo 3's quad playback.

## Related

[xma.md](../../formats/xma/xma.md) (decoder, where a sound's bytes sit), [scenario.md](scenario.md), [sound.md](../../formats/tags/sound.md) (Halo 2's sound tags).

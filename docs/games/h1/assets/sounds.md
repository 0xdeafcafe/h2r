# Halo 1 Xbox sounds (`snd!`) and the Halo 2 sound gestalt

Status: Built. Every sound of the owner's disc decodes and converts sample-identically; loops, promotion and mouth curves are converted; campaign loops are not yet played in a running game.
Code: `crates/games/h1-assets/src/sounds/` (`h1`, `decode`, `convert`, `looping`, `audit`, `store`), `crates/formats/tag-writers/src/sounds/` (`gestalt`, `convert`, `merge`, `payload`, `repo`), `crates/games/h1-convert/src/compact.rs`. Tests: `crates/games/h1-assets/tests/sounds/` (`real_disc.rs`, `fields_disc.rs`, `looping_disc.rs`).
Switch: none.

```text
snd! (Xbox ADPCM, samples in the map) ──Sound::read──► decode_all ──► PCM / wav
                         └─convert_sound──► ConvertedSound ──add_to──► Halo 2 snd! (20 bytes)
                                                              └──► entries in the map's ugh! gestalt
                                                                   (chunks as raw resources)
```

The cache file is in [map-format.md](map-format.md); Halo 2's sound tags are in
[sound.md](../../../formats/tags/sound.md). Integers are little-endian, offsets
hexadecimal. Labels: **V** verified on the owner's disc by the `#[ignore]`d tests
(24 Halo 1 maps with 15,698 `snd!` tags; 30 Halo 2 maps), **E** read from the
retail binary (address given), **S** the reader relies on it but the disc doesn't
prove it, **Design** our choice. No samples or tag names are in the repository.

## Where the samples are

**V:** a permutation's samples data reference holds a size (`+0`), flags `0` (`+4`)
and a **file offset in the decompressed map** (`+8`), as bitmap pixels do. On every
map the samples are one run after the bitmaps and before the tag data; sounds that
share samples share the span. Xbox Halo 1 has no `sounds.map`.

**CE-V:** a Custom Edition permutation has flags bit 0 set and `+8` is a file offset
in `sounds.map`; its pitch ranges, permutations and mouth data are in that file too
([Custom Edition](map-format.md#custom-edition)). `Sound::read` and `samples` read
both builds; `convert_sound` and the decoders take the `H1Map` as the sample source.
An external sound's rate, encoding and compression come from its header's copy in
`sounds.map`: the map's own header has them zeroed. A local sound whose samples are
an offset into its own release's `sounds.map` is a named error on a borrowed one.

**PC codecs.** Compression 1 (Xbox ADPCM) and 0 (PCM) convert as stored.
Compression 3 (Ogg Vorbis) is decoded and stored as Xbox ADPCM, the codec of every
other converted sound:

| Step | Code |
|---|---|
| each permutation's samples are a whole Ogg stream of its own; decode it with `lewton` | `decode::decode_ogg` |
| the stream's channels and rate must be the sound's; a mismatch is an error, never remixed or resampled | `decode::decode_ogg` |
| a chain's PCM is its permutations' joined | `decode::chain_pcm` |
| the PCM is encoded with the ADPCM encoder Studio imports with, padded to whole 64-frame blocks | `audio::adpcm::encode`, `convert::convert_sound` |

Ogg is lossy, so the ADPCM holds the decoded PCM, not the PC's original samples.
In Halo PC's `sounds.map` 41 sounds are Ogg; per PC level 39 are reached, 38 of
them announcer and Chief lines whose Xbox disc keys win, and
`sound\sfx\weapons\weapon_anims\plasma_cannon_overheat`. Compression 2 (IMA
ADPCM) is not met and is a named error.

The mouth data reference at permutation `+0x54` holds the byte count, and its
virtual address at `+0x60` resolves in the Xbox tag data (the resource-file offset
at `+0x5c` is unused on Xbox). 34,315 permutations have mouth data; none have subtitles.

### Dialogue mouth curves (Built)

Halo 1 stores a dialogue permutation's mouth aperture as one byte per 30 Hz tick (1,038 a10 sounds hold 4,659 curves). Conversion copies the curve bytes into Halo 2's extra-info resource: descriptors give each permutation's mouth offset and length, and the facial-sequence length is zero because Halo 1 supplies aperture and an authored pose. The resource keeps its owning `ugh!` datum through installation, transplant and compaction. `a10_dialogue_mouth_curves_reach_the_retail_resource_layout` (ignored) compares every exported a10 curve through the installed sound. Engine addresses and the Halo 1 / Halo 2 consumer table: [reference](notes/2026-12-05-sounds-reference.md#dialogue-mouth-curves-built).

## `snd!` header (`0xa4`)

Flags `00`, class `04`, sample rate `06`, distances, cone and gain scalars to `5c`, encoding `6e`, compression `70`, the promotion sound reference, count and credit at `70`..`8c`, and the pitch ranges block at `98`. Every offset with its evidence: [reference](notes/2026-12-05-sounds-reference.md#snd-header-0xa4).

### Impulse promotion (Built)

Halo 1 grants a promotion request while decaying mixer credit stays at or below count x duration, else retries with a promotion sound. Halo 2 selects a range inside one sound instead, so a converted sound keeps the native header and gestalt with an appended rule (target datum, count, duration, two zero counter words). The hook `promotion::promote_source` (`crates/engine/sim-bridge/src/sim_sound/promotion.rs`) runs on the sound table's start path on the H2 mixer clock.

Across the 23 playable maps: 253 redirect rules, 77 rate limits. `every_retail_halo1_promotion_round_trips` (ignored) rebuilds them all. Addresses and installer details: [reference](notes/2026-12-05-sounds-reference.md#impulse-promotion-built).

### Pitch range (`0x48`) and permutation (`0x7c`)

The first *actual count* permutations of a range start a sound; one whose `next` is set is continued by that permutation's samples (`Sound::chains` follows them and refuses chains that leave the range or loop). Field tables: [reference](notes/2026-12-05-sounds-reference.md#pitch-range-0x48-and-permutation-0x7c).

## Decoding

`decode::decode_chain` concatenates a chain and decodes it with `audio::adpcm::decode`; `Pcm::wav` writes 16-bit PCM. `h2 h1 sound <iso|map> [map] <tag> --out DIR [--force]` prints class, rate, channels, codec and ranges and writes each playable permutation as `<tag>.r<range>p<permutation>.wav`. Every sound on the disc decodes (15,698 sounds, 23.0 hours, all Xbox ADPCM; `every_h1_sound_decodes`). Census table: [reference](notes/2026-12-05-sounds-reference.md#decoding).

## The Halo 2 gestalt (`ugh!`)

[sound.md](../../../formats/tags/sound.md) describes the four blocks `crates/formats/tags` reads; `tag_writers::sounds::gestalt` knows all eleven (playback parameters, scales, import names, pitch range parameters, pitch ranges, permutations, custom playbacks, runtime permutation flags, chunks, promotions, extra infos). On all 30 Halo 2 maps the model accounts for every byte once (`SoundGestalt::decode` refuses a byte it cannot place, and reads a list two entries point at for each) and a rebuilt map decodes to the same model (`retail_gestalts_decode_and_rebuild`).

A converted sound adds a 20-byte `snd!`, one playback and one scale element (shared when identical), import names, a parameters element and pitch range per range, and per playable permutation its name, gain, length in ms and chunks. Chunks are the samples as stored, cut every `0x7ff8` bytes, each a raw resource. Flags take Halo 1's bits 0 and 1 plus `0x400`, `0x800` (distances from the sound class when Halo 1's are 0) and `0x1000` (no cone). Block strides, flag evidence, field meanings and the conversion rules: [reference](notes/2026-12-05-sounds-reference.md#the-halo-2-gestalt-ugh).

## API

```rust
use h1_assets::sounds::{convert_sound, install_sounds, h1::Sound};
let s = Sound::read(&h1, tag)?;
let pcm = h1_assets::sounds::decode_all(&s, h1.bytes())?;   // (range, permutation, Pcm)
let c = convert_sound(&s, h1.bytes())?;                      // ConvertedSound: map-independent
h1_assets::sounds::convert::make_index_room(&mut set);       // a set from TagSet::from_map only
let ids = install_sounds(&mut set, vec![(name, c)])?;
```

- `ConvertedSound` holds the header with indices unset, the playback and scale
  elements, per range its parameters and permutations with chunks, and the source
  promotion rule.
- `ConvertedSound::add_to(gestalt, set)` appends the entries, adds the chunks as raw
  resources and returns the 20-byte `snd!` as `Converted { group, root, raw }`.
- `SoundGestalt::from_set(set)` decodes the set's pinned `ugh!` (or starts empty);
  `install(set, name)` writes it back as a built tree in the same slot (same datum).
  `install_sounds` does all three for a list. The store path keeps the sound as its
  header with no indices and the samples as a raw resource
  (`ConvertedSound::to_payload`). The [map build](../asset-store.md) makes the gestalt.
  One `tag_writers::sounds::payload::SamplePool` per map shares the file offset
  of byte-identical sample chunks after checking their hash, alignment and bytes.
  The chunk rows, playback parameters and permutation order stay independent.

### Looping sounds and sound environments (`h1_assets::sounds::looping`)

```rust
use h1_assets::sounds::looping;
let l = looping::read_looping(&h1, lsnd_tag)?;   // its sounds converted too
let ids = looping::install_looping(&mut set, &[l])?;
let e = looping::read_environment(&h1, snde_tag)?;
looping::install_environment(&mut set, &snde_tag.name, &e)?;
```

| | Halo 1 | Halo 2 |
|---|---|---|
| `lsnd` track | `0xa0`, linear gains, 16-byte references at `+0x30` start, `+0x40` loop, `+0x50` end, `+0x80`/`+0x90` alternates | `0x58`, decibels, 8-byte references from `+0x14` in the same order |
| `snde` | `0x48` bytes, four intensities linear | the same `0x48`, decibels |

`install_looping` installs every sound the looping sounds play in one gestalt pass,
skipping paths the set already has, and reuses an `lsnd` of the same path. Every
`lsnd` (734) and `snde` (63) on the disc converts with its sounds
(`tests/sounds/looping_disc.rs`).

### Campaign loops and cache slots (**Built**)

The converter enumerates every `lsnd` in the level, builds the tracks and detail sounds from the Halo 2 definition, converts each distinct `snd!` once, and writes the original samples to local chunks in the level's `ugh!`. It keeps each loop as an explicit root when rebuilding or pruning.

At boot `crates/extensions/game-core/src/campaign_cache.rs` reserves [campaign slots 4 and 5](../../../runtime/cache-slots.md#converted-campaign-slots) of 640 MiB for installed store campaigns. Loose converted maps keep their 520 MiB ceiling.

`converted_sounds_read_back_sample_identical` converts onto the Halo 2 beavercreek map, builds it and reads every sound back: PCM equals the Halo 1 decode sample for sample. Disc counts, engine addresses and proof table: [reference](notes/2026-12-05-sounds-reference.md#campaign-loops-and-cache-slots-built).

### Every sound of a built map (`h1_assets::sounds::audit`)

`audit(built, h1, retail)` follows every `snd!` of a built map through its gestalt as the engine does. A Halo 1 sound must have the header, elements and bytes `convert_sound` makes; any other must equal the same-named sound of the base or a donor. `every_campaign_sound_plays_what_it_was_made_from` (h1-campaign, `H1_LEVELS`, default all ten) and `every_multiplayer_sound_plays_what_it_was_made_from` (h1-convert, `H1_MAPS`, default bloodgulch) run it; counts are in [notes/sounds.md](../notes/sounds.md). Checks and the a10 case: [reference](notes/2026-12-05-sounds-reference.md#every-sound-of-a-built-map-h1_assetssoundsaudit).

## Merging a moved sound (`h1_assets::sounds::merge_sound`)

A `snd!` moved to another map (`tags::schema::transplant`) still holds indices into
its source gestalt. `merge_sound(src_gestalt, snd_bytes, dst_gestalt, owner, map)`
appends the entries it names to the destination and returns the `snd!` with new indices:

| Entry | Merge |
|---|---|
| playback, scale, pitch range parameters | deduplicated |
| pitch ranges, permutations | appended in order; import names through `MergeMap::name` |
| chunks | appended; pointers through `MergeMap::raw` (the caller copies local raw or keeps shared-cache pointers) |
| runtime permutation flag bits | `+4 = ffff`: a fresh byte-aligned run per range with the source bits; `+4 = 0`: `+6` kept |
| custom playback, extra info | appended whole; extra info's owner set to the destination gestalt datum; resource local or shared |
| promotions | rule, timers and initial state into a fresh entry; `snd! +0xc` points to it |

Halo 2's `0x126f60` updates the timer per rule; at `0x218f10` the rule supplies a pitch range relative to the sound. The merge rebuilds ranges and permutations in source order, so a rule still selects the same samples, and gives each copied sound its own timer block; invalid targets or timers are errors. `h1_convert::compact::gestalt` cuts a gestalt to the sounds a map reaches, and `h1_assets::sounds::transplant` runs the schema transplant then merges every `snd!` the tree copied (`MergeMap` maps import names and copies each local resource once). Tests: `native_promotion_selects_the_same_samples_after_its_sound_moves`, `every_retail_sound_merges`, `a_transplanted_tree_takes_its_sounds` (ignored). Retail figures, addresses and the compaction and transplant details: [reference](notes/2026-12-05-sounds-reference.md#merging-a-moved-sound-details).

```sh
H2_DISC=disc/halo2.iso cargo xtask test --disc -p h1-assets
```

```sh
H2_DISC=disc/halo2.iso cargo xtask test --disc -p h1-assets
```

## Classes

Both games number classes in one list that Halo 2 extended, so most keep their number (`class::to_h2`; V: tag paths on both discs match the names). Ten Halo 1 classes Halo 2 lacks go to the nearest (for example 44 `scripted_dialog_player` to 47 `mission_dialog`, 45 `scripted_effect` to 49 `scripted_cinematic_foley`). The full mapping with sound counts: [reference](notes/2026-12-05-sounds-reference.md#classes).

## What's left

| Item | State | Where |
|---|---|---|
| Adding tags to a retail base | `map::build` never writes the bytes after a pinned map's tag entries; `make_index_room` zeroes them. Whether the game needs them is unknown | `convert::make_index_room` |
| Header flags | bits 10 to 12 settled; nearly every retail sound also has bit 1, Halo 1's bits 0 and 1 are kept as they are | `gestalt`, `convert` |
| Scale gain at 0 | Halo 1 dialogue and impacts store 0 at scale 0, written as 0 dB; retail impacts use -64 dB. Which scale Halo 2 plays unscaled dialogue at is unchecked, so silence could mute dialogue | `convert` (`decibels`) |
| Pitch range `+4 = 0` form | 29,978 retail ranges; what `+6` holds is not interpreted | `gestalt` |
| Chunk size bit 31 | set on 6,904 retail chunks; meaning open | `gestalt` |
| Playback, scale, parameter fields | S; the dB, cents and half-cone conversions are untested in game | `convert` |
| Class 45 | holds the multiplayer announcer as well as scripted effects; the announcer starts through `0x189710`, whose table is the `Announcer` owner, so a start of class 45 is classified like a retail Halo 2 line; whether `scripted_cinematic_foley` mixes announcer lines well is unchecked | `class::to_h2` |
| Campaign loops in play | checked against the disc and by read-back; a converted level with every loop has not been played | `looping`, `campaign_cache.rs` |
| Gestalt index limits | range, permutation and chunk indices are 16 bits; a campaign base holds up to 19,963 chunks, so a whole Halo 1 level on top may not fit (`install_sounds` fails cleanly) | `convert::install_sounds` |
| Split voiced permutation chains | converted with a report; segment timing has no retail example | `convert` |
| Stored `snd!` for the per-build gestalt | on the owner's Blood Gulch image every Halo 1 sound's chain ends in local ADPCM chunks ([census](notes/2026-12-06-bloodgulch-store-sounds.md)); not heard in a run | `to_payload`, `level_sandbox` |
| Halo 1's global sounds in a store build | announcer, water, grenades, falling damage and the HUD alarms are Halo 1's; not heard in a run; flashlight, melee material and co-op teleport sounds stay Halo 2's | [global-sounds.md](global-sounds.md) |
| Shell casings | their `foot` converts; the casing particles do not reach a store build, so nothing lands | `h1-objects` particles |
| Footsteps, impacts and projectile responses of one Halo 2 material | Halo 1's "metal (hollow)" and "metal (thin)" both map to `hard_metal_thin`; the first's sounds and effects play for both. A difference between them is named in the object report (`arsenal::folded_foot_losses`, `folded_response_losses`), once per tag; a Halo 2 material for hollow metal would end it | `arsenal::responses_by_h2_material`, `Converter::foot` |
| A store-level sound census | done by hand for the census above; no command reports it | `h2 h1 store` |
| Halo PC's Ogg sounds | decode and convert (`an_ogg_sound_converts_to_xbox_adpcm`, synthetic stream); `plasma_cannon_overheat` not heard in a run | `decode::decode_ogg` |

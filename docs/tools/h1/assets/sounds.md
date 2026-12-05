# Halo 1 Xbox sounds (`snd!`) and the Halo 2 sound gestalt

Status: Built. Every sound of the owner's disc decodes and converts sample-identically; loops, promotion and mouth curves are converted; campaign loops are not yet played in a running game.
Code: `crates/tools/h1-assets/src/sounds/` (`h1`, `decode`, `convert`, `gestalt`, `looping`, `audit`, `store`), `crates/tools/h1convert/src/compact.rs`. Tests: `crates/tools/h1-assets/tests/sounds/` (`real_disc.rs`, `fields_disc.rs`, `looping_disc.rs`).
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

The mouth data reference at permutation `+0x54` holds the byte count, and its
virtual address at `+0x60` resolves in the Xbox tag data (the resource-file offset
at `+0x5c` is unused on Xbox). 34,315 permutations have mouth data; none have subtitles.

### Dialogue mouth curves (Built)

| | Halo 1 | Halo 2 |
|---|---|---|
| Data | one byte per 30 Hz tick, aperture, scaled by 1/255 (`0x2821f..0x2828d`); 1,038 a10 sounds hold 4,659 curves | extra-info resource: a descriptor (signed index at permutation `+5`) gives mouth offset and length, facial-sequence offset and length; sampler `0x218e50` |
| Consumer | unit aperture at `+0x298` (`0x3b7a0`); the pose update blends frame zero of the mode's slot-10 overlay with it (`0x3ee2a..0x3ee70`) | requested when the sound class enables lip sync (`0x18c630`); aperture at `+0x208` (`0x18c720`, `0x18c9b0`, `0x18ca20`); with no facial sequence the unit mixes its `talk` overlay at that aperture (`0x1cc150`, `0x112335..0x1123b5`) |

Conversion copies the curve bytes into the extra-info resource: the first locator
relocates the data buffer, the second the 16-byte descriptors, their indices spanning
all pitch ranges of the sound. An unvoiced permutation in a voiced sound gets a
zero-length entry; the facial-sequence length is zero because H1 supplies aperture
and an authored pose.

The resource keeps its owning `ugh!` datum through
installation, transplant and compaction. No campaign sound with mouth data uses a
split permutation chain; conversion reports one because its timing has no retail
example. Actor-bound H1 conversation lines already use the native biped sound
callback. `a10_dialogue_mouth_curves_reach_the_retail_resource_layout` (ignored)
compares every exported a10 curve through the installed sound.

## `snd!` header (`0xa4`)

| Offset | Field | Evidence |
|---|---|---|
| `00` | `u32` flags (bit 0 fit to ADPCM block size, bit 1 split long sound into permutations) | values 0..3 V; names S |
| `04` | `u16` class ("Classes") | V |
| `06` | `u16` sample rate: 0 22,050 Hz, 1 44,100 Hz | V |
| `08`, `0c` | `f32` minimum, maximum distance | S |
| `10` | `f32` skip fraction | S |
| `14` | `f32` x 2 random pitch bounds | S |
| `1c`, `20` | `f32` inner, outer cone angle, radians; `2pi` is no cone | S |
| `24`, `28`, `2c` | `f32` outer cone gain (linear), gain modifier, max bend per second | S |
| `3c`, `40`, `44` / `54`, `58`, `5c` | `f32` skip fraction, gain, pitch modifier at scale 0 / at scale 1 | S |
| `6c` | `u16` encoding: 0 mono, 1 stereo | V |
| `6e` | `u16` compression: 0 none, 1 Xbox ADPCM, 2 IMA ADPCM, 3 Ogg | V: only 1 |
| `70` | `snd!` reference: promotion sound | V: 258 set it |
| `80`, `84` | `i16` promotion count; ms credited per request | E `0x24eb5`, `0x24ed7` |
| `88`, `8c` | live promotion credit, last request time | E `0x24ec3..0x24f3a` |
| `98` | pitch ranges block | V |

### Impulse promotion (Built)

Halo 1 checks promotion once an impulse passes playback eligibility
(`0x26c7c..0x26c90`). `0x24ea0` subtracts elapsed mixer ms from the credit, floors
at zero and adds the duration at `+0x84`. A request goes through at or below
count x duration; above it the mixer resets the credit and retries with the datum at
`+0x7c` (`0x26e09..0x26e28`). A null datum rejects the request and keeps the decayed
credit; a count of zero bypasses the calculation. The looping playback path has no
promotion call.

Halo 2's `0x126ec0` promotion instead selects a range inside one sound (`0x218f10`).
A converted sound keeps the native header and gestalt with an appended rule: the
target datum, count, duration and two zero counter words. The hook
(`promotion::promote_source`, `crates/rewrites/sim-bridge/src/sim_sound/promotion.rs`)
runs on the sound table's start path after the gate and `0x126ec0`, before the
request is read, on the H2 mixer clock (`0x126a34`). A redirect starts the target
with no rule of the first sound's; a rate limit returns the allocator's no-sound
datum.

The installer follows each target to its source and assigns all datums before
installing fixups, which handles the retail cycles in the rock impact sounds.
Across the 23 playable maps: 253 redirect rules, 77 rate limits.
`every_retail_halo1_promotion_round_trips` (ignored) rebuilds them all; the boot
unit tests cover decay, threshold and rate limiting.

### Pitch range (`0x48`) and permutation (`0x7c`)

| Pitch range | Field | | Permutation | Field |
|---|---|---|---|---|
| `00` | name, 32 bytes | | `00` | name, 32 bytes |
| `20` | `f32` natural pitch | | `20`, `24` | `f32` skip fraction, gain (linear) |
| `24` | `f32` x 2 bend bounds | | `28` | `u16` compression (V: the sound's) |
| `2c` | `u16` actual permutation count | | `2a` | `u16` next permutation, `ffff` none |
| `3c` | permutations block | | `40`, `54`, `68` | samples, lip-sync, subtitle data refs (20 bytes) |

**Playable permutations (V):** the first *actual count* permutations of a range
start a sound; one whose `next` is set is continued by that permutation's samples
(10,807 of 72,558 continue another). `Sound::chains` follows them and refuses chains
that leave the range or loop. A playable permutation's samples are its chain's,
concatenated, always whole ADPCM blocks.

## Decoding

`decode::decode_chain` concatenates a chain and decodes it with `audio::adpcm::decode`
(64 samples per 36-byte block per channel, [sound.md](../../../formats/tags/sound.md));
`Pcm::wav` writes 16-bit PCM. `h2 h1 sound <iso|map> [map] <tag> --out DIR [--force]`
prints class, rate, channels, codec and ranges and writes each playable permutation
as `<tag>.r<range>p<permutation>.wav`.

**Census** (V, `every_h1_sound_decodes`): 15,698 sounds, 72,558 permutations, 61,751
playable, 23.0 hours, all decoded.

| Rate | Channels | Compression | Sounds | Hours |
|---|---|---|---|---|
| 22,050 | 1 | Xbox ADPCM | 14,567 | 18.40 |
| 22,050 | 2 | Xbox ADPCM | 677 | 0.52 |
| 44,100 | 2 | Xbox ADPCM | 454 | 4.14 |

No uncompressed, IMA or Ogg sound, and no 44,100 Hz mono. 53 sounds have more than
one pitch range (engines).

## The Halo 2 gestalt (`ugh!`)

[sound.md](../../../formats/tags/sound.md) describes the four blocks
`crates/formats/tags` reads. A converter rewrites the whole tag, so
`h1_assets::sounds::gestalt` knows all eleven. **V:** on all 30 Halo 2 maps the
model accounts for every byte once (`SoundGestalt::decode` refuses anything else)
and a rebuilt map decodes to the same model (`retail_gestalts_decode_and_rebuild`).

| Block | Stride | Contents | Evidence |
|---|---|---|---|
| 0 | `0x38` | Playback parameters, indexed by `snd!` `+6` | stride V, fields S |
| 1 | `0x14` | Scales, indexed by `snd!` `+0xb` | stride V, fields S |
| 2 | 4 | Import names: string IDs | V |
| 3 | 10 | Pitch range parameters (two padding bytes after an odd count are unzeroed on retail) | stride V, fields S |
| 4, 5 | 12, 16 | Pitch ranges, permutations | V |
| 6 | `0x34` | Custom playbacks; children at `+0x14` (`0x48`), `+0x1c` (`0x30`) | V by coverage |
| 7 | 1 | Runtime permutation flags, one bit per permutation | V |
| 8 | 12 | Chunks | V |
| 9 | `0x1c` | Promotions; children at `+0` (`0x10`), `+8` (4) | V by coverage |
| 10 | `0x2c` | Extra infos (lip sync); children at `+0` (none seen, refused) and `+0x18` (`0x10`); raw pointer `+8`, owner datum `+0x20` | V by coverage |

Children follow their parent's elements, depth first, the order `map::build` writes.

What a converted sound adds (Design, checked by read-back):

- **`snd!` (20 bytes):** flags, class, rate, encoding, compression (`1`), and indices:
  playback `+6`, first range `+8`, range count `+0xa`, scale `+0xb`, promotion `+0xc`
  (`ff`), custom playback `+0xd` (`ff`), extra info `+0xe` (`ffff`), max play time
  `+0x10` (ms of the longest permutation).
- **Flags:** Halo 1's bits 0 and 1 plus three the engine reads. `0x400` and `0x800`
  take minimum and maximum distance from the sound class instead of the playback
  element (E `0x00124fc0`, `0x00125010`, `0x0012ac20`); `0x1000` skips the cone
  (E `0x0012adc2`). **V (30 maps, 65,309 sounds):** a sound has `0x400` and `0x800`
  exactly when its playback distances are 0, and every sound has `0x1000`. A Halo 1
  distance of 0 is the class default (13,149 of 15,698), so it gets the class bits and
  every sound gets `0x1000`. Left clear, the engine raises the minimum to 0.001 and
  the gain is `min / distance` (E `0x0012aff0`), so a positioned sound is at -60 dB a
  world unit away (`distance_and_cone_flags_follow_the_retail_rule`,
  `tests/sounds/fields_disc.rs`).
- **Playback and scale:** one element each, shared with any identical existing one.
- **Import names:** each range and permutation name, interned as a string ID.
- **Per range:** a parameters element and a pitch range `{name, parameters, +4, +6,
  first permutation, count}`. **V:** with one permutation `+4 = 0`, `+6 = ffff`; with
  several, either `+4 = ffff` and `+6` a bit offset into block 7 (19,183 ranges, runs
  inside the block, none overlapping), or `+4 = 0` and a `+6` that is no such offset
  (29,978; not interpreted). The converter writes the first form: one fresh byte of
  block 7 per eight permutations.
- **Per playable permutation:** name, skip fraction (x 32767), gain (dB), index in the
  range, `+6` length in ms (`u16`, saturating), size and chunks. `+6` is the
  "language neutral time": on retail only 03a's dialogue (classes 19, 45 to 48) sets
  it. E `0x00218c60` returns it as the impulse's length in a campaign game with the
  byte at options `+0x134` set, else `0x00218ca0` works it out from the size; scripts
  read it through `sound_impulse_language_time` (`0x002a9fe0` to `0x0018a240`). A
  converted sound with `+6 = 0` would read as already over.
- **Chunks:** the samples as stored, cut every `0x7ff8` bytes (retail's streaming
  chunk size), each a raw resource. Bit 31 of a chunk's size is never set by us;
  6,904 of 310,088 retail chunks have it, none `0x7ff8` long.

**Field meanings (S).** Playback (`0x38`): min distance `00`, max `04`, skip fraction
`08`, max bend per second `0c`, gain base (dB) `10`, gain variance `14`, random pitch
bounds (`i16` cents x 2) `18`, inner and outer cone angle `1c`, `20`, outer cone gain
(dB) `24`, flags `28`, azimuth `2c`, positional gain `30`, first-person gain `34`.
Halo 1's whole cone angles are halved (retail omnidirectional is pi), linear gains
become dB, pitch multipliers cents. Scale (`0x14`): gain bounds (dB) `00`, pitch
bounds (`i16` cents) `08`, skip fraction bounds `0c`, from the scale-0 and scale-1
modifiers. Pitch range parameters (10): natural pitch, bend bounds, max gain pitch
bounds, all `i16` cents.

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
  (`ConvertedSound::to_payload`); the build makes the gestalt ([asset-store.md](../asset-store.md)).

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

The converter enumerates every `lsnd` in the level, builds the tracks and detail
sounds from the Halo 2 definition, converts each distinct `snd!` once, and writes the
original samples to local chunks in the level's `ugh!`. It keeps each loop as an
explicit root when rebuilding or pruning, since scripts, objects and BSP palettes can
all reference one datum.

**Disc evidence.** The ten campaign levels, a10 to d40, hold 50, 55, 47, 49, 62, 55,
35, 66, 51 and 78 loops; distinct sample spans run from 41.9 MiB (c20) to 104.2 MiB
(d40). Every populated track or detail reference resolves.

All ten leave continuous
damage empty. On a30, `vehicles\lifepod_entry\lifepod_entry` attaches
`sound\sfx\vehicles\lifeboat` to the object origin with no scale function; its track
plays `lifeboat_entry`. The other lifepod variants have no engine attachment.

**Engine evidence.** The header validator at `0x12289b` accepts up to 520 MiB and
calls `0x214ed0` for the lower per-type limit. Campaign slots 4 and 5 have a 280 MiB
capacity in the row at `0x448fc8`, read by the allocator (`0x2139d4`) and selector
(`0x214bd0`).

At boot `crates/extensions/game-core/src/campaign_cache.rs` takes the
largest converted campaign map installed across both asset variants and loose
overrides; for a level over 280 MiB it sizes both slots to the next whole MiB, up to
520 MiB, and gives that capacity to the validator for Halo 1 campaign headers. The
utility volume has room for both slots. A conversion over 520 MiB reports its
required size.

Tests: `two_unreferenced_loops_share_one_sample_and_keep_existing_datums` (synthetic);
an ignored campaign disc audit follows every source loop through the built tracks and
details and compares permutation bytes; the cache table and header selection have
their own synthetic and disc checks.

### Proof (V)

`converted_sounds_read_back_sample_identical` converts onto the Halo 2 beavercreek
map, builds it and reads every sound back through `tags::sound` and
`audio::adpcm::decode`. Every permutation's PCM equals the Halo 1 decode sample for
sample (nothing re-encoded), the max play time matches and the base's own sounds still
resolve.

| Source | Sounds | Permutations | Audio |
|---|---|---|---|
| beavercreek, every sound | 316 | 902 | 837.7 s |
| a30 dialogue (classes 19, 44, 46, 47; every 4th) | 257 | 1,283 | 1,669.2 s |

### Every sound of a built map (`h1_assets::sounds::audit`)

`audit(built, h1, retail)` follows every `snd!` of a built map through its gestalt as
the engine does: indices inside their blocks, no range without permutations, no
permutation without chunks, sizes the sum of their chunks in whole blocks, chunks
inside the file. A Halo 1 sound must have the header, elements and bytes
`convert_sound` makes; any other must equal the same-named sound of the base or a
donor. A sound with the wrong or too few bytes plays as a short repeating buzz.
`every_campaign_sound_plays_what_it_was_made_from` (h1campaign, `H1_LEVELS`, default
all ten) and `every_multiplayer_sound_plays_what_it_was_made_from` (h1convert,
`H1_MAPS`, default bloodgulch) run it; counts are in [notes/sounds.md](../notes/sounds.md).

a10's "repeated wurrrring" was a script, not the bytes: Halo 1's `(sleep -1)` did
nothing in Halo 2, so the continuous `dialog_flavor_captain` started eight lines every
tick. The converter keeps a `(sleep -1)` asleep until its `wake`
([campaign.md](../campaign/campaign.md), Sounds).
`level_loops_and_their_character` (`$H1_LEVEL`, default a10) prints each permutation's
length, RMS, zero crossings and difference-to-RMS ratio.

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

Halo 2's `0x126f60` updates the timer per rule; at `0x218f10` the rule supplies a
pitch range relative to the sound (`-1` selects range zero) and `0x219070` adds the
sound's first range.

The merge rebuilds ranges and permutations in source order, so a
rule still selects the same samples, and gives each copied sound its own timer block.
Invalid targets or timers and promotion indices outside the signed-byte range are
errors. On the 30 retail maps 231 of 65,309 headers are promoted, each with one
owner, one timer per rule and sound-relative targets inside its owner.
Tests: `native_promotion_selects_the_same_samples_after_its_sound_moves`,
`every_retail_sound_merges`.

**A gestalt cut to its sounds (`h1convert::compact`).** A map built from scratch keeps
only the `snd!` tags something reaches; `compact::gestalt` merges each, in index
order, into an empty gestalt and rewrites its header, placing promotion entries beside
the rebuilt ranges. `compact::entries` describes a sound's entries without indices so
a map and its cut compare sound by sound.

**A whole tree with its sounds (`h1_assets::sounds::transplant`).**
`transplant(schema, src, src_gestalt, root, dst_set, dst_gestalt)` runs
`tags::schema::transplant::transplant`, then merges every `snd!` the tree copied; the
caller installs the gestalt once (`SoundGestalt::install`). `MergeMap` maps import
names through the source string table into the set's (`TagSet::intern`) and copies
each local chunk or extra-info resource once per pointer; shared-cache pointers keep
their file selector.

The report counts sounds whose promotion entries came along. A
same-name promoted sound is reused only when its destination promotion entry matches;
otherwise the error names the donor map and sound. A gestalt already built in a set
reads back through `SoundGestalt::from_block` (the inverse of `to_block`), so it can
grow in more than one pass (donors first, then `h1campaign`'s script sounds).
Tests: `a_transplanted_tree_takes_its_sounds` (ignored; 04b's flood combat elite onto
05a, 42 sounds), `a_reused_donor_sound_must_keep_its_promotion`.

```sh
H2_DISC=disc/halo2.iso cargo xtask test --disc -p h1-assets
```

## Classes

Both games number classes in one list that Halo 2 extended, so most keep their number
(`class::to_h2`; V: tag paths on both discs match the names). Halo 1 classes Halo 2
lacks go to the nearest:

| Halo 1 | Sounds | Halo 2 |
|---|---|---|
| 15 slow_particle_impacts | 63 | 14 particle_impacts |
| 27 device_force_field | 10 | 28 device_machinery |
| 29 device_nature | 0 | 29 device_stationary |
| 30 device_computers | 31 | 28 device_machinery |
| 35 ambient_computers | 0 | 34 ambient_machinery |
| 39 first_person_damage | 115 | 50 game_event |
| 44 scripted_dialog_player | 913 | 47 mission_dialog |
| 45 scripted_effect (includes the multiplayer announcer) | 468 | 49 scripted_cinematic_foley |
| 46 scripted_dialog_other | 0 | 47 mission_dialog |
| 47 scripted_dialog_force_unspatialized | 33 | 48 cinematic_dialog |

Halo 2 classes with no Halo 1 source: projectile flyby, weapon melee and animation,
unit and vehicle animation, huge_ass, object looping, cinematic music, Cortana, UI.

## What's left

| Item | State | Where |
|---|---|---|
| Adding tags to a retail base | `map::build` never writes the bytes after a pinned map's tag entries; `make_index_room` zeroes them. Whether the game needs them is unknown | `convert::make_index_room` |
| Header flags | bits 10 to 12 settled; nearly every retail sound also has bit 1, Halo 1's bits 0 and 1 are kept as they are | `gestalt`, `convert` |
| Scale gain at 0 | Halo 1 dialogue and impacts store 0 at scale 0, written as 0 dB; retail impacts use -64 dB. Which scale Halo 2 plays unscaled dialogue at is unchecked, so silence could mute dialogue | `convert` (`decibels`) |
| Pitch range `+4 = 0` form | 29,978 retail ranges; what `+6` holds is not interpreted | `gestalt` |
| Chunk size bit 31 | set on 6,904 retail chunks; meaning open | `gestalt` |
| Playback, scale, parameter fields | S; the dB, cents and half-cone conversions are untested in game | `convert` |
| Class 45 | holds the multiplayer announcer as well as scripted effects; whether `scripted_cinematic_foley` mixes announcer lines well is unchecked | `class::to_h2` |
| Campaign loops in play | checked against the disc and by read-back; a converted level with every loop has not been played | `looping`, `campaign_cache.rs` |
| Gestalt index limits | range, permutation and chunk indices are 16 bits; a campaign base holds up to 19,963 chunks, so a whole Halo 1 level on top may not fit (`install_sounds` fails cleanly) | `convert::install_sounds` |
| Split voiced permutation chains | converted with a report; segment timing has no retail example | `convert` |
| Stored `snd!` for the per-build gestalt | payload round trip tested; a built map's sound reading back with its samples is unverified | `to_payload`, `level_sandbox` |

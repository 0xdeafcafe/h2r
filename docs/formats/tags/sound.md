# Halo 2 sound tags (`snd!`, `ugh!`)

Status: Built. Code: `crates/formats/tags/src/sound.rs`. Tests: `crates/formats/tags/src/sound_tests.rs`. Switch: none.

Implementation: `crates/formats/tags/src/sound.rs` (self-contained, hand-written fixed
codecs; not in `schema.rs`). Export and validation: `h2 sound` in
`crates/apps/h2-tools/src/sound.rs`. Evidence labels as in [map-format.md](../map/map-format.md):
**V** verified on the owner's retail disc, **E** corroborated by the engine's
own code (XBE disassembly), **S** unverified.
No map bytes, tag names or audio are committed; tests are synthetic.

```sh
cargo run -p cli --release -- sound mainmenu 'sound\ui\cursor1' --out DIR --disc disc/halo2.iso
cargo run -p cli --release -- sound --all 01b_spacestation --disc disc/halo2.iso   # validate, no files
cargo run -p cli --release -- sound --all mainmenu --out DIR                       # validate and write all
```

## Model

A retail Xbox `snd!` tag is **20 bytes**. All pitch/permutation/chunk data lives
in the map's single **`ugh!`** tag (sound cache file gestalt); each map has its
own, covering that map's `snd!` tags. Sample data is raw resource bytes outside
tag memory, addressed with the same top-two-bit file selector as bitmap LODs
(map-format.md, "Raw/shared resources"). Chains: `snd!` -> pitch ranges ->
permutations -> chunks -> bytes in current map / `mainmenu` / `shared` /
`single_player_shared`.

## Tables

| Table | Layout used | Evidence |
|---|---|---|
| `snd!` (0x14) | `+0` u16 flags, `+2` class, `+3` sample rate (0=22050, 1=44100, 2=32000), `+4` encoding (0 mono, 1 stereo, 2 codec), `+5` compression (0 BE PCM, 1 Xbox ADPCM, 2 IMA, 3 LE PCM, 4 WMA), `+6` u16 playback index, `+8` u16 first pitch range, `+0xa` u8 pitch range count, `+0xe` u16 extra info index (`ffff` none), `+0x10` u32 max play time | Names and enum values not covered below are **S**. **V**: rate 1 and 2 values consistent with every decoded duration; `+8/+0xa` chain to permutations whose chunk sizes sum exactly in all 4,000+ sounds of three campaign maps; `+0x10` is milliseconds (floor of longest permutation's duration; **V**, see below). **E**: engine builds 44.1 kHz ADPCM format (`0x0021e421..0x0021e454`). Class, flags, playback index, `+0xb..+0xe`: uninterpreted. |
| `ugh!` header (0x58) | Eleven `{count, address}` blocks (8 bytes each). Used: `[2]` import names, `[4]` pitch ranges, `[5]` permutations, `[8]` chunks, `[10]` extra infos (below). | Order **S**; strides **V** from pointer spacing between adjacent blocks (12, 16, 12) and the exact chunk-size sums. Block `[0]`, the playback rows (0x38), is read for the fields the engine reads (table below). Other blocks (scales 0x14, ...) are unread. |
| Import name (4), block `[2]` | u32 string ID of the map; a pitch range's and a permutation's u16 at `+0` index it (`Gestalt::import_name`) | **D**: where the sound builder writes them (`tag_writers::sounds::convert`). |
| Pitch range (12) | `+8` u16 first permutation, `+10` u16 count; `+0..+8` raw | Run bounds **V** (all indices in range, sums exact). Remaining fields raw. |
| Permutation (16) | `+5` i8 extra info descriptor (below), `+8` u32 encoded size, `+12` u16 first chunk, `+14` u16 chunk count; `+0..+5`, `+6..+8` raw | **V**: size == sum of its chunks' sizes for every permutation. **E**: the signed descriptor index picks a mouth-curve entry (`0x0018c720..0x0018ca20`, [sounds.md](../../games/h1/assets/sounds.md)). |
| Chunk (12) | `+0` raw pointer (selector in top 2 bits), `+4` size (bit 31 is a flag of unknown meaning, masked), `+8` runtime (0xffffffff) | **V**: all pointers+sizes lie within the selected file; selector values Local and Shared observed in campaign maps. Streaming chunks are 0x7ff8 bytes. |
| Playback row (0x38), block `[0]` | `+0`, `+4` f32 distances; `+0x10` f32 gain, dB; `+0x14` f32 gain spread, dB; `+0x18`, `+0x1a` i16 pitch bounds, cents (`tags::sound::Playback`) | **E**: the engine's reads (`0x124fc0`, `0x12ac20`, `0x218d30`, `0x125260`). The other bytes are unread. |
| Permutation gain and skip fraction | `+4` i8 gain, dB; `+2` i16 skip fraction over 32767 (`Permutation::gain_db`, `skip_fraction`) | **D**: where the sound builder writes them. No engine read is traced, so the layout is **unconfirmed**. |

## Extra infos and mouth curves

A dialogue sound's `snd!` names an element of the gestalt's block `[10]`
with its `+0xe` index (`ffff` is none): the sound's *extra info*, the
lip-sync resource. The element's raw pointer (`+8`, byte length `+0xc`)
holds one `hklb` resource, as the Halo 1 converter writes it and as
retail holds it (**V**, retail 01b; `crates/games/h1-assets`'s disc
tests read the same layout back):

- `+0x00` `hklb`; `+0x04` u32 the bytes from the first `crsr` to the end
  of the descriptors (`raw.len() - 0x1c`); `+0x08` u32 the curve data's
  length; `+0x10` u32 the descriptor count; `+0x18` the first `crsr`;
- the curve data follows it: zero or more jaw-aperture bytes per
  permutation, one per 30 Hz tick (the engine's sampler scales by 1/255,
  **E** `0x218e50`, [sounds.md](../../games/h1/assets/sounds.md));
- a second `crsr`, then the 16-byte descriptors: mouth offset (into the
  curve data), mouth length, facial-sequence offset and
  facial-sequence length. A permutation's signed `+5` byte picks its
  descriptor; a negative index and a zero mouth length are an unvoiced
  permutation. A facial sequence is per-track weight keys for the
  frames of a facial pose animation: an i16 track count, the version
  `0x096c`, a seconds-per-unit scale at `+0x0c`, then per track an i16
  key count and first key index, then the shared 4-byte keys (i16 time,
  i16 value × 0.0001). The engine keeps the 12 largest smoothed weights
  and blends those frames as overlays (**E** `0x10de40`, `0x10e530`;
  [the note](notes/2026-11-24-facial-sequences.md)). It is
  kept when a sound is given a mouth. A Halo 3 line brings one
  ([Mouths](../../games/h3/sound.md#mouths));
- `fklb` ends the resource.

The two locators that find the data and the descriptors are the element's
`+0x18` child block: 8 head bytes (`01 02 00 00 00 00 ff ff` for the
data, `00 02 08 00 08 00 10 00` for the descriptors), then the buffer's
byte length and its offset from the first `crsr`. `Gestalt::mouth_curve`
follows the locators, picks the descriptor and returns its span of the
data as the permutation's curve; a resource that is not an `hklb` block,
an index out of range or a span outside the data is an error naming it,
never a guess. Reading a curve needs no decoder and no executable, so it
works where the sound's audio cannot be read.

A permutation has one curve for its whole length, however many chunks its
audio is cut into (**V**: retail lines of up to 24 chunks).

### Giving a sound a mouth

`tag_writers::sounds::mouth::give` gives curves to permutations of a sound
the map has. Its audio, its chunks and its other fields stay.

```text
 snd! +0x8.. ranges ─► pitch range ─► permutation +5 ─► descriptor ┐
      +0xe extra info ─► gestalt [10] ─► hklb: curves │ facial │ descriptors
```

| Written | How |
|---|---|
| Pitch ranges and permutations | copied to the end of their blocks, since a row may be another sound's too, with each voiced permutation's `+5` byte set. The header points at the copies |
| Extra info | a new element and a new `hklb` resource, holding every curve and facial sequence the sound had and the ones it is given |
| Header `+0xe` | the new element |

A package gives them in a `.mouth.yaml` file (`sound_edit::mouths`), the
source of a `raw` patch of the sound or of a `sound` item with a `tag`:

```yaml
takes:
- range: 0          # the pitch range, 0 when left out
  permutation: 0    # the take in it, 0 when left out
  curve: [0, 12, 80]  # one a tick, 30 a second, 255 all the way open
```

A build cannot read the shared caches. A sound that has its mouths in one is
given all of them at once: the file says `whole: true`, has every take that
had a mouth, and beside a `curve` the take's `facial` sequence, as the bytes
the game has. With `whole`, the mouths the sound came with are not read, so a
take left out has none.

`workspace::import::give_mouths` reads it into the build. A take or a sound
that is not there is refused by name, and so is a take that is there twice.

A sound added or replaced with audio brings its own mouth: the `mouth` of
its `.sound.yaml`. A WAV put in by itself is given the mouth heard in it
when its class speaks (`workspace::importer`).

**Which sounds can have one.** The game moves a mouth to a sound only when:

| Rule | Where | Else |
|---|---|---|
| its class speaks | the class's row in `sncl` (`0x5c` each), flags `+8` bit 1. On the disc: 19 `unit_dialog`, 45 `cortana_mission`, 46 `cortana_cinematic`, 47 `mission_dialog`, 48 `cinematic_dialog`, and 44, which has no name (**V**; `workspace::import::SPOKEN_CLASSES`) | it is never read. An effect, music and the menus' own class have none |
| it is not told to use none | `snd!` flags bit 9, `dont_use_lipsync_data`. No sound on the disc has it on | it is never read |
| it has at most 128 permutations | the signed byte at a permutation's `+5` | refused |
| its curve is at most 32,768 ticks, 18 minutes | the game counts them in 16 bits | refused |
| the mouths it has are in the map being built, or the file has them all (`whole`) | a shared cache's bytes are not the build's to read | refused |

## Codec facts

- `Mono`/`Stereo` + `XboxAdpcm`: data is whole 36-byte (mono) / 72-byte (stereo)
  blocks. **V**: 0 of 52 (mainmenu), 16,196 (01b_spacestation), 3,842 (shared),
  16,860 (single_player_shared), 3,962 (zanzibar) permutations are not whole blocks.
- `Encoding::Codec` (value 2) is **not** Xbox ADPCM despite compression byte 1 on
  two sounds: the data begins with the ASF header GUID (`30 26 b2 75 8e 66 cf 11`),
  i.e. WMA in ASF. 480 further sounds in the multiplayer/shared maps are
  `Wma`+`Codec`. `h2 sound` decodes the retail WMAv2 profiles to PCM WAV,
  loading codec tables from the owner's verified `default.xbe` on `--disc`.
  See [wma.md](../../platform/wma/wma.md) for the clean-room provenance and the oracle comparison
  (within 1 LSB, apart from rare 2-LSB float-rounding differences).

## Samples per Xbox ADPCM block: 64, not 65 (**V**, **E**)

1. Engine. Reproduce with `h2 disasm <iso> 21e410 40` (the helper that fills
   the 18-byte format structure for the sound buffers; `[esi]` is the format):

   ```text
   0x0021e421  mov word ptr [esi],69h        ; wFormatTag = XBOX ADPCM
   0x0021e426  mov word ptr [esi+0Eh],4      ; wBitsPerSample = 4
   0x0021e443  mov [esi+2],ax                ; nChannels (helper result)
   0x0021e447  mov dword ptr [esi+4],0AC44h  ; 44100 Hz
   0x0021e44e  mov word ptr [esi+10h],2      ; cbSize = 2
   0x0021e454  mov word ptr [esi+12h],40h    ; wSamplesPerBlock = 64
   0x0021e45a  lea eax,[eax+eax*8]           ; channels*9 ...
   0x0021e45d  shl eax,2                     ; ... *4 = channels*36 = nBlockAlign
   0x0021e460  mov [esi+0Ch],ax
   ```

2. Disc. `h2 sound --all <map> --check-durations --disc <iso>` prints, for the
   sounds that decode as plain ADPCM, how many tags have `max_play_time` equal to
   the floor-ms duration of their longest permutation under 64 and under 65
   samples/block. Counts obtained:

   | Map | 64/block | 65/block |
   |---|---|---|
   | mainmenu | 33/35 | 0/35 |
   | 01b_spacestation | 4027/4173 | 0/4173 |
   | shared | 693/833 | 0/833 |
   | single_player_shared | 4013/4181 | 0/4181 |
   | zanzibar | 696/845 | 0/845 |

   Exemplar: 17,496 bytes of stereo = 243 blocks; 243*64 = 15,552 frames = 352.7
   ms and the tag says 352; 65 would give 358 ms.
3. The sounds that do not match under 64 (146 of 4173 in 01b) also never match
   under 65. The two mainmenu cases show both directions (a tag longer than its
   data; a tag shorter than data it shares with another sound). The counts show
   the mismatches do not support 65; they do not by themselves explain why those
   tags differ (not investigated further).
4. Block-boundary discontinuity is weakly informative: mean |step| at a boundary
   over interior mean is 0.995 to 1.004 under the 64 reading and 1.016 to 1.029
   under the 65 reading (13.4 million boundaries in 01b); printed by the same flag.

Verdict: 64 samples per block per channel; `SamplesPerBlock::Hardware64` is right.

## Writing a sound

A `sound` item of a package with a `tag` is written as a `snd!`
(`workspace::import`; [studio-redesign.md](../../apps/studio/studio-redesign.md),
"Contents"). The clip's rate is mapped to the nearest of 22,050, 32,000 and
44,100 Hz that is not below it (`+3` 0, 2, 1) and resampled to it, the
channel count is `+4` (0 mono, 1 stereo), and `+5` is 1: Xbox ADPCM in
whole blocks (`audio::adpcm::encode`: each block's header sample is its
first frame and the next 63 are 4-bit codes, as read above).

The bytes are
cut at 0x7ff8 (910 mono or 455 stereo blocks) into chunks, each a raw
resource aligned to 0x200. The sound has one pitch range, of one
permutation for the WAV and one for each its sidecar lists: the gestalt rows
are a playback of zeros (the flags `0x400`,
`0x800` and `0x1000` take both distances from the class and drop the cone),
a scale with both multipliers 1.0, the range, the permutation (its
size the sum of its chunks, its length in milliseconds at `+6`) and its
chunks, all appended after the rows the gestalt held, so no existing index
moves. `+0x10` is the floor of the clip's length in milliseconds, as read
above. It is given an extra info when it has a mouth ("Giving a sound a
mouth"), never a promotion or a custom playback.

## `h2 sound` behaviour

- Output is always `<tag path>.r<range>p<permutation>.wav`, including retail
  WMAv2, in one scheme for single and bulk export, so names cannot collide.
- Files are never overwritten unless `--force`; only regular files are replaced.
  Directories below `--out` are created one level at a time and refused if they
  are symlinks, and files use exclusive creation, so output cannot leave `--out`
  through a symlink (`crates/apps/cli-common/src/safe_out.rs`; it cannot defend against a
  concurrent process rewriting the tree).
- `--all` exits non-zero if any sound fails, including an ASF/WMAv2 decoding
  failure or a missing/unrecognized XBE needed for the runtime tables.
- WAV sizes are checked against the RIFF 4 GiB limit before writing.
- Aliased metadata is bounded: at most 4096 permutations and 65,536 chunk
  references per sound, 256 MiB per permutation, and every chunk is checked
  against its resource file's length before any buffer is allocated.

## Output checks

Decoded WAVs (16-bit PCM) for a UI click (stereo 44.1 kHz), mono loop, and mono
32 kHz dialogue have: frame counts divisible by 64, duration equal to the tag's
floor-ms value (to rounding), no NaN (integer path), peaks well under full scale
(clipping fractions in whole-map runs are at most 6.3 percent of samples in loud
permutations, none in the three exemplars beyond 2 of 46,848 samples).

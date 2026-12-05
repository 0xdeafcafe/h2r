# XMA2 decoding

Status: Partly built. Decodes mono, stereo and interleaved multi-stream audio; 5.1 is not checked on real data. Open items are in [import.md](../../tools/h3/import.md), "What's left".
Code: `crates/formats/xma/src/lib.rs` (`decode`, `Decoder`). Tests: `crates/formats/xma/src` unit tests, `crates/formats/xma/tests/disc.rs`, `crates/formats/xma/tests/ffmpeg_oracle.rs`.
Switch: none.

`xma` turns XMA2, the Xbox 360's audio format, into interleaved PCM in
[-1, 1]. Halo 3 stores its sounds this way in the maps' resource pages.
The caller supplies what the container knows (channels, sample rate); the
packets carry the rest.

```mermaid
flowchart LR
  P[2048-byte packets] --> S[FrameSplitter<br/>frames across packets]
  S --> F[FrameDecoder<br/>one per stream]
  F --> T[trims] --> I[interleave streams] --> PCM[Pcm f32]
```

## How it works

| Stage | Code | What it does |
|---|---|---|
| Packet | `packet::PacketHeader`, `packet::FrameSplitter` | 32-bit header: frame count (6), first frame bit offset (15), metadata (3), skip count (8). Frames run on into the stream's next packet; the offset must agree with the frame lengths. |
| Streams | `Decoder::push_packet` | A stream takes a packet, then skips `skip` packets of other streams. Streams are stereo pairs, the last one mono when the channel count is odd. A packet no skip count reaches is block padding and must carry no frames. |
| Frame | `frame::FrameDecoder::decode` | 15-bit length, tiling, post-process matrix and gain bits (skipped), trim fields, then subframes until every channel has 512 samples. The frame ends with one spare bit and a "more frames" bit. |
| Tiling | `FrameDecoder::read_tiling` | Subframes of 512, 256 or 128 samples per channel, shared or per channel. |
| Subframe | `FrameDecoder::decode_subframe` | Fill bits, channel groups (mid/side per band), quantiser step and per-channel modifiers, scale factors, coefficients. |
| Scale factors | `read_scale_factors` | First subframe of a frame: start value plus coded differences. Later: the last factors mapped to the new band layout, plus run-level corrections. |
| Coefficients | `read_coefficients` | Magnitudes four, two or one at a time with signs, then run-level pairs once zero runs grow. |
| Transform | `transform::HalfImdct`, `overlap` | Band gain `10^((step - (max - sf) * sf_step) / 20)`, DCT-IV through an N/2 complex FFT, sine-window overlap over the shorter of two neighbouring blocks. |
| Trim | `Decoder::push_packet` | The first frame's start trim (512) and the last frame's end trim are cut from the output. |

Band edges come from 28 fixed frequencies and a nominal rate: the next of
24, 32, 44.1 or 48 kHz at or above the stream's rate.

## Interfaces

```rust
let pcm = xma::decode(&bytes, &xma::Format { channels: 2, sample_rate: 44_100 })?;
let wav = pcm.to_wav(); // 16-bit PCM

let mut d = xma::Decoder::new(&format)?;   // packet at a time
d.push_packet(&packet)?;                    // 2048 bytes
let samples = d.take_samples();
```

`Decoder::frames_decoded` and `Decoder::trims` give the raw frame count
and the trim fields, so a caller can line up a container's sample counts.

## Halo 3 sounds

Where a sound's XMA2 bytes sit in a Halo 3 map, as `tests/common/mod.rs`
and `h3map::sound` read them (offsets from Assembly's Halo 3 layouts, its
u16 chunk size and u16 pitch range halves corrected). The import that
decodes and stores them is [sound.md](../../tools/h3/sound.md).

| Step | Fields |
|---|---|
| `snd!` | codec index (byte), pitch range index (i16) |
| `ugh!` codec (3 bytes) | sample rate index, channel layout (0 mono, 1 stereo, 2 four channels, 3 5.1), compression |
| `ugh!` pitch range | u32: first permutation (bits 0-19), count (bits 20-25), required count (bits 26-31) |
| `ugh!` permutation | sample size, first chunk, chunk count |
| `ugh!` chunk | offset and size (low 24 bits; the top byte is flags, 0x20 first and 0x40 last seen) in the sound's resource, XMA buffer start and end (samples) |
| resource | segment: its primary part then its secondary part, each in a page (Deflate or stored) of the map or a shared map, each as long as the `play` sizes table entry its size index names (`MapSet::segment_bytes`) |

A permutation's chunks joined are one XMA2 stream.

## Rules and limits

- Input is a whole number of 2048-byte packets; anything else is
  `Error::Length` or `Error::PacketSize`.
- A frame whose bits do not add up (length field, frame end, packet
  offsets) is an error, not skipped.
- The channel-transform bit, the "reserved" subframe bit and the unknown
  stereo transform type are `Error::Unsupported`; XMA streams have not
  been seen to set them.
- No seeking: a stream decodes from its first packet.

## Provenance

The bitstream layout was learnt from reading FFmpeg's `wmaprodec.c`
(LGPL); this crate is our own code, not a translation. The code tables in
`crates/formats/xma/src/tables.rs` (band frequencies, prefix-code lengths
and symbols, run and level values) are format constants taken as data
from FFmpeg's `wmaprodata.h`, each book checked to be a complete prefix
code. So the crate is LGPL-2.1-or-later (`crates/formats/xma/COPYING.LGPL`,
credited in `THIRD_PARTIES.md`); nothing else in the repository is. No leaked-build-derived source was used.

## Evidence

| Fact | Label | Source |
|---|---|---|
| Output equals FFmpeg's XMA2 decoder on guardian.map sounds, offset 64 samples | S | `tests/ffmpeg_oracle.rs` checks it |
| Every local guardian.map permutation decodes; frames, trims and chunk sample counts agree | S | `tests/disc.rs` checks it |
| Chunk buffer ends sum to the decoded samples less the end trim; sample size is that less the first chunk's buffer start | S | `tests/disc.rs` checks it |
| Sample rate index 1 is 44.1 kHz | S | the band layout parses only at the 44.1 and 48 kHz nominal rates; a game run would settle it |
| Channel layout byte: 0 mono, 1 stereo, 2 four channels as two stereo streams | S | `tests/disc.rs` decodes all three; 3 as 5.1 is supposed |
| DCT-IV, half IMDCT and overlap | Test | `transform::tests` |
| Prefix codes, bit reader, packet header, frame splitting | Test | `huffman::tests`, `bits::tests`, `packet::tests` |

## Not verified

- Where playback starts. The bitstream trims 512 samples, FFmpeg drops
  576, and the game's chunk "buffer start" is a third, smaller value.
- 5.1 sound (three streams); four-channel sounds show the skip-count
  order and the empty padding packets between a stream's packets.
- Sounds stored in shared.map and mainmenu.map, and campaign maps.
- Sample rates other than 44.1 kHz.

## Related

- [sound.md](../tags/sound.md): Halo 2's sound tags.

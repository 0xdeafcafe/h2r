# XMA2 decoding

Status: Partly built. `xma` turns XMA2, the Xbox 360's audio format, into interleaved PCM in [-1, 1]; decodes mono, stereo and interleaved multi-stream audio. 5.1 is not checked on real data. Halo 3 stores its sounds this way ([sound.md](../../games/h3/sound.md)); open items are in [import.md](../../games/h3/import.md), "What's left".
Code: `crates/formats/xma/src/lib.rs` (`decode`, `Decoder`). Tests: `crates/formats/xma/src` unit tests, `tests/disc.rs`, `tests/ffmpeg_oracle.rs`.
Switch: none. Evidence: [notes/2026-12-05-xma-evidence.md](notes/2026-12-05-xma-evidence.md).

The caller supplies what the container knows (channels, sample rate); the packets carry the rest.

```mermaid
flowchart LR
  P[2048-byte packets] --> S[FrameSplitter<br/>frames across packets]
  S --> F[FrameDecoder<br/>one per stream]
  F --> T[trims] --> I[interleave streams] --> PCM[Pcm f32]
```

| Stage | Code | What it does |
|---|---|---|
| Packet | `packet::PacketHeader`, `FrameSplitter` | 32-bit header: frame count (6), first frame bit offset (15), metadata (3), skip count (8); frames run into the next packet; offset must match frame lengths |
| Streams | `Decoder::push_packet` | A stream takes a packet, then skips `skip` packets of others; stereo pairs, the last mono if odd; an unreached packet is padding and must carry no frames |
| Frame | `frame::FrameDecoder::decode` | 15-bit length, tiling, post-process matrix and gain bits (skipped), trims, subframes until 512 samples a channel; ends with a spare bit and a "more frames" bit |
| Tiling | `FrameDecoder::read_tiling` | Subframes of 512, 256 or 128 samples, shared or per channel |
| Subframe | `FrameDecoder::decode_subframe` | Fill bits, channel groups (mid/side per band), quantiser step, per-channel modifiers, scale factors, coefficients |
| Scale factors | `read_scale_factors` | First subframe: start value plus differences; later: last factors mapped to the new bands plus run-level corrections |
| Coefficients | `read_coefficients` | Magnitudes four, two or one at a time with signs, then run-level pairs |
| Transform | `transform::HalfImdct`, `overlap` | Band gain `10^((step - (max - sf) * sf_step) / 20)`, DCT-IV by N/2 complex FFT, sine-window overlap over the shorter neighbour |
| Trim | `Decoder::push_packet` | Bitstream start and end trims. `decode_with_start` accepts a container start within each stream’s first frame and keeps the end trim |

Band edges come from 28 fixed frequencies and the next nominal rate (24, 32, 44.1 or 48 kHz) at or above the stream's.

```rust
let pcm = xma::decode(&bytes, &xma::Format { channels: 2, sample_rate: 44_100 })?;
let wav = pcm.to_wav(); // 16-bit PCM

let mut d = xma::Decoder::new(&format)?;   // packet at a time
d.push_packet(&packet)?;                    // 2048 bytes
let samples = d.take_samples();
```

`Decoder::frames_decoded` and `Decoder::trims` give the raw frame count and trim fields to line up a container's sample counts.

## Halo 3 sounds

Where a sound's XMA2 bytes sit, as `tests/common/mod.rs` and `h3_map::sound` read them (Assembly's layouts, u16 chunk size and u16 pitch range halves corrected). The import is [sound.md](../../games/h3/sound.md).

| Step | Fields |
|---|---|
| `snd!` | codec index (byte), pitch range index (i16) |
| `ugh!` codec (3 bytes) | sample rate index, channel layout (0 mono, 1 stereo, 2 four, 3 5.1), compression |
| `ugh!` pitch range | u32: first permutation (bits 0-19), count (20-25), required (26-31) |
| `ugh!` permutation | sample size, first chunk, chunk count |
| `ugh!` chunk | offset and size (low 24 bits; top byte flags, 0x20 first, 0x40 last seen) in the resource; XMA buffer start and end (samples) |
| resource | segment: primary then secondary part, each in a page of the map or a shared map, as long as the `play` sizes entry (`MapSet::segment_bytes`) |

A permutation's chunks joined are one XMA2 stream.

## Rules and limits

- Input is whole 2048-byte packets, else `Error::Length` or `Error::PacketSize`.
- A frame whose bits do not add up is an error, not skipped.
- A stream's first packet may start with the tail of a frame whose start is not in the buffer (Halo 3 cuts some footstep and crash permutations out of a longer stream): the bits before its first frame offset are skipped (`FrameSplitter::push`). Once a frame is carried over, the next packet's offset must match it, else `Error::PacketSync`.
- The channel-transform bit, the "reserved" subframe bit and the unknown stereo transform type are `Error::Unsupported` (not seen set).
- No seeking: a stream decodes from its first packet.

## Provenance

The bitstream layout was learnt by reading FFmpeg's `wmaprodec.c` (LGPL); the crate is our own code. The tables in `crates/formats/xma/src/tables.rs` (band frequencies, prefix-code lengths and symbols, run and level values) are format constants taken as data from FFmpeg's `wmaprodata.h`, each book checked complete. The crate is LGPL-2.1-or-later (`crates/formats/xma/COPYING.LGPL`, `THIRD_PARTIES.md`); nothing else in the repository is. No leaked-build-derived source was used.

## Evidence

[notes/2026-12-05-xma-evidence.md](notes/2026-12-05-xma-evidence.md): each claim with its label and test.

## Not verified

- Where playback starts: the bitstream trims 512 samples, FFmpeg drops 576, the game's chunk "buffer start" is a smaller third value.
- 5.1 (three streams); four-channel skip-count order and padding packets.
- Sounds in `shared.map`, `mainmenu.map`, campaign maps; sample rates other than 44.1 kHz.

## Related

- [sound.md](../tags/sound.md): Halo 2's sound tags.

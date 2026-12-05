# xma

A pure-Rust XMA2 decoder: Xbox 360 audio packets to interleaved `f32`
(or `i16`) PCM, mono and stereo streams, several streams for more
channels.

## Where it sits

Domain `formats`; depends on nothing in the workspace. The Halo 3 import
uses it for the sounds in a map's resource pages.

## Layout

- `src/lib.rs`: `decode`, `Decoder` (packet at a time), `Format`, `Pcm`.
- `src/packet.rs`: the packet header and frames across packets.
- `src/frame.rs`: one stream's frame decoder (tiling, scale factors,
  coefficients, stereo, transform, overlap).
- `src/transform.rs`: DCT-IV, half inverse MDCT, sine-window overlap.
- `src/huffman.rs`, `src/tables.rs`: code books and the format's tables.

## Tests

`cargo xtask test -p xma`. Unit tests use synthetic data. `tests/disc.rs`
and `tests/ffmpeg_oracle.rs` read Halo 3's guardian.map from
`disc/halo3.iso` and skip without it; the oracle also skips without
`ffmpeg` on `PATH`.

## Docs

- [docs/formats/xma/xma.md](../../../docs/formats/xma/xma.md)

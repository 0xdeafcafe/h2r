# bink-hle

Runtime overrides for the statically linked Bink 1.x player in Halo 2.
Skip mode replaces the engine's movie-start wrapper with a stub that starts
nothing. With the `playback` feature, a movie source selects playback
instead: the disc's own `.bik` files are decoded in Rust, a frame at a
time, and the override feeds frames and audio into the player's state.

## Where it sits

Domain `platform`; it depends on `audio`, `runtime`, `timeline`, the
`infinitier_bik_decoder` crate (GPL-3.0-or-later: binaries linking it are
GPL-3.0-or-later) and, with `transcode`, `movies`. `boot`, `game` and
`web-runtime` register it.

## Layout

- `src/addr.rs`: the engine addresses it hooks.
- `src/bik.rs`: `BikSource` and `BikStream`, the disc's `.bik` decoder.
- `src/select.rs`: the transcodes' mode and the platform decoder.
- `src/playback.rs`: `BinkHle`, the playback override.
- `src/source.rs`, `src/audio_out.rs`: movie sources and audio output
  through the mixer.
- `src/avfoundation.rs`: the macOS decoder for transcodes.

## Features

- `playback` (default): movie playback from the disc; pulls in `audio` and
  the `.bik` decoder. Builds for wasm32.
- `transcode` (default): the fallback for transcodes from `h2 movies`;
  pulls in `movies` and the platform decoder. Native only.

## Tests

`cargo xtask test -p bink-hle -E 'all()'`. `tests/bik.rs` reads
`intro_60.bik` and `attract_60.bik` from the retail disc when it is present
(`H2_ISO`, `H2_DISC` or `disc/halo2.iso`). `tests/xbe_pins.rs` and one test
in `tests/synthetic.rs` are `#[ignore]`d: they check the hooked addresses
against the retail binary and need `H2_XBE` set to your own `default.xbe`.

## Docs

- [docs/platform/bink-hle/bink-hle.md](../../../docs/platform/bink-hle/bink-hle.md)
- [docs/formats/movies/movies.md](../../../docs/formats/movies/movies.md)

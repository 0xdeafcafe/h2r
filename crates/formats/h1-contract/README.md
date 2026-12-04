# h1-contract

The names both Halo 1 halves share: what the converters write into a
converted map and what the game's Halo 1 hooks read back from guest
memory. It holds only names, offsets, markers, slot tables and small
layout types, so the in-game half needs no converter crate.

## Where it sits

Domain `formats`; it depends on `map`. `h1convert`, `h1campaign` and
`h1-assets` (in `crates/tools`) write what it names, and `boot` and `game`
read it. The converters re-export each item from the module it was written
beside.

## Layout

- `src/campaign.rs`, `src/cinematics.rs`: campaign and cinematic contracts.
- `src/hud.rs`, `src/hud_builtins.rs`: HUD layouts and built-in names.
- `src/script_fields.rs`, `src/unit_builtins.rs`: script slots and
  function names.
- `src/shader.rs`: shader markers.
- `src/shaders/`: one reader per Halo 1 shader group (`senv`, `soso`,
  `sotr`, `schi`/`scex`, `swat`, `sgla`, `smet`, `spla`): offsets, blocks,
  reference slots and typed fields, shared by the converter, the renderer
  and Studio.

## Tests

`src/shaders/tests.rs` reads invented tags. `tests/disc.rs` (ignored) reads
every shader tag of the Halo 1 disc (`$H1_ISO`) and of Custom Edition maps
(`$H1_CE_DIR`): `cargo xtask test -p h1-contract --disc -E 'test(shader)'`.
The other modules are checked by the converters and hooks that use them.

## Docs

- [docs/dev/crate-structure.md](../../../docs/dev/crate-structure.md)
- [docs/tools/h1/campaign/text.md](../../../docs/tools/h1/campaign/text.md)
- [docs/extensions/h1-runtime/script-builtins.md](../../../docs/extensions/h1-runtime/script-builtins.md)

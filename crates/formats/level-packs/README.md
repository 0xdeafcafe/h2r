# level-packs

The per-level files our bakes write and the game reads: the `.h2lm`
lightmap bundle (`lightmap_bundle`), the `.h2tp` texture pack
(`texture_pack`), the water pack (`water_pack`) and the relight pages
(`relight`). They were part of `content`; they live apart so a change here
does not rebuild the crates that only read map packages.

## Where it sits

Domain `formats`. It uses `content-hash` for digests and no other crate in
the workspace. `native-render`, `h3-render`, `game-render`, `h3-convert`,
`light-bake` and the `cmd-h1`, `cmd-live` and `cli` commands read or write
these files.

## Tests

`cargo xtask test -p level-packs`. The tests build synthetic levels.

## Docs

- [GPU lightmaps](../../../docs/engine/native-render/lighting/gpu-lightmaps.md)
- [Halo 3 materials](../../../docs/games/h3/materials.md)

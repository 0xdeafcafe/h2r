# level-read

The game's own levels off the owner's disc, for the tools that build with them (buildings, ready-made structures, palettes).

## Where it sits

`tools` domain. Depends on `editor-core` for the disc, `level-geo`, `tags` and `scenario-core` for the geometry, and hands `building-kit` its `Structure`. The command (`h2-tools`) and Studio call it; the crates it reads for open no file themselves.

## Layout

- `src/building.rs`: `level`, a level's structures with their materials, rooms, doorways and placed objects.
- `src/palettes.rs`: `read`, everything the maps place and the levels' loose rocks and plants, as `level_palettes::Catalogue`, telling its caller how far it is.
- `src/chunks.rs`: `Ready`, a building style's structures cut out, closed and kept in a cache folder, for the command and Studio.
- `src/pack.rs`: the player's pack of structures: `cut` from a level, `finish` the package, `add` what a map is about to use.
- `src/looks.rs`: `Looks`, the colour and the picture of a level's materials, and `keep`, which writes one.
- `src/side_by_side.rs`: several maps read at once, as many as the caller says.

## Tests

`cargo xtask test -p level-read`. All on invented placements, faces and bytes; no disc.

## Docs

- [apps/studio/building-tool.md](../../../docs/apps/studio/building-tool.md)
- [apps/studio/level-palettes.md](../../../docs/apps/studio/level-palettes.md)
- [apps/studio/structure-pack.md](../../../docs/apps/studio/structure-pack.md)

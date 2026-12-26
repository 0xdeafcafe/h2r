# level-read

The game's own levels off the owner's disc, for the tools that build with them (buildings, ready-made structures, palettes).

## Where it sits

`tools` domain. Depends on `editor-core` for the disc, `level-geo`, `tags` and `scenario-core` for the geometry, and hands `building-kit` its `Structure`. The command (`h2-tools`) and Studio call it; the crates it reads for open no file themselves.

## Layout

- `src/building.rs`: `level`, a level's structures with their materials, rooms, doorways and placed objects.

## Tests

`cargo xtask test -p level-read`. All on invented placements and faces; no disc.

## Docs

- [apps/studio/building-tool.md](../../../docs/apps/studio/building-tool.md)

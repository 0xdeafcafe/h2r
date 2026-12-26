# structure-pack

Whole, ready-made structures (a base, a tower, a bridge) cut from a level's own geometry, with no UI: the recipe file that says which and where, the finder that proposes them for a person to judge, and the cut that takes one out.

## Where it sits

`tools` domain. Depends on `building-kit` for the level it is handed (`Structure`), `pathfind` for roofed rooms (`pathfind::interior`) and `game-markers` for a convex outline. It reads no file and starts no thread: the caller decodes a structure BSP and hands in a `Level`. It builds for wasm32.

## Layout

- `recipes/structures.toml`: every level's title and style, and the structures a person has accepted. Our own words and numbers only.
- `src/recipe.rs`: `Recipes`, `Recipe`, `Volume`: reading, checking and writing the file.
- `src/level.rs`: `Level`, one structure BSP as this crate is handed it.
- `src/matter.rs`: `Matter`, what a face is made of, from its material's name.
- `src/volume.rs`: `Convex`, and splitting a face where a volume's side crosses it.
- `src/take.rs`: `take`, a recipe's faces out of a level, with every edge the cut made.
- `src/plan.rs`: a level seen from above as a grid: distances, regions and outlines.
- `src/find.rs`: `find`, `choose` and `number`: the proposals.

## Tests

`cargo xtask test -p structure-pack`. All on invented meshes; no disc.

## Docs

- [apps/studio/structure-pack.md](../../../docs/apps/studio/structure-pack.md)

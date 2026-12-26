# building-kit

The core of Studio's building tool, with no UI: a level's own geometry cut into surfaces and put together into modules (a stretch of wall, a doorway, a flight of stairs), each with a role and its joins measured, the search for the modules that close a join, the maker that fills a drawn plan with them, and the checks on what stands.

## Where it sits

`tools` domain. Depends on `mesh-edit` for its vector helpers and nothing else of the workspace. It reads no file: the caller decodes a structure BSP and hands in a `Structure`. It builds for wasm32.

## Layout

- `src/structure.rs`: `Structure`, the faces, materials and door openings a level is handed in as.
- `src/style.rs`: `Style`, the levels a building's modules may come from.
- `src/cut.rs`: faces to fragments: creases, materials, rooms, flights of steps, small patches.
- `src/profile.rs`: a fragment's rim as `OpenEdge`s.
- `src/role.rs`: `Role`, decided from measurements.
- `src/pieces.rs`: `Piece`, `PieceId` and `Library::read`.
- `src/group.rs`: flat patches put together into modules, and whether each has a body.
- `src/modules.rs`: `Module`, `Join`, the kinds that repeat and the angles a style uses.
- `src/fit.rs`: `Target`, `fit`, `fits`, the grades and the refusals.
- `src/plan.rs`: `Plan`, the `building.yaml` a person draws, and what is wrong with it.
- `src/need.rs`, `src/cells.rs`: a plan as flat sheets of cells to close.
- `src/form.rs`: a module as a stretch of wall, of floor or of stairs, and where it stands on a sheet.
- `src/make.rs`: `generate` and `vary`: a plan filled, with its `Gap`s and `Seam`s.
- `src/check.rs`: `check`: gaps, blocked doorways and stairs, rooms no way leads to, pieces of another style, too many faces.
- `src/edge.rs`: which pieces close one open edge, for `structure-pack`'s holes.
- `src/report.rs`: `Report`, a library in numbers, and the modules a picture sheet shows. `h2 building report` prints it for the disc.
- `src/fixtures.rs`: invented meshes for the tests.

## Tests

`cargo xtask test -p building-kit`. All on invented meshes; no disc.

## Docs

- [apps/studio/building-tool.md](../../../docs/apps/studio/building-tool.md)

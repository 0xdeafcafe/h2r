# path-array

The maths of Studio's curve tool: a bezier path with a recipe, and the placements of one piece (or several, alternating) fitted along it. Pure, with no Studio types.

## Where it sits

`tools` domain. Depends only on `serde`. The recipe (`PathRecipe`) is a serialisable value Studio stores beside the group it produced; `PathRecipe::place` turns it into a `Layout` of `Placement`s (position, forward, up, piece index).

## Layout

- `src/vec.rs`: `Vec3` helpers and rotations.
- `src/bezier.rs`: `Cubic`.
- `src/curve.rs`: `Curve` (segments, arc-length table, rotation-minimising frames, tilt and scale) and `Frame`.
- `src/recipe.rs`: `PathRecipe`, `ControlPoint`, `Spacing`, `Align`, `Placement`, `Layout`, `PathError`.
- `src/fit.rs`: `PathRecipe::place`, the piece fitting.
- `tests/`: a straight line, a closed loop, a figure of eight, tilt and scale, fitting options, the serde shape.

Design: [docs/tools/path-array/studio-path-tool.md](../../../docs/tools/path-array/studio-path-tool.md).

# Studio's curve tool: the path maths

Status: Partly built. The maths crate is built; the `[path]` tool, the `path.*` API and the Level and Forge targets are design.
Code: `crates/tools/path-array/src/` (`PathRecipe::place`, `Curve`). Tests: `crates/tools/path-array/tests/`.
Switch: none.

A path is a cubic bezier with a recipe: control points, the pieces to repeat and the spacing options. `path-array` turns the recipe into a list of placements (position, forward, up, piece index). Studio keeps the recipe live beside the group; the game and a baked path only ever see the placements as a plain group. The crate has no Studio, Forge or Halo dependency.

```
 PathRecipe ──curve()──> Curve ──frame_at(s)──> Frame
     │                    arc table, RMF
     └──place()──> slots on [0, length] ──> Layout { placements }
```

## How it works

| Stage | What it does | Code |
|---|---|---|
| Segments | point `i` to `i+1` is one cubic: the point, its outgoing handle, the next point's incoming handle, the next point. A closed path adds last to first. Handles are offsets from their point | `curve.rs` `Curve::new` |
| Arc table | 128 samples per segment (`SAMPLES_PER_SEGMENT`), each with the running chord length, the parameter, the tangent and the frame's up. Distance to parameter is a binary search and a linear step inside one chord | `curve.rs` `frame_at` |
| Frames | the up vector is carried along the table by double reflection (rotation-minimising), starting from world up Z. It cannot flip where a path crosses itself, and a path straight along Z takes any perpendicular start | `curve.rs` `transport` |
| Closed loops | the twist the frame gathers round the loop (`Curve::loop_twist`) is spread evenly over the length, so the last frame meets the first | `curve.rs` `Curve::new` |
| Tilt, scale | per control point, blended by arc length between a segment's two points. Tilt rolls up about forward (degrees in a recipe) | `curve.rs` `frame_at` |
| Even spacing | `Curve::even_frames(n)`: `n` frames at equal arc length, ends included on an open path | `curve.rs` |
| Fitting | the spacing mode gives each piece a span on the path; the piece's forward is the chord of its span, its position the chord's midpoint, its up the frame at its centre made square to the chord | `fit.rs` |

### Spacing

| `Spacing` | Pieces | Gap |
|---|---|---|
| `PieceLength` | as many whole pieces as fit | none |
| `Gap { gap }` | as many as fit | fixed; negative overlaps |
| `Count { count }` | exactly `count` | solved so the first starts at the start offset and the last ends at the end offset; one piece on an open path is centred; may be negative |

`start_offset` and `end_offset` trim the usable length. `pieces` is a list used in turn, so alternating pieces are `pieces[i % len]`; a placement's `piece` is that index. A closed path leaves room for one gap after the last piece, so the seam repeats the spacing.

`scale_to_fit` (`PieceLength` and `Gap`) stretches every piece and gap by one factor when that closes the remainder and the factor is at most 1.05 (`MAX_STRETCH`). Otherwise the remainder stays. `Placement::stretch` carries the factor along forward; `Placement::scale` is the per-point scale. `Count` ignores it: its gap already absorbs the remainder.

### Orientation and offset

| Option | Effect |
|---|---|
| `align: follow` | up is the frame's up (carried plus tilt) |
| `align: upright` | up is world Z made square to forward, rolled by the tilt; a vertical path falls back to the frame's up |
| `bank` | extra roll for every piece, degrees |
| `offset` | `[right, up, forward]` in each piece's own frame; right is forward crossed with up |

## Interfaces

| Item | Use |
|---|---|
| `PathRecipe` | `Serialize`/`Deserialize`, every field defaulted, so a partial JSON loads. `Spacing` is tagged `{"mode":"gap","gap":0.5}`. `PathRecipe::polyline` builds straight, evenly paced segments from points |
| `PathRecipe::place() -> Layout` | the placements and the path length; the same recipe gives the same answer |
| `PathRecipe::curve()` | the curve alone, for the viewport's handles, the arc length and the point readout |
| `Placement` | `position`, `forward`, `up`, `piece`, `scale`, `stretch`, `distance` (arc distance of the centre) |

The `[path]` tool calls `place` on each recipe change for the live preview, counts the placements for the budget before commit, and writes them as one group.

## Rules and limits

`place` refuses by name, and places nothing: `TooFewPoints`, `NonFinite`, `ZeroLength`, `NoPieces`, `BadPieceLength` (under `MIN_STEP`, 1e-6), `BadSpacing` (a gap that swallows a piece), `BadOffset` (negative or not finite), `TooMany` (over `MAX_PLACEMENTS`, 100 000). Offsets that leave no room place nothing and are not an error.

A piece's forward is the chord of its span, so a rigid piece on a tight curve sits inside the curve by the chord's sagitta.

## Evidence

| Claim | Source |
|---|---|
| a straight line: counts, centres, every spacing option, offsets, alternation, stretch limit | Test `tests/straight.rs` |
| a closed circle: length within 0.1% of the circumference, frames wrap, no twist, pieces close the seam | Test `tests/closed_loop.rs` |
| a skewed closed loop: frames never jump and the last meets the first | Test `a_skew_loop_closes_its_frames` |
| a figure of eight: both passes through the crossing, up never flips | Test `tests/figure_eight.rs` |
| tilt and scale blend by arc length; bank and upright | Test `tests/tilt.rs` |
| the recipe's JSON shape and defaults | Test `tests/recipe_json.rs` |

## Not verified

Whether a path that starts vertical wants a different start frame than world Z is open. Drag-time cost of `place` on a 100 000 piece recipe is not measured.

## Related

The tool's design (buttons, inspector, storage, level and Forge targets, the `path.*` API) is section 4 of the Studio all-in-one plan. [modeling.md](../mesh-edit/modeling.md) holds the neighbouring mesh kernel.

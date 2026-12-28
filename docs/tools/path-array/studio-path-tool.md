# Studio's Path tool

Status: Partly built. Built: the maths, the World's Path tool, the `path.*` API and the Level target. Design: the Forge target.
Code: `crates/apps/studio/src/app/path_tool.rs` (state, writes, recipes), `crates/apps/studio/src/viewport/path_tool.rs` (the pointer and the drawing), `crates/apps/studio/src/ui/screens/world/path.rs` (the pane), `crates/apps/studio/src/api/path.rs` (`path.*`), `crates/tools/path-array/src/` (`PathRecipe::place`, `Curve`).
Switch: none.

The Path tool repeats scenery, crates, weapons or any other palette item along a curve drawn over the World. The level gets plain placements. Studio keeps the curve and its options, the recipe, so the path stays editable after it is placed.

```
  pointer, pane, path.* ──> PathDoc { recipe, pieces }
                                 │ PathRecipe::place (path-array)
                                 v
                              Layout { placements } ──> piece meshes in the World, budget
                                 │ Place, or a change to a placed path
                                 v
                    one scenario step: old entries out, new ones in
                                 │ save, export
                                 v
                    the map, and its recipes in a JSON file beside it
```

## The tool

**Path** is in the World's strip and in the command pane as **Draw a path**. It needs an open level. Forge mode refuses it. In the browser a piece starts as 1 unit long, whatever its model, and the paths go with the level when it is closed; the pieces stay in the copy that is saved.

| Input in the World | Does |
|---|---|
| Click the ground | adds a point after the last, with smooth handles |
| Drag a point | moves it over the level; with Shift, straight up or down |
| Drag a handle | bends the curve; a smooth point's other handle turns with it |
| Click a placed path's curve | picks that path |
| Click the ground with a path picked | picks none, ready for a new path |
| Shift-click the ground with a path picked | adds a point to it |
| Delete | takes the picked point out, unless a placement is selected |
| Enter | places a new path |
| Esc | steps out: the drag, the picked point, the picked path or drawing, then the tool. Forge mode takes the tool away and puts a dragged point back as Esc does |

The bar over the picture has **New path**, **Closed loop** and **Delete the point**; the **Path** pane at the right has the rest, and the status bar says what the next press does.

| Band | Holds |
|---|---|
| With no piece | Choose a piece to repeat, or open the Library if the palette is empty |
| The path | From the second point, length, piece count, the count in the filtered BSP, level-wide budgets and any reason placement is blocked. **Place it** for a draft, **Remove path** and **Keep the pieces** for a placed one |
| What it repeats | the palette items used in turn. The picked one has what it is and the length it takes; **Add** lists every palette item of the level, with a search. **Along a path**, on the bar of Place, takes a piece of the Library |
| Spaces | **End to end**, **With a gap** or **So many of them**; the trims at both ends; **Reach the end** (`scale_to_fit`) |
| How they stand | **Follow the path** or **Stay upright**; to the side, up, roll |
| The picked point | **A corner** or **A curve**, tilt, size, **Add one after** (the line keeps its shape), **Remove point** |
| Level → Paths | the placed paths, each with its piece count or how many were deleted by hand. A press picks one |

A new path shows the meshes from the chosen palette entries and writes nothing until **Place it**. Drag either gold end label or focus it and use the arrow keys to leave room at that end. A drag follows the curve in the picture and measures the trim along the curve in the level. The selected point is numbered from one. A change to a placed path is written when the gesture ends, as one undo step.

## The Level target

A placed path is a set of entries in the scenario's own placement blocks (scenery, crates, weapons and the rest). The game reads them as any other placement.

| Rule | Code |
|---|---|
| Placing, changing or removing a path is one `Command`: the old entries leave from the last index down, then the new ones are added whole. Undo and Redo are the scenario's | `DeskMut::path_write` |
| A path knows its entries by their placement identity, so other edits may move their indices. Its recipe goes with Undo and Redo: the newest revision with a piece still in the level is the one shown | `PathTool::placed`, `Revision` |
| A piece moved by hand stays moved until the path is written again, which puts it back on the curve. One deleted by hand counts as `missing` until then | `Desk::paths_placed` |
| A piece takes its model's length along X to start with, and sits with its model's middle on the curve | `Desk::path_piece` |
| A block with a rotation takes yaw, pitch and roll; one with a facing takes yaw alone. A block with no scale field ignores the scale, and the pane says so | `Desk::path_entries` |
| Each scenery piece gets an object id of its own | `Desk::path_entries` |
| **Keep pieces only** (`path.bake`) forgets the recipe. The scenario does not change, so it is no undo step. A recipe the map's file holds is there until a save, so the map counts as unsaved and Save writes the file without it | `App::path_bake`, `App::paths_unsaved` |

### Where the recipes are kept

The recipes are JSON, written when the map that holds their pieces is written. They are the ones the level had when the save began (`App::paths_now`), as the map is, so a path changed during the write is unsaved in both.

| Map | File |
|---|---|
| A map package's | `sources/<map>/paths.json` in the package |
| A disc map's, saved to a package | `levels/<map>.paths.json` in the package, beside its [level document](../scenario-edit/level-document.md) |
| A map saved or exported to a file | `<name>.paths.json` beside it |

On opening, each recipe finds its pieces again by tag and position (within 0.001 world units). A recipe with no piece where it put them is named in a notice and dropped at the next save. A file that does not read is named too, and is never overwritten. The placements load either way.

## The `path.*` API

`path.tool`, `path.list`, `path.preview`, `path.add`, `path.set`, `path.remove` and `path.bake` call the functions the pointer and the pane call. [agent-api-extensions.md](../../apps/studio/agent-api/agent-api-extensions.md#path) has their params, answers and refusals.

## The Forge target

Not built. A Forge variant is a `forge_doc::ForgeDoc`: its own edit log, with its own undo and no field for a path's recipe. The target needs its pieces written as that log's edits, one undo for the group, and a place for the recipe. Forge mode refuses the tool and the `path.*` writes, and points at the Forge palette.

## The maths

`path-array` turns a recipe into placements (position, forward, up, piece index). It has no Studio, Forge or Halo dependency.

```
 PathRecipe ──curve()──> Curve ──frame_at(s)──> Frame
     │                    arc table, RMF
     └──place()──> slots on [0, length] ──> Layout { placements }
```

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

`DeskMut::path_preview` calls `place` on each recipe change, for the meshes and the budget, and `DeskMut::path_write` for the entries.

## Rules and limits

`place` refuses by name, and places nothing: `TooFewPoints`, `NonFinite`, `ZeroLength`, `NoPieces`, `BadPieceLength` (under `MIN_STEP`, 1e-6), `BadSpacing` (a gap that swallows a piece), `BadOffset` (negative or not finite), `TooMany` (over `MAX_PLACEMENTS`, 100 000). Offsets that leave no room place nothing and are not an error.

A piece's forward is the chord of its span, so a rigid piece on a tight curve sits inside the curve by the chord's sagitta.

In Studio:

- A placement cannot be stretched, so `scale_to_fit` spreads the pieces by its factor and leaves a small gap between them.
- Points sit on the ground where they are clicked. The pieces between them follow the curve, not the ground.
- `viewport/path_mesh.rs` draws whole pieces up to 24,000 triangles, reporting pieces beyond the limit and models still loading or unavailable. The budget counts every piece.
- Undo and Redo step through changes to the draft while it is in hand. A draft stays out of the unsaved list until placed.

## Evidence

| Claim | Source |
|---|---|
| a straight line: counts, centres, every spacing option, offsets, alternation, stretch limit | Test `tests/straight.rs` |
| a closed circle: length within 0.1% of the circumference, frames wrap, no twist, pieces close the seam | Test `tests/closed_loop.rs` |
| a skewed closed loop: frames never jump and the last meets the first | Test `a_skew_loop_closes_its_frames` |
| a figure of eight: both passes through the crossing, up never flips | Test `tests/figure_eight.rs` |
| tilt and scale blend by arc length; bank and upright | Test `tests/tilt.rs` |
| the recipe's JSON shape and defaults | Test `tests/recipe_json.rs` |
| turning a frame into yaw, pitch and roll and back; a split point keeps the curve; a piece's middle sits on the curve | Test `app::path_tool::tests` in `studio` |
| each write is one undo step; what cannot be placed changes nothing; recipes saved beside a map open with it; each `path.*` method and its refusals | Test `api::tests::path_tests` in `studio` |
| a smooth point's handles turn together | Test `viewport::path_tool::tests` in `studio` |

## Not verified

No placed path has been loaded in a game, and the recipe file of a map package has no test of its own.

Whether a path that starts vertical wants a different start frame than world Z is open. Drag-time cost of `place` on a 100 000 piece recipe is not measured.

## Related

[editor-scenario.md](../../apps/studio/editor-scenario.md) covers placements, Scatter and saving. [modeling.md](../mesh-edit/modeling.md) holds the neighbouring mesh kernel.

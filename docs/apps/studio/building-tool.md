# Buildings from the game's own pieces

Status: Partly built. Pieces, fitting and the disc report are built; the plan, `building.yaml`, the checks and Studio's page are not.
Code: `crates/tools/building-kit/src/pieces.rs` (`Library::read`), `crates/tools/building-kit/src/cut.rs`, `crates/tools/building-kit/src/profile.rs`, `crates/tools/building-kit/src/role.rs`, `crates/tools/building-kit/src/fit.rs` (`fit`, `fits`), `crates/tools/building-kit/src/style.rs`, `crates/tools/building-kit/src/report.rs`, `crates/apps/h2-tools/src/building_cmd.rs`, `crates/tools/level-read/src/building.rs` (`level`), `crates/apps/h2-tools/src/building_sheet.rs`. Tests: `building_kit::pieces::tests`, `building_kit::fit::tests`, `building_kit::report::tests`, and each module's own.
Switch: none.

A level's geometry is cut into pieces, each with its open edges measured,
and a building is made by finding pieces that close each other's edges.
Four rules hold everywhere:

- Only the game's own faces. No box, slab or cap is ever made up; an edge
  nothing fits stays marked as a gap.
- One style a building, from one level or levels built by the same hands.
- Light comes through openings, roof gaps and real lamps. A piece with a
  glowing strip on it is never used.
- The geometry is read from the owner's disc each time. Nothing of it is
  stored or committed, and the tests use invented meshes.

## How it works

```
disc map ─► the caller decodes it ─► Structure: triangles, materials, rooms, door openings
                                       │  Library::read(style, structures, settings)
   cut ─► fragments ─► rim ─► open edges ─► role ─► Piece (its own space, a stable name)
                                       │
   an open edge where it stands (Target) ─► fits ─► ranked: piece, place, grade
                                                └─► refused: counts, and the nearest reason
```

### Cutting

Triangles are joined over shared edges, corners welded by exact position.

| Step | What | Setting (default) |
|---|---|---|
| Creases | A fold into a valley of more than about 35 degrees cuts. A ridge never does, so a pillar or a wall with its doorway's jambs stays one | `crease_cos` (0.82) |
| Materials | A change of material cuts | |
| Rooms | An edge between two clusters cuts | |
| Objects | An instanced geometry definition is the artists' own piece and stays whole | |
| Three faces on an edge | Only a smooth pair joins | |
| Flights | Three or more steps, each 0.04 to 0.45 up from the last, join | `step_rise`, `steps` (3) |
| Niches | An upright patch with 70% of its rim on one wall joins that wall | `enclosed` (0.7) |
| Small patches | Under 0.35 square units, or 0.6 long, joins the neighbour in its room it shares the most edge with, stone to stone before stone to rock | `min_area`, `min_span` |

Left out and counted in `Skipped`: glass, water and sky, faces with no
area, small patches with no neighbour, terrain (rock longer than 16 units,
or that meets no stonework) and pieces of another builder's materials.

### Pieces

A piece's space has +z up and its origin under the middle of its bounds.
Most of its upright faces are square to the axes, so quarter turns line
pieces up. `Piece::placed` is where it stood.

`PieceId` is the level's name and a hash of the corners as the disc has
them. It does not change with the order of the faces or with the rest of
the level.

### Roles

The first that holds:

| Role | Measured as |
|---|---|
| Ground join | over half natural material (by the shader's name) |
| Stairs | over half in a flight, or sloping 15 to 45 degrees up |
| Doorway | an open edge goes round a door opening |
| Broken | a quarter of its rim zigzags, or the material says so |
| Trim | under 0.75 units in two directions |
| Bridge | seen from above and below, 4 units or longer, three times its width |
| Roof | over half faces down |
| Floor | over half faces up |
| Buttress | shows three sides, 2 units or taller, half as tall again as it is wide |
| Wall | the rest |

### Measuring edges

The rim is walked with the piece on the left and split where it turns a
corner, judged over a unit of rim on both sides. A broken or stepped run
keeps its shape and stays one edge. The way round a doorway (jamb, head,
jamb) is one edge too, and only ever meets another doorway.

An `OpenEdge` holds its points, texture coordinates, length, height,
facing, normal and material, and `beyond`: what stood across it in the
level, and where.

### Fitting

Two edges close when one runs back along the other. There are eight ways
to try, four quarter turns and their mirrors. A mirror is refused for a
piece with writing or symbols (`Piece::mirrors`), and a turn when
`Piece::turns` is off.

| Grade | Mean distance | Largest | What it takes |
|---|---|---|---|
| Exact | 0.005 | 0.01 | nothing |
| Close | 0.03 | 0.08 | the corners drawn together |
| Needs trim | 0.1 | 0.25 | a trim piece over the joint |
| Refused | more | more | |

Distances are in world units, about 3 m each. A shorter edge may close
part of a longer one, from either end (`Fit::covers`).

The score, lowest first, adds up:

| Part | Weight | 0 | 1 |
|---|---|---|---|
| Shape | 1 | the same line | the last limit |
| Texture | 0.6 | runs on | another material (0.4 when the level puts the two side by side) |
| Lie | 0.5 | as the level's own neighbour lay | the other way up |
| Left open | 0.3 | closes all of it | closes none |
| Mirrored | 0.05 | no | yes |
| Untried | 0.02 | the level's own neighbour in its place | anything else |

Equal scores go by name, edge and place, so the order is always the same.

### The disc report

`h2 building report --out DIR` cuts every level of the disc, many at once,
and writes three files a style. `--style delta-stone`, or a level's name,
does one.

| File | Holds |
|---|---|
| `<style>.txt`, `<style>.json` | the numbers below |
| `<style>.png` | about 40 pieces, spread over the roles and sizes, drawn from the real faces |

| Number | Read it as |
|---|---|
| Sizes by role, and the size half the area is in | walls cut too small show here first |
| Patches joined back and left out | what the cut threw together or away |
| Open edges with a known neighbour, one left out, none | what fitting has to go by |
| The level's own neighbour: first, second to fifth, worse, refused and why | whether `fits` finds what the artists did, over 100 edges spread through the level (`--edges`) |
| T-junctions, and the pairs of patches only one cuts apart | how much a cut that split long edges would join |
| Materials whose stone or rock was a guess | names with no word for either, or words for both |

On the sheet each piece is drawn twice from the same side: alone, with
lines a unit apart and its open edges coloured, and in orange where it
stood. The folder must be outside the Git checkout, since the sheets are
the disc's geometry.

A level with no named style is a style of its own name with all of its
materials (`Style::of_level`).

## Interfaces

| Call | Gives |
|---|---|
| `Library::read(style, structures, settings)` | the style's pieces, or an error for a level of another style |
| `Target::of(piece, edge, at)` | an open edge of a standing piece |
| `fit(target, piece, style, ask)` | every way that piece closes it, or a `Refusal` |
| `fits(target, library, ask)` | the library ranked, the refusals counted, the nearest reason |
| `Report::new(library, tries)` | the disc report's numbers; `try_edges` gives the `Tries` |

The caller turns a disc map into a `Structure`, as `level_read::building::level` does.
`Structure::openings` takes only door-size upright portals
(`pathfind::interior::socket`).

`Refusal` prints as a sentence for the window: "Its edge is 2.00 units too
long."

## Rules and limits

- The crate builds for wasm32: no file access, threads or native
  libraries. It uses no trigonometry, so the Mac and the browser agree.
- A piece stands upright. Only its turn about +z changes.
- Whether a piece runs into others already standing is not checked by a
  fit.
- One style has a name: Delta stone, `05a_deltaapproach`.
- A level's own neighbour cannot go back where it stood when its edge is
  longer than the one it stands against, or when it stood at no quarter
  turn. The report counts the first as "too long", or as "fits elsewhere
  only" when another of its edges fits, and the second as an odd angle.

## Not verified

- The settings, the roles' limits and the words that tell stone from rock
  are set by reasoning. The disc report is there to judge them by.
- Whether T-junctions cut many retail walls. Such an edge has nothing in
  `beyond`, and `Tees` counts them.

## Related

[Block-out](blockout.md), [BSP surgery](bsp-surgery.md),
[BSP editing](bsp-editing.md),
[retail interiors](../studio-director/retail-interiors.md) (the same levels
cut into rooms), [space generator](../studio-director/space-generator.md).

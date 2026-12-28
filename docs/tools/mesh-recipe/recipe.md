# Build a model from its sheet

Status: Built. The Model job makes a draft and leaves the recipe in the package.
Code: `crates/tools/mesh-recipe/src/lib.rs`, `crates/apps/studio/src/app/asset_model_ai.rs`. Tests: `crates/tools/mesh-recipe/src/tests.rs` and the module tests.
Switch: none.

| Step | Input | Result |
|---|---|---|
| Write | Picked concept, four views, scale and description | YAML recipe |
| Build | Named solids and cuts | Closed surfaces with a pivot on each part |
| Compare | Model against the sheet at one scale | Four overlap scores and difference pictures |
| Repair | Recipe with a fault or four differences | Another complete recipe |
| Paint | Visible surfaces from the sheet | One colour atlas for every material |
| Check | GLB with the atlas and rigid joints | Studio import plan and notes |

## Edit a recipe

```yaml
parts:
  - name: block
    role: body
    pivot: [0, 0, 0]
    shapes:
      - type: box
        material: enamel
        size: [1, 0.6, 0.4]
        bevel: 0.02
        cut:
          - {type: box, material: rim, size: [0.2, 0.2, 1]}
```

| Shape | Fields and order |
|---|---|
| `box`, `plate` | `size: [x,y,z]` about the origin. Optional `bevel` under half the smallest side |
| `extrude` | `outline` of XY pairs anticlockwise from above. Positive `height` from Z zero |
| `loft` | `sections` of planar rings of XYZ triples. Match corners in order, normal along the sweep. Leave the first point off the end |
| `revolve` | `profile` of radius and Z pairs bottom to top about Z. Only the ends may have zero radius |
| `tube` | `path` of XYZ triples and `radius`. Both round shapes take `segments`, default 16 |

`recipe.rs` reads world units. X points ahead, Y left and Z up. Centre the
bounds at zero.

Each part has a model-space `pivot` (default zero) and an
`asset_flow::Role` of `body`, `wheel`, `turret_yaw`, `turret_pitch`, `door` or
`panel`. Part and material names use up to 31 lower-case letters and digits
with underscores between words, so they keep their names on import.

| Shape option | Meaning |
|---|---|
| `material`, `caps` | Required name for the shape, optional second name for the faces pointing along local positive or negative Z |
| `cut` | Subtract each listed shape in local space. The exposed wall takes the cutter's material |
| `panel_lines` | List of `{path: [[x,y,z],...], width: number, material: name}`. A round cutter follows the surface line |
| `rotate`, `at` | After cuts, rotate about X, Y, Z in degrees in that order, then translate by XYZ |
| `array` | `{count: 3, step: [0,0,1]}` includes the original |
| `mirror` | Add the reflection of each copy in the zero plane of `x`, `y` or `z` |
| `smooth` | Dihedral angle in degrees, default 35. Sharper edges stay hard |

`surface.rs` welds each solid separately. Overlapping shapes retain their
own shells. `mesh_edit::MeshOp` smooths the faces, unwraps the whole model
at one density and leaves gaps between charts.

The GLB has one mesh and
one rigid joint per part under a common frame. After painting, Studio
calls `Mesh::stand` to centre the model on the ground, carrying the pivots
with it. The exporter turns game axes into Y-up metres.

## Checks and repair

| Check | Rule |
|---|---|
| Input | Up to 512 KiB, 16 parts, four levels of nested cuts and 128 cutter operations |
| Surface | Outward faces, two opposite uses of each edge, positive volume and at most 8,000 triangles in all |
| Contact | Parts reach the body through touching surfaces. Tolerance is a thousandth of the body's diagonal |
| Views | Left, front, top, back. Left and top have the nose at image left |
| Difference | Intersection over union of foreground pixels. Orange is excess, blue missing, pale edges mark the outline and depth jumps |
| Stop | At least 90% in every view or four tries in Studio. The best minimum overlap wins. An invalid answer carries its source line into the next prompt |
| Colour | A 1024 square atlas in Studio. Visible samples blend by viewing angle. Hidden faces use the mean foreground colour. Colour extends into chart margins |

`steps::run` calls a `Writer` with the language, measurements and repair
feedback. The caller attaches the original pictures. `SheetViews::new`
takes the background from the flat paper round each tight crop.
`compare` includes the mesh outside that crop and limits the drawing to
512 pixels a side. The score measures the silhouette. Depth edges are
visual evidence for the writer.

## Studio

| Action | Effect |
|---|---|
| `asset.model.build {asset}` | Reads the saved `assets/<name>/asset.yaml` in the edit target. Optional `package` selects a local package |
| `source` | Defaults to the picture provider. `codex` and `claude` use the assistant's Rush connection and accept original pictures only |
| `source: recipe` | Reads the saved YAML after a hand edit and runs locally, with no writer |
| `asset.model.state` | Latest job, attempt, step, failure reason or result. `matched` says whether the best draft meets the target |
| `job.stop {id}` | Stops the writer and discards any pending result |

`Work::save` checks the inputs and existing outputs again before writing
one package journal change. Each build has its own numbered folder under
`assets/<name>/recipe/` so Undo can open the previous model. It keeps
`model.yaml`, `model.glb`, `colour.png` and one difference PNG named
after each view.

The asset document records the parts, the model and
recipe paths and the first colour for materials still without one. A
rebuild updates the generated colour and keeps hand-picked textures.

The package lists the document and the current build as a `data` item,
so the compiler can read them through `Loaded::files`. The next steps of
New asset own the game tags and the preview.

## Evidence

| Label | Check |
|---|---|
| **Test** | `repair_uses_source_faults_then_four_difference_pictures` uses a fake writer, a zero-size box, a narrow box and a matching cube |
| **Test** | `packed_faces_have_distinct_uvs_and_orthogonal_frames` checks UV coverage, density and tangent frames on repeated solids |

## Not verified

Live writer responses, the assembled Model page and a game preview require the Studio build and a local test package.

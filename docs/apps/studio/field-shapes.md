# Numbers as shapes over the model

Status: Partly built. A light shows no shape on its own page, and a weapon's aim shows none.
Code: `crates/tools/field-shapes` (the shapes), `crates/apps/studio/src/app/steer/shape.rs` (the tag), `app/shape_gpu.rs` (the picture), `ui/screens/tag/shape.rs` (the view). Tests: in each, and the walk `assets-seat-shapes`.
Switch: none.

```text
 Preview
 [Drive][Shape][Look][Damage]            Show [This seat  v] [light][...]
          -120° right
              o-----____            the fan is in the scene: the model hides
             /  model   \__ 120°    what is behind it, which stays faint and
            /   in front   o left   striped
                           ¦
                           o        a line to the floor gives the height
```

The numbers of the seat, the target or the light open in the form are drawn
over the model (`ui/screens/tag/shape.rs`). The field under the pointer is
drawn whole, else the field picked in the form. The rest are thin lines.
**Show** has all of the open entry, the picked field alone, or nothing. The
bounds and offsets of the tag itself are drawn when they are pointed at or
picked, or when no entry is open.

## Which field is which shape

`field_shapes::table` is the one list. A field is in it only when the tag says
where it is.

| Tag | Fields | Shape | Hangs from | Evidence |
|---|---|---|---|---|
| Vehicle, character: `seats` | `yaw` | A level fan | The seat's camera marker, the way its seat marker faces | S: a positive angle is to the left. The game turning a rider's look at the limit would verify it |
| The same | `pitch_range` | An upright fan | The same | S: as above, up is positive |
| The same | `entry_radius`, `entry_marker_cone_angle` | A ring on the floor and a wall | The entry marker | E: `0x000c9040` lets a rider in within the radius of the marker and within the angle of the way it faces, so the angle is to either side |
| Vehicle, character | `pitch_range` | An upright fan | Its own camera marker | S |
| Any object | `bounding_radius` | A ball | The first bone and `bounding_offset` | E: `0x000bdfa9` |
| Any object | `bounding_offset`, `dynamic_light_sphere_offset` | Arrows for X, Y and Z | The first bone | E for the first, S for the second |
| Model: `targets` | `cone_angle` | A cone | Its marker | S: the angle is taken from the middle |
| Model: `targets` | `radius` | A ball | Its marker | S |
| Light | `field_of_view` with `cutoff_distance`, or `radius` | A cone, or a ball | The marker of the attachment that carries it | S: the angle is taken from side to side |

A look limit of 0° to 0° is no limit: it is a whole thin ring, and says **no
limit**. Its two balls are in one place, and the way the first drag goes says
which one it takes.

| Left out | Why |
|---|---|
| A weapon's `autoaim_angle`, `autoaim_range`, `aim_magnetism_angle`, `aim_magnetism_range`, `deviation_angle` | They are measured from the eye of whoever holds it, and the weapon names no marker for that |
| An AI character's look and aim deviations | They are measured from the way a body faces, and no field names a marker or a bone |
| A seat's `entry_marker_facing_angle` | It is how squarely the rider looks at the marker, wherever the rider stands |
| `pill_offset` of a posture | The game does not say what it is measured from |
| `light_volume_radius` | It is a share of the light's ball, and no distance |

A light has no model of its own, so its shape is on the object that carries
it, with that attachment open.

## Changing one

| Way | Does |
|---|---|
| Mouse | A ball or an arrow dragged changes its number, in steps of 1° and 0.01 units. A drag anywhere else looks round, and the wheel goes nearer |
| Keyboard | Tab to a ball, then the arrows, the way they point. On the middle of an offset, Page Up and Page Down move it up and down |
| ⇧ | A tenth of the step |
| Escape | Puts back what the drag or the run of presses changed, with no step left |
| Undo | One drag, or one run of presses, is one step |
| Agent API | `tag.steer.read`, `tag.steer.set`, and `tag.view` with `preview` `shape` ([methods](agent-api/agent-api-methods-tags.md)) |

The ball and the form's box write the field the same way
(`App::steer_shape_write`), so either follows the other. A number a drag left
alone keeps the bits it had. A tag that cannot be changed says why on the ball
and at the foot of the picture.

## The picture

```mermaid
flowchart LR
  M[posed model, floor] --> D[distance to the nearest]
  F[solids, then films, 4 samples] --> C[colour over nothing]
  D --> F
  C --> O[laid over the model's picture]
```

`crates/tools/field-shapes` has the table, the triangles, what is under the
pointer and what a drag makes of it, with no window and no device.
`app/shape_gpu.rs` draws. The distance comes from the same posed triangles and
the same camera as the model's picture, so the shapes are hidden the same way
under the game's renderer and the plain one.

| Is another | Then |
|---|---|
| Nothing | The last picture is shown again: nothing is read, built or drawn |
| The camera or the size | The picture is drawn, from the same buffers |
| The field drawn whole, or a number | The shapes are built and written, then drawn |
| The pose or the model | The model's triangles too |

## Not verified

- Which side a positive yaw is on, in the running game.
- Glass and other parts that are seen through hide a shape as a solid part does.
- A cone that goes further than four of the picture's units is cut there and
  says so. It has no ball for its reach.

## Related

[The tag page](design/tags.md) and its **Steer in 3D**, which places a camera,
a marker or a bone, and [the agent methods for tags](agent-api/agent-api-methods-tags.md).

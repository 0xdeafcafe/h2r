# Field pictures

A row of numbers in a tag's form opens as a picture of what they mean, under
the row. It is one line high until then.

Status: built. Code: `crates/tools/field-pictures` (which field has which, and
the maths), `studio` `fields/picture.rs` (reading and writing),
`ui/kit/field_picture.rs` (drawing), `ui/screens/tag/ground.rs` (the model).

```
 Autoaim angle   [ 6.00            degrees ] [pic]
                 ┌───────────────────────────────┐
                 │            ___---             │
                 │     o----<         6 degrees  │   drag the edge
                 │              ---___           │
                 └───────────────────────────────┘
```

## Which field has which

`field_pictures::meaning` goes by the field's type, unit and name. A field
that says nothing has no picture.

| Picture | Fields | What is dragged |
|---|---|---|
| Position | Three numbers named as a place: `offset`, `position`, `center` | The point |
| Radius | A length named `radius` | The edge of the circle |
| Range | Two bounds in one field, or a minimum and its maximum | Either end. The ends cannot cross |
| Cone | An angle named `cone`, `autoaim`, `magnetism`, `deviation`, `spread` or `error` | The edge |
| Box | A minimum and a maximum point, position bounds, extents | A side or a corner |
| Times | The times of one thing, up to 8 | The end of each |
| Chance | A chance, a probability or a skip fraction | How far it is filled. The words say it: 1 in 4 |
| Shares | A `weight` in an entry of a list, up to 64 entries | The line between two. A press opens that entry |

A colour, a function and an angle that is a direction have pictures of their
own ([rich-editors.md](rich-editors.md)). A field with **Steer in 3D** keeps
that. A whole number has none.

## What it does

| Do | What happens |
|---|---|
| Press the picture's button beside the field, or go to it with the keys and press Return | Opens it, or closes it. One is open at a time |
| Drag a handle | Writes the same fields the boxes do. One drag is one step of undo |
| Type in a box | The picture follows |
| **Copy the N numbers of its picture**, in the row's menu | Copies every field the picture shows. Paste puts them in a tag with the same fields |

A range has a thin bar under its two boxes with the picture closed.

An agent has `tag.picture`
([agent-api-methods-tags.md](agent-api/agent-api-methods-tags.md)) and
`tag.set`.

## What it does not claim

- The cone is drawn from the middle line to its edge, so the whole of it is
  twice the number.
- Times each begin at nought, unless their names say one follows the other: a
  delay, then a duration. The picture says so.
- The tag's model is under a position, a radius or a box only where the
  numbers are in the model's own space (`field_pictures::on_the_model`).
  Anything else is drawn alone.
- A picture whose model cannot be drawn is drawn alone and says why.
- Esc does not put back a drag that is under way. Undo does, once it is let go.

# A film's stage as plain data

Status: Built.
Code: `crates/tools/film-stage/src/` (`moment.rs` the scene at one moment, `lens.rs` the camera, `body.rs` and `face.rs` the bones, `light.rs` what lights give, `pick.rs` the mouse). Tests: in the same files.
Switch: none.

```text
 film document ─(at a time)─> Moment ─┬─> film-view: a picture of any size
                                      └─> Bodies: what is under the mouse,
                                          where a dragged prop would stand
```

A `Moment` says all that a picture needs in names and numbers: people, props,
lights, a backdrop, a camera, and what is sharp. It holds nothing of the disc
and needs no screen, so everything here is tested without one.

## Measures

| What | How |
|---|---|
| Length | the game's world unit, 3.048 m |
| Up | z |
| Facing | degrees, 0 is +x and 90 is +y |
| A person's place | the floor between their feet |
| A prop's place | its lowest point |
| Lens | degrees across the picture's shorter side |

## One lens for every shape

`View::of` keeps the middle square of a shot the same in a wide, a square and
a tall picture. The longer side shows more. `View::carried` puts the same
camera on a stage that stands in a level.

## A person

| Step | From | Done by |
|---|---|---|
| Layers | `Person::doing`: animations and whole poses, each with a weight | film-view |
| Bones by hand | `Person::turns` | `Bones::turn_in_parent` |
| Lids, lips, jaw, expression | `blink`, `mouth`, `expression` | `face.rs`, on the bones a face has |
| Nod, look, reach | `nod`, `look`, `reach` | `Bones::{nod, look, reach}` |

Head and eyes stop where a neck would. A reach bends the elbow on the side
the animation has it. A body with no hand bones reaches with the marker it
holds a weapon by. A call that finds no bone to move returns false, so that
the caller can say so.

## Lights

The eight strongest lights draw and the first four of them cast shadows. A
body takes the two strongest at its middle as its own lights, and a quarter
of each of the rest from all round (`on_body`): the game's materials take two.

## The mouse

`Bodies::under` gives the person, prop or light at a place of the picture; a
light's mark is over everything. `Bodies::stand` gives where a dragged thing
would stand: on the floor, on top of what is there, or at the foot of a wall.

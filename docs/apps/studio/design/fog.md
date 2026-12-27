# Fog and mist

Status: Partly built. The documents, the calls, the tool, Studio's picture and the build are in. What the game leaves out is in [In a game](#in-a-game).
Code: `crates/tools/sky-edit/src/air.rs` (`Fog`, `Air`), `mist.rs` (`Mist`, `Veil`), `fogs.rs` (the presets), `game.rs` (`Sky::plane`); the picture `crates/tools/level-picture/src/dress.rs` and `mist.wgsl`; the build `crates/tools/starter-map/src/sky.rs` and `crates/tools/content-kit/src/stage/mist.rs`; Studio `crates/apps/studio/src/app/fog.rs` (`Tool`), `app/fog/own.rs` (a disc level's own fog), `viewport/fog_tool.rs`, `ui/screens/world/fog.rs`, `api/fog.rs`.
Switch: none.

**Fog** in the World's strip (E) makes the air of a level and the mist that
lies in it. Both are part of the level's one sky document
([water and sky](../water-and-sky.md)), so Undo, the hour and the package are
the sky's. On a level of the disc the same tool changes the fog its own tags
have.

```text
 [Air] [Box] [Round] [Draw] [Hollow] | [Thicken] [Thin] size how much | hour bar | [As the game draws it]
 +------------------------------------------------+  +------------------------------+
 |                                                |  | presets, as pictures         |
 |        (o)---- 62 units ----|                  |  | The air: the curve           |
 |     how far one can see                        |  |   under it near ... far      |
 |          ______________                        |  |   colour by height           |
 |      ___/ ceiling  ^   \___   a mist with its  |  | Mist: a row each, its eye    |
 |     (   floor  v    -> drift )  handles        |  | the picked one's numbers     |
 |                                                |  | In a game: what is left out  |
 +------------------------------------------------+  +------------------------------+
```

## The air

`Fog` is the air over the level, or inside one volume of it for an eye there.

| Field | Is |
|---|---|
| `starts`, `full`, `thickest`, `colour` | the first ramp: from where to where, and how much it hides there |
| `beyond` | a second ramp further off, with a colour of its own. It lies over the first |
| `low` | up to what height it is whole, and how fast it thins above |
| `heights` | a gradient by height. Its fourth number is how much of the colour it takes over |

With `a` and `b` how much each ramp hides at a distance, the two hide
`1 - (1 - a)(1 - b)` in the colour `A a (1 - b) + B b`. This is how the game
puts a sky tag's `fog_a` and `fog_b` together
(`crates/engine/engine/src/planar_fog.rs`, `other_combiner`), so the two ramps
are exact there (**Test** `two_ramps_lie_over_each_other_as_the_game_has_them`).

**The curve** shows how much is hidden against distance. Its handles are the
four corners: where each ramp starts, and where it is full and how thick. A
drag along it moves the distance, up and down the thickness. Under it lies the
colour from near to far, a stop for each ramp. **Another beyond it** adds the second.

**How far one can see** is the distance at which nine tenths is hidden
(`Air::sight`). In the picture it is a ring on the ground round the point
under the middle of the view, with its distance. A drag of the ring scales all
four distances together. Air that never hides so much has the ring where it is
full, and says how much still shows.

## Mist

`Mist` is fog that stands somewhere. An eye sees it from outside, and in it.

| Field | Is | Handle in the picture |
|---|---|---|
| `shape` | a rectangle, a round, or an outline of up to 512 corners | corners, sides, a turn knob; a double click on an edge adds a corner, Delete takes one away |
| `floor`, `ceiling` | heights | an arrow each over its middle |
| `edge` | world units over which it comes in at its sides | the second line inside its shape |
| `top` | the share of its height over which it thins out upwards | |
| `sight` | how far one sees in it: there 19 parts in 20 are hidden | |
| `amount` | 0 is none of it, 1 all | |
| `colour` | the sky's, or its own | |
| `patches` | how torn it is, 0 to 1, how large the patches are, a seed | |
| `drift` | a share of the wind, or a way and a speed of its own | an arrow out of its middle: which way, and longer is faster |
| `brushed` | 64 by 64 amounts over its bounds, 0 to 2 | the brushes |

`floor`, `ceiling`, `sight`, `amount`, `colour` and a drift of its own can
each have keys over the day. A map holds 32.

| Way | Gesture | Makes |
|---|---|---|
| **Box**, **Round** | drag on the ground | that shape, its floor under the lowest ground in it and its ceiling 2 units over the ground at the press |
| **Draw** | drag a line round, or press for each corner; Return or a double click closes it | an outline |
| **Hollow** | press in a hollow | an outline round the ground that lies lower than the hollow's brim, up to the brim (`water_edit::lake`). It is an outline from then on |
| **Thicken**, **Thin** | drag over a mist | `brushed`; Shift swaps the two, `[` and `]` size the brush |

At a point the mist is `3 / sight`, times its amount, how far inside its edge
the point is, the fall towards its top, the brush and the patches. What it
hides between two points is `1 - exp(-sum)`. `Veil::between` sums it in 24
steps, and `mist.wgsl` does the same sum for each pixel, with the same table of
noise and the same mask (**Test**
`the_shader_and_the_document_agree_on_what_a_mist_hides`). Mists are drawn far to near by their middles.

## By the hour

The bar in the options is the Sky tool's day. The key beside a number puts
one at this hour. A press on the bar shows the level at that hour, and
Space runs the day.

| Preset | Is |
|---|---|
| dawn mist | low mist that lies from 5, thickest at 6.5, rises and is gone by 11, and comes back late |
| marsh | green air, thin patches that stay by day and close in at night |
| blizzard | white air one sees 25 units into, driven by the wind |
| dust | warm air, thicker by noon, long torn sheets |
| Flood spores | dim yellow green air, slow patches at knee height |
| deep blue | cold blue air with a far second ramp, still mist on the lowest ground |

A preset's picture is drawn from the document itself, over the same small
valley (`fogs::picture`). A press gives the level that air and that mist over
its whole ground, as one step of Undo. The sky, the light and the weather stay
as they are.

## A level of the disc

It has fog of its own in its tags. The list shows each by what it is, and a
press on one gives the same curve, colours and numbers, written to the tag's
fields as any tag edit is (`fog.own`, `fog.own.set`).

| In the list | Is the tag | Changes |
|---|---|---|
| The air of a sky | `sky ` `fog_a`, `fog_b`, `sky_fog` | colours, distances, thickness, the tint |
| Drifting sheets | `patchy_fog` of a `sky ` or a `fog ` | colour, density, distances |
| The air of rooms | an element of the scenario's `atmospheric_fog_palette` | as a sky's |
| A level mist | `fog ` | colour, thickness, how far one sees in it, how deep it is |

A second ramp can only be added to a sky that has the block. New mist needs a
sky of the level's own, which no build puts on a level of the disc. The tool
says so where the ways to make one are off.

## In a game

Retail and Evolve draw the same fog
([one fog](../../../engine/native-render/lighting/clouds-sun-fog.md)). What the
tags hold, and what a map made here gets of the document at the hour it is
built:

| In the tags | Drawn | From the document |
|---|---|---|
| `sky ` `fog_a`, `fog_b` | by the view's depth, both renderers | the air at a player's start, both ramps |
| `sky ` `sky_fog` | a tint over it | |
| `fog ` on a plane of the structure (`fog_planes`, a cluster's `planar_fog_designator`) | everything lower than the plane, thicker the deeper, both renderers | the first mist that is not hidden: its ceiling, colour, amount and sight |
| `patchy_fog` with a `fpch` | four sheets that drift before the eye | that mist's patches, when the base map has a `fpch` |
| `atmospheric_fog_palette`, by cluster | in place of the sky's | |

The plane has no sides: it covers all ground lower than the mist's ceiling.
**As the game draws it** shows the level so. The rest is the document's alone:

| Part | What the renderer must be given |
|---|---|
| Mist with sides, several at once, a soft top, patches, the brush | a pass after the sky and the water that reads the scene's depth: `Sky::veils(hour, seconds)`, with `mist.wgsl` |
| Colour by height, `low` | the place's height in the fog's pass: `Air::between` |
| Keys over the day, drift by the wind | the view's fog block and the veils set each frame from the hour and the second |
| The air inside a volume | the view's fog block set from `Air::ramps` at the eye |

`crates/engine/frame-scene/src/view_fog.rs` (`ViewFog::of_sky`) is where the
view's block is made, and takes the two ramps as they are.

## The calls

| Call | Does |
|---|---|
| `fog.state` | the air, the mists with the resolved numbers at an hour, the level's own fog, what a game leaves out |
| `fog.air` | sets fields of the air, making it when there is none |
| `fog.mist` | adds a mist or changes fields of one; `hollow` finds its outline from a place |
| `fog.brush` | strokes over a mist |
| `fog.remove`, `fog.order` | takes one away; moves it in the list |
| `fog.preset` | gives the level one, `fog.presets` lists them |
| `fog.sight` | scales the air so that one sees so far |
| `fog.own`, `fog.own.set` | the fog of the level's own tags |

`level_sky.edit` takes the same document's edits, `put_mist` among them.

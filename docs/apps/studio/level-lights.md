# Lights: what reaches a spot, new lights, lit views and partial bakes

Status: Partly built. Built: what reaches a spot (`lighting.at`). Design: new lights, lit and not lit, partial bakes.
Code: `crates/apps/cmd-live/src/lighting/probe.rs` (the bake's scene, asked about one spot), `crates/apps/studio/src/app/light_probe.rs` (`lighting.at`), `crates/apps/studio/src/app/new_light.rs` (`light.new`, `light.presets`). Tests: beside each.
Switch: none.

The core under the [Lighting tool](lighting-editor.md): it says which lights
reach a spot and why one does not, makes lights of the kinds the game has,
shows a level lit or not in every 3D view, and bakes again only what a
changed light can reach. The sums are the bake's own (`light_bake`), never a
copy of them.

## How it works

```text
 open level (rows, unsaved)  ─┐
 light tags (unsaved)        ─┼─> lights ─┐
 light tags a package adds   ─┘           ├─> light_bake: reach, facing, blocked ─> lighting.at
 saved map (triangles, cutouts, skies) ───┘
 the bake or retail page under the spot ─────────────────────────────────────────> its value there
```

### What reaches a spot

`lighting.at` answers for one point on a surface. The point is given, or
picked under a place in the World's picture. Each light has one state:

| State | Meaning |
|---|---|
| `lights` | it adds light here |
| `blocked` | it would, but a surface is in the way: the point and its shader are named |
| `out_of_reach` | the spot is past its radius or cutoff |
| `outside_cone` | the spot is outside its sides or behind it |
| `facing_away` | the surface faces away from it |
| `not_modelled` | an orthogonal or a pyramid light, which the bake leaves out |
| `unread` | its tag or shape does not read, and why |

- `share` is the part of the light's full strength that falls on the spot:
  its falloff, times how squarely the surface faces it, times its gel.
- `adds` is the light tag's colour times that share, in lightmap units: a
  retail page's 255 is 1. It is what the bake adds there. The bake does not
  read a tag's brightness or its flicker, so they are shown beside it
  (`intensity`, `brightness`) and are not in the sum.
- `direct` totals the lights and suns the lightmaps hold (`baked`) and the
  lights drawn live only (`live_only`).
- The skies' lights are listed apart (`suns`). Each is taken from its sky
  tag, as the bake takes it, not from the time of day a view shows.
- Lights of other BSPs are counted, not listed.
- Lights on objects, glow, the open sky and bounced light are not listed.
  They are in the baked value only, so it is normally above `direct`.

`page` is what the lightmaps hold there. `retail` is the retail page's texel
as the game samples it, 0 to 1. `ours` is our bake's texel, as linear light
and as its page stores it, when the BSP has a bake; `bake` says whether that
bake is current or stale. A surface with no lightmap page has neither.

The rows and the tags are the open level's, unsaved edits included. The walls
are the saved map's, read once for a BSP on a thread: the call answers
`reading` until they are in. A gel the saved level does not place lights
flat, with a `note`.

### New lights

`light.new` makes a light and aims it. The row of the level holds what the
row can say, and a light tag the rest:

| In the level's row | In its light tag |
|---|---|
| place, facing and target | colour and brightness |
| kind, reach, falloff, cone, width, height | flicker |
| baked, live or both | beam (a light volume), gel, shadow |

- With `tag`, the light uses that light tag. Only the row is new.
- Without it, a light tag of its own is written to the package the level is
  saved in, `lights\<map>\<name>`, and a light volume beside it for a beam.
  The open map does not have that tag until the level is built, so the
  scenario holds it as a tag to come (`Scenario::expect_tag`): the row, Save
  and undo work as with any light, and Export map is refused, naming it.

Lengths are metres, angles degrees and flicker hertz. A world unit is 3.048 m.

### Lit and not lit

One setting says whether 3D views show light. The lighting is **Retail** or
**Evolve**.

### Partial bakes

A changed light marks what it reached and what it reaches as out of date.
Those clusters' pages are baked again and carried into the BSP's bundle.

## Related

- [lighting-editor.md](lighting-editor.md): the list, its edits and its calls.
- [light-bake-background.md](light-bake-background.md): how a bake runs in the background.
- [light-lens.md](light-lens.md): the sun and the live inspector.

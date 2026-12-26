# Lights: what reaches a spot, new lights, lit views and partial bakes

Status: Design.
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

`adds` is in the bake's linear units, the ones the baked value has. A light
that is drawn live only (`bake: dynamic`) has the same sum and is not in the
total of what the bake holds. Lights on objects, glow, the open sky and
bounced light are not listed: they are only in the baked value.

The geometry is the saved map's. It is read once for a BSP on a thread, and
the call answers `reading` until it is in.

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

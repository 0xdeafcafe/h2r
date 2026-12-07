# The fit's tints: placed lights and glows keep their own colour

Status: Built; tests written, not yet run, nor a lab bake (see "Not verified").
Code: `crates/tools/light-bake/src/fit.rs` (`Unknowns`, `scales_joint`), `crates/tools/light-bake/src/lib.rs` (`Sources::tint`, `Sources::light_colours`), `crates/apps/cmd-live/src/lighting/solver/lamp.rs` (`BakedLamp::colour`), `crates/apps/cmd-live/src/lighting/gi/disc.rs` (`placed_lights`). Tests: `light_bake::fit::tests`, `light_bake::tests::a_cache_before_the_cards_trace_is_traced_again`.
Switch: none.

The fit ([live-gi.md](live-gi.md), "Calibration and the fill") scales
each source group to the retail lightmap. A sun's or a sky's scale is a
colour; a placed light definition's and a glow's is one strength in a
colour the tags give, so a lamp lights in its own colour wherever the
bake or the live light uses it.

## How it works

| Group | Its colour | Its unknowns | Code |
|---|---|---|---|
| Sun, sky | the fit's | one a channel | `Sources::tint` is `None` |
| Glow | its emission's: `shad +0x0c` colour times the map's mean ([live-gi.md](live-gi.md), "Emission") | one strength | tint white |
| Placed light definition | its `ligh` tag's diffuse colour at the upper intensity bound (`ligh +0x64`, `Light::colour`), brightest channel 1 (`light_bake::hue`) | one strength | `Sources::light_colours` from `solver::lamp::baked` |

1. `solver::lamp::baked` reads each placement's definition and its
   colour; `gi::disc::placed_lights` numbers the definitions and keeps
   one colour each (`Placed::colours`).
2. The fit solves the three channels at once: a tinted group's one
   unknown enters each channel's design times its tint's channel
   (`Unknowns`, `scales_joint`); residuals are weighed per channel by
   that channel's median.
3. A tinted group's scale is its strength times its tint. The cache keeps
   it per definition (`cache::Baseline::lights`, transport cache version
   14); the bake's paths, its texels' direct light (`placed.rs`) and the
   live file's lamps (`live.rs`, `gi.lamps`) all take it.

## Rules and limits

A placement has no colour of its own: `scnr +0xe8` holds 0x6c bytes a
placement (palette slot, position, rotation, scale, shape, target,
lightmap mode), and its palette slot (`+0`, into `scnr +0xf0`) names the
`ligh`. A black tag colour, or a definition past the list, is white. A
frustum's gel tint is not in the colour (live-gi.md, "Gel"). A cache of
version 13 keeps its trace and has its fit run again.

## Evidence

Coagulation's placements (`scnr +0xe8`, read from the disc map): 21, all
with the custom-shape flag (`+0x3e` bit 0). The red base's upper-floor
lamps are `scenarios\objects\lights\multi\mp_sphere_red` (diffuse
0.99 0.65 0.69, brightness 0.9 to 1.2, four placements); the blue base's
are `mp_sphere_blue` (0.80 0.80 0.91, ten placements, three of them at
the red base too). The lamp fixtures' own glow is BSP material
`scenarios\shaders\multi\halo\coagulation\coag_light_bands_red` (colour
1.0 0.29 0.41) and `_blue`, a transparent self-illuminated shader, not a
light. `h2 lights coagulation` and `h2 effect coagulation <ligh>` print
the tag fields.

## Not verified

- A Coagulation bake under this fit: the red base's upper corridor pink,
  the blue base's a cool white, at retail's brightness.
- Whether tinting the glows moves any level's held-out error.

## Related

[live-gi.md](live-gi.md) ("Calibration and the fill"),
[gpu-lightmaps.md](gpu-lightmaps.md) ("Units", step 5b),
[dynamic-live-gi.md](dynamic-live-gi.md) (the lamps),
[lighting-tiers.md](lighting-tiers.md) (`BAKE_VERSION` 17).

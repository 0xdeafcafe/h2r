# Mist: fog as a volume the light falls into

Status: Not built. The shader is written and nothing calls it: no Rust binds it, it has not been compiled, and no frame has drawn it.
Code: `crates/engine/native-render/src/mist.wgsl` (`cs_shade`, `cs_light`, `cs_gather`, `fs_mist`, `thick_at`).
Switch: none.

Under Evolve a level's mist is a volume in front of the camera, lit by the
sun or moon, the level's lamps and the sky. Retail draws the game's own fog.

```text
 sun's cascades ─▶ cs_shade ─▶ cs_light ─▶ cs_gather ─▶ fs_mist ─▶ the scene
                   sun share    light and    front to     at each pixel's
                   + history    thickness    back         depth
```

| Part | What |
|---|---|
| Cells | a grid over the view, 160 by 90 by 64 as sized for 2560 by 1440. Depths follow `MIST_CURVE`: with a reach of 300 units the first cell is 0.25 deep and the last about 20 |
| A mist | `content::fog_doc::FogVolume`: thickness `thick * plan * min(1, (ceiling - z) / soft)` between its floor and ceiling, over its ground where it carries one |
| Patches | the clouds' shape volume thins a mist and never thickens it. The patches blow; the plan stands still |
| Shafts | a cell's share of the sun, jittered along the ray and blended with last frame's. Only this has a history, so a moving lamp leaves no trail |
| Colour | the clouds' exposure (`EXPOSURE`), over the scene's display values, so cloud, haze and mist store one light alike |

## Rules and limits

- Mist past the volume's reach is not drawn.
- Lamps have no shadows in the mist.
- The game's plane of fog that a build writes from the same document
  (`fog_doc::MIST_TAG`) is left out where this draws, or the mist is there
  twice.
- The air by distance is the sky tag's two ramps and is not lit here.

## Related

[clouds.md](clouds.md), [the research](../notes/2026-12-07-research-volumetric-lighting.md).

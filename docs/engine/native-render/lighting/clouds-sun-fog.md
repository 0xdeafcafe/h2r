# Clouds, the sun and the fog: what the viewport draws

Status: Built, untested on a GPU (the CPU parts have tests; the passes are checked on the next lab run).
Code: `crates/apps/studio/src/app/clouds.rs` (`drawn`, `sync`, `remove`, `overrides`, `clear_overrides`), `crates/apps/studio/src/viewport/level.rs`, `crates/engine/level-frame/src/lib.rs` (`Look`), `crates/engine/native-render/src/frame_graph.rs` (`lit_clouds`), `clouds.rs`, `gpu.rs` (`sun_frame`), `crates/engine/level-light/src/sky_light_package.rs` (`drop_start_clouds`). Tests: `api::tests::env_tests` (`the_viewport_draws_the_layer_the_panel_names_and_remove_clears_every_source`), `sky_light_package::tests`.
Switch: none (the Lighting row).

This page says where the clouds, the sun's light and the fog each come
from, in Studio's viewport and in the game.

## The clouds the viewport draws

The renderer reads `sky_clouds::get()` each frame: the loaded layer with
the session's `clouds.*` overrides over it. In Studio the loaded layer is
set by `clouds::sync` every frame to `clouds::drawn`, the layer the Clouds
panel describes, and by nothing else.

| Source | In Studio | Cleared by |
|---|---|---|
| The map's `clds` tag in the open map | drawn (`CloudTag::doc`) | Remove (until the map is built again) |
| The `content/sky` item's source with the draft over it | drawn when the open map holds no tag | Remove, a map change |
| A layer a map load or an earlier map left in the global state | not drawn: `sync` replaces it | the next frame |
| The saved environment's cloud fields | not drawn (`drop_start_clouds` after the map's seed) | a map change |
| `clouds.*` render overrides (`clouds.set`, the cover slider on a draft) | over the layer only; with no layer, nothing | Remove, **Clear**, a map change |
| The sky's painted clouds | the sky's own, whole, where no layer stands in for them; else left out, and the layer has their place, cover and colour ([clouds.md](../post/clouds.md#one-kind-at-a-time)) | not a cloud setting |

Remove takes the layer out of the renderer at once, resets every
override over it (`clear_overrides`) and sets `EnvState::cloud_removed`, so
the open map's tag, which stays until the map is built, is not drawn. Add
takes it back. The panel's override line counts the hub's parameters and
the global state's together (`clouds::overrides`).

## The sun and the clouds

No cloud layer dims the sun, under either Lighting value. Under Evolve one
that places its own clouds shades the level as they pass
([clouds.md](../post/clouds.md#the-shadow)); one in the place of painted clouds
does not, since the level's own light was made under those. The sun's strength is its light's weight at the live scale
(`gpu.rs` `sun_frame`). Under Dynamic the layer is lit by the day: its sun
through the air to the layer's base, or the moon's at night, and its ambient
by the sky's mean tint (`frame_graph.rs` `lit_clouds`;
[day-night.md](day-night.md), "Sunrise and sunset"). Under every Lighting
value the clouds pass draws the sun's shafts from the clear sky round the
live sun ([clouds.md](../post/clouds.md), "The shafts").

## One fog

Retail and Dynamic draw the game's fog: per-shader fog and the planar fog
(`ViewFog`, the sky tag).

## The editor preview

`level_frame::LevelFrame` draws through `Renderer::draw_hosted`, the game's
graph: the sun and its shadows, the clouds, fog and post. The look carries
what the game gets from its tags.

| Input | `Look` | Studio gives |
|---|---|---|
| Sun | `sun`, `tag_sun` | the Sun strip and the sky tag |
| Clouds | `clouds` (the loaded layer, not the overrides: the renderer applies those) | `sky_clouds::loaded()` after `clouds::sync` |
| Fog | `fog` | the Fog layer's `view_fog` from the sky tag |
| Lighting | `lighting`, through `RenderOptions::set_lighting` | the Lighting menu |

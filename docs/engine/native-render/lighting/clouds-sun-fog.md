# Clouds, the sun and the fog: what the viewport draws

Status: Built, untested on a GPU (the CPU parts have tests; the passes are checked on the next lab run).
Code: `crates/apps/studio/src/app/clouds.rs` (`drawn`, `sync`, `remove`, `overrides`, `clear_overrides`), `crates/apps/studio/src/viewport/level.rs`, `crates/engine/level-frame/src/lib.rs` (`Look`), `crates/engine/native-render/src/cloud_shadow.rs` (`sun_share`, `note_layer`, `note_level`), `cloud_fog.rs`, `volumes.rs` (`runs`, `grid_block`), `frame_graph.rs`, `gpu.rs` (`sun_frame`), `crates/engine/level-light/src/sky_light_package.rs` (`drop_start_clouds`). Tests: `api::tests::env_tests` (`the_viewport_draws_the_layer_the_panel_names_and_remove_clears_every_source`), `cloud_shadow::tests`, `cloud_fog::tests`, `volumes::tests`, `level_frame::tests`, `sky_light_package::tests`.
Switch: none (`vol.on`, the Lighting row).

The clouds, the sun's light under them and the fog are one picture. This
page says where each comes from, in Studio's viewport and in the game.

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
| The sky's painted cloud layers | the sky's own, crossfaded with the layer (`sky_clouds::painted_share`) | not a cloud setting |

Remove takes the layer out of the renderer at once, resets every
override over it (`clear_overrides`) and sets `EnvState::cloud_removed`, so
the open map's tag, which stays until the map is built, is not drawn. Add
takes it back. The panel's override line counts the hub's parameters and
the global state's together (`clouds::overrides`).

## The sun under cloud

| Lighting | Sun's direct light | Cloud shadow |
|---|---|---|
| Retail | the game's, untouched | none |
| Evolved | `strength * sun_share` | none: no map |
| Dynamic | `strength * sun_share` | the map (`cloud_shadow`), by place, where the bundle or the host has noted the level's bounds |

`cloud_shadow::sun_share_of(cover, optical, mapped)` is `1 - blocked * x^1.5`,
`x` the cover times the layer's weight (`density * thickness` over the
default's 45, clamped to 0.25 to 1.5). `blocked` is 0.9 where no map is
read and 0.5 where it is (the map takes the rest by place). Cover 0.9
leaves under a quarter of the sun; clear sky leaves all of it. The clouds
pass notes the layer it drew (`note_layer`) and notes `(0, 0)` when none
drew, so a removed layer dims nothing. `gpu::sun_frame` and the froxel grid
(`volumes_gpu`) multiply the sun's strength by the share; the sky light is
not touched, so heavy cover leaves the sky's term.

The level's bounds come from the live bounce's bundle in the game and from
`level_frame::Look::bounds` in Studio (`Viewport::world_bounds`), so a map
with no baked bundle still has its map's square.

## Low cloud is fog

`cloud_fog::low_share(altitude, thickness, ground)` is 0 with the layer's
base a thickness over the ground, 1 at the ground or under it, a smoothstep
between. The share is fog in the volumetrics' air
(`Inputs::ground_fog`, `grid_block`: the haze's density times `1 + 12 *
share * cover`, its height scale blended to a quarter of the thickness) and
is taken from the cloud (`frame_graph`: coverage times `cloud_share`) where
the grid runs. The ground is the live solve's floor, else the level's lowest
z.

## One fog

| Lighting | Fog | Source |
|---|---|---|
| Retail | the game's: per-shader fog and the planar fog | `ViewFog`, the sky tag |
| Evolved | the game's, plus the grid: the haze, the planar fog in the air, shafts, low-cloud fog | `volumes::runs` (`Vibey`), `vol.*` |
| Dynamic | the same grid, plus the atmosphere's aerial haze (`fog.aerial`) | `volumes::runs`, `atmosphere::offer_to_volumes` |

Evolved and Dynamic share the grid and its inputs. The aerial haze needs
Dynamic's atmosphere model (`SunFrame` shape, only with the live bounce's
exposure), so it is Dynamic's alone; with `fog.aerial` 0 the two draw the
same air. Retail never builds the grid.

## The editor preview

`level_frame::LevelFrame` draws through `Renderer::draw_hosted`, the game's
graph: the sun and its shadows, the clouds, the volumetrics and post. The
look carries what the game gets from its bundle and tags.

| Input | `Look` | Studio gives |
|---|---|---|
| Sun | `sun`, `tag_sun` | the Sun strip and the sky tag |
| Clouds | `clouds` (the loaded layer, not the overrides: the renderer applies those) | `sky_clouds::loaded()` after `clouds::sync` |
| Fog | `fog` | the Fog layer's `view_fog` from the sky tag |
| Level bounds | `bounds` | `Viewport::world_bounds` |
| Lighting | `lighting`, through `RenderOptions::set_lighting` | the Lighting menu |

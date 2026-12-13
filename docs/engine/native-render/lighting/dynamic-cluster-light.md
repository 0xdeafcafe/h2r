# Dynamic cluster light

Lighting Dynamic's lightmap stage reads no lightmap. The world shader's
lightmap stage is `shaders::psh::DYNAMIC_LIGHT_WGSL`, and its constants are
`native_render::cluster_light`.

```
cluster record = hemisphere(n) + bounce * (0.5 - 0.5 n.z)
               + up to 4 cluster lights (diffuse, (1 - r/range)^2)
               + sun * max(0, dot(sun, n)) * xps_sun_lit(p, n)
```

| Part | Where |
|---|---|
| Stage and record layout | `crates/formats/shaders/src/psh/wgsl.rs`: `DYNAMIC_LIGHT_WGSL`, `DYNAMIC_LIGHT_BINDINGS`, `DYNAMIC_CLUSTER_STRIDE` |
| Pure variant (`PixelOptions::dynamic_light`) | no page, no layers, no stage texture; the Dynamic scope's programs |
| Branch variant (`PixelOptions::dynamic_branch`) | both arms in one program; `xps_dl.c.w > 0.5` picks Dynamic's, so Retail and Evolved batches of the same program draw unchanged |
| Bump | `xps_dl_bump` lights the bump stage's normal, when the shader has one |
| Fixed part (openness, chosen lights) | `ClusterSet::new`, once at load; openness from the geometry ("Openness") |
| Sky-following part (hemisphere, bounce, sun colour) | `ClusterSet::follow(&SkyFollow)`, any frame; unchanged inputs leave `generation` alone |
| Per-draw block | `DrawBlock { cluster, gamma, on }`; `on` is 1 for Dynamic's batches |
| Bindings | `program::dynamic_light_scope`, `cluster_light::{layout_entries, branch_layout_entries, registered}` |

A batch's cluster is its first cluster-owned draw's. A batch of
placements takes the cluster most of its placements are lit as
(`program::placement_clusters`, one BVH over the world's opaque triangles).
From a placement's centre, over half the sky-view directions open means it
is in the open (the outdoor record, `OUTDOOR`, 511). Otherwise it takes the
first cluster surface straight down, else straight up: a broken wall or a
pillar in a shut room is lit as the room.

When lighting or texture filtering changes,
`ProgramSet` reuses the cluster's draw block and keys each binding by
material, page and cluster. Two clusters can share a page and still
receive different light.

Material combiners, self-illum, environment maps
and Retail fog are the stage's neighbours and are unchanged. The sun's
direction is the sun block's; the record holds its colour times power, so a
day cycle changes the upload and nothing else (`ProgramSet::cluster_writes`
uploads only when `generation` moved). At night the caller feeds the moon's
light and the night hemisphere (`NightShare`, `SkyFollow::with_night`;
`cluster_light::night_now` is the hook for the night light).

## Openness

A cluster's openness sets how much of the sky's hemisphere its record
takes. It comes from the level's geometry
(`native_render::level_world::sky_view::measure`), not from the sky
selector: a retail BSP gives nearly every cluster a selector, interiors
too.

```
sky view  = share of rays that escape: 48 points a cluster, spread by area
            over its drawn triangles, 16 cosine-spread rays each, against
            a BVH of every opaque drawn triangle (glass and other
            transparents let the sky through)
openness  = min(1, sky view / SKY_VIEW_OPEN)       SKY_VIEW_OPEN = 0.5
ambient   = mix(shut sky, open sky, openness)
          + LIGHT_FILL * (sum of the record's light colours) * (1 - openness),
            at most LIGHT_FILL_MAX (0.08) luminance
```

The shut sky leans to the sky light's hue (`level_world::clusters::authored_sky`): the light a bake bounces into rooms, purple on Midship and warm on Old Mombasa. A sky with a black fallback colour (Midship, in space) takes that hue for its upper hemisphere too.

A canyon floor or a courtyard sees about half the sky and is lit as open.
A shut room's ambient is a dim share of the sky plus a fill in its own
lights' colour. A cluster with no drawn triangle falls back to the sky
selector through the portals (`portal_openness`).

| Map | Clusters | Mean sky view | Measure (test build) |
|---|---|---|---|
| Midship | 11 | 0.06 | 41 ms |
| Coagulation | 48 | 0.28 (bases 0, canyons 0.4 to 0.8) | 80 ms |
| Old Mombasa BSP 0 | 120 | 0.16 | 480 ms |

`dynamic_clusters_measure_indoors_from_geometry` (game-render, disc tier)
checks the three maps and writes every cluster's openness and lights to
`dyn-clusters.txt` in the temp dir.

## Smooth normals

The stage shades with the vertex's smooth world normal, not the face's.

| Input | Where | Use |
|---|---|---|
| `v2`, the world normal | `VertexOptions::world_normal` → varying `n` (location 9) | shading normal (`xps_dl_smooth`), turned to the side the eye sees |
| face normal, `cross(dpdx, dpdy)` | the pixel | fallback where `n` is zero; the shadow lookup's offset |

The sun shadow takes `xps_sun_lit_soft` where there is a smooth normal, so
the terminator follows the smooth shading. A low-poly cliff then shades as
one surface, not as hard triangles.

## Dials

`cluster_light::dials` scales every record live, applied in
`ProgramSet::cluster_writes`: `dynamic.ambient` (the hemisphere and the
bounce), `dynamic.sun` (the sun) and `dynamic.sun_saturation` (1 the sky
light's hue, 0 white at the same luminance). The defaults are 0.6, 1 and
0.3, set against Retail on Ivory Tower and Coagulation. With `exposure.lock` holding
the exposure, a shot with only the ambient and one with only the sun
separate the two terms per pixel against a Retail shot of the same view.

## Games

Inputs are game-neutral (`LevelFacts`, `ClusterInputs`). A game plugs in a
`ClusterSource` (`register`; `inputs_for` takes the first that claims the
level by the lightmap root's marker word at `+0x38`).

| Game | Source |
|---|---|
| Halo 2 | `game-render::native_cluster_glue::Halo2Source` uses the map's bounds, sky and placed lights |
| Halo 1 | `h1_render::ConvertedClusters` (lower hemisphere half the sky) |
| Halo 3 | `h3_render::ImportedClusters`, claimed by `h3_render::MARKER` |

The game and the standalone world read those inputs through
`native_render::level_world::clusters::read`. Both take the first sun of a
bound bundle or the authored sky sun when the sky groups bind. If the BSP
cluster tags fail to read, the loader reports the failure and supplies
open sky at every drawn cluster index. This keeps an unreadable level
from sampling another level's records on the same device.

## Tooling

`render_cluster_glue::{publish, withdraw, withdraw_set, active}` hold the
loaded world's `SharedClusters` (`Arc<Mutex<ClusterSet>>`). Studio's tools
use `ClusterSet::info`, `info_at`, `set_cluster_override`,
`clear_cluster_override`, `generation` and `OverrideFile`.
`override_generation()` tracks only authored changes, so the editor can
apply a conditional write while the day cycle advances.

## Sun coverage

`sun_world::coverage()` is cleared when no sun shadow is drawn
(`clear_coverage`), so a level without one never reads a previous level's.

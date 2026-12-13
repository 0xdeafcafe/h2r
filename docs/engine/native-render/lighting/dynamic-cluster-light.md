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
| Fixed part (openness, chosen lights) | `ClusterSet::new`, once at load |
| Sky-following part (hemisphere, bounce, sun colour) | `ClusterSet::follow(&SkyFollow)`, any frame; unchanged inputs leave `generation` alone |
| Per-draw block | `DrawBlock { cluster, gamma, on }`; `on` is 1 for Dynamic's batches |
| Bindings | `program::dynamic_light_scope`, `cluster_light::{layout_entries, branch_layout_entries, registered}` |

A batch's cluster is its first cluster-owned draw's, else the outdoor
record (`OUTDOOR`, 511). When lighting or texture filtering changes,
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

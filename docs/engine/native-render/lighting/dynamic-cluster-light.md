# Dynamic cluster light

Lighting Dynamic's lightmap stage reads no lightmap. The world shader's
lightmap stage is `shaders::psh::DYNAMIC_LIGHT_WGSL`
(`PixelOptions::dynamic_light`), and its constants are
`native_render::cluster_light`.

```
cluster record = hemisphere(n) + bounce * (0.5 - 0.5 n.z)
               + up to 4 cluster lights (diffuse, (1 - r/range)^2)
               + sun * max(0, dot(sun, n)) * xps_sun_lit(p, n)
```

| Part | Where |
|---|---|
| Stage and record layout | `crates/formats/shaders/src/psh/wgsl.rs`, `DYNAMIC_LIGHT_WGSL`, `DYNAMIC_LIGHT_BINDINGS`, `DYNAMIC_CLUSTER_STRIDE` |
| Fixed part (openness, chosen lights) | `ClusterSet::new`, once at load |
| Sky-following part (hemisphere, bounce, sun colour) | `ClusterSet::follow(&SkyFollow)`, any frame; a no-op for unchanged inputs |
| Bindings | `program::dynamic_light_scope`, `cluster_light::{layout_entries, registered}` |

No page, chart remap, ambient or vector layer, roof field, cloud map or
blocker is bound; the lightmap stage's own texture is not declared. Material
combiners, self-illum, environment maps and Retail fog are the stage's
neighbours and are unchanged. The sun's direction is the sun block's;
the record holds only its colour times power, so a day cycle changes the
upload and nothing else. At night the caller feeds the moon's light and the
night hemisphere. Inputs are game-neutral values; a game converts its own
sky, fog and lights to them in its own crate.

Studio's tools use `ClusterSet::info`, `info_at`, `set_cluster_override`,
`clear_cluster_override` and `OverrideFile`.

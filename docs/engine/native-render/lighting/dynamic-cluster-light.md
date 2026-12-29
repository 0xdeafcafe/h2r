# Dynamic cluster light

Dynamic uses the map's lightmap for local detail and the cluster's live
lighting for changing conditions. The cluster stage is
`shaders::psh::DYNAMIC_LIGHT_WGSL`. Its constants come from
`native_render::cluster_light`.

The branch shader samples the decoded page at Retail's coordinates and
keeps its alpha. At the authored sun, `dynamic.detail` sets the page's
share (default 0.94), including the material's bump combiner. Moving
casters subtract only the additional shade beyond the static shadow map.

The page follows the sky's change in light. A fully enclosed room keeps
80% of its baked lighting independent of the sky, including white lamp
light. This share fades smoothly to zero at 0.3 openness. Saturated local
spill can retain more of its colour in shelter.

As the true sun turns through 45 degrees
or night falls, surfaces open to the sky shift to the live calculation.
The measured sky view or portal openness determines how much changes.

`GpuCluster::set_daylight` stores the sky ratio, sun departure and detail
gain in the shared header. `xps_dl_daylight` applies them without exposing
the page a second time. A batch missing its decoded page uses the live
calculation alone, even if another batch in its cluster has a page. A sun that weather dims (`sun_live::scale`) departs by what it lost, so the baked page fades with it.

```
cluster record = hemisphere(n) + bounce * sun_scale * (0.5 - 0.5 n.z)
               + up to 4 cluster lights (diffuse, (1 - r/range)^2)
               + sun * max(0, dot(sun, n)) * xps_sun_lit(p, n)
```

The ground bounce is stored at the authored sun's power. The live light's
colour and strength scale it along with the direct sun and probe bounce.
The room's lamps keep their own colour and strength at night.

| Part | Where |
|---|---|
| Stage and record layout | `crates/formats/shaders/src/psh/wgsl.rs`: `DYNAMIC_LIGHT_WGSL`, `DYNAMIC_LIGHT_BINDINGS`, `DYNAMIC_CLUSTER_STRIDE` |
| Pure variant (`PixelOptions::dynamic_light`) | no page, no layers, no stage texture; the Dynamic scope's programs |
| Branch variant (`PixelOptions::dynamic_branch`) | both arms in one program; `xps_dl.c.w > 0.5` picks Dynamic's, so Retail and Evolved batches of the same program draw unchanged |
| Bump | `xps_dl_bump` lights the bump stage's normal, when the shader has one |
| Fixed part (openness, chosen lights) | `ClusterSet::new`, once at load; openness from the geometry ("Openness") |
| Sky-following part (hemisphere, bounce, sun colour) | `ClusterSet::follow(&SkyFollow)`, any frame; unchanged inputs leave `generation` alone |
| Per-draw block | `DrawBlock { cluster, gamma, missing_page, on }` identifies stand-in textures and selects Dynamic with `on` |
| Bindings | `program::dynamic_light_scope`, `cluster_light::{layout_entries, branch_layout_entries, registered}`; the probe volume's texture and sampler ride in the same layout ("Probe volume") |

For scenario fixtures, `level_world::clusters::fixture_colour` approximates
page intensity from the brightest diffuse channel. It multiplies RGB by
`min(1, max(R,G,B))^1.2` and then by the tag's brightness. This gives a
2.2 response for dim swatches while keeping the hue and full-strength
primaries. The direct term, room fill and probe bounce share this input.

A material with a self-illumination colour emits into the probe grid if
it has a mask or positive lightmap emission strength. Without a mask the
whole surface emits at the authored strength. Colour alone emits nothing.
A converted Halo 1 shader with radiosity power carries it here
([h1-shaders.md](../h1-shaders.md), "Radiosity emitters").

`program::split_lighting_clusters` splits each material and page run
where the lighting cluster changes, before reflection bindings and
shader levels copy its draw ranges. Each surface samples its own
cluster's probe volume.

Placements share one visibility survey
(`program::placement_clusters`, one BVH over the world's opaque triangles).
From a placement's centre, over half the sky-view directions open means it
is in the open (the outdoor record, `OUTDOOR`, 511). Otherwise it takes the
first cluster surface straight down, then checks straight up if that misses.
This gives a broken wall or pillar the lighting of the surrounding room.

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

## Gaps

Every lit surface takes Dynamic's stage, or is logged once, by its
shader's name (a shader-level slot as its base shader and level, `world::material_level`), as a gap (`logging::gap!` in
`native_world_glue::load_ready`; Studio's World lists the same lines in its
`refused`, `level_world::GameWorld`). Under Dynamic a gap draws its
retail light.

| Gap | Why | Where |
|---|---|---|
| A lightmap batch with no sky group | its lightmap stage has no arm, it binds animated frames in a pass that reads the accumulation target, a choice of its frames does not bind, or its binding is unavailable | `ProgramSet::sky_gaps`, `program::sky_gap_why` |
| A per-vertex lit placement (implementation 1) | its pass reads the baked vertex colour, not a lightmap stage | `level_world::vertex_lit_materials` |

A material with animated bitmap frames (Colossus's level-1 and level-2
passes) takes a sky group for every choice of frame images, per cluster
(`ProgramSet::install_sky`, `SkyBatches::frames`); the draw binds the
choice's sky group where the batch draws the sky (`ProgramSet::sky_frame_group`
in `gpu.rs`), and the Texture Filtering row rebinds them with the rest
(`ProgramSet::refilter`). It takes them only when every choice binds.

A batch whose pass reads the texture accumulation target is bound per
frame; the frame's group cache is keyed by the batch's whole binding
(`gpu::accumulation_key`), so each cluster's batch keeps its own draw
block and light.

## Built ground

Ground built on the level in a running match (the live terrain patches
and instances) is no cluster's and has no lightmap, so the world pass
lights it with the outdoor record (`OUTDOOR`, `ClusterSet::outdoor`) under
every Lighting value: `game-render` `built_light::sky` reads the record's
hemisphere, bounce and sun each frame, and a vertex takes them by its
baked shares of the sky and the sun
([terrain-patches.md](../../sim-collision/terrain-patches.md), "Draw").

| Lighting | The record | The sun's shadow on built ground |
|---|---|---|
| Dynamic | followed through the day (`ClusterSet::follow`), the sun scaled by the sun block's tint, strength and exposure as the stage's is | the live sun's maps where the moving map covers it (built ground casts into that map too), the baked share past it |
| Retail and the others | the authored day's, as the load made it | the baked share |

## Indoor daylight

`level_world::wall_light::install` estimates the diffuse colour once for
each cluster below the probe openness threshold. It samples the decoded
palette page at the UV centroid of each near-vertical triangle (absolute
mean normal z below 0.5). The area-weighted median by luminance picks a
single RGB sample, so unused atlas pixels, narrow seams and isolated
lamps have little influence.

The estimate reserves 40% of that sample
for room fill at the default ambient setting. The rest of the lighting
comes from live sky visibility, bounced light, fixtures and the sun.

This fill replaces the analytic hemisphere, warm bounce and lamp fill.
It follows the sky tint and fades into the night model. An explicit
hemisphere override wins.

Open clusters, absent or black samples and
direct-colour pages use the geometric estimate below. There is no list
of maps and no new bake or per-pixel lookup.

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

The sun shadow uses `xps_sun_lift` where there is a smooth normal, so
the terminator follows the smooth shading. A low-poly cliff then shades as
one surface, not as hard triangles.

## Probe volume

Where a level has one, Dynamic replaces the cluster's hemisphere and bounce
with a probe volume: the light the environment bounces in through openings
plus what glows, so a base reads lit from its doorway and its lamps, not by
one colour for the whole cluster. It reads no lightmap and needs no rebake;
it is traced from the structure's own geometry and materials at load.

```
light(p, n) = sky_SH(p, n) * open_sky_colour
            + gi.bounce * sunbounce_SH(p, n) * sun_colour
            + emissive_SH(p, n)
            + gi.fill * (1 - sky_visibility) * (hemisphere + bounce)
            + the 4 cluster lights + the sun term      (as above)
```

`p` is lifted half a cell along `n` before the fetch, so a face never reads
its own wall's probe.

| Term | A ray that... | Stored | Live weight |
|---|---|---|---|
| Sky | escapes | visibility, one L1 (4 numbers) | the open sky's colour (the outdoor record's upper hemisphere) |
| Sun bounce | hits a surface the sun reaches | albedo times `N.L`, RGB L1 | the cluster's sun colour and strength |
| Emissive | hits a surface a placed light reaches; glowing surfaces light the probe directly (below) | radiance, RGB L1 | 1 |

| Step | Where |
|---|---|
| Only a cluster with openness under 0.8 gets a grid; outdoors keeps the hemisphere and the sun | `ClusterSet::interiors`, `gi_volume::INTERIOR_OPENNESS` |
| Each interior's bounds grow 1 unit and fill with probes 0.4 apart; an axis over 40 widens that grid's own spacing; the level's total is capped near 120,000 by widening every spacing together | `gi_volume::{Grid::fit_in, Layout::plan}` |
| Only probes within one cell of a triangle trace; a drawn pixel reads the eight around it, so a probe in open air is never read | `gi_volume::near_surfaces` |
| The structure's opaque triangles and the placed instances', plus the transparent parts whose material glows with an explicit `lightmap_emission` (a lamp strip; glass and plain transparents are left out), trace 64 Fibonacci-sphere rays a probe against one BVH (`Occluders::nearest`: tag, distance, winding normal), on `background::workers()` threads below the game's priority | `gi_volume::{world_triangles, glowing_transparents, trace_probe, bake}` |
| A probe whose hit rays are mostly back faces is inside solid; it takes the mean of its valid neighbours | `gi_volume::fill_inside` |
| A hit's albedo and glow: the shader's base map mean (luminance held to 0.05 to 0.85), self-illumination map mean times colour times power | `level_world::materials` (shared with `cmd-live`'s `lighting::gi::disc`) |
| Placed lights (`ClusterSet::lights`) light the surfaces the rays hit, with a shadow ray | `trace_probe` |
| Glowing triangles are cut along their longest edge to pieces of at most 0.5 units and gathered by material, 0.5-unit cell and facing into patches (the cell widens past 4,096 patches). Each valid probe takes each patch it faces with a shadow ray: radiance times the patch's solid angle (its area towards the probe over `r²`, `r²` held at least the area). The rays add no glow: a 64-ray count of which rays hit a small, bright strip gave isolated lit probes, cyan blotches a cell across | `gi_volume::{emitters, Emitter, EMITTER_PATCH, trace_probe}` |
| The first Dynamic frame starts the bake on its own thread, for the sun as it stands then; until it lands the header's flag is zero and the stage keeps the hemisphere. A level never drawn under Dynamic bakes nothing | `GiVolume::start`, `GiVolume::poll`, `GiVolume::ready` |
| The sun bounce is baked again in the background when the sun moves 3 degrees; the texture is rewritten when it lands | `GiVolume::poll`, `ProgramSet::volume_frame` |
| One RGBA16F 3D atlas: each grid has nine slots (sky, four sun coefficients, four emissive) side by side along x; grids stack along z | `gi_volume::{Layout, pack, GiGpu}`, `DYNAMIC_GI_BINDINGS` |
| A cluster's record has 14 rows (224 bytes); rows 12 and 13 hold its box: origin and spacing, then dims and first atlas slice (dims.x 0 means no grid) | `cluster_light::ClusterSet::set_boxes`, `DYNAMIC_CLUSTER_STRIDE` |
| The dials and the atlas size sit in a header record after the outdoor record (`GI_HEADER`, 512), rewritten every frame | `cluster_light::gi_header`, `ProgramSet::cluster_writes` |

The default fill retains the room's indirect light where the probes
see no sky because the cluster already accounts for enclosure. Sky visibility
blends that fill towards the outdoor sky. Probe bounce and emissive
radiance add to the result. A lower manual fill still has a half-ambient
floor (`XPS_GI_FLOOR` in `DYNAMIC_LIGHT_WGSL`).

The draw's cluster picks its box; the fetch is trilinear and clamped inside
the box, so one grid never bleeds into the next. A cluster without a box
uses the hemisphere.

### Emissive past the page

A lit material's branch shader mixes the live light with the page by the
page's share (`xps_dl_daylight`; 0.94 at the authored sun), which hides
most of the live term, the probes' emissive with it. The stage keeps at
least the emissive alone:

```
stage = max(mix(live, page * change, share), emissive)
```

`emissive` is the grid's emissive term times its gain, exposed as the stage
is (`xps_dl_emissive`, `xps_dl_emissive_stage`). It is zero without a
grid or with `dynamic.gi` 0. Where the bake already holds a glowing
surface's light the page is above it and nothing changes. Where the bake
holds less, as on a converted Halo 1 level whose bake held its lamps
faintly or not at all, the surface's traced light shows, day and night,
and stops at walls as the trace does.

| Level | Points the emissive lifts | Source |
|---|---|---|
| Lockout | 0.3% | `census::tests::halo2s_pages_already_hold_their_emissive_light` |
| Midship | 0.1% | the same |
| Hang 'Em High (converted) | 12 to 25% within 2 units of a strip lamp | `census::tests::hangemhighs_blue_lamp_lights_its_probes` |

A converted Halo 1 level's materials are `shad`s
with its radiosity emitters in the parameter element
([h1-shaders.md](../h1-shaders.md), "Radiosity emitters"), so its lamps
light the probes as Halo 2's glowing materials do. A Halo 3 level, whose
source supplies no albedo, has no volume (its materials skip the build in
`native_world_glue`). The volume is per device
(`cluster_light::Shared::set_volume`); installing a new one bumps
`volume_generation`, and `ProgramSet::refilter` binds the lit groups again.

| Param | Default | Effect |
|---|---|---|
| `dynamic.gi` | 1 | 0 draws the cluster hemisphere and bounce as without a volume |
| `dynamic.gi.bounce` | 1 | scale on the sun bounce |
| `dynamic.gi.fill` | 1 | share of the room's indirect light kept where the volume sees no sky |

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
| Halo 1 | `h1_render::ConvertedClusters` (lower hemisphere half the sky). `page_sun` limits direct light to the luminance left after the upper sky at default ambient. A converted page stores full light as 0.5 because the surface pass doubles it. |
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

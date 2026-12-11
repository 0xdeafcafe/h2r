# Halo 3 decals: projected onto the structure, drawn by the decal family

Status: Built (slices 8 and 11 of [import.md](import.md)). A structure BSP's scenario decals are projected onto its converted render triangles at conversion and drawn natively; not yet seen in game.
Code: `crates/games/h3-convert/src/decals.rs` (`place`, `project`, `Basis`, `family`), `h3-convert/src/structure.rs` (the call), `crates/games/h3-map/src/defs/decs.txt`, `crates/games/h3-tags/src/shader.rs` (`Family::Decal`, `fade`), `crates/apps/cmd-h1/src/h3_store_level.rs` (`halo3_shader`), `crates/games/h3-render/src/world.rs` (`batch_uniform`), `h3/standard.wgsl` (`batch.decal`). Tests: `decals_tests.rs`; disc tier `cargo xtask test --disc -p h3-convert disc_riverworld`, `cargo xtask test --disc -p h3-map disc_riverworld_decal_systems`.
Switch: none. Evidence: [notes/2026-12-06-decals-evidence.md](notes/2026-12-06-decals-evidence.md).

Halo 3 builds each scenario decal at load: a ray finds the surface under it, and the surfaces near the hit are clipped to the decal's rectangle and drawn over the level. The converter does the same once, onto the level's render triangles, so each decal is ordinary BSP geometry of its own material, lit by the lightmap of the surface it lies on.

```mermaid
flowchart LR
  sbsp[sbsp.runtime_decals: palette, rotation, position] --> place[decals::place]
  scnr[scnr.decal_palette: decs] --> sys[decals::system: rmd method, shape, fade]
  sys --> place
  meshes[converted opaque meshes] --> place
  place -- per decal --> proj[decals::project: ray, cull, clip in u v]
  proj --> parts[decal meshes, PART_KIND_DECAL, one rmsh-group material a decs and chart]
  parts --> pass[native world pass: standard.wgsl decal arm]
```

## The tags

| Piece | Where | Read as |
|---|---|---|
| A decal | `sbsp.runtime_decals` | `palette_index`, `rotation` (quaternion `i, j, k, w`), `position` (`decals::placed`) |
| Its system | `scnr.decal_palette[palette_index].decal` | a `decs` (`decals::palette`) |
| The system | `decs` root: `flags`, `distance_fade_range`, `decal_system`, `runtime_maximum_radius` | `decals::System` |
| Its look | `decal_system[0]`: `definition`, `options`, `parameters`, `postprocess` | an `rmd ` render method inline (`shader::read_method`) |
| Its size | `decal_system[0].radius` (range), `runtime_bitmap_aspect` | `Shape::radius` (the range's middle), `aspect` |
| Its angles | `clamp_angle`, `cull_angle` (degrees) | `Shape::clamp`, `cull` |

| `decs.flags` bit | Meaning | Here |
|---|---|---|
| 0 | random rotation about the projection | not applied (**Design**) |
| 1, 2 | random mirror of `u`, of `v` | not applied (**Design**) |
| 5 | only the hit surface's material | `Shape::single_material` |
| 7 | not on the structure | the cluster meshes are not targets |
| 8 | not on instanced geometry | the instance meshes are not targets |

## Geometry

The frame and the projection follow default.xex (addresses in the note):

```text
forward, left, up = rows of the rotation          0x8209d0d0
D  = -up                                          the projection
U  = normalize(-forward x D),  V = D x U          0x8222f218
ray from position - D * RAY_BACK along D, runtime_maximum_radius long   0x8222f808
height = 2 radius, width = 2 radius * aspect      0x82230150
u = (p - hit).U / width + 0.5,  v = (p - hit).V / height + 0.5           0x82231038
a surface is kept when -N.D >= cos(cull_angle)                           0x8222e0a8
```

`decals::project` takes the nearest facing triangle the ray meets among the eligible meshes; no hit leaves the decal out, as Halo 3 does. Every facing triangle whose box is within the rectangle's diagonal plus twice the reach of the hit is clipped to `0 <= u, v <= 1` (Sutherland-Hodgman on barycentric corners) and kept if a corner is within the reach of the hit along `D`. A vertex's `u, v` project it along the direction turned to within `clamp_angle` of its own normal, so a steep wall stretches the decal no more than the clamp allows.

Each new vertex blends its source triangle's position, normal and lightmap coordinates; a mesh lit per vertex (`Chart::Vertex`) takes the nearest corner's coordinates, since those name texels. The tangent and binormal are `U` and `V` flattened onto the normal.

| Decision | Label |
|---|---|
| Render triangles stand in for Halo 3's collision surfaces; no cap of 16 surfaces | **Design**: the decal sits exactly on what is drawn |
| The radius is the range's middle, not a random pick | **Design**: conversion is deterministic |
| Only opaque meshes (`PART_KIND`) are targets | **Design** |

## Materials and parts

A decal system a native family draws is one material (`decals::place`): key `<prefix><decs path>`, group `decs` in the BSP's material list, part kind `PART_KIND_DECAL`, family `Family::Decal`; `chart_slot` gives one slot per lightmap chart of the surfaces it lies on. Its slots come after every other material, so its parts draw after the surfaces under them. The level step stores it through `decals::stored` as a Halo 3 shader of family 4 with the fade at `0x250` ([materials.md](materials.md), "The stored material", "The decal family"); `textures::map_paths` adds its maps to the texture pack.

What is not drawn is named once per system in the import report's structure losses (`h3_store_import`), with the decals it took:

| Loss | Cause |
|---|---|
| no native family | an option outside `decals::DECAL` (palettized, tinted, emblem, `maximum`), or an animated parameter (a frame-index flip book) |
| its ray meets no surface | no eligible facing triangle within the reach |
| no surface inside its rectangle | every triangle clipped away |

## Drawing

`standard.wgsl` draws the family through the standard arm with the batch's `decal` slots set (`h3::world::batch_uniform`: 1, fade start, fade end):

| Step | Rule |
|---|---|
| Albedo | `base_map * albedo_color`, linear; no detail map |
| Lighting | the standard family's: the SH lightmap at the surface's coordinates, the bump map when picked |
| Fade | `alpha *= saturate((end - distance) / (end - start))`, `distance` from the eye |
| Multiply, double multiply | the colour is `mix(1, sqrt(albedo), fade)` (twice the albedo, halved, for double), the frame's gamma 2 |
| Additive, pre-multiplied | the colour times the fade |
| Depth | the surface's W-buffer depth less `H3_DECAL_OFFSET` units and `H3_DECAL_SLOPE` times its slope, in the shader (the pass writes `frag_depth`, so a pipeline depth bias does nothing) |

Blended decals join the sorted transparent list as the other blended materials do ([materials.md](materials.md), "Blend modes").

`specular=modulate` is the decal's alpha scaling the specular of the surface under it. The family draws no specular on any surface ([materials.md](materials.md), "The standard family": "What the family leaves out"), so there is none for a decal to scale and the pick draws as the albedo and bump it names; the import names no loss of its own for it. It follows the surfaces' specular when that is drawn.

## Effect decals

A weapon effect's `decs` part is not projected by the converter: Halo 2 places it at run time. `effects::decal` converts the system to a Halo 2 `deca` (`Cx::decal` in `arsenal.rs`, written once at the `decs` path): the first `decal_system` element's `radius`, `lifespan` and `decay_time` ranges, `maximum_overlapping`, white tint, and the render method's `base_map` (else `alpha_map`) as the `halo3\<path>.bitm` the bitmap step stored, as a converted `prt3` names its bitmap ([weapons.md](weapons.md), "Effects and sounds"). The effect part is of type `deca`. Halo 2's `deca` draws that bitmap with its own blend, so the render method's blend and parameters, the clamp and cull angles and the distance fade are named losses; the effect's losses list them.

## Not verified

Rolled up in [import.md](import.md), "What's left".

- No game run: z-fighting, the offset's size and the fade are unchecked against Riverworld.
- The `rmd ` pixel shaders are not disassembled: the albedo product, the multiply output and the pre-lighting pass are read from option names (**S**).
- The tangent's and binormal's signs against Halo 3's vertex writer (0x82231c70).
- The `decs` layout is Assembly's retail plugin, proven by the Riverworld round trip only once the disc test runs.
- Random rotation and mirror; animated and palettized decals.

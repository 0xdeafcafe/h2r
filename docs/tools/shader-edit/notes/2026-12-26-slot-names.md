# What reads each slot of a retail shader

2026-12-26, at commit `b2e767357a`. The evidence behind the tables of
`crates/tools/shader-edit/src/instance/names.rs`.

## The template says no names

In all 130 `stem` tags of Coagulation, `05a_deltaapproach` and
`07a_highcharity`, the root's `properties`, `categories` and `lods` count 0
elements and `+0x20` is a null `slit` reference. The compiled part at `+0x58`
is the root's only block, so no parameter name is left to read.

## What was read instead

| From | Gives |
|---|---|
| `stem` bindings | the texture slot, combiner constant or vertex register each slot goes to, with the lanes it writes |
| `spas` texture bindings | the stage each texture slot is sampled at |
| The pass's combiners (`h2 shader MAP SHADER`) | what each stage and constant does |
| The pass's vertex program (`h2 extract-shaders`), taken apart by hand | which register places which stage |

## Vertex registers

| Program | Register | Does |
|---|---|---|
| `lightmap_*_tex*`, `lightaccum_*_tex*` | `c18`, `c19`, `c20` | tiling of stages 0, 1 and 2: `xy` times, `zw` added |
| the same without `_tex` | `c18`, `c20` | tiling under the others; the bump's |
| `stencil_texture` | `c18`, `c19`, `c20.xy`, `c20.zw` | tiling of stages 0 to 3; the last two have no offset |
| `stencil_emissive` | `c18`, `c19` to `c22` | tiling under the others; stages 0 to 3 |
| `stencil_env*`, `shadow_buffer_generation` | `c18`, `c20` | tiling under the others; stage 0 |
| `transparent_generic_reflection` | `c20` to `c25` | two rows of a matrix for each of stages 1 to 3: scale and slant in `xy`, offset in `w` |
| `transparent_generic_default`, `screen_xform_4` | `c18` to `c25` | the same for stages 0 to 3 |
| `transparent_generic_offset` | `c18` to `c23`, `c26.w` | three rows for each of stages 0 and 1; how far the surface is pushed out |
| `lightmap_dynamic*` | `c26`, `c27` | the way of the main and of the second light |
| the lit, `stencil_env*` and `transparent_generic_*` ones | `v10`, `v11` | a colour where the surface faces the eye, and where it turns away |

`lightmap_tex_detail_shiny` blends its two highlight colours by the bump
against the eye, `c0` where they face each other (implementation 2, stage
3), which is what says that `c0` and `v10` are head on.

## Reproduce

```sh
h2 shader coagulation 'objects\vehicles\warthog\shaders\chassis'
h2 tags extract "$H2_DISC" --out DIR --maps coagulation
h2 extract-shaders --out DIR
```

Keep both directories outside the repository: they are game data.

## Not named

HUD passes' colours, the water programs' own registers, the ripple numbers
of the active camouflage and a particle's `v15`. Their slots keep their
numbers.

# Water surfaces

Status: Partly built. Halo 3's water (`rmw `) and Halo 2's water (a structure part of a `water` shader template) draw through it. Halo 3's draws: tessellated, displaced, refracting, reflecting, foamed, lit by the view's dynamic lights and under the level's atmosphere. Its ripples draw (stamp and step passes before the water), and the underwater view draws (the eye under a surface). Not checked in a running game yet.
Code: `crates/engine/native-render/src/water/` (`mod.rs` tessellation and the look block, `edges.rs` per-edge tessellation, `under.rs` the underwater stage, `ripple.rs` with its two passes, `water.wgsl`, `gpu.rs`, `reference.rs`, `sim.rs` the waves for the simulation), `crates/engine/sim-core/src/water.rs` (the clock, the wave maths and the query), `h3/water.rs` (the Halo 3 adapter), `crates/extensions/level-water/src/h2.rs` (the Halo 2 adapter), `crates/formats/level-packs/src/water_pack.rs`, `crates/formats/level-packs/src/water_authored.rs` (placed water), `crates/extensions/game-render/src/native_water_authored.rs`, `crates/extensions/level-water/src/styles.rs` (the presets), `crates/formats/water-shore` and `crates/extensions/level-water/src/shore.rs` (the shore), `crates/extensions/level-water/src/light.rs` (the light on laid water), `crates/games/h3-water` (Halo 3's water on other levels), `crates/games/h3-convert/src/water.rs`. Tests: `water/tests.rs`, `water/under_tests.rs`, `water/ripple_tests.rs`, `h3-convert/src/water_tests.rs`, `water_pack.rs`, `level-water/src/h2.rs` (its `tests`), `level-water/src/styles.rs`, `level-water/src/light_tests.rs`, `h3-water/src/tests.rs`, `h3-water/src/stand_in.rs`, `h1-render/src/lib.rs` (`the_preset_ripples_cross_and_climb`).
Switch: the Reflections row (`H2_REFLECTIONS`), listed in [switches.md](../../runtime/switches.md).

A game-neutral water renderer: a BSP's water surfaces and their looks come from a water pack beside the map, are tessellated at load, displaced by the look's wave arrays in the vertex stage, and shaded in one pass that reads a copy of the scene behind. The maths is Halo 3's water shader ported from its retail microcode; nothing in `water/` names a game: each game feeds it a pack and a light (Halo 3's from the converter, Halo 2's from the loaded BSP). The surface reflects the look's cube, or under Reflections Planar and Full the frame's own mirrors and probe.

## How it works

```mermaid
flowchart LR
  I["h3-convert: cluster mesh water parts + decl 26/27"] --> P["water.h2wp: looks + surfaces"]
  T["h3_convert::water::texture: arrays, cube stacked"] --> X["textures.h2tp"]
  P --> L["level_imported::Structure::water"]
  X --> L
  L --> W["water::gpu::Water: tessellate, maps, light"]
  W --> S["H3WaterStage: first stage of the sorted list"]
  S --> D["copy colour+depth, draw surfaces"]
```

### The water pack

`level_packs::water_pack` (`.h2wp`, `<data>/materials/<map>-bsp<N>/water.h2wp`, beside the texture pack). Little-endian, checked on read and write.

| Part | Holds |
|---|---|
| header | magic `H2WP`, version, the BSP's structure checksum, look, surface and underwater setting counts |
| look | name; `Options` (global shape none/paint/depth, foam none/auto/paint/both, reflection, refraction, bank alpha, colour map, dynamic lights, cube reflection); 98 `f32` by `param::*` (version 5 has 96 without the displacement scroll, version 4 has 87 without the slope bias or reflection ramp either, version 3 has 59 without the slope layers either); seven maps (`map::*`: texture pack key, `Layout`, layers, clamp) |
| surface | look index, lightmap page (-1 none), cluster, vertices (25 `f32`: position, uv, normal, tangent, binormal, lightmap uv, the nine water values), triangles (`u32` x3) |
| underwater setting | name (`water_physicsNN`), murkiness, fog colour (linear, unexposed): a `skya` `underwater_settings` element, in the sky's order (`h3_convert::water::underwater_settings`) |
| ripples | a flag byte, then when 1: the pattern map (the `water_ripples` array's texture pack key), the `rwrd` definitions (path, flags word, one entry of eight `f32`: radius, height, speed, speed bias, scatter, longest life, shortest life, rising share, the first eight floats of the tag's 0x4c-byte root; a definition that does not read leaves its size out and is logged, the water and the other sizes stay) and the liquid global materials' three definition indices (small, medium, large) |

A look's arrays and cube are pack textures with their square slices stacked down one 2D texture, mips made per slice (`h3_convert::water::stacked`); an array's slice count is its height over its width. `v8u8` (the slope array) is stored biased: byte `b` is `(b - 128) / 127`, so the shader's `(t * 255 - 128) / 127` gives back the signed texel.

### Halo 3

`h3_convert::structure::convert` takes each cluster mesh's water parts out of the sections (`water::split`): each part's triangles over the vertices they name, each vertex with the nine floats of its water vertex (`geometry::Mesh::water`, from declaration 27 through declaration 26's corners). The import writes the pack (`h3-import::h3_store_import::water_pack`) with one look per `rmw ` method (`water::look`), and the texture pack gains the looks' maps (`textures::map_paths`, `water::texture`). An instance mesh's water parts are taken out the same way and moved by the placement (`water::place`: positions by the placement's scale, basis and position, the frame turned by the basis, the depth below the surface (water value 1) scaled, the winding turned for a mirrored basis; the amplitude and the shape coordinates stay as stored, **S**), so they draw, light and register simulation wave bodies like a cluster's.

`water::ACCEPTED` lists the picks the decode covers; another refuses the look by name and its surfaces are left out, named. `watercolor` `pure` draws the flat `water_color_pure` in place of the colour map and `bankalpha` `paint` takes the bank from the colour map's alpha ([notes/2026-12-06-water-shader-evidence.md](../../games/h3/notes/2026-12-06-water-shader-evidence.md), "Options of the other maps").

The importer reads only the constants selected by each water option. Painted foam reads the global shape map's blue channel even when depth controls wave height. Each foam texture has its own transform and scroll. The displacement array's translation (animated types 5 and 6) scrolls the main wave (`DISPLACEMENT_SCROLL`), the slope array's the aux wave (`SLOPE_SCROLL`); `look_block` and the simulation's `WaveLook::main_xform` move the main wave alike.

A missing shape texture leaves height and choppiness at one and paints no foam. Only `auto` and `both` require `foam_height` and `foam_pow`. The `bankalpha` choice `none` leaves the bank factor at one and requires no depth constant.

Sierra 117's `water_river_010` and `water_river_060` use separate shape maps. Each binds `wave_foam` for both foam samples with independent transforms. The disc test `disc_sierra_river_surfaces_round_trip_with_their_painted_maps` in `crates/games/h3-convert/src/water_tests.rs` checks the five river BSPs, reads the three texture resources and compares the stored geometry with the converted surfaces.

For `waveshape=bump` the importer keeps the two wrapping normal maps, their transforms and their independent scrolls. Both wave slots hold `Layout::Flat` maps, which selects `Look::paired_normals`.

The base scroll occupies the unused slope range (`NORMAL_SCROLL`), and the detail scroll uses `SLOPE_SCROLL`. Inactive array animations have no effect. The damping distance comes from the template or the method's fixed `wave_visual_damping_distance` value. Missing damping or either missing normal refuses the look.

### Halo 2

Halo 2 has no water pack file: the load lifts the water out of the BSP it has read (`native_world_glue`, beside the Halo 3 pack's install). A transparent part whose material's shader names a template in a `water` folder (`world::is_water_template`: `water_pool`, `water_pool_static`, the lakes') is a water surface. `level_water::h2::discover` reads each such shader's compiled postprocess and decodes its maps through the world's stage decoder; `build` makes the `Pack` and an in-memory texture pack from them. A converted Halo 1 `swat` lands on `water_pool` (`h1_contract::shader::is_water_template`), so a Halo 1 level's water takes the same path.

| Halo 2 | Water look |
|---|---|
| part's vertices (position, uv, lightmap uv) | surface vertices; the frame is made square to the normal, the binormal chosen so `cross(binormal, tangent)` is the normal the shader rebuilds (`frame_of`); wave amplitude 0, so nothing displaces |
| part's lightmap key | the surface's page (`page_code`: the page below 16 bits, the palette plus one above) |
| one look per material | the shader's tag name; `Options` flat (no global shape, foam, bank or colour map), refraction 2 (the fixed bump offset below), reflection on when the shader has one |
| bitmap 0, the bump | the slope array (a `V8U8` map's signed bytes are biased by 128 before anything blends them, `Bump::read`), kept at up to `BUMP_SIDE` (512) texels a side, a larger map box-filtered down (`resample`, not the nearest texel): red and green as signed slopes biased 128 re-biased so the shader's decode gives `d * SLOPE_RANGE / 2` (`slope_texels`), the aux wave at full weight |
| vector 0 | the slope transform's scale (the bump's tile) |
| bitmap 1, a cube | the environment cube, faces square (at most `CUBE_SIDE`, 256, box-filtered), alpha forced opaque so none of it is sun |
| bitmap 1, a flat image | a cube of its mean colour |

Halo 2's pass is `r0 = t3.a * t1` (the Fresnel weighing the reflection), then the refraction `t2`, with no waves, foam, colour or lightmap, so the look is a clear still body: the scene behind, bent by the bump, and the reflection by Fresnel. The adapter's light is the lightmap page at the surface's lightmap coordinates (`water_light`; the look's weights for it are zero, as retail's pass reads no lightmap), or the light [measured round water somebody laid](#the-light-on-it); `water_dynamic` is zero and `water_fog` leaves the colour as it is, since Halo 2's authored fog is the frame's fog pass, which draws over the water's depth.

The parts leave the old path where the water has them: the sorted layer 15 skips them (`native_layers_glue::frame::draw`, `Ready::h2_water_parts`), the layer 6 edge blend never takes their materials (`native_water_glue::load`'s `foreign` set), and the same first stage of the sorted list (`H3WaterStage`) draws them with `level_water::h2::draw`. A water shader with no bump map draws a flat body, and one whose shader library does not read keeps its parts on the old path; each logs its cause once.

Halo 2's refraction is `Options::refraction` 2, not Halo 3's 1. Retail's pass is a bump-environment fetch (`texbem` on stages 1 and 2): the screen position moved by the bump's texel through the matrix the structure's parameter block sets (`structure_parameters`: the view-turned rotation times the block's `+0x68`, `-(+0x6c)`, `+0x70`), with no term for the water's thickness or the distance. Option 2 in `water.wgsl` takes `refraction_texcoord_shift * slope` as the offset with no `saturate(3 thickness)` or `saturate(2 / distance)` (Halo 3's two terms, which stretch the ground along depth contours over a shallow pool: the shift ramps from none to full across the first 0.3 units of depth) and no extinction (the pass shows the scene whole); the fallback to the unmoved pixel where the moved one is in front stays.

The Fresnel weight is retail's ramp alpha, 0 looking straight down and 0.72 at grazing (the pool stage's figures, [graphics-options.md](post/graphics-options.md)), `0.72 (1 - n.v)`, and `n` is the surface's own normal: retail indexes the ramp by the view vector's horizontal part alone (`oT3.xy`), so the bump never moves it. Under Halo 3's rule the bumped normal and a head-on weight of 0.05 let the bump's tilt push the weight to 1 along its contours, which drew the pale rims at the shoreline. The ramp holds under every Reflections value: Full's art-directed curve, which reaches 1 at grazing and would make a Halo 2 pool a still mirror, is Halo 3's alone (`water.wgsl`, `halo_2_water_keeps_its_ramp_under_full`). Halo 3's look (`refraction` 1) is unchanged.

Approximated (**S**): the bump's strength (`SLOPE_RANGE`), its scroll (`SLOPE_SCROLL`, a Halo 2 pool's; a Halo 1 water's is read, below), the slope's damping, the offset's size (`REFRACTION_SHIFT`: retail's is the block's `+0x68` word, a value the adapter does not read, and its matrix turns with the view's heading, which the offset does not), the Fresnel ramp's shape between its 0 and 0.72 ends (linear; the ramp bitmap is not read), and a `P8` bump's palette read as biased `V8U8`. Not read (**G**): the shader's animated ripple functions, the Fresnel ramp bitmap, dynamic lights, a flat reflection image as a picture (only its mean colour; under Reflections Planar and Full the frame's mirrors replace the cube anyway).

### Halo 1

A Halo 1 `swat` converts to a `water\water_pool` shader under a `halo1\` tag name (`h1_convert::shad::swat_water`), so it takes the Halo 2 path above with a Halo 1 look (`level_water::h2::Shader::h1`, set where the tag name starts `halo1\`). Two things differ.

**Reflection.** Halo 1 retail draws the cube through its four-layer ripple and no planar mirror ([h1-shaders.md](h1-shaders.md), "`swat`"). The look's `Options::cube_reflection` is 1, so:

| Reflections | A Halo 1 water reflects | Halo 2/3 water |
|---|---|---|
| Retail | its cube | its cube |
| Planar | the live probe where the frame has one ([h1-live-reflections.md](h1-live-reflections.md)), else its cube; no mirror, no march | the lake mirror, else the cube |
| Full | as Planar, with Planar's Fresnel (`look_block` takes Full as Planar for the look) | the march, the mirror, the probe |

Its surfaces are no mirror planes (`water::planes` skips a cube-reflecting look), so `frame_graph::lake` plans no mirror replay for them; a level's other water keeps its mirrors. The shader's `reflect.x` row also keeps a fragment of such a look off the mirror and the march when a Halo 2 pool's plane shares the frame.

The probe holds the level's world as well as its sky: the world's passes that test depth `Equal` against the view's earlier layers lay their own depth in a probe face ([graphics-options.md](post/graphics-options.md), "The mirrors' replay", step 6). The water then reflects the canyon around it, which reads darker than the painted cube Retail reflects: the look's tint and opacity weigh the live image as they weigh the cube.

**Painted reflection.** When `swat` flag 0 selects the masked pass
(`0x650c0`), bitmap 2 holds the base map. The water renderer reads it
at the original mesh UVs. Two vectors after the ripple offsets carry the facing
and grazing RGB tints and opacities from `+0x6c` and `+0x7c`
(`0x65243`, `0x6526f`, `0x657e9`).
The mips vector after them carries flag bit 1 in its last value.

The Xbox draws the water in three passes (`0x64f90`):

| Pass | Writes | Blend |
|---|---|---|
| masked (`0x650c0`, flag bit 0) | alpha only: the ramp's opacity times the base map's alpha | none |
| background (`0x652f1`, flag bit 1) | colour only: the base map's colour | `ZERO`, `SRCCOLOR`: the scene times it |
| reflection (`0x6542d`) | colour only: `mix(cube^8, cube, tint)` | `DESTALPHA`, `ONE`, add (`ONE`, `ONE` unmasked) |

The renderer does the same in one pass (`water.wgsl`, `reference::painted`).
It multiplies the undistorted scene by the base map's colour where the look's `watercolor` is 1 (flag bit 1, `level_water::h2::H1Water::background`).
It then adds the reflection weighed by the ramp's opacity and the base map's alpha, saturating at 1.
The reflection never covers the scene, so a shader with opacity 1 keeps its bed in view.

Battle Creek's `beaver water` (flags 3, both opacities 1, deep blue tints, a noise cube) tints its creek bed by the base map and adds blue glints.
b30's `water` (flags 1, facing opacity 0.1) adds a tenth of its cube looking down.

The view angle against the surface normal interpolates the two endpoints. The Xbox takes the opacity's angle per pixel and the tint's per draw, from the camera against the surface; the renderer takes both per pixel.
Ripples bend the reflection. The cube and live probe already supply display colours.

The `atmospheric fog` flag (bit 2) fades both passes towards the fog on the Xbox; the renderer does not apply it.
The separate `sotr` beach waves use the transparent pass.

**Distant ripples.** The next vector carries the mip count, fade and
sampler bias from `+0xd8`, `+0xdc` and `+0xe0`. The Xbox caps the count
at four and fades each level towards a flat normal by
`fade * level / (count - 1)` (`0x6542d`, `0x64dfd`). The adapter caps
the fade at the last authored level for the rest of the texture chain.
The slope sampler applies the bias (`0x65841`), which defaults to zero for other looks.

**Slope layers.** A look holds up to four slope layers beside the aux slope (`param::LAYER`, `LAYER_FLOATS` 7 each: scale x and y, offset x and y, scroll x and y, weight); `water.wgsl` adds each layer's slope, weighted, to the aux and detail slopes. The converter carries a `swat`'s root ripple and ripples block on vectors after the tile (`h1_contract::shaders::water::RIPPLE_VECTOR`: `[angle, velocity, scale, count]`, then `[contribution, angle, velocity, repeats]` per ripple, then two UV offsets per vector) and `level_water::h2::h1_slopes` maps them:

| Halo 1 | Look |
|---|---|
| ripple map (`+0xc8`), scale (`+0xc4`) | the slope array, its tile on both axes (aux transform) |
| root angle (`+0xbc`) and velocity (`+0xc0`) | the aux scroll: `velocity * (cos, sin)` tiles a second |
| a ripple's contribution (`+0x04`) | its share of the sum of the four contributions |
| a ripple's UV offset (`+0x30`, `+0x34`) | the layer's initial phase |
| a ripple's signed repeats (`+0x38`) | multiply the root tile and scroll by the repeat count |
| a ripple's angle and velocity (`+0x28`, `+0x2c`) | add the layer's own scroll after the repeat transform |
| aux wave weight | zero when layers contribute, one for a shader without usable layers |

The Xbox ripple pass at `0x64a20` normalizes two pairs of layers and blends the pairs by their total weights. The water draw at `0x655bc` scrolls the combined result. The renderer composes both transforms in one pass and skips the intermediate byte rounding.

The b30 disc test in `crates/games/h1-contract/tests/disc.rs` checks the four 0x4c-byte elements, including the half-tile offsets on different axes.

The bump strength and linear interpolation of the reflection ramp are
approximations. Water without the masked pass uses the pool's fixed
refraction offset. A shader carrying only the tile has one layer at
`SLOPE_SCROLL` and reflects the cube.

### Placed water

A package's `water` items (`level_packs::water_authored`, `kind = "water"`) add surfaces to the level's water: flat rectangles an author places in Studio ([water.md](../../apps/studio/water.md)). The BSP load reads the package stack for its map and lays each surface into the pack before it is bound (`game_render::native_water_authored::lay` from `native_world_glue`): into the Halo 3 pack, or into the Halo 2 pack, which is built for every BSP and is empty for a level with no water shader. A surface takes the look of the pack that has its name; `plain` (`level_water::h2::plain_look`: no bump, no reflection map, the Halo 2 refraction) is added to the pack when a surface asks for it. A surface is four vertices facing up and two triangles, lit by no page (the Halo 3 mean light, white for Halo 2, which a Halo 1 or 3 style has [measured](#the-light-on-it) in its place), and gives the simulation waves only in Halo 3's style ([Volumes](#volumes)). `water.reload` loads the world again for new water ([agent-api.md](../../extensions/agent/agent-api.md), "water").

### Presets

The `freshwater` treatment for built-in parts (`game_render::level_water::surfaces::freshwater`) keeps each source look’s maps and mesh. It layers a finer ripple from the same slope image over the original and uses refraction mode 1. Scene depth controls absorption from shore to deep water. It adds no displacement or simulation volume.

On a pool with layered slopes, depth refraction and no displacement map, `water::look_block` enables continuous river reflections in `reflect.z`. Cube-only looks and displaced waves keep their own reflection paths. The river’s surface normal sets the Fresnel weight even under Full. Ripples bend the image and the look’s reflection coefficient scales both baked and live reflections.

Built-in and placed surfaces can take a game's look on any level: `halo1`, `halo2` or `halo3` (`level_water::styles::make(id, first_key)`). A preset answers a `Look`, the texture pack entries its maps name and the nine water values every vertex of the surface takes. Its maps are keyed `first_key + slot` (`water_pack::map`), inside the 16 keys the caller reserves for it. Halo 1's and 2's maps are made in code, the same bytes on every run. Halo 3's are the player's own ([below](#halo-3s-water-elsewhere)).

| Preset | Built by | Draws through | Maps |
|---|---|---|---|
| `halo1` | `level_water::h2::look_of` of a Halo 1 shader, the ripples from `h1_render::preset_water_ripples` through `h1_slopes` | four slope layers scrolling at their own angles and speeds over the aux slope; refraction 0 with bank alpha 1 over a constant depth (water value 1), so a teal tint covers the scene behind at 0.62 and nothing bends; the cube by the look's Fresnel (`FRESNEL_COEFFICIENT` 0.3, power 2.5); `cube_reflection`, so never a mirror | a 128 ripple bump, a 32 cube of a cool, hazy sky |
| `halo2` | `level_water::h2::look_of` of a Halo 2 pool shader, unchanged | refraction 2 (the fixed bump offset), a clear body, the cube by Halo 2's linear ramp; no waves, no colour | a 256 bump of tighter crossing ripples, a 32 cube of a warm late sky |
| `halo3` | `h3_water::looks::LAST_RESORT` | Last Resort's own settings: waves 0.26 units from trough to crest and 0.94 apart, pulled forward; the main, second and detail slopes; foam on the crests and where the shore has it; a body nothing is seen through (murkiness 200); the cube with a sun spot | the player's own: two 128 arrays of 16 slices, a 512 foam, a 128 cube |

For a flat lake with the Halo 3 preset, `level_water::surfaces::paint`
uses world XY at `UV_PER_UNIT` with the same tangent frame as placed
rectangles. Adjacent parts share the wave phase and displacement direction
even across seams in their source textures.

Sloped surfaces keep their
own mapping. Original keeps the source mapping and reflection mode. Halo 1's
and Halo 2's presets affect drawing only; Halo 3's is in the simulation too
([Volumes](#volumes)).

Halo 3's water is a choice of the map. A level's own water is drawn in its
style in the map's `water` items, and with none as it was made
(`level_packs::water_authored::ORIGINAL`), under every lighting. No setting
picks a style. An `original` entry draws the same, over a style from another
package. Inlets and the effects of things in the water keep to the water as it
was made, and so do ripples, but for [Halo 3's](#ripples).

The bumps are sums of sines with whole cycles across a tile, each read from one sine table at whole indices, so they tile without a seam. The skies are gradients with a sun glow, stored as the square root of the linear colour because the shader squares a cube's texels. Halo 1's and 2's cubes are opaque (their cut is 1: all sky), and their values are chosen (**S**), not read from a retail shader.

Limits: the vertex values are constant over a surface, so a preset by itself ends in a hard line at its bank; [the shore](#the-shore) is what fades it. A preset is made again at each load.

### Halo 3's water elsewhere

Halo 3's water is on a level that is not Halo 3's only where a person put it there. It has Last Resort's settings, whole (`crates/games/h3-water`).

| Of it | Where it comes from |
|---|---|
| every option and number | `looks`, read from the `rmw ` tag ([the note](../../games/h3/notes/2026-12-29-water-settings.md)) |
| waves (the displacement array) | made in code (`stand_in`), on every machine, drawn and simulated |
| slopes, foam, reflected cube | the player's imported Halo 3 (`Pictures::imported`: `<data>/materials/<map>-bsp0/textures.h2tp` of any of the three levels), by the path the tag names |
| any of those that is not imported | a map made in code (`stand_in`), held to the mean and spread of the one it stands in for |
| shape and colour maps | never Halo 3's, which are painted for one shoreline: a texel of open water, until [the shore](#the-shore) is measured |
| depth below the surface | 4 for every vertex, past the depth its waves are whole at |
| splashes | `ripple`: its three ripple definitions, and the sizes each liquid makes ([Ripples](#ripples)) |

**Size.** Its own level lays a tile of its texture coordinates over about `amplitude` world units, a placed surface lays half a tile over one (`UV_PER_UNIT`). `Settings::placed` scales the transforms and the amplitude by what lies between, so a wave has the height and the length it has on Last Resort.

**One set of waves.** What floats is simulation state, so every player needs the same waves, and a player with no Halo 3 imported has none of its pictures. So the waves are always the made ones, held to the mean and spread of Last Resort's: its height, spacing and speeds, not its exact crests. An imported level keeps its own array, which every player of it has in the import.

**Triangles.** `level_water::split` cuts the triangles laid on another level until no edge is over 4 units, so the 15 points of the [tessellation](#tessellation) stand 0.27 apart under waves 0.94 apart. An edge two triangles share is cut alike in both. All of a level's come to at most 60,000: over that the edges are 8 units, then 16.

**What stood in is said.** `Pictures::why` is a sentence that names the maps and what to import. The game logs it and answers it as `stood_in` in `water.state`; the level view has it among the gaps `level.status` lists.

`looks` also holds Valhalla's and High Ground's water. No style offers them. Another water is another row there.

### The shore

Halo 3's levels carry a map painted over their water that says where its waves are calm, where foam lies and where it fades to clear. Water drawn as Halo 3's on a level with no such map gets one measured from the level's own ground (`crates/formats/water-shore`), bound where the shader reads the painted one (`level_water::shore`).

```text
 surfaces drawn as Halo 3's ─> bodies ─> one map each ─┬─ red, green: how much of the waves  ┐ shape map
 the faces the level draws whole ──────────────────────┤  blue: foam                         ┘
                                                       └─ alpha: how much of it shows          watercolour map
```

| | |
|---|---|
| Depth | the nearest face under the surface, and `DEEP` (4 units) where there is none |
| Shore | the line the faces cross the surface in, not the edge of a texel |
| On a beach | waves calm in the shallows and are whole from 0.6 deep, as Last Resort's (`calm`), foam lies along it as far out as its band there (`foam`), and the bed shows through until 0.7 deep, by the measure of that level's painted map (`clear`) |
| Against a wall | a line of foam 0.35 wide, and no fade |
| Under a pier or in a cave | water: a face overhead that is seen from below is no ground |
| A sloping stream | measured from its own slope |
| Open sea with no ground near | no map: the look as it is |
| Bodies | flat surfaces at one height that touch, and sloped ones that meet at a corner, share one map, so no seam shows |
| The look | a copy of the body's own with `global_shape` 1, `foam` with its painted bit, `bank_alpha` 2 and `watercolor` 0 |

A map is a picture and not a finer mesh. Its texel is 0.125 units, larger where all of a level's maps would pass 2,097,152 texels (8 MB before its smaller levels), and a side has at most 2,048, which every browser's GPU takes. The renderer binds it in two slots and loads it in each. A mesh would need about 38,000 more triangles for each 400 units of shore, before the cut near the eye.

It is made once, when the level's water is laid: on the loading thread in the game, and on a thread of its own in Studio's level view, which measures again when the ground or a choice changes. Nothing is measured in a frame.

`Doc::shores` holds a `Shore` for each water somebody chose one for, by the same keys as `styles`, and `Sheet::shore` one for a sheet:

| `kind` | Drawn |
|---|---|
| `measured`, the usual | as above. Water a Halo 3 level came with keeps its painted map, untouched |
| `made` | as the water was made: the painted map, or the hard line of the preset |
| `none` | no fade and no foam at the edge, even where they were painted |

`foam` is how much lies at the edge, `reach` how far out, and `clear` the depth that leaves a twentieth of the bed's light. Water drawn as another Halo's has no shore. Halo 2's water as it was made has none either.

Ground sculpted in Studio moves the shore in a running game only once the level is built and loaded again: the game measures from the structure and not from live patches.

`water_shore::lies` is how much foam there is at a depth and a distance from the shore. Studio's own picture of poured and placed water (`level-picture/src/dress.wgsl`) lays its foam by the same rule at each pixel, breaks it up by a foam picture made in code with Halo 3's mean alpha (0.655), and fades the water in over the same depth, so what is poured looks in Studio as it does in the game.

**Tests:** `the_shader_s_shore_is_the_game_s` (`level-picture`), `water-shore/src/tests.rs`, `level-water/src/shore.rs` (its `tests`), `ground_dug_under_water_moves_its_shore`, and on a disc `zanzibar_s_beach_as_it_was_made_and_with_its_shore`, which writes the beach before and after.

### The open sea

A Halo 2 level's sea is no part of its structure. The BSP's first water definition says its height, how far it is drawn and the colour it goes to (`tags::ocean`), and the game draws it as a grid round the camera ([display.md](../render-bridge/display.md#the-water-end)). Along the beach the structure has strips of its own on it: foam, or a blended edge. It is one of the level's own waters, `bsp:<structure checksum>:sea`, listed after the pools. A definition with the angle zero or no shader draws nothing and is no sea.

```text
 the water definition ─> height, distance, fog ─┐
 the faces the level draws whole ─> Sea ────────┼─> near: over the level ─> the shore, waves ─┐
                                    │           └─> far: past it, to the horizon ─────────────┴─> the pack
                                    └─> at most 48 boxes ─> its volumes
```

In no style, and in `original`, the game's draw is untouched. In any other the sea is laid in the water pack (`level_water::sea`), and these are not drawn:

| Halo 2's | Left out by |
|---|---|
| the ocean's grid | `OceanHost::is_replaced`, counted as `ocean_replaced` |
| see-through parts within 0.25 of the sea's height all over, that are not water | the layers' lists (`Ready::h2_water_parts`) and the edge blend's |
| whole parts within 0.03 of it all over | the world's own list (`Ready::section_parts`) |

**Where it is.** `water_shore::sea` lays the level's faces on a square of cells at the water's height and lets the water spread over them from outside the level. Ground, a wall or the inside of a rock stops it. A room or a tunnel lower than the sea is dry: no water comes to it. The same faces give the same sea on every player's machine.

**Its mesh** is one sheet of squares that halve toward the shore, so it has no crack: 4 units a side within 64 of the shore, wider past that, at most 40,000 triangles. What it has comes out of what [`split`](#halo-3s-water-elsewhere) may cut the rest into, which is left a third of its own at least. The waves calm to nothing where the squares are wider than a wave.

| | Near | Far |
|---|---|---|
| Lies | over the level and round it | from there to past the definition's distance |
| Look | `sea:<style>` | `far sea:<style>` |
| Shore | [measured](#the-shore) | none is near: the same colour and clearness with no map |
| At its rim | meets the far part at the same corners | fades to what is behind it, but in Halo 1's style, whose bank is painted |

The definition's fog, where it has a range, takes this sea to its colour with the distance (`h2::light_wgsl`). No other water has one of its own.

| Style | The sea |
|---|---|
| Halo 3 | waves, a shore and [volumes](#volumes): things float in it |
| Halo 1, Halo 2 | flat, with that preset's ripples and no shore |
| `freshwater` | Halo 2's preset made clear: the game's sea has no maps of the level's own to make it of |

An imported Halo 3 level has no water definition, and its sea is in its pack.

**Tests:** `tags` `ocean`, `water-shore/src/sea/tests.rs`, `level-water/src/sea/tests.rs`, `h3-game` `a_crate_floats_in_a_level_s_open_sea_in_halo_3_s_style_and_not_in_a_hall_under_its_height`.

### The light on it

Water drawn as Halo 3's or Halo 1's on another level takes the baked light of what stands round it (`level_water::light`): its body, its foam and its sun spot are as dark in a cave as the cave is. The page and the coordinates the level's own water part has are not used, since Halo 2's pass reads none.

```text
 the faces the level draws whole, and their pages ─> Baked: a sample each unit ─┐
 surfaces in such a style ─> bodies that touch ─────────────────────────────────┴─> LightMap ─> bound as the body's page
```

| | |
|---|---|
| A sample | its place, the way it faces, its area and `(2 * page)^2`: the game draws ground at twice its page in screen values, and the water's light goes to the screen by a root, so both darken alike |
| A texel | one a unit, 2 to 48 a side, linear half floats over the body's box |
| Its light | every sample near, by `area / (distance^2 + 0.75^2)^2` |
| Near | within 8 units of the body, else 32, else 128, else the whole level |
| Left out | faces turned away (cosine under -0.5): the hill on a cave, the far side of a wall. They count where there is nothing else |
| No baked light in the level | white, and the log says so |

It is measured where the shore is, once for each laying, and the log says how many surfaces it lit. Dynamic scales it with the sky as it scales a page. Lamps that move with the game are not in it.

The reflected cube is dimmed as Halo 3 dims it and no more: the light, past `shadow_intensity_mark`, weighs the sun spot, and the sky under the `sunspot_cut` keeps its strength whatever the light is ([the shader](#the-shader), step 4). Last Resort's cut and coefficient leave 0.15 of the cube in the dark.

A [sheet](#sheets) is measured for only where its document has no `sky`: with one, its colour has that sky's light in it already, and its foam is lit in white.

Studio's picture of poured and placed water is lit the same on a level with no sky of the map's own, corner by corner (`level-view/src/water.rs`, `Water::lit`).

**Tests:** `level-water/src/light_tests.rs`, `poured_water_has_the_light_of_the_ground_round_it` (`level-view`).

### Volumes

Halo 3 says where its water is with convex volumes (`sddt` `water_instances`): sides, a bottom, a lid and the way the water runs. What floats, what is carried and what is under water is inside one. The pack has them under its underwater settings (`Underwater::volumes`), by the name both tags use.

| Water | Its volumes |
|---|---|
| an imported level's | the level's own, by the import part `water` (`h3_convert::water`). Last Resort has one, 3.76 units deep, that drifts at 0.5 units a second. Valhalla has fourteen, one for each bend of its river |
| a level's own in Halo 3's style, a rectangle | one box (`level_water::volumes`): its extent the surface's, its bottom the deepest bed `water_shore::Ground::beds` finds under it, Last Resort's depth where there is none. Still |
| the [open sea](#the-open-sea) in Halo 3's style | at most 48 boxes where water comes to (`water_shore::sea::Sea::boxes`), the largest first, down past the bed and not into a room under it. Those at the side of the level go on 4,096 units. No box is in a dry room. With that many, small corners of the sea may be in none. Still |
| a sheet with no flow | one box, to its deepest corner |
| a sheet with a flow | a box for each bend, at most 32, each running along its own part of the bed |
| a sheet with `floats` off | none: nothing floats in it and nothing is fogged |
| Halo 1's and Halo 2's | none |

A flow is a direction of length 1 in the tag. Its speed is `0.5 + 3.0 * slope * 2 / π` world units a second (`h3_convert::water`, from [the executable](../../games/h3/notes/2026-12-29-water-settings.md#the-volumes)), and the pack holds the product. A laid sheet runs as fast as its pattern drifts, so what floats goes with the water one sees.

`sim_core::water::within` is the test, for the simulation and for the fog alike. It does not read the lid: the waves are the surface, and crests stand over the lid. Halo 3 itself has no waves in its physics, where the lid is the surface.

The underwater setting of laid water is Last Resort's (murkiness 1, a dark green), or the sheet's `under`.

### Sheets

A `water` item may also hold bodies with a mesh of their own (`level_packs::water_sheets::Sheet`): the seas, lakes and rivers Studio lays on a map's ground ([water-and-sky.md](../../apps/studio/water-and-sky.md)). `level_water::sheets::lay` puts each into the pack after the rectangles, as a surface under a look of its own. That look is the `halo3` preset with the sheet's numbers; `water_edit`'s `halo 3 water` has Last Resort's. A sheet whose `look.style` is `halo1` or `halo2` has that preset instead: flat, with the ripples' strength, Halo 1's tint and the way it flows from the sheet, and the map's own sky in its cube.

| Of a sheet | In the pack |
|---|---|
| corner: depth | water value 1; the water fades in over the first 0.12 units (bank alpha 1) |
| corner: share of the waves, share of the foam | water values 6 and 7, read through a ramp as the look's shape map (red and green along u, blue along v) |
| `shore` | with `measured`, a map from the ground in place of the ramp ([The shore](#the-shore)) |
| waves: height, length, speed | the `halo3` preset's arrays: a tile of two lengths, the period its speed gives, the amplitude its height |
| ripples | the detail slope's steepness, as Halo 3's at 0.5; over that, one more slope layer |
| colour, clarity | the flat water colour, and a murkiness that leaves a twentieth of the bed's light at `clarity` |
| foam on crests | where on a wave the height foam starts |
| shine | the Fresnel coefficient |
| drift | added to every scroll of the look |
| `material` | the level's own look of that name in place of all of these, lying flat |
| the document's `sky` (`Mirror`) | the environment cube, its alpha over the sunspot cut round the sun, with a reflection coefficient of 1: Halo 3's cube is dark, and its 15 makes up for that |

A sheet is lit by no page, so under a `sky` of the document's its colour is what the document gives; with none it takes [the light round it](#the-light-on-it). In Halo 3's style things float in it and it fogs an eye under it, unless its `floats` is off ([Volumes](#volumes)).

### Tessellation

Retail's `water_tessellation` pass gives each edge a factor by distance; `water::edges` is that on the CPU.

| Piece | What it does |
|---|---|
| `edges::edge_factor` | `detail * 25 * (half length / dist) * saturate(1 - 0.025 dist)²`, rounded up, 1 to 15 (retail's cap); `dist` from the edge's middle to the eye, at least 0.5, in world units. Beyond 40 units every factor is 1 |
| `edges::gain` | 6.4 on a look with an array of waves (`Look::has_waves`), which makes its 25 retail's 160: `100 / diagonal`, the diagonal the sine of the half-angle to the view's corner, 0.63 at 70 degrees across and 16:9 (**S**: a constant, where retail's follows the zoom). 1 on any other water |
| `edges::triangle_factors` | the three edges' factors, each taken over the edge's two vertices in index order |
| `edges::tessellate_for` | one triangle: the ring of its edges' points (an edge of factor `f` has `f` points, made from the edge's two vertices alone, so the triangle on the other side makes them bit for bit alike), a uniform inner grid of level `n - 3` (`n` the largest factor), and strips joining the ring to the grid; a triangle of factors 1 is itself, one of largest factor 2 a fan from its middle |
| `edges::detail_for` | the detail scale (1, halved until it fits) that keeps the surfaces, each at its gain, under `TRIANGLE_BUDGET` (600,000) at the eye; surfaces beyond 40 units count as their source triangles |
| `gpu::Water::retessellate` | called each frame by the adapter with the eye (`h3_render::water::draw`): after the eye has moved 4 units it remakes the surfaces within 40 units of the new eye or the old; the rest stay unsplit. The first frame splits nothing until it runs |

Neighbouring triangles never crack whatever their other edges' factors, because a factor and its points depend on that edge alone. A crack across two surfaces (a cluster seam, an instance beside the cluster) is not closed: their vertices are separate. `water::tessellate` (uniform, `level_for`) stays for the load-time unsplit build and the reference tests. The remake is a CPU job on the render thread, sized by the surfaces near the eye (**S**: no hitch measured; no running-game check).

By the formula, a wide sea in triangles 4 units a side makes about 25,000 triangles within 40 units of an eye just over it. With the source triangles of the rest, at most 60,000, that is under a sixth of the budget.

### The shader

`water.wgsl`, after Halo 1's view block, the adapter's WGSL (`water_light`, `water_dynamic`, `water_fog`) and the reflections' declarations (`shaders::psh::ssr::wgsl_water`). `water::reference` is its CPU copy.

Vertex (`static_per_pixel`'s vertex shader):

1. The frame: tangent `T`, side `B' = -binormal`, normal `cross(T, B')`.
2. The global shape at the water's coordinates (values 6, 7): painted, the shape map's red (height) and green (choppiness); by depth, `saturate(depth / globalshape_infuence_depth)`; none, 1.
3. Two fetches of the displacement array: the main at the uv through its transform, slice `time_warp`; the aux through the slope array's transform, slice `time_warp_aux`. Each texel is `(g, r, b) * range - range / 2` (forward, side, up).
4. The shared displacement in `water.wgsl` and `sim_core::water::displace` is `d = (main * wave_height + aux * wave_height_aux) * amplitude / sqrt(abs(scale.x * scale.y))`. A zero scale on either axis gives no displacement. Forward uses `choppiness_backward` where it leans back and `choppiness_forward` ahead. Side uses `choppiness_side`. The shape scales both horizontal components by its choppiness and the vertical component by its height.

With paired normals, the vertex stage skips array displacement and retains ripple lift. The pixel stage reads signed XY from each normal map and limits each vector to unit length. It adds the vectors and divides by the base normal's reconstructed Z, clamped to at least 0.01 (`water.wgsl` and `water::reference::paired_slope`).

Lighting divides this slope by the level of detail before adding ripple slope. Refraction uses the full slope plus ripple slope, multiplied by `clamp(1 + ripple.x + ripple.y, 0.3, 2.1)`.

Pixel:

1. Three slopes from the slope array: main, aux, detail (the main's coordinates and slice scaled by `detail_slope_scale`). `slope = aux * sqrt(shape h_aux) + detail * steepness + main * sqrt(shape h)`, over the level of detail `max(distance / wave_visual_damping_distance, 1)`; the refraction's uses `max(sqrt(shape h), minimal_wave_disturbance)`.
2. The bent normal `normalize(nz N + sy B' + sx T)`.
3. Refraction (option 1; Halo 2's option 2 drops the thickness and distance factors and the extinction, see Halo 2): the scene copy at the pixel moved by `refraction_texcoord_shift * slope * saturate(3 thickness) * saturate(2 / distance)`, back to the unmoved pixel where the moved one is in front of the water. `T = exp(-murkiness * lerp(ray, drop, refraction_depth_dominant_ratio)) * saturate(1 - distance / refraction_extinct_distance)`; the refraction is the colour map times `watercolor_coefficient` and the light, mixed to the scene by `T`.
4. Reflection: the cube along `reflect(-V, N)` times `reflection_coefficient`, weighed by `min(a, sunspot_cut) + saturate(a - cut) * saturate(light - shadow_intensity_mark)^2`.
5. Fresnel `F0 + (1 - F0)(1 - N.V)^2.5`, `F0` the look's `fresnel_coefficient` (Halo 2's option 2: `0.72 (1 - Ng.V)`, `Ng` the surface's own normal).
6. Diffuse `saturate(N.z) * water_diffuse * light`; bank `saturate(depth / bankalpha_infuence_depth)`, or with painted bank alpha (option 2) the colour map's alpha at the colour uv.
7. Height foam uses ten times the damped rise and ten times the crest bound before damping. With `span = saturate(top - foam_height)`, the amount is `saturate((rise - foam_height) / span)^foam_pow` for positive spans and zero otherwise. Painted foam reads blue at the shape coordinates. The combined mode takes the larger amount. Both foam maps' alphas modulate the result.
8. `lit = lerp(lerp(scene, lerp(refraction, reflection, F) + diffuse, bank), foam, foam amount)`.
9. The atmosphere, last (`reference::fogged`): `lit * extinction + inscatter * exposure`, the extinction and inscatter from the adapter's `water_fog` at the vertex (the displaced position and the eye). Then the dynamic lights (`reference::with_lamps`, `lit_by`): `water colour * watercolor_coefficient * water_dynamic(world, N)` weighted by `bank * (1 - foam amount)`, so they light the water where it is the surface drawn and not the scene it shows through. Then to the screen as the level families take it (`h3_to_screen`).

The scene copy is the frame's display colour; `water_from_screen` inverts `h3_to_screen` (`x = 2 cos(acos(-s²)/3 - 2π/3)`) so the scene and the water's light add in exposed units. The water's own terms are times the camera's exposure (`h3::world::current_camera`).

### Drawing

`H3WaterStage` (`game-render::native_layers_glue::h3`) is the sorted list's first stage when the BSP has water (`Ready::h3_water`): over the opaque world, under every transparent the list sorts. `Ready::uses_h3_water_pack` selects the adapter matching the installed lighting bindings. Imported water packs use `h3_render::water::draw`, and Halo 1 and Halo 2 use `level_water::h2::draw` even on a dry level with only Studio placements. Both use `GpuWorld::level_water` → `Water::encode`.

The stage copies the view's colour and depth into the water's own copies (made again when the attachments' size or formats change), writes the view block and each look's block (`look_block`: the animation stepped to the clock, the exposure, the Reflections mode, the eye), then draws every surface with depth tested and written, no blend: the pass composes the scene itself.

Both adapters read `water::Daylight` once per view. The static path uses the sky mean on the water body, diffuse term and foam. Its cube glint uses the original lightmap threshold and the casting light's colour and strength. At the authored sun or without a live atmospheric tint the three multipliers are one.

With a live sun and an imported sky light, Halo 3 water uses the [same sun sample](../../games/h3/dynamic-lighting.md) as the level surfaces even at the authored hour. The bent wave normal sets the diffuse cosine, while the displaced position and geometric normal determine visibility. The atmosphere tints only the remaining indirect irradiance. The body, diffuse term and foam share the result.

The glint threshold uses the surface irradiance with an unoccluded ray at the live angle. The glint takes the live shadow, strength and colour once. The sun spot’s lookup rotates into the authored cube while the sky reflection stays in place. A held editor view with no live cascades keeps the static path.

The stage leaves local lamps, the refracted scene, the bank background, live probes, mirrors and screen hits in their existing lighting. The atmosphere adapter applies inscatter once, including in a held view without cascades. The underside and the fullscreen underwater pass share the same fog colour from `atmosphere::fog_colour`.

Lake mirrors and live probes draw the painted sky after their opaque surfaces. When the sun moves, `frame_graph::sky_stage::replay_places` applies the sky tint and sun disc once after the last sky draw, even on maps with no 3D bodies. The pass uses the reflection's rays and tests its depth, so the shore and other surfaces keep their own lighting. At the authored sun the original sky needs only its painted parts.

### Reflections

| Reflections | The water reflects | Fresnel |
|---|---|---|
| Retail | the look's cube, as retail | `fresnel_coefficient`, 2.5 |
| Planar | the lake mirror where the fragment is within 0.5 units of a mirror's height (`MIRROR_REACH`), read filtered (below); else the cube's sky, the cube's sun spot on top | `fresnel_coefficient`, 2.5 |
| Full | the lake mirror where the fragment is within `MIRROR_REACH` of one, alone; elsewhere the march, then the live probe (campaign) or the cube's sky, the sun spot on top at the weight the march missed | Halo 3: `WATER_F0` 0.04, `WATER_K` 2 (`shaders::psh::water_fresnel`); Halo 2: its ramp, as at Retail |

A fragment at a mirror's height reads the mirror through `xps_ssr_water_mirror` (`psh::ssr::WGSL_WATER_MIRROR`). The shader scales the scene pixel, the bump displacement and the viewport bounds to the mirror's dimensions. Each tap stays inside the view.

For a single filtered water stage using the whole viewport, `water::mirror` bounds the mirror texels the shader can read. It projects groups of water triangles, including sloped stretches close to the mirror height, and allows for wave displacement, live ripples, the reflected direction and all four filter taps.

The frame graph intersects each replay draw packet's scissor with this rectangle. If no group can read a mirror, the frame graph clears that target and skips the replay. Other readers and split views retain the full mirror.

Four bilinear taps coincide up close. From 6 to 36 world units, they spread smoothly to at most 1.5 mirror texels per axis and the reflection takes up to 1.7 times the remaining ripple displacement. This softens distant reflections without another pass. The water applies Fresnel once, skips the march and glass boost and omits the extra sun spot because the mirror contains the lit scene.

For continuous rivers, `water.wgsl::river_reflection` keeps the tap spread and compensates for the extra distant ripple gain. At lake height only the mirror contributes. As the river descends or rises, its reflection blends smoothly in linear colour to the probe or cube, with screen hits under Full.

The mirror weight reaches zero at `MIRROR_REACH` or at the midpoint between overlapping mirror heights. Both boundaries lie inside the existing scissor coverage.

The stage reports its flat stretches as mirror planes (`water::planes`: triangles flat within `WATER_FLAT`, grouped within `lake::SAME_HEIGHT`; none for a cube-reflecting look, [Halo 1](#halo-1)), so `frame_graph::lake` plans the mirrors before it and the reflection copy is taken there ([graphics-options.md](post/graphics-options.md), "Reflections"). A sloped stretch (a river's run downhill) has no mirror; under Full the march still answers there. The row reaches the stage through `options::reflections()`.

## Interfaces

| Caller | Calls |
|---|---|
| `game-render::native_world_glue` (BSP load) | `level_imported::Structure::water` reads the pack by structure checksum; `h3_render::water::install` → `ProgramSet::install_level_water` (`h3_render::water::new` → `water::gpu::Water::new`) |
| `native_layers_glue::sorted_plan` | `H3WaterStage` first in the transparents slot when `Ready::h3_water` is set |
| `H3WaterStage::record` | `h3_render::water::draw`: the look blocks (`look_block`) and `Water::encode` (copies, uniforms, draws) |
| `Water::encode` | `frame_graph::reflections::group_for` for group 2 |

Group 0 holds the frame, the adapter's read-only view block at `VIEW_BINDING`, ripple resources and optional sun bindings 5 through 7. Group 1 holds the look, material maps and adapter resources starting at `LIGHT_BINDING`. Group 2 holds reflections and group 3 the scene copies.

`Water::frame_group` tracks the shared sun's generation so the cascade texture follows lighting-mode changes. Water already uses 16 fragment textures, so sampling both shadow layers per fragment requires a seventeenth slot. At the 16-slot limit each displaced vertex samples them and the fragment interpolates visibility. Small shadows can soften on coarse triangles.

A game's `water::Light` adapter supplies `water_vertex_shadow(clip_w, world, geo)`, `water_light(v, n, r)` for diffuse irradiance over π and the glint, `water_dynamic(world, n)` for local lights and `water_fog(world, eye)` for extinction and inscatter. It specifies the page bindings, view block size and optional sun.

Halo 3's (`h3_render::water`): `water_light` reads the surface's SH lightmap page through `xps_lightmap_halo3`; `water_dynamic` is the family's light list (`lights_core.wgsl`: `H3Light`, `h3_light`, `h3_lights_plain`) at the water's view block, each light through `h3_light` as the family's loop runs it, none shadowed; `water_fog` is the family's `h3_scatter` (`atmosphere.wgsl`) over an atmosphere uniform in group 1 (`level_atmosphere`: the level's materials' atmosphere, off under Halo 2's authored fog). The light list is `lights::bytes` over `lights::for_water`'s lights (the view's, culled and capped as under Rules and limits), nearest the eye first, with the day's words (the atmosphere's sun turns with the true sun as the family's does).

## Rules and limits

- The water draws first in the sorted list: over the opaque world, under every sorted transparent; it writes depth. A transparent under the surface is hidden by it.
- Multiview passes draw no water (logged once).
- A map the texture pack lacks draws a neutral stand-in (no displacement, no slope, white, a black cube), logged once.
- The local lights draw unshadowed. The sun uses separate cascades. A look whose `Options::no_dynamic_lights` is set (pack options byte 6; the look block's `curves.w`) skips the lights loop in the shader and its surfaces' bounds do not count towards the light list. **G**: the converter does not decode the tag's `no_dynamic_lights` (a bit of the postprocess `boolean_constants` by the template's register) yet, so every converted look takes the lights.
- The light list is bounded: `h3_render::lights::for_water` keeps the lights whose falloff reaches the nearest drawn (visible, lit) surface box (`Falloff::reach_squared`) and at most `WATER_MAX_LIGHTS` (8, **S**) of them, nearest a box first, once per frame in `h3_render::water::draw`. The water shades every pixel of a large surface, so the loop is a per-pixel cost: a cave with dozens of lights draws the same eight at most. `h3_light` returns at once when its distance term is 0, before the cone's `exp2`/`log2`. `h3_render::water::stats::last()` gives (lights offered, lights kept) of the last draw.
- Surfaces draw when their bounds pass the view's `visible` test (`Water::encode`).
- The animation runs on game time: the tick the frame noted (`sun_live::noted_tick`), as seconds (`water::sim::game_seconds`), stepped at the tick rate (30 a second), so a pause holds the waves and a replay reads the same ones. A frame between two ticks draws the last tick's waves.

## Underwater

`native-render/src/water/under.rs` applies the settings from the pack
(`Water::underwater`). The frame adapter queries the active BSP's waves
at the frame's noted tick with `sim_bridge::level_water::is_underwater`.

The eye is under water when a wave above the eye's z holds its x and y.
The adapter passes that result to `h3_render::water::draw`, or to
`level_water::h2::draw` on a level of another game, where only Halo 3's water
has waves to be under. The level view passes none, so that a sea's bed can be
worked on.
The setting is `under::select`'s: that of the [volume](#volumes) the eye is in, and the first of the level's where none holds it. With the eye above water, or a level with no setting, nothing changes: the look blocks keep the flag at 0 and no stage is encoded.

Under water two things run, both `fog + 0.5 T (scene - fog)`, `T = exp(-murkiness * distance)` (`under::fogged`, the CPU copy), per [the evidence](../../games/h3/notes/2026-12-09-h3-water-ripple-underwater.md):

| Piece | Where | Reads |
|---|---|---|
| The surface seen from below | `water.wgsl`, the last step before the screen, when the look block's `curves.z` is 1 (`under::set_look`: row 17 z the flag, row 18 the fog and murkiness) | the exposed colour, the fog times the exposure, the distance to the eye |
| The full-screen stage | `under::Pass`, `under.wgsl`, one triangle over the colour after the water's draw, in the same stage | a copy of the colour (the screen's values) and of the depth; the world point under each pixel from the W depth through the view block (`under::world_at`, the inverse of `h1_position`); the fog taken to the screen as the level families do |

**S**: the stage blends in the screen's space (the fog through the tone curve), and runs inside the water's stage, so a transparent drawn after it is not fogged. **G**: the engine's own test for the eye being underwater (retail sets `b103` from the XEX), `k_is_under_screenshot`, and the surface seen from below keeps the above-water refraction and Fresnel terms.

## Ripples

The opening beach has a south-facing cove at sea level. The renderer
looks for the beach palette, a submerged mouth at (48, −96) and all 24
solid bank tiles. The sheet appears as the opening survey reaches the
playable ground height, while the material reveal spreads outward.

Later destinations keep water hidden until their reveal finishes.
Removing the cove leaves the ocean visible while another south-facing
coast is active.

At later sites the pier and the gorge's lower stores floor identify
the water sheet. A submerged outer edge distinguishes the full coast
from the short pier inlet. The coast requires all 18 near-shore tiles
and dry land on three sides. Its seaward edge meets the shared offshore
sheet at |y| = 96 with matching positions and texture coordinates.

Inland banks also use sand. The terrain renderer closes exposed faces
toward the ocean only on banks where sand reaches the outer row of
cells. Sand along the gorge alone leaves these faces open.

The island, seafront and short pier share `agent_proto::hot::SEA_LEVEL`
at world z = 0 on both banks in every slot. The generator and water pass
use the same `COAST_BOUNDS` for the two full coasts. The ocean has longer
wind streaks and a bluer deep tint.

Two wave layers sample the shared slope
texture at different angles, with independent bends at fragment resolution
even on the large horizon triangles. Wind slopes fade beyond 30 world units
without damping local wakes. The inland gorge river sits at −5.5.

At Full, the first generated coast view requests a live probe of the world
and sky. Inland pools and rivers alone do not request it. A coastal view
also draws generated terrain and opaque structures into any live probe
that a world material requests at Planar.

Above the generated coast, `water.wgsl` filters the live reflection
from mip 0 at 40 world units to mip 1.65 at 160. This softens distant
cliff silhouettes without blurring tyre wakes or nearby screen hits.
The minimum upward sampling angle widens with the filter to keep the
lower half of the probe out of the horizon.

At grazing angles the ocean and its horizon use 55% of the wind slope, reaching full
strength at an absolute vertical view component of 0.38. The shader adds
footsteps, tyres and impacts afterward. Refraction retains the full waves.

The BSP worker reads `scenarios\bitmaps\water\water_mip` from the installed
Zanzibar map alongside the sand. For V8U8 the worker converts both signed
channels to biased bytes before resampling or building mip levels. This
keeps neighbouring slopes continuous across zero.

The generated sea, pier and river share one slope texture. Sheltered cuts
have gentler surface slopes and dimmer sky reflections than open water.

If the bitmap is unavailable, the worker logs
a warning and the sheets use the pool preset. Authored water keeps its own maps.

The generated river samples shadows, ripple displacement and distance fade
every two world units along both axes. Both ripple layers follow curved
texture coordinates, while impacts stay at their world positions. Reflections
fade over the last 0.065 world units of depth on the inland banks.

The ocean uses `water::COAST_LOOK` on both sides of the mesh seam. The
water pass projects the distance to the unbent scene onto the vertical
axis. A thin film over sand fades into the beach and the moving wave slopes
break up the foam. The effect ends at 0.105 world units of depth, short of
the 0.125-unit driving shelf where the wake keeps its own ripple mask.

Each bank draws one ocean to the horizon while any of its coasts is active.
The mesh uses closer spacing around the crossing and the island for fog
and shadow sampling.

The submerged sand shelf and the painted beach share the same texture
coordinates, grain and wet tint. Both use elevation relative to sea level
for the film. The shelf keeps its collision height and writes its own depth.

The first colour coordinate carries the visibility
of sand along the shoal. Between 8 and 40 world units from the camera,
refraction fades toward this value. The sand tapers into open water
before the edges of the collision shelf.

The second coordinate measures distance inside the beach terrain.
Only that terrain can produce thin film and surf. Wheel wakes still
follow the full shelf.

Generated sheets reflect nearby objects with scene depth and sample
the distant sky along the reflected ray. This keeps the
sky continuous across the local reflection probe's radius.

While either coast is visible, a shared pair of triangles extends sea
level to the horizon beyond the published banks and the far clipping
plane. The continuation draws only at clear depth. It adds no collision,
contact ripples or traversable ground and retires with the last coast.

On the ocean, overlapping wind layers use a reduced slope range.
At driver height the distant reflection fades into the lit water colour
where a wave hides the horizon. Nearby objects still use the original
ray and contact ripples retain their own strength.

Wakes follow the submerged collision hull across the shallows and the

Generated Incursion inlets use the existing ripple texture and particle
pass. The first local player's steps disturb submerged ground. A vehicle
throws spray and alternates two low-opacity foam patterns along each
wheel track when the generator supplies the ripple texture. Nearby impact
lights and decals can produce a splash, including a bed decal projected
to the sheet.

For a primary weapon that spends ammunition without an impact effect,
the renderer tests the player's aiming ray against the water, terrain
and generated hulls. This estimate omits weapon spread and moving
obstacles. The fragment shader samples ripple displacement at the
surface point even on large inlet triangles.

The active inlet mask, wet triangles and live ground height bound the effect.

In Retail and Dynamic, these sheets trace the reflected ray through
the scene colour and depth used for refraction. The shader takes up to
twelve samples and four refinements, fading to the probe or sky for a
miss, an occluder, the screen edge or a distant hit.

Halo 3's ripple pass, game-neutral in `crates/engine/native-render/src/water/ripple.rs` (`ripple_stamp.wgsl`, `ripple_step.wgsl`); the evidence is [the ripple note](../../games/h3/notes/2026-12-09-h3-water-ripple-underwater.md). Constants marked **S** are values the disc does not give; they are named once, in `ripple.rs` (`BUFFER_SIZE` 256, `WINDOW_RADIUS` 24, `MAX_PARTICLES` 256, `RING_SPEED`, `RING_CYCLES`, `WINDOW_OUTER`, `WINDOW_FALLOFF`, `MAX_FRAME_DT`) and in `h3-render/src/water.rs` (`SMALL_BELOW`, `MEDIUM_BELOW`, `STRENGTH_SCALE`, `SPREAD_SCALE`, `SAME_IMPACT`). Halo 3's executable has other values for some of them: a window of 10 units pushed ahead of the view, 2048 particles, 128 new a frame ([what the executable adds](../../games/h3/notes/2026-12-29-water-settings.md#what-the-executable-adds)).

```mermaid
flowchart LR
  E["part events (decal, light)"] --> C["ripple::note_contact"]
  C --> A["h3_render::water::stamps"]
  A --> P["Particles (CPU ring, ages by frame time)"]
  C --> F["Freshwater mesh contact"]
  M["Local biped or vehicle motion"] --> F
  F --> P
  P --> S["stamp pass: quads, additive, Rgba16Float"]
  S --> T["step pass: height, 2 slopes, weight"]
  T --> W["water.wgsl: slope, foam, vertex lift"]
```

| Piece | What it does |
|---|---|
| `Stamp` | position, radius, strength, pattern slice, ring cycles, life, spread: the neutral input; `Ripples::spawn` |
| `Particles` | the live stamps, a ring that drops its oldest past `MAX_PARTICLES`; aged by real frame time (`Ripples::frame`, at most `MAX_FRAME_DT`); retail's memexport spawn and update are this CPU copy (**S**) |
| `Window` | what the buffers cover: on water with an array of waves Halo 3's, radius 10 and shifted ahead of the eye by 0.95 of a half-width times `min(level length of the view's direction / sine of the half-angle to its corner, 1)` (`Eye::of`), so it reaches 38 units ahead; on any other, 24 units about the eye |
| Stamp pass | each particle a quad in the window (`ripple_uv`: `d / sqrt(|d|)`, shared WGSL with the water), `x = (pattern.r - 0.5) * amplitude` times a ring cosine, `y` a window weight, summed additively (`stamp_texel`) |
| Step pass | `step_texel`: height, slopes by one-texel differences, weight (the additive sum of overlapping stamps, clamped to 0 to 1), each 0.5-biased, edge mask 0.497 |
| Water read | slope added (gain 6, buffer v to the frame's x), the slope divisor's floor becomes `1 + sx + sy` in 0.3 to 2.1, foam `clamp(max(foam, weight), 0, 1)`, vertex lift `0.1 h min(10 bank + 0.1, 1)` with the chop divided by `1 + 3 |h|` |
| Off | the window block's `w` is 0 with no live particle; every read sits behind it and the neutral values add nothing, so the output is the water without ripples |

Bindings: group 0 from `gpu::RIPPLE_BINDING` (window block, slope buffer, sampler). The pattern is the pack's `water_ripples` array; without it the buffers exist and no ripple starts.

Stamps come from the engine's decal and light part events (`part_scene::account` offers each as a `Contact`); the Halo 3 adapter keeps those within `MIRROR_REACH` of a water plane's height and inside its bounds, sizes them by the effect's scale, and makes each stamp from the first liquid material's definition (`stamp_of`) by the sums of Halo 3's engine (`h3_water::ripple::made`, [the note](../../games/h3/notes/2026-12-29-water-settings.md)).

On the Halo 1/2 adapter, built-in parts styled `freshwater` bind one generated 32×32 radial pattern (`game_render::native_water_authored::interaction`). The stamp shader supplies the travelling rings. Each BSP shares the Studio pick mesh with its own interaction state. A short vertical ray checks the actual triangles, including sloping rivers and parts that reflect a cube.

A decal or light within 0.14 world units of the water starts a ring. Coincident events in one draw share a stamp. An impact without a part event produces no ring.

The frame callback records local user 0’s biped position or the root of its mounted vehicle. Movement of 0.16 world units on foot or 0.30 in a vehicle can start a wake when the feet or hull intersect the surface. Changing handles or moving at least two units in one step resets the trail.

**Halo 3's ripples elsewhere.** A pack with Halo 3's water laid in it and no ripples of its own takes Halo 3's definitions and shapes (`level_water::surfaces::apply_from`). A contact with such water stamps the definition of its size as Halo 3's engine makes one of it: radius, first shape, ten times the height, the mean of its life, and the width its speed gives it, at most 0.91 units a second (`Interactions::halo3_impacts`, `h3_water::ripple::Ripple`). The engine also scales height and speed by how fast the thing that hit the water moved, which a `Contact` does not carry. The rise and fall curves, the scatter and the change of shape over its life have no input in `Stamp`. A biped's or a vehicle's motion makes no wake in it. A level with `freshwater` too draws that water's rings through the first of Halo 3's shapes, for a level has one array of them.

These visual stamps share the ripple window and leave simulation height and buoyancy unchanged. Other objects and the Halo 3 adapter have no motion feed.

## Waves as simulation state

The waves carry buoyancy, so they are simulation state every peer shares: a function of the surface's place and the game tick, never a wall clock, with no render type in the maths.

| Piece | Where |
|---|---|
| The clock: `game_seconds(tick)` (30 ticks a second) | `sim-core/src/water.rs`; the water stage reads the same function |
| The wave maths: `signed`, `displacement_texel`, `Wave`, `displace` (the vertex stage's, one source; `water::reference` re-exports it) | `sim-core/src/water.rs` |
| A look's wave values and a displacement array read on the CPU (`WaveLook`, `Texels`: bilinear within a slice, two slices mixed, as `water_array`) | `sim-core/src/water.rs` |
| The query: `WaveSurfaces::sample(position, tick)` gives the surface height and normal; `sample_under` the same only for a point under the surface, returning before the normal's four extra height taps for a dry point (with several bodies held it filters the full sample, so the nearest body is chosen as `sample` chooses it); `Bodies::depth` how far a point is under it | `sim-core/src/water.rs` |
| The active BSP's wave data | `h3_game::level_water` reads the imported water pack with its displacement and painted shape textures, and lays the Halo 3 water of the map's `water` items (`level_water/placed.rs`) through the code the picture is laid by (`level_water::surfaces::apply_from`, without its feature `gpu`), over the level's own water and ground read from its file. `sim_bridge::level_water` publishes that data in the simulation's World and shares it with the BSP's underwater render pass. |

The CPU lifecycle loads the wave data when the structure BSP activates.
It drops the data on deactivation and rebuilds it for a restored BSP.
Sidecar packs are selected in path order by BSP index and structure
checksum. Dry BSPs, surfaces missing displacement data and the water of
other games contribute no waves. An import's water and what is laid beside it
are two bodies, each in its own volumes.

What a player floats in is read from the map's import, its items and its file,
which every player of the map has. No setting is read, nor whether the player
has Halo 3. The level's file is opened only where the items have Halo 3's
water. The simulation takes a level's whole opaque ground for the shore, the
picture what the native renderer draws of it, so waves near a bank can differ
where the two do. `water.reload` lays the picture again; the simulation reads
the items when the BSP next loads.

Loading consumes the body through `WaveBody::indexed`, which indexes each
sheet (`Index` in `sim-core/src/water/grid.rs`). Every sheet keeps its corners' XY
bounds, widened by a thousandth of the span plus 0.01 world units: a point
off them has no candidate, far enough out that no weight can meet the edge
tolerance, so an object away from the water walks no triangles. Large sheets
also keep an XY grid of candidate triangles in source order (`sim-core/src/water/grid.rs`).
A cell excludes a triangle only when a barycentric weight cannot meet the
query's edge tolerance anywhere in the cell.

The centre and each normal tap
look up their own cell. Small sheets and heavily overlapping sheets
have no grid, and a point inside the bounds walks the whole sheet; a sheet
with a non-finite corner has no bounds.

The query takes the triangle of the surface holding the point's x and y (of several, the one whose height is nearest its z), mixes its corners' uv, amplitude, depth and shape coordinates, and adds the displaced rise times the normal's z to the surface's height. The normal is the slope of that height 0.05 world units either side. The forward and side shifts the vertex stage also makes do not change a point's height to first order and are left out; the painted global shape is read from its map as the shader does.

The buoyancy step reads `Bodies`: `sim_objects::buoyancy::step_in(bodies, tick, floater, position, motion, dt, gravity)` takes each of a floating body's eight points (the corners of its water box), reads each with `Bodies::sample_under` (a dry corner costs one height query) and, under the surface at the game tick, adds a push along the wave's normal of `mass / 8 / density * min(depth / box height, 1) * gravity` and a drag against the point's velocity less the water's flow (`Sample::flow`, its volume's), so a river carries a thing up to its own speed, as a change of linear and angular velocity (the torque over a box's inertia).

The values come from the object's own definition through `sim_objects::object_floats` (the order: a game's `FloaterSource` that claims the definition's format; a claimed definition that gives no valid values has no lift, `Source::Unlifted`, the neutral box at density 1000, so it takes drag and stands on the bottom; only a format no source claims takes the named neutral default, logged once per definition): Halo 3's `vehi` extension ([vehicles.md](../../games/h3/vehicles.md), "Buoyancy"), `bipd`, `bloc`, `scen`, `mach`, `weap` and `eqip` extensions (`h3_sim::water`; [objects.md](../../games/h3/objects.md), "Buoyancy"), Halo 1's `phys` (`h1_sim::floats`: density over `water_density`, `water_depth` the box height, `water_friction` the drag; a Halo 1 biped, weapon, equipment, garbage, scenery or crate has no water term, so the source answers a box at density 1e9 with no drag, [Water](../../games/h1/physics.md#water)), and for a Halo 2 definition, which has no water field in `obje`, `phmo` or `vehc`, the base source `sim_objects::phmo_floats::Halo2Floats` (always registered, `FloaterSources::base`), which computes the values from the definition's physics model: density is the bodies' mass (kilograms) over the volume of their shapes (spheres, pills, boxes, convex polyhedra, through lists, MOPPs and type 6 shapes) in cubic world units (1 wu = 3.048 m) over water's 28,316.85 (1000 kg/m^3), floored at 0.05; the box is the bounds of the heaviest body's shapes and the bodies on its node; the drag is the kind's neutral drag. Retail densities are 0.23 for the Warthog, Ghost, Spectre and crates, 0.05 for small gear and 0.35 for the tanks, so every vehicle and crate floats and no per-class override exists ([the table](../notes/2026-12-10-halo-2-phmo-densities.md)).

A dead biped, and a definition with no physics model, mass or volume, takes the named neutral default (vehicle density 0.5, crate 0.7, biped 1000 so it takes drag and no lift; box the cube in the bounding sphere), logged once. Halo 1's density is its `phys` density over `water_density` and Halo 3's the material's class value, each a body's density against water's 1, as this one is. A level plays definitions of any game under any sandbox, so the definition's format picks the source, not the sandbox.

`sim_bridge::sim_vehicle::water::phase` runs once at the end of each tick over every parentless dead biped, vehicle and crate with a physics body (a living biped wades at full speed, as in all three games), from the active BSP's World snapshot (and every item, scenery and machine whose claiming source lists it in `FloaterSource::kinds`: Halo 2's lists item, Halo 1's item and scenery, Halo 3's all three). The match's physics is one setting and the water follows it: the lift is weighed against that physics' gravity (`sim_objects::gravity`), and under Halo 1's a vehicle is floated by its own step (`MovementStep::reads_water`, [physics.md](../../games/h1/physics.md), "Water"). Nothing changes for a level with no registered body (`step_in` returns the motion as it came) and Halo 2's sim has no water test to route: no Rust sim crate (`sim-havok`, `sim-objects`, `sim-world`, `sim-bridge`) read a water plane, volume or medium before it, the original Ghidra survey found no water, buoyancy or liquid routine, `h3_convert` emits water only as the render pack's surfaces, and the phase returns before touching the object table. Halo 1's `sim-collision` `queries::liquid` is a flat-plane test on Halo 1's structure, not reachable from a Halo 2 level.

Tests: `sim-core` `water::tests` (the clock, the array's slice mixing, the height and its tick dependence, the registry), `h3-game` `level_water::tests` (animated queries, sorted sidecar selection and missing maps) and `level_water::placed::tests` (a crate floats on Halo 3's style and not on Halo 2's, the simulated height is the drawn one, two players have the same bodies, a flow carries, `floats` off), `level-water` `volumes` and `split`, `sim-bridge` `level_water::tests` (BSP reload, independent World snapshots and wet impulse), `sim-objects` `buoyancy::tests` (a body under the surface is pushed up and tilted by a slope, out of water none, the normal, the drag, the tick and no registered body) `phmo_floats::tests` (shape volumes and bounds, a hull's volume from any origin, the reader over a synthetic `phmo` with a MOPP, list and shared four-vector blocks, the walk from a definition, the density floor, and a Halo 2 crate lifted by `g / 0.2295` where the neutral crate gets `g / 0.7`), the disc test `sim-bridge` `phmo_floats_disc` (the table of the note and a sweep of every `phmo` on the disc), `object_floats::tests` (`a_claimed_definition_with_no_values_has_no_lift`: a vehicle, crate and biped of a claimed definition with no values lift 2000 times less than the neutral vehicle and still take drag; a vehicle and a crate float, a biped stands on the bottom, a Halo 2 Warthog rises on a wave body and is untouched with none, a claiming source's values, a floating biped), `h3-sim` `the_halo_3_floater_source_reads_each_kinds_own_area` and `water_tests` and `h1-sim` `floats::tests`.

## Evidence

- The shader's decode, values and maps of Valhalla's `riverworld_water_rough`: [tools/h3/notes/2026-12-06-water-shader-evidence.md](../../games/h3/notes/2026-12-06-water-shader-evidence.md).
- The streams: [tools/h3/notes/2026-12-06-water-streams-evidence.md](../../games/h3/notes/2026-12-06-water-streams-evidence.md).
- **S**: the light. Retail reads its lightmap's two layers (`(a + b) * 2 - 2` times `c210` and the layers' alphas); the bundle holds SH, so the water takes the SH irradiance for its bent normal.
- **S**: the atmosphere. The `rmw ` look holds none; the water takes the level's materials' (every material of a level takes the camera's setting), evaluated per vertex on the displaced position as the family evaluates it on the undisplaced one. The lamps' albedo is the water colour times `watercolor_coefficient` and their weight the bank less the foam; retail's water light pass is not traced.
- **S**: the animation functions. Every animated value is read as a ramp from its function's first value to its second over its period (types 2 and 8 on Valhalla).
- **S**: the slices. The arrays' two nearest slices are mixed; Xenos' filter across slices is not traced.

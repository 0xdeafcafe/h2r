# Native world: the other layers and the BSP scene walk

Status: Built. Part of [native-world.md](native-world.md) (stage 1b).
Code: `crates/engine/native-render/src/{layer_pass,layer_items}.rs`, `crates/engine/render-bridge/src/{native_layers,cut}.rs`, `crates/engine/scene-extract/src/layout/{world_layers,world_ranges}.rs`.

The world's other layers draw natively, and the guest's BSP scene walk runs in Rust. Layers 1, 3, 5, 7, 8 and 20 and layer 2 draw from the scene's plan, and the guest builds no entry for them.

| Layers | Slot | Producer |
|---|---|---|
| 1, 3, 5, 8, 20 | 1, opaque base (`ViewSlot::OpaqueBase`) | `native_world` (3), `native_layers` (1, 5, 8, 20) |
| 7 | 3, after the object shadows (`ShadowsAndLayer7`) | `native_layers` |
| 2 | 6 (`Layer2`), with its stencil bracket and non-standard handlers | `native_layers` |

## Layer ownership

`one_frame` schedules the scene's layer passes. `layer_items::world_slot`
assigns the slot. `layer_pass::plan` records draws and names refused items
by slot. The frame consumes the plan without editing guest item masks or
installing an observer around indexed draws.

## Native opaque layers

The main scene draws BSP clusters and placements in the layer slots listed above. The view's inputs select the attachments, stencil state and sampled textures.

| Layer | Rule |
|---|---|
| 1 | Replaces a draw only while target 1's attachment header is bound. Texture inputs must resolve to views the program can sample. The two-copy reservation records the entire indexed range on every live target copy before replacing the D3D submission. Colour and depth/stencil writes use the original attachments and feed the usual RTT and depth tracking. Alternate views and special handlers keep their own D3D setup. |
| 1, stencil shader | A shader can move an immediate `v10` (mask `0x0400`) to diffuse colour. For ordinary projected 2D fetches the translator accepts an absent immediate when its only output is diffuse and neither the general nor the final combiner reads it. Position and consumed colour still require a supplied value. |
| 3 | Uses the texture view from the resolved D3D draw. It pins target 1's colour attachment and resolves the engine texture 3 header through the RTT path. All three views must hold the same GPU texture on each live copy, the guest dimensions must agree and the texture must use linear texel addressing. This works with either owner of layer 1, because both write the same attachment. |

The sorted BSP path prepares the vertex program for each classification and the stage binding recipe for each shader, LOD, layer, pass and implementation when the BSP loads. Section preparation reads the live section's declaration, bitmap residency and palette, index windows and target identities.

Render-target samples resolve against their current contents in submission order. The menu's unlightmapped implementation uses its own declaration and program. A part can draw without a lighting vector when its selected implementation has its required inputs.

## Native BSP scene walk

The walk goes off with the rest of the native renderer.

| Guest boundary | Work done in Rust | State handed to the next stage |
|---|---|---|
| `WORLD_CLUSTER_RECORDS` and `WORLD_PLACEMENT_RECORDS`, from the main camera gather, and a light's in the light frame body ([native-light-gather.md](../lighting/native-light-gather.md), L3) | Walk the current visibility lists in their original order. In a light's kind only the record cursor advances; the main view's count is left. Read projection depth, pixel scale, cluster bounds and placement spheres. Compute the screen-size byte, placement fade and fog flags. | Publish the same record indices, lightmap implementation, placement matrix pointer, subpart bitmap allocations and resident resource stamps. A cold resource can enqueue I/O. A mixed walk falls back before publication and retries each resident row at `WORLD_VISIBILITY_FLAGS`. The guest handles each cold row in place. The following object gather sees both record counters. |
| `WORLD_PART_MATERIAL`, first part at the main scene loop in `0x44ac0` | Examine every visible part in one BSP record. Compute its material visibility, subpart visibility, shader LOD and layer mask. An eligible record appends its items in guest order, bypassing the remaining material queries, `GEOMETRY_SUBMIT`, its LOD queries and item appends. | The ordinary shader, argument, callbacks, selector, LOD, mask and aggregate list mask remain available to every later layer. The per-part centre and clipping plane live in caller scratch, and only the transparent producer exports them. A visible transparent producer, shader override or unknown material keeps the complete section on the guest path. |
| `LAYER_BUILD` and `WORLD_GEOMETRY_BUILD` | Emit the standard BSP sort slots for opaque, water and fog entries. An unsupported callback runs with the original caller frame and can mutate the list. | Rejected slots retain their writes, including undefined words inherited by later candidates. The original sort still orders ties and layer-5 entries. Objects and custom handlers keep their place. |
| `RENDER_STATES` and `WORLD_PART_EMIT`, inside an opaque BSP draw | Use the render-state port through the first necessary guest call. Elide repeated simple states when the shadow matches and the push header is unique. Use the one-range emitter when visible subparts tile the part's indices. | Changed states and shared push headers still reach the device. The emitter flushes textures and emits the same indices and topology. A masked strip needs exactly one subpart. The placement constants, shader cache, lightmap binding and stencil tail still execute. |

### Sorted handler

The scene draws layer 3's structure items, so the guest's sorted handler `LIGHT_GEOMETRY_DRAW` (`0x0004d0b0`) never draws a BSP part. No Rust answers it and nothing sets D3D state for it.

Each part draws with its material's resolved implementation (`tags_material::ResolvedImplementation`, `native_render::look`): the pixel-shader definition with its variant combiners and patched constants, the vertex and pixel constants, the stage textures and the sampler and render states, through the shader translator. The shader context the guest's `0x00016b90` keeps at `0x00485b48` is not read or written.

### Counters

The A/B method for this walk is in [notes/native-ab.md](../../../graphics/notes/native-ab.md).

| Frame column | Counts |
|---|---|
| `native_world_walk_sections` | published render records |
| `native_world_sections_prepared` | sections appended in Rust |
| `native_world_builds_skipped` | guest build callbacks replaced in Rust |
| `native_world_entry_passes_skipped` | whole entry dispatches bypassed |

`scene_extract::layout::world_ranges::emissions` reads the index spans for
object and light extraction. It merges adjacent visible list spans and
keeps strip restarts separate.

## Target 1's headers

Target 1 has two guest headers. The scene's main layer-1 site (`0x0002be45`) asks `0x00014bc0` for it before the layer. `0x0001dcf0(1)` gives the attachment header at descriptor `+0x18` when the descriptor is enabled and `+0x78` is positive, and `0x0001dcc0(1)` returns the texture header at `+4`.

Equal guest dimensions alone do not establish the same target. The native stage suppression counters show committed draws. Frame and pass colour checks use the agent API (`render.frame` and `render.stats`).

## Scene and exceptional draw sites

The retail return sites distinguish uses of the same layer number.

| Site | Draw calls | State and ownership |
|---|---|---|
| Scene kinds 1 and 2 | Layer 1 `0x0002be45`, layer 3 `0x0002bed0`, layer 5 `0x0002bf34`, layer 8 `0x0002bfa5` | Layer 1 binds target 1 and usually clears. Layers 3, 5 and 8 select the scene target at `0x004858b8`. Layers 1 and 3 start with stencil mode 1. Layers 5 and 8 start with mode 0. Layer 8 also requires the byte at `0x004ba022`. |
| Scene middle | Layer 7 `0x0002c034`, layer 2 `0x0002c05b` | Layer 7 follows `0x000335e0` and precedes the dynamic lights. Layer 2 draws after the lights and after `0x0002c370(1)`. Both take their setup through `0x00044370`. |
| Alternate scene kinds | Layers 1, 3, 5, 2 at `0x0002bd57`, `0x0002bd6f`, `0x0002bd87`, `0x0002bda3` | All use the general layer begin. The main scene's target-1 and clear sequence is elsewhere. |
| First person | Layers 1, 3, 8, 7 at `0x000400a6`, `0x00040131`, `0x000401a2`, `0x0004026c` | The first-person list and projection are separate. The two scene calls to this chain straddle the first-person light step. |
| Sky | `0x0002c0bc` to `0x0003ede0` to `0x0004c690` | The sky has its own setup inside a stencil-mode-2 bracket, and its renderer issues an indexed strip at `0x0004c976`, with shader layer 15 and explicit cull disable. This path sits outside the layer loop and the diagnostic labels its indexed draw `Sky`. |

Within the normal geometry handler, the layer-5 object branch at `0x0004d22f` can select a subpart mask after resolving the object's geometry. The emitter at `0x0004daa0` can issue multiple indexed slices from that mask, and layer 5 sorts with `0x0003bbd0`. A replacement preserves both the slices and their order.

The geometry handler switches stencil immediately before the emitter in layers 1 and 3, then runs its stencil tail after the emitter. Its prefix also handles per-record fade and geometry state. The same layer's entries may use other handlers from the live list, so a replacement needs the observed standard geometry call as well as the layer id.

## Related

[native-world.md](native-world.md), [native-world-materials.md](native-world-materials.md), [native-light-gather.md](../lighting/native-light-gather.md), [native-objects.md](../objects/native-objects.md), [occlusion-culling.md](../../engine/occlusion-culling.md).

# Compiled shaders

Status: Partly built. Built: the data and the shaders that make it. Design: a renderer that draws one ("What the game needs").
Code: `crates/formats/shader-program/src/` (`Cooked`, `Program`, `ObjectBlock`), `crates/tools/shader-edit/src/graph/graph.wgsl` (what every program shares).
Tests: `crates/formats/shader-program/tests/cooked.rs`, `crates/tools/shader-edit/tests/graph.rs`.
Switch: none.

A shader of our own, once it is compiled, is a `Cooked`: WGSL, the pictures
it draws from, its values and how it goes over what is behind it. The
editor that makes one is [shader-documents.md](../../tools/shader-edit/shader-documents.md).
A renderer needs this page and nothing of the editor.

## The program

`Program::module(host)` is the WGSL
with the host's camera ahead of it. The text depends on the graph alone.
Every input that can hold a value has a place in `values`, wired or not, in
order of node and input, so a wire moves no value.

| Group | Binding | What |
|---|---|---|
| 0 | the host's | the camera |
| 1 | 0 | uniform `GraphMaterial`: `array<vec4<f32>, 128>`, one input each |
| 1 | 1 to 8 | the pictures, `Program::pictures` in order |
| 1 | 9 to 16 | their samplers, which repeat or stop at the edge |
| 2 | 0 | storage: the palette, three rows `(m0, m1, m2, shift)` a node |
| 2 | 1 | uniform `GraphObject`, 224 bytes, written by `ObjectBlock::to_bytes` |
| 2 | 2, 3 | the cube around the object, looked up by world direction, and its sampler |

A program declares only the pictures it uses. The layout is the same for
every program, so one pipeline layout serves all, with any picture in the
places left over.

The host supplies three functions and bind group 0:

| Function | What |
|---|---|
| `graph_clip(world: vec3<f32>) -> vec4<f32>` | the vertex's clip position |
| `graph_depth(position: vec4<f32>) -> f32` | the depth to store, from the pixel's `@builtin(position)` |
| `graph_fog(colour: vec3<f32>, world: vec3<f32>, adds: bool) -> vec3<f32>` | the colour under fog; `adds` for light added to the picture |

`HOST_PREVIEW` is the host of a preview: one matrix and no fog.

The entry points are `vs_object`, `fs_main` and `fs_glow`. `fs_glow` draws
the glow alone, for a target that is blurred and added; it is worth drawing
when `Graph::glows`. The vertices are those of
`h3_render::objects::ObjectVertex`: position, normal, binormal, tangent,
UV, four node numbers, four weights and a colour at locations 0 to 7.

| `Look::cover` | Blend | Depth write | `fs_main`'s alpha |
|---|---|---|---|
| `solid` | none | yes | 1 |
| `cut_out` | none; opacity under a half is discarded | yes | 1 |
| `blend` | source alpha, one minus source alpha | no | opacity |
| `add` | one, one; the target's alpha kept | no | 0 |

`Look::two_sided` turns culling off. The normal then faces the side being
drawn.

## What the game needs

Nothing in the game draws a `Cooked` yet. These are the pieces, in the order
they build on each other.

1. **A content item.** A kind beside `material-look`
   (`crates/formats/content/src/package/manifest.rs`) that names a shader
   tag by path and a cooked file. Client scope, and it changes no map.
2. **Claiming parts.** A part whose shader tag has an item goes to the new
   stage, as `native_objects_glue::is_family` and `family_parts` send a
   Halo 3 part to its own. `h3_render::objects::vertices` reads the vertices.
   `native_first_person_load` claims the same parts, or a weapon in the hand
   keeps its old shader.
3. **An object stage**, like `h3_render::objects::ObjectStage`, with the
   bind groups above and one pipeline layout. A white picture fills the
   places a program leaves.
4. **The host**: `native_render::family::VIEW`, then `graph_clip` over
   `h1_position`, `graph_depth` over `h1_w_depth`, and `graph_fog` over the
   frame's fog.
5. **Pipeline states** from the `Look::cover` table. Solid and cut-out parts
   draw with the solid objects, and the others in the sorted transparent
   layer. The depth test is `LessEqual`. The front face is the game's
   winding.
6. **An `ObjectBlock` a draw.** The camera and seconds, the change colours,
   `BODY_VITALITY` and `SHIELD_VITALITY` (`frame_scene::object`), and the
   functions `Program::functions` names. The light is the object's
   `frame_scene::Lighting`, whose colours are half of what is drawn and
   whose directions point away from the light:

   | Field | From |
   |---|---|
   | `key_colour`, `key_direction` | twice the primary colour, its direction turned round |
   | `light[0]` | twice the ambient colour, plus half the secondary colour |
   | `light[1..=3]` | the secondary colour times each part of its direction, turned round |

   The two `light` rows are an approximation, not checked in a picture.
7. **The cube**: the nearest reflection cube with its mips, looked up by
   world direction. Black until there is one.
8. **Glow**: where `Cooked::glows`, `fs_glow` drawn additively into the
   target the frame blurs, tested against the same depth.
9. **Live changes.** `render.reload` cannot carry one: `hot_render::iface`
   takes only a stand-in for a translated program. An agent method takes a
   shader path and a `Cooked`, keeps the old one when the new fails, and
   writes only the values when the WGSL is the same.
10. **Studio's preview** draws the same module under
    `shader_edit::graph::HOST_PREVIEW`, on a ball and on a model.

## Not verified

- What the frame's alpha means after a solid draw. A solid program writes 1.
  If the retail glow pass reads the target's alpha, that is wrong.

## Related

- [shader-documents.md](../../tools/shader-edit/shader-documents.md): the
  graph and its editor.
- [material-look.md](../../engine/native-render/material-look.md): the
  content item that changes a retail shader.

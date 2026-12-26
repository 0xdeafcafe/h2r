# Shader documents

Status: Partly built. The documents and the compiler are built. Studio has no page over them, and no renderer draws a compiled graph; Studio's Shader tab writes tag fields directly ([rich-editors.md](../../apps/studio/rich-editors.md), "Shaders").
Code: `crates/tools/shader-edit/src/instance.rs` (`ShaderTag`), `instance/template.rs` (`Template`), `instance/tree.rs` (the animation tables), `instance/view.rs` (`View`); `graph.rs` (`Graph`), `graph/kinds.rs` (`Kind`), `graph/document.rs` (`Document`, `Op`), `graph/compile.rs` (`Program`, `Cooked`), `graph/graph.wgsl`, `graph/object.rs` (`ObjectBlock`).
Tests: `crates/tools/shader-edit/tests/instance.rs`, `tests/graph.rs`.
Switch: none.

`shader-edit` holds the shader a person edits, without a window: named
values, wires and undo. It reads no file, clock or game, and builds for
wasm32. It has two documents: a retail shader tag, and a shader of our own.

## A retail shader

`ShaderTag::open` takes a loose `shad` and, when the owner has them, its
template (`stem`) with its passes (`spas`). The record layouts are
[shader-instances.md](../../formats/tags/shader-instances.md).

```mermaid
flowchart LR
  T[Time or an object function] --> C[Curve]
  C --> S[Slot: picture, colour or numbers]
  S --> P[Pass: layer, stage, register]
  C --> P
  P --> O[The shader and its settings]
```

`ShaderTag::view(lod)` makes that graph from the document each time; it
holds nothing of its own. Every field in it has the path `tag.set` takes.

| Slot | Name | Reads as |
|---|---|---|
| Bitmap | `Base map`, `Self-illumination map`, `Alpha test map` or `Specular map` when the shader's own parameters name it, else `Bitmap 2` | picture, image, mip softness |
| Colour | `Colour 0` | `0xaarrggbb` |
| Vector | `Vector 0` | four numbers |

A template's own names for its slots are not on the disc, so the name of
any other slot is its kind and number, and the wire says what reads it:
`texture stage 1`, `final combiner c0`, `vertex constant c22`.

### Edits

| `Edit` | What it writes |
|---|---|
| `bitmap` | the slot, the shader's own parameter for that picture, and the list of images the game loads ahead |
| `image`, `softness`, `colour`, `vector` | the slot |
| `curve`, `drive` | an animated value's curve, and what moves it: game time or an object's function |
| `animate` | a new curve, wired everywhere the template reads the slot; the animation tables are laid out again |
| `stop` | the curve taken out; one that slides, scales or turns a picture stops that picture's whole movement |
| `setting` | a root value and the compiled copy the tag keeps of it |

`set_template` changes the template. Each edit is one undo step, and
`apply_run` makes one step of a drag.

### The same bytes

- `write` answers the tag that was opened, unchanged, when no field
  differs from it.
- After an edit, every field no edit touched is written as it was read:
  padding, unread words and arrays the tag shares with itself.
- The animation tables keep their own layout until `animate` or `stop`
  changes which slots are animated. They are then laid out whole, with
  repeated rows shared.

## Our own shaders

A `Graph` is nodes and wires that end at one `Surface`. It compiles to WGSL
for our renderer and has nothing of the Xbox in it.

```
 Texture ── Tint ── Detail ──────────────> colour     ┐
 Team colour ┘                                        │
 Normal map ─┬───────────────────────────> normal     │ Surface ── WGSL
             ├── Fresnel ── Reflection ──> reflection │
             └──────────────┘              glow ...   ┘
```

| Group | Nodes |
|---|---|
| Pictures | Texture, Normal map, Detail |
| Colour | Colour, Tint, Glow, Mask, Combine, Split |
| Shape and light | Fresnel, Reflection, Mix normals |
| Movement | Scroll, Distort, Pulse, Noise, Lines, Time |
| Numbers | Number, Range, Sum |
| The object | Damage (health and shield), Team colour, Object function |

`Kind::all` lists them for a menu, with `label`, `about`, `inputs` and
`outputs`. `Template::ALL` has seven graphs to start from: glow strip,
metal, glass, energy shield, hologram, water and skin.

### Types

A wire carries a number, a place on a picture, a colour or a direction. The
one conversion is a number into a colour, as a grey. Any other mismatch,
and a loop, is refused with a sentence that says what to put between them.
An input with no wire uses its own value, the model's UVs or the model's
normal.

### Edits

`Document::apply` makes one `Op`, one undo step; `apply_run` makes one step
of a drag. `copy` and `Op::Paste` carry nodes with the wires among them. A
removed node's number is not used again. `Applied::program` says whether to
compile again.

| Change | What it costs |
|---|---|
| a value, a name, a node's place | new numbers in one buffer at most (`Graph::values`) |
| a wire, a node, a picture, a setting, the look | `Graph::compile` and a new shader module |

### The program

`Graph::compile` answers a `Program`; `Program::module(host)` is the WGSL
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

### Saved forms

`Graph` is what Studio saves and opens; `Document::open` refuses a damaged
one with the reason. `Graph::cook` makes a `Cooked`: the program, the values
and whether it glows, for a renderer that knows nothing of graphs. Both are
plain serde types.

## Rules and limits

- A shader whose bytes are part of another tag (`Body::Alias`) is refused
  with the owner's name.
- A slot is animated only where the template reads it, in the lanes it
  reads. Moving a picture that does not already move is refused: it needs a
  template whose vertex program takes the movement.
- A shader has at most 256 animated value groups, 512 rows to a table and
  127 rows to a range; an edit past that is refused.
- A template that reads more slots than the shader has is refused with both
  counts. An animated shader keeps its template: its animations name that
  template's registers.
- A curve the game does not evaluate is refused.
- A graph has at most 256 nodes, 128 values, 8 pictures and 8 object
  functions. The edit is allowed and `compile` refuses with the count, except
  for nodes, where the edit is refused.
- Colours are the values the game's textures hold: a host makes no sRGB
  conversion.
- A texture with no picture chosen is white and a normal map flat.

## Not verified

- `parameter_bitmaps`' second index is left as it is when a curve is
  removed. Nothing the game draws reads it.
- A shader with an animation added here has not been drawn by the game.
- No graph has been drawn. The tests check the WGSL with naga, not the
  picture.

## Related

- [shader-instances.md](../../formats/tags/shader-instances.md): the tags.
- [effects.md](../../formats/tags/effects.md), "Function data": the curves.
- [rich-editors.md](../../apps/studio/rich-editors.md): Studio's Shader tab.

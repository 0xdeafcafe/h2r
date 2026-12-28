# Shader documents

Status: Partly built. The documents, the compiler, Studio's calls and its Material screen over them ([material.md](../../apps/studio/design/material.md)) are built. The game draws no compiled graph; Studio's preview does.
Code: `crates/tools/shader-edit/src/instance.rs` (`ShaderTag`), `instance/template.rs` (`Template`), `instance/names.rs` (`Names`), `instance/tree.rs` (the animation tables), `instance/view.rs` (`View`); `graph.rs` (`Graph`), `graph/kinds.rs` (`Kind`), `graph/document.rs` (`Document`, `Op`), `graph/compile.rs`, `graph/graph.wgsl`; `canvas.rs`, `graph/canvas.rs` (`Shape`, `Hit`), `graph/find.rs` (`find`); `crates/formats/shader-program/src/` (`Cooked`, `Program`, `ObjectBlock`); `crates/apps/studio/src/app/shader_edit.rs`, `api/shader_graph.rs` (`shader.view`, `shader.edit`, `shader.graph.*`).
Tests: `crates/tools/shader-edit/tests/instance.rs`, `tests/graph.rs`; `api/shader_graph/tests.rs` in Studio.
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
| Bitmap | `Base map`, `Bump map`, `Reflection map`, ... | picture, image, how many sizes smaller a copy is loaded (`lod_offset`; the edit is `softness`) |
| Colour | `Highlight, head on`, `Reflection tint, at the edges`, ... | `0xaarrggbb` |
| Vector | `Detail tiling`, `Highlight from lights, head on`, ... | four numbers |

The wire says what reads a slot: `texture stage 1`, `final combiner c0`,
`vertex constant c22`.

### What a slot is called

A template's own names for its slots are not on the disc: the lists that
hold them are empty in every template. `ShaderTag::names` works each one
out from what reads it (`instance/names.rs`):

| Slot | Named by |
|---|---|
| Bitmap | the shader's own parameter for it when it has one, else the pass and the texture stage that samples it |
| Colour | the pass and the combiner constant it goes to |
| Vector, a tiling | what the pass's vertex program does with the register: the stage whose picture it places |
| Vector, a colour | the register the program reads as the colour head on (`v10`) or at the edges (`v11`), and the pass |

`Named` also says whether a slot's numbers are a colour, and what each
number the template reads does: `Across`, `Down`, `Shift across`. A slot
the tables do not know, or that nothing reads, keeps its kind and number
(`Vector 3`) with `known` off. How each table was read is in the
[slot names note](notes/2026-12-26-slot-names.md).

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

### How it glows

A glow picture is grey: it says where a thing glows and how much. The colour
is the shader's, a colour slot named "Self-illumination colour", and a curve
of colours stands in for it when the glow moves. `ShaderTag::glow` reads the
two together and `glow_edits` makes the edits of one change
(`crates/tools/shader-edit/src/instance/glow.rs`).

| `Swing` | The curve |
|---|---|
| `Still` | None: the slot's own colour |
| `Gently`, `Evenly`, `Jumps` | Waves 2, 4 and 6 of the game's, between two colours |
| `Own` | Any other, drawn on a canvas. It can be read and another put in its place |

A still glow that begins to swing goes from three tenths of its colour to the
whole of it, in 4 seconds. One that is made still keeps its brightest colour.
Time or a value of the object moves the curve; only the first has a length.

`Glow::differs` says whether a colour, the swing or its time is another than it
was, and `glow_back` makes the edits that put that one part back. A swing goes
back as a wave with the colours and time there are; one that is stopped now, or
was a curve of its own or the object's, goes back as the whole curve it was.

### A graph from one

`ShaderTag::as_graph` starts a shader of our own that comes as near as the
nodes can: the pictures the shader names (base, self-illumination, alpha test,
specular) joined to what they are for, with the shader's own colours, and those
whose file name says `bump`, `normal` or `detail`. It answers a line for each
thing it leaves out: a picture nothing places, the colours and numbers a
template reads by number, what moves, and how the template lays its passes over
each other. `shader.graph.new {tag}` is the call.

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
metal, glass, energy shield, hologram, water and skin. The optional
`template` field keeps the chosen start through edits, renaming and saving.
Metal blends two pictures with a Mask before Paint. Its tint starts at
Sand (`#b6995f`). A second tint varies the reflection with the viewing angle. Texture multiplies its coordinates by `tiling` (one
on each axis by default). Tint mixes from the original colour to the
multiplied colour as `amount` goes from zero to one.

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
| a value, a name, a node's place, a wire's bends, a group | new numbers in one buffer at most (`Graph::values`) |
| a wire, a node, one turned off, a picture, a setting, the look | `Graph::compile` and a new shader module |

`apply_all` makes several `Op`s one step, or none of them and says which
was refused. `Op::label` names a step.

| `Op` | What happens to the wires |
|---|---|
| `Start` | all go, and a template's come, with new numbers |
| `Remove` | they go with the nodes |
| `TakeOut` | what fed a node is joined to what it gave, through its first input of the same type (`Kind::passes`) |
| `Off` | they stay; the program reads past the node the same way |
| `Replace` | the wires and values the new kind has a place for stay |
| `Bend` | one goes through the given places, for looks alone |
| `Group` | none; nodes are framed under a name, each in one group at most |

`Graph::cannot_join` says why two ends don't fit. `Graph::put_into` gives the
two joins that put a node into the middle of a wire.

### On a canvas

A page draws a graph and asks it what the pointer is on; the sizes are
`canvas.rs`'s, the same for a `View` of a retail shader.

| Ask | Answer |
|---|---|
| `Graph::shapes` | each node's rectangle, and where its inputs and outputs are |
| `Graph::line` | a wire's curves of four points, one for each piece between its bends |
| `Graph::hit` | the end, node or wire under a point: an end first, then a node, then a wire |
| `Graph::within` | the nodes a dragged rectangle touches |
| `Graph::tidy` | an `Op::Arrange` that lays nodes out in columns by what feeds what |
| `find` | the kinds that some words fit, and, for a wire let go of over nothing, those it can go to and the port |
| `Graph::showing` | a graph that draws one output alone, for a node's thumbnail |
| `View::places`, `View::line` | the same for a retail shader, whose nodes keep no places |

### The program

`Graph::compile` answers a `shader_program::Program`, laid out as
[shader-program.md](../../formats/shader-program/shader-program.md) says.
The text depends on the graph alone. Every input that can hold a value has a
place (`Graph::slots`), wired or not, in order of node and input, so a wire
moves no value. `HOST_PREVIEW` is the host of a preview: one matrix and no
fog.

### Saved forms

`Graph` is what Studio saves and opens; `Document::open` refuses a damaged
one with the reason. Studio keeps it as JSON in a `.h2shader` file
(`ShaderGraphs::save`), in a package as a `material` item
(`workspace::material` checks that it reads). `Graph::cook` makes a `shader_program::Cooked`: the program, the values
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
- No graph has been drawn by the game. Studio draws one with `HOST_PREVIEW`
  (`app/graph_picture.rs`, `shader.graph.render`), lit by a plain room.

## Related

- [shader-program.md](../../formats/shader-program/shader-program.md): a compiled
  graph, its bindings, and what the game needs to draw one.
- [shader-instances.md](../../formats/tags/shader-instances.md): the tags.
- [effects.md](../../formats/tags/effects.md), "Function data": the curves.
- [material.md](../../apps/studio/design/material.md): Studio's Material screen.

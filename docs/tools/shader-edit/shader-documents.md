# Shader documents

Status: Partly built. The documents are built and Studio has no page over them yet; its Shader tab writes tag fields directly ([rich-editors.md](../../apps/studio/rich-editors.md), "Shaders").
Code: `crates/tools/shader-edit/src/instance.rs` (`ShaderTag`), `instance/template.rs` (`Template`), `instance/tree.rs` (the animation tables), `instance/view.rs` (`View`).
Tests: `crates/tools/shader-edit/tests/instance.rs`.
Switch: none.

`shader-edit` holds the shader a person edits, without a window: named
values, wires and undo. It reads no file, clock or game, and builds for
wasm32.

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

## Not verified

- `parameter_bitmaps`' second index is left as it is when a curve is
  removed. Nothing the game draws reads it.
- A shader with an animation added here has not been drawn by the game.

## Related

- [shader-instances.md](../../formats/tags/shader-instances.md): the tags.
- [effects.md](../../formats/tags/effects.md), "Function data": the curves.
- [rich-editors.md](../../apps/studio/rich-editors.md): Studio's Shader tab.

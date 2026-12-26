# effect-edit

The effect documents of `h2studio`, UI-free. An effect tag (`effe`) opens as a timeline: events, and items with a start, a length and curves. An untouched one writes back the bytes it was read from.

## Where it sits

`tools` domain. Depends on `tags` (loose tags, definitions, the game's curve), `map`, `key-curves` (keys and the curve between them) and `editor-core` (the undo stack). Its owner reads the tags and saves them; nothing here opens a file or a game, and it builds for wasm32.

## Layout

- `src/tag.rs`: `EffectTag`, the document, with undo and drags.
- `src/view.rs`: `Timeline`, `Item` and `EmitterView`, the effect as a person reads it; `Note`, what keeps it from playing.
- `src/edit.rs`: `Edit`, its edits.
- `src/place.rs`: `Place`, and the event found or made for a time.
- `src/clip.rs`: `Clip`, items copied, moved and pasted.
- `src/curve.rs`: `Shape`, the game's curve as keys and back.
- `src/drive.rs`: `CurveName`, and `Drive`, what moves a curve.
- `src/fields.rs`: `Field` and `Plain`, the plain fields by name.
- `src/templates.rs`: `Template`, the effects to start from.

## Tests

`cargo xtask test -p effect-edit`. `tests/effect.rs`, over an invented tag: the same bytes when unchanged, when undone and for each untouched curve; the timeline; drops at a time, joins, gaps, cuts and refusals; drags; every formula read and written; colours; what drives a curve; references, markers, fields, emitters and beams; copy and paste; every template; edits through JSON.

## Docs

- [effect-edit/effect-documents.md](../../../docs/tools/effect-edit/effect-documents.md)
- [tags/effects.md](../../../docs/formats/tags/effects.md)

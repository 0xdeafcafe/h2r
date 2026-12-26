# shader-edit

The shader documents of `h2studio`, UI-free. A retail shader tag opens as named slots, curves and settings, wired to the passes its template draws, and an untouched one writes back the bytes it was read from. A shader of our own is a graph of nodes that compiles to WGSL for our renderer.

## Where it sits

`tools` domain. Depends on `tags` (loose tags, definitions, curves), `map` and `editor-core` (the undo stack). Its owner reads the tags and saves them; nothing here opens a file or a game, and it builds for wasm32.

## Layout

- `src/instance.rs`: `ShaderTag`, the document of a `shad`; `Edit`, its edits; `Driver`, what moves a curve; `Setting`.
- `src/instance/template.rs`: `Template`, which pass reads which slot, from the `stem` and its `spas`.
- `src/instance/tree.rs`: the animation tables as a tree of writes, and back.
- `src/instance/view.rs`: `View`, the shader as nodes and wires with a path per field.
- `src/instance/words.rs`: a curve in one line.
- `src/instance/read.rs`: fields by name, with a sentence for one that is missing.
- `src/graph.rs`: `Graph`, our own shader; its nodes, wires and checks.
- `src/graph/kinds.rs`: `Kind`, what each node takes and gives.
- `src/graph/document.rs`: `Document` and `Op`, the edits with undo, copy and paste.
- `src/graph/compile.rs`: `Program`, the WGSL and its bindings; `Cooked`, the saved form for the game.
- `src/graph/graph.wgsl`: what every compiled shader shares; `host_preview.wgsl`: the preview's camera.
- `src/graph/object.rs`: `ObjectBlock`, what a drawn object tells its shader.
- `src/graph/templates.rs`: `Template`, the seven shaders to start from.

## Tests

`cargo xtask test -p shader-edit`. `tests/instance.rs`, over invented tags: an untouched shader's bytes, an edit put back by hand, undo, shared arrays, names and wires, a picture with its parameter and image list, animating and stopping, refusals, edits through JSON. `tests/graph.rs`: every template, node, input and cover through naga, the buffer layouts, the same text for the same graph, values apart from the program, refusals, undo, copy and paste, damaged files, limits.

## Docs

- [shader-edit/shader-documents.md](../../../docs/tools/shader-edit/shader-documents.md)

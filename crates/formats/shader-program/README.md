# shader-program

A shader of our own once it is compiled: plain data, with no graph and no
GPU. `shader-edit` writes one and a renderer draws it.

- `Cooked` is the saved form: a `Program`, its values and whether it glows.
- `Program` is the WGSL with its `Look`, `Picture`s and object functions.
- `ObjectBlock` is what a drawn object tells its shader, and its bytes.

[docs/formats/shader-program/shader-program.md](../../../docs/formats/shader-program/shader-program.md)
has the bindings, the entry points and the pipeline states.

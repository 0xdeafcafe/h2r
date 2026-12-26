# key-curves

Keys on a value over time, and the curve between them. For anything with a
timeline: the cinematic editor, effects, sound and animation.

- `Curve<V>` is a value that changes by keys. `Keyed<V>` is a value that may
  or may not have keys. `Steps<T>` holds a choice or a flag.
- `V` is a number or an array of numbers (`f32`, `f64`, `[f32; N]`, `[f64; N]`).
- Time is an `f64` in the caller's own unit.
- `at(t)` depends on the keys and `t` alone. It gives the same bits in any
  order, and on a Mac and in a browser.

[docs/formats/key-curves/key-curves.md](../../../docs/formats/key-curves/key-curves.md)
has the eases, the file form and the edits.

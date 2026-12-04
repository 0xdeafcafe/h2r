# Decal decorators in the sorted layer

Code: `crates/rewrites/render-bridge/src/native_decal_decorators.rs`,
`crates/rewrites/scene-extract/src/layout/decorators.rs` (`read_decal`),
`crates/rewrites/native-render/src/decorators_load.rs` (`load_decorator_records`),
and `crates/extensions/game-render/src/native_decorators_glue.rs` (`DecoratorPass`).

## How it works

The layer-15 dispatcher calls `0x0004ebd0` once per shader pass. The hook
extracts the BSP placement's geometry block, vertex range and topology,
plus the pass selector and the placement's detail factors for `c[53]`.
It renews the guest geometry-cache stamp when the record is resident.

The decorator loader reads the vertex bytes and stream format from the
BSP's raw resources. Type 1 expands each quad to two triangles. Type 2
draws complete triangles in the supplied order. Both types use baked
vertex attributes and the decorator stage's material compiler, including
fragment depth offset.

The hook queues each draw as a decorator pass in the frame graph's
transparent slot, at the original dispatch position, and returns with
`ret 0x1c`.

## Related

- [Native decorators](../rewrites/native-render/objects/native-decorators.md)
- [Native transparents](../rewrites/native-render/world/native-transparents.md)

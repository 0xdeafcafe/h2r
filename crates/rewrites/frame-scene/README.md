# frame-scene

`FrameScene`: the owned, typed snapshot of one rendered frame that the native renderer reads. It holds no guest addresses and no GPU handles, so the editor and the viewer can build scenes too.

## Where it sits

`rewrites` domain, guest-free. Depends on `frame-types` (platform) for the camera, the carried part and the view and instance keys, which it re-exports. Used by `scene-extract`, `native-render`, `render-bridge`, `game` and `boot`.

## Layout

- `src/builder.rs`: `SceneBuilder`, run on the sim thread after the frame's ticks.
- `src/scene.rs`: the sealed `FrameScene` published as an `Arc`.
- `src/light.rs`, `src/light_group.rs`, `src/object.rs`, `src/node.rs`, `src/layer.rs`, `src/decorator.rs`, `src/late.rs`: the scene's parts.
- `src/summary.rs`: the scene summary hash, so two runs can tell whether they extracted the same frame.

## Tests

`cargo nextest run -p frame-scene`. No disc needed.

## Docs

- [graphics/framescene.md](../../../docs/rewrites/frame-scene/frame-scene.md)
- [graphics/native-lights.md](../../../docs/rewrites/native-render/lighting/native-lights.md)
- [graphics/native-decorators.md](../../../docs/rewrites/native-render/objects/native-decorators.md)

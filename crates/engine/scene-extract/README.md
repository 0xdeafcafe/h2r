# scene-extract

Reads the guest's records on the simulation thread and fills a `FrameScene`.

## Where it sits

In the `engine` domain. The default `frame-step` feature gives `render-bridge` the view builders and simulation walks. With default features off, `native-render` can use the shared record readers without building the `engine` crate.

## Layout

- `src/layout/`: guest offsets, one file per guest record.
- `src/extract.rs`: builds a scene's views from the layouts.
- `src/guest.rs`: the `GuestRead` trait that the stages share.
- `src/light_groups.rs`, `src/decorators.rs`, `src/late.rs`: extraction per scene part.
- `src/testing.rs`: synthetic guest memory for tests.
- `src/ui.rs`: the menus, loading screen, fade and bars as overlay items, from typed UI state (slice R7 of [retire-d3d.md](../../../docs/graphics/retire-d3d.md)); the guest's widget sort and a widget's read.

## Tests

`cargo nextest run -p scene-extract`. No disc needed.

## Docs

- [graphics/framescene.md](../../../docs/engine/frame-scene/frame-scene.md)
- [graphics/native-lights.md](../../../docs/engine/native-render/lighting/native-lights.md)
- [graphics/native-decorators.md](../../../docs/engine/native-render/objects/native-decorators.md)

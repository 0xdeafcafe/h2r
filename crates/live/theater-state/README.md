# theater-state

Theater from recorded state. A film plays from its state track (`film::state`, the `SPEC` blocks) and the sim events in it, with no simulation running. Replaying a film's inputs is the determinism test, not playback.

## Where it sits

`live`. Uses `film`, `sim-state`, `sim-effects`, `sim-sound`, `guest-layout` and `frame-scene`. Used by `game`.

## Layout

- `src/capture.rs`: one state frame a tick from sim-state's views and the effects and sound tables.
- `src/playback.rs`: the track a block at a time, the fixed 30 Hz clock and the blend between two frames.
- `src/particles.rs`: effect sparks stepped at the tick from each start's seed.
- `src/camera.rs`: the free camera, any player's third person, and the first-person seam.
- `src/scene.rs`: the FrameScene a sample draws.

## Tests

`cargo xtask test -p theater-state`.

## Docs

- [theater.md](../../../docs/live/theater-state/theater.md)
- [framescene.md](../../../docs/rewrites/frame-scene/frame-scene.md)

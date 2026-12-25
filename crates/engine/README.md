# Engine packages

[Native game architecture](../../docs/engine/native-architecture.md) maps the target design to these packages.

The desktop program starts in [main.rs](../apps/cli/src/main.rs).
[Boot](../apps/boot/src/lib.rs) chooses the profile and connects guest
entry points to native handlers. Each folder here is a Cargo package.
The [engine crate](engine/README.md) contains guest-memory adapters
and ports that still cross subsystems.

## Find a feature

| Feature | Guest interface | Implementation |
|---|---|---|
| Menus and dialogs | [Screen families](screen-bridge/src/lib.rs) | [Screen handlers and fixtures](screen-bridge/README.md) |
| HUD and widgets | [UI primitives](ui-prim/) | [HUD templates and layout](hud-kit-core/) |
| Game tick | [Simulation bridge](sim-bridge/README.md) | [Tick phases](sim-game/), [world](sim-world/), [save sections](sim-section/) |
| Actors and players | [Simulation bridge](sim-bridge/README.md) | [AI](sim-ai/), [players](sim-players/), [objects](sim-objects/), [animation](sim-anim/) |
| Physics | [Havok callbacks](physics-bridge/README.md), [Collision bridge](sim-collision-bridge/README.md) | [Collision queries](sim-collision/), [Havok](sim-havok/) |
| Events | [Simulation bridge](sim-bridge/README.md) | [Scripts](sim-script/), [effects](sim-effects/), [sound](sim-sound/) |
| Replication | [Simulation bridge](sim-bridge/README.md) | [Network views](sim-net/), [read-only state](sim-state/) |
| Rendering | [Render bridge](render-bridge/README.md), [scene extraction](scene-extract/) | [Frame data](frame-scene/), [GPU renderer](native-render/) |

Shared data packages cover [game capabilities](game-registry/),
[simulation maths](sim-core/), [tags](sim-tags/), [geometry](level-geo/),
[lighting](level-light/) and [building a frame from level data](level-frame/).

## Work on one package

For a menu change, start with the handler and its sibling tests in
[screen-bridge](screen-bridge/README.md). Run
`scripts/agent-build cargo xtask test --disc -p screen-bridge`.
This builds the screen tests without compiling the application, the
renderer or the simulation. Boot tests check the combined entry points.

[Crate structure](../../docs/dev/crate-structure.md) explains the dependency
rules. Check them with `scripts/agent-build cargo xtask crate-graph layers --check`.

# agent-proto-render

The agent API's `render.*` and `profile.gpu` wire types and method names. They sit apart from `agent-proto` so a new render method rebuilds only the crates that speak it.

## Where it sits

`extensions`. Depends on `agent-proto` (core types). Used by `game-render`, `game-vr`, `game`, `cmd-dev`, `cmd-live` and `studio`.

## Layout

- `src/lib.rs`: the `method` module (every `render.*` name and `profile.gpu`).
- `src/render.rs`, `src/render_effects.rs`, `src/render_flares.rs`: request and reply types.
- `src/gpu.rs`: the `profile.gpu` params and reply.
- `src/frame_graph.rs`, `src/frame_graph/`: the FrameScene pass graph diagnostics shared by the renderer and clients.
- `src/compare.rs`: the PNG compare behind `render.compare` and `h2 agent compare`.

The handlers are in `game-render` (`src/render_agent.rs`, `src/render_gpu_profile.rs`).

## Tests

`cargo xtask test -p agent-proto-render`.

## Docs

- [agent-api.md](../../../docs/extensions/agent/agent-api.md#protocol-crates)
- [agent-api-render.md](../../../docs/extensions/agent/agent-api-render.md)

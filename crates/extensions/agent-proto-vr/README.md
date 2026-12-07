# agent-proto-vr

The agent API's `vr.*` wire types and method names. They sit apart from `agent-proto` so a new VR method rebuilds only the crates that speak it.

## Where it sits

`extensions`. No workspace dependencies. Used by `game-vr`, `studio` and `h2-lab`.

## Layout

- `src/lib.rs`: the `method` module (every `vr.*` name except `vr.grip*` and `vr.headset`, which stay in `agent-proto`).
- `src/vr.rs`, `src/vr_body.rs`: request and reply types.
- `src/vr_record.rs`: `vr.record.*`, `vr.recordings` and `vr.replay*`.

The handlers are in `game-vr`.

## Tests

`cargo xtask test -p agent-proto-vr`.

## Docs

- [agent-api.md](../../../docs/extensions/agent/agent-api.md#protocol-crates)
- [vr-head-look.md](../../../docs/extensions/game/vr-head-look.md)

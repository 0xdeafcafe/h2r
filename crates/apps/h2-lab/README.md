# h2-lab

The `h2-lab` binary: the lab, a remote job host and its client (`host`, `pair`, `run`, `record`, `status`, `update`, `watch`, ...). `h2 lab <command>` runs it with the same words ([lab.md](../../../docs/apps/cli/lab.md)). It is separate from `h2` so the code a player installs holds no remote-access listener (TLS/LAN listener, discovery, transfers, takeover client).

## Where it sits

`apps`. It depends on `cli-common`, `cmd`, `cmd-drive` and `cmd-dev` (the agent client) and on `agent-proto`, `live-proto`, `bots` and `sim-bench`. Nothing depends on it: neither `cli` nor `cmd-dev` links it (`cargo tree -p cli | rg h2-lab` is empty).

## Layout

- `src/main.rs`: the binary; `src/lib.rs`: the command table, usage and host configuration.
- `src/host.rs`, `src/host/`: the job host. `src/client.rs`: the driver's side. `src/proto.rs`: the JSON-line protocol.
- `src/lan.rs`, `src/lan/`, `src/discovery.rs`: paired TLS and Bonjour. `src/service.rs`, `src/service/`: the LaunchAgent.
- `src/transfer.rs`, `src/build_cache.rs`, `src/takeover.rs`, `src/simbench.rs`, `src/buildtime.rs`, `src/bake.rs`, `src/watch.rs`, `src/forensics.rs`.

## Running

`cargo h2-lab <command>` builds and runs only this binary. `h2 lab <command>` runs the `h2-lab` beside `h2` (build it with `cargo build --release -p h2-lab`).

## Tests

`cargo build -p cli && cargo xtask test -p h2-lab`. The end-to-end tests (`tests/lab.rs`) drive the `h2-lab` binary with a fake game; one also runs the `h2` built beside it.

## Docs

- [lab.md](../../../docs/apps/cli/lab.md)

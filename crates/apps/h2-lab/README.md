# h2-lab

The `h2-lab` binary: the lab, a remote job host on Unix and the driver's commands everywhere (`host`, `pair`, `run`, `record`, `status`, `update`, `watch`, ...). `h2 lab <command>` runs it with the same words ([lab.md](../../../docs/apps/cli/lab.md)). It is separate from `h2` so the code a player installs holds no remote-access listener (TLS/LAN listener, discovery, transfers, takeover client).

## Where it sits

`apps`. It depends on `h2-lab-client` for the driver's commands and the protocol and, on Unix, for the host, on `cli-common`, `cmd`, `cmd-drive`, `agent-proto` and `live-proto`. Nothing depends on it: neither `cli` nor `cmd-dev` links it (`cargo tree -p cli | rg h2-lab` is empty).

## Layout

- `src/main.rs`: the binary; `src/lib.rs`: which side a command is for.
- `src/config.rs`: `h2 lab host`'s arguments. `src/host.rs`, `src/host/`: the job host.
- `src/lan.rs`, `src/lan/`: the listener, the stored pairing and who is let in. `src/advertise.rs`: the host's Bonjour name. `src/service.rs`, `src/service/`: the LaunchAgent.
- `src/build_cache.rs`, `src/kache.rs`, `src/takeover.rs`, `src/testrun.rs`, `src/transfers.rs`, `src/watch.rs`: parts of the host.
- The driver, the protocol and the transfers are [h2-lab-client](../h2-lab-client/README.md).

## Running

`cargo h2-lab <command>` builds and runs only this binary. `h2 lab <command>` runs the `h2-lab` beside `h2` (build it with `cargo build --release -p h2-lab`).

## Tests

`cargo build -p cli && cargo xtask test -p h2-lab`. The end-to-end tests (`tests/lab.rs`) drive the `h2-lab` binary with a fake game; one also runs the `h2` built beside it.

## Docs

- [lab.md](../../../docs/apps/cli/lab.md)

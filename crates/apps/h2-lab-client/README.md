# h2-lab-client

The driver's side of [the lab](../../../docs/apps/cli/lab.md): finds a host on the network, pairs with it, sends it jobs, fetches what they left, and relays a session with a game there to Studio. It builds on Windows, macOS and Linux.

## Where it sits

`apps`. `h2-lab` uses it for its commands and, on Unix, for the protocol its host answers. Whatever needs Unix, listens on the network or decides who is let in belongs in `h2-lab`.

## Layout

- `src/client.rs`, `src/client/studio.rs`: the commands and Studio's relay.
- `src/proto.rs`: the JSON-line protocol. `src/transfer.rs`: branches, archives and logs after a request, and the check that no file built from a disc is sent.
- `src/discovery.rs`, `src/discovery/`: a host's address: the system's Bonjour on macOS, a multicast DNS query elsewhere.
- `src/lan.rs`, `src/lan/`: pairing, the proof of the key, pinned TLS and the saved hosts. `src/private.rs`: files only this user may read.
- `src/simbench.rs`, `src/buildtime.rs`, `src/bake.rs`, `src/forensics.rs`: a kind of job each: its arguments and its summary.

## Tests

`cargo xtask test -p h2-lab-client`. `src/client/wire_tests.rs` runs the commands against a host in memory. The real host and this crate meet in `h2-lab`'s tests.

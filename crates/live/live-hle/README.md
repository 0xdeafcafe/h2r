# Xbox Live client HLE

Public API overrides for Halo 2 retail XONLINES/XNet 5849. Opt-in for `h2 play`
(`--live`, `--live-server`, `--live-local`) and on by default in the app builds
(`platform.rs`). `entries.rs`
is the address/name/stack-word inventory from `docs/retail/live-boundary.md`. Sign-in
operations live in `state.rs`; `network.rs` implements host sockets, keys and
address routing, with platform FFI confined to `host.rs`. `client.rs` owns the
HTTP worker, `invites.rs` implements cached friends, invite messages and accepted
joins, `messages.rs` rejects unsupported message attachments, and `ui.rs` provides
the remaining empty menu views. `storage_api.rs` implements the path formatter
and asynchronous title-resource downloads. `sessions.rs` is the match ABI
(advertise, search, find from id, co-op sessions), `maps.rs` fetches a custom
map's layers before a join, `teams.rs` the Teams entries, `outbox.rs` outgoing
messages, `stats.rs` local stats acceptance, and `account_setup.rs` and
`signin.rs` the account create, recover and in-game sign-in host calls. QoS
listener traffic and guest result allocation live in `qos.rs` and
`qos_memory.rs`. Every remaining
boundary is a named runtime stop. No executable bytes or lookup tables are embedded.

The transport under it is a host service. HTTP goes through `live_net::http`
(ureq natively, the page's fetch on wasm32). The sockets (`host.rs`), socket
readiness (`socket_wait.rs`, `polling`) and the dedicated tunnel's WebSocket
(`tunnel_client.rs`, `tunnel_host.rs`, tungstenite) are native only; on
wasm32 the socket adapter is `host_windows.rs` (WSASYSNOTREADY),
`socket_wait_web.rs` opens no readiness source, `tunnel_client_web.rs`
reports not connected and `tunnel_host_web.rs` has no peers
(docs/runtime/web-runtime/wasm32-port.md, "Host services").

`Hle::new(LiveConfig)` reads account identities once and chooses a host LAN
endpoint. `Hle::with_address` supplies an explicit endpoint, while
`Hle::with_network` also selects local discovery peers. Create one Hle per
Runtime, call `register` on its Dispatch before execution, and configure the
kernel's `ConsoleConfig::phy_link` when enabled. Boot's `live_glue::install`
does both and reads the optional host-network environment settings. `register`
with a disabled configuration installs nothing; a boot with Live off instead
calls `register_entries` over a disabled Hle (`live_glue::install_offline`), so
the boundary answers offline (no user, link out) and the lift leaves XOnline
and XNet out.

Calls use checked guest memory and stdcall cleanup. No guest-memory or HLE lock
is retained across socket waits. Socket failures use guest-thread Winsock last
errors; malformed frames and sign-in memory failures use GuestFault. Task
handles and the stable user array occupy a bounded claimed allocation in the
existing shared HLE window. Peer QoS results use a separate reusable allocation.
Unsupported APIs preserve CPU/stack state and emit `Event::Unsupported`.

See `docs/live/live.md`'s "Client HLE" sections for configuration, channel ports,
System Link's two-instance setup and exact stub behavior. The host transport
is plaintext between HLE clients, without Xbox wire-protocol interoperability.
With a server URL, logon verifies accounts and publishes signed presence on a
background thread. Session advertisements and signed mailbox invitations use that
worker too; acceptance feeds the game's own session lookup and socket path.
Private account keys stay in host memory and are never logged or copied to the
guest. Without a server URL, local sign-in remains available. An account
marked `needs_code` keeps its logon pending while the boot's prompt asks for a
recovery code; `signin.rs` checks it off the game thread, saves the key and
lets the logon go on (docs/live/live.md, "In-game sign-in"). With
`LiveConfig::offer_new_account` (the app builds) the list also holds "New
Account", whose sign-in asks for a gamertag typed in game and makes it, or
asks for its code when it is taken ("A new account in game").


Run `cargo test -p live-hle` for synthetic boundary and real loopback tests;
the latter require permission to bind localhost sockets. No XBE is needed.

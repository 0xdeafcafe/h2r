# The network in the browser

Status: Partly built. The transport, the Live HLE on the page's thread, the in-memory sockets, the tunnel client and the WebRTC link are written and tested natively; none of it has run against Live in a browser ("Not verified").
Code: `crates/apps/web-runtime/src/net.rs` (`net::install`, `net::Sockets`, `net::ticket_url`), `web/src/halo2/liveNet.ts`, `crates/live/live-net/src/page.rs` (`Transport`), `crates/live/live-hle/src/host_memory.rs`, `src/tunnel_client_web.rs`, `src/tunnel_page.rs`, `src/rtc/page.rs`. Tests: `web/test/halo2/liveNet.test.ts`, the `net::` tests in `crates/apps/web-runtime`, `tunnel_page` in live-hle.
Switch: none. The page passes `live`, `live_accounts` and `live_seed` as options ([web-runtime.md](web-runtime.md#interfaces)).

Every Live client in the browser (`live_net::http`, the co-op relay's
`RelayLink`, the tunnel client, the WebRTC link) sends through one
transport, `live_net::page::Transport`, which `src/net.rs` implements over
six `h2rt` imports the game worker answers. The worker has one thread, so
the Live HLE runs between steps and nothing waits on the network inside
one. Which path the game's own datagrams take is
[game-traffic.md](../../live/live-hle/game-traffic.md).

## The transport

| Import | Does |
|---|---|
| `net_http(ptr, len)` | sends the request at `ptr` with the worker's synchronous `XMLHttpRequest` (`responseType` `arraybuffer`, the request's timeout) and returns its answer's length; the step waits for it |
| `net_http_take(ptr, len)` | copies that answer to `ptr` |
| `net_ws_open(id, ptr, len)` | opens a `WebSocket` to the URL at `ptr` as the runtime's socket `id`; 1 when the constructor refuses it |
| `net_ws_send(id, kind, ptr, len)` | sends a binary (1) or text (2) message on an open socket; 1 when it cannot |
| `net_ws_close(id)` | closes `id` and drops its handlers |
| `net_rtc_open(id, ptr, len)` | opens a WebRTC link with the JSON config at `ptr` as socket `id`: the page's `RTCPeerConnection`, relayed to the worker (`rtcProxy.ts`, `rtcPage.ts`); `net_ws_send` and `net_ws_close` take it ([webrtc-peers.md](../../live/live-hle/webrtc-peers.md)) |

The wire is little-endian, a string or byte block a `u32` length and its
bytes. A request is the method, the URL, the headers (a count, then each
name and value), the timeout in milliseconds (0 for none) and the body. An
answer is 1, the status, the status text, the final URL, the headers and
the body, whatever the status; or 0 and why it never reached the server,
which `live_net::http` reports as a transport error.

A socket's events (open, a binary or text message, error, close with its
code and reason) fire only while no step runs. `liveNet.ts` copies each
into a block of the runtime's and calls `h2rt_net_event`; `net::Sockets`
queues it under the socket's id, and `try_recv` takes the oldest without
blocking.

| Rule | Value |
|---|---|
| Sends while connecting | wait in the socket, 256 at most, and go in order when it opens |
| Close | delivered after everything received before it, once; later calls fail |
| Received messages kept | 4,096 a socket; past that the oldest go, which a datagram path survives |
| Redirects | `XMLHttpRequest` follows them itself, so `redirects(0)` does not hold |
| Headers | ones the browser sets (`Content-Length`, `Host`) are dropped; Live shares the site's origin, so no CORS |

### Tickets

A browser's WebSocket cannot send request headers. A client that opens a
socket with `Authorization` gets a ticket instead (`net::ticket_url`): the
transport posts the bearer to the socket's ticket route and opens the
socket with `?ticket=<ticket>`, which admits one upgrade.

| Socket | Ticket route |
|---|---|
| `wss://<live>/v1/sessions/<id>/relay` | `/v1/sessions/<id>/relay/ticket` ([Co-op relay](../../live/live-server/api/live-api-social.md#co-op-relay)) |
| `wss://<live>/v1/hosts/<lease>/tunnel` | `/v1/hosts/<lease>/tunnel/ticket` ([Tunnel tickets](../../live/live-server/dedicated-host/dedicated-host-ops.md#tunnel-tickets)) |
| any other with `Authorization` (the telemetry ingest) | none: refused with that reason |

## The Live HLE on one thread

The Live HLE (`crates/live/live-hle`) runs on the page's one thread; the
services call `Hle::tick` between steps (`services::service`).

| Piece | In the browser |
|---|---|
| HTTP worker | a background service (`client::Service::run_worker`, `background::serve`, [background-work.md](../../runtime/background/background-work.md)): queued commands reach it at the start of the next step, each request synchronous. `Hle::tick` wakes it only when the heartbeat is due (`client::NextPing`, which the worker moves on after each ping); a retry goes at once (`pause_for`) |
| Host-facing reads | `Pending::wait` with `client::Waits::Poll` runs nothing: it takes what is there and a later read takes the answer ([Host-facing reads](../../live/live-hle/live-client-hle.md#host-facing-reads)). `Hle::tick` reads the joined session every `live_hle::JOINED_FRESH` so a game start finds the host's advertisement |
| Polling features | `background::every` jobs: the co-op pinger and guest watcher (`coop_live::start_watchers`), the Forge relay's connector (`forge_glue::link::start_relay`), the game variants' refresh (`game_variants::Refresh`); a sign-in screen's account call (`account_setup::Job`) is a queued job; a guest's start asks for its host's variant options once (`variant_ext::wait_for_host`) |
| Data root | `/data`, in the page's file system: the game variant store and the Custom Game browser's filters are written there and reach the next visit only when the pack is written ([web-content.md](web-content.md)) |
| Game traffic | `Hle::tick` reads every tunnel (`tunnel_client::pump`) and every WebRTC link (`rtc::tick`) once a step |
| Clock, randomness | timers read `timeline::host_clock`; XNet's keys and nonces come from the page's seed (`live_hle::seed_random`, xoshiro256**, `network::seeded`) |
| Accounts | a file held in memory, `LiveConfig::accounts_json` (`page_accounts::accounts`), in place of `accounts_path`; the site's records are the same (`web/src/state/account.ts`, `accountsFile`). An account made or recovered in game is saved into it and handed to the page (`h2rt_live_account`; [web-play.md](../h2-web/web-play.md), "Xbox Live") |
| QoS | no region echoes and no `qos::measure` (UDP): the queue ticket says `browser` and a probe step sends no samples; the browser is never a QoS responder (`Hle::guest_ping` starts none) |

## Sockets

The title's own sockets are in memory (`crates/live/live-hle/src/host_memory.rs`):
datagram sockets open, bind (port 0 takes a free one) and send. A datagram
to a port the title has bound arrives there; any other is dropped, so
System Link broadcasts reach nobody. Stream sockets refuse to connect.
Nothing waits: an empty socket answers `WSAEWOULDBLOCK` and readiness is
answered at once. `live-hle`'s feature `memory-sockets` uses the same
adapter natively, to run a game with the browser's sockets.

A round with bots that Studio starts ([web-play.md](../studio-web/web-play.md#bots))
is hosted on the same sockets. The bots are peers in the host's own
process, and no datagram of it leaves the page.

## Game traffic

The browser's datagrams leave the in-memory sockets on one of two paths
([game-traffic.md](../../live/live-hle/game-traffic.md)): a dedicated
host's tunnel over the page's WebSocket (`tunnel_client_web.rs`,
`tunnel_page.rs`), or a WebRTC link to any other peer (`network/rtc.rs`,
[webrtc-peers.md](../../live/live-hle/webrtc-peers.md)).

| Step | On the tunnel |
|---|---|
| Open | the join (`client.rs`, `join_dedicated`) calls `connect_tunnel` with the lease's tunnel URL and a `sessions.relay` bearer; the transport buys a ticket and opens the socket, returning before the host's hello |
| Read | `tunnel_client::pump` once a step: each connection takes what the page queued (`PageTunnel::pump`), the hello first |
| Join check | `qos::query_once` on wasm32 calls `tunnel_client::qos_lookup`: the lookup is a frame on channel 2 and the answer, kept 2 s, answers the next lookup. Until then the check says not ready and runs again with the same connection (`DedicatedJoin.tunnel`), for up to 10 s (`DEDICATED_CHECK`), then requeues |
| Send | a send to the host's advertised address goes as a datagram frame on its channel (`network/tunnel.rs`) |
| Receive | a datagram frame enters the socket bound to `1000 + channel` (`host_memory::deliver`), from the address the title sees as the host's (`Network::tunnel_source`) |
| Not offered | the actor channel (its offer is a request header), the UDP datagram path and a reconnect: the match uses retail replication over the WebSocket |

The tunnel's wire and the host's side are the native tunnel's
([Host tunnel](../../live/live-server/dedicated-host/dedicated-host-ops.md#host-tunnel)).

## Evidence

- **Test**: `web/test/halo2/liveNet.test.ts`: the network's wire (the
  request `src/net.rs`'s test writes), a synchronous request with its
  headers, timeout and body, a failed one, and a socket's events handed to
  the runtime in order with their blocks freed.

## Not verified

- `src/net.rs`, the tunnel client and `rtc/page.rs` built for wasm32 at
  their current state, or run against Live in a page. The host tests of the
  ticket route (`cargo xtask test -p web-runtime -E 'test(ticket)'`) and of
  the tunnel connection (`-p live-hle -E 'test(tunnel_page)'`, a stand-in
  socket) pass; the other `net::` host tests (the wire, the queueing, the
  waiting sends, the close) have not been run.
- The plan's Live features on wasm32: the `every` jobs, the queued account
  call and the browser branch of `variant_ext::wait_for_host` are `cfg`
  paths not yet run in a page; the plan registering with Live and no data
  root is tested natively (`game::plan::tests`).

## Related

- [game-traffic.md](../../live/live-hle/game-traffic.md): every path the game's datagrams take, and what each needs.
- [web-runtime.md](web-runtime.md): the runtime this transport is a service of.
- [live-client-hle.md](../../live/live-hle/live-client-hle.md): XNet and the Live client.

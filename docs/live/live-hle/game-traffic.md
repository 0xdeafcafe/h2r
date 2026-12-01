# How game traffic travels

Status: Partly built. Every path below is built and tested off the game; native consoles play over direct UDP and dedicated hosts, and no browser has yet played a match over a host's tunnel or a WebRTC link ("Not verified").
Code: `crates/live/live-hle/src/network.rs` (XNet), `src/network/tunnel.rs` and `src/network/rtc.rs` (where a send goes), `src/tunnel_client.rs`, `src/tunnel_client_web.rs`, `src/rtc/`, `src/host_memory.rs`, `crates/live/coop/src/link.rs`, `crates/live/live-server/src/relay.rs`, `src/rtc.rs`, `src/hosts/tunnel_ticket.rs`, `src/matchmaking.rs`. Tests: listed on each path's own page.
Switch: none of its own; the host's `H2_TUNNEL_*` and the server's `LIVE_DEDICATED*` and `LIVE_HOST_*` settings are on the pages linked below.

The game's traffic between consoles is the title's own UDP datagrams on
the XNet ports (base to base + 6, guest ports 1000 to 1006). Live never
reads them: it only tells consoles where to send, admits them to a relay
or tunnel, and carries WebRTC handshakes. Which path a datagram takes
depends on who the peer is and what the sender can open.

| Path | Between | Carries | Needs | Gaps |
|---|---|---|---|---|
| [Direct UDP](#direct-udp) | native and native | every game datagram, System Link discovery | the host's base to base + 6 reachable (a port forward behind a home NAT) | no NAT traversal, no encryption |
| [Co-op relay](#the-co-op-relay) | two native machines in a co-op or Forge session | the co-op channel only (the shared Forge session's lane), not the game | `sessions.relay` bearer, session flagged `coop` or `forge` | two machines a room; not the game's datagrams |
| [Dedicated host, UDP](#dedicated-host) | native and a `udp` host | every game datagram | Live with a provider; the host's UDP reachable | browsers cannot use it |
| [Dedicated host, tunnel](#dedicated-host) | native or browser and a `tunnel` host | every game datagram, over a WebSocket through Live | `sessions.relay` bearer (a browser buys a tunnel ticket with it); a tunnel provider | the browser has no actor channel, no UDP datagram path, no reconnect |
| [WebRTC link](#webrtc-links) | a browser and any other console | every game datagram and QoS lookups, over a data channel | signalling through Live, STUN, a NAT that admits the STUN address | no TURN; members of a 3+ party reach only the host; no host migration |

## Direct UDP

Native consoles send the title's datagrams as plain host UDP
([live-client-hle.md](live-client-hle.md#client-hle-sockets-and-system-link)).
A peer is known by its XNADDR (IPv4 and base port), registered or looked up
through Live's session list. System Link finds hosts by a broadcast to
base + 1 on the LAN; Live finds them through the session's advertised
address and the QoS responder on base + 2.

- **Who:** two native consoles, peer-hosted (custom games, parties,
  matchmaking's elected peer host, Co-op over Live) or System Link.
- **Needs:** the host reachable on base to base + 6 from the joiner. Behind
  a home router that means a port forward. Two consoles behind one NAT get
  the host's LAN address as `lan` in the session read
  ([live-api-sessions.md](../live-server/api/live-api-sessions.md#network-addresses)).
- **Limits:** the HLE does no NAT traversal (no STUN or hole punching
  between natives) and no Xbox IPsec or VDP encryption; the transport is
  plaintext.

## The co-op relay

`/v1/sessions/{id}/relay` is a WebSocket room that passes one machine's
binary messages to the other
([live-api-social.md](../live-server/api/live-api-social.md#co-op-relay)).
It carries the `coop` crate's link, the co-op channel on base + 4, as the
fallback beside the direct path (`coop::link::Fallback`: the relay carries
datagrams too while the direct path has been silent 3 s). Its one user in
the game is the shared Forge session's lane (`forge_glue/link.rs`). Co-op
over Live itself plays the retail synchronous path over the XNet ports, so
it takes [direct UDP](#direct-udp) or a [WebRTC link](#webrtc-links), never
the relay.

- **Needs:** a `sessions.relay` bearer on the upgrade, or from a browser a
  one-use relay ticket bought with it; the session open and flagged `coop`
  or `forge`; the account its host or an accepted guest. On Cloudflare the
  room is the `CoopRelay` Durable Object
  ([live-worker.md](../live-worker/live-worker.md#the-co-op-relay)).
- **Limits:** two machines a room, 1,200 bytes a message, 240 messages a
  second. Forge is off in the browser, so the browser does not use it.

## Dedicated host

A dedicated host is a playerless game Live starts for a match
([dedicated-host.md](../live-server/dedicated-host/dedicated-host.md)).
Its lease names a transport, which the provider decides:

| Transport | Providers | Native client | Browser |
|---|---|---|---|
| `udp` | Fly (always), local (by default) | direct UDP to `HostEndpoint.udp` | cannot join |
| `tunnel` | Cloudflare (always), local (when asked) | WebSocket with its `sessions.relay` bearer; the UDP datagram path when the host offers one; the actor channel | WebSocket opened with a tunnel ticket; no datagram path, no actor channel, no reconnect |

The tunnel is `GET /v1/hosts/{lease}/tunnel`: Live admits the upgrade and
forwards it to the host's private listener, which gives each client a
synthetic `10.77.x.y` and delivers its frames into the guest sockets
([Host tunnel](../live-server/dedicated-host/dedicated-host-ops.md#host-tunnel)).
A browser's WebSocket cannot send `Authorization`, so it first posts its
bearer to `/v1/hosts/{lease}/tunnel/ticket` for a 15 s, one-upgrade ticket
([Tunnel tickets](../live-server/dedicated-host/dedicated-host-ops.md#tunnel-tickets)).

- **Who:** members of the lease's roster: a matchmaking cohort, or an
  operator's `custom-` host.
- **Needs:** `LIVE_DEDICATED=1`, the hopper opted in, a provider and
  budget ([Ad-hoc dedicated hosts](live-matchmaking-search.md#ad-hoc-dedicated-hosts));
  for browsers, a provider that gives `tunnel` hosts (Cloudflare, or local).
- **Browser side:** the page's WebSocket, read once a frame, its frames
  delivered into the in-memory sockets
  ([web-network.md](../../runtime/web-runtime/web-network.md#game-traffic)).

## WebRTC links

A browser has no UDP, so it reaches any console it is not tunnelled to
over a WebRTC data channel (unordered, no retransmits)
([webrtc-peers.md](webrtc-peers.md)). A native console uses a link only for
a peer whose XNADDR marks it a browser (`live_proto::rtc::BROWSER_ENET`);
between natives traffic stays direct UDP.

```
 joiner                    Live /v1/sessions/{id}/rtc            host
   | offer, candidates  --->  inbox (60 s, in memory)  --->  answer |
   | <---  answer, candidates                                       |
   | <============ ICE (host + STUN candidates), DTLS =============>|
   | <============ data channel "h2": [channel][datagram] ========>|
```

- **Who:** a browser joining a native or browser host's session (custom
  games, parties, invites), or a native joining a browser's.
- **Needs:** both accounts signed in; signalling through
  `/v1/sessions/{id}/rtc` with `sessions.rtc` tokens, which Live admits only
  between a session's host and its guests
  ([WebRTC signalling](../live-server/api/live-api-social.md#webrtc-signalling));
  the route is plain HTTP, so both the native server and the Worker serve
  it. ICE uses host candidates and STUN (`live_proto::rtc::STUN_SERVERS`).
- **Limits:** no TURN, so two NATs that refuse each other's STUN address
  never connect and the join fails as an unanswered host. A party of three
  or more with a browser: members reach only the host, not each other.
  Host migration opens no new links. Chrome's mDNS host candidates are
  skipped, so two browsers on one LAN connect by their public addresses.

## Matchmaking and browsers

Matchmaking never puts a browser on a path it cannot open
([Browser players](live-matchmaking-search.md#browser-players)):

- A browser's ticket says `browser: true` and carries no QoS samples; it is
  never a probe target and never elected peer host.
- It is matched only onto an ad hoc dedicated host on the `tunnel`
  transport, at any distance. With Fly, no provider or no dedicated
  playlist, browsers wait.
- The region is chosen from the native members' samples; an all-browser
  cohort gets `LIVE_HOST_DEFAULT_REGION`.
- Such a cohort has no peer fallback: if the host fails, everyone queues
  again.

## Not verified

- A browser playing a match through a host's tunnel, or over a WebRTC
  link with a native console, with the game running.
- The browser's tunnel client and WebRTC code built for wasm32 at their
  current state.
- WebRTC across real NATs with STUN.
- The co-op relay from a browser.

## Related

- [live-client-hle.md](live-client-hle.md): XNet sockets, addresses and the tunnel client.
- [webrtc-peers.md](webrtc-peers.md): the link, its signalling and its limits.
- [dedicated-host-ops.md](../live-server/dedicated-host/dedicated-host-ops.md#host-tunnel): the tunnel's wire and the host's side.
- [web-network.md](../../runtime/web-runtime/web-network.md): the browser's transport and in-memory sockets.
- [live-coop.md](../coop/live-coop.md): the co-op link and relay design.

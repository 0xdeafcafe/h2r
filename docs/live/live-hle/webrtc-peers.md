# WebRTC peers

Status: Partly built. Two native consoles trade datagrams over a str0m link signalled through Live (tested); the browser's half (the page's `RTCPeerConnection`) is built and unit-tested but has not run in a browser, and parties of three or more with a browser, host migration and TURN are not built.
Code: `crates/live/live-hle/src/rtc/` (`Links`, `notices.rs`), `crates/live/live-hle/src/network/rtc.rs`, `crates/live/live-server/src/rtc.rs`, `crates/live/live-server/src/stream.rs` (`on_rtc`), `crates/live/live-proto/src/rtc.rs`, `web/src/halo2/rtcPage.ts`, `web/src/halo2/rtcProxy.ts`. Tests: `rtc::tests` and `rtc::notices::tests` in live-hle, `crates/live/live-server/tests/rtc.rs`, `web/test/halo2/rtc.test.ts`.
Switch: none.

A browser has no UDP, so a player in the browser reaches another player's
console over a WebRTC data channel (unordered, no retransmits: it behaves as
UDP). The joiner offers to the session's host, the host answers, and the
offer, answer and ICE candidates go through Live. A native console uses a
link only for a browser peer; between native consoles the game's traffic
stays plain UDP.

Nothing polls an inbox. While a console hosts a session or has a link it
holds a notice socket to Live, `/v1/stream?only=rtc`, and Live tells it
there when a signal lands in its inbox; it reads that inbox then, and once
each time the socket is let in (`caught_up`), for what came while it was
down.

```mermaid
sequenceDiagram
    participant J as Joiner (browser or native)
    participant L as Live /v1/sessions/{id}/rtc
    participant H as Host (native or browser)
    H-->>L: /v1/stream?only=rtc (held while hosting)
    J-->>L: /v1/stream?only=rtc (held while it has a link)
    J->>L: POST offer (to: host, link)
    L-->>H: notice {kind: rtc, session, seq}
    H->>L: GET ?after=
    L-->>H: offer from J
    H->>L: POST answer (to: J), candidates
    L-->>J: notice
    J->>L: GET ?after=
    L-->>J: answer, candidates
    J-->>H: ICE (host and STUN candidates), DTLS, SCTP
    J->>H: data channel "h2": [channel byte][datagram]
```

## How it works

| Piece | Joiner | Host |
|---|---|---|
| When | The title registers the host's XNADDR (`XNetXnAddrToInAddr`) or looks it up (`XNetQosLookup`) and the peer goes over a link (`Network::rtc_peer`) | Its Live client advertises a session (`client/publication.rs`, `rtc::set_hosted`); an offer for it opens an answering link (`Links::incoming`) |
| The peer's address | The host's XNADDR endpoint (its XNet base, and `inaOnline`) | `10.78.x.y:3074`, one per link (`live_proto::rtc::PEER_NET`) |
| Signalling | `Links::step` runs every 50 ms: drains the notice socket (`rtc/notices.rs`), reads an inbox only for a notice or after `caught_up`, and posts the links' own signals. Each signal of an inbox is read by itself: one of a kind this build does not know is logged, skipped and not read again (`Signer::read`) | the same |
| QoS (channel 2) | `rtc::qos_lookup` sends the lookup over the link and answers from the newest reply, as the browser's tunnel does | answered from its listeners (`qos::answer_lookup`), as its responder would |

- **Which peers.** A browser (feature `memory-sockets` too) sends every
  peer it is not tunnelled to over a link. A native console uses a link
  when the peer's XNADDR carries `BROWSER_ENET` (0x0e) in its first
  `abEnet` byte; `network::xnaddr` writes it into a browser's own XNADDR and
  into a host's view of a link's peer. Neither side offers in a session it
  hosts or for a host it is tunnelled to.
- **Sending.** A datagram to the peer's base + n goes as one data channel
  message, `[n][payload]` (`rtc::encode_frame`, n at most 6), through
  `Links::send_to` (`network/tunnel.rs`, `send_transport`). Before the link
  opens it is dropped, as UDP may drop it.
- **Receiving.** A frame on channel n enters the guest socket bound to
  `1000 + n` from the link's `Injector`, which `Network::rtc_source` shows
  the title as base + n. Natively the injector is a loopback UDP socket, so
  `select` wakes on it; in memory it is `host::deliver`.
- **Natively** the peer is str0m (`rtc/native.rs`) on a thread with one UDP
  socket: host candidates for the LAN address, a server reflexive one from
  each answering STUN server (`stun.cloudflare.com:3478`,
  `stun.l.google.com:19302`), DTLS and SCTP with pure-Rust crypto.
- **In the browser** the game worker cannot make an `RTCPeerConnection`, so
  the page does (`rtcPage.ts`). The worker's runtime opens it as one more
  page socket (`net_rtc_open`, `live_net::page::rtc`): texts are signals
  (and the page's `{"kind":"open"}` and `{"kind":"closed"}`), binaries are
  frames. `rtc::tick` takes them once a frame (`Hle::tick`).
- **Notices.** `Notices` holds `/v1/stream?only=rtc` while the console
  has a signer and a hosted session or a link, authenticates with a
  `read` token and sends a fresh one every 40 s (a token lasts 60 s),
  and reconnects after a close, waiting 1 s doubling to 30 s. Natively the
  socket is tungstenite on a thread of its own (`notices::native`); in the
  browser it is the page's (`live_net::page::websocket`). A notice for a
  `seq` the console has read is dropped; a failed read is tried again
  after 1 s.
- **Without notices.** While the socket is not let in (Live unreachable,
  the page has no transport), only a joiner whose link is still opening
  reads its inbox, every second, for at most the 30 s a link has to open.
  A host reads nothing until the socket is back.
- **Ending.** A link closes when the title unregisters the session's key,
  at `XNetCleanup`, on the peer's `bye` or closed channel, when it has not
  opened in 30 s, and (a joiner's) when the title has not used it for 60 s.

## Interfaces

| Interface | What |
|---|---|
| `POST /v1/sessions/{id}/rtc` | one `rtc::Outgoing` (`to`: none for the host; `link`; `signal`); a `sessions.rtc` token ([WebRTC signalling](../live-server/api/live-api-social.md#webrtc-signalling)) |
| `GET /v1/sessions/{id}/rtc?after=` | the caller's `rtc::Inbox`; each request mints a fresh token (`rtc::Signer`) |
| `GET /v1/stream?only=rtc` | the notice socket: `{"kind":"auth"}` with a `read` token, then `caught_up` and `{"kind":"rtc","session","seq"}` per signal held for this account ([Streams](../live-server/api/live-api-social.md#streams-websocket)) |
| `Signal` | `offer {sdp}`, `answer {sdp}`, `candidate {candidate, mid}`, `bye`, and `refused {map_id, code}`, which opens no link: a player who cannot have the session's map tells its host why it does not join (`rtc::refusals`, [forge-map-variants-files.md](../../extensions/forge/forge-map-variants-files.md#the-lobby)) |
| Data channel | label `h2`, `ordered: false`, `maxRetransmits: 0`; one datagram per message |
| `net_rtc_open(id, ptr, len)` | the worker's import: `{"role": "offer"|"answer", "ice": [urls]}`; `net_ws_send` and `net_ws_close` take the link |
| Worker and page | `{kind:"rtc", msg}` replies and `{op:"rtc", msg}` requests (`rtcProxy.ts`): `open`, `text`, `data` (transferred), `close` / `closed` |

## Rules and limits

- No TURN: when neither side's NAT admits the other's STUN address the link
  never opens and the join fails as a host that does not answer.
- One process signals as its first signed-in account (`rtc::set_signer`,
  set at logon); a console hosts one advertised session at a time.
- A joiner opens at most 4 links at once (the title probes every session a
  search lists).
- A party of three or more with a browser: the host sees each browser at
  its own `10.78.x.y`, but a third console given that XNADDR has no link to
  it; members only reach the host.
- Host migration opens no new links.
- A host holds one notice socket while it advertises, browsers or not;
  it sends a token every 40 s and reads nothing until told.

## Evidence

- **Test:** `a_joiner_and_its_host_trade_datagrams_over_a_data_channel_signalled_through_live`
  (live-hle): two `Links` signal through an embedded Live server over HTTP,
  open a str0m link on loopback, trade datagrams on channel 1 both ways, the
  host sees `10.78.0.1`, the joiner's QoS lookup is answered from the host's
  listeners, and leaving closes both sides.
- **Test:** `a_host_reads_its_inbox_only_when_live_says_a_signal_waits`
  (live-hle): a host on an embedded Live server holds the notice socket,
  reads its inbox once after `caught_up`, makes no read over 60 rounds,
  and one read for a joiner's signal; without a hosted session the socket
  closes. `the_socket_authenticates_reports_and_reconnects_after_a_close`
  (`rtc::notices`): auth, refresh, notices and the reconnect wait on a
  stand-in socket.
- **Test:** `a_signal_is_a_notice_on_its_recipients_stream_and_no_one_elses`
  (`crates/live/live-server/tests/rtc.rs`): an offer is a notice on the
  host's `/v1/stream?only=rtc` socket and the answer one on the joiner's,
  carrying the `seq` the POST returned; neither the sender nor a third
  account hears it.
- **Test:** `web/test/halo2/rtc.test.ts`: the page's offer and answer roles,
  early candidates queued, frames dropped before the channel opens, the
  worker proxy's messages.
- **Code:** a Chrome candidate line parses in str0m and an mDNS one does
  not (`a_browsers_candidate_line_parses_and_its_mdns_one_does_not`).

## Not verified

- That the wasm32 build compiles: `rtc/page.rs`, `rtc::tick`, the
  browser's notice socket (`notices::open`) and `net_rtc_open` in
  `crates/apps/web-runtime` have not been built for wasm32.
- The notice socket through the deployed Worker (`LiveHub`'s
  `sockets::pump`): built and unit-tested natively, not run against a
  deploy.
- A browser and a native console in one party: the page's
  `RTCPeerConnection` against str0m, with the game running.
- That the title's session id (`XNKID`) at its first lookup is Live's
  session id, which the signalling route needs.
- Behind real NATs with STUN; Chrome's mDNS host candidates are skipped, so
  two browsers on one LAN rely on their public addresses.

## Related

- [game-traffic.md](game-traffic.md): every path the game's traffic takes, and what each needs.
- [web-network.md](../../apps/web-runtime/web-network.md): the browser's transport the link rides on.
- [live-client-hle.md](live-client-hle.md): sockets and XNet.
- [live-api-social.md](../live-server/api/live-api-social.md#webrtc-signalling): the signalling routes.

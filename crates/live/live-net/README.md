# live-net

The network transport Live's clients run over, as a host service. Every
Live feature is compiled for every target; only what carries its bytes
differs.

## Where it sits

`live`. Natively it depends on `ureq` (with rustls); on wasm32 on `serde`,
`serde_json` and `url`. Used by `live-hle`, `film` and `cloud-saves` for
HTTP, and on wasm32 by `coop` (the relay's WebSocket) and `live-telemetry`.

## Layout

- `src/http.rs`: natively, ureq's `Agent`, `Request`, `Response` and `Error`.
- `src/http_web.rs`: on wasm32, the same calls over the page's fetch.
- `src/page.rs`: on wasm32, the seam: the `Transport` (fetch and WebSocket)
  the page installs with `set_transport`. Before it does, every request and
  socket answers `NOT_CONNECTED`.

## Docs

- [docs/runtime/web-runtime/wasm32-port.md](../../../docs/runtime/web-runtime/wasm32-port.md), "Host services"

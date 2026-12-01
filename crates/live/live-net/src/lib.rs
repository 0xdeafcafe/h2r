//! The network transport Live's clients run over, as a host service
//! (docs/runtime/web-runtime/wasm32-port.md, "Host services").
//!
//! Every Live feature (sign-in, sessions, matchmaking, maps, films, cloud
//! saves, telemetry, co-op) is compiled for every target; only what carries
//! its bytes differs:
//!
//! - Natively, [`http`] is ureq over the operating system's sockets with
//!   rustls, and the crates that hold WebSockets use tungstenite and rustls
//!   directly.
//! - In the browser (`wasm32`), [`http`] has the same calls, carried by the
//!   page's fetch, and `page` is the seam the page supplies its fetch and
//!   WebSocket through (`page::set_transport`). Until it does, every request
//!   and socket answers [`NOT_CONNECTED`].
//!
//! `page` compiles natively too, so the clients that run over it can be
//! tested with a stand-in socket; natively nothing installs a transport.

/// What a request or a socket answers in the browser before the page has
/// supplied its transport (`page`).
pub const NOT_CONNECTED: &str = "not connected: the page has not supplied a network transport";

#[cfg_attr(target_arch = "wasm32", path = "http_web.rs")]
pub mod http;
pub mod page;

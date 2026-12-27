//! What a person's computer and the game on their own device say to each other
//! (docs/apps/device-play/device-link.md).
//!
//! ```text
//! computer                                   device
//!   pair.json ── the system's own trusted copy ──> kept, and it listens
//!   client ── TLS, pinned, keyed (paired-link) ──> host
//!             ── one Ask a line ────────────────>
//!             <──────────────── one Answer a line
//!             Put: the blocks it lacks, then "done"
//!             Agent: bytes both ways, the game's agent API
//!             Log: a line of it at a time
//! ```
//!
//! A device listens only when all three hold: the app was built with the
//! `link` feature of `h2host`, which no package given to others has; the
//! person paired this computer; and the key of that pairing is proved.

pub mod client;
#[cfg(unix)]
pub mod host;
pub mod pairing;
pub mod parts;
pub mod store;
#[cfg(unix)]
pub mod tail;
pub mod wire;

use paired_link::tls::Speaks;

/// The protocol inside the connection. A number of its own for each change
/// that an older end would misread: the app and Studio are built from one
/// tree, so a mismatch means that the app is to be built again.
pub const SPEAKS: Speaks = Speaks {
    alpn: b"h2dev/1",
    other: "device",
};

/// Where a device listens when that port is free.
pub const PORT: u16 = 4722;

#[cfg(all(test, unix))]
mod tests;

//! The part of the `zstd` crate our formats use, on every target
//! (docs/formats/zstd-any/zstd-any.md).
//!
//! Natively this is the `zstd` crate itself, so the bytes written are the
//! C library's. On `wasm32` the same names are `pure` over `ruzstd`,
//! because the browser build has no C compiler. The feature `c` keeps the C
//! library there for a build that has one. Either side reads the other's
//! frames.
//!
//! A user names it `zstd` in its manifest
//! (`zstd = { package = "zstd-any", ... }`) and calls it as the real one.

#[cfg(any(not(target_arch = "wasm32"), feature = "c"))]
pub use zstd::*;

#[cfg(all(target_arch = "wasm32", not(feature = "c")))]
pub use pure::*;

#[cfg(any(test, all(target_arch = "wasm32", not(feature = "c"))))]
pub mod pure;

//! The lowering decisions the code generators share
//! (docs/recompiler/lowering/lowering.md). Three backends build from the
//! same lifted program: the C tier (`emit`), the Cranelift tier (`clif`)
//! and the wasm tier (`wasmgen`). Where a decision is not about the target
//! (which guest accesses may be made in place and how that is checked,
//! which calls may go direct and when one may enter and come back, which
//! SSE operations need the helper) it is
//! made here once, as a [`steps::Recipe`] over the runtime's structures
//! ([`fastmem::Layout`]), and each backend translates the recipe's
//! primitive steps ([`steps::Target`]) instead of re-implementing the
//! policy.
//!
//! - [`steps`]: the step language, the builder and the walk a backend
//!   drives.
//! - [`fastmem`]: the fast-memory view's layout and the access recipe.
//! - [`direct`]: which calls and jumps may go direct, the callees a module
//!   offers, the direct-call block's layout and the enter and back tests.
//! - [`sse`]: the common cases of the SSE arithmetic, compares and
//!   conversion the lifted code uses most, done with the host's floats
//!   exactly as the helper does them, the rest left to it.
//! - [`model`]: recipes evaluated over a byte memory, the reference the
//!   backends' translations are tested against.

pub mod direct;
pub mod fastmem;
pub mod model;
pub mod sse;
pub mod steps;

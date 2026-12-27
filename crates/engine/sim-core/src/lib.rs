//! Shared ground for the native simulation subsystems
//! (docs/engine/sim-rewrite.md): bit-level math types, the exact SSE-order
//! `f32x4` lanes, the float rules every kernel follows, and the epoch that
//! invalidates derived state.
//!
//! No `runtime` dependency: a kernel built on this crate never sees guest
//! memory. Its adapter gathers, the kernel computes, the adapter scatters.
#![deny(clippy::disallowed_methods)]

pub mod controller_buttons;
pub mod dirty_message;
pub mod hash_table_reset;
pub mod light_pass_selection;
pub mod lowest_set_bit;
pub mod section_size;
pub mod static_string;
pub mod static_string_length;
pub mod det;
pub mod epoch;
pub mod fpu;
pub mod lanes;
pub mod math;
mod sort;
pub mod water;

pub use epoch::Epoch;
pub use sort::crt_qsort;

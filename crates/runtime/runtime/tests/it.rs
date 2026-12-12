//! Integration tests that share one link and one copy of the test helpers.
//! Run one file with `cargo test -p runtime --test it atomics::`.
//! Give tests requiring process isolation a separate target in Cargo.toml.

mod common;

#[path = "atomics.rs"]
mod atomics;
#[path = "fast_access.rs"]
mod fast_access;
#[path = "generated.rs"]
mod generated;
#[path = "inline_callouts.rs"]
mod inline_callouts;
#[path = "interrupts.rs"]
mod interrupts;
#[path = "kernel.rs"]
mod kernel;
#[path = "lifetime.rs"]
mod lifetime;
#[path = "loader.rs"]
mod loader;
#[path = "memory.rs"]
mod memory;
#[path = "memory_ranges.rs"]
mod memory_ranges;
#[path = "preempt.rs"]
mod preempt;
#[path = "runner.rs"]
mod runner;

include!("../../../../scripts/it_guard.rs");

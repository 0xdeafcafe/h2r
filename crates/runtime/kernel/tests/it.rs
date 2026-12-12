//! Integration tests that share one link and one copy of the test helpers.
//! Run one file with `cargo test -p kernel --test it abi::`.
//! Give tests requiring process isolation a separate target in Cargo.toml.

mod common;

#[path = "abi.rs"]
mod abi;
#[path = "image.rs"]
mod image;
#[path = "memory.rs"]
mod memory;
#[path = "misc.rs"]
mod misc;
#[path = "net.rs"]
mod net;
#[path = "quiesce.rs"]
mod quiesce;
#[path = "review.rs"]
mod review;
#[path = "scheduler.rs"]
mod scheduler;
#[path = "sections.rs"]
mod sections;
#[path = "snapshot.rs"]
mod snapshot;
#[path = "stops.rs"]
mod stops;
#[path = "sync.rs"]
mod sync;
#[path = "threads.rs"]
mod threads;
#[path = "timers.rs"]
mod timers;
#[path = "transfer_yields.rs"]
mod transfer_yields;
#[path = "xapi.rs"]
mod xapi;

include!("../../../../scripts/it_guard.rs");

//! Shared emitter integration tests. Run one file with e.g.
//! `cargo test -p emit --test it accounting::`. Cargo.toml lists the
//! standalone targets and why they run separately.

mod common;

#[path = "accounting.rs"]
mod accounting;
#[path = "block_clock.rs"]
mod block_clock;
#[path = "entry.rs"]
mod entry;
#[path = "exits.rs"]
mod exits;
#[path = "far_jmp.rs"]
mod far_jmp;
#[path = "fixup.rs"]
mod fixup;
#[path = "flat.rs"]
mod flat;
#[path = "flat_runtime.rs"]
mod flat_runtime;
#[path = "homes.rs"]
mod homes;
#[path = "native_sse.rs"]
mod native_sse;
#[path = "preempt.rs"]
mod preempt;
#[path = "prune.rs"]
mod prune;
#[path = "render_readback_readers.rs"]
mod render_readback_readers;
#[path = "shard_stability.rs"]
mod shard_stability;
#[path = "sim_tier.rs"]
mod sim_tier;
#[path = "sim_tier_writes.rs"]
mod sim_tier_writes;
#[path = "split.rs"]
mod split;
#[path = "transfers.rs"]
mod transfers;

include!("../../../../scripts/it_guard.rs");

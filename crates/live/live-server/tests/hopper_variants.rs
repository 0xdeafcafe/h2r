//! The Forge map variants of playlist entries
//! (docs/live/live-server/admin/live-admin.md, "Map variants on entries")
//! on the native server; the Worker runs the same requests
//! (`live-worker`, `worker_hopper_variants`).
use crate::common::*;
// The cases publish their variants with the map variant suite's helpers.
use crate::map_variants::parity as map_variants_parity;
#[path = "support/hopper_variants.rs"]
mod parity;

#[tokio::test]
async fn native_hopper_variants() {
    let h = harness().await;
    let admin = |method: &str| h.token(&h.operator, "server:live.test", method);
    parity::exercise(h.live.clone(), admin).await;
}

#[tokio::test]
async fn native_map_variants_of_a_file_published_whole() {
    let h = harness().await;
    let admin = |method: &str| h.token(&h.operator, "server:live.test", method);
    parity::whole_file(h.live.clone(), admin).await;
}

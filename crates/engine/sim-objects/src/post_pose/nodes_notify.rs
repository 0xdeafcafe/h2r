//! `be1d0 (object: eax)`; `ret`: hands the node matrices to the slot `+74`
//! dispatcher when the object's model has them, transcribed from the
//! register-level body (`engine::sim_objects::post`).
//!
//! `push ecx` makes the count local at `entry - 4` (it holds the entry's
//! `ecx` until `b8c00` writes it), `push ebx` saves `ebx`. With a model
//! (definition `+38`) whose two references `+4` and `+14` are set:
//! `b8c00(eax object; &count)` answers the matrices, then
//! `109140(ebx object; count, matrices)`.
//!
//! Retail returns with `ecx` the count local (`pop ecx`); its callers
//! never read it, and the typed entry leaves `ecx` as the last guest call
//! left it.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use super::NONE;
use super::addr::*;
use crate::callout::Callout;

/// Bytes of the frame below the entry's `ESP`: the count local and `ebx`.
pub const FRAME_BYTES: u32 = 8;

/// `be1d0`. `entry_ecx` is `ecx` at entry, the count local's first value.
pub async fn nodes_notify<H: Callout>(h: &mut H, entry: u32, object: u32, entry_ecx: u32) {
    let count_at = entry.wrapping_sub(4);
    h.write_u32(count_at, entry_ecx);
    h.enter(entry.wrapping_sub(FRAME_BYTES));
    let body = h.body(Datum(object));
    let definition = h.definition(h.read_u32(body));
    let model = h.read_u32(definition.wrapping_add(0x38));
    if model == NONE {
        return;
    }
    let model = h.definition(model);
    if h.read_u32(model.wrapping_add(4)) == NONE || h.read_u32(model.wrapping_add(0x14)) == NONE {
        return;
    }
    let matrices = h
        .call("nodes notify: node matrices b8c00", GuestCall::new(NODE_MATRICES_OF).eax(object).args([count_at]))
        .await
        .eax;
    let count = h.read_u32(count_at);
    h.call("nodes notify: dispatch 109140", GuestCall::new(NODES_DISPATCH).ebx(object).args([count, matrices])).await;
}

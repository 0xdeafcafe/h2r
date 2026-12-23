//! `be1d0 (object: eax)`; `ret`: hands the node matrices to the slot `+74`
//! dispatcher when the object's model has them, transcribed from
//! retail's function.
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
use crate::fields::Fields;
use crate::object_core::ObjectCore;
use sim_tags::generated::layout::{Hlmt, Obje};

/// Bytes of the frame below the entry's `ESP`: the count local and `ebx`.
pub const FRAME_BYTES: u32 = 8;

/// `be1d0`. `entry_ecx` is `ecx` at entry, the count local's first value.
pub async fn nodes_notify<H: Callout>(h: &mut H, entry: u32, object: u32, entry_ecx: u32) {
    let count_at = entry.wrapping_sub(4);
    h.write_u32(count_at, entry_ecx);
    h.enter(entry.wrapping_sub(FRAME_BYTES));
    let body = h.body(Datum(object));
    let definition = h.definition(h.field(body, ObjectCore::DEFINITION).0);
    let model = h.field(definition, Obje::MODEL).0;
    if model == NONE {
        return;
    }
    let model = h.definition(model);
    if h.field(model, Hlmt::RENDER_MODEL).is_none() || h.field(model, Hlmt::ANIMATION).is_none() {
        return;
    }
    let matrices = h
        .call("nodes notify: node matrices b8c00", GuestCall::new(NODE_MATRICES_OF).eax(object).args([count_at]))
        .await
        .eax;
    let count = h.read_u32(count_at);
    h.call("nodes notify: dispatch 109140", GuestCall::new(NODES_DISPATCH).ebx(object).args([count, matrices])).await;
}

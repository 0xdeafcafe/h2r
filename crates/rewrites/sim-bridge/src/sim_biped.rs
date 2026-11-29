//! The biped update's typed systems as entries (docs/engine/
//! sim-world-design.md, slice K3): the live [`BipedCalls`] host over the
//! entry's `Cx` and one entry per replaced point. The kernels are in
//! `sim_objects::biped`; each reads and writes the guest's memory in place
//! and awaits the guest functions it still needs, which the tables below
//! state with the registers each reads (all others dead).
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `e6830` | stack: object, `ret 4` | `al` did something |
//!
//! | Callee | In | Out |
//! |---|---|---|
//! | an action callback | `eax` callback, `ecx` object, stack: object, index | `al` |

use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::points;
use hooks::Builder;
use sim_objects::biped::{self, BipedHost};

use crate::callouts::call;

/// The label of the entries.
pub const LABEL: &str = "biped: typed";

/// The points whose register-level bodies these replace.
pub const REPLACED: [&points::Point; 1] = [&points::UNIT_ACTIONS_UPDATE];

/// The live host: the guest's memory and guest calls through the entry's
/// `Cx`.
pub struct BipedCalls {
    cx: Cx,
}

impl BipedCalls {
    pub fn new(cx: Cx) -> Self {
        Self { cx }
    }

    fn put(&mut self, addr: u32, bytes: &[u8]) {
        self.cx.write(|m| m.write(addr, bytes)).unwrap_or_else(|e| panic!("biped: write {addr:#x}: {e:?}"));
    }
}

impl BipedHost for BipedCalls {
    fn read8(&self, addr: u32) -> u8 {
        self.cx.read(|m| m.u8(addr)).unwrap_or_else(|e| panic!("biped: read {addr:#x}: {e:?}"))
    }
    fn read16(&self, addr: u32) -> u16 {
        self.cx.read(|m| m.u16(addr)).unwrap_or_else(|e| panic!("biped: read {addr:#x}: {e:?}"))
    }
    fn read32(&self, addr: u32) -> u32 {
        self.cx.read(|m| m.u32(addr)).unwrap_or_else(|e| panic!("biped: read {addr:#x}: {e:?}"))
    }
    fn write8(&mut self, addr: u32, v: u8) {
        self.put(addr, &[v]);
    }
    fn write16(&mut self, addr: u32, v: u16) {
        self.put(addr, &v.to_le_bytes());
    }
    fn write32(&mut self, addr: u32, v: u32) {
        self.put(addr, &v.to_le_bytes());
    }

    async fn action_callback(&mut self, callback: u32, object: u32, index: u32) -> bool {
        let g = GuestCall::new(callback).eax(callback).ecx(object).args([object, index]);
        call(&self.cx, "biped action callback", g).await.eax as u8 != 0
    }
}

/// `e6830 (object: stack 0) -> al`; `ret 4`.
pub async fn actions_update(cx: Cx) -> EntryResult {
    let object = cx.arg(0)?;
    let mut host = BipedCalls::new(cx);
    let did = biped::actions::actions_update(&mut host, object).await;
    Ok(Ret::new(u32::from(did), 4))
}

pub(crate) fn install(b: &mut Builder) {
    b.raw()
        .implement_async(&points::UNIT_ACTIONS_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(actions_update(cx)) })
        .replaces_guest();
}

//! Two of the movement step's state callees, as kernels over a
//! [`Callout`] host, transcribed from `h2 disasm`
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Biped leaves"): the
//! state 4 finish `e6f90` and the state timer `e5930`. Their callees are
//! guest calls at retail's `ESP` and registers; `e5930`'s tail jump stays
//! a jump.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use crate::callout::Callout;
use crate::fields::{Fields, kind_part};
use crate::kinds::biped::{BipedPart, tail};

guest_layout::layout! {
    /// The movement block (body plus [`tail::MOVEMENT_BLOCK`]) `e6f90` clears.
    pub struct StateBlock: 0x38 {
        /// Cleared.
        WORD_4 word_4 @ 0x04: u32,
        /// Cleared.
        WORD_8 word_8 @ 0x08: u32,
        /// Cleared.
        HALF_36 half_36 @ 0x36: u16,
    }
}

/// The image's guest callees, by address.
/// The guest functions.
pub mod callee {
    /// `ec0d0 (object, name, name)`, `ret 0xc`: the action request.
    pub const REQUEST: u32 = 0x000e_c0d0;
    /// `e5980 (eax object) -> eax`: the state timer's kind.
    pub const KIND: u32 = 0x000e_5980;
    /// `1e54d0 (edi state block; 1)`, `ret 4`: the movement state machine.
    pub const MACHINE: u32 = 0x001e_54d0;
    /// `e5750 (eax object)`, which `e5930` tail-calls for kind 2.
    pub const KIND2: u32 = 0x000e_5750;
    /// `e5790 (ebx object)`: every other kind.
    pub const OTHER: u32 = 0x000e_5790;
}

/// `e6f90 (eax object)`; `ret`. `e` is the entry `ESP`; `ebx` and `edi`
/// the entry's, which `ec0d0` reads further down. Asks `ec0d0` for
/// `6000086` with `400000c`, then clears the movement block's (body plus
/// the word at `+346`) words `+4` and `+8` and its half word `+36`.
/// Answers `eax`, the block.
pub async fn state4_finish<H: Callout>(h: &mut H, e: u32, object: u32, ebx: u32, edi: u32) -> u32 {
    h.enter(e.wrapping_sub(4));
    let g = GuestCall::new(callee::REQUEST).eax(object).ebx(ebx).esi(object).edi(edi).args([object, 0x0600_0086, 0x0400_000c]);
    h.call("biped state 4 finish ec0d0", g).await;
    let body = h.body(Datum(object));
    let block = body.wrapping_add(i32::from(h.field(body, tail::MOVEMENT_BLOCK)) as u32);
    h.set_field(block, StateBlock::WORD_4, 0);
    h.set_field(block, StateBlock::WORD_8, 0);
    h.set_field(block, StateBlock::HALF_36, 0);
    block
}

/// How `e5930` leaves: a return with `eax`, or retail's tail jump to
/// `target` with `eax` once its frame is popped (`ESP` the entry's, the
/// registers the entry's), which the entry makes with `Ret::tail`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    Ret(u32),
    Tail { eax: u32, target: u32 },
}

/// `e5930 (eax object)`; `ret`. `e` is the entry `ESP`; `ebx`, `esi` and
/// `edi` the entry's (`ebx` pushed at `E-4`). `e5980` names the kind: 1
/// runs the movement state machine (`1e54d0` on body `+3dc`, with 1, under
/// the pushed `edi`), 2 jumps to `e5750` with `eax` the object ([`Exit::Tail`]),
/// any other `e5790` with `eax` the kind less 2, whose `eax` it returns.
pub async fn state_timer<H: Callout>(h: &mut H, e: u32, object: u32, ebx: u32, esi: u32, edi: u32) -> Exit {
    // `push ebx`.
    h.write_u32(e.wrapping_sub(4), ebx);
    h.place(e.wrapping_sub(4));
    let g = GuestCall::new(callee::KIND).eax(object).ebx(object).esi(esi).edi(edi);
    let kind = h.call("biped state timer kind e5980", g).await.eax;
    match kind {
        1 => {
            let body = h.body(Datum(object));
            // `push edi`.
            h.write_u32(e.wrapping_sub(8), edi);
            h.place(e.wrapping_sub(8));
            let g = GuestCall::new(callee::MACHINE).ebx(object & 0xffff).esi(esi).edi(BipedPart::STATE.at(kind_part(body))).args([1]);
            Exit::Ret(h.call("biped state timer machine 1e54d0", g).await.eax)
        }
        2 => Exit::Tail { eax: object, target: callee::KIND2 },
        _ => {
            let g = GuestCall::new(callee::OTHER).eax(kind.wrapping_sub(2)).ebx(object).esi(esi).edi(edi);
            Exit::Ret(h.call("biped state timer e5790", g).await.eax)
        }
    }
}

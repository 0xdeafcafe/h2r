//! `11bd60 (object: stack 0, name: stack 1, value out: stack 2, active out:
//! stack 3) -> al`; `ret 10`: the `mach` and `bloc` levels' function import
//! (slot `+4c`), as retail computes it
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Type function imports").
//!
//! It answers through the object's physics component (body `+b4`, `a0`-byte
//! records in the array at `[51e9b8]`): one guest call, `1d3550 (record:
//! esi, name: ecx, value: edx; active: stack 0) -> al` (`ret 4`). `al` is 1
//! when the component answered, else 0, over the rest of the callee's
//! `eax`; with no component it is `ffffff00` and nothing is stored.
//!
//! **Frame.** Retail pushes `ebx` and `esi` (`E-4`, `E-8`) and makes the
//! call below them; the kernel writes the same words and calls there.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use crate::callout::Callout;

/// The component's import: `(record: esi, name: ecx, value: edx, active:
/// stack 0) -> al`, `ret 4`.
pub const COMPONENT_IMPORT: u32 = 0x001d_3550;
/// The physics component array global; data at `+44`, `a0` bytes each.
pub const COMPONENTS: u32 = 0x0051_e9b8;

/// The guest functions [`machine_import`] calls, in a call list.
pub const GUEST_CALLS: &[u32] = &[COMPONENT_IMPORT];

/// The bytes below the entry `ESP` retail's frame takes at the call.
pub const FRAME_BYTES: u32 = 8;

/// `11bd60`. `esp` is the entry `ESP`; `ebx` and `esi` the caller's, which
/// retail pushes. Answers `eax`.
pub async fn machine_import<H: Callout>(h: &mut H, esp: u32, ebx: u32, esi: u32) -> u32 {
    let e = |x: u32| esp.wrapping_add(x);
    let object = h.read_u32(e(4));
    let component = h.read_u32(h.body(Datum(object)).wrapping_add(0xb4));
    h.write_u32(esp.wrapping_sub(4), ebx);
    if component == u32::MAX {
        // `11bdb6`: `al` is `bl`, zeroed, over the none.
        return 0xffff_ff00;
    }
    let value = h.read_u32(e(0xc));
    h.write_u32(esp.wrapping_sub(8), esi);
    let data = h.read_u32(h.read_u32(COMPONENTS).wrapping_add(0x44));
    let record = (component & 0xffff).wrapping_mul(0xa0).wrapping_add(data);
    let active = h.read_u32(e(0x10));
    let name = h.read_u32(e(8));
    h.enter(esp.wrapping_sub(FRAME_BYTES));
    let c = GuestCall::new(COMPONENT_IMPORT).esi(record).ecx(name).edx(value).args([active]);
    let r = h.call("machine import 11bd60: the component's import 1d3550", c).await;
    // `11bdaf`.
    (r.eax & !0xff) | u32::from(r.eax as u8 != 0)
}

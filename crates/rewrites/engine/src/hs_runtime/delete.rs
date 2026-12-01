//! The object delete `0xb8540` for a script builtin: [`sim_objects::object_delete`]
//! run over the segment's [`Cx`], its callees guest calls
//! (docs/formats/hs/hs_vm.md, "Builtins in Rust").
//!
//! A builtin body runs inside one `Cx::write` segment and cannot make a guest
//! call. [`super::host::GuestHost`]'s `delete_object` stops the body and names
//! the object ([`super::builtins::Outcome::Delete`]); the driver
//! ([`super::finish`]) deletes it here between segments, then runs the body
//! again. A body that asks for a delete is a loop whose every pass is
//! idempotent up to the delete (`cinematic_start`'s sweep finds the next
//! live projectile each time), so the re-run keeps retail's order. [`Rt`]
//! is the same host for the light link ([`super::light_link`]).
use guest_layout::Datum;
use guest_layout::datum::layout::DATA;
use guest_layout::entry::{Cx, GuestCall, Regs};
use guest_layout::memory::MemFault;
use guest_layout::points;
use sim_objects::callout::Callout;
use sim_objects::damage::guest::GuestMem;
use sim_objects::object_delete::delete;

/// The tag instance table: `+8` of a 16-byte entry is the tag's data.
const TAG_ENTRIES: u32 = 0x004e_3b44;

/// Guest memory and the guest callees, with the calls made below the lowest
/// frame the kernel entered.
pub(super) struct Rt {
    pub(super) cx: Cx,
    pub(super) low: u32,
}

fn fault<T>(what: &str, at: u32, r: Result<T, MemFault>) -> T {
    r.unwrap_or_else(|e| panic!("hs guest kernel: {what} {at:#x}: {e:?}"))
}

impl GuestMem for Rt {
    fn read_u8(&self, at: u32) -> u8 {
        fault("read", at, self.cx.read(|m| m.u8(at)))
    }
    fn read_u16(&self, at: u32) -> u16 {
        fault("read", at, self.cx.read(|m| m.u16(at)))
    }
    fn read_u32(&self, at: u32) -> u32 {
        fault("read", at, self.cx.read(|m| m.u32(at)))
    }
    fn write_u8(&mut self, at: u32, v: u8) {
        fault("write", at, self.cx.write(|m| m.set_u8(at, v)));
    }
    fn write_u16(&mut self, at: u32, v: u16) {
        fault("write", at, self.cx.write(|m| m.set_u16(at, v)));
    }
    fn write_u32(&mut self, at: u32, v: u32) {
        fault("write", at, self.cx.write(|m| m.set_u32(at, v)));
    }
    fn header(&self, h: Datum) -> u32 {
        let array = self.read_u32(points::OBJECTS.base);
        let data = self.read_u32(array.wrapping_add(DATA));
        data.wrapping_add((h.raw() & 0xffff).wrapping_mul(12))
    }
    fn definition(&self, tag: u32) -> u32 {
        let entries = self.read_u32(TAG_ENTRIES);
        self.read_u32(entries.wrapping_add((tag & 0xffff) << 4).wrapping_add(8))
    }
    fn info(&mut self, _: Datum) -> u32 {
        unreachable!("the object delete reads no damage information")
    }
    fn enter(&mut self, lowest: u32) {
        self.low = self.low.min(lowest);
    }
}

impl Callout for Rt {
    async fn call(&mut self, what: &'static str, c: GuestCall) -> Regs {
        let reserve = self.cx.entry().esp.wrapping_sub(self.low);
        match self.cx.call_as(what, c.reserve(reserve)).await {
            Ok(r) => r,
            Err(e) => panic!("hs guest kernel: {what}: the guest call failed: {e}"),
        }
    }
}

/// `0xb8540(object)`, with `reserve` bytes of the driver's own stack kept
/// below the entry.
pub async fn object(cx: &Cx, reserve: u32, object: u32) {
    let entry = cx.entry().esp.wrapping_sub(reserve);
    let mut rt = Rt { cx: cx.clone(), low: entry };
    delete(&mut rt, entry, object).await;
}

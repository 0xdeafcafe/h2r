//! The object delete `0xb8540` for a script builtin: [`sim_objects::object_delete`]
//! run over the segment's [`Cx`], including the typed script variable clear
//! (docs/formats/hs/hs_vm.md, "Builtins in Rust").
//!
//! A builtin body runs inside one `Cx::write` segment and cannot make a guest
//! call. [`super::host::GuestHost`]'s `delete_object` stops the body and names
//! the object ([`super::builtins::Outcome::Delete`]); the driver
//! ([`super::finish`]) deletes it here between segments, then runs the body
//! again. A body that asks for a delete is a loop whose every pass is
//! idempotent up to the delete. The sweep resumes at the following slot
//! because a deferred delete keeps its salt until the tick ends. [`Rt`]
//! is the same host for the light link ([`super::light_link`]).
use guest_layout::Datum;
use guest_layout::datum::layout::DATA;
use guest_layout::entry::{Cx, GuestCall, Regs};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points;
use sim_objects::callout::Callout;
use sim_objects::damage::guest::GuestMem;
use sim_objects::object_delete::{DeleteHost, delete};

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

impl DeleteHost for Rt {
    fn with_memory<T>(&mut self, f: impl FnOnce(&mut dyn GuestMemory) -> Result<T, MemFault>) -> T {
        self.cx.write(f).expect("script object delete data arrays")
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
    let e = cx.entry();
    let entry = e.esp.wrapping_sub(reserve);
    let mut rt = Rt { cx: cx.clone(), low: entry };
    delete(&mut rt, entry, object, e.ebx).await;
}

#[test]
fn delete_report_preserves_the_script_drivers_ebx() {
    use guest_layout::entry::{EntryFuture, Ret, testing};
    use guest_layout::testing::FakeGuest;
    use sim_objects::functions::evaluator::SCRIPT_VARIABLES;
    use sim_objects::object_delete::function_variables::Table;
    use sim_objects::object_delete::{FRAME_BYTES, callee};

    const STACK: u32 = 0x0030_0000;
    const RESERVE: u32 = 0x40;
    const ARRAY: u32 = 0x0060_0000;
    const HEADER: u32 = 0x0060_0100;
    const BODY: u32 = 0x0061_0000;
    const VARIABLES: u32 = 0x0062_0000;
    const OBJECT: u32 = 0xe200_0000;
    let driver = |cx: Cx| -> EntryFuture {
        Box::pin(async move {
            object(&cx, RESERVE, OBJECT).await;
            Ok(Ret::new(0, 0))
        })
    };
    for ebx in [0, 0xa5bc_1234] {
        let mut guest = FakeGuest::new();
        guest.map(STACK - 0x100, 0x100)
            .put_u32(points::OBJECTS.base, ARRAY)
            .put_u32(ARRAY + DATA, HEADER)
            .put_u16(HEADER, (OBJECT >> 16) as u16)
            .put_u32(HEADER + 8, BODY)
            .put_u8(BODY + 0xaf, 0xff)
            .put_u8(BODY + 0xc1, 0x82)
            .put_u32(SCRIPT_VARIABLES, VARIABLES)
            .map(VARIABLES, 0x300)
            .put_u32(VARIABLES + Table::OWNERS, OBJECT)
            .put_u32(VARIABLES + Table::OWNERS + 4, OBJECT ^ 0x10000);
        let regs = Regs { esp: STACK, ebx, ..Default::default() };
        let run = testing::run(&driver, guest, regs, |call, _| {
            Regs { eax: u32::from(call.target == callee::REPORTED), ..Default::default() }
        });
        assert_eq!(run.result, Ok(Ret::new(0, 0)));
        assert_eq!(run.guest.u8(BODY + 0xc1).unwrap(), 0x80);
        assert_eq!(run.guest.u32(VARIABLES + Table::OWNERS).unwrap(), Table::FREE);
        assert_eq!(run.guest.u32(VARIABLES + Table::OWNERS + 4).unwrap(), OBJECT ^ 0x10000);
        let targets: Vec<_> = run.calls.iter().map(|call| call.target).collect();
        assert_eq!(targets, [
            callee::EXEMPT, callee::REPORTED, callee::REPORT, callee::MARK, callee::BODY,
            callee::UNLINK, callee::WAKE, callee::CELLS,
        ]);
        let report = &run.calls[2];
        assert_eq!(report.ebx, Some(ebx));
        assert_eq!(report.args, [OBJECT, 1, 0, 0, 0]);
        assert_eq!(report.reserve, RESERVE + FRAME_BYTES);
    }
}

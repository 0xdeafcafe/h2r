//! The object system's four lifecycle slots as [`crate::lifecycle::Slot::Native`]
//! bodies (docs/rewrites/engine/world-teardown.md, lane L3, row 27): the kernels of
//! [`sim_objects::table::lifecycle`] run over the driver's [`Cx`] and the
//! process's object table (`sim_objects::store::OBJECT_TABLE`).
//!
//! The table is locked for one access and never across an await: a callout
//! runs guest code (and hooks) that read the same static. Around each
//! callout that reads or writes objects the host scatters the table's
//! changed slots to the guest's array and reads the callee's writes back
//! ([`Host::gather`]): the tree of the object the callout worked on when it
//! is one and the array's allocation state agrees, else the whole array, as
//! the unit entries do (`sim_bridge::sim_biped::BipedCalls`).
use guest_layout::Datum;
use guest_layout::datum::layout::DATA;
use guest_layout::entry::{Cx, GuestCall, Regs};
use guest_layout::memory::MemFault;
use guest_layout::points;
use sim_objects::callout::Callout;
use sim_objects::damage::guest::GuestMem;
use sim_objects::store::{LIGHTS, OBJECT_TABLE, import_lights, lock_objects, scatter_objects_at};
use sim_objects::table::lifecycle::{self as slots, Host};
use sim_objects::table::{ImportError, ObjectTable};

use crate::lifecycle::NativeFuture;

/// The tag instance table: `+8` of a 16-byte entry is the tag's data.
const TAG_ENTRIES: u32 = 0x004e_3b44;

/// Guest memory, the process's tables and the guest callees, with the calls
/// made below the lowest frame a kernel entered.
struct Rt {
    cx: Cx,
    low: u32,
}

fn fault<T>(what: &str, at: u32, r: Result<T, MemFault>) -> T {
    r.unwrap_or_else(|e| panic!("object lifecycle: {what} {at:#x}: {e:?}"))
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
        unreachable!("the object lifecycle reads no damage information")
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
            Err(e) => panic!("object lifecycle: {what}: the guest call failed: {e}"),
        }
    }
}

impl Host for Rt {
    fn objects<R>(&mut self, f: impl FnOnce(&mut ObjectTable) -> R) -> R {
        f(&mut lock_objects(&OBJECT_TABLE))
    }

    fn scatter(&mut self) {
        fault("scatter objects", 0, self.cx.write(|m| scatter_objects_at(m, &OBJECT_TABLE, "lifecycle_objects scatter")));
    }

    fn gather(&mut self, object: Option<u32>) {
        let mut table = lock_objects(&OBJECT_TABLE);
        if let Some(raw) = object {
            let agrees = self.cx.read(|m| table.agrees_with(m)).unwrap_or(false);
            if agrees && self.cx.read(|m| table.resync_tree(m, raw)).unwrap_or(false) {
                // A read again is not a change to write back.
                table.clear_dirty();
                return;
            }
        }
        let read: Result<Option<ObjectTable>, ImportError> = self.cx.read(|m| ObjectTable::import(m));
        // No array loaded is an empty table; one that disagrees with itself
        // is a bug in what left it so.
        *table = match read {
            Ok(Some(t)) => t,
            Ok(None) | Err(ImportError::Fault(_)) => ObjectTable::default(),
            Err(e) => panic!("object lifecycle: the guest's objects array is corrupt: {e:?}"),
        };
    }

    fn lights_changed(&mut self) {
        fault("import lights", 0, self.cx.read(|m| {
            import_lights(m, &LIGHTS);
            Ok::<(), MemFault>(())
        }));
    }
}

fn rt(cx: Cx) -> (Rt, u32) {
    let entry = cx.entry().esp;
    (Rt { cx, low: entry }, entry)
}

/// `0xb69d0`.
pub fn new_map(cx: Cx) -> NativeFuture {
    Box::pin(async move {
        let (mut rt, entry) = rt(cx);
        slots::new_map(&mut rt, entry).await;
    })
}

/// `0xb6ab0`.
pub fn dispose_map(cx: Cx) -> NativeFuture {
    Box::pin(async move {
        let (mut rt, entry) = rt(cx);
        slots::dispose_map(&mut rt, entry).await;
    })
}

/// `0xb6bb0`.
pub fn activate_bsp(cx: Cx) -> NativeFuture {
    Box::pin(async move {
        let (mut rt, entry) = rt(cx);
        slots::activate_bsp(&mut rt, entry).await;
    })
}

/// `0xb6c50`.
pub fn deactivate_bsp(cx: Cx) -> NativeFuture {
    Box::pin(async move {
        let (mut rt, entry) = rt(cx);
        slots::deactivate_bsp(&mut rt, entry).await;
    })
}

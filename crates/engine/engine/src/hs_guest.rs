//! The guest side of the HaloScript adapter (docs/formats/hs/hs_vm.md, "Guest
//! adapter"). The Rust VM owns threads, frames and scheduling; an engine
//! builtin without a Rust body still runs its recompiled evaluator. This
//! module keeps the guest's thread pool (`[0x4f9384]`, `0x418`-byte
//! records) a mirror of the VM's threads, and turns a parked
//! [`PendingCall`] into one guest call and its answer:
//!
//! 1. [`mirror`]: every VM thread occupies the same slot with the same
//!    salt, category, flags, script, wake and saved wake; every other slot
//!    is free. Each record's current frame is its root (`+0x18`), except
//!    a thread whose evaluator re-entered the VM (it still owns its frames).
//! 2. [`provision`]: on the calling thread's record, the root frame's
//!    destination is its own first local, and one call frame above it holds
//!    the call node, the evaluated arguments and an argument cursor at the
//!    count, so the evaluator's `0x00209d50` returns the arguments at once.
//! 3. The evaluator runs: `evaluate(index, thread, first = 0)`, `ret 0Ch`.
//! 4. [`answer`]: its `0x00209ae0` cast the value to the node's type, wrote
//!    it through the root's destination and popped the frame. A frame left
//!    above the root means the body is not fixed-signature: an error.
//!
//! Every VM thread needs a record here, so the pool's record count is the
//! running game's thread limit (`hs_runtime::guest_limits`); the VM's
//! frames stay in Rust, so its stack limit is not the record's.
use guest_layout::GuestMemory;
use guest_layout::DatumHandle;
use guest_layout::datum::{DatumArray, layout};
use guest_layout::entry::GuestCall;
use guest_layout::memory::MemFault;
use hs::vm::{Answer, Category, Cell, EngineError, HsType, PendingCall, StringRef, Vm};

use crate::hs_pool::THREADS;

/// A thread record's stride in the guest's addressing.
pub const RECORD: u32 = 0x418;
/// Record fields (docs/formats/hs/hs_vm.md, "Threads").
const CATEGORY: u32 = 2;
const FLAGS: u32 = 3;
const SCRIPT: u32 = 4;
const WAKE: u32 = 8;
const SAVED_WAKE: u32 = 0xc;
const FRAME: u32 = 0x10;
/// The root frame.
pub const ROOT: u32 = 0x18;
/// Frame fields: parent, expression, destination, local cursor, locals.
const PARENT: u32 = 0;
const EXPR: u32 = 4;
const DEST: u32 = 8;
const CURSOR: u32 = 0xc;
const LOCALS: u32 = 0xe;
/// The call frame, after the root's header and its one local.
const CALL: u32 = ROOT + LOCALS + 4;

fn category_byte(c: Category) -> u8 {
    match c {
        Category::Script => 0,
        Category::GlobalInit => 1,
        Category::Transient => 2,
        Category::External => 4,
        Category::Immediate => 3,
    }
}

/// The record of slot `slot` (`data + slot * 0x418`).
pub fn record(m: &dyn GuestMemory, slot: u16) -> Result<u32, MemFault> {
    let data = DatumArray::at(m.u32(THREADS)?).header_field(m, layout::DATA)? as u32;
    Ok(data.wrapping_add(u32::from(slot) * RECORD))
}

/// Forget the command threads the guest deleted itself: the command-script
/// code frees its thread with the pool's own delete, so a VM thread whose
/// slot no longer holds its salt is gone.
pub fn adopt_deletions(m: &dyn GuestMemory, vm: &mut Vm<'_>) -> Result<(), MemFault> {
    let pool = DatumArray::at(m.u32(THREADS)?);
    let gone: Vec<usize> = vm
        .threads()
        .filter(|(_, t)| t.category() == Category::External)
        .map(|(slot, t)| (slot, t.salt()))
        .filter_map(|(slot, salt)| match pool.salt_at(m, slot as i32) {
            Ok(held) if held == salt => None,
            _ => Some(slot),
        })
        .collect();
    for slot in gone {
        vm.stop_thread(slot);
    }
    Ok(())
}

/// Make the guest pool a mirror of `vm`'s threads. The record of a thread
/// whose guest evaluator is still running under a re-entrant VM entry
/// ([`Vm::calls_in_flight`]) keeps its frames.
pub fn mirror(m: &mut dyn GuestMemory, vm: &Vm<'_>) -> Result<(), MemFault> {
    let busy: Vec<u16> = vm.calls_in_flight().collect();
    let pool = DatumArray::at(m.u32(THREADS)?);
    let count = pool.header_field(m, layout::MAXIMUM_COUNT)?;
    for slot in 0..count {
        let thread = vm.thread(slot as usize);
        let salt = pool.salt_at(m, slot)?;
        if salt != 0 && thread.is_none_or(|t| t.salt() != salt) {
            pool.delete(m, DatumHandle::new(salt, slot as u32))?;
        }
        let Some(t) = thread else { continue };
        if pool.salt_at(m, slot)? == 0 {
            pool.new_datum_at(m, DatumHandle::new(t.salt(), slot as u32))?;
        }
        let r = record(m, slot as u16)?;
        m.set_u8(r + CATEGORY, category_byte(t.category()))?;
        m.set_u8(r + FLAGS, t.flags())?;
        m.set_u16(r + SCRIPT, t.script().unwrap_or(u16::MAX))?;
        m.set_u32(r + WAKE, t.wake() as u32)?;
        m.set_u32(r + SAVED_WAKE, t.saved_wake() as u32)?;
        // A call whose evaluator re-entered the VM keeps its frames: the
        // evaluator's 0x00209ae0 pops through them when it returns.
        if busy.contains(&(slot as u16)) {
            continue;
        }
        m.set_u32(r + FRAME, r + ROOT)?;
        m.set_u32(r + ROOT + PARENT, 0)?;
    }
    Ok(())
}

/// Lay out `call`'s frame on its thread's record and return the guest call
/// of its evaluator. `reserve` is the stack the driver keeps below its
/// entry. `host` is the VM's engine text, whose strings are written to the
/// text region as the arguments need them.
pub fn provision(
    m: &mut dyn GuestMemory,
    call: &PendingCall,
    reserve: u32,
    strings: u32,
    host: &[Vec<u8>],
) -> Result<GuestCall, MemFault> {
    let r = record(m, call.thread)?;
    let (root, frame) = (r + ROOT, r + CALL);
    m.set_u32(root + PARENT, 0)?;
    m.set_u32(root + EXPR, u32::MAX)?;
    m.set_u32(root + DEST, root + LOCALS)?;
    m.set_u16(root + CURSOR, 4)?;
    m.set_u32(root + LOCALS, 0)?;
    m.set_u32(frame + PARENT, root)?;
    m.set_u32(frame + EXPR, call.expr.0)?;
    m.set_u32(frame + DEST, 0)?;
    m.set_u16(frame + CURSOR, 0)?;
    let locals = frame + LOCALS;
    for (i, a) in call.arguments.iter().enumerate() {
        let cell = if call.parameters.get(i) == Some(&HsType::STRING.0) {
            string_address(m, *a, strings, host)?
        } else {
            a.0
        };
        m.set_u32(locals + 4 * i as u32, cell)?;
    }
    let after = locals + 4 * call.arguments.len() as u32;
    m.set_u16(after, call.arguments.len() as u16)?;
    m.set_u32(after + 2, u32::MAX)?;
    m.set_u32(r + FRAME, frame)?;
    let handle = (u32::from(call.salt) << 16) | u32::from(call.thread);
    Ok(GuestCall::new(call.evaluate).reserve(reserve).args([u32::from(call.index), handle, 0]))
}

/// A string argument as the guest holds it: the script-string blob offset
/// plus the scenario's string-data address (what the load fixup `0x002a0a28`
/// gives it). Text the engine made is written to its slot in the text
/// region ([`crate::hs_runtime::put_text`]).
fn string_address(m: &mut dyn GuestMemory, cell: Cell, strings: u32, host: &[Vec<u8>]) -> Result<u32, MemFault> {
    Ok(match StringRef::from_cell(cell) {
        StringRef::Script(offset) => strings.wrapping_add(offset),
        StringRef::Host(index) => {
            let text = host.get(index as usize).map_or(&[][..], Vec::as_slice);
            crate::hs_runtime::put_text(m, index, text)?
        }
    })
}

/// A string the guest returned as a VM cell: an address inside the
/// scenario's string data is its blob offset; other text is read out and
/// interned with [`Vm::host_string`]. The null address and the engine's
/// empty string (`empty`) are the empty string.
pub fn string_result(
    m: &dyn GuestMemory,
    vm: &mut Vm<'_>,
    address: u32,
    strings: u32,
    empty: u32,
) -> Result<Cell, MemFault> {
    let length = vm.scenario().strings().len() as u32;
    if address >= strings && address - strings < length {
        return Ok(StringRef::Script(address - strings).cell());
    }
    if address == 0 || address == empty {
        return Ok(Cell::EMPTY_STRING);
    }
    let mut text = Vec::new();
    loop {
        let byte = m.u8(address.wrapping_add(text.len() as u32))?;
        if byte == 0 {
            break;
        }
        text.push(byte);
    }
    Ok(vm.host_string(&text))
}

/// The evaluator's answer, read back after its guest call returned.
pub fn answer(m: &dyn GuestMemory, call: &PendingCall) -> Result<Answer, MemFault> {
    let r = record(m, call.thread)?;
    if m.u32(r + FRAME)? != r + ROOT {
        return Ok(Answer::Failed(EngineError::Failed(format!(
            "evaluator {:#x} of builtin {} left a frame: not a fixed-signature body",
            call.evaluate, call.index
        ))));
    }
    Ok(Answer::AtNodeType(hs::vm::Cell(m.u32(r + ROOT + LOCALS)?)))
}

#[cfg(test)]
mod tests;

//! `hkWorldCallbackUtil`: tells a Havok world's listeners of a change.
//!
//! Every routine walks a listener array from its last slot, skipping empty
//! ones, then closes up the slots listeners left empty by removing themselves
//! during the walk. Listener methods stay guest virtual calls, so each walk
//! re-enters at the call's return address with its state in the registers:
//! ESI the object holding the array, EDI the slot.
//!
//! The walks count a guest `i32` down and the compaction moves its indices
//! one way only, so both end as the retail loops do.
//!
//! EIP is set to the retail instruction before each access, so a fault
//! reports it.

use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};

use crate::callback_abi::{
    Site, add_flags, call, dec, inc_flags, logic_flags, pop_at, push_at, read, ret, site, stack,
    sub_flags, test, write, zero,
};

#[cfg(test)]
mod tests;

type Step = Result<TransferAbi, GuestFault>;
type Done = Result<(), GuestFault>;
/// The register a retail loop keeps a value in.
type Register = fn(&mut CpuAbi) -> &mut u32;

const EBX: Register = |cpu| &mut cpu.ebx;
const EAX: Register = |cpu| &mut cpu.eax;
const ECX: Register = |cpu| &mut cpu.ecx;

/// Every listener method is virtual: there is no fixed callee.
pub(crate) const CALLEES: [(u32, u32); 0] = [];
/// No routine hands code on as a callback.
pub(crate) const REFERENCES: [u32; 0] = [];

/// In address order.
#[rustfmt::skip]
pub(crate) static SITES: [Site; 12] = [
    site(0x31_8010, 107, 0x2b3d_6931_7e1d_752e, action_added, &[0x31_8031]),
    site(0x31_8080, 107, 0xae48_8e8a_6930_49e2, entity_added, &[0x31_80a1]),
    site(0x31_80f0, 107, 0x0532_ff14_292c_f3e6, entity_removed, &[0x31_8111]),
    site(0x31_8160, 107, 0x5def_312a_e1fe_963e, phantom_added, &[0x31_8181]),
    site(0x31_81d0, 107, 0xae4b_4812_7ad6_4ce2, phantom_removed, &[0x31_81f1]),
    site(0x31_8240, 107, 0xf0ec_7ae1_a81f_d646, constraint_added, &[0x31_8261]),
    site(0x31_82b0, 107, 0x0264_7d49_4282_aaa2, constraint_removed, &[0x31_82d1]),
    site(0x31_8320, 130, 0xf2f0_1ab1_7954_e105, contact_point_added, &[0x31_8352]),
    site(0x31_83b0, 130, 0x3407_58a8_47e6_36dd, contact_point_removed, &[0x31_83e3]),
    site(0x31_8440, 130, 0x573c_8810_e5b7_29f1, contact_process, &[0x31_8473]),
    site(0x31_84d0, 106, 0x05e5_fbbe_3390_6ce3, world_deleted, &[0x31_84f0]),
    site(0x31_8540, 218, 0x8c76_70e0_1dac_f3d8, island_activated, &[0x31_8562, 0x31_85d5]),
];

/// The instructions of one walk, and the listener method it calls.
struct Walk {
    /// Offset of the array's data pointer from ESI; its count follows.
    array: u32,
    /// Offset of the method in the listener's vtable.
    method: u32,
    /// The register pushed as the method's argument.
    argument: Register,
    load_data: u32,
    load_listener: u32,
    load_vtable: u32,
    push: u32,
    call: u32,
    resume: u32,
}

impl Walk {
    /// Calls the next listener at or below slot EDI. `None` once the slots
    /// are exhausted.
    fn next(&self, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<Option<TransferAbi>, GuestFault> {
        loop {
            let data = cpu.esi.wrapping_add(self.array);
            cpu.eax = read(cpu, mem, self.load_data, data)?;
            let slot = cpu.eax.wrapping_add(cpu.edi.wrapping_mul(4));
            cpu.ecx = read(cpu, mem, self.load_listener, slot)?;
            if test(cpu, cpu.ecx) {
                cpu.edx = read(cpu, mem, self.load_vtable, cpu.ecx)?;
                let argument = *(self.argument)(cpu);
                push_at(cpu, mem, self.push, argument)?;
                let method = cpu.edx.wrapping_add(self.method);
                let target = read(cpu, mem, self.call, method)?;
                return call(cpu, mem, self.call, target, self.resume).map(Some);
            }
            if !step_down(cpu) {
                return Ok(None);
            }
        }
    }

    /// `mov edi,count; dec edi; js`: points EDI at the last slot.
    fn last_slot(
        &self,
        cpu: &mut CpuAbi,
        mem: &Guest,
        load_count: u32,
    ) -> Result<bool, GuestFault> {
        let count = cpu.esi.wrapping_add(self.array + 4);
        cpu.edi = read(cpu, mem, load_count, count)?;
        Ok(step_down(cpu))
    }
}

/// `dec edi; jns`.
fn step_down(cpu: &mut CpuAbi) -> bool {
    cpu.edi = dec(cpu, cpu.edi);
    (cpu.edi as i32) >= 0
}

/// The instructions that close up an array's empty slots.
struct Compaction {
    array: u32,
    /// The register holding the data pointer.
    data: Register,
    /// The register the shortened count passes through.
    shortened: Register,
    load_length: u32,
    load_data: u32,
    compare: u32,
    load_count: u32,
    store_count: u32,
    shift_data: u32,
    shift_load: u32,
    shift_store: u32,
    shift_count: u32,
}

impl Compaction {
    fn run(&self, cpu: &mut CpuAbi, mem: &mut Guest) -> Done {
        let data = cpu.esi.wrapping_add(self.array);
        let count = data.wrapping_add(4);
        cpu.edx = read(cpu, mem, self.load_length, count)?;
        cpu.edx = dec(cpu, cpu.edx);
        while (cpu.edx as i32) >= 0 {
            let pointer = read(cpu, mem, self.load_data, data)?;
            *(self.data)(cpu) = pointer;
            let slot = pointer.wrapping_add(cpu.edx.wrapping_mul(4));
            let listener = read(cpu, mem, self.compare, slot)?;
            sub_flags(cpu, listener, 0, 32);
            if listener == 0 {
                self.remove(cpu, mem, data)?;
            }
            cpu.edx = dec(cpu, cpu.edx);
        }
        Ok(())
    }

    /// Shortens the array by one and moves every slot after EDX down.
    fn remove(&self, cpu: &mut CpuAbi, mem: &mut Guest, data: u32) -> Done {
        let count = data.wrapping_add(4);
        let held = read(cpu, mem, self.load_count, count)?;
        let length = dec(cpu, held);
        *(self.shortened)(cpu) = length;
        cpu.ecx = length;
        sub_flags(cpu, cpu.edx, length, 32);
        write(cpu, mem, self.store_count, count, length)?;
        cpu.eax = cpu.edx;
        if (cpu.edx as i32) >= (length as i32) {
            return Ok(());
        }
        loop {
            cpu.ecx = read(cpu, mem, self.shift_data, data)?;
            let slot = cpu.ecx.wrapping_add(cpu.eax.wrapping_mul(4));
            cpu.edi = read(cpu, mem, self.shift_load, slot.wrapping_add(4))?;
            cpu.ecx = slot;
            write(cpu, mem, self.shift_store, slot, cpu.edi)?;
            cpu.ecx = read(cpu, mem, self.shift_count, count)?;
            inc_flags(cpu, cpu.eax);
            cpu.eax = cpu.eax.wrapping_add(1);
            sub_flags(cpu, cpu.eax, cpu.ecx, 32);
            if (cpu.eax as i32) >= (cpu.ecx as i32) {
                return Ok(());
            }
        }
    }
}

// ---- `(world, argument)` changes ----

/// The seven routines that share one body, differing in array and method.
struct Change {
    entry: u32,
    array: u32,
    method: u32,
}

impl Change {
    const fn walk(&self) -> Walk {
        Walk {
            array: self.array,
            method: self.method,
            argument: EBX,
            load_data: self.entry + 0x11,
            load_listener: self.entry + 0x14,
            load_vtable: self.entry + 0x1b,
            push: self.entry + 0x1d,
            call: self.entry + 0x1e,
            resume: self.entry + 0x21,
        }
    }

    const fn compaction(&self) -> Compaction {
        Compaction {
            array: self.array,
            data: EAX,
            shortened: EBX,
            load_length: self.entry + 0x24,
            load_data: self.entry + 0x30,
            compare: self.entry + 0x33,
            load_count: self.entry + 0x39,
            store_count: self.entry + 0x41,
            shift_data: self.entry + 0x50,
            shift_load: self.entry + 0x53,
            shift_store: self.entry + 0x5a,
            shift_count: self.entry + 0x5c,
        }
    }

    fn run(&self, pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
        let walk = self.walk();
        let more = if pc == self.entry {
            push_at(cpu, mem, pc, cpu.ebx)?;
            push_at(cpu, mem, pc + 1, cpu.esi)?;
            cpu.esi = stack(cpu, mem, pc + 2, 0xc)?;
            push_at(cpu, mem, pc + 6, cpu.edi)?;
            let any = walk.last_slot(cpu, mem, pc + 7)?;
            if any {
                cpu.ebx = stack(cpu, mem, pc + 0xd, 0x14)?;
            }
            any
        } else {
            step_down(cpu)
        };
        if more && let Some(transfer) = walk.next(cpu, mem)? {
            return Ok(transfer);
        }
        self.compaction().run(cpu, mem)?;
        cpu.edi = pop_at(cpu, mem, self.entry + 0x67)?;
        cpu.esi = pop_at(cpu, mem, self.entry + 0x68)?;
        cpu.ebx = pop_at(cpu, mem, self.entry + 0x69)?;
        ret(cpu, mem, self.entry + 0x6a, 0)
    }
}

macro_rules! changes {
    ($($(#[$doc:meta])* $name:ident: $entry:literal, $array:literal, $method:literal;)*) => {$(
        $(#[$doc])*
        fn $name(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
            const CHANGE: Change = Change { entry: $entry, array: $array, method: $method };
            CHANGE.run(pc, cpu, mem)
        }
    )*};
}

changes! {
    action_added: 0x31_8010, 0x3c, 8;
    entity_added: 0x31_8080, 0x48, 0xc;
    entity_removed: 0x31_80f0, 0x48, 8;
    phantom_added: 0x31_8160, 0x54, 8;
    phantom_removed: 0x31_81d0, 0x54, 4;
    constraint_added: 0x31_8240, 0x60, 8;
    constraint_removed: 0x31_82b0, 0x60, 0xc;
}

// ---- contact events ----

/// The three contact routines: `(world, event)`, clearing the event's status
/// word before the world's contact listeners see it.
struct Contact {
    entry: u32,
    method: u32,
    /// The call is two bytes for the first method and three for the others.
    resume: u32,
}

/// Offset of the contact listener array in the world.
const CONTACT_LISTENERS: u32 = 0xb4;
/// Offset of the status word in a contact event.
const EVENT_STATUS: u32 = 0x10;

impl Contact {
    const fn walk(&self) -> Walk {
        Walk {
            array: CONTACT_LISTENERS,
            method: self.method,
            argument: EBX,
            load_data: self.entry + 0x20,
            load_listener: self.entry + 0x26,
            load_vtable: self.entry + 0x2d,
            push: self.entry + 0x2f,
            call: self.entry + 0x30,
            resume: self.resume,
        }
    }

    const fn compaction(&self) -> Compaction {
        // Alignment absorbs the longer call from here on.
        let extra = self.resume - self.entry - 0x32;
        Compaction {
            array: CONTACT_LISTENERS,
            data: EAX,
            shortened: EBX,
            load_length: self.entry + 0x35 + extra,
            load_data: self.entry + 0x40,
            compare: self.entry + 0x46,
            load_count: self.entry + 0x4c,
            store_count: self.entry + 0x57,
            shift_data: self.entry + 0x61,
            shift_load: self.entry + 0x67,
            shift_store: self.entry + 0x6e,
            shift_count: self.entry + 0x70,
        }
    }

    fn run(&self, pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
        let walk = self.walk();
        let more = if pc == self.entry {
            push_at(cpu, mem, pc, cpu.ebx)?;
            cpu.ebx = stack(cpu, mem, pc + 1, 0xc)?;
            push_at(cpu, mem, pc + 5, cpu.esi)?;
            cpu.esi = stack(cpu, mem, pc + 6, 0xc)?;
            push_at(cpu, mem, pc + 0xa, cpu.edi)?;
            write(cpu, mem, pc + 0xb, cpu.ebx.wrapping_add(EVENT_STATUS), 0)?;
            walk.last_slot(cpu, mem, pc + 0x12)?
        } else {
            step_down(cpu)
        };
        if more && let Some(transfer) = walk.next(cpu, mem)? {
            return Ok(transfer);
        }
        self.compaction().run(cpu, mem)?;
        cpu.edi = pop_at(cpu, mem, self.entry + 0x7e)?;
        cpu.esi = pop_at(cpu, mem, self.entry + 0x7f)?;
        cpu.ebx = pop_at(cpu, mem, self.entry + 0x80)?;
        ret(cpu, mem, self.entry + 0x81, 0)
    }
}

fn contact_point_added(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    const CONTACT: Contact = Contact {
        entry: 0x31_8320,
        method: 0,
        resume: 0x31_8352,
    };
    CONTACT.run(pc, cpu, mem)
}

fn contact_point_removed(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    const CONTACT: Contact = Contact {
        entry: 0x31_83b0,
        method: 4,
        resume: 0x31_83e3,
    };
    CONTACT.run(pc, cpu, mem)
}

fn contact_process(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    const CONTACT: Contact = Contact {
        entry: 0x31_8440,
        method: 8,
        resume: 0x31_8473,
    };
    CONTACT.run(pc, cpu, mem)
}

// ---- world deletion ----

/// `(world)`: each listener is handed the world itself.
fn world_deleted(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    const WALK: Walk = Walk {
        array: 0x6c,
        method: 4,
        argument: |cpu| &mut cpu.esi,
        load_data: 0x31_84e0,
        load_listener: 0x31_84e3,
        load_vtable: 0x31_84ea,
        push: 0x31_84ec,
        call: 0x31_84ed,
        resume: 0x31_84f0,
    };
    const COMPACTION: Compaction = Compaction {
        array: 0x6c,
        data: EAX,
        shortened: EAX,
        load_length: 0x31_84f3,
        load_data: 0x31_8500,
        compare: 0x31_8503,
        load_count: 0x31_8509,
        store_count: 0x31_8511,
        shift_data: 0x31_8520,
        shift_load: 0x31_8523,
        shift_store: 0x31_852a,
        shift_count: 0x31_852c,
    };
    let more = if pc == 0x31_84d0 {
        push_at(cpu, mem, pc, cpu.esi)?;
        cpu.esi = stack(cpu, mem, 0x31_84d1, 8)?;
        push_at(cpu, mem, 0x31_84d5, cpu.edi)?;
        WALK.last_slot(cpu, mem, 0x31_84d6)?
    } else {
        step_down(cpu)
    };
    if more && let Some(transfer) = WALK.next(cpu, mem)? {
        return Ok(transfer);
    }
    COMPACTION.run(cpu, mem)?;
    cpu.edi = pop_at(cpu, mem, 0x31_8537)?;
    cpu.esi = pop_at(cpu, mem, 0x31_8538)?;
    ret(cpu, mem, 0x31_8539, 0)
}

// ---- island activation ----

/// A simulation island's entity array: data pointer, then count.
const ISLAND_ENTITIES: u32 = 0x3c;
/// Offset of an entity's activation listener array.
const ENTITY_LISTENERS: u32 = 0x70;

/// The world's activation listeners, told of the island in EBP.
const ISLAND_WORLD: Walk = Walk {
    array: 0x78,
    method: 4,
    argument: |cpu| &mut cpu.ebp,
    load_data: 0x31_8552,
    load_listener: 0x31_8555,
    load_vtable: 0x31_855c,
    push: 0x31_855e,
    call: 0x31_855f,
    resume: 0x31_8562,
};

/// `(world, island)`: the world's listeners hear of the island, then each
/// of its entities' listeners hears of that entity. EBX counts entities.
fn island_activated(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    const COMPACTION: Compaction = Compaction {
        array: 0x78,
        data: EAX,
        shortened: EBX,
        load_length: 0x31_8565,
        load_data: 0x31_8570,
        compare: 0x31_8573,
        load_count: 0x31_8579,
        store_count: 0x31_8581,
        shift_data: 0x31_8590,
        shift_load: 0x31_8593,
        shift_store: 0x31_859a,
        shift_count: 0x31_859c,
    };
    let more = match pc {
        0x31_8540 => {
            push_at(cpu, mem, pc, cpu.ebx)?;
            push_at(cpu, mem, 0x31_8541, cpu.ebp)?;
            cpu.ebp = stack(cpu, mem, 0x31_8542, 0x10)?;
            push_at(cpu, mem, 0x31_8546, cpu.esi)?;
            cpu.esi = stack(cpu, mem, 0x31_8547, 0x10)?;
            push_at(cpu, mem, 0x31_854b, cpu.edi)?;
            ISLAND_WORLD.last_slot(cpu, mem, 0x31_854c)?
        }
        0x31_8562 => step_down(cpu),
        _ => {
            // Back from an entity's listener.
            if step_down(cpu)
                && let Some(transfer) = next_entity_listener(cpu, mem)?
            {
                return Ok(transfer);
            }
            if close_entity(cpu, mem)?
                && let Some(transfer) = visit_entities(cpu, mem)?
            {
                return Ok(transfer);
            }
            return leave_island(cpu, mem);
        }
    };
    if more && let Some(transfer) = ISLAND_WORLD.next(cpu, mem)? {
        return Ok(transfer);
    }
    COMPACTION.run(cpu, mem)?;
    cpu.eax = read(
        cpu,
        mem,
        0x31_85a7,
        cpu.ebp.wrapping_add(ISLAND_ENTITIES + 4),
    )?;
    cpu.ebx = zero(cpu);
    logic_flags(cpu, cpu.eax);
    if (cpu.eax as i32) > 0
        && let Some(transfer) = visit_entities(cpu, mem)?
    {
        return Ok(transfer);
    }
    leave_island(cpu, mem)
}

/// `[ebp+3Ch]`, then its EBX-th entry, into `register`.
fn entity(cpu: &mut CpuAbi, mem: &Guest, register: Register, at: [u32; 2]) -> Done {
    let entities = read(cpu, mem, at[0], cpu.ebp.wrapping_add(ISLAND_ENTITIES))?;
    *register(cpu) = entities;
    let slot = entities.wrapping_add(cpu.ebx.wrapping_mul(4));
    let value = read(cpu, mem, at[1], slot)?;
    *register(cpu) = value;
    Ok(())
}

/// From entity EBX on, until a listener must be called.
fn visit_entities(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<Option<TransferAbi>, GuestFault> {
    loop {
        cpu.edx = read(cpu, mem, 0x31_85b0, cpu.ebp.wrapping_add(ISLAND_ENTITIES))?;
        let slot = cpu.edx.wrapping_add(cpu.ebx.wrapping_mul(4));
        cpu.esi = read(cpu, mem, 0x31_85b3, slot)?;
        let count = cpu.esi.wrapping_add(ENTITY_LISTENERS + 4);
        cpu.edi = read(cpu, mem, 0x31_85b6, count)?;
        // `dec edi` below keeps this carry.
        add_flags(cpu, cpu.esi, ENTITY_LISTENERS);
        cpu.esi = cpu.esi.wrapping_add(ENTITY_LISTENERS);
        if step_down(cpu)
            && let Some(transfer) = next_entity_listener(cpu, mem)?
        {
            return Ok(Some(transfer));
        }
        if !close_entity(cpu, mem)? {
            return Ok(None);
        }
    }
}

/// As [`Walk::next`], but ESI is the array itself and the argument is the
/// entity, reloaded from the island for every call.
fn next_entity_listener(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<Option<TransferAbi>, GuestFault> {
    loop {
        cpu.eax = read(cpu, mem, 0x31_85c0, cpu.esi)?;
        let slot = cpu.eax.wrapping_add(cpu.edi.wrapping_mul(4));
        cpu.ecx = read(cpu, mem, 0x31_85c2, slot)?;
        if test(cpu, cpu.ecx) {
            entity(cpu, mem, EAX, [0x31_85c9, 0x31_85cc])?;
            cpu.edx = read(cpu, mem, 0x31_85cf, cpu.ecx)?;
            push_at(cpu, mem, 0x31_85d1, cpu.eax)?;
            let target = read(cpu, mem, 0x31_85d2, cpu.edx.wrapping_add(8))?;
            return call(cpu, mem, 0x31_85d2, target, 0x31_85d5).map(Some);
        }
        if !step_down(cpu) {
            return Ok(None);
        }
    }
}

/// Compacts this entity's listeners and steps to the next; false once the
/// island has no more.
fn close_entity(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    const COMPACTION: Compaction = Compaction {
        array: 0,
        data: ECX,
        shortened: EAX,
        load_length: 0x31_85d8,
        load_data: 0x31_85e0,
        compare: 0x31_85e2,
        load_count: 0x31_85e8,
        store_count: 0x31_85f0,
        shift_data: 0x31_85f7,
        shift_load: 0x31_85f9,
        shift_store: 0x31_8600,
        shift_count: 0x31_8602,
    };
    COMPACTION.run(cpu, mem)?;
    cpu.eax = read(
        cpu,
        mem,
        0x31_860d,
        cpu.ebp.wrapping_add(ISLAND_ENTITIES + 4),
    )?;
    inc_flags(cpu, cpu.ebx);
    cpu.ebx = cpu.ebx.wrapping_add(1);
    sub_flags(cpu, cpu.ebx, cpu.eax, 32);
    Ok((cpu.ebx as i32) < (cpu.eax as i32))
}

fn leave_island(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop_at(cpu, mem, 0x31_8615)?;
    cpu.esi = pop_at(cpu, mem, 0x31_8616)?;
    cpu.ebp = pop_at(cpu, mem, 0x31_8617)?;
    cpu.ebx = pop_at(cpu, mem, 0x31_8618)?;
    ret(cpu, mem, 0x31_8619, 0)
}
